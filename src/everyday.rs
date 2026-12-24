//! Everyday tools: pinned and muted conversations, blocked senders, what one person sent,
//! and the space cleaner.
use crate::commands::{id_list, move_everywhere};
use crate::db::{self, err, R};
use crate::AppState;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::json;
use tauri::State;

/// Folders whose mail is not "from people" for these tools.
const NOT_MAIL: &str = "('trash','junk','drafts','outbox','templates')";

// ---------------------------------------------------------------- pin and mute

/// Pinned conversations stay at the top of their folder, in Gmail's other folders too.
pub fn pin(c: &Connection, ids: &[i64], on: bool) -> R<()> {
    conversation(c, ids, "pinned", on)
}

fn conversation(c: &Connection, ids: &[i64], what: &str, on: bool) -> R<()> {
    let ids = id_list(ids);
    c.execute(
        &format!("UPDATE messages SET {what}=?1 WHERE id IN ({ids}) OR (thread_id<>0 AND (account_id, thread_id) IN (SELECT account_id, thread_id FROM messages WHERE id IN ({ids})))"),
        [on as i64],
    )
    .map_err(err)?;
    Ok(())
}

/// Mutes whole conversations: their new replies come in without a notification.
pub fn mute(c: &Connection, ids: &[i64], on: bool) -> R<()> {
    conversation(c, ids, "muted", on)
}

/// A reply that just came in joins its conversation: pinned with it, and silent with it. True when muted.
pub fn inherit(c: &Connection, id: i64) -> R<bool> {
    c.execute(
        "UPDATE messages SET pinned=1 WHERE id=?1 AND thread_id<>0 AND EXISTS (SELECT 1 FROM messages o WHERE o.thread_id=messages.thread_id AND o.account_id=messages.account_id AND o.id<>messages.id AND o.pinned=1)",
        [id],
    )
    .map_err(err)?;
    let muted: bool = c
        .query_row(
            "SELECT m.muted OR EXISTS (SELECT 1 FROM messages o WHERE o.thread_id=m.thread_id AND o.account_id=m.account_id AND o.muted=1) FROM messages m WHERE m.id=?1 AND m.thread_id<>0",
            [id],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if muted {
        c.execute("UPDATE messages SET muted=1 WHERE id=?1", [id]).map_err(err)?;
    }
    Ok(muted)
}

#[tauri::command]
pub fn set_pinned(state: State<AppState>, ids: Vec<i64>, on: bool) -> R<()> {
    pin(&*state.db.lock().map_err(err)?, &ids, on)
}

#[tauri::command]
pub fn set_muted(state: State<AppState>, ids: Vec<i64>, on: bool) -> R<()> {
    mute(&*state.db.lock().map_err(err)?, &ids, on)
}

// ---------------------------------------------------------------- blocked senders

fn clean(address: &str) -> R<String> {
    let a = address.trim().trim_matches(['<', '>']).to_lowercase();
    // one address, or everyone at a domain ("@example.com")
    let (_, domain) = a.split_once('@').ok_or("Write an address (name@example.com) or a whole domain (@example.com).")?;
    if domain.is_empty() || !domain.contains('.') || a.contains(char::is_whitespace) || a.matches('@').count() != 1 {
        return Err("Write an address (name@example.com) or a whole domain (@example.com).".into());
    }
    Ok(a)
}

fn covers(rule: &str, from: &str) -> bool {
    match rule.strip_prefix('@') {
        Some(d) => from.rsplit_once('@').is_some_and(|(_, f)| f == d || f.ends_with(&format!(".{d}"))),
        None => rule == from,
    }
}

pub fn is_blocked(c: &Connection, from: &str) -> bool {
    let from = from.trim().to_lowercase();
    !from.is_empty() && db::records(c, "blocked").map(|v| v.iter().any(|r| r.data["address"].as_str().is_some_and(|a| covers(a, &from)))).unwrap_or(false)
}

/// Blocks a sender and moves what they sent out of the Inbox. Returns the moved emails and
/// where each one was, so it can be undone.
pub fn block(c: &Connection, address: &str) -> R<Vec<(i64, i64)>> {
    let a = clean(address)?;
    if db::accounts(c)?.iter().any(|x| covers(&a, &x.email.to_lowercase())) {
        return Err(format!("{a} includes your own address, so it can't be blocked."));
    }
    if !db::records(c, "blocked")?.iter().any(|r| r.data["address"] == a.as_str()) {
        c.execute("INSERT INTO records(kind,parent_id,data) VALUES ('blocked',0,?1)", [json!({"address": a, "since": db::now_ms()}).to_string()]).map_err(err)?;
    }
    let mail: Vec<(i64, i64, i64, String)> = {
        let mut st = c.prepare("SELECT m.id, m.folder_id, m.account_id, lower(m.from_addr) FROM messages m JOIN folders f ON f.id=m.folder_id WHERE f.role='inbox'").map_err(err)?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?.flatten().collect();
        v
    };
    let mut moved = vec![];
    for (id, folder, acc, from) in mail {
        if covers(&a, &from) {
            let junk = db::ensure_role_folder(c, acc, "junk")?;
            c.execute("UPDATE messages SET junk=1 WHERE id=?1", [id]).map_err(err)?;
            move_everywhere(c, &[id], junk)?;
            moved.push((id, folder));
        }
    }
    Ok(moved)
}

/// Unblocks, and puts emails back that blocking moved.
pub fn unblock(c: &Connection, address: &str, back: &[(i64, i64)]) -> R<()> {
    let a = clean(address)?;
    c.execute("DELETE FROM records WHERE kind='blocked' AND json_extract(data,'$.address')=?1", [&a]).map_err(err)?;
    for (id, folder) in back {
        if c.query_row("SELECT 1 FROM messages WHERE id=?1", [id], |_| Ok(())).is_ok() {
            c.execute("UPDATE messages SET junk=0 WHERE id=?1", [id]).map_err(err)?;
            move_everywhere(c, &[*id], *folder)?;
        }
    }
    Ok(())
}

#[tauri::command]
pub fn block_sender(state: State<AppState>, address: String) -> R<Vec<(i64, i64)>> {
    crate::setsync::changed();
    block(&*state.db.lock().map_err(err)?, &address)
}

#[tauri::command]
pub fn unblock_sender(state: State<AppState>, address: String, back: Vec<(i64, i64)>) -> R<()> {
    crate::setsync::changed();
    unblock(&*state.db.lock().map_err(err)?, &address, &back)
}

// ---------------------------------------------------------------- one person

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub address: String,
    pub name: String,
    pub received: i64,
    pub sent: i64,
    pub first: i64,
    pub last: i64,
    pub size: i64,
    pub blocked: bool,
    /// emails per month, the last 12 months, oldest first
    pub months: Vec<i64>,
    pub mails: Vec<db::MsgHeader>,
    pub files: Vec<PersonFile>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PersonFile {
    pub id: i64,
    pub filename: String,
    pub mime: String,
    pub size: i64,
    pub message_id: i64,
    pub subject: String,
    pub date: i64,
    pub mine: bool,
}

/// Everything between you and one address: emails both ways and the files in them.
pub fn person(c: &Connection, address: &str) -> R<Person> {
    let a = address.trim().trim_matches(['<', '>']).to_lowercase();
    if a.is_empty() {
        return Err("This contact has no email address.".into());
    }
    // the same email in several folders (Gmail) counts once
    let rows: Vec<(i64, bool, i64, i64, String)> = {
        let mut st = c
            .prepare(&format!(
                "SELECT m.id, lower(m.from_addr)=?1, m.date, m.size, m.from_name, m.to_addrs||' '||m.cc_addrs||' '||m.bcc_addrs FROM messages m JOIN folders f ON f.id=m.folder_id
                 WHERE f.role NOT IN {NOT_MAIL} AND (lower(m.from_addr)=?1 OR instr(lower(m.to_addrs||' '||m.cc_addrs||' '||m.bcc_addrs), ?1)>0)
                 GROUP BY m.account_id, CASE WHEN m.message_id='' THEN m.id ELSE m.message_id END ORDER BY m.date DESC"
            ))
            .map_err(err)?;
        let v = st
            .query_map([&a], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get::<_, String>(5)?)))
            .map_err(err)?
            .flatten()
            // "ann@x.com" is not "joann@x.com"
            .filter(|(_, from, _, _, _, to): &(i64, bool, i64, i64, String, String)| *from || to.to_lowercase().split(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';' | '<' | '>' | '"')).any(|w| w == a))
            .map(|(id, from, d, s, n, _)| (id, from, d, s, n))
            .collect();
        v
    };
    let mut p = Person { blocked: is_blocked(c, &a), address: a, months: vec![0; 12], ..Default::default() };
    let now = chrono::Local::now().date_naive();
    use chrono::{Datelike, TimeZone};
    let this = now.year() as i64 * 12 + now.month0() as i64;
    for (_, from, date, size, name) in &rows {
        if *from {
            p.received += 1;
            if p.name.is_empty() {
                p.name = name.clone();
            }
        } else {
            p.sent += 1;
        }
        p.size += size;
        p.last = p.last.max(*date);
        p.first = if p.first == 0 { *date } else { p.first.min(*date) };
        if let Some(d) = chrono::Local.timestamp_millis_opt(*date).single() {
            let back = this - (d.year() as i64 * 12 + d.month0() as i64);
            if (0..12).contains(&back) {
                p.months[11 - back as usize] += 1;
            }
        }
    }
    let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
    p.mails = db::headers_where(c, &format!("id IN ({}) ORDER BY date DESC", id_list(&ids[..ids.len().min(200)])), &[])?;
    let mut st = c
        .prepare(&format!(
            "SELECT a.id, a.filename, a.mime, a.size, m.id, m.subject, m.date, lower(m.from_addr)<>?1 FROM attachments a JOIN messages m ON m.id=a.message_id
             WHERE a.message_id IN ({}) AND a.mime NOT IN ('application/pgp-signature','application/pgp-keys','text/calendar') ORDER BY m.date DESC LIMIT 1200",
            id_list(&ids)
        ))
        .map_err(err)?;
    let mut seen = std::collections::HashSet::new();
    p.files = st
        .query_map([&p.address], |r| {
            Ok(PersonFile { id: r.get(0)?, filename: r.get(1)?, mime: r.get(2)?, size: r.get(3)?, message_id: r.get(4)?, subject: r.get(5)?, date: r.get(6)?, mine: r.get(7)? })
        })
        .map_err(err)?
        .flatten()
        .filter(|f| !crate::commands::is_signature_picture(&f.filename, &f.mime, f.size))
        .filter(|f| seen.insert((f.filename.to_lowercase(), f.size)))
        .take(300)
        .collect();
    Ok(p)
}

#[tauri::command(async)]
pub fn person_card(state: State<AppState>, address: String) -> R<Person> {
    person(&db::open(&state.db_path)?, &address)
}

// ---------------------------------------------------------------- the space cleaner

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SenderSpace {
    pub address: String,
    pub name: String,
    pub count: i64,
    pub unread: i64,
    pub size: i64,
    pub last: i64,
    pub list: bool,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Bin {
    pub folder_id: i64,
    pub role: String,
    pub count: i64,
    pub size: i64,
}

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Space {
    /// the mail database on this computer
    pub on_disk: i64,
    /// size of all emails (each once)
    pub mail: i64,
    pub count: i64,
    pub accounts: Vec<(i64, i64, i64)>,
    pub large: Vec<db::MsgHeader>,
    pub senders: Vec<SenderSpace>,
    pub bins: Vec<Bin>,
    /// downloaded copies that the mail server also has, by age in days: (days, emails, bytes)
    pub copies: Vec<(i64, i64, i64)>,
}

const COPY_AGES: [i64; 3] = [90, 365, 1095];

/// Whole emails kept here although the mail server has them, older than so many days.
fn copies_where(days: i64) -> String {
    format!(
        "body_state=1 AND remote_uid>0 AND date<{} AND starred=0 AND pinned=0 AND account_id IN (SELECT id FROM accounts WHERE kind='imap') AND folder_id IN (SELECT id FROM folders WHERE remote_path<>'')",
        db::now_ms() - days.max(30) * 86_400_000
    )
}

pub fn space(c: &Connection, account: Option<i64>) -> R<Space> {
    let only = account.map(|a| format!(" AND m.account_id={a}")).unwrap_or_default();
    let once = "GROUP BY m.account_id, CASE WHEN m.message_id='' THEN m.id ELSE m.message_id END";
    let pages = |p: &str| c.query_row(&format!("PRAGMA {p}"), [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let mut s = Space { on_disk: pages("page_count") * pages("page_size"), ..Default::default() };
    c.execute_batch(&format!(
        "DROP TABLE IF EXISTS temp.sp;
         CREATE TEMP TABLE sp AS SELECT m.id, m.account_id, m.size, m.date, m.is_read, m.from_name, lower(m.from_addr) AS addr, m.unsub<>'' AS list, m.starred, m.pinned FROM messages m JOIN folders f ON f.id=m.folder_id
         WHERE f.role NOT IN {NOT_MAIL}{only} {once};"
    ))
    .map_err(err)?;
    (s.count, s.mail) = c.query_row("SELECT COUNT(*), COALESCE(SUM(size),0) FROM sp", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    let all = |sql: &str| -> R<Vec<(i64, i64, i64)>> {
        let mut st = c.prepare(sql).map_err(err)?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)?;
        Ok(v)
    };
    s.accounts = all("SELECT account_id, COUNT(*), SUM(size) FROM sp GROUP BY account_id ORDER BY 3 DESC")?;
    s.large = db::headers_where(c, "id IN (SELECT id FROM sp WHERE size>=3000000 ORDER BY size DESC LIMIT 150) ORDER BY size DESC", &[])?;
    let mut st = c
        .prepare("SELECT addr, MAX(from_name), COUNT(*), SUM(is_read=0), SUM(size), MAX(date), MAX(list) FROM sp WHERE addr<>'' AND addr NOT IN (SELECT lower(email) FROM accounts) GROUP BY addr HAVING COUNT(*)>1 ORDER BY 5 DESC LIMIT 60")
        .map_err(err)?;
    s.senders = st
        .query_map([], |r| Ok(SenderSpace { address: r.get(0)?, name: r.get(1)?, count: r.get(2)?, unread: r.get(3)?, size: r.get(4)?, last: r.get(5)?, list: r.get(6)? }))
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)?;
    let mut st = c
        .prepare(&format!("SELECT f.id, f.role, COUNT(m.id), COALESCE(SUM(m.size),0) FROM folders f JOIN messages m ON m.folder_id=f.id WHERE f.role IN ('trash','junk'){only} GROUP BY f.id"))
        .map_err(err)?;
    s.bins = st.query_map([], |r| Ok(Bin { folder_id: r.get(0)?, role: r.get(1)?, count: r.get(2)?, size: r.get(3)? })).map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)?;
    // with "keep everything here" on, dropped copies would only come back
    let keep = db::get_setting(c, "sync.bodyDays").and_then(|v| v.as_i64()).unwrap_or(90);
    for d in COPY_AGES.into_iter().filter(|d| keep > 0 && *d >= keep) {
        let one = format!(
            "SELECT {d}, COUNT(*), COALESCE(SUM(length(body_html)+COALESCE(length(raw),0)+(SELECT COALESCE(SUM(length(data)),0) FROM attachments a WHERE a.message_id=messages.id)),0) FROM messages WHERE {}{}",
            copies_where(d),
            account.map(|a| format!(" AND account_id={a}")).unwrap_or_default()
        );
        s.copies.extend(all(&one)?);
    }
    c.execute_batch("DROP TABLE IF EXISTS temp.sp").map_err(err)?;
    Ok(s)
}

/// Drops the downloaded copies of old emails that are safe on the mail server. The list, the
/// text (for search) and the emails themselves stay; one opens by downloading it again.
pub fn free_copies(c: &Connection, days: i64) -> R<i64> {
    let ids: Vec<i64> = {
        let mut st = c.prepare(&format!("SELECT id FROM messages WHERE {}", copies_where(days))).map_err(err)?;
        let v = st.query_map([], |r| r.get(0)).map_err(err)?.flatten().collect();
        v
    };
    for part in ids.chunks(500) {
        let list = id_list(part);
        let tx = c.unchecked_transaction().map_err(err)?;
        tx.execute(&format!("DELETE FROM attachments WHERE message_id IN ({list})"), []).map_err(err)?;
        tx.execute(&format!("UPDATE messages SET body_html='', raw=NULL, body_state=0 WHERE id IN ({list})"), []).map_err(err)?;
        tx.commit().map_err(err)?;
    }
    Ok(ids.len() as i64)
}

/// The emails of one sender that a clean-up may delete, each with its folder: never starred
/// or pinned ones.
pub fn sender_mail(c: &Connection, address: &str, keep_newest: i64, older_than_days: i64) -> R<Vec<(i64, i64)>> {
    let before = if older_than_days > 0 { db::now_ms() - older_than_days * 86_400_000 } else { i64::MAX };
    let mut st = c
        .prepare(&format!(
            "SELECT m.id, m.account_id||' '||CASE WHEN m.message_id='' THEN m.id ELSE m.message_id END, m.date, m.starred OR m.pinned, m.folder_id FROM messages m JOIN folders f ON f.id=m.folder_id
             WHERE lower(m.from_addr)=lower(?1) AND f.role NOT IN {NOT_MAIL} ORDER BY m.date DESC"
        ))
        .map_err(err)?;
    let rows: Vec<(i64, String, i64, bool, i64)> = st.query_map([address.trim()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map_err(err)?.flatten().collect();
    let (mut order, mut out) = (std::collections::HashMap::new(), vec![]);
    for (id, key, date, keep, folder) in rows {
        // copies of one email count as one
        let n = order.len() as i64;
        let n = *order.entry(key).or_insert(n);
        if n >= keep_newest && date < before && !keep {
            out.push((id, folder));
        }
    }
    Ok(out)
}

#[tauri::command(async)]
pub fn space_report(state: State<AppState>, account_id: Option<i64>) -> R<Space> {
    space(&db::open(&state.db_path)?, account_id)
}

#[tauri::command(async)]
pub fn sender_emails(state: State<AppState>, address: String, keep_newest: i64, older_than_days: i64) -> R<Vec<(i64, i64)>> {
    sender_mail(&db::open(&state.db_path)?, &address, keep_newest, older_than_days)
}

/// Frees space on this computer: old copies out, then the file is packed. Returns (emails, bytes freed).
#[tauri::command(async)]
pub fn free_space(state: State<AppState>, days: i64) -> R<(i64, i64)> {
    let c = db::open(&state.db_path)?;
    let size = |c: &Connection| c.query_row("PRAGMA page_count", [], |r| r.get::<_, i64>(0)).unwrap_or(0) * c.query_row("PRAGMA page_size", [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let before = size(&c);
    let n = if days > 0 { free_copies(&c, days)? } else { 0 };
    c.execute_batch("VACUUM").map_err(|e| format!("The space could not be freed right now ({e}). Try again in a moment."))?;
    let _ = c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
    Ok((n, (before - size(&c)).max(0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::NewMessage;
    use rusqlite::params;

    fn setup() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,email,kind) VALUES (1,'Home','me@example.com','imap')", []).unwrap();
        for (id, name, role) in [(1, "INBOX", "inbox"), (2, "Trash", "trash"), (3, "Junk", "junk"), (4, "Sent", "sent"), (5, "All", "archive")] {
            c.execute("INSERT INTO folders(id,account_id,name,role,remote_path) VALUES (?1,1,?2,?3,?2)", params![id, name, role]).unwrap();
        }
        c
    }

    fn mail(folder: i64, from: &str, mid: &str, days_ago: i64) -> NewMessage {
        NewMessage { folder_id: folder, account_id: 1, from_name: from.split('@').next().unwrap().into(), from_addr: from.into(), to: "me@example.com".into(), subject: format!("Mail {mid}"), message_id: format!("<{mid}>"), body_text: "hello".into(), body_html: "<p>hello</p>".into(), date: db::now_ms() - days_ago * 86_400_000, ..Default::default() }
    }

    fn n(c: &Connection, sql: &str) -> i64 {
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn pinning_covers_the_conversation_and_gmails_copies() {
        let c = setup();
        let acc = db::account(&c, 1).unwrap();
        let a = db::insert_message(&c, &mail(1, "sara@x.org", "a", 1)).unwrap();
        db::insert_message(&c, &mail(5, "sara@x.org", "a", 1)).unwrap();
        db::insert_message(&c, &mail(1, "tom@x.org", "b", 1)).unwrap();
        pin(&c, &[a], true).unwrap();
        assert_eq!(n(&c, "SELECT SUM(pinned) FROM messages"), 2);
        let r = db::insert_message(&c, &NewMessage { in_reply_to: "<a>".into(), ..mail(1, "tom@x.org", "r", 0) }).unwrap();
        crate::send::process_incoming(&c, &acc, r).unwrap();
        assert_eq!(n(&c, "SELECT SUM(pinned) FROM messages"), 3, "a new reply is pinned with it");
        pin(&c, &[a], false).unwrap();
        assert_eq!(n(&c, "SELECT SUM(pinned) FROM messages"), 0);
    }

    #[test]
    fn a_muted_conversation_stays_silent_when_replies_come() {
        let c = setup();
        let acc = db::account(&c, 1).unwrap();
        let a = db::insert_message(&c, &mail(1, "sara@x.org", "a", 2)).unwrap();
        mute(&c, &[a], true).unwrap();
        let b = db::insert_message(&c, &NewMessage { in_reply_to: "<a>".into(), ..mail(1, "tom@x.org", "b", 1) }).unwrap();
        assert!(crate::send::process_incoming(&c, &acc, b).unwrap().muted);
        let other = db::insert_message(&c, &mail(1, "tom@x.org", "c", 1)).unwrap();
        assert!(!crate::send::process_incoming(&c, &acc, other).unwrap().muted);
        mute(&c, &[b], false).unwrap();
        let d = db::insert_message(&c, &NewMessage { in_reply_to: "<b>".into(), ..mail(1, "sara@x.org", "d", 0) }).unwrap();
        assert!(!crate::send::process_incoming(&c, &acc, d).unwrap().muted, "heard again after unmuting");
    }

    #[test]
    fn a_blocked_sender_goes_to_junk_and_can_come_back() {
        let c = setup();
        let acc = db::account(&c, 1).unwrap();
        let old = db::insert_message(&c, &mail(1, "Pest@Spam.org", "a", 2)).unwrap();
        db::insert_message(&c, &mail(1, "sara@x.org", "b", 2)).unwrap();
        // even someone in the address book
        c.execute("INSERT INTO records(kind,parent_id,data) VALUES ('contact',0,'{\"email\":\"pest@spam.org\"}')", []).unwrap();
        let moved = block(&c, " pest@spam.org ").unwrap();
        assert_eq!(moved, [(old, 1)]);
        let new = db::insert_message(&c, &mail(1, "pest@spam.org", "c", 0)).unwrap();
        let item = crate::send::process_incoming(&c, &acc, new).unwrap();
        assert!(item.junk && item.folder_id == 3, "new mail goes to Junk without a notification");
        assert_eq!(n(&c, "SELECT COUNT(*) FROM messages WHERE folder_id=1"), 1);
        unblock(&c, "pest@spam.org", &moved).unwrap();
        assert_eq!(n(&c, &format!("SELECT folder_id FROM messages WHERE id={old}")), 1);
        assert!(!is_blocked(&c, "pest@spam.org"));
        // a whole domain
        block(&c, "@spam.org").unwrap();
        assert!(is_blocked(&c, "x@spam.org") && is_blocked(&c, "x@news.spam.org") && !is_blocked(&c, "x@notspam.org"));
        for bad in ["", "sara", "@", "a@b", "a b@c.org", "me@example.com", "@example.com"] {
            assert!(block(&c, bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_person_has_their_emails_and_files() {
        let c = setup();
        let f = |name: &str| vec![(name.to_string(), "application/pdf".to_string(), vec![7u8; 60_000])];
        db::insert_message(&c, &NewMessage { attachments: f("lease.pdf"), ..mail(1, "ann@x.com", "a", 3) }).unwrap();
        db::insert_message(&c, &NewMessage { attachments: f("lease.pdf"), ..mail(5, "ann@x.com", "a", 3) }).unwrap();
        db::insert_message(&c, &NewMessage { to: "Ann <Ann@x.com>".into(), attachments: f("id.pdf"), ..mail(4, "me@example.com", "b", 2) }).unwrap();
        db::insert_message(&c, &mail(1, "joann@x.com", "c", 1)).unwrap();
        db::insert_message(&c, &NewMessage { to: "joann@x.com".into(), ..mail(4, "me@example.com", "d", 1) }).unwrap();
        let p = person(&c, "Ann@X.com").unwrap();
        assert_eq!((p.received, p.sent, p.mails.len(), p.name.as_str()), (1, 1, 2, "ann"));
        assert_eq!(p.files.iter().map(|f| (f.filename.as_str(), f.mine)).collect::<Vec<_>>(), [("id.pdf", true), ("lease.pdf", false)]);
        assert_eq!(p.months.iter().sum::<i64>(), 2);
        assert!(person(&c, " ").is_err());
    }

    #[test]
    fn the_space_cleaner_counts_once_and_keeps_what_matters() {
        let c = setup();
        let big = |m: NewMessage| NewMessage { attachments: vec![("film.mp4".into(), "video/mp4".into(), vec![1u8; 4_000_000])], ..m };
        for (i, d) in [(0, 5), (1, 100), (2, 400), (3, 1200)] {
            for folder in [1, 5] {
                db::insert_message(&c, &NewMessage { remote_uid: 10 + i, starred: i == 2, ..big(mail(folder, "news@shop.com", &format!("n{i}"), d)) }).unwrap();
            }
        }
        db::insert_message(&c, &mail(2, "x@y.org", "t", 1)).unwrap();
        let s = space(&c, None).unwrap();
        assert_eq!((s.count, s.large.len()), (4, 4));
        assert_eq!((s.senders[0].address.as_str(), s.senders[0].count), ("news@shop.com", 4));
        assert!(s.mail >= 16_000_000 && s.mail < 17_000_000, "{}", s.mail);
        assert_eq!((s.bins.len(), s.bins[0].count), (1, 1));
        // starred ones stay: 100 and 1200 days old, two copies each
        assert_eq!(s.copies.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(), [(90, 4), (365, 2), (1095, 2)]);
        assert!(s.copies[0].2 >= 16_000_000);
        assert_eq!(sender_mail(&c, "News@shop.com", 1, 0).unwrap().len(), 4, "all but the newest and the starred, in both folders");
        assert_eq!(sender_mail(&c, "news@shop.com", 0, 365).unwrap().len(), 2);

        assert_eq!(free_copies(&c, 90).unwrap(), 4);
        assert_eq!(n(&c, "SELECT COUNT(*) FROM messages WHERE body_state=0 AND body_text='hello' AND has_attachments=1"), 4, "listed and searchable as before");
        assert_eq!(n(&c, "SELECT COUNT(*) FROM attachments"), 4);
        db::set_setting(&c, "sync.bodyDays", &json!(0)).unwrap();
        assert!(space(&c, None).unwrap().copies.is_empty(), "nothing to free when everything is kept here on purpose");
    }
}
