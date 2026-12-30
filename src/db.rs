//! SQLite storage for Tamurt: accounts, folders, messages, attachments and
//! JSON "records" (identities, tags, filters, contacts, lists, calendars, events, tasks).

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type R<T> = Result<T, String>;

pub fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn open(path: &std::path::Path) -> R<Connection> {
    let conn = Connection::open(path).map_err(err)?;
    crate::vault::unlock(&conn, path)?;
    conn.execute_batch("PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON;").map_err(err)?;
    // Switching a file to WAL is refused at once while another connection writes: SQLite's own
    // waiting (busy_timeout) doesn't cover it. Giving up here would lose what the caller came to
    // do, such as a star on its way to the server.
    let mut tries = 0;
    while let Err(e) = conn.execute_batch("PRAGMA journal_mode=WAL;") {
        tries += 1;
        if tries > 250 || e.sqlite_error_code() != Some(rusqlite::ErrorCode::DatabaseBusy) {
            return Err(err(e));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Ok(conn)
}

pub fn migrate(conn: &Connection) -> R<()> {
    conn.execute_batch(
        r#"
CREATE TABLE IF NOT EXISTS accounts (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  email TEXT NOT NULL DEFAULT '',
  full_name TEXT NOT NULL DEFAULT '',
  kind TEXT NOT NULL,              -- demo | local | imap | pop3
  in_host TEXT NOT NULL DEFAULT '', in_port INTEGER NOT NULL DEFAULT 0, in_security TEXT NOT NULL DEFAULT 'ssl',
  out_host TEXT NOT NULL DEFAULT '', out_port INTEGER NOT NULL DEFAULT 0, out_security TEXT NOT NULL DEFAULT 'ssl',
  username TEXT NOT NULL DEFAULT '', out_username TEXT NOT NULL DEFAULT '',
  password TEXT NOT NULL DEFAULT '',
  auth TEXT NOT NULL DEFAULT 'password',  -- password | oauth2
  oauth_provider TEXT NOT NULL DEFAULT '',
  oauth_access TEXT NOT NULL DEFAULT '', oauth_refresh TEXT NOT NULL DEFAULT '', oauth_expiry INTEGER NOT NULL DEFAULT 0,
  check_on_start INTEGER NOT NULL DEFAULT 1, check_every INTEGER NOT NULL DEFAULT 10,
  leave_on_server INTEGER NOT NULL DEFAULT 1,
  junk_enabled INTEGER NOT NULL DEFAULT 1, junk_move INTEGER NOT NULL DEFAULT 1, junk_mark_read INTEGER NOT NULL DEFAULT 0,
  sort_order INTEGER NOT NULL DEFAULT 0,
  created INTEGER NOT NULL DEFAULT 0,
  demo_cursor INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS folders (
  id INTEGER PRIMARY KEY,
  account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  parent_id INTEGER,
  name TEXT NOT NULL,
  role TEXT NOT NULL DEFAULT '',
  remote_path TEXT NOT NULL DEFAULT '',
  uid_validity INTEGER NOT NULL DEFAULT 0,
  last_uid INTEGER NOT NULL DEFAULT 0,
  favorite INTEGER NOT NULL DEFAULT 0,
  sort_order INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS messages (
  id INTEGER PRIMARY KEY,
  folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
  account_id INTEGER NOT NULL,
  message_id TEXT NOT NULL DEFAULT '',
  in_reply_to TEXT NOT NULL DEFAULT '',
  refs TEXT NOT NULL DEFAULT '',
  thread_id INTEGER NOT NULL DEFAULT 0,
  from_name TEXT NOT NULL DEFAULT '', from_addr TEXT NOT NULL DEFAULT '',
  to_addrs TEXT NOT NULL DEFAULT '', cc_addrs TEXT NOT NULL DEFAULT '', bcc_addrs TEXT NOT NULL DEFAULT '',
  reply_to TEXT NOT NULL DEFAULT '',
  subject TEXT NOT NULL DEFAULT '',
  date INTEGER NOT NULL DEFAULT 0,
  received INTEGER NOT NULL DEFAULT 0,
  body_html TEXT NOT NULL DEFAULT '', body_text TEXT NOT NULL DEFAULT '',
  snippet TEXT NOT NULL DEFAULT '',
  is_read INTEGER NOT NULL DEFAULT 0, starred INTEGER NOT NULL DEFAULT 0,
  replied INTEGER NOT NULL DEFAULT 0, forwarded INTEGER NOT NULL DEFAULT 0,
  junk INTEGER NOT NULL DEFAULT 0, junk_score INTEGER NOT NULL DEFAULT 0, junk_trained INTEGER NOT NULL DEFAULT 0,
  has_attachments INTEGER NOT NULL DEFAULT 0,
  size INTEGER NOT NULL DEFAULT 0,
  priority INTEGER NOT NULL DEFAULT 3,
  tags TEXT NOT NULL DEFAULT '',
  remote_uid INTEGER NOT NULL DEFAULT 0,
  raw BLOB,
  compose_meta TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_msg_folder ON messages(folder_id);
CREATE INDEX IF NOT EXISTS idx_msg_thread ON messages(thread_id);
CREATE TABLE IF NOT EXISTS attachments (
  id INTEGER PRIMARY KEY,
  message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  filename TEXT NOT NULL, mime TEXT NOT NULL, size INTEGER NOT NULL, data BLOB
);
CREATE TABLE IF NOT EXISTS records (
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL,
  parent_id INTEGER NOT NULL DEFAULT 0,
  data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_records_kind ON records(kind);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS junk_tokens (token TEXT PRIMARY KEY, good INTEGER NOT NULL DEFAULT 0, bad INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS pop_seen (account_id INTEGER NOT NULL, uidl TEXT NOT NULL, PRIMARY KEY(account_id, uidl));
"#,
    )
    .map_err(err)?;
    // added in 0.3: inbox category (primary / promotions / social / updates / forums)
    let has_cat: bool = conn
        .prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name='category'")
        .and_then(|mut st| st.exists([]))
        .map_err(err)?;
    if !has_cat {
        conn.execute_batch("ALTER TABLE messages ADD COLUMN category TEXT NOT NULL DEFAULT '';").map_err(err)?;
    }
    // added in 0.4: header-first sync and two-way sync markers
    let has = |table: &str, col: &str| -> R<bool> {
        conn.prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name='{col}'"))
            .and_then(|mut st| st.exists([]))
            .map_err(err)
    };
    if !has("messages", "body_state")? {
        // 1 = the whole message is stored, 0 = only its headers so far
        conn.execute_batch("ALTER TABLE messages ADD COLUMN body_state INTEGER NOT NULL DEFAULT 1;").map_err(err)?;
    }
    if !has("folders", "modseq")? {
        conn.execute_batch(
            "ALTER TABLE folders ADD COLUMN modseq INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE folders ADD COLUMN uid_next INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE folders ADD COLUMN complete INTEGER NOT NULL DEFAULT 0;",
        )
        .map_err(err)?;
    }
    // added in 0.6: snooze, and the email's unsubscribe link
    if !has("messages", "snooze_until")? {
        conn.execute_batch(
            "ALTER TABLE messages ADD COLUMN snooze_until INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE messages ADD COLUMN resurfaced INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE messages ADD COLUMN unsub TEXT NOT NULL DEFAULT '';",
        )
        .map_err(err)?;
    }
    if !has("messages", "gm_thrid")? {
        // 0.6.2: conversations like Gmail's (Gmail's own number, and subjects without Re:/AW:/WG:)
        conn.execute_batch(
            "ALTER TABLE messages ADD COLUMN gm_thrid INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE messages ADD COLUMN subject_key TEXT NOT NULL DEFAULT '';",
        )
        .map_err(err)?;
        let rows: Vec<(i64, String)> = {
            let mut st = conn.prepare("SELECT id, subject FROM messages").map_err(err)?;
            let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.flatten().collect();
            v
        };
        let tx = conn.unchecked_transaction().map_err(err)?;
        for (id, subj) in rows {
            tx.execute("UPDATE messages SET subject_key=?2 WHERE id=?1", params![id, subject_key(&subj)]).map_err(err)?;
        }
        tx.commit().map_err(err)?;
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_msg_gmthr ON messages(account_id, gm_thrid);
         CREATE INDEX IF NOT EXISTS idx_msg_subj ON messages(account_id, subject_key);",
    )
    .map_err(err)?;
    if !has("accounts", "graph_refresh")? {
        // 0.7: Outlook's Focused / Other (a separate read-only Microsoft Graph sign-in)
        conn.execute_batch("ALTER TABLE accounts ADD COLUMN graph_refresh TEXT NOT NULL DEFAULT '';").map_err(err)?;
    }
    if !has("accounts", "cal_refresh")? {
        // 0.8: the account's own calendar (Google Calendar / Outlook) synced in both directions
        conn.execute_batch("ALTER TABLE accounts ADD COLUMN cal_refresh TEXT NOT NULL DEFAULT '';").map_err(err)?;
    }
    if !has("messages", "security")? {
        conn.execute_batch("ALTER TABLE messages ADD COLUMN security TEXT NOT NULL DEFAULT '';").map_err(err)?;
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_msg_uid ON messages(folder_id, remote_uid);
         CREATE INDEX IF NOT EXISTS idx_msg_body ON messages(account_id, body_state);",
    )
    .map_err(err)?;
    if !has("messages", "pinned")? {
        // 1.5: emails kept at the top, and conversations that no longer notify
        conn.execute_batch(
            "ALTER TABLE messages ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE messages ADD COLUMN muted INTEGER NOT NULL DEFAULT 0;",
        )
        .map_err(err)?;
    }
    if !has("accounts", "auto_refresh")? {
        // 1.8: Outlook's automatic replies (a sign-in for the mailbox's settings only)
        conn.execute_batch("ALTER TABLE accounts ADD COLUMN auto_refresh TEXT NOT NULL DEFAULT '';").map_err(err)?;
    }
    if !has("messages", "fresh")? {
        // 3.0.1: when an email came in that hasn't been announced yet (watch.rs)
        conn.execute_batch("ALTER TABLE messages ADD COLUMN fresh INTEGER NOT NULL DEFAULT 0;").map_err(err)?;
    }
    conn.execute_batch("CREATE INDEX IF NOT EXISTS idx_msg_fresh ON messages(account_id, fresh) WHERE fresh>0;").map_err(err)?;
    crate::setsync::migrate(conn)?;
    crate::graphmail::migrate(conn)?;
    crate::notes::migrate(conn)?;
    conn.execute_batch("CREATE INDEX IF NOT EXISTS idx_msg_date ON messages(date, folder_id);").map_err(err)?;
    // both name the account too: with the message ID alone SQLite could take an index of the
    // account instead, and read every email of the account for each one that arrives
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_msg_mid_acc ON messages(message_id, account_id);
         CREATE INDEX IF NOT EXISTS idx_msg_reply ON messages(in_reply_to, account_id);
         CREATE INDEX IF NOT EXISTS idx_att_msg ON attachments(message_id);
         CREATE INDEX IF NOT EXISTS idx_msg_count ON messages(folder_id, is_read, size);
         DROP INDEX IF EXISTS idx_msg_mid;",
    )
    .map_err(err)?;
    crate::search::create(conn)?;
    // Gmail's [Gmail]/All Mail holds every email, so it is shown under Gmail's own name
    conn.execute("UPDATE folders SET name='All Mail' WHERE remote_path='[Gmail]/All Mail' AND name<>'All Mail'", []).map_err(err)?;
    conn.execute("UPDATE folders SET name='All Mail' WHERE remote_path='[Google Mail]/All Mail' AND name<>'All Mail'", []).map_err(err)?;
    Ok(())
}

// ---------------------------------------------------------------- accounts

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Account {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub full_name: String,
    pub kind: String,
    pub in_host: String,
    pub in_port: i64,
    pub in_security: String,
    pub out_host: String,
    pub out_port: i64,
    pub out_security: String,
    pub username: String,
    pub out_username: String,
    #[serde(skip_serializing)]
    pub password: String,
    pub has_password: bool,
    pub auth: String,
    pub oauth_provider: String,
    pub oauth_signed_in: bool,
    pub check_on_start: bool,
    pub check_every: i64,
    pub leave_on_server: bool,
    pub junk_enabled: bool,
    pub junk_move: bool,
    pub junk_mark_read: bool,
    pub sort_order: i64,
    /// Outlook's Focused / Other is on (a Microsoft Graph sign-in is kept)
    pub focused: bool,
    /// the account's own calendar is synced (a calendar sign-in is kept)
    pub calendar_sync: bool,
}

pub const ACCOUNT_COLS: &str = "id,name,email,full_name,kind,in_host,in_port,in_security,out_host,out_port,out_security,username,out_username,password,auth,oauth_provider,oauth_refresh,check_on_start,check_every,leave_on_server,junk_enabled,junk_move,junk_mark_read,sort_order,graph_refresh,cal_refresh";

pub fn account_from_row(r: &Row) -> rusqlite::Result<Account> {
    let password: String = r.get(13)?;
    let refresh: String = r.get(16)?;
    Ok(Account {
        id: r.get(0)?,
        name: r.get(1)?,
        email: r.get(2)?,
        full_name: r.get(3)?,
        kind: r.get(4)?,
        in_host: r.get(5)?,
        in_port: r.get(6)?,
        in_security: r.get(7)?,
        out_host: r.get(8)?,
        out_port: r.get(9)?,
        out_security: r.get(10)?,
        username: r.get(11)?,
        out_username: r.get(12)?,
        has_password: !password.is_empty(),
        password: crate::secrets::open(&password),
        auth: r.get(14)?,
        oauth_provider: r.get(15)?,
        oauth_signed_in: !refresh.is_empty(),
        check_on_start: r.get::<_, i64>(17)? != 0,
        check_every: r.get(18)?,
        leave_on_server: r.get::<_, i64>(19)? != 0,
        junk_enabled: r.get::<_, i64>(20)? != 0,
        junk_move: r.get::<_, i64>(21)? != 0,
        junk_mark_read: r.get::<_, i64>(22)? != 0,
        sort_order: r.get(23)?,
        focused: !r.get::<_, String>(24).unwrap_or_default().is_empty(),
        // a CalDAV account has nothing but calendars and contacts
        calendar_sync: r.get::<_, String>(4)? == "dav" || !r.get::<_, String>(25).unwrap_or_default().is_empty(),
    })
}

pub fn accounts(conn: &Connection) -> R<Vec<Account>> {
    let mut st = conn
        .prepare(&format!("SELECT {ACCOUNT_COLS} FROM accounts ORDER BY sort_order, id"))
        .map_err(err)?;
    let rows = st.query_map([], account_from_row).map_err(err)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
}

pub fn account(conn: &Connection, id: i64) -> R<Account> {
    conn.query_row(
        &format!("SELECT {ACCOUNT_COLS} FROM accounts WHERE id=?1"),
        [id],
        account_from_row,
    )
    .map_err(err)
}

// ---------------------------------------------------------------- folders

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Folder {
    pub id: i64,
    pub account_id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub role: String,
    pub remote_path: String,
    pub favorite: bool,
    pub sort_order: i64,
    pub unread: i64,
    pub total: i64,
    pub size: i64,
}

pub fn folders(conn: &Connection) -> R<Vec<Folder>> {
    let mut st = conn
        .prepare(
            "SELECT f.id,f.account_id,f.parent_id,f.name,f.role,f.remote_path,f.favorite,f.sort_order,
              (SELECT COUNT(*) FROM messages m WHERE m.folder_id=f.id AND m.is_read=0),
              (SELECT COUNT(*) FROM messages m WHERE m.folder_id=f.id),
              (SELECT COALESCE(SUM(size),0) FROM messages m WHERE m.folder_id=f.id)
             FROM folders f ORDER BY f.account_id, f.sort_order, f.name COLLATE NOCASE",
        )
        .map_err(err)?;
    let rows = st
        .query_map([], |r| {
            Ok(Folder {
                id: r.get(0)?,
                account_id: r.get(1)?,
                parent_id: r.get(2)?,
                name: r.get(3)?,
                role: r.get(4)?,
                remote_path: r.get(5)?,
                favorite: r.get::<_, i64>(6)? != 0,
                sort_order: r.get(7)?,
                unread: r.get(8)?,
                total: r.get(9)?,
                size: r.get(10)?,
            })
        })
        .map_err(err)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
}

pub fn role_order(role: &str) -> i64 {
    match role {
        "inbox" => 0,
        "drafts" => 1,
        "templates" => 2,
        "sent" => 3,
        "archive" => 4,
        "junk" => 5,
        "trash" => 6,
        "outbox" => 7,
        _ => 10,
    }
}

pub fn create_folder(
    conn: &Connection,
    account_id: i64,
    parent_id: Option<i64>,
    name: &str,
    role: &str,
    remote_path: &str,
) -> R<i64> {
    conn.execute(
        "INSERT INTO folders(account_id,parent_id,name,role,remote_path,sort_order) VALUES(?1,?2,?3,?4,?5,?6)",
        params![account_id, parent_id, name, role, remote_path, role_order(role)],
    )
    .map_err(err)?;
    Ok(conn.last_insert_rowid())
}

pub fn folder_by_role(conn: &Connection, account_id: i64, role: &str) -> R<Option<i64>> {
    conn.query_row(
        "SELECT id FROM folders WHERE account_id=?1 AND role=?2 ORDER BY id LIMIT 1",
        params![account_id, role],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)
}

/// Finds the folder with a role for an account, creating it when missing.
pub fn ensure_role_folder(conn: &Connection, account_id: i64, role: &str) -> R<i64> {
    if let Some(id) = folder_by_role(conn, account_id, role)? {
        return Ok(id);
    }
    let name = match role {
        "inbox" => "Inbox",
        "drafts" => "Drafts",
        "sent" => "Sent",
        "trash" => "Trash",
        "junk" => "Junk",
        "archive" => "Archives",
        "templates" => "Templates",
        "outbox" => "Outbox",
        _ => "Folder",
    };
    create_folder(conn, account_id, None, name, role, "")
}

/// The local-only account that holds the shared Outbox.
pub fn local_account_id(conn: &Connection) -> R<i64> {
    let id: Option<i64> = conn
        .query_row("SELECT id FROM accounts WHERE kind='local' ORDER BY id LIMIT 1", [], |r| r.get(0))
        .optional()
        .map_err(err)?;
    match id {
        Some(i) => Ok(i),
        None => {
            conn.execute(
                "INSERT INTO accounts(name,kind,sort_order,created) VALUES('On This Computer','local',1000,?1)",
                [now_ms()],
            )
            .map_err(err)?;
            let id = conn.last_insert_rowid();
            ensure_role_folder(conn, id, "trash")?;
            ensure_role_folder(conn, id, "outbox")?;
            Ok(id)
        }
    }
}

// ---------------------------------------------------------------- messages

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MsgHeader {
    pub id: i64,
    pub folder_id: i64,
    pub account_id: i64,
    pub message_id: String,
    pub in_reply_to: String,
    pub thread_id: i64,
    pub from_name: String,
    pub from_addr: String,
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub date: i64,
    pub received: i64,
    pub snippet: String,
    pub read: bool,
    pub starred: bool,
    pub replied: bool,
    pub forwarded: bool,
    pub junk: bool,
    pub junk_score: i64,
    pub has_attachments: bool,
    pub size: i64,
    pub priority: i64,
    pub tags: Vec<String>,
    pub category: String,
    pub downloaded: bool,
    pub security: String,
    /// hidden until this time (ms), 0 = not snoozed
    pub snooze_until: i64,
    /// when it came back from snooze (sorts as if it arrived then)
    pub resurfaced: i64,
    /// the email's own unsubscribe link, as JSON, empty when it has none
    pub unsub: String,
    /// for an email waiting in the Outbox: when it goes out (ms), 0 = when you send the Outbox
    pub send_at: i64,
    /// kept at the top of its folder
    pub pinned: bool,
    /// its conversation doesn't notify any more
    pub muted: bool,
}

pub const HEADER_COLS: &str = "id,folder_id,account_id,message_id,in_reply_to,thread_id,from_name,from_addr,to_addrs,cc_addrs,subject,date,received,snippet,is_read,starred,replied,forwarded,junk,junk_score,has_attachments,size,priority,tags,category,body_state,security,snooze_until,resurfaced,unsub,CASE WHEN compose_meta<>'' AND json_valid(compose_meta) THEN CAST(COALESCE(json_extract(compose_meta,'$.sendAt'),0) AS INTEGER) ELSE 0 END,pinned,muted";

pub fn header_from_row(r: &Row) -> rusqlite::Result<MsgHeader> {
    let tags: String = r.get(23)?;
    Ok(MsgHeader {
        id: r.get(0)?,
        folder_id: r.get(1)?,
        account_id: r.get(2)?,
        message_id: r.get(3)?,
        in_reply_to: r.get(4)?,
        thread_id: r.get(5)?,
        from_name: r.get(6)?,
        from_addr: r.get(7)?,
        to: r.get(8)?,
        cc: r.get(9)?,
        subject: r.get(10)?,
        date: r.get(11)?,
        received: r.get(12)?,
        snippet: r.get(13)?,
        read: r.get::<_, i64>(14)? != 0,
        starred: r.get::<_, i64>(15)? != 0,
        replied: r.get::<_, i64>(16)? != 0,
        forwarded: r.get::<_, i64>(17)? != 0,
        junk: r.get::<_, i64>(18)? != 0,
        junk_score: r.get(19)?,
        has_attachments: r.get::<_, i64>(20)? != 0,
        size: r.get(21)?,
        priority: r.get(22)?,
        tags: split_tags(&tags),
        category: r.get(24)?,
        downloaded: r.get::<_, i64>(25)? != 0,
        security: r.get(26)?,
        snooze_until: r.get(27)?,
        resurfaced: r.get(28)?,
        unsub: r.get(29)?,
        send_at: r.get::<_, Option<i64>>(30)?.unwrap_or(0),
        pinned: r.get::<_, i64>(31)? != 0,
        muted: r.get::<_, i64>(32)? != 0,
    })
}

pub fn split_tags(s: &str) -> Vec<String> {
    s.split(',').filter(|t| !t.is_empty()).map(|t| t.to_string()).collect()
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AttachmentInfo {
    pub id: i64,
    pub filename: String,
    pub mime: String,
    pub size: i64,
    /// Content-ID, when the email shows this picture inside its text ("cid:...")
    #[serde(default)]
    pub content_id: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FullMessage {
    #[serde(flatten)]
    pub header: MsgHeader,
    pub bcc: String,
    pub reply_to: String,
    pub refs: String,
    pub body_html: String,
    pub body_text: String,
    pub attachments: Vec<AttachmentInfo>,
    pub compose_meta: String,
    /// whether it is really from there, as the person's mail provider found
    pub sender: crate::checks::SenderCheck,
}

/// A message about to be stored.
#[derive(Clone, Debug, Default)]
pub struct NewMessage {
    pub folder_id: i64,
    pub account_id: i64,
    pub message_id: String,
    pub in_reply_to: String,
    pub refs: String,
    pub from_name: String,
    pub from_addr: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub reply_to: String,
    pub subject: String,
    pub date: i64,
    pub body_html: String,
    pub body_text: String,
    pub read: bool,
    pub starred: bool,
    pub priority: i64,
    pub tags: Vec<String>,
    pub remote_uid: i64,
    pub raw: Option<Vec<u8>>,
    pub attachments: Vec<(String, String, Vec<u8>)>,
    pub compose_meta: String,
    /// OpenPGP result as JSON (encrypted / signature), empty for ordinary mail
    pub security: String,
    pub unsub: String,
}

pub fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut tag = String::new();
    let mut skip = false;
    for ch in html.chars() {
        if ch == '<' {
            in_tag = true;
            tag.clear();
            continue;
        }
        if in_tag {
            if ch == '>' {
                in_tag = false;
                let t = tag.to_ascii_lowercase();
                let name = t.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_string();
                if name == "style" || name == "script" || name == "head" {
                    skip = !t.starts_with('/');
                }
                if matches!(name.as_str(), "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "blockquote") {
                    out.push('\n');
                }
            } else {
                tag.push(ch);
            }
            continue;
        }
        if !skip {
            out.push(ch);
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    let mut lines: Vec<&str> = out.lines().map(|l| l.trim_end()).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_string()
}

pub fn snippet_of(text: &str) -> String {
    let s: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with('>'))
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    s.chars().take(160).collect()
}

pub fn insert_message(conn: &Connection, m: &NewMessage) -> R<i64> {
    // keys that travel with mail (Autocrypt): learn the sender's key
    if let Some(raw) = &m.raw {
        if m.body_text.len() + m.body_html.len() > 0 && crate::smime::looks_signed(raw) {
            let _ = crate::smime::learn(conn, raw, &m.from_addr);
        }
        if raw.len() < 2_000_000 && raw.windows(10).take(64 * 1024).any(|w| w.eq_ignore_ascii_case(b"autocrypt:")) {
            let _ = crate::openpgp::learn_autocrypt(conn, raw, &m.from_addr);
        }
    }
    let text = if m.body_text.is_empty() { html_to_text(&m.body_html) } else { m.body_text.clone() };
    let size = (m.body_html.len() + text.len() + m.attachments.iter().map(|a| a.2.len()).sum::<usize>()) as i64
        + m.raw.as_ref().map(|r| r.len() as i64).unwrap_or(0) / 2;
    let message_id = if m.message_id.is_empty() {
        format!("<{}.{}@tamurt.local>", now_ms(), rand::random::<u32>())
    } else {
        m.message_id.clone()
    };
    // threading: join the thread of the message this one replies to, else of any referenced message
    let mut thread_id: i64 = 0;
    let mut candidates: Vec<String> = Vec::new();
    // another copy of this same message (Gmail keeps one in Inbox, Sent and All Mail) sets the thread
    if !m.message_id.is_empty() {
        candidates.push(m.message_id.clone());
    }
    if !m.in_reply_to.is_empty() {
        candidates.push(m.in_reply_to.clone());
    }
    candidates.extend(m.refs.split_whitespace().rev().map(|s| s.to_string()));
    for c in candidates {
        if let Some(t) = conn
            .query_row(
                "SELECT thread_id FROM messages WHERE message_id=?1 AND account_id=?2 LIMIT 1",
                params![c, m.account_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map_err(err)?
        {
            thread_id = t;
            break;
        }
    }
    let skey = subject_key(&m.subject);
    if thread_id == 0 && skey.chars().count() >= 4 {
        // no link in the headers: a reply joins the earlier email with the same subject,
        // and an email that arrives after its replies (history comes newest first) joins them
        let q = if is_reply_subject(&m.subject) {
            "SELECT thread_id FROM messages WHERE account_id=?1 AND subject_key=?2 AND date BETWEEN ?3 - ?4 AND ?3 + ?4
               AND (date <= ?3 OR lower(trim(subject)) <> subject_key) AND (lower(from_addr)=?5 OR instr(lower(to_addrs||' '||cc_addrs), ?5)>0 OR (from_addr<>'' AND instr(?6, lower(from_addr))>0)) ORDER BY abs(date - ?3) LIMIT 1"
        } else {
            "SELECT thread_id FROM messages WHERE account_id=?1 AND subject_key=?2 AND date BETWEEN ?3 AND ?3 + ?4
               AND lower(trim(subject)) <> subject_key AND (lower(from_addr)=?5 OR instr(lower(to_addrs||' '||cc_addrs), ?5)>0 OR (from_addr<>'' AND instr(?6, lower(from_addr))>0)) ORDER BY date LIMIT 1"
        };
        // ...and only between emails that share a person, so two different "Re: Hello" stay apart
        let from = m.from_addr.trim().to_lowercase();
        let others = format!("{} {}", m.to, m.cc).to_lowercase();
        if let Some(t) = conn
            .query_row(q, params![m.account_id, skey, m.date, SUBJECT_WINDOW, if from.is_empty() { "\u{1}".to_string() } else { from }, others], |r| r.get::<_, i64>(0))
            .optional()
            .map_err(err)?
        {
            thread_id = t;
        }
    }
    conn.execute(
        "INSERT INTO messages(folder_id,account_id,message_id,in_reply_to,refs,thread_id,from_name,from_addr,to_addrs,cc_addrs,bcc_addrs,reply_to,subject,date,received,body_html,body_text,snippet,is_read,starred,has_attachments,size,priority,tags,remote_uid,raw,compose_meta,category,security,unsub,subject_key)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28,?29,?30,?31)",
        params![
            m.folder_id, m.account_id, message_id, m.in_reply_to, m.refs, thread_id, m.from_name, m.from_addr, m.to, m.cc, m.bcc,
            m.reply_to, m.subject, m.date, now_ms(), m.body_html, text, snippet_of(&text), m.read as i64, m.starred as i64,
            (!m.attachments.is_empty()) as i64, size.max(200), m.priority, m.tags.join(","), m.remote_uid, m.raw, m.compose_meta,
            m.raw.as_deref().map(crate::category::classify).unwrap_or(""),
            m.security,
            m.unsub,
            skey
        ],
    )
    .map_err(err)?;
    let id = conn.last_insert_rowid();
    if thread_id == 0 {
        conn.execute("UPDATE messages SET thread_id=?1 WHERE id=?1", [id]).map_err(err)?;
        // adopt earlier-arrived replies that point at this message
        conn.execute(
            "UPDATE messages SET thread_id=?1 WHERE account_id=?2 AND in_reply_to=?3 AND id<>?1",
            params![id, m.account_id, message_id],
        )
        .map_err(err)?;
    }
    for (name, mime, data) in &m.attachments {
        conn.execute(
            "INSERT INTO attachments(message_id,filename,mime,size,data) VALUES(?1,?2,?3,?4,?5)",
            params![id, name, mime, data.len() as i64, data],
        )
        .map_err(err)?;
    }
    Ok(id)
}

/// Stores the full message for a row that so far only had its headers.
pub fn fill_body(conn: &Connection, id: i64, m: &NewMessage) -> R<()> {
    if let Some(raw) = m.raw.as_ref().filter(|r| crate::smime::looks_signed(r)) {
        let _ = crate::smime::learn(conn, raw, &m.from_addr);
    }
    let text = if m.body_text.is_empty() { html_to_text(&m.body_html) } else { m.body_text.clone() };
    let tx = conn.unchecked_transaction().map_err(err)?;
    tx.execute(
        "UPDATE messages SET body_html=?2, body_text=?3, snippet=?4, has_attachments=?5, raw=?6, body_state=1,
         category=CASE WHEN category='' THEN ?7 ELSE category END, security=?8, unsub=?9 WHERE id=?1",
        params![
            id, m.body_html, text, snippet_of(&text), (!m.attachments.is_empty()) as i64, m.raw,
            m.raw.as_deref().map(crate::category::classify).unwrap_or(""), m.security, m.unsub
        ],
    )
    .map_err(err)?;
    tx.execute("DELETE FROM attachments WHERE message_id=?1", [id]).map_err(err)?;
    for (name, mime, data) in &m.attachments {
        tx.execute(
            "INSERT INTO attachments(message_id,filename,mime,size,data) VALUES(?1,?2,?3,?4,?5)",
            params![id, name, mime, data.len() as i64, data],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)
}

/// Signed and encrypted emails (S/MIME) that came in before Tamurt could read them show a file
/// smime.p7s or smime.p7m. Those whose source is here are read again; the others download again
/// when their turn comes. Runs once.
pub fn read_smime_again(conn: &Connection) -> R<usize> {
    if get_setting(conn, "smime.reread").is_some() {
        return Ok(0);
    }
    let rows: Vec<(i64, i64, bool, i64)> = {
        let mut st = conn
            .prepare(
                "SELECT m.id, m.account_id, m.raw IS NOT NULL AND length(m.raw)>0, m.remote_uid FROM messages m
                 WHERE m.security='' AND m.body_state=1 AND EXISTS (SELECT 1 FROM attachments a WHERE a.message_id=m.id
                   AND (lower(a.filename) IN ('smime.p7s','smime.p7m') OR a.mime LIKE '%pkcs7-signature' OR a.mime LIKE '%pkcs7-mime'))",
            )
            .map_err(err)?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?.flatten().collect();
        v
    };
    let mut n = 0;
    for (id, account, here, uid) in rows {
        if here {
            let raw: Vec<u8> = conn.query_row("SELECT raw FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
            if let Some(m) = crate::net::parse_raw(&raw, 0, account).filter(|m| !m.security.is_empty()) {
                fill_body(conn, id, &m)?;
                n += 1;
            }
        } else if uid > 0 {
            conn.execute("UPDATE messages SET body_state=0 WHERE id=?1", [id]).map_err(err)?;
            n += 1;
        }
    }
    set_setting(conn, "smime.reread", &serde_json::json!(true))?;
    Ok(n)
}

/// Puts every copy of a message and every reply into one conversation again.
/// Before 0.3 each Gmail copy (Inbox, Sent, All Mail) started its own conversation.
/// A subject without the reply and forward marks mail programs add in many languages
/// (Re:, AW:, WG:, Fwd:, TR:, SV:, Antw:, Re[2]: ...), the way Gmail compares them.
pub fn subject_key(subject: &str) -> String {
    const MARKS: &[&str] = &["re", "aw", "wg", "fw", "fwd", "tr", "sv", "vs", "antw", "rif", "r", "enc", "odp", "res", "ref", "rv", "atb", "vl", "ynt", "πρθ", "回复", "转发", "답장"];
    let mut s = subject.trim().to_lowercase();
    loop {
        let t = s.trim_start();
        let Some(colon) = t.find(|c| c == ':' || c == '：') else { break };
        let head = t[..colon].trim();
        // Re[2]: and Re(2): count as Re:
        let word = head.split(|c| c == '[' || c == '(').next().unwrap_or("").trim();
        if head.chars().count() <= 8 && MARKS.contains(&word) {
            s = t[colon + t[colon..].chars().next().map(|c| c.len_utf8()).unwrap_or(1)..].to_string();
        } else {
            break;
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether a subject carries a reply or forward mark.
pub fn is_reply_subject(subject: &str) -> bool {
    subject_key(subject) != subject.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Gmail's own conversations (X-GM-THRID) decide the threads of a Gmail account.
pub fn apply_gmail_threads(conn: &Connection, account_id: i64) -> R<usize> {
    conn.execute(
        "UPDATE messages SET thread_id = (SELECT MIN(m2.id) FROM messages m2 WHERE m2.account_id=messages.account_id AND m2.gm_thrid=messages.gm_thrid)
         WHERE account_id=?1 AND gm_thrid<>0
           AND thread_id <> (SELECT MIN(m2.id) FROM messages m2 WHERE m2.account_id=messages.account_id AND m2.gm_thrid=messages.gm_thrid)",
        [account_id],
    )
    .map_err(err)
}

const SUBJECT_WINDOW: i64 = 90 * 86_400_000;

pub fn repair_threads(conn: &Connection) -> R<usize> {
    let rows: Vec<(i64, i64, String, String, String)> = {
        let mut st = conn
            .prepare("SELECT id, account_id, message_id, in_reply_to, refs FROM messages ORDER BY id")
            .map_err(err)?;
        let it = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map_err(err)?;
        it.filter_map(Result::ok).collect()
    };
    let mut parent: Vec<usize> = (0..rows.len()).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    let mut first: std::collections::HashMap<(i64, String), usize> = Default::default();
    for (i, r) in rows.iter().enumerate() {
        if !r.2.is_empty() {
            let f = *first.entry((r.1, r.2.clone())).or_insert(i);
            let (a, b) = (find(&mut parent, i), find(&mut parent, f));
            parent[a.max(b)] = a.min(b);
        }
    }
    for (i, r) in rows.iter().enumerate() {
        let links = std::iter::once(r.3.as_str()).chain(r.4.split_whitespace());
        for l in links.filter(|l| !l.is_empty()) {
            if let Some(&f) = first.get(&(r.1, l.to_string())) {
                let (a, b) = (find(&mut parent, i), find(&mut parent, f));
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    // a reply joins the newest earlier email with the same subject (without Re:/AW:/WG:), within 90 days
    {
        let extra: Vec<(i64, String, i64, String, String, String)> = {
            let mut st = conn
                .prepare("SELECT id, subject_key, date, subject, lower(from_addr), lower(to_addrs||' '||cc_addrs) FROM messages ORDER BY id")
                .map_err(err)?;
            let v = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
                .map_err(err)?
                .flatten()
                .collect();
            v
        };
        let share = |a: usize, b: usize| {
            let (x, y) = (&extra[a], &extra[b]);
            (!x.4.is_empty() && (x.4 == y.4 || y.5.contains(&x.4))) || (!y.4.is_empty() && x.5.contains(&y.4))
        };
        let mut by_key: std::collections::HashMap<(i64, String), Vec<(i64, usize)>> = Default::default();
        for (i, (_, k, d, ..)) in extra.iter().enumerate() {
            if k.chars().count() >= 4 {
                by_key.entry((rows[i].1, k.clone())).or_default().push((*d, i));
            }
        }
        for list in by_key.values_mut() {
            list.sort();
            for j in 1..list.len() {
                let (d, i) = list[j];
                if !is_reply_subject(&extra[i].3) {
                    continue;
                }
                let Some(&(pd, pi)) = list[..j].iter().rev().find(|(_, pi)| share(i, *pi)) else { continue };
                if d - pd <= SUBJECT_WINDOW {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, pi));
                    parent[a.max(b)] = a.min(b);
                }
            }
        }
    }
    let tx = conn.unchecked_transaction().map_err(err)?;
    let mut changed = 0;
    for i in 0..rows.len() {
        let root = rows[find(&mut parent, i)].0;
        changed += tx.execute("UPDATE messages SET thread_id=?2 WHERE id=?1 AND thread_id<>?2", params![rows[i].0, root]).map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(changed)
}

pub fn headers_where(conn: &Connection, clause: &str, p: &[&dyn rusqlite::ToSql]) -> R<Vec<MsgHeader>> {
    let mut st = conn
        .prepare(&format!("SELECT {HEADER_COLS} FROM messages WHERE {clause}"))
        .map_err(err)?;
    let rows = st.query_map(p, header_from_row).map_err(err)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
}

pub fn full_message(conn: &Connection, id: i64) -> R<FullMessage> {
    let header = conn
        .query_row(&format!("SELECT {HEADER_COLS} FROM messages WHERE id=?1"), [id], header_from_row)
        .map_err(err)?;
    let (bcc, reply_to, refs, body_html, body_text, compose_meta): (String, String, String, String, String, String) = conn
        .query_row(
            "SELECT bcc_addrs,reply_to,refs,body_html,body_text,compose_meta FROM messages WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .map_err(err)?;
    let mut st = conn
        .prepare("SELECT id,filename,mime,size FROM attachments WHERE message_id=?1 ORDER BY id")
        .map_err(err)?;
    let attachments = st
        .query_map([id], |r| Ok(AttachmentInfo { id: r.get(0)?, filename: r.get(1)?, mime: r.get(2)?, size: r.get(3)?, content_id: String::new() }))
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)?;
    let mut attachments = attachments;
    let sender = {
        let top: Option<Vec<u8>> = conn.query_row("SELECT substr(raw,1,400000) FROM messages WHERE id=?1", [id], |r| r.get(0)).ok().flatten();
        let host: String = conn.query_row("SELECT in_host FROM accounts WHERE id=?1", [header.account_id], |r| r.get(0)).unwrap_or_default();
        top.map(|t| crate::checks::sender(&t, &host.to_lowercase(), &header.from_addr, &header.from_name)).unwrap_or_default()
    };
    // pictures inside the text: find which attachment each "cid:" means
    if !attachments.is_empty() && body_html.to_ascii_lowercase().contains("cid:") {
        let raw: Option<Vec<u8>> = conn.query_row("SELECT raw FROM messages WHERE id=?1", [id], |r| r.get(0)).ok().flatten();
        if let Some(raw) = raw {
            let mut parts = crate::net::content_ids(&raw, &header.from_addr);
            for a in attachments.iter_mut() {
                if let Some(i) = parts.iter().position(|(n, m, sz, _)| *n == a.filename && *m == a.mime && *sz as i64 == a.size) {
                    a.content_id = parts.remove(i).3;
                }
            }
        }
    }
    Ok(FullMessage { header, bcc, reply_to, refs, body_html, body_text, attachments, compose_meta, sender })
}

// ---------------------------------------------------------------- records & settings

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Record {
    pub id: i64,
    pub kind: String,
    pub parent_id: i64,
    pub data: Value,
}

pub fn records(conn: &Connection, kind: &str) -> R<Vec<Record>> {
    let mut st = conn
        .prepare("SELECT id,kind,parent_id,data FROM records WHERE kind=?1 ORDER BY id")
        .map_err(err)?;
    let rows = st
        .query_map([kind], |r| {
            let data: String = r.get(3)?;
            Ok(Record {
                id: r.get(0)?,
                kind: r.get(1)?,
                parent_id: r.get(2)?,
                data: serde_json::from_str(&data).unwrap_or(Value::Null),
            })
        })
        .map_err(err)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(err)
}

pub fn save_record(conn: &Connection, rec: &Record) -> R<i64> {
    let data = serde_json::to_string(&rec.data).map_err(err)?;
    if rec.id > 0 {
        conn.execute(
            "UPDATE records SET parent_id=?2, data=?3 WHERE id=?1",
            params![rec.id, rec.parent_id, data],
        )
        .map_err(err)?;
        Ok(rec.id)
    } else {
        conn.execute(
            "INSERT INTO records(kind,parent_id,data) VALUES(?1,?2,?3)",
            params![rec.kind, rec.parent_id, data],
        )
        .map_err(err)?;
        Ok(conn.last_insert_rowid())
    }
}

pub fn get_setting(conn: &Connection, key: &str) -> Option<Value> {
    conn.query_row("SELECT value FROM settings WHERE key=?1", [key], |r| r.get::<_, String>(0))
        .optional()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
}

pub fn set_setting(conn: &Connection, key: &str, value: &Value) -> R<()> {
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, serde_json::to_string(value).map_err(err)?],
    )
    .map_err(err)?;
    Ok(())
}

pub fn setting_bool(conn: &Connection, key: &str, default: bool) -> bool {
    get_setting(conn, key).and_then(|v| v.as_bool()).unwrap_or(default)
}

/// Creates the tags, address books and calendar a new user starts with, when missing.
pub fn ensure_defaults(conn: &Connection) -> R<()> {
    let count = |kind: &str, extra: &str| -> R<i64> {
        conn.query_row(&format!("SELECT COUNT(*) FROM records WHERE kind=?1 {extra}"), [kind], |r| r.get(0)).map_err(err)
    };
    if count("tag", "")? == 0 {
        for (i, (key, name, color)) in [
            ("important", "Important", "#d93838"),
            ("work", "Work", "#e07b00"),
            ("personal", "Personal", "#2e9e4f"),
            ("todo", "To Do", "#13695e"),
            ("later", "Later", "#8a4fd1"),
        ]
        .iter()
        .enumerate()
        {
            save_record(conn, &Record { id: 0, kind: "tag".into(), parent_id: 0, data: serde_json::json!({"key": key, "name": name, "color": color, "order": i}) })?;
        }
    }
    if count("book", "AND json_extract(data,'$.kind')='personal'")? == 0 {
        save_record(conn, &Record { id: 0, kind: "book".into(), parent_id: 0, data: serde_json::json!({"name": "Personal Contacts", "kind": "personal"}) })?;
    }
    if count("book", "AND json_extract(data,'$.kind')='collected'")? == 0 {
        save_record(conn, &Record { id: 0, kind: "book".into(), parent_id: 0, data: serde_json::json!({"name": "Collected Addresses", "kind": "collected"}) })?;
    }
    if count("calendar", "")? == 0 {
        save_record(conn, &Record { id: 0, kind: "calendar".into(), parent_id: 0, data: serde_json::json!({"name": "My Calendar", "color": "#1f5bff", "visible": true, "readOnly": false}) })?;
    }
    Ok(())
}

/// Removes the sample accounts, contacts, events and tasks that early test builds
/// added to real databases. Runs once; everything the user made is left alone.
pub fn remove_demo_data(conn: &Connection) -> R<()> {
    if get_setting(conn, "app.demoRemoved").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Ok(());
    }
    let tx = conn.unchecked_transaction().map_err(err)?;
    let demo: Vec<i64> = {
        let mut st = tx.prepare("SELECT id FROM accounts WHERE kind='demo'").map_err(err)?;
        let ids = st.query_map([], |r| r.get(0)).map_err(err)?.filter_map(Result::ok).collect();
        ids
    };
    for id in &demo {
        tx.execute("DELETE FROM attachments WHERE message_id IN (SELECT id FROM messages WHERE account_id=?1)", [id]).map_err(err)?;
        tx.execute("DELETE FROM messages WHERE account_id=?1", [id]).map_err(err)?;
        tx.execute("DELETE FROM folders WHERE account_id=?1", [id]).map_err(err)?;
        tx.execute("DELETE FROM records WHERE kind IN ('identity','filter') AND parent_id=?1", [id]).map_err(err)?;
        tx.execute("DELETE FROM pop_seen WHERE account_id=?1", [id]).map_err(err)?;
        tx.execute("DELETE FROM accounts WHERE id=?1", [id]).map_err(err)?;
    }
    if !demo.is_empty() {
        // sample people all use reserved .example addresses
        tx.execute("DELETE FROM records WHERE kind='contact' AND json_extract(data,'$.email') LIKE '%.example'", []).map_err(err)?;
        tx.execute("DELETE FROM records WHERE kind='list' AND json_extract(data,'$.name')='Northwind team'", []).map_err(err)?;
        const EVENTS: [&str; 9] = ["Team stand-up", "Design review", "Sprint planning", "Client call - Harbor Council", "Dentist", "Dinner with Jordan", "Climbing", "Mum's birthday", "Weekend trip"];
        const TASKS: [&str; 6] = ["Send updated budget to Ravi", "Book printer for wayfinding signs", "Review typeface licence", "Pick up bike", "Buy flowers for Mum", "Renew library books"];
        for t in EVENTS {
            tx.execute("DELETE FROM records WHERE kind='event' AND json_extract(data,'$.title')=?1", [t]).map_err(err)?;
        }
        for t in TASKS {
            tx.execute("DELETE FROM records WHERE kind='task' AND json_extract(data,'$.title')=?1", [t]).map_err(err)?;
        }
        // the sample "Work" calendar goes too, once nothing of the user's is in it
        tx.execute(
            "DELETE FROM records WHERE kind='calendar' AND json_extract(data,'$.name')='Work' AND json_extract(data,'$.color')='#e07b00'
             AND NOT EXISTS (SELECT 1 FROM records r WHERE r.kind IN ('event','task') AND r.parent_id=records.id)",
            [],
        )
        .map_err(err)?;
    }
    tx.execute("INSERT OR REPLACE INTO settings(key,value) VALUES('app.demoRemoved','true')", []).map_err(err)?;
    tx.commit().map_err(err)
}

#[cfg(test)]
mod tests {
    #[test]
    fn copies_and_replies_share_one_conversation() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute("INSERT INTO accounts(id,name,kind) VALUES(1,'a','imap')", []).unwrap();
        for (fid, name) in [(1, "Inbox"), (2, "Sent"), (3, "All Mail")] {
            conn.execute("INSERT INTO folders(id,account_id,name) VALUES(?1,1,?2)", params![fid, name]).unwrap();
        }
        let add = |fid: i64, mid: &str, irt: &str| {
            conn.execute(
                "INSERT INTO messages(folder_id,account_id,message_id,in_reply_to,thread_id) VALUES(?1,1,?2,?3,0)",
                params![fid, mid, irt],
            )
            .unwrap();
            let id = conn.last_insert_rowid();
            conn.execute("UPDATE messages SET thread_id=?1 WHERE id=?1", [id]).unwrap();
        };
        add(2, "<a@x>", "");
        add(1, "<a@x>", "");
        add(3, "<a@x>", "");
        add(1, "<b@x>", "<a@x>");
        add(1, "<c@x>", "");
        repair_threads(&conn).unwrap();
        let threads: Vec<i64> = conn
            .prepare("SELECT thread_id FROM messages ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(&threads[..4], &[1, 1, 1, 1]);
        assert_eq!(threads[4], 5);
    }

    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c
    }

    #[test]
    fn subjects_compare_without_reply_marks() {
        assert_eq!(subject_key("AW: WG: Welcome to Studentlodge Bolligen"), "welcome to studentlodge bolligen");
        assert_eq!(subject_key("Re[2]: Fwd:  Payment   successful"), "payment successful");
        assert_eq!(subject_key("TR : Facture"), "facture");
        assert_eq!(subject_key("Meeting: 10:00 tomorrow"), "meeting: 10:00 tomorrow", "a colon in the subject itself stays");
        assert!(is_reply_subject("AW: Shipment enrolment confirmation"));
        assert!(!is_reply_subject("Shipment enrolment confirmation"));
    }

    fn mail(c: &Connection, mid: &str, subject: &str, date: i64, irt: &str) -> i64 {
        mail_from(c, mid, subject, date, irt, "lodge@x.example")
    }
    fn mail_from(c: &Connection, mid: &str, subject: &str, date: i64, irt: &str, from: &str) -> i64 {
        insert_message(c, &NewMessage { folder_id: 1, account_id: 1, message_id: mid.into(), in_reply_to: irt.into(), subject: subject.into(), date,
            from_addr: from.into(), to: "me@x.example".into(), ..Default::default() }).unwrap()
    }
    fn thread(c: &Connection, id: i64) -> i64 {
        c.query_row("SELECT thread_id FROM messages WHERE id=?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn conversations_follow_subjects_like_gmail() {
        let c = mem();
        c.execute("INSERT INTO accounts(id,name,kind) VALUES(1,'a','imap')", []).unwrap();
        c.execute("INSERT INTO folders(id,account_id,name,role) VALUES(1,1,'Inbox','inbox')", []).unwrap();
        let day = 86_400_000;
        // history arrives newest first: the replies come before the first email
        let r2 = mail(&c, "<r2@x>", "AW: WG: Welcome to Studentlodge", 10 * day, "");
        let r1 = mail(&c, "<r1@x>", "WG: Welcome to Studentlodge", 9 * day, "");
        let first = mail(&c, "<w@x>", "Welcome to Studentlodge", 8 * day, "");
        assert_eq!(thread(&c, r1), thread(&c, r2));
        assert_eq!(thread(&c, first), thread(&c, r2), "the first email joins its replies");
        // a new email with the same subject (not a reply) stays on its own, and so does a reply a year later
        let again = mail(&c, "<n@x>", "Welcome to Studentlodge", 20 * day, "");
        assert_ne!(thread(&c, again), thread(&c, first));
        let late = mail(&c, "<l@x>", "Re: Welcome to Studentlodge", 400 * day, "");
        assert_ne!(thread(&c, late), thread(&c, first));
        // same subject, but nobody in common: two separate conversations
        let h1 = mail_from(&c, "<h1@x>", "Re: Hello", 30 * day, "", "ana@a.example");
        let h2 = mail_from(&c, "<h2@x>", "Re: Hello", 31 * day, "", "bo@b.example");
        c.execute("UPDATE messages SET to_addrs='' WHERE id IN (?1,?2)", params![h1, h2]).unwrap();
        assert_ne!(thread(&c, h1), thread(&c, h2));
        // the same grouping comes out of the repair pass
        c.execute("UPDATE messages SET thread_id=id", []).unwrap();
        repair_threads(&c).unwrap();
        assert_eq!(thread(&c, first), thread(&c, r2));
        assert_ne!(thread(&c, late), thread(&c, first));
        assert_ne!(thread(&c, h1), thread(&c, h2));
        // a Gmail account follows Gmail's own conversation numbers in the end
        c.execute("UPDATE messages SET gm_thrid=CASE WHEN id IN (?1,?2) THEN 77 ELSE 88 END", params![first, again]).unwrap();
        apply_gmail_threads(&c, 1).unwrap();
        assert_eq!(thread(&c, first), thread(&c, again), "Gmail put these two together");
        assert_eq!(thread(&c, r1), thread(&c, late));
        assert_ne!(thread(&c, first), thread(&c, r1));
    }

    #[test]
    fn pictures_inside_the_text_are_found() {
        let c = mem();
        c.execute("INSERT INTO accounts(id,name,kind) VALUES(1,'a','imap')", []).unwrap();
        c.execute("INSERT INTO folders(id,account_id,name,role) VALUES(1,1,'Inbox','inbox')", []).unwrap();
        let raw = b"From: Shop <news@shop.example>\r\nTo: me@x.example\r\nSubject: Logo\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/related; boundary=\"B\"\r\n\r\n--B\r\nContent-Type: text/html\r\n\r\n<p>Hi <img src=\"cid:logo@shop\"></p>\r\n\
--B\r\nContent-Type: image/png\r\nContent-ID: <logo@shop>\r\nContent-Disposition: inline; filename=\"logo.png\"\r\nContent-Transfer-Encoding: base64\r\n\r\n\
iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==\r\n--B--\r\n";
        let nm = crate::net::parse_raw(raw, 1, 1).unwrap();
        let id = insert_message(&c, &nm).unwrap();
        let m = full_message(&c, id).unwrap();
        assert!(m.body_html.contains("cid:logo@shop"));
        assert_eq!(m.attachments.len(), 1);
        assert_eq!(m.attachments[0].content_id, "logo@shop");
    }

    #[test]
    fn fresh_database_gets_defaults_once() {
        let c = mem();
        ensure_defaults(&c).unwrap();
        ensure_defaults(&c).unwrap();
        assert_eq!(records(&c, "tag").unwrap().len(), 5);
        assert_eq!(records(&c, "book").unwrap().len(), 2);
        assert_eq!(records(&c, "calendar").unwrap().len(), 1);
    }

    #[test]
    fn sample_data_is_removed_and_user_data_kept() {
        let c = mem();
        c.execute("INSERT INTO accounts(name,email,full_name,kind,in_host,in_port,out_host,out_port,username,check_on_start,sort_order,created) VALUES('Sam','sam@tamurt.example','Sam','demo','h',993,'h',465,'u',0,0,0)", []).unwrap();
        let demo = c.last_insert_rowid();
        c.execute("INSERT INTO accounts(name,email,full_name,kind,in_host,in_port,out_host,out_port,username,check_on_start,sort_order,created) VALUES('Me','me@gmail.com','Me','imap','imap.gmail.com',993,'smtp.gmail.com',465,'me',0,1,0)", []).unwrap();
        let real = c.last_insert_rowid();
        let f = create_folder(&c, demo, None, "Inbox", "inbox", "").unwrap();
        c.execute("INSERT INTO messages(folder_id,account_id) VALUES(?1,?2)", params![f, demo]).ok();
        let work = save_record(&c, &Record { id: 0, kind: "calendar".into(), parent_id: 0, data: serde_json::json!({"name": "Work", "color": "#e07b00"}) }).unwrap();
        save_record(&c, &Record { id: 0, kind: "event".into(), parent_id: work, data: serde_json::json!({"title": "Dentist"}) }).unwrap();
        save_record(&c, &Record { id: 0, kind: "event".into(), parent_id: 0, data: serde_json::json!({"title": "My own meeting"}) }).unwrap();
        save_record(&c, &Record { id: 0, kind: "contact".into(), parent_id: 0, data: serde_json::json!({"email": "priya@northwind-studio.example"}) }).unwrap();
        save_record(&c, &Record { id: 0, kind: "contact".into(), parent_id: 0, data: serde_json::json!({"email": "friend@gmail.com"}) }).unwrap();

        remove_demo_data(&c).unwrap();

        let kinds: Vec<String> = accounts(&c).unwrap().into_iter().map(|a| a.kind).collect();
        assert!(!kinds.contains(&"demo".to_string()));
        assert!(accounts(&c).unwrap().iter().any(|a| a.id == real));
        let n = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(n("SELECT COUNT(*) FROM folders WHERE account_id NOT IN (SELECT id FROM accounts)"), 0);
        assert_eq!(n("SELECT COUNT(*) FROM records WHERE kind='contact'"), 1);
        assert_eq!(n("SELECT COUNT(*) FROM records WHERE kind='event'"), 1);
        assert_eq!(n("SELECT COUNT(*) FROM records WHERE kind='calendar'"), 0);
        // runs only once
        save_record(&c, &Record { id: 0, kind: "contact".into(), parent_id: 0, data: serde_json::json!({"email": "test@site.example"}) }).unwrap();
        remove_demo_data(&c).unwrap();
        assert_eq!(n("SELECT COUNT(*) FROM records WHERE kind='contact'"), 2);
    }
}

#[cfg(test)]
mod open_tests {
    #[test]
    fn opening_waits_for_someone_who_is_writing() {
        let path = std::env::temp_dir().join(format!("tamurt-open-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        // not in WAL mode yet, and in the middle of a change
        let w = rusqlite::Connection::open(&path).unwrap();
        w.execute_batch("CREATE TABLE t (x); BEGIN IMMEDIATE; INSERT INTO t VALUES (1);").unwrap();
        let p = path.clone();
        let opener = std::thread::spawn(move || super::open(&p).map(|c| c.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap()));
        std::thread::sleep(std::time::Duration::from_millis(300));
        w.execute_batch("COMMIT").unwrap();
        drop(w);
        assert_eq!(opener.join().unwrap(), Ok(1));
        let _ = std::fs::remove_file(&path);
    }
}
