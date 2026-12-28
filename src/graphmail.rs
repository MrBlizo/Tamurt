//! Work and school mail through Microsoft Graph, for organisations that switched IMAP off, and
//! mailboxes that several people share. Such an account is an "imap" account for the rest of
//! Tamurt; net.rs hands its work to this file (`is_graph`).
//!
//! - A folder's `remote_path` is the folder's Graph id.
//! - Graph names emails by long texts. The table `graph_ids` gives each one a number, which
//!   stands in `remote_uid` where IMAP has its own. The names are asked for as "immutable", so
//!   an email keeps its number when it moves.
//! - `graph_state` keeps where each folder's list of changes ("delta") was left.

use crate::db::{self, err, Account, NewMessage, R};
use crate::net::Incoming;
use base64::Engine;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::time::{Duration, Instant};

pub const HOST: &str = "graph.microsoft.com";
/// Tests talk to a server of their own on this computer.
#[cfg(any(test, feature = "e2e"))]
const TEST_HOST: &str = "graph.test";
/// What the browser sign-in asks for (net.rs, "microsoft-mail").
pub const SCOPE: &str = "openid email offline_access https://graph.microsoft.com/Mail.ReadWrite https://graph.microsoft.com/Mail.Send https://graph.microsoft.com/People.Read";
/// The same with the mailboxes other people share with this account.
pub const SHARED_SCOPE: &str = "openid email offline_access https://graph.microsoft.com/Mail.ReadWrite https://graph.microsoft.com/Mail.Send https://graph.microsoft.com/People.Read https://graph.microsoft.com/Mail.ReadWrite.Shared https://graph.microsoft.com/Mail.Send.Shared";

const PAGE: usize = 100;
const PAGES_PER_ROUND: usize = 10;
const BODIES_PER_ROUND: usize = 1500;
const BODY_TIME: Duration = Duration::from_secs(10);
/// Graph takes 4 MB in one request, and the email travels in base64.
const ONE_REQUEST: usize = 2_900_000;
const SMALL_FILE: usize = 2_900_000;
/// Uploads go in pieces, each a multiple of 320 KiB.
const PIECE: usize = 320 * 1024 * 10;
const FIELDS: &str = "internetMessageId,subject,from,sender,toRecipients,ccRecipients,replyTo,sentDateTime,receivedDateTime,isRead,flag,importance,hasAttachments,conversationId,isDraft,bodyPreview,changeKey";

pub fn is_graph(acc: &Account) -> bool {
    #[cfg(any(test, feature = "e2e"))]
    if acc.in_host == TEST_HOST {
        return true;
    }
    acc.in_host == HOST
}

/// A mailbox that others share with the person (support@, info@), read with their own sign-in.
pub fn is_shared(acc: &Account) -> bool {
    is_graph(acc) && acc.in_security == "shared"
}

pub fn migrate(c: &Connection) -> R<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS graph_ids (uid INTEGER PRIMARY KEY AUTOINCREMENT, account_id INTEGER NOT NULL, gid TEXT NOT NULL, seen INTEGER NOT NULL DEFAULT 0, stamp TEXT NOT NULL DEFAULT '', UNIQUE(account_id, gid));
         CREATE TABLE IF NOT EXISTS graph_state (account_id INTEGER NOT NULL, folder TEXT NOT NULL, link TEXT NOT NULL, PRIMARY KEY(account_id, folder));",
    )
    .map_err(err)
}

/// Forgets the names of an account that is removed.
pub fn forget(c: &Connection, account_id: i64) -> R<()> {
    c.execute("DELETE FROM graph_ids WHERE account_id=?1", [account_id]).map_err(err)?;
    c.execute("DELETE FROM graph_state WHERE account_id=?1", [account_id]).map_err(err)?;
    Ok(())
}

// ---------------------------------------------------------------- talking to Graph

pub(crate) fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn root(acc: &Account) -> String {
    #[cfg(any(test, feature = "e2e"))]
    if acc.in_host == TEST_HOST {
        return format!("http://127.0.0.1:{}/v1.0", acc.in_port);
    }
    let _ = acc;
    format!("https://{HOST}/v1.0")
}

/// "/me", or the shared mailbox.
fn who(acc: &Account) -> String {
    if is_shared(acc) { format!("/users/{}", enc(&acc.email)) } else { "/me".into() }
}

struct Reply {
    status: u16,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }
}

struct Graph<'a> {
    conn: &'a Connection,
    acc: &'a Account,
    agent: ureq::Agent,
    token: std::cell::RefCell<String>,
}

fn words(status: u16, v: &Value) -> String {
    let code = v["error"]["code"].as_str().unwrap_or("");
    let text = v["error"]["message"].as_str().unwrap_or("").trim();
    match (status, code) {
        (401, _) => "Microsoft wants you to sign in again (Settings > Accounts > Sign in).".into(),
        (403, _) if text.is_empty() || code == "ErrorAccessDenied" => "Microsoft doesn't allow this for your account. Your organisation may have to approve it.".into(),
        (404, "MailboxNotEnabledForRESTAPI") | (404, "MailboxNotHostedInExchangeOnline") => "This account has no Microsoft 365 mailbox.".into(),
        _ if text.is_empty() => format!("Microsoft answered with error {status}."),
        _ => format!("Microsoft says: {text}"),
    }
}

fn read(r: ureq::Response) -> R<Reply> {
    let status = r.status();
    let mut body = vec![];
    r.into_reader().take(200_000_000).read_to_end(&mut body).map_err(err)?;
    Ok(Reply { status, body })
}

/// One request; waits when Microsoft asks for it (too many requests).
fn ask(agent: &ureq::Agent, token: &str, method: &str, url: &str, kind: &str, body: Option<&[u8]>, slow: bool) -> R<Reply> {
    let mut tries = 0;
    loop {
        let mut r = agent.request(method, url).set("Prefer", &format!("IdType=\"ImmutableId\", odata.maxpagesize={PAGE}"));
        if !token.is_empty() {
            r = r.set("Authorization", &format!("Bearer {token}"));
        }
        // the usual 8 seconds are for a short answer, not for an email with files
        r = r.timeout(Duration::from_secs(if slow { 300 } else { 30 }));
        let got = match body {
            Some(b) => r.set("Content-Type", kind).send_bytes(b),
            None if method == "GET" || method == "DELETE" => r.call(),
            None => r.set("Content-Length", "0").send_bytes(&[]),
        };
        match got {
            Ok(r) => return read(r),
            Err(ureq::Error::Status(s, r)) => {
                let wait = r.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(2);
                tries += 1;
                if matches!(s, 429 | 503 | 504) && tries <= 4 && wait <= 60 {
                    std::thread::sleep(Duration::from_secs(wait.max(1)));
                    continue;
                }
                return read(r);
            }
            Err(e) => return Err(format!("No connection to Microsoft: {e}")),
        }
    }
}

impl<'a> Graph<'a> {
    fn new(conn: &'a Connection, acc: &'a Account) -> R<Self> {
        Ok(Graph { conn, acc, agent: crate::net::agent()?, token: std::cell::RefCell::new(token(conn, acc)?) })
    }

    /// `path` below the mailbox ("/mailFolders"), or a whole address that Graph gave.
    fn url(&self, path: &str) -> String {
        if path.starts_with("http") { path.to_string() } else { format!("{}{}{path}", root(self.acc), who(self.acc)) }
    }

    fn send(&self, method: &str, path: &str, kind: &str, body: Option<&[u8]>, slow: bool) -> R<Reply> {
        let url = self.url(path);
        // the token only ever goes to Microsoft
        if !url.starts_with(&root(self.acc)) {
            return Err("Microsoft sent an address that Tamurt doesn't trust.".into());
        }
        let r = ask(&self.agent, &self.token.borrow(), method, &url, kind, body, slow)?;
        if r.status != 401 {
            return Ok(r);
        }
        self.conn.execute("UPDATE accounts SET oauth_expiry=0 WHERE id=?1", [self.acc.id]).map_err(err)?;
        *self.token.borrow_mut() = token(self.conn, self.acc)?;
        ask(&self.agent, &self.token.borrow(), method, &url, kind, body, slow)
    }

    fn get(&self, path: &str) -> R<Value> {
        let r = self.send("GET", path, "", None, false)?;
        if r.status < 300 { Ok(r.json()) } else { Err(words(r.status, &r.json())) }
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> R<Value> {
        let text = body.map(|b| b.to_string());
        let r = self.send(method, path, "application/json", text.as_ref().map(|t| t.as_bytes()), text.as_ref().is_some_and(|t| t.len() > 200_000))?;
        if r.status < 300 { Ok(r.json()) } else { Err(words(r.status, &r.json())) }
    }

    /// Several small requests in one: (method, path below the mailbox, body). Answers in the same order.
    fn batch(&self, list: &[(&str, String, Option<Value>)]) -> R<Vec<(u16, Value)>> {
        let mut out = vec![(0u16, Value::Null); list.len()];
        let mut todo: Vec<usize> = (0..list.len()).collect();
        for round in 0..5 {
            let mut again = vec![];
            for part in todo.chunks(20) {
                let requests: Vec<Value> = part
                    .iter()
                    .map(|&i| {
                        let (m, p, b) = &list[i];
                        let mut r = json!({ "id": i.to_string(), "method": m, "url": format!("{}{p}", who(self.acc)), "headers": { "Prefer": "IdType=\"ImmutableId\"" } });
                        if let Some(b) = b {
                            r["body"] = b.clone();
                            r["headers"]["Content-Type"] = json!("application/json");
                        }
                        r
                    })
                    .collect();
                let url = format!("{}/$batch", root(self.acc));
                let v = self.call("POST", &url, Some(&json!({ "requests": requests })))?;
                for a in v["responses"].as_array().into_iter().flatten() {
                    let Some(i) = a["id"].as_str().and_then(|s| s.parse::<usize>().ok()).filter(|i| *i < list.len()) else { continue };
                    let status = a["status"].as_u64().unwrap_or(0) as u16;
                    if matches!(status, 429 | 503 | 504) && round < 4 {
                        again.push(i);
                    }
                    out[i] = (status, a["body"].clone());
                }
            }
            if again.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_secs(2 << round));
            todo = again;
        }
        Ok(out)
    }

    /// Every page of a list.
    fn all(&self, path: &str) -> R<Vec<Value>> {
        let (mut out, mut next) = (vec![], Some(path.to_string()));
        while let Some(p) = next.take() {
            let mut v = self.get(&p)?;
            if let Some(Value::Array(a)) = v.get_mut("value").map(Value::take) {
                out.extend(a);
            }
            next = v["@odata.nextLink"].as_str().map(String::from);
            if out.len() > 20_000 {
                break;
            }
        }
        Ok(out)
    }
}

pub fn token(conn: &Connection, acc: &Account) -> R<String> {
    #[cfg(any(test, feature = "e2e"))]
    if acc.in_host == TEST_HOST {
        return Ok("test".into());
    }
    crate::net::access_token(conn, acc)
}

// ---------------------------------------------------------------- numbers for Graph's names

fn number(c: &Connection, account: i64, gid: &str) -> R<i64> {
    c.execute("INSERT OR IGNORE INTO graph_ids(account_id,gid) VALUES(?1,?2)", params![account, gid]).map_err(err)?;
    c.query_row("SELECT uid FROM graph_ids WHERE account_id=?1 AND gid=?2", params![account, gid], |r| r.get(0)).map_err(err)
}

fn name_of(c: &Connection, account: i64, uid: i64) -> Option<String> {
    c.query_row("SELECT gid FROM graph_ids WHERE uid=?1 AND account_id=?2", params![uid, account], |r| r.get(0)).ok()
}

impl Graph<'_> {
    /// Graph's names for (folder, number). A negative number is an email that was just moved:
    /// it is looked for by its Message-ID.
    fn names(&self, items: &[(String, i64)]) -> R<Vec<String>> {
        let mut out = vec![];
        for (folder, u) in items {
            if *u > 0 {
                out.extend(name_of(self.conn, self.acc.id, *u));
                continue;
            }
            let Ok(mid) = self.conn.query_row("SELECT message_id FROM messages WHERE id=?1", [-u], |r| r.get::<_, String>(0)) else { continue };
            out.extend(self.by_message_id(folder, &mid)?);
        }
        let mut seen = HashSet::new();
        out.retain(|g| seen.insert(g.clone()));
        Ok(out)
    }

    fn by_message_id(&self, folder: &str, mid: &str) -> R<Vec<String>> {
        if mid.is_empty() {
            return Ok(vec![]);
        }
        let found = self.all(&format!("/messages?$select=id,parentFolderId&$filter={}", enc(&format!("internetMessageId eq '{}'", mid.replace('\'', "''")))))?;
        Ok(found.iter().filter(|v| folder.is_empty() || v["parentFolderId"].as_str() == Some(folder)).filter_map(|v| v["id"].as_str().map(String::from)).collect())
    }
}

// ---------------------------------------------------------------- folders

struct Dir {
    id: String,
    parent: String,
    name: String,
    role: &'static str,
}

const ROLES: [(&str, &str); 6] = [("inbox", "inbox"), ("drafts", "drafts"), ("sentitems", "sent"), ("deleteditems", "trash"), ("junkemail", "junk"), ("archive", "archive")];
/// Outlook's own folders that only add clutter.
const HIDDEN: [&str; 4] = ["conversationhistory", "syncissues", "outbox", "searchfolders"];

fn dirs(g: &Graph) -> R<Vec<Dir>> {
    let known: Vec<(&str, String, Option<Value>)> = ROLES.iter().map(|r| r.0).chain(HIDDEN).map(|n| ("GET", format!("/mailFolders/{n}?$select=id"), None)).collect();
    let answers = g.batch(&known)?;
    if answers[0].0 != 200 {
        return Err(words(answers[0].0, &answers[0].1));
    }
    let id = |k: usize| answers[k].1["id"].as_str().filter(|_| answers[k].0 == 200).map(String::from);
    let roles: HashMap<String, &'static str> = (0..ROLES.len()).filter_map(|k| Some((id(k)?, ROLES[k].1))).collect();
    let hidden: HashSet<String> = (ROLES.len()..known.len()).filter_map(id).collect();
    let mut out: Vec<Dir> = vec![];
    let mut todo = vec![String::new()];
    while let Some(parent) = todo.pop() {
        let below = if parent.is_empty() { String::new() } else { format!("/{}/childFolders", enc(&parent)) };
        for v in g.all(&format!("/mailFolders{below}?$top=100&$select=id,displayName,childFolderCount"))? {
            let Some(id) = v["id"].as_str().map(String::from).filter(|i| !hidden.contains(i)) else { continue };
            if v["childFolderCount"].as_i64().unwrap_or(0) > 0 {
                todo.push(id.clone());
            }
            out.push(Dir { role: roles.get(&id).copied().unwrap_or(""), parent: parent.clone(), name: v["displayName"].as_str().unwrap_or("Folder").into(), id });
        }
    }
    Ok(out)
}

/// Brings the list of folders in line; returns (id here, Graph's id, role), the Inbox first.
fn folders(g: &Graph) -> R<Vec<(i64, String, &'static str)>> {
    let (c, a) = (g.conn, g.acc.id);
    let list = dirs(g)?;
    // `dirs` lists parents before what is in them
    let mut here: HashMap<String, i64> = HashMap::new();
    let mut out = vec![];
    for d in &list {
        let parent = here.get(&d.parent).copied();
        let name = if d.role == "inbox" { "Inbox" } else { d.name.as_str() };
        let old: Option<i64> = c.query_row("SELECT id FROM folders WHERE account_id=?1 AND remote_path=?2", params![a, d.id], |r| r.get(0)).optional().map_err(err)?;
        let id = match old {
            Some(id) => {
                c.execute("UPDATE folders SET name=?2, parent_id=?3 WHERE id=?1 AND (name<>?2 OR parent_id IS NOT ?3)", params![id, name, parent]).map_err(err)?;
                id
            }
            None => {
                // the empty folder of the same kind, made when the account was added
                let adopt: Option<i64> = if d.role.is_empty() { None } else { c.query_row("SELECT id FROM folders WHERE account_id=?1 AND role=?2 AND remote_path=''", params![a, d.role], |r| r.get(0)).ok() };
                match adopt {
                    Some(id) => {
                        c.execute("UPDATE folders SET remote_path=?2, name=?3 WHERE id=?1", params![id, d.id, name]).map_err(err)?;
                        id
                    }
                    None => db::create_folder(c, a, parent, name, d.role, &d.id)?,
                }
            }
        };
        here.insert(d.id.clone(), id);
        out.push((id, d.id.clone(), d.role));
    }
    // gone at Microsoft: gone here too, unless Tamurt still holds an email that isn't there yet
    let mine: Vec<(i64, String)> = {
        let mut st = c.prepare("SELECT id, remote_path FROM folders WHERE account_id=?1 AND remote_path<>''").map_err(err)?;
        let v = st.query_map([a], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.flatten().collect();
        v
    };
    for (id, gid) in mine.into_iter().filter(|(_, g)| !here.contains_key(g)) {
        let waiting: i64 = c.query_row("SELECT COUNT(*) FROM messages WHERE folder_id=?1 AND remote_uid=0", [id], |r| r.get(0)).unwrap_or(0);
        if waiting == 0 {
            c.execute("UPDATE folders SET parent_id=NULL WHERE parent_id=?1", [id]).map_err(err)?;
            c.execute("DELETE FROM messages WHERE folder_id=?1", [id]).map_err(err)?;
            c.execute("DELETE FROM folders WHERE id=?1", [id]).map_err(err)?;
            c.execute("DELETE FROM graph_state WHERE account_id=?1 AND folder=?2", params![a, gid]).map_err(err)?;
        }
    }
    let rank = |r: &str| match r { "inbox" => 0, "sent" => 1, "drafts" => 2, "" => 3, "archive" => 4, _ => 5 };
    out.sort_by_key(|(_, _, r)| rank(r));
    Ok(out)
}

// ---------------------------------------------------------------- emails

fn person(v: &Value) -> (String, String) {
    let s = |k: &str| v["emailAddress"][k].as_str().unwrap_or("").trim().to_string();
    let (n, a) = (s("name"), s("address"));
    (if n.eq_ignore_ascii_case(&a) { String::new() } else { n }, a)
}

fn people(v: &Value) -> String {
    v.as_array().into_iter().flatten().map(person).filter(|p| !p.1.is_empty()).map(|(n, a)| if n.is_empty() { a } else { format!("{n} <{a}>") }).collect::<Vec<_>>().join(", ")
}

fn ms(v: &Value) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(v.as_str()?).ok().map(|d| d.timestamp_millis())
}

/// A stable number for a conversation, like Gmail's.
fn talk(id: &str) -> i64 {
    use sha2::Digest;
    let h = sha2::Sha256::digest(id.as_bytes());
    let mut b = [0u8; 8];
    b.copy_from_slice(&h[..8]);
    (i64::from_be_bytes(b) & i64::MAX).max(1)
}

fn to_new(v: &Value, folder: i64, account: i64, uid: i64) -> NewMessage {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let (from_name, from_addr) = person(if v["from"].is_object() { &v["from"] } else { &v["sender"] });
    NewMessage {
        folder_id: folder,
        account_id: account,
        message_id: s("internetMessageId"),
        from_name,
        from_addr,
        to: people(&v["toRecipients"]),
        cc: people(&v["ccRecipients"]),
        reply_to: people(&v["replyTo"]),
        subject: s("subject"),
        date: ms(&v["sentDateTime"]).or_else(|| ms(&v["receivedDateTime"])).unwrap_or_else(db::now_ms),
        body_text: s("bodyPreview"),
        read: v["isRead"].as_bool().unwrap_or(true),
        starred: v["flag"]["flagStatus"] == "flagged",
        priority: match v["importance"].as_str() { Some("high") => 1, Some("low") => 5, _ => 3 },
        remote_uid: uid,
        ..Default::default()
    }
}

#[derive(Default)]
struct Round {
    fresh: Vec<i64>,
    changed: bool,
    more: bool,
    /// names that left this folder; whether they are deleted or moved shows only after every folder
    left: Vec<String>,
}

struct Place<'a> {
    fid: i64,
    gid: &'a str,
    role: &'a str,
}

/// One entry of a folder's list of changes.
fn apply(tx: &Connection, account: i64, p: &Place, v: &Value, turn: i64, first: bool, out: &mut Round) -> R<()> {
    let Some(gid) = v["id"].as_str() else { return Ok(()) };
    if v.get("@removed").is_some() {
        out.left.push(gid.into());
        return Ok(());
    }
    let uid = number(tx, account, gid)?;
    let stamp = v["changeKey"].as_str().unwrap_or("");
    let before: String = tx.query_row("SELECT stamp FROM graph_ids WHERE uid=?1", [uid], |r| r.get(0)).map_err(err)?;
    tx.execute("UPDATE graph_ids SET seen=?2, stamp=CASE WHEN ?3='' THEN stamp ELSE ?3 END WHERE uid=?1", params![uid, turn, stamp]).map_err(err)?;
    let old: Option<(i64, i64, bool, bool)> = tx
        .query_row("SELECT id, folder_id, is_read, starred FROM messages WHERE account_id=?1 AND remote_uid=?2", params![account, uid], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0, r.get::<_, i64>(3)? != 0)))
        .optional()
        .map_err(err)?;
    if let Some((id, folder, read, star)) = old {
        if folder != p.fid {
            tx.execute("UPDATE messages SET folder_id=?2 WHERE id=?1", params![id, p.fid]).map_err(err)?;
            out.changed = true;
        }
        let now_read = v["isRead"].as_bool().unwrap_or(read);
        let now_star = v["flag"]["flagStatus"].as_str().map_or(star, |f| f == "flagged");
        if (now_read, now_star) != (read, star) {
            tx.execute("UPDATE messages SET is_read=?2, starred=?3 WHERE id=?1", params![id, now_read as i64, now_star as i64]).map_err(err)?;
            out.changed = true;
        }
        // a draft that was written further in another app
        if v["isDraft"] == true && !before.is_empty() && before != stamp && v["subject"].is_string() {
            let n = to_new(v, p.fid, account, uid);
            tx.execute("UPDATE messages SET subject=?2, to_addrs=?3, cc_addrs=?4, body_state=0, compose_meta='' WHERE id=?1", params![id, n.subject, n.to, n.cc]).map_err(err)?;
            out.changed = true;
        }
        return Ok(());
    }
    if v["internetMessageId"].is_null() && v["subject"].is_null() && v["from"].is_null() {
        return Ok(()); // only a flag of an email that isn't here
    }
    let n = to_new(v, p.fid, account, uid);
    // an email that Tamurt put or sent here itself: it only learns its number
    let mut mine: Option<i64> = if n.message_id.is_empty() { None } else {
        tx.query_row("SELECT id FROM messages WHERE folder_id=?1 AND message_id=?2 AND remote_uid=0", params![p.fid, n.message_id], |r| r.get(0)).optional().map_err(err)?
    };
    if mine.is_none() && p.role == "sent" {
        // Microsoft may give a sent email a Message-ID of its own
        mine = tx
            .query_row(
                "SELECT id FROM messages WHERE folder_id=?1 AND remote_uid=0 AND subject=?2 AND abs(date-?3)<600000 ORDER BY abs(date-?3) LIMIT 1",
                params![p.fid, n.subject, n.date],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
    }
    if let Some(id) = mine {
        tx.execute("UPDATE messages SET remote_uid=?2 WHERE id=?1", params![id, uid]).map_err(err)?;
        return Ok(());
    }
    // moved in Tamurt a moment ago, and Microsoft hasn't heard of it yet: not a second copy
    if !n.message_id.is_empty() && tx.query_row("SELECT 1 FROM messages WHERE account_id=?1 AND message_id=?2 AND remote_uid=0 LIMIT 1", params![account, n.message_id], |_| Ok(())).optional().map_err(err)?.is_some() {
        return Ok(());
    }
    let id = db::insert_message(tx, &n)?;
    let conversation = v["conversationId"].as_str().map_or(0, talk);
    tx.execute("UPDATE messages SET body_state=0, has_attachments=?2, gm_thrid=?3 WHERE id=?1", params![id, (v["hasAttachments"] == true) as i64, conversation]).map_err(err)?;
    if !n.message_id.is_empty() {
        tx.execute(
            "UPDATE messages SET tags=COALESCE((SELECT o.tags FROM messages o WHERE o.message_id=messages.message_id AND o.account_id=messages.account_id AND o.id<>messages.id AND o.tags<>'' LIMIT 1), tags) WHERE id=?1 AND tags=''",
            [id],
        )
        .map_err(err)?;
    }
    if !n.read && !first {
        out.fresh.push(id);
    }
    out.changed = true;
    Ok(())
}

fn link(c: &Connection, account: i64, folder: &str) -> Option<String> {
    c.query_row("SELECT link FROM graph_state WHERE account_id=?1 AND folder=?2", params![account, folder], |r| r.get(0)).ok()
}

fn sync_folder(g: &Graph, p: &Place) -> R<Round> {
    let (c, a) = (g.conn, g.acc.id);
    let mut out = Round::default();
    let (mut turn, mut complete): (i64, bool) = c.query_row("SELECT modseq, complete FROM folders WHERE id=?1", [p.fid], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0))).map_err(err)?;
    let mut url = link(c, a, p.gid);
    let mut pages = 0;
    loop {
        let start = url.is_none();
        if start {
            // from the beginning: every email seen on the way gets this turn's number
            turn += 1;
            complete = false;
            c.execute("UPDATE folders SET modseq=?2, complete=0 WHERE id=?1", params![p.fid, turn]).map_err(err)?;
        }
        let here = url.take().unwrap_or_else(|| format!("/mailFolders/{}/messages/delta?$select={FIELDS}&$orderby={}", enc(p.gid), enc("receivedDateTime desc")));
        let r = g.send("GET", &here, "", None, true)?;
        let v = r.json();
        if r.status >= 300 {
            let code = v["error"]["code"].as_str().unwrap_or("");
            if !start && (r.status == 410 || code.to_ascii_lowercase().contains("syncstate") || code == "resyncRequired") {
                // Microsoft forgot where Tamurt was: once more from the beginning
                c.execute("DELETE FROM graph_state WHERE account_id=?1 AND folder=?2", params![a, p.gid]).map_err(err)?;
                continue;
            }
            return Err(words(r.status, &v));
        }
        let next = v["@odata.nextLink"].as_str();
        let done = v["@odata.deltaLink"].as_str();
        let tx = c.unchecked_transaction().map_err(err)?;
        for m in v["value"].as_array().into_iter().flatten() {
            apply(&tx, a, p, m, turn, !complete, &mut out)?;
        }
        if let Some(l) = next.or(done) {
            tx.execute("INSERT OR REPLACE INTO graph_state(account_id,folder,link) VALUES(?1,?2,?3)", params![a, p.gid, l]).map_err(err)?;
        }
        if done.is_some() && !complete {
            // what was here and didn't come by any more is gone
            let n = tx
                .execute("DELETE FROM messages WHERE folder_id=?1 AND remote_uid>0 AND remote_uid IN (SELECT uid FROM graph_ids WHERE account_id=?2 AND seen<?3)", params![p.fid, a, turn])
                .map_err(err)?;
            out.changed |= n > 0;
            tx.execute("UPDATE folders SET complete=1 WHERE id=?1", [p.fid]).map_err(err)?;
        }
        tx.commit().map_err(err)?;
        pages += 1;
        match next {
            Some(n) if pages < PAGES_PER_ROUND => url = Some(n.into()),
            Some(_) => {
                out.more = true;
                return Ok(out);
            }
            None => return Ok(out),
        }
    }
}

/// Emails that left a folder and turned up in no other one.
fn clear(c: &Connection, account: i64, left: &[(i64, String)]) -> R<HashSet<i64>> {
    let mut touched = HashSet::new();
    for (fid, gid) in left {
        let n = c
            .execute("DELETE FROM messages WHERE folder_id=?1 AND remote_uid=(SELECT uid FROM graph_ids WHERE account_id=?2 AND gid=?3)", params![fid, account, gid])
            .map_err(err)?;
        if n > 0 {
            touched.insert(*fid);
        }
    }
    Ok(touched)
}

pub fn sync(conn: &Connection, acc: &Account, on_folder: &mut dyn FnMut(i64)) -> R<Incoming> {
    let g = Graph::new(conn, acc)?;
    let mut out = Incoming { ids: vec![], errors: vec![], changed: vec![], more: false };
    let mut left = vec![];
    for (fid, gid, role) in folders(&g)? {
        match sync_folder(&g, &Place { fid, gid: &gid, role }) {
            Ok(r) => {
                out.ids.extend(r.fresh);
                out.more |= r.more;
                left.extend(r.left.into_iter().map(|l| (fid, l)));
                if r.changed {
                    out.changed.push(fid);
                    on_folder(fid);
                }
            }
            Err(e) => out.errors.push(e),
        }
    }
    if out.errors.is_empty() {
        for f in clear(conn, acc.id, &left)? {
            out.changed.push(f);
            on_folder(f);
        }
    } else {
        // a folder could not be read: an email that moved there would look deleted. Those lists are
        // asked for from the beginning next time.
        let mut st = conn.prepare("DELETE FROM graph_state WHERE account_id=?1 AND folder=(SELECT remote_path FROM folders WHERE id=?2)").map_err(err)?;
        for f in left.iter().map(|l| l.0).collect::<HashSet<_>>() {
            st.execute(params![acc.id, f]).map_err(err)?;
        }
        out.errors.dedup();
    }
    if db::apply_gmail_threads(conn, acc.id)? > 0 {
        on_folder(0);
    }
    if acc.focused {
        if let Some(inbox) = db::folder_by_role(conn, acc.id, "inbox")? {
            if let Err(e) = crate::focused::sync(conn, acc, inbox) {
                eprintln!("focused inbox: {e}");
            }
        }
    }
    let (n, more) = bodies(&g, BODIES_PER_ROUND)?;
    out.more |= more;
    if n > 0 {
        on_folder(0);
    }
    Ok(out)
}

fn inbox(conn: &Connection, acc: &Account) -> Option<(i64, String)> {
    conn.query_row("SELECT id, remote_path FROM folders WHERE account_id=?1 AND role='inbox' AND remote_path<>''", [acc.id], |r| Ok((r.get(0)?, r.get(1)?))).ok()
}

pub fn sync_inbox(conn: &Connection, acc: &Account) -> R<Incoming> {
    let Some((fid, gid)) = inbox(conn, acc) else { return Ok(Incoming { ids: vec![], errors: vec![], changed: vec![], more: true }) };
    let g = Graph::new(conn, acc)?;
    let r = sync_folder(&g, &Place { fid, gid: &gid, role: "inbox" })?;
    // Moved or deleted? Only the full round knows. A moved email comes back from its new folder
    // then; what it had here (tags, a pin) goes along when it stays until that round.
    if !r.left.is_empty() {
        for l in &r.left {
            conn.execute("INSERT OR REPLACE INTO graph_state(account_id,folder,link) VALUES(?1,?2,'left')", params![acc.id, format!("left:{fid}:{l}")]).map_err(err)?;
        }
        settle(&g)?;
    }
    db::apply_gmail_threads(conn, acc.id)?;
    let list: Vec<(i64, i64)> = r.fresh.iter().filter_map(|id| conn.query_row("SELECT id, remote_uid FROM messages WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).ok()).collect();
    if let Err(e) = fill(&g, &list, Duration::from_secs(20)) {
        eprintln!("new emails' text: {e}");
    }
    Ok(Incoming { ids: r.fresh, errors: vec![], changed: if r.changed || !r.left.is_empty() { vec![fid] } else { vec![] }, more: r.more })
}

/// Emails that left the Inbox between two full rounds: each one is asked for by name.
fn settle(g: &Graph) -> R<()> {
    let rows: Vec<String> = {
        let mut st = g.conn.prepare("SELECT folder FROM graph_state WHERE account_id=?1 AND folder LIKE 'left:%'").map_err(err)?;
        let v = st.query_map([g.acc.id], |r| r.get(0)).map_err(err)?.flatten().collect();
        v
    };
    for part in rows.chunks(20) {
        let split = |k: &String| k.splitn(3, ':').nth(2).unwrap_or("").to_string();
        let asks: Vec<_> = part.iter().map(|k| ("GET", format!("/messages/{}?$select=id,parentFolderId", enc(&split(k))), None)).collect();
        for (k, (status, v)) in part.iter().zip(g.batch(&asks)?) {
            let uid = number(g.conn, g.acc.id, &split(k))?;
            let from: i64 = k.split(':').nth(1).and_then(|f| f.parse().ok()).unwrap_or(0);
            let to = v["parentFolderId"].as_str().and_then(|p| g.conn.query_row("SELECT id FROM folders WHERE account_id=?1 AND remote_path=?2", params![g.acc.id, p], |r| r.get::<_, i64>(0)).ok());
            match to {
                Some(to) if status == 200 => g.conn.execute("UPDATE messages SET folder_id=?3 WHERE folder_id=?1 AND remote_uid=?2", params![from, uid, to]).map_err(err)?,
                _ if status == 200 || status == 404 => g.conn.execute("DELETE FROM messages WHERE folder_id=?1 AND remote_uid=?2", params![from, uid]).map_err(err)?,
                _ => continue,
            };
            g.conn.execute("DELETE FROM graph_state WHERE account_id=?1 AND folder=?2", params![g.acc.id, k]).map_err(err)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- whole emails

fn raw_by_name(agent: &ureq::Agent, token: &str, base: &str, gid: &str) -> R<Vec<u8>> {
    let r = ask(agent, token, "GET", &format!("{base}/messages/{}/$value", enc(gid)), "", None, true)?;
    if r.status >= 300 {
        return Err(if r.status == 404 { "gone".into() } else { words(r.status, &r.json()) });
    }
    Ok(r.body)
}

/// Downloads emails (id here, number), four at a time: Graph allows no more for one mailbox.
fn fill(g: &Graph, list: &[(i64, i64)], time: Duration) -> R<usize> {
    let start = Instant::now();
    let base = format!("{}{}", root(g.acc), who(g.acc));
    let mut n = 0;
    for part in list.chunks(4) {
        if start.elapsed() > time {
            break;
        }
        let names: Vec<(i64, String)> = part.iter().filter_map(|(id, uid)| Some((*id, name_of(g.conn, g.acc.id, *uid)?))).collect();
        let (agent, token, base) = (&g.agent, &g.token.borrow().clone(), &base);
        let got: Vec<(i64, R<Vec<u8>>)> = std::thread::scope(|s| {
            let jobs: Vec<_> = names.iter().map(|(id, gid)| (*id, s.spawn(move || raw_by_name(agent, token, base, gid)))).collect();
            jobs.into_iter().map(|(id, j)| (id, j.join().unwrap_or_else(|_| Err("stopped".into())))).collect()
        });
        for (id, raw) in got {
            match raw {
                Ok(raw) => {
                    if let Some(m) = crate::net::parse_raw(&raw, 0, g.acc.id) {
                        db::fill_body(g.conn, id, &m)?;
                        n += 1;
                    }
                }
                Err(e) if e == "gone" => {} // the next round takes it away
                Err(e) => return Err(e),
            }
        }
    }
    Ok(n)
}

fn bodies(g: &Graph, budget: usize) -> R<(usize, bool)> {
    let days = db::get_setting(g.conn, "sync.bodyDays").and_then(|v| v.as_i64()).unwrap_or(90);
    let since = if days <= 0 { 0 } else { db::now_ms() - days * 86_400_000 };
    let rows: Vec<(i64, i64)> = {
        let mut st = g
            .conn
            .prepare(
                "SELECT m.id, m.remote_uid FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.account_id=?1 AND m.body_state=0 AND m.remote_uid>0 AND f.remote_path<>'' AND m.date>=?2
                 ORDER BY CASE f.role WHEN 'inbox' THEN 0 WHEN 'sent' THEN 1 WHEN 'drafts' THEN 2 WHEN 'archive' THEN 4 ELSE 3 END, m.date DESC LIMIT ?3",
            )
            .map_err(err)?;
        let v = st.query_map(params![g.acc.id, since, budget as i64], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.flatten().collect();
        v
    };
    let n = fill(g, &rows, BODY_TIME)?;
    // n>0: emails that Microsoft doesn't hand over must not keep the round going for ever
    Ok((n, n > 0 && (n < rows.len() || rows.len() == budget)))
}

/// The email's source, without keeping it (the space cleaner and exports use this).
pub fn raw(conn: &Connection, acc: &Account, uid: i64) -> R<Option<Vec<u8>>> {
    let g = Graph::new(conn, acc)?;
    let Some(gid) = name_of(conn, acc.id, uid) else { return Ok(None) };
    let r = g.send("GET", &format!("/messages/{}/$value", enc(&gid)), "", None, true)?;
    match r.status {
        s if s < 300 => Ok(Some(r.body)),
        404 => Ok(None),
        s => Err(words(s, &r.json())),
    }
}

pub fn fetch_now(conn: &Connection, acc: &Account, id: i64, uid: i64) -> R<()> {
    let raw = raw(conn, acc, uid)?.ok_or("Microsoft didn't send this email. It may have been deleted or moved.")?;
    db::fill_body(conn, id, &crate::net::parse_raw(&raw, 0, acc.id).ok_or("This email could not be read.")?)
}

pub fn fetch_many(conn: &Connection, acc: &Account, list: &[(i64, i64)]) -> R<()> {
    fill(&Graph::new(conn, acc)?, list, Duration::from_secs(600)).map(|_| ())
}

/// Waits for news in the Inbox. Graph has no open line for apps on a computer, so Tamurt asks
/// for the list of changes, which is one short question when nothing happened.
pub fn wait(conn: &Connection, acc: &Account, max: Duration, stop: &dyn Fn() -> bool) -> R<bool> {
    let generation = crate::net::wake_generation();
    let end = Instant::now() + max;
    let every = Duration::from_secs(if cfg!(target_os = "android") { 60 } else { 25 });
    let every = if cfg!(test) { Duration::from_millis(300) } else { every };
    loop {
        let next = (Instant::now() + every).min(end);
        while Instant::now() < next {
            std::thread::sleep(Duration::from_millis(100).min(every));
            if crate::net::wake_generation() != generation {
                return Ok(true);
            }
        }
        if stop() || Instant::now() >= end {
            return Ok(false);
        }
        let Some(l) = inbox(conn, acc).and_then(|(_, gid)| link(conn, acc.id, &gid)) else { return Ok(true) };
        let v = Graph::new(conn, acc)?.get(&l)?;
        if v["value"].as_array().is_some_and(|a| !a.is_empty()) {
            return Ok(true);
        }
    }
}

// ---------------------------------------------------------------- changes made in Tamurt

fn first_problem(answers: &[(u16, Value)]) -> R<()> {
    // 404: it is gone already, which is no reason to complain
    match answers.iter().find(|a| a.0 >= 300 && a.0 != 404) {
        Some((s, v)) => Err(words(*s, v)),
        None => Ok(()),
    }
}

pub fn push(conn: &Connection, acc: &Account, items: &[(String, i64)], op: &str) -> R<()> {
    let g = Graph::new(conn, acc)?;
    let names = g.names(items)?;
    let change = match op {
        "read" => json!({ "isRead": true }),
        "unread" => json!({ "isRead": false }),
        "star" => json!({ "flag": { "flagStatus": "flagged" } }),
        "unstar" => json!({ "flag": { "flagStatus": "notFlagged" } }),
        "delete" => {
            let list: Vec<_> = names.iter().map(|n| ("POST", format!("/messages/{}/permanentDelete", enc(n)), None)).collect();
            let answers = g.batch(&list)?;
            // a server that doesn't know "for good" deletes the usual way
            let rest: Vec<_> = names.iter().zip(&answers).filter(|(_, a)| matches!(a.0, 400 | 405 | 501)).map(|(n, _)| ("DELETE", format!("/messages/{}", enc(n)), None)).collect();
            if !rest.is_empty() {
                return first_problem(&g.batch(&rest)?);
            }
            return first_problem(&answers);
        }
        _ => return Ok(()),
    };
    let list: Vec<_> = names.iter().map(|n| ("PATCH", format!("/messages/{}", enc(n)), Some(change.clone()))).collect();
    first_problem(&g.batch(&list)?)
}

fn move_or_copy(conn: &Connection, acc: &Account, items: &[(String, i64)], dest: &str, what: &str) -> R<()> {
    let items: Vec<(String, i64)> = items.iter().filter(|(p, u)| !p.is_empty() && *u != 0 && p != dest).cloned().collect();
    if items.is_empty() || dest.is_empty() {
        return Ok(());
    }
    let g = Graph::new(conn, acc)?;
    let list: Vec<_> = g.names(&items)?.iter().map(|n| ("POST", format!("/messages/{}/{what}", enc(n)), Some(json!({ "destinationId": dest })))).collect();
    first_problem(&g.batch(&list)?)
}

pub fn move_to(conn: &Connection, acc: &Account, items: &[(String, i64)], dest: &str) -> R<()> {
    move_or_copy(conn, acc, items, dest, "move")
}

pub fn copy_to(conn: &Connection, acc: &Account, items: &[(String, i64)], dest: &str) -> R<()> {
    move_or_copy(conn, acc, items, dest, "copy")
}

pub fn create_folder(conn: &Connection, acc: &Account, parent: &str, name: &str) -> R<String> {
    let below = if parent.is_empty() { String::new() } else { format!("/{}/childFolders", enc(parent)) };
    let v = Graph::new(conn, acc)?.call("POST", &format!("/mailFolders{below}"), Some(&json!({ "displayName": name })))?;
    v["id"].as_str().map(String::from).ok_or_else(|| "Microsoft didn't make the folder.".into())
}

/// A folder keeps its id when it gets another name or place.
pub fn change_folder(conn: &Connection, acc: &Account, folder: &str, new_parent: Option<&str>, name: &str) -> R<()> {
    let g = Graph::new(conn, acc)?;
    match new_parent {
        Some(p) => g.call("POST", &format!("/mailFolders/{}/move", enc(folder)), Some(&json!({ "destinationId": if p.is_empty() { "msgfolderroot" } else { p } })))?,
        None => g.call("PATCH", &format!("/mailFolders/{}", enc(folder)), Some(&json!({ "displayName": name })))?,
    };
    Ok(())
}

/// Deletes folders, the deepest first; their emails go to Deleted Items before.
pub fn delete_folders(conn: &Connection, acc: &Account, folders: &[String], trash: &str) -> R<()> {
    let g = Graph::new(conn, acc)?;
    for f in folders {
        if !trash.is_empty() && trash != f {
            loop {
                let part = g.get(&format!("/mailFolders/{}/messages?$top=100&$select=id", enc(f)))?;
                let list: Vec<_> = part["value"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()).map(|n| ("POST", format!("/messages/{}/move", enc(n)), Some(json!({ "destinationId": trash })))).collect();
                if list.is_empty() {
                    break;
                }
                first_problem(&g.batch(&list)?)?;
            }
        }
        g.call("DELETE", &format!("/mailFolders/{}", enc(f)), None)?;
        conn.execute("DELETE FROM graph_state WHERE account_id=?1 AND folder=?2", params![acc.id, f]).map_err(err)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- writing

type File = (String, String, Vec<u8>, String);

/// An email's source as Graph's own form, with its files apart.
/// `finished`: it is no draft (a copy that goes into a folder).
fn to_json(raw: &[u8], finished: bool) -> R<(Value, Vec<File>)> {
    use mail_parser::MimeHeaders;
    let m = mail_parser::MessageParser::default().parse(raw).ok_or("This email could not be read.")?;
    let list = |a: Option<&mail_parser::Address>| -> Vec<Value> {
        a.map(|a| a.iter().filter_map(|x| Some(json!({ "emailAddress": { "name": x.name().unwrap_or(x.address()?), "address": x.address()? } }))).collect()).unwrap_or_default()
    };
    let html = m.html_body.iter().any(|p| m.parts.get(*p).is_some_and(|p| p.is_text_html()));
    let body = if html { m.body_html(0) } else { m.body_text(0) }.map(|s| s.to_string()).unwrap_or_default();
    let mut v = json!({
        "subject": m.subject().unwrap_or(""), "body": { "contentType": if html { "html" } else { "text" }, "content": body },
        "toRecipients": list(m.to()), "ccRecipients": list(m.cc()), "bccRecipients": list(m.bcc()), "replyTo": list(m.reply_to()), "isRead": true,
    });
    if let Some(f) = list(m.from()).pop() {
        v["from"] = f.clone();
        if finished {
            v["sender"] = f;
        }
    }
    if let Some(id) = m.message_id() {
        v["internetMessageId"] = json!(format!("<{id}>"));
    }
    match m.header_raw("X-Priority").and_then(|p| p.trim().chars().next()) {
        Some('1' | '2') => v["importance"] = json!("high"),
        Some('4' | '5') => v["importance"] = json!("low"),
        _ => {}
    }
    // which email it answers, so it joins the conversation in other apps too
    let mut props = vec![];
    if let Some(r) = m.in_reply_to().as_text() {
        props.push(json!({ "id": "String 0x1042", "value": format!("<{r}>") }));
    }
    if finished {
        props.push(json!({ "id": "Integer 0x0E07", "value": "1" }));
        if let Some(d) = m.date().and_then(|d| chrono::DateTime::from_timestamp(d.to_timestamp(), 0)) {
            let d = d.format("%Y-%m-%dT%H:%M:%SZ").to_string();
            props.push(json!({ "id": "SystemTime 0x0039", "value": d }));
            props.push(json!({ "id": "SystemTime 0x0E06", "value": d }));
        }
    }
    if !props.is_empty() {
        v["singleValueExtendedProperties"] = json!(props);
    }
    let files = m
        .attachments()
        .map(|p| {
            let kind = p.content_type().map(|t| format!("{}/{}", t.ctype(), t.subtype().unwrap_or("octet-stream"))).unwrap_or_else(|| "application/octet-stream".into());
            let data = match &p.body {
                mail_parser::PartType::Message(i) => i.raw_message.to_vec(),
                _ => p.contents().to_vec(),
            };
            (p.attachment_name().unwrap_or(if kind == "message/rfc822" { "email.eml" } else { "file" }).to_string(), kind, data, p.content_id().unwrap_or("").trim_matches(['<', '>']).to_string())
        })
        .collect();
    Ok((v, files))
}

fn small(f: &File) -> Value {
    let mut v = json!({ "@odata.type": "#microsoft.graph.fileAttachment", "name": f.0, "contentType": f.1, "contentBytes": base64::engine::general_purpose::STANDARD.encode(&f.2) });
    if !f.3.is_empty() {
        v["contentId"] = json!(f.3);
        v["isInline"] = json!(true);
    }
    v
}

fn is_signed(raw: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&raw[..raw.len().min(16_000)]).to_ascii_lowercase();
    head.contains("multipart/signed") || head.contains("multipart/encrypted") || head.contains("pkcs7-mime")
}

impl Graph<'_> {
    /// Puts an email that is too large for one request into a folder, file by file.
    fn build(&self, folder: &str, raw: &[u8], finished: bool) -> R<Value> {
        let (mut v, files) = to_json(raw, finished)?;
        let (mut later, mut room) = (vec![], SMALL_FILE);
        let mut now = vec![];
        for f in &files {
            if f.2.len() <= room && f.2.len() <= SMALL_FILE {
                room -= f.2.len();
                now.push(small(f));
            } else {
                later.push(f);
            }
        }
        if !now.is_empty() {
            v["attachments"] = json!(now);
        }
        let made = self.call("POST", &format!("/mailFolders/{}/messages", enc(folder)), Some(&v))?;
        let id = made["id"].as_str().ok_or("Microsoft didn't keep the email.")?.to_string();
        for f in later {
            if let Err(e) = self.attach(&id, f) {
                let _ = self.call("DELETE", &format!("/messages/{}", enc(&id)), None);
                return Err(format!("{}: {e}", f.0));
            }
        }
        Ok(made)
    }

    fn attach(&self, id: &str, f: &File) -> R<()> {
        if f.2.len() <= SMALL_FILE {
            return self.call("POST", &format!("/messages/{}/attachments", enc(id)), Some(&small(f))).map(|_| ());
        }
        let mut item = json!({ "attachmentType": "file", "name": f.0, "size": f.2.len(), "contentType": f.1 });
        if !f.3.is_empty() {
            item["contentId"] = json!(f.3);
            item["isInline"] = json!(true);
        }
        let s = self.call("POST", &format!("/messages/{}/attachments/createUploadSession", enc(id)), Some(&json!({ "AttachmentItem": item })))?;
        let url = s["uploadUrl"].as_str().ok_or("Microsoft didn't take the file.")?;
        let mut at = 0;
        while at < f.2.len() {
            let part = &f.2[at..(at + PIECE).min(f.2.len())];
            // this address carries its own key: the sign-in must not go along
            let r = self
                .agent
                .put(url)
                .timeout(Duration::from_secs(300))
                .set("Content-Range", &format!("bytes {at}-{}/{}", at + part.len() - 1, f.2.len()))
                .set("Content-Type", "application/octet-stream")
                .send_bytes(part);
            match r {
                Ok(_) => at += part.len(),
                Err(ureq::Error::Status(s, r)) => return Err(words(s, &r.into_json().unwrap_or_default())),
                Err(e) => return Err(err(e)),
            }
        }
        Ok(())
    }

    fn mime(&self, path: &str, raw: &[u8]) -> R<Value> {
        let b = base64::engine::general_purpose::STANDARD.encode(raw);
        let r = self.send("POST", path, "text/plain", Some(b.as_bytes()), true)?;
        if r.status < 300 { Ok(r.json()) } else { Err(words(r.status, &r.json())) }
    }
}

/// Puts a finished email into a folder (a copy from another account, or from an old mail file).
pub fn append(conn: &Connection, acc: &Account, folder: &str, raw: &[u8]) -> R<()> {
    Graph::new(conn, acc)?.build(folder, raw, true).map(|_| ())
}

/// Sends an email; Microsoft keeps the copy in Sent Items itself.
pub fn send(conn: &Connection, acc: &Account, email: &lettre::Message) -> R<()> {
    let g = Graph::new(conn, acc)?;
    let raw = with_hidden(&email.formatted(), email.envelope().to().iter().map(|a| a.to_string()).collect());
    if raw.len() <= ONE_REQUEST {
        return g.mime("/sendMail", &raw).map(|_| ());
    }
    if is_signed(&raw) {
        return Err("Signed and encrypted emails can be at most 3 MB on this kind of account.".into());
    }
    let v = g.build("drafts", &raw, false)?;
    let id = v["id"].as_str().unwrap_or("");
    g.call("POST", &format!("/messages/{}/send", enc(id)), None).map(|_| ())
}

/// Hidden recipients (Bcc) are not in the email's source, but Graph reads them from there.
fn with_hidden(raw: &[u8], all: Vec<String>) -> Vec<u8> {
    let open: HashSet<String> = mail_parser::MessageParser::default()
        .parse(raw)
        .map(|m| [m.to(), m.cc()].into_iter().flatten().flat_map(|a| a.iter().filter_map(|x| x.address().map(str::to_lowercase)).collect::<Vec<_>>()).collect())
        .unwrap_or_default();
    let hidden: Vec<String> = all.into_iter().filter(|a| !open.contains(&a.to_lowercase())).collect();
    if hidden.is_empty() {
        return raw.to_vec();
    }
    let mut out = format!("Bcc: {}\r\n", hidden.join(",\r\n ")).into_bytes();
    out.extend_from_slice(raw);
    out
}

/// Puts a draft there, in place of the version before. Returns its number.
pub fn put_draft(conn: &Connection, acc: &Account, folder: &str, old: Option<&str>, raw: &[u8]) -> R<Option<u32>> {
    let g = Graph::new(conn, acc)?;
    let before = match old.filter(|m| !m.is_empty()) {
        Some(mid) => g.by_message_id(folder, mid)?,
        None => vec![],
    };
    let v = if raw.len() <= ONE_REQUEST { g.mime(&format!("/mailFolders/{}/messages", enc(folder)), raw)? } else { g.build(folder, raw, false)? };
    let list: Vec<_> = before.iter().map(|n| ("DELETE", format!("/messages/{}", enc(n)), None)).collect();
    if !list.is_empty() {
        first_problem(&g.batch(&list)?)?;
    }
    let Some(gid) = v["id"].as_str() else { return Ok(None) };
    let uid = number(conn, acc.id, gid)?;
    conn.execute("UPDATE graph_ids SET stamp=?2 WHERE uid=?1", params![uid, v["changeKey"].as_str().unwrap_or("")]).map_err(err)?;
    Ok(u32::try_from(uid).ok())
}

pub fn drop_draft(conn: &Connection, acc: &Account, folder: &str, message_id: &str) -> R<()> {
    let g = Graph::new(conn, acc)?;
    let list: Vec<_> = g.by_message_id(folder, message_id)?.iter().map(|n| ("DELETE", format!("/messages/{}", enc(n)), None)).collect();
    if list.is_empty() { Ok(()) } else { first_problem(&g.batch(&list)?) }
}

// ---------------------------------------------------------------- looking for things

/// Emails that hold the words, by their numbers here.
pub fn search(conn: &Connection, acc: &Account, text: &str) -> R<Vec<i64>> {
    let clean: String = text.chars().filter(|c| !c.is_control() && !matches!(c, '"' | '\\' | '\'')).collect();
    if clean.trim().is_empty() {
        return Ok(vec![]);
    }
    let v = Graph::new(conn, acc)?.get(&format!("/messages?$select=id&$top=250&$search={}", enc(&format!("\"{}\"", clean.trim()))))?;
    let mut st = conn.prepare("SELECT m.id FROM messages m JOIN graph_ids g ON g.uid=m.remote_uid AND g.account_id=m.account_id WHERE g.account_id=?1 AND g.gid=?2").map_err(err)?;
    Ok(v["value"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()).filter_map(|gid| st.query_row(params![acc.id, gid], |r| r.get(0)).ok()).collect())
}

/// People at the person's organisation, and those they write with: (name, address, what they do).
pub fn directory(conn: &Connection, acc: &Account, text: &str) -> R<Vec<(String, String, String)>> {
    let clean: String = text.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '.' | '@' | '_')).collect();
    if clean.trim().chars().count() < 2 {
        return Ok(vec![]);
    }
    let v = Graph::new(conn, acc)?.get(&format!("{}/me/people?$top=12&$select=displayName,scoredEmailAddresses,jobTitle,department&$search={}", root(acc), enc(&format!("\"{}\"", clean.trim()))))?;
    Ok(v["value"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let s = |k: &str| p[k].as_str().unwrap_or("").trim().to_string();
            let mail = p["scoredEmailAddresses"].as_array()?.iter().find_map(|a| a["address"].as_str()).filter(|a| a.contains('@'))?.to_string();
            let what = [s("jobTitle"), s("department")].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(", ");
            Some((s("displayName"), mail, what))
        })
        .collect())
}

/// Whether the mailbox can be read: how many folders it has.
pub fn check(conn: &Connection, acc: &Account) -> R<usize> {
    let g = Graph::new(conn, acc)?;
    let v = g.get("/mailFolders?$top=100&$select=id")?;
    Ok(v["value"].as_array().map_or(0, Vec::len))
}
