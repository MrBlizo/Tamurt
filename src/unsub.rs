//! One-click unsubscribe (RFC 2369 List-Unsubscribe, RFC 8058 one-click POST)
//! and the Subscriptions page (every sender whose mail carries an unsubscribe link).

use crate::db;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

type R<T> = Result<T, String>;
fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Unsub {
    pub http: String,
    pub mailto: String,
    /// the sender accepts RFC 8058 one-click: a POST to `http` is enough
    pub one_click: bool,
}

fn header(raw: &[u8], name: &str) -> Option<String> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").or_else(|| raw.windows(2).position(|w| w == b"\n\n")).unwrap_or(raw.len());
    let head = String::from_utf8_lossy(&raw[..end]).replace("\r\n", "\n").replace("\n ", " ").replace("\n\t", " ");
    let l = name.to_ascii_lowercase();
    head.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        (k.trim().to_ascii_lowercase() == l).then(|| v.trim().to_string())
    })
}

/// Reads an email's unsubscribe links. Empty string when it has none.
pub fn parse(raw: &[u8]) -> String {
    let Some(v) = header(raw, "list-unsubscribe") else { return String::new() };
    let mut u = Unsub::default();
    for item in v.split(',') {
        let link = item.trim().trim_start_matches('<').trim_end_matches('>').trim();
        let low = link.to_ascii_lowercase();
        if low.starts_with("https://") && u.http.is_empty() {
            u.http = link.to_string();
        } else if low.starts_with("mailto:") && u.mailto.is_empty() {
            u.mailto = link[7..].to_string();
        }
    }
    u.one_click = !u.http.is_empty()
        && header(raw, "list-unsubscribe-post").map(|p| p.replace(' ', "").eq_ignore_ascii_case("List-Unsubscribe=One-Click")).unwrap_or(false);
    if u.http.is_empty() && u.mailto.is_empty() {
        return String::new();
    }
    serde_json::to_string(&u).unwrap_or_default()
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// "done" (unsubscribed), "open" (a page to open in the browser), "mail" (send an email)
    pub kind: String,
    pub url: String,
    pub to: String,
    pub subject: String,
    pub sender: String,
}

/// Unsubscribes from the sender of message `id`. One-click links are done here;
/// for the others the interface opens the page or (after asking) sends the email.
pub fn unsubscribe(conn: &Connection, id: i64) -> R<Outcome> {
    let (unsub, sender): (String, String) = conn
        .query_row("SELECT unsub, lower(from_addr) FROM messages WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?;
    let u: Unsub = serde_json::from_str(&unsub).map_err(|_| "This email has no unsubscribe link.".to_string())?;
    let out = if u.one_click {
        // Tamurt's own HTTP agent: ureq is built without a TLS backend of its own, so the
        // plain ureq::post couldn't make any https request ("no TLS backend is configured")
        let resp = crate::net::agent()?
            .post(&u.http)
            .set("Content-Type", "application/x-www-form-urlencoded")
            .timeout(std::time::Duration::from_secs(20))
            .send_string("List-Unsubscribe=One-Click");
        match resp {
            Ok(r) if r.status() < 300 => Outcome { kind: "done".into(), url: String::new(), to: String::new(), subject: String::new(), sender: sender.clone() },
            Ok(r) => return Err(format!("The sender's server answered {} {}. Try again later, or use the link in the email.", r.status(), r.status_text())),
            Err(ureq::Error::Status(code, _)) => return Err(format!("The sender's server answered {code}. Try again later, or use the link in the email.")),
            Err(e) => {
                let host = u.http.split('/').nth(2).unwrap_or("the sender's server");
                return Err(format!("Couldn't reach {host}: {e}. Try again later, or use the link in the email."));
            }
        }
    } else if !u.mailto.is_empty() {
        let (to, query) = u.mailto.split_once('?').unwrap_or((&u.mailto, ""));
        let subject = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("subject=").or_else(|| kv.strip_prefix("Subject=")))
            .map(|s| urlencoding_decode(s))
            .unwrap_or_else(|| "unsubscribe".into());
        Outcome { kind: "mail".into(), url: String::new(), to: urlencoding_decode(to), subject, sender: sender.clone() }
    } else {
        Outcome { kind: "open".into(), url: u.http.clone(), to: String::new(), subject: String::new(), sender: sender.clone() }
    };
    if out.kind == "done" {
        mark(conn, &sender)?;
    }
    Ok(out)
}

fn urlencoding_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Remembers that you unsubscribed from a sender (shown on the Subscriptions page).
pub fn mark(conn: &Connection, sender: &str) -> R<()> {
    let s = sender.to_lowercase();
    if db::records(conn, "unsubscribed")?.iter().any(|r| r.data["sender"] == s) {
        return Ok(());
    }
    db::save_record(conn, &db::Record { id: 0, kind: "unsubscribed".into(), parent_id: 0, data: serde_json::json!({ "sender": s, "date": db::now_ms() }) })?;
    Ok(())
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Subscription {
    pub sender: String,
    pub name: String,
    pub count: i64,
    pub unread: i64,
    pub last: i64,
    pub latest_id: i64,
    pub one_click: bool,
    pub unsubscribed: i64,
}

/// Every sender whose mail can be unsubscribed from, most mail first
/// (only mail in one account when `account` is given).
pub fn list(conn: &Connection, account: Option<i64>) -> R<Vec<Subscription>> {
    let done: std::collections::HashMap<String, i64> = db::records(conn, "unsubscribed")?
        .into_iter()
        .map(|r| (r.data["sender"].as_str().unwrap_or("").to_string(), r.data["date"].as_i64().unwrap_or(0)))
        .collect();
    let mut st = conn
        .prepare(
            "SELECT lower(m.from_addr), MAX(m.from_name), COUNT(*), SUM(1 - m.is_read), MAX(m.date), MAX(m.id), MAX(m.unsub LIKE '%\"oneClick\":true%')
             FROM messages m JOIN folders f ON f.id = m.folder_id
             WHERE m.unsub <> '' AND f.role NOT IN ('trash','sent','drafts','outbox','templates') AND (?1 IS NULL OR m.account_id = ?1)
             GROUP BY lower(m.from_addr) ORDER BY COUNT(*) DESC, MAX(m.date) DESC",
        )
        .map_err(err)?;
    let rows = st
        .query_map([account], |r| {
            Ok(Subscription {
                sender: r.get(0)?,
                name: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                count: r.get(2)?,
                unread: r.get(3)?,
                last: r.get(4)?,
                latest_id: r.get(5)?,
                one_click: r.get::<_, i64>(6)? != 0,
                unsubscribed: 0,
            })
        })
        .map_err(err)?;
    let mut out: Vec<Subscription> = rows.flatten().collect();
    // the name each sender uses most; senders like TikTok or GitHub put a different
    // person in the name of every email, and then the company (from the address) is shown
    let mut names: std::collections::HashMap<String, Vec<(String, i64)>> = Default::default();
    {
        let mut st = conn
            .prepare(
                "SELECT lower(m.from_addr), m.from_name, COUNT(*) FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE m.unsub <> '' AND f.role NOT IN ('trash','sent','drafts','outbox','templates') AND (?1 IS NULL OR m.account_id = ?1) GROUP BY lower(m.from_addr), m.from_name",
            )
            .map_err(err)?;
        for (a, n, c) in st.query_map([account], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))).map_err(err)?.flatten() {
            names.entry(a).or_default().push((n, c));
        }
    }
    for s in out.iter_mut() {
        s.unsubscribed = done.get(&s.sender).copied().unwrap_or(0);
        s.name = sender_name(&s.sender, names.get(&s.sender).map(|v| v.as_slice()).unwrap_or(&[]), s.count);
    }
    Ok(out)
}

/// The name to show for a sender: the one most of its emails carry, else the company
/// taken from the address (notifications@github.com -> GitHub).
fn sender_name(addr: &str, names: &[(String, i64)], total: i64) -> String {
    if let Some((n, c)) = names.iter().filter(|(n, _)| !n.trim().is_empty()).max_by_key(|(_, c)| *c) {
        if names.len() == 1 || *c * 4 >= total * 3 {
            return n.trim().to_string();
        }
    }
    let domain = addr.rsplit('@').next().unwrap_or("");
    let labels: Vec<&str> = domain.split('.').filter(|l| !l.is_empty()).collect();
    let base = match labels.len() {
        0 => return addr.to_string(),
        1 => labels[0],
        n if n >= 3 && labels[n - 2].len() <= 3 && labels[n - 1].len() == 2 => labels[n - 3], // shop.co.uk
        n => labels[n - 2],
    };
    const KNOWN: &[(&str, &str)] = &[
        ("github", "GitHub"), ("tiktok", "TikTok"), ("linkedin", "LinkedIn"), ("youtube", "YouTube"), ("paypal", "PayPal"),
        ("gitlab", "GitLab"), ("facebookmail", "Facebook"), ("instagram", "Instagram"), ("x", "X"), ("ebay", "eBay"),
    ];
    if let Some((_, k)) = KNOWN.iter().find(|(d, _)| *d == base) {
        return k.to_string();
    }
    let mut c = base.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Ids of every stored email from a sender (for "delete all").
pub fn ids_from(conn: &Connection, sender: &str) -> R<Vec<i64>> {
    let mut st = conn
        .prepare(
            "SELECT m.id FROM messages m JOIN folders f ON f.id=m.folder_id WHERE lower(m.from_addr)=lower(?1) AND f.role NOT IN ('trash','sent','drafts','outbox','templates')",
        )
        .map_err(err)?;
    let v = st.query_map(params![sender], |r| r.get(0)).map_err(err)?.flatten().collect();
    Ok(v)
}

/// Fills in unsubscribe links for mail stored before 0.6 (one pass at start).
pub fn backfill(conn: &Connection) -> R<usize> {
    let rows: Vec<(i64, Vec<u8>)> = {
        let mut st = conn.prepare("SELECT id, raw FROM messages WHERE unsub='' AND raw IS NOT NULL").map_err(err)?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.flatten().collect();
        v
    };
    let tx = conn.unchecked_transaction().map_err(err)?;
    let mut n = 0;
    for (id, raw) in rows {
        let u = parse(&raw);
        if !u.is_empty() {
            tx.execute("UPDATE messages SET unsub=?2 WHERE id=?1", params![id, u]).map_err(err)?;
            n += 1;
        }
    }
    tx.commit().map_err(err)?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn senders_get_a_sensible_name() {
        assert_eq!(sender_name("news@shop.example", &[("Shop News".into(), 5)], 5), "Shop News");
        assert_eq!(sender_name("newsletter@service.tiktok.com", &[("ana on TikTok".into(), 1), ("bo on TikTok".into(), 1), ("cy on TikTok".into(), 2)], 4), "TikTok");
        assert_eq!(sender_name("notifications@github.com", &[("Jan".into(), 1), ("Eva".into(), 2)], 3), "GitHub");
        assert_eq!(sender_name("deals@mail.boots.co.uk", &[], 2), "Boots");
        assert_eq!(sender_name("a@swisspass.ch", &[("SwissPass".into(), 3), ("SwissPass Team".into(), 1)], 4), "SwissPass");
    }

    #[test]
    fn reads_unsubscribe_headers() {
        let raw = b"From: News <news@shop.example>\r\nList-Unsubscribe: <mailto:leave@shop.example?subject=stop%20please>,\r\n <https://shop.example/u/123>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n\r\nhi";
        let u: Unsub = serde_json::from_str(&parse(raw)).unwrap();
        assert_eq!(u.http, "https://shop.example/u/123");
        assert_eq!(u.mailto, "leave@shop.example?subject=stop%20please");
        assert!(u.one_click);
        // plain http links are not used (they would leak the address in clear text)
        assert_eq!(parse(b"List-Unsubscribe: <http://x.example/u>\r\n\r\n"), "");
        assert_eq!(parse(b"Subject: none\r\n\r\n"), "");
        let no_post: Unsub = serde_json::from_str(&parse(b"List-Unsubscribe: <https://x.example/u>\r\n\r\n")).unwrap();
        assert!(!no_post.one_click);
    }

    /// A tiny local web server that answers one request and reports what it got.
    fn one_shot_server(status: u16) -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                // read the whole request: the body can come in a later packet than the headers
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                loop {
                    let text = String::from_utf8_lossy(&got).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let len = text[..end]
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        if got.len() >= end + 4 + len {
                            break;
                        }
                    }
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                    }
                }
                let _ = tx.send(String::from_utf8_lossy(&got).to_string());
                let _ = s.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
            }
        });
        (format!("http://{addr}/unsub/42"), rx)
    }

    fn db_with(unsub: &str) -> (Connection, i64) {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,kind) VALUES(1,'a','imap')", []).unwrap();
        c.execute("INSERT INTO folders(id,account_id,name,role) VALUES(1,1,'Inbox','inbox')", []).unwrap();
        c.execute(
            "INSERT INTO messages(folder_id,account_id,from_addr,from_name,subject,unsub,date) VALUES(1,1,'News@Shop.example','Shop','Sale',?1,1000)",
            [unsub],
        )
        .unwrap();
        let id = c.last_insert_rowid();
        (c, id)
    }

    #[test]
    fn one_click_posts_and_remembers() {
        let (url, got) = one_shot_server(200);
        let (c, id) = db_with(&serde_json::json!({ "http": url, "mailto": "", "oneClick": true }).to_string());
        let o = unsubscribe(&c, id).unwrap();
        assert_eq!(o.kind, "done");
        let req = got.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(req.starts_with("POST /unsub/42"), "{req}");
        assert!(req.contains("List-Unsubscribe=One-Click"), "{req}");
        let subs = list(&c, None).unwrap();
        assert_eq!(subs.len(), 1);
        assert!(list(&c, Some(987_654)).unwrap().is_empty(), "another account has no subscriptions");
        assert!(subs[0].unsubscribed > 0, "remembered on the Subscriptions page");
        assert_eq!(subs[0].sender, "news@shop.example");
    }

    #[test]
    fn a_refusing_server_is_reported() {
        let (url, _got) = one_shot_server(500);
        let (c, id) = db_with(&serde_json::json!({ "http": url, "mailto": "", "oneClick": true }).to_string());
        let e = unsubscribe(&c, id).err().unwrap();
        assert!(e.contains("500"), "{e}");
        assert_eq!(list(&c, None).unwrap()[0].unsubscribed, 0);
    }

    #[test]
    fn mail_and_page_links_go_back_to_the_user() {
        let (c, id) = db_with(&serde_json::json!({ "http": "", "mailto": "leave@shop.example?subject=stop%20please", "oneClick": false }).to_string());
        let o = unsubscribe(&c, id).unwrap();
        assert_eq!((o.kind.as_str(), o.to.as_str(), o.subject.as_str()), ("mail", "leave@shop.example", "stop please"));
        let (c, id) = db_with(&serde_json::json!({ "http": "https://shop.example/prefs", "mailto": "", "oneClick": false }).to_string());
        let o = unsubscribe(&c, id).unwrap();
        assert_eq!((o.kind.as_str(), o.url.as_str()), ("open", "https://shop.example/prefs"));
    }
}
