//! The Microsoft 365 engine (graphmail.rs) against a small stand-in for Microsoft Graph that
//! runs inside the test: folders, lists of changes, moves, sending and uploads.

use crate::db::{self, Account};
use crate::net;
use base64::Engine;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Box365 {
    folders: BTreeMap<String, (String, String)>, // id: (name, parent)
    mails: BTreeMap<String, (String, Value, Vec<u8>)>, // id: (folder, fields, source)
    /// what happened, in order: (folder, email, it left)
    log: Vec<(String, String, bool)>,
    next: usize,
    sent: Vec<Vec<u8>>,
    busy: usize,
    forget: bool,
    puts: Vec<usize>,
    asked: Vec<String>,
}

const KNOWN: [&str; 6] = ["inbox", "drafts", "sentitems", "deleteditems", "junkemail", "archive"];

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

impl Box365 {
    fn new() -> Self {
        let mut b = Box365::default();
        for (k, n) in KNOWN.iter().zip(["Posteingang", "Entwürfe", "Gesendet", "Gelöscht", "Junk", "Archiv"]) {
            b.folders.insert(k.to_string(), (n.to_string(), String::new()));
        }
        b.folders.insert("f==proj/1".into(), ("Projects".into(), String::new()));
        b.folders.insert("f-sub".into(), ("Alpha".into(), "f==proj/1".into()));
        b
    }
    fn put(&mut self, folder: &str, raw: &[u8], draft: bool) -> String {
        self.next += 1;
        let id = format!("AAk{}=", self.next);
        let m = mail_parser::MessageParser::default().parse(raw).unwrap();
        let who = |a: Option<&mail_parser::Address>| -> Vec<Value> { a.map(|a| a.iter().map(|x| json!({"emailAddress": {"name": x.name().or(x.address()), "address": x.address()}})).collect()).unwrap_or_default() };
        let v = json!({
            "id": id, "internetMessageId": m.message_id().map(|i| format!("<{i}>")), "subject": m.subject(), "from": who(m.from()).first(), "toRecipients": who(m.to()), "ccRecipients": who(m.cc()), "replyTo": [],
            "sentDateTime": m.date().map(|d| chrono::DateTime::from_timestamp(d.to_timestamp(), 0).unwrap().format("%Y-%m-%dT%H:%M:%SZ").to_string()), "isRead": draft, "flag": {"flagStatus": "notFlagged"}, "importance": "normal",
            "hasAttachments": m.attachment_count() > 0, "conversationId": format!("c-{}", m.subject().unwrap_or("").trim_start_matches("Re: ")), "isDraft": draft, "bodyPreview": "preview", "changeKey": format!("k{}", self.next), "parentFolderId": folder,
        });
        self.mails.insert(id.clone(), (folder.into(), v, raw.to_vec()));
        self.log.push((folder.into(), id.clone(), false));
        id
    }
    fn touch(&mut self, id: &str) {
        self.next += 1;
        let k = format!("k{}", self.next);
        let m = self.mails.get_mut(id).unwrap();
        m.1["changeKey"] = json!(k);
        self.log.push((m.0.clone(), id.into(), false));
    }
    fn go(&mut self, id: &str, to: &str) {
        let m = self.mails.get_mut(id).unwrap();
        self.log.push((m.0.clone(), id.into(), true));
        m.0 = to.into();
        m.1["parentFolderId"] = json!(to);
        self.touch(id);
    }
    fn del(&mut self, id: &str) -> bool {
        let Some(m) = self.mails.remove(id) else { return false };
        self.log.push((m.0, id.into(), true));
        true
    }

    /// `path` after /me or /users/x, decoded.
    fn answer(&mut self, port: u16, method: &str, path: &str, query: &str, body: &[u8]) -> (u16, Value, Vec<u8>) {
        self.asked.push(format!("{method} {path}"));
        let ok = |v: Value| (200, v, vec![]);
        let none = (404, json!({"error": {"code": "ErrorItemNotFound", "message": "The specified object was not found in the store."}}), vec![]);
        let v: Value = serde_json::from_slice(body).unwrap_or_default();
        let q = |k: &str| query.split('&').find_map(|p| p.strip_prefix(&format!("{k}=")).map(String::from));
        let p: Vec<String> = path.trim_start_matches('/').split('/').map(|s| undo(s)).collect();
        let p: Vec<&str> = p.iter().map(|s| s.as_str()).collect();
        let list = |b: &Box365, parent: &str| -> Value {
            json!({"value": b.folders.iter().filter(|(_, f)| f.1 == parent).map(|(id, f)| json!({"id": id, "displayName": f.0, "childFolderCount": b.folders.values().filter(|c| &c.1 == id).count()})).collect::<Vec<_>>()})
        };
        match (method, p.as_slice()) {
            ("GET", ["mailFolders"]) => ok(list(self, "")),
            ("GET", ["mailFolders", id, "childFolders"]) => ok(list(self, id)),
            ("GET", ["mailFolders", id]) => if self.folders.contains_key(*id) { ok(json!({"id": id})) } else { none },
            ("POST", ["mailFolders"]) => { self.folders.insert("f-new".into(), (v["displayName"].as_str().unwrap().into(), String::new())); (201, json!({"id": "f-new"}), vec![]) }
            ("PATCH", ["mailFolders", id]) => { self.folders.get_mut(*id).unwrap().0 = v["displayName"].as_str().unwrap().into(); ok(json!({"id": id})) }
            ("DELETE", ["mailFolders", id]) => { self.folders.remove(*id); (204, Value::Null, vec![]) }
            ("GET", ["mailFolders", f, "messages"]) => ok(json!({"value": self.mails.iter().filter(|(_, m)| m.0 == *f).map(|(id, _)| json!({"id": id})).collect::<Vec<_>>()})),
            ("GET", ["mailFolders", f, "messages", "delta"]) => {
                if std::mem::take(&mut self.forget) {
                    return (410, json!({"error": {"code": "syncStateNotFound", "message": "gone"}}), vec![]);
                }
                let here = format!("http://127.0.0.1:{port}/v1.0/me/mailFolders/{}/messages/delta", crate::graphmail::enc(f));
                if let Some(t) = q("$deltatoken") {
                    let from: usize = t.parse().unwrap();
                    let mut seen = std::collections::HashSet::new();
                    let mut out: Vec<Value> = self.log[from..].iter().rev().filter(|l| l.0 == *f && seen.insert(l.1.clone())).map(|l| if l.2 { json!({"id": l.1, "@removed": {"reason": "deleted"}}) } else { self.mails.get(&l.1).map(|m| m.1.clone()).unwrap_or(json!({"id": l.1, "@removed": {"reason": "deleted"}})) }).collect();
                    out.reverse();
                    return ok(json!({"value": out, "@odata.deltaLink": format!("{here}?$deltatoken={}", self.log.len())}));
                }
                let skip: usize = q("$skiptoken").and_then(|s| s.parse().ok()).unwrap_or(0);
                let mut all: Vec<&Value> = self.mails.values().filter(|m| m.0 == *f).map(|m| &m.1).collect();
                all.sort_by_key(|m| std::cmp::Reverse(m["sentDateTime"].as_str().unwrap_or("").to_string()));
                let part: Vec<&Value> = all.iter().skip(skip).take(3).copied().collect();
                let next = if skip + 3 < all.len() { ("@odata.nextLink", format!("{here}?$skiptoken={}", skip + 3)) } else { ("@odata.deltaLink", format!("{here}?$deltatoken={}", self.log.len())) };
                let mut a = json!({ "value": part });
                a[next.0] = json!(next.1);
                ok(a)
            }
            ("POST", ["mailFolders", f, "messages"]) => {
                if v.is_object() {
                    self.next += 1;
                    let id = format!("AAj{}=", self.next);
                    let mut m = v.clone();
                    m["id"] = json!(id);
                    m["parentFolderId"] = json!(f);
                    let done = v["singleValueExtendedProperties"].as_array().is_some_and(|p| p.iter().any(|x| x["id"] == "Integer 0x0E07"));
                    m["isDraft"] = json!(!done);
                    m["changeKey"] = json!(format!("k{}", self.next));
                    self.mails.insert(id.clone(), (f.to_string(), m, vec![]));
                    self.log.push((f.to_string(), id.clone(), false));
                    return (201, json!({"id": id}), vec![]);
                }
                let id = self.put(f, &b64().decode(body).unwrap(), true);
                (201, json!({"id": id, "changeKey": self.mails[&id].1["changeKey"]}), vec![])
            }
            ("POST", ["messages", id, "attachments", "createUploadSession"]) => (201, json!({"uploadUrl": format!("http://127.0.0.1:{port}/upload/{id}")}), vec![]),
            ("POST", ["messages", id, "send"]) => { let m = self.mails.remove(*id).unwrap(); self.sent.push(m.1.to_string().into_bytes()); (202, Value::Null, vec![]) }
            ("POST", ["sendMail"]) => { let raw = b64().decode(body).unwrap(); self.put("sentitems", &raw, false); self.sent.push(raw); (202, Value::Null, vec![]) }
            ("GET", ["messages"]) => {
                let f = undo(&q("$filter").unwrap_or_default().replace('+', " "));
                let mid = f.strip_prefix("internetMessageId eq '").and_then(|s| s.strip_suffix('\'')).map(String::from);
                let word = undo(&q("$search").unwrap_or_default()).trim_matches('"').to_lowercase();
                ok(json!({"value": self.mails.values().filter(|m| mid.as_deref().is_some_and(|i| m.1["internetMessageId"] == i) || (!word.is_empty() && String::from_utf8_lossy(&m.2).to_lowercase().contains(&word))).map(|m| json!({"id": m.1["id"], "parentFolderId": m.0})).collect::<Vec<_>>()}))
            }
            ("GET", ["messages", id, "$value"]) => match self.mails.get(*id) { Some(m) => (200, Value::Null, m.2.clone()), None => none },
            ("GET", ["messages", id]) => match self.mails.get(*id) { Some(m) => ok(json!({"id": id, "parentFolderId": m.0})), None => none },
            ("PATCH", ["messages", id]) => {
                if !self.mails.contains_key(*id) { return none; }
                for (k, x) in v.as_object().unwrap() { self.mails.get_mut(*id).unwrap().1[k] = x.clone(); }
                self.touch(id);
                ok(json!({"id": id}))
            }
            ("POST", ["messages", id, "move"]) => { if !self.mails.contains_key(*id) { return none; } self.go(id, v["destinationId"].as_str().unwrap()); (201, json!({"id": id}), vec![]) }
            ("POST", ["messages", id, "copy"]) => { let raw = self.mails[*id].2.clone(); self.put(v["destinationId"].as_str().unwrap(), &raw, false); (201, Value::Null, vec![]) }
            // this server doesn't know deleting for good
            ("POST", ["messages", _, "permanentDelete"]) => (405, json!({"error": {"code": "x", "message": "x"}}), vec![]),
            ("DELETE", ["messages", id]) => if self.del(id) { (204, Value::Null, vec![]) } else { none },
            ("GET", ["people"]) => ok(json!({"value": [{"displayName": "Jane Doe", "scoredEmailAddresses": [{"address": "jane.doe@uni.example"}], "jobTitle": "Professor", "department": "Chemistry"}, {"displayName": "Room", "scoredEmailAddresses": []}]})),
            _ => (400, json!({"error": {"code": "BadRequest", "message": format!("unknown: {method} {path}")}}), vec![]),
        }
    }
}

fn undo(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn serve(state: Arc<Mutex<Box365>>) -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let state = state.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut s = s;
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 { return; }
                    let (mut len, mut key) = (0, String::new());
                    loop {
                        let mut h = String::new();
                        r.read_line(&mut h).unwrap();
                        if h.trim().is_empty() { break; }
                        let (k, v) = h.split_once(':').unwrap();
                        match k.to_ascii_lowercase().as_str() { "content-length" => len = v.trim().parse().unwrap(), "authorization" => key = v.trim().into(), _ => {} }
                    }
                    let mut body = vec![0; len];
                    r.read_exact(&mut body).unwrap();
                    let mut w = line.split_whitespace();
                    let (method, target) = (w.next().unwrap().to_string(), w.next().unwrap().to_string());
                    let mut b = state.lock().unwrap();
                    let (status, v, raw) = if target.starts_with("/upload/") {
                        assert!(key.is_empty(), "the sign-in must not go to the upload address");
                        b.puts.push(len);
                        (200, json!({}), vec![])
                    } else if key != "Bearer test" {
                        (401, json!({}), vec![])
                    } else if b.busy > 0 {
                        b.busy -= 1;
                        (429, json!({"error": {"code": "TooManyRequests", "message": "wait"}}), vec![])
                    } else if target == "/v1.0/$batch" {
                        let reqs: Value = serde_json::from_slice(&body).unwrap();
                        let out: Vec<Value> = reqs["requests"].as_array().unwrap().iter().map(|q| {
                            let u = q["url"].as_str().unwrap();
                            let (p, query) = u.split_once('?').unwrap_or((u, ""));
                            let bd = if q["body"].is_null() { vec![] } else { q["body"].to_string().into_bytes() };
                            let (st, v, _) = b.answer(port, q["method"].as_str().unwrap(), mailbox(p), query, &bd);
                            json!({"id": q["id"], "status": st, "body": v})
                        }).collect();
                        (200, json!({ "responses": out }), vec![])
                    } else {
                        let u = target.trim_start_matches("/v1.0");
                        let (p, query) = u.split_once('?').unwrap_or((u, ""));
                        b.answer(port, &method, mailbox(p), query, &body)
                    };
                    drop(b);
                    let out = if !raw.is_empty() { raw } else if v.is_null() { vec![] } else { v.to_string().into_bytes() };
                    write!(s, "HTTP/1.1 {status} X\r\nRetry-After: 1\r\nContent-Length: {}\r\n\r\n", out.len()).unwrap();
                    s.write_all(&out).unwrap();
                }
            });
        }
    });
    port
}

fn mailbox(p: &str) -> &str {
    p.strip_prefix("/me").unwrap_or_else(|| p.strip_prefix("/users/info%40uni.example").expect("the shared mailbox"))
}

fn setup() -> (Arc<Mutex<Box365>>, Connection, Account) {
    let state = Arc::new(Mutex::new(Box365::new()));
    let port = serve(state.clone());
    let c = Connection::open_in_memory().unwrap();
    db::migrate(&c).unwrap();
    db::set_setting(&c, "sync.bodyDays", &json!(0)).unwrap();
    let id = crate::send::save_account_in(&c, &crate::send::AccountInput { name: "Work".into(), email: "me@uni.example".into(), kind: "imap".into(), in_host: "graph.test".into(), in_port: port as i64, auth: "oauth2".into(), oauth_provider: "microsoft".into(), ..Default::default() }).unwrap();
    let acc = db::account(&c, id).unwrap();
    (state, c, acc)
}

fn mail(n: usize, subject: &str) -> Vec<u8> {
    format!("From: Sender {n} <s{n}@example.org>\r\nTo: Me <me@uni.example>\r\nSubject: {subject}\r\nDate: Fri, 18 Dec 2026 10:00:{:02} +0000\r\nMessage-ID: <m{n}@example.org>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello number {n}, with a pangolin.\r\n", n % 60).into_bytes()
}

fn rows(c: &Connection, sql: &str) -> Vec<String> {
    let mut st = c.prepare(sql).unwrap();
    let v = st.query_map([], |r| r.get(0)).unwrap().flatten().collect();
    v
}

#[test]
fn a_mailbox_arrives_and_stays_the_same() {
    let (s, c, acc) = setup();
    {
        let mut b = s.lock().unwrap();
        for n in 0..8 { b.put("inbox", &mail(n, if n < 2 { "Budget" } else { "Other" }), false); }
        b.put("f-sub", &mail(20, "In a folder"), false);
        b.busy = 1; // Microsoft asks to wait once
    }
    let first = net::imap_sync(&c, &acc).unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    assert!(first.ids.is_empty(), "the mail that was there already is no news");
    assert_eq!(rows(&c, "SELECT name||':'||role FROM folders WHERE account_id=(SELECT id FROM accounts WHERE name='Work') AND remote_path<>'' ORDER BY name"), ["Alpha:", "Archiv:archive", "Entwürfe:drafts", "Gelöscht:trash", "Gesendet:sent", "Inbox:inbox", "Junk:junk", "Projects:"]);
    assert_eq!(rows(&c, "SELECT p.name FROM folders f JOIN folders p ON p.id=f.parent_id WHERE f.name='Alpha'"), ["Projects"]);
    assert_eq!(rows(&c, "SELECT COUNT(*)||'' FROM messages m JOIN folders f ON f.id=m.folder_id WHERE f.role='inbox' AND m.body_state=1 AND m.body_text LIKE '%pangolin%'"), ["8"]);
    assert_eq!(rows(&c, "SELECT DISTINCT thread_id||'' FROM messages WHERE subject='Budget'").len(), 1, "one conversation");
    assert_eq!(net::imap_sync(&c, &acc).unwrap().changed.len(), 0, "a second look changes nothing");
    // new mail, read and starred elsewhere, one deleted, one moved
    let new = {
        let mut b = s.lock().unwrap();
        let ids: Vec<String> = b.mails.iter().filter(|m| m.1 .0 == "inbox").map(|m| m.0.clone()).collect();
        b.mails.get_mut(&ids[0]).unwrap().1["isRead"] = json!(true);
        b.mails.get_mut(&ids[0]).unwrap().1["flag"]["flagStatus"] = json!("flagged");
        b.touch(&ids[0]);
        b.del(&ids[1]);
        b.go(&ids[2], "archive");
        b.put("inbox", &mail(30, "Fresh"), false)
    };
    c.execute("UPDATE messages SET tags='work' WHERE message_id='<m2@example.org>'", []).unwrap();
    let inc = net::imap_sync_inbox(&c, &acc).unwrap();
    assert_eq!(inc.ids.len(), 1, "one new email");
    assert_eq!(rows(&c, &format!("SELECT subject||' '||body_text FROM messages WHERE id={}", inc.ids[0]))[0].trim(), "Fresh Hello number 30, with a pangolin.");
    assert_eq!(rows(&c, "SELECT is_read||' '||starred FROM messages WHERE message_id='<m0@example.org>'"), ["1 1"]);
    assert_eq!(rows(&c, "SELECT COUNT(*)||'' FROM messages WHERE message_id='<m1@example.org>'"), ["0"]);
    assert_eq!(rows(&c, "SELECT f.role||' '||m.tags FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.message_id='<m2@example.org>'"), ["archive work"], "moved elsewhere: its tags stay");
    net::imap_sync(&c, &acc).unwrap();
    assert_eq!(rows(&c, "SELECT f.role FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.message_id='<m2@example.org>'"), ["archive"]);
    // Microsoft forgets where Tamurt was, and one email went meanwhile
    {
        let mut b = s.lock().unwrap();
        b.del(&new);
        b.forget = true;
    }
    net::imap_sync(&c, &acc).unwrap();
    assert_eq!(rows(&c, "SELECT COUNT(*)||'' FROM messages m JOIN folders f ON f.id=m.folder_id WHERE f.role='inbox'"), ["6"]);
    // a folder deleted elsewhere
    s.lock().unwrap().folders.remove("f-sub");
    net::imap_sync(&c, &acc).unwrap();
    assert!(rows(&c, "SELECT name FROM folders WHERE name='Alpha'").is_empty());
}

#[test]
fn what_is_done_in_tamurt_reaches_microsoft() {
    let (s, c, acc) = setup();
    let ids: Vec<String> = { let mut b = s.lock().unwrap(); (0..4).map(|n| b.put("inbox", &mail(n, "Hi"), false)).collect() };
    net::imap_sync(&c, &acc).unwrap();
    let uid = |n: usize| -> i64 { c.query_row("SELECT remote_uid FROM messages WHERE message_id=?1", [format!("<m{n}@example.org>")], |r| r.get(0)).unwrap() };
    let at = |n: usize| ("inbox".to_string(), uid(n));
    net::imap_push(&c, &acc, &[at(0), at(1)], "read").unwrap();
    net::imap_push(&c, &acc, &[at(0)], "star").unwrap();
    // moved here first, as the app does: the number is not known until Microsoft lists it again
    let archive = db::folder_by_role(&c, acc.id, "archive").unwrap().unwrap();
    let (id1, m1) = (c.query_row("SELECT id FROM messages WHERE message_id='<m1@example.org>'", [], |r| r.get::<_, i64>(0)).unwrap(), at(1));
    crate::commands::local_move(&c, id1, archive).unwrap();
    net::imap_move(&c, &acc, &[m1], "archive").unwrap();
    net::imap_push(&c, &acc, &[at(2)], "delete").unwrap();
    net::imap_copy(&c, &acc, &[at(3)], "f==proj/1").unwrap();
    {
        let b = s.lock().unwrap();
        assert_eq!((b.mails[&ids[0]].1["isRead"].clone(), b.mails[&ids[0]].1["flag"]["flagStatus"].clone()), (json!(true), json!("flagged")));
        assert_eq!(b.mails[&ids[1]].0, "archive");
        assert!(!b.mails.contains_key(&ids[2]));
        assert_eq!(b.mails.values().filter(|m| m.0 == "f==proj/1").count(), 1);
    }
    net::imap_sync(&c, &acc).unwrap();
    assert_eq!(rows(&c, "SELECT m.id||' '||f.role||' '||(m.remote_uid>0) FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.message_id='<m1@example.org>'"), [format!("{id1} archive 1")], "the same email, once");
    // by its Message-ID, while the number is not known
    c.execute("UPDATE messages SET remote_uid=0 WHERE id=?1", [id1]).unwrap();
    net::imap_push(&c, &acc, &[("archive".into(), -id1)], "unread").unwrap();
    assert_eq!(s.lock().unwrap().mails[&ids[1]].1["isRead"], false);
    // folders
    assert_eq!(net::imap_create_folder(&c, &acc, "", "Trips").unwrap(), "f-new");
    assert_eq!(net::imap_rename_folder(&c, &acc, "f-new", None, "Travel").unwrap().0, "f-new");
    net::imap_delete_folders(&c, &acc, &["f==proj/1".into()], "deleteditems").unwrap();
    let b = s.lock().unwrap();
    assert_eq!(b.folders["f-new"].0, "Travel");
    assert!(!b.folders.contains_key("f==proj/1") && b.mails.values().any(|m| m.0 == "deleteditems"));
}

#[test]
fn writing_drafts_sending_and_large_files() {
    let (s, c, acc) = setup();
    net::imap_sync(&c, &acc).unwrap();
    let (a, b2) = (mail(50, "Draft one"), mail(51, "Draft two"));
    let u = net::imap_put_draft(&c, &acc, "drafts", None, &a).unwrap().unwrap();
    assert!(u > 0);
    net::imap_put_draft(&c, &acc, "drafts", Some("<m50@example.org>"), &b2).unwrap();
    assert_eq!(s.lock().unwrap().mails.values().filter(|m| m.0 == "drafts").count(), 1, "the version before is gone");
    net::imap_drop_draft(&c, &acc, "drafts", "<m51@example.org>").unwrap();
    assert_eq!(s.lock().unwrap().mails.len(), 0);
    let write = |size: usize| {
        let part = lettre::message::Attachment::new("a.bin".into()).body(vec![7u8; size], "application/octet-stream".parse().unwrap());
        lettre::Message::builder()
            .from("Me <me@uni.example>".parse().unwrap()).to("Tom <tom@example.org>".parse().unwrap()).bcc("hidden@example.org".parse().unwrap()).subject("Plan").message_id(Some("<plan@uni.example>".into())).in_reply_to("<q@example.org>".into())
            .multipart(lettre::message::MultiPart::mixed().singlepart(lettre::message::SinglePart::html("<p>Hi</p>".to_string())).singlepart(part)).unwrap()
    };
    net::smtp_send(&c, &acc, &write(1000)).unwrap();
    {
        let b = s.lock().unwrap();
        let raw = String::from_utf8_lossy(&b.sent[0]).to_string();
        assert!(raw.starts_with("Bcc: hidden@example.org\r\n") && !raw.contains("tom@example.org,"), "{}", &raw[..200]);
    }
    // the copy that Tamurt keeps and the one Microsoft keeps are one email, even when Microsoft renames it
    let sent = db::folder_by_role(&c, acc.id, "sent").unwrap().unwrap();
    db::insert_message(&c, &db::NewMessage { folder_id: sent, account_id: acc.id, message_id: "<mine@uni.example>".into(), subject: "Plan".into(), date: db::now_ms(), read: true, ..Default::default() }).unwrap();
    net::imap_sync(&c, &acc).unwrap();
    assert_eq!(rows(&c, &format!("SELECT message_id FROM messages WHERE folder_id={sent}")), ["<plan@uni.example>"]);
    // 7 MB: in pieces
    net::smtp_send(&c, &acc, &write(7_000_000)).unwrap();
    let b = s.lock().unwrap();
    assert_eq!(b.puts.iter().sum::<usize>(), 7_000_000);
    assert!(b.puts[..b.puts.len() - 1].iter().all(|n| n % (320 * 1024) == 0));
    let v: Value = serde_json::from_slice(&b.sent[1]).unwrap();
    assert_eq!((v["bccRecipients"][0]["emailAddress"]["address"].as_str(), v["internetMessageId"].as_str(), v["singleValueExtendedProperties"][0]["value"].as_str()), (Some("hidden@example.org"), Some("<plan@uni.example>"), Some("<q@example.org>")));
}

#[test]
fn copies_from_elsewhere_searching_waiting_and_colleagues() {
    let (s, c, acc) = setup();
    net::imap_sync(&c, &acc).unwrap();
    net::imap_append(&c, &acc, "archive", &mail(60, "Old letter")).unwrap();
    {
        let b = s.lock().unwrap();
        let m = &b.mails.values().next().unwrap().1;
        assert_eq!((m["isDraft"].as_bool(), m["body"]["contentType"].as_str(), m["from"]["emailAddress"]["address"].as_str()), (Some(false), Some("text"), Some("s60@example.org")));
        assert!(m["singleValueExtendedProperties"].to_string().contains("2026-12-18T10:00:00Z"));
    }
    s.lock().unwrap().mails.clear();
    s.lock().unwrap().put("inbox", &mail(1, "One"), false);
    net::imap_sync(&c, &acc).unwrap();
    c.execute("UPDATE messages SET body_state=0, body_text='', snippet=''", []).unwrap();
    let hits = crate::search::on_server(&c, &acc, &crate::search::SearchQuery { text: "pangolin".into(), ..Default::default() }).unwrap();
    assert_eq!(hits.len(), 1);
    let id = hits[0].header.id;
    net::fetch_body_now(&c, &acc, id, std::rc::Rc::new(|_, _| {})).unwrap();
    assert_eq!(rows(&c, "SELECT body_state||'' FROM messages WHERE subject='One'"), ["1"]);
    // waiting for news
    assert!(!net::imap_idle_inbox(&c, &acc, Duration::from_millis(700), &|| false).unwrap());
    let s2 = s.clone();
    std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(300)); s2.lock().unwrap().put("inbox", &mail(2, "Two"), false); });
    assert!(net::imap_idle_inbox(&c, &acc, Duration::from_secs(20), &|| false).unwrap());
    assert_eq!(net::imap_sync_inbox(&c, &acc).unwrap().ids.len(), 1);
    assert_eq!(crate::graphmail::directory(&c, &acc, "jane").unwrap(), [("Jane Doe".to_string(), "jane.doe@uni.example".to_string(), "Professor, Chemistry".to_string())]);
    // a shared mailbox is read under its own address
    c.execute("UPDATE accounts SET in_security='shared', email='info@uni.example' WHERE id=?1", params![acc.id]).unwrap();
    let shared = db::account(&c, acc.id).unwrap();
    let e = net::imap_sync(&c, &shared).unwrap().errors;
    assert!(e.is_empty(), "{e:?}");
    // removed: nothing of it stays
    crate::send::remove_account(&c, acc.id).unwrap();
    assert_eq!(rows(&c, "SELECT COUNT(*)||'' FROM graph_ids UNION ALL SELECT COUNT(*)||'' FROM graph_state UNION ALL SELECT COUNT(*)||'' FROM messages"), ["0", "0", "0"]);
}
