//! Outlook's Focused / Other split.
//!
//! IMAP doesn't carry Microsoft's sorting, so Tamurt reads it from Microsoft
//! Graph (`inferenceClassification` of each Inbox email) with a second, read-only
//! sign-in (`Mail.Read`) kept apart from the mail sign-in. Emails are matched by
//! their Message-ID and get the category "focused" or "other".

use crate::db::{self, Account};
use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::sync::Mutex;

type R<T> = Result<T, String>;

const GRAPH: &str = "https://graph.microsoft.com/v1.0";
pub const SCOPE: &str = "offline_access https://graph.microsoft.com/Mail.Read";

static ACCESS: Mutex<Option<HashMap<i64, (String, i64)>>> = Mutex::new(None);

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

pub fn is_on(conn: &Connection, account_id: i64) -> bool {
    conn.query_row("SELECT graph_refresh<>'' FROM accounts WHERE id=?1", [account_id], |r| r.get::<_, bool>(0)).unwrap_or(false)
}

/// Keeps the Graph sign-in (sealed like the other tokens).
pub fn save_refresh(conn: &Connection, account_id: i64, refresh: &str) -> R<()> {
    conn.execute("UPDATE accounts SET graph_refresh=?2 WHERE id=?1", params![account_id, crate::secrets::seal(refresh)?]).map_err(err)?;
    Ok(())
}

/// Turns the split off: forgets the Graph sign-in and gives the Inbox back its usual tabs.
pub fn turn_off(conn: &Connection, account_id: i64) -> R<()> {
    conn.execute("UPDATE accounts SET graph_refresh='' WHERE id=?1", [account_id]).map_err(err)?;
    if let Ok(mut m) = ACCESS.lock() {
        m.get_or_insert_with(HashMap::new).remove(&account_id);
    }
    conn.execute("UPDATE messages SET category='' WHERE account_id=?1 AND category IN ('focused','other')", [account_id]).map_err(err)?;
    crate::category::backfill(conn).ok();
    Ok(())
}

fn token(conn: &Connection, acc: &Account) -> R<String> {
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::token(conn, acc); // it reads the mail already
    }
    if let Some((t, exp)) = ACCESS.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(&acc.id).cloned())) {
        if exp > db::now_ms() + 60_000 {
            return Ok(t);
        }
    }
    let sealed: String = conn.query_row("SELECT graph_refresh FROM accounts WHERE id=?1", [acc.id], |r| r.get(0)).map_err(err)?;
    let refresh = crate::secrets::open(&sealed);
    if refresh.is_empty() {
        return Err("Focused Inbox isn't turned on for this account.".into());
    }
    let (access, new_refresh, expires_in) = crate::net::refresh_for_scope(conn, "microsoft", &refresh, SCOPE)?;
    if !new_refresh.is_empty() && new_refresh != refresh {
        save_refresh(conn, acc.id, &new_refresh)?;
    }
    if let Ok(mut m) = ACCESS.lock() {
        m.get_or_insert_with(HashMap::new).insert(acc.id, (access.clone(), db::now_ms() + expires_in * 1000));
    }
    Ok(access)
}

/// The Graph answer for one page: (Message-ID, "focused" | "other") and the next page's link.
pub fn parse_page(v: &serde_json::Value) -> (Vec<(String, String)>, Option<String>) {
    let items = v["value"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    let id = m["internetMessageId"].as_str()?.trim();
                    let class = m["inferenceClassification"].as_str()?.to_ascii_lowercase();
                    if id.is_empty() || (class != "focused" && class != "other") {
                        return None;
                    }
                    let id = if id.starts_with('<') { id.to_string() } else { format!("<{id}>") };
                    Some((id, class))
                })
                .collect()
        })
        .unwrap_or_default();
    (items, v["@odata.nextLink"].as_str().map(|s| s.to_string()))
}

/// Writes the classes onto the Inbox emails of the account; returns how many changed.
pub fn apply(conn: &Connection, account_id: i64, inbox: i64, items: &[(String, String)]) -> R<usize> {
    let mut n = 0;
    for (mid, class) in items {
        n += conn
            .execute(
                "UPDATE messages SET category=?3 WHERE account_id=?1 AND folder_id=?2 AND message_id=?4 AND category<>?3",
                params![account_id, inbox, class, mid],
            )
            .map_err(err)?;
    }
    Ok(n)
}

/// Reads Microsoft's Focused/Other for the Inbox. The first time it goes back
/// through 2,000 emails; after that the newest 100 (people also move mail
/// between Focused and Other themselves).
pub fn sync(conn: &Connection, acc: &Account, inbox: i64) -> R<usize> {
    if !is_on(conn, acc.id) {
        return Ok(0);
    }
    let key = format!("focused.done.{}", acc.id);
    let first = !db::setting_bool(conn, &key, false);
    let limit = if first { 2000 } else { 100 };
    let tok = token(conn, acc)?;
    let agent = crate::net::agent()?;
    let mut url = Some(format!(
        "{GRAPH}/me/mailFolders/inbox/messages?$select=internetMessageId,inferenceClassification&$orderby=receivedDateTime%20desc&$top={}",
        limit.min(500)
    ));
    let (mut seen, mut changed) = (0, 0);
    while let Some(u) = url.take() {
        let resp = agent.get(&u).set("Authorization", &format!("Bearer {tok}")).call();
        let v: serde_json::Value = match resp {
            Ok(r) => r.into_json().map_err(err)?,
            Err(ureq::Error::Status(401, _)) | Err(ureq::Error::Status(403, _)) => {
                if let Ok(mut m) = ACCESS.lock() {
                    m.get_or_insert_with(HashMap::new).remove(&acc.id);
                }
                return Err("Microsoft refused the Focused Inbox sign-in; turn it off and on again in Settings > Accounts.".into());
            }
            Err(e) => return Err(err(e)),
        };
        let (items, next) = parse_page(&v);
        seen += items.len();
        changed += apply(conn, acc.id, inbox, &items)?;
        if seen < limit {
            url = next;
        }
    }
    if first {
        db::set_setting(conn, &key, &serde_json::json!(true))?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_pages_are_read() {
        let v = serde_json::json!({
            "value": [
                {"internetMessageId": "<a@x>", "inferenceClassification": "focused"},
                {"internetMessageId": "b@x", "inferenceClassification": "Other"},
                {"internetMessageId": "", "inferenceClassification": "focused"},
                {"inferenceClassification": "focused"}
            ],
            "@odata.nextLink": "https://graph.microsoft.com/next"
        });
        let (items, next) = parse_page(&v);
        assert_eq!(items, vec![("<a@x>".to_string(), "focused".to_string()), ("<b@x>".to_string(), "other".to_string())]);
        assert_eq!(next.as_deref(), Some("https://graph.microsoft.com/next"));
    }

    #[test]
    fn classes_land_on_inbox_emails_by_message_id() {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(name,email,full_name,kind,sort_order,created) VALUES('O','o@outlook.com','O','imap',1,0)", []).unwrap();
        let acc: i64 = c.last_insert_rowid();
        c.execute("INSERT INTO folders(account_id,name,role,remote_path) VALUES(?1,'Inbox','inbox','INBOX')", [acc]).unwrap();
        let inbox = c.last_insert_rowid();
        for (mid, cat) in [("<a@x>", "primary"), ("<b@x>", "promotions"), ("<c@x>", "primary")] {
            c.execute(
                "INSERT INTO messages(folder_id,account_id,message_id,subject,date,received,category) VALUES(?1,?2,?3,'s',0,0,?4)",
                params![inbox, acc, mid, cat],
            )
            .unwrap();
        }
        let n = apply(&c, acc, inbox, &[("<a@x>".into(), "focused".into()), ("<b@x>".into(), "other".into())]).unwrap();
        assert_eq!(n, 2);
        let cat = |m: &str| c.query_row("SELECT category FROM messages WHERE message_id=?1", [m], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!((cat("<a@x>"), cat("<b@x>"), cat("<c@x>")), ("focused".into(), "other".into(), "primary".into()));
        // turning it off gives the usual tabs back
        c.execute("UPDATE accounts SET graph_refresh='x' WHERE id=?1", [acc]).unwrap();
        assert!(is_on(&c, acc));
        turn_off(&c, acc).unwrap();
        assert!(!is_on(&c, acc));
        assert_eq!(c.query_row("SELECT COUNT(*) FROM messages WHERE category IN ('focused','other')", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }
}
