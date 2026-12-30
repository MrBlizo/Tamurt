//! The hardcore test: Tamurt's mail engine against a real IMAP server.
//!
//! Start the server with `tests/dovecot/start.sh`, then run
//! `TAMURT_TEST_IMAP=127.0.0.1:10143 cargo test --bin tamurt server_tests -- --test-threads=4`.
//! Every test signs in as its own user, so tests never see each other's mail.
//! Without TAMURT_TEST_IMAP the tests are skipped (CI always sets it).

use crate::db::{self, Account};
use crate::net::{self, ImapSession};
use rusqlite::{params, Connection};
use std::time::{Duration, Instant};

fn server() -> Option<(String, i64)> {
    let v = std::env::var("TAMURT_TEST_IMAP").ok()?;
    let (h, p) = v.rsplit_once(':')?;
    Some((h.to_string(), p.parse().ok()?))
}

/// A fresh database with one IMAP account for a fresh server user.
fn setup(user: &str) -> Option<(Connection, Account)> {
    let (host, port) = server()?;
    let user = format!("{user}-{}", rand::random::<u32>());
    let c = Connection::open_in_memory().unwrap();
    db::migrate(&c).unwrap();
    // download every body in these tests (the app default keeps the last 90 days)
    db::set_setting(&c, "sync.bodyDays", &serde_json::json!(0)).unwrap();
    c.execute(
        "INSERT INTO accounts(name,email,kind,in_host,in_port,in_security,out_host,out_port,username,password,auth,check_on_start,sort_order,created)
         VALUES(?1,?2,'imap',?3,?4,'none',?3,25,?1,'secret','password',0,0,0)",
        params![user, format!("{user}@test.example"), host, port],
    )
    .unwrap();
    let id = c.last_insert_rowid();
    for role in ["inbox", "sent", "drafts", "trash", "junk", "archive"] {
        db::ensure_role_folder(&c, id, role).unwrap();
    }
    let acc = db::account(&c, id).unwrap();
    Some((c, acc))
}

macro_rules! need_server {
    ($user:expr) => {
        match setup($user) {
            Some(x) => x,
            None => {
                eprintln!("skipped: set TAMURT_TEST_IMAP to run the server tests");
                return;
            }
        }
    };
}

/// Waking up cuts every connection of the program: one test at a time does that.
static WAKES: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn admin(c: &Connection, acc: &Account) -> ImapSession {
    net::imap_connect(c, acc).expect("admin sign-in")
}

fn mail(n: usize, subject: &str) -> Vec<u8> {
    format!(
        "From: Sender {n} <sender{n}@example.org>\r\nTo: me@test.example\r\nSubject: {subject}\r\n\
         Date: Fri, 18 Dec 2026 10:{:02}:{:02} +0000\r\nMessage-ID: <m{n}.{}@example.org>\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\nBody of message {n}.\r\n",
        (n / 60) % 60,
        n % 60,
        rand::random::<u32>()
    )
    .into_bytes()
}

fn append(s: &mut ImapSession, folder: &str, raw: &[u8]) {
    s.append(folder, raw).finish().expect("append");
}

fn count(c: &Connection, acc: &Account, role: &str) -> i64 {
    c.query_row(
        "SELECT COUNT(*) FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.account_id=?1 AND f.role=?2",
        params![acc.id, role],
        |r| r.get(0),
    )
    .unwrap()
}

fn folder_count(c: &Connection, acc: &Account, path: &str) -> i64 {
    c.query_row(
        "SELECT COUNT(*) FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.account_id=?1 AND f.remote_path=?2",
        params![acc.id, path],
        |r| r.get(0),
    )
    .unwrap()
}

fn sync_until_done(c: &Connection, acc: &Account) -> usize {
    for round in 1..=50 {
        let inc = net::imap_sync(c, acc).expect("sync");
        assert!(inc.errors.is_empty(), "sync errors: {:?}", inc.errors);
        if !inc.more {
            return round;
        }
    }
    panic!("sync never finished");
}

fn uid_of(c: &Connection, acc: &Account, subject: &str) -> (i64, i64) {
    c.query_row(
        "SELECT id, remote_uid FROM messages WHERE account_id=?1 AND subject=?2",
        params![acc.id, subject],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

#[test]
fn history_comes_newest_first_headers_then_bodies() {
    let (c, acc) = need_server!("history");
    let mut a = admin(&c, &acc);
    for i in 0..1250 {
        append(&mut a, "INBOX", &mail(i, &format!("History {i}")));
    }
    let t = Instant::now();
    let first = net::imap_sync(&c, &acc).unwrap();
    let first_round = t.elapsed();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    assert!(first.more, "1250 emails cannot all come in one round");
    assert_eq!(count(&c, &acc, "inbox"), 1000, "first round lists the newest 1000");
    // the newest email is there already, the oldest not yet
    assert!(uid_of(&c, &acc, "History 1249").0 > 0);
    assert_eq!(
        c.query_row("SELECT COUNT(*) FROM messages WHERE subject='History 0'", [], |r| r.get::<_, i64>(0)).unwrap(),
        0
    );
    // history download is not "new mail"
    assert!(first.ids.is_empty(), "history must not raise notifications");
    // the newest bodies are already downloaded
    let body_state: i64 = c.query_row("SELECT body_state FROM messages WHERE subject='History 1249'", [], |r| r.get(0)).unwrap();
    assert_eq!(body_state, 1);
    eprintln!("first round with 1250 emails: {first_round:?}");
    assert!(first_round < Duration::from_secs(20), "first round too slow: {first_round:?}");

    let rounds = sync_until_done(&c, &acc);
    assert_eq!(count(&c, &acc, "inbox"), 1250);
    let missing: i64 = c.query_row("SELECT COUNT(*) FROM messages WHERE account_id=?1 AND body_state=0", [acc.id], |r| r.get(0)).unwrap();
    assert_eq!(missing, 0, "every body downloaded after {rounds} more rounds");
    let snippet: String = c.query_row("SELECT snippet FROM messages WHERE subject='History 0'", [], |r| r.get(0)).unwrap();
    assert_eq!(snippet, "Body of message 0.");
}

#[test]
fn only_mail_that_arrives_later_notifies() {
    let (c, acc) = need_server!("notify");
    let mut a = admin(&c, &acc);
    for i in 0..30 {
        append(&mut a, "INBOX", &mail(i, &format!("Before {i}")));
    }
    let first = net::imap_sync(&c, &acc).unwrap();
    assert!(first.ids.is_empty(), "mail already there when the account is added is not announced");
    append(&mut a, "INBOX", &mail(99, "Arrived later"));
    let second = net::imap_sync(&c, &acc).unwrap();
    assert_eq!(second.ids.len(), 1, "the new email is announced once");
    let third = net::imap_sync(&c, &acc).unwrap();
    assert!(third.ids.is_empty(), "and never again");
}

#[test]
fn quick_inbox_check_after_push() {
    let (c, acc) = need_server!("quick");
    let mut a = admin(&c, &acc);
    append(&mut a, "INBOX", &mail(1, "Already here"));
    sync_until_done(&c, &acc);
    append(&mut a, "INBOX", &mail(2, "Pushed in"));
    let t = Instant::now();
    let inc = net::imap_sync_inbox(&c, &acc).unwrap();
    assert_eq!(inc.ids.len(), 1);
    let snippet: String = c.query_row("SELECT snippet FROM messages WHERE id=?1", [inc.ids[0]], |r| r.get(0)).unwrap();
    assert_eq!(snippet, "Body of message 2.", "the alert has a preview at once");
    eprintln!("quick Inbox check: {:?}", t.elapsed());
    // the full round afterwards does not announce it again
    let full = net::imap_sync(&c, &acc).unwrap();
    assert!(full.ids.is_empty());
}

#[test]
fn opening_an_undownloaded_email_fetches_it() {
    let (c, acc) = need_server!("open");
    let mut a = admin(&c, &acc);
    for i in 0..3 {
        append(&mut a, "INBOX", &mail(i, &format!("Open {i}")));
    }
    net::imap_sync(&c, &acc).unwrap();
    let (id, _) = uid_of(&c, &acc, "Open 0");
    // as if the background download had not reached it yet
    c.execute("UPDATE messages SET body_state=0, body_text='', body_html='', snippet='' WHERE id=?1", [id]).unwrap();
    net::fetch_body_now(&c, &acc, id, std::rc::Rc::new(|_, _| {})).unwrap();
    let m = db::full_message(&c, id).unwrap();
    assert_eq!(m.body_text.trim(), "Body of message 0.");
    assert!(m.header.downloaded);
}

#[test]
fn a_large_email_shows_how_far_it_is_and_comes_only_once() {
    let (c, acc) = need_server!("large");
    let mut a = admin(&c, &acc);
    // 7 MB with one attachment whose bytes can be checked
    let data: Vec<u8> = (0..5_200_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let b64 = { use base64::Engine; base64::engine::general_purpose::STANDARD.encode(&data) };
    let lines: Vec<&str> = b64.as_bytes().chunks(76).map(|x| std::str::from_utf8(x).unwrap()).collect();
    let raw = format!("From: a@x.org\r\nTo: b@x.org\r\nSubject: Report\r\nMessage-ID: <large@x>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"B\"\r\n\r\n--B\r\nContent-Type: text/plain\r\n\r\nHere it is.\r\n--B\r\nContent-Type: application/octet-stream; name=\"data.xlsx\"\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename=\"data.xlsx\"\r\n\r\n{}\r\n--B--\r\n", lines.join("\r\n"));
    append(&mut a, "INBOX", raw.as_bytes());
    net::imap_sync(&c, &acc).unwrap();
    let (id, _) = uid_of(&c, &acc, "Report");
    c.execute("DELETE FROM attachments WHERE message_id=?1", [id]).unwrap();
    c.execute("UPDATE messages SET body_state=0, body_text='', body_html='', raw=NULL WHERE id=?1", [id]).unwrap();
    let seen = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let tell = { let seen = seen.clone(); move |done, all| seen.borrow_mut().push((done, all)) };
    net::fetch_body_now(&c, &acc, id, std::rc::Rc::new(tell)).unwrap();
    let steps = seen.borrow();
    assert!(steps.len() >= 2 && steps[0].0 == 0 && steps.windows(2).all(|w| w[0].0 <= w[1].0), "{steps:?}");
    assert_eq!(steps.last().unwrap().0, steps.last().unwrap().1);
    let m = db::full_message(&c, id).unwrap();
    assert_eq!((m.body_text.trim(), m.attachments.len(), m.attachments[0].filename.as_str()), ("Here it is.", 1, "data.xlsx"));
    let got: Vec<u8> = c.query_row("SELECT data FROM attachments WHERE message_id=?1", [id], |r| r.get(0)).unwrap();
    assert!(got == data, "every byte is right");
    // asked for again: it is here already, nothing is downloaded
    let again = std::rc::Rc::new(std::cell::Cell::new(0));
    let tell = { let again = again.clone(); move |_, _| again.set(1) };
    net::fetch_body_now(&c, &acc, id, std::rc::Rc::new(tell)).unwrap();
    assert_eq!(again.get(), 0);
    // the Files page asks for several at once, large and small together
    append(&mut a, "INBOX", &mail(1, "Small one"));
    net::imap_sync(&c, &acc).unwrap();
    let (small, _) = uid_of(&c, &acc, "Small one");
    c.execute("UPDATE messages SET body_state=0, body_text=''", []).unwrap();
    net::download_bodies(&c, &[id, small]).unwrap();
    assert_eq!(c.query_row("SELECT COUNT(*) FROM messages WHERE body_state=1 AND body_text<>''", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
}

#[test]
fn changes_made_elsewhere_reach_tamurt() {
    let (c, acc) = need_server!("elsewhere");
    let mut a = admin(&c, &acc);
    for i in 0..5 {
        append(&mut a, "INBOX", &mail(i, &format!("Else {i}")));
    }
    sync_until_done(&c, &acc);
    assert_eq!(count(&c, &acc, "inbox"), 5);
    let (_, u_read) = uid_of(&c, &acc, "Else 0");
    let (_, u_star) = uid_of(&c, &acc, "Else 1");
    let (_, u_del) = uid_of(&c, &acc, "Else 2");
    let (_, u_move) = uid_of(&c, &acc, "Else 3");
    // another device reads, stars, deletes and moves
    a.select("INBOX").unwrap();
    a.uid_store(u_read.to_string(), "+FLAGS (\\Seen)").unwrap();
    a.uid_store(u_star.to_string(), "+FLAGS (\\Flagged)").unwrap();
    a.uid_store(u_del.to_string(), "+FLAGS (\\Deleted)").unwrap();
    a.uid_expunge(u_del.to_string()).unwrap();
    a.uid_mv(u_move.to_string(), "Archive").unwrap();
    sync_until_done(&c, &acc);
    let read: i64 = c.query_row("SELECT is_read FROM messages WHERE subject='Else 0'", [], |r| r.get(0)).unwrap();
    let star: i64 = c.query_row("SELECT starred FROM messages WHERE subject='Else 1'", [], |r| r.get(0)).unwrap();
    assert_eq!((read, star), (1, 1), "read and star made elsewhere show up");
    assert_eq!(c.query_row("SELECT COUNT(*) FROM messages WHERE subject='Else 2'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    let left: Vec<(String, String, i64)> = {
        let mut st = c.prepare("SELECT m.subject, f.remote_path, m.remote_uid FROM messages m JOIN folders f ON f.id=m.folder_id").unwrap();
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().flatten().collect();
        v
    };
    assert_eq!(folder_count(&c, &acc, "INBOX"), 3, "{left:?} moved uid {u_move}");
    assert_eq!(folder_count(&c, &acc, "Archive"), 1, "moved email shows in Archive");
    // and back: unread elsewhere
    a.select("INBOX").unwrap();
    a.uid_store(u_read.to_string(), "-FLAGS (\\Seen)").unwrap();
    sync_until_done(&c, &acc);
    let read: i64 = c.query_row("SELECT is_read FROM messages WHERE subject='Else 0'", [], |r| r.get(0)).unwrap();
    assert_eq!(read, 0);
}

#[test]
fn changes_made_in_tamurt_reach_the_server() {
    let (c, acc) = need_server!("mine");
    let mut a = admin(&c, &acc);
    for i in 0..4 {
        append(&mut a, "INBOX", &mail(i, &format!("Mine {i}")));
    }
    sync_until_done(&c, &acc);
    let (_, u0) = uid_of(&c, &acc, "Mine 0");
    let (_, u1) = uid_of(&c, &acc, "Mine 1");
    let (_, u2) = uid_of(&c, &acc, "Mine 2");
    let (_, u3) = uid_of(&c, &acc, "Mine 3");
    // another app marked Mine 3 deleted but has not expunged it: Tamurt must leave it alone
    a.select("INBOX").unwrap();
    a.uid_store(u3.to_string(), "+FLAGS (\\Deleted)").unwrap();
    net::imap_push(&c, &acc, &[("INBOX".into(), u0)], "read").unwrap();
    net::imap_move(&c, &acc, &[("INBOX".into(), u1)], "Trash").unwrap();
    net::imap_push(&c, &acc, &[("INBOX".into(), u2)], "delete").unwrap();
    a.select("INBOX").unwrap();
    let seen = a.uid_search("SEEN").unwrap();
    assert!(seen.contains(&(u0 as u32)));
    let all = a.uid_search("ALL").unwrap();
    assert!(!all.contains(&(u1 as u32)), "moved away");
    assert!(!all.contains(&(u2 as u32)), "deleted");
    assert!(all.contains(&(u3 as u32)), "another app's pending delete was not expunged");
    a.select("Trash").unwrap();
    assert_eq!(a.uid_search("ALL").unwrap().len(), 1);
}

#[test]
fn the_link_of_a_task_finds_its_email_after_a_move() {
    let (c, acc) = need_server!("tasklink");
    let mut a = admin(&c, &acc);
    for n in 1..=3 {
        append(&mut a, "INBOX", &mail(n, &format!("Link {n}")));
    }
    sync_until_done(&c, &acc);
    let mid = |s: &str| -> String { c.query_row("SELECT message_id FROM messages WHERE subject=?1", [s], |r| r.get(0)).unwrap() };
    let now = |m: &str| -> Option<(String, String)> {
        let (f, id) = crate::commands::where_is(&c, m).unwrap()?;
        Some(c.query_row("SELECT f.name, m.subject FROM messages m JOIN folders f ON f.id=m.folder_id WHERE f.id=?1 AND m.id=?2", params![f, id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap())
    };
    let ids: Vec<String> = (1..=3).map(|n| mid(&format!("Link {n}"))).collect();
    assert!(ids.iter().all(|m| m.len() > 3), "every email has its own ID: {ids:?}");
    // moved on another device, moved twice, and thrown away
    a.select("INBOX").unwrap();
    let uid = |s: &str| uid_of(&c, &acc, s).1.to_string();
    a.uid_mv(uid("Link 1"), "Archive").unwrap();
    a.uid_mv(uid("Link 2"), "Archive").unwrap();
    a.uid_mv(uid("Link 3"), "Trash").unwrap();
    sync_until_done(&c, &acc);
    assert_eq!(now(&ids[0]), Some(("Archive".into(), "Link 1".into())));
    assert_eq!(now(&ids[2]), Some(("Trash".into(), "Link 3".into())));
    a.create("Clients").unwrap();
    a.select("Archive").unwrap();
    let u = a.uid_search("SUBJECT \"Link 2\"").unwrap().into_iter().next().unwrap();
    a.uid_mv(u.to_string(), "Clients").unwrap();
    sync_until_done(&c, &acc);
    assert_eq!(now(&ids[1]), Some(("Clients".into(), "Link 2".into())), "a folder that did not exist when the task was made");
}

#[test]
fn moved_by_tamurt_is_not_duplicated() {
    let (c, acc) = need_server!("nodup");
    let mut a = admin(&c, &acc);
    append(&mut a, "INBOX", &mail(1, "Move me"));
    sync_until_done(&c, &acc);
    let (id, uid) = uid_of(&c, &acc, "Move me");
    let trash = db::ensure_role_folder(&c, acc.id, "trash").unwrap();
    // what the Delete button does locally, then on the server
    c.execute("UPDATE messages SET folder_id=?2, remote_uid=0 WHERE id=?1", params![id, trash]).unwrap();
    net::imap_move(&c, &acc, &[("INBOX".into(), uid)], "Trash").unwrap();
    sync_until_done(&c, &acc);
    assert_eq!(count(&c, &acc, "trash"), 1, "one copy in Trash");
    assert_eq!(count(&c, &acc, "inbox"), 0);
    let uid_now: i64 = c.query_row("SELECT remote_uid FROM messages WHERE id=?1", [id], |r| r.get(0)).unwrap();
    assert!(uid_now > 0, "the moved email learned its new server number");
}

#[test]
fn broken_and_unusual_mail_never_breaks_sync() {
    let (c, acc) = need_server!("broken");
    let mut a = admin(&c, &acc);
    let big = "A".repeat(76);
    let big_attachment: String = (0..80_000).map(|_| format!("{big}\r\n")).collect(); // about 6 MB
    let nested = {
        let mut body = "Content-Type: text/plain\r\n\r\ndeep inside\r\n".to_string();
        for d in 0..60 {
            body = format!("Content-Type: multipart/mixed; boundary=\"b{d}\"\r\n\r\n--b{d}\r\n{body}\r\n--b{d}--\r\n");
        }
        format!("From: n@example.org\r\nSubject: Nested\r\n{body}")
    };
    let corpus: Vec<Vec<u8>> = vec![
        b"\r\n".to_vec(),
        b"Subject: Only a header\r\n\r\n".to_vec(),
        (0..4096u32).map(|i| (i * 7 % 256) as u8).collect(),
        "From: \u{0623}\u{062D}\u{0645}\u{062F} <a@example.org>\r\nSubject: \u{0645}\u{0631}\u{062D}\u{0628}\u{0627} raw 8-bit\r\n\r\n\u{0646}\u{0635} \u{0639}\u{0631}\u{0628}\u{064A}\r\n"
            .as_bytes()
            .to_vec(),
        b"From: e@example.org\r\nSubject: =?UTF-8?B?8J+YgCBFbW9qaQ==?=\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nhi\r\n".to_vec(),
        b"From: c@example.org\r\nSubject: Bad charset\r\nContent-Type: text/plain; charset=x-made-up\r\n\r\n\xff\xfe text\r\n".to_vec(),
        format!("From: l@example.org\r\nSubject: Long header\r\nX-Long: {}\r\n\r\nbody\r\n", "x".repeat(100_000)).into_bytes(),
        format!(
            "From: b@example.org\r\nSubject: Big attachment\r\nContent-Type: multipart/mixed; boundary=\"z\"\r\n\r\n--z\r\nContent-Type: text/plain\r\n\r\nsee file\r\n--z\r\nContent-Type: application/octet-stream; name=\"big.bin\"\r\nContent-Disposition: attachment; filename=\"big.bin\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{big_attachment}--z--\r\n"
        )
        .into_bytes(),
        nested.into_bytes(),
        b"From: h@example.org\r\nSubject: Script\r\nContent-Type: text/html\r\n\r\n<script>alert(1)</script><img src=x onerror=alert(2)><p>hello</p>\r\n".to_vec(),
        b"From: nodate@example.org\r\nSubject: No date or id\r\n\r\nno date\r\n".to_vec(),
    ];
    for raw in &corpus {
        append(&mut a, "INBOX", raw);
    }
    sync_until_done(&c, &acc);
    assert_eq!(count(&c, &acc, "inbox"), corpus.len() as i64, "every odd email is listed");
    let missing: i64 = c.query_row("SELECT COUNT(*) FROM messages WHERE account_id=?1 AND body_state=0", [acc.id], |r| r.get(0)).unwrap();
    assert_eq!(missing, 0, "every odd email downloaded");
    let att: i64 = c
        .query_row(
            "SELECT a.size FROM attachments a JOIN messages m ON m.id=a.message_id WHERE m.subject='Big attachment'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(att > 4_000_000, "big attachment kept whole");
    let emoji: i64 = c.query_row("SELECT COUNT(*) FROM messages WHERE subject LIKE '%Emoji%'", [], |r| r.get(0)).unwrap();
    assert_eq!(emoji, 1, "encoded subject decoded");
}

#[test]
fn idle_push_reports_new_mail_within_seconds() {
    let (c, acc) = need_server!("push");
    let (host, port) = server().unwrap();
    let acc2 = acc.clone();
    let user = acc.username.clone();
    let waiter = std::thread::spawn(move || {
        let c2 = Connection::open_in_memory().unwrap();
        db::migrate(&c2).unwrap();
        let _ = (host, port, user);
        let t = Instant::now();
        let changed = net::imap_idle_inbox(&c2, &acc2, Duration::from_secs(25), &|| false).unwrap();
        (changed, t.elapsed())
    });
    std::thread::sleep(Duration::from_millis(1500));
    let mut a = admin(&c, &acc);
    append(&mut a, "INBOX", &mail(1, "Pushed"));
    let (changed, took) = waiter.join().unwrap();
    assert!(changed, "IDLE saw the new email");
    assert!(took < Duration::from_secs(8), "push took {took:?}");
    eprintln!("push arrived after {took:?} (1.5 s of that was waiting before sending)");
}

/// An email that comes after the Inbox was checked, while the other folders still are, is
/// announced as soon as the wait starts, not when the wait is over. And it is said only once.
#[test]
fn mail_between_the_check_and_the_wait_is_not_missed() {
    let (c, acc) = need_server!("gap");
    let mut a = admin(&c, &acc);
    append(&mut a, "INBOX", &mail(1, "First"));
    sync_until_done(&c, &acc);
    append(&mut a, "INBOX", &mail(2, "In the gap"));
    let t = Instant::now();
    assert!(net::imap_idle_inbox(&c, &acc, Duration::from_secs(30), &|| false).unwrap());
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    net::imap_sync_inbox(&c, &acc).unwrap();
    assert_eq!(c.query_row("SELECT COUNT(*) FROM messages WHERE subject='In the gap'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    let t = Instant::now();
    // true only when another test wakes everything up meanwhile
    let again = net::imap_idle_inbox(&c, &acc, Duration::from_secs(4), &|| false).unwrap();
    assert!(again || t.elapsed() >= Duration::from_secs(3), "nothing new: it waits");
}

/// Mail whose "new mail" line the IDLE wait never saw (it came between two waits, or the
/// server was late) is still found at the end of the wait.
#[test]
fn mail_between_idle_turns_is_found() {
    let (c, acc) = need_server!("between");
    let mut s = admin(&c, &acc);
    let next = s.select("INBOX").unwrap().uid_next.unwrap_or(0);
    assert!(!net::inbox_grew_for_test(&mut s, next).unwrap(), "nothing new yet");
    let mut a = admin(&c, &acc);
    append(&mut a, "INBOX", &mail(1, "Between turns"));
    // drop what the server says on the way, as the lost DONE reply does
    s.noop().unwrap();
    let _ = s.take_all_unsolicited().count();
    assert!(net::inbox_grew_for_test(&mut s, next).unwrap(), "the new email is found");
}

#[test]
fn server_renumbering_starts_the_folder_over() {
    let (c, acc) = need_server!("renumber");
    let mut a = admin(&c, &acc);
    a.create("Projects").unwrap();
    append(&mut a, "Projects", &mail(1, "Old one"));
    append(&mut a, "Projects", &mail(2, "Old two"));
    sync_until_done(&c, &acc);
    assert_eq!(folder_count(&c, &acc, "Projects"), 2);
    a.delete("Projects").unwrap();
    a.create("Projects").unwrap();
    append(&mut a, "Projects", &mail(3, "New one"));
    sync_until_done(&c, &acc);
    assert_eq!(folder_count(&c, &acc, "Projects"), 1);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM messages WHERE subject LIKE 'Old%'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn folders_deleted_on_the_server_disappear() {
    let (c, acc) = need_server!("rmfolder");
    let mut a = admin(&c, &acc);
    a.create("Temporary").unwrap();
    sync_until_done(&c, &acc);
    let n = |c: &Connection| c.query_row("SELECT COUNT(*) FROM folders WHERE remote_path='Temporary'", [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(n(&c), 1);
    append(&mut a, "Temporary", &mail(1, "In a folder that goes away"));
    sync_until_done(&c, &acc);
    a.delete("Temporary").unwrap();
    sync_until_done(&c, &acc);
    assert_eq!(n(&c), 0);
    let left: i64 = c.query_row("SELECT COUNT(*) FROM messages WHERE subject='In a folder that goes away'", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0, "its emails go with it (none left without a folder)");
}

#[test]
fn old_mail_is_listed_but_downloaded_only_when_opened() {
    let (c, acc) = need_server!("oldmail");
    db::set_setting(&c, "sync.bodyDays", &serde_json::json!(90)).unwrap();
    let mut a = admin(&c, &acc);
    let old = b"From: o@example.org\r\nSubject: From 2019\r\nDate: Mon, 1 Apr 2019 10:00:00 +0000\r\nMessage-ID: <old@x>\r\n\r\nold body\r\n";
    let new = format!("From: n@example.org\r\nSubject: From today\r\nDate: {}\r\nMessage-ID: <new@x>\r\n\r\nnew body\r\n", chrono_now());
    append(&mut a, "INBOX", old);
    append(&mut a, "INBOX", new.as_bytes());
    sync_until_done(&c, &acc);
    assert_eq!(count(&c, &acc, "inbox"), 2, "both listed");
    let st = |subj: &str| c.query_row("SELECT body_state FROM messages WHERE subject=?1", [subj], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(st("From today"), 1, "recent mail downloaded");
    assert_eq!(st("From 2019"), 0, "old mail waits until opened");
    let (id, _) = uid_of(&c, &acc, "From 2019");
    net::fetch_body_now(&c, &acc, id, std::rc::Rc::new(|_, _| {})).unwrap();
    assert_eq!(st("From 2019"), 1);
}

fn chrono_now() -> String {
    // RFC 2822 date for "now", built by hand to avoid a date library in tests
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let days = secs / 86400;
    let (y, m, d) = civil(days);
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{d} {} {y} {:02}:{:02}:{:02} +0000", months[(m - 1) as usize], secs / 3600 % 24, secs / 60 % 60, secs % 60)
}

fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

#[test]
fn non_latin_folder_names_are_readable() {
    let (c, acc) = need_server!("utf7");
    let mut a = admin(&c, &acc);
    // IMAP sends folder names in modified UTF-7: these are "مجلد" and "Über"
    a.create("&BkUGLAZEBi8-").unwrap();
    a.create("&ANw-ber").unwrap();
    sync_until_done(&c, &acc);
    let names: Vec<String> = {
        let mut st = c.prepare("SELECT name FROM folders WHERE account_id=?1").unwrap();
        let v = st.query_map([acc.id], |r| r.get(0)).unwrap().flatten().collect();
        v
    };
    assert!(names.contains(&"\u{0645}\u{062C}\u{0644}\u{062F}".to_string()), "{names:?}");
    assert!(names.contains(&"\u{00DC}ber".to_string()), "{names:?}");
}

#[test]
fn ten_thousand_emails_stay_fast() {
    if std::env::var("TAMURT_TEST_HEAVY").is_err() {
        eprintln!("skipped: set TAMURT_TEST_HEAVY=1 for the 10,000-email run");
        return;
    }
    let (c, acc) = need_server!("heavy");
    let mut a = admin(&c, &acc);
    let t = Instant::now();
    for i in 0..10_000 {
        append(&mut a, "INBOX", &mail(i, &format!("Heavy {i}")));
    }
    eprintln!("filled the server in {:?}", t.elapsed());
    let t = Instant::now();
    net::imap_sync(&c, &acc).unwrap();
    let first = t.elapsed();
    let rounds = sync_until_done(&c, &acc);
    let all = t.elapsed();
    eprintln!("first round {first:?}; every header and body after {} rounds in {all:?}", rounds + 1);
    assert_eq!(count(&c, &acc, "inbox"), 10_000);
    assert!(first < Duration::from_secs(15), "the newest 1000 must show quickly");
    // a sync with nothing new must be quick (no full listing)
    let t = Instant::now();
    let inc = net::imap_sync(&c, &acc).unwrap();
    assert!(!inc.more && inc.changed.is_empty());
    eprintln!("sync with nothing new: {:?}", t.elapsed());
    assert!(t.elapsed() < Duration::from_secs(3));
    // and listing them in the app stays fast
    let inbox = db::ensure_role_folder(&c, acc.id, "inbox").unwrap();
    let t = Instant::now();
    let list = db::headers_where(&c, &format!("folder_id IN ({inbox}) ORDER BY date DESC"), &[]).unwrap();
    eprintln!("listing 10,000 emails: {:?}", t.elapsed());
    assert_eq!(list.len(), 10_000);
    assert!(t.elapsed() < Duration::from_millis(1500));
}

fn server_folders(c: &Connection, acc: &Account) -> Vec<String> {
    let mut s = admin(c, acc);
    let names: Vec<String> = s.list(Some(""), Some("*")).unwrap().iter().map(|n| n.name().to_string()).collect();
    let _ = s.logout();
    names
}

fn local_folder(c: &Connection, acc: &Account, name: &str) -> Option<(i64, String)> {
    c.query_row("SELECT id, remote_path FROM folders WHERE account_id=?1 AND name=?2", params![acc.id, name], |r| Ok((r.get(0)?, r.get(1)?)))
        .ok()
}

#[test]
fn folders_made_in_tamurt_reach_the_server() {
    let (c, acc) = need_server!("folders");
    sync_until_done(&c, &acc);
    let inbox: i64 = c.query_row("SELECT id FROM folders WHERE account_id=?1 AND role='inbox'", [acc.id], |r| r.get(0)).unwrap();
    // a new folder, a subfolder, and one with a non-Latin name
    let top = crate::commands::create_folder_in(&c, acc.id, None, "Projects".into()).unwrap();
    let sub = crate::commands::create_folder_in(&c, acc.id, Some(top), "Bern Housing".into()).unwrap();
    crate::commands::create_folder_in(&c, acc.id, Some(inbox), "Über".into()).unwrap();
    let names = server_folders(&c, &acc);
    assert!(names.contains(&"Projects".to_string()), "{names:?}");
    assert!(names.contains(&"Projects/Bern Housing".to_string()), "{names:?}");
    assert!(names.iter().any(|n| n.starts_with("INBOX/") && net::mutf7_decode(n) == "INBOX/Über"), "{names:?}");
    // the next sync finds them already known: no second copy
    sync_until_done(&c, &acc);
    let n: i64 = c.query_row("SELECT COUNT(*) FROM folders WHERE account_id=?1 AND name='Bern Housing'", [acc.id], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    // emails in the subfolder
    let mut s = admin(&c, &acc);
    append(&mut s, "Projects/Bern Housing", &mail(1, "Flat offer"));
    let _ = s.logout();
    sync_until_done(&c, &acc);
    // renaming the parent moves the subfolder along, on the server and here
    crate::commands::rename_folder_in(&c, top, "Work".into()).unwrap();
    let names = server_folders(&c, &acc);
    assert!(names.contains(&"Work/Bern Housing".to_string()) && !names.iter().any(|n| n.starts_with("Projects")), "{names:?}");
    assert_eq!(local_folder(&c, &acc, "Bern Housing").unwrap().1, "Work/Bern Housing");
    sync_until_done(&c, &acc);
    assert_eq!(folder_count(&c, &acc, "Work/Bern Housing"), 1, "the email is still there after the rename");
    // moving the subfolder to the top
    crate::commands::move_folder_in(&c, sub, None).unwrap();
    assert!(server_folders(&c, &acc).contains(&"Bern Housing".to_string()));
    // special folders stay put
    assert!(crate::commands::rename_folder_in(&c, inbox, "Post".into()).is_err());
    // deleting: the folder goes, its email goes to Trash (on the server too)
    crate::commands::delete_folder_in(&c, sub).unwrap();
    let names = server_folders(&c, &acc);
    assert!(!names.contains(&"Bern Housing".to_string()), "{names:?}");
    sync_until_done(&c, &acc);
    let in_trash: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM messages m JOIN folders f ON f.id=m.folder_id WHERE f.role='trash' AND m.subject='Flat offer' AND m.account_id=?1",
            [acc.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(in_trash, 1, "one copy, in Trash");
}

#[test]
fn drafts_are_kept_on_the_server() {
    let (c, acc) = need_server!("drafts");
    sync_until_done(&c, &acc);
    let drafts: (i64, String) = c.query_row("SELECT id, remote_path FROM folders WHERE account_id=?1 AND role='drafts'", [acc.id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    let raw1 = b"From: me@test.example\r\nTo: prof@example.org\r\nSubject: Draft one\r\nMessage-ID: <d1@test.example>\r\n\r\nfirst version\r\n";
    let raw2 = b"From: me@test.example\r\nTo: prof@example.org\r\nSubject: Draft two\r\nMessage-ID: <d2@test.example>\r\n\r\nsecond version\r\n";
    // the local draft, as save_draft makes it
    let mut nm = crate::net::parse_raw(raw1, drafts.0, acc.id).unwrap();
    nm.read = true;
    let local = db::insert_message(&c, &nm).unwrap();
    let uid = net::imap_put_draft(&c, &acc, &drafts.1, None, raw1).unwrap();
    assert!(uid.is_some(), "the server tells the draft's number");
    // the next sync sees it as the same draft, not a new one
    sync_until_done(&c, &acc);
    assert_eq!(folder_count(&c, &acc, &drafts.1), 1);
    let _ = local;
    // saving again replaces the server copy
    net::imap_put_draft(&c, &acc, &drafts.1, Some("<d1@test.example>"), raw2).unwrap();
    let mut s = admin(&c, &acc);
    s.select(&drafts.1).unwrap();
    assert_eq!(s.uid_search("ALL").unwrap().len(), 1, "one draft on the server");
    assert_eq!(s.uid_search("HEADER Message-ID \"<d2@test.example>\"").unwrap().len(), 1);
    let _ = s.logout();
    // once sent, it is gone from the server
    net::imap_drop_draft(&c, &acc, &drafts.1, "<d2@test.example>").unwrap();
    let mut s = admin(&c, &acc);
    s.select(&drafts.1).unwrap();
    assert!(s.uid_search("ALL").unwrap().is_empty());
    let _ = s.logout();
}

#[test]
fn waking_up_ends_a_dead_wait_at_once() {
    let (c, acc) = need_server!("wake");
    let _one = WAKES.lock().unwrap_or_else(|e| e.into_inner());
    sync_until_done(&c, &acc);
    let path = c.path().unwrap().to_string();
    let acc2 = acc.clone();
    let t = std::thread::spawn(move || {
        let c = Connection::open(path).unwrap();
        let started = std::time::Instant::now();
        let r = net::imap_idle_inbox(&c, &acc2, std::time::Duration::from_secs(120), &|| false);
        (r, started.elapsed())
    });
    std::thread::sleep(std::time::Duration::from_secs(2));
    // what the sleep watcher does when the computer wakes up
    net::wake_all();
    let (r, took) = t.join().unwrap();
    assert_eq!(r, Ok(true), "the wait ends and asks for a check");
    assert!(took < std::time::Duration::from_secs(6), "within seconds, not minutes ({took:?})");
    // and a new wait works normally afterwards
    let mut s = admin(&c, &acc);
    let acc3 = acc.clone();
    let path = c.path().unwrap().to_string();
    let t = std::thread::spawn(move || {
        let c = Connection::open(path).unwrap();
        net::imap_idle_inbox(&c, &acc3, std::time::Duration::from_secs(60), &|| false)
    });
    std::thread::sleep(std::time::Duration::from_secs(2));
    append(&mut s, "INBOX", &mail(1, "After wake"));
    let _ = s.logout();
    assert_eq!(t.join().unwrap(), Ok(true), "new mail is pushed again");
}

/// Proton Mail Bridge signs its own certificate. It is accepted from this computer, remembered,
/// and a different one is refused before the password goes out, until the person tests again.
#[test]
fn a_mail_server_on_this_computer_with_its_own_certificate() {
    let (c, mut acc) = need_server!("bridge");
    acc.in_security = "starttls".into();
    (acc.out_host, acc.out_port, acc.out_security) = ("127.0.0.1".into(), acc.in_port + 1, "starttls".into());
    let log = net::test_account(&c, &acc).unwrap();
    assert!(log.iter().any(|l| l.contains("signed in")) && log.iter().any(|l| l.contains("server answers")), "{log:?}");
    let pins = || -> Vec<(String, String)> {
        let mut st = c.prepare("SELECT key, value FROM settings WHERE key LIKE 'tls.local.%' ORDER BY key").unwrap();
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().flatten().collect();
        v
    };
    let first = pins();
    assert_eq!(first.len(), 2, "one for incoming, one for outgoing");
    net::imap_connect(&c, &acc).unwrap().logout().unwrap();

    // an answer to an invitation goes out through it
    let mail = crate::send::build_lettre(&crate::send::Outgoing {
        from: "Me <me@example.com>".into(), to: vec!["sara@example.com".into()], subject: "Accepted: Bridge test".into(), text: "Yes".into(),
        calendar: "BEGIN:VCALENDAR\r\nMETHOD:REPLY\r\nEND:VCALENDAR\r\n".into(), ..Default::default()
    })
    .unwrap();
    net::smtp_send(&c, &acc, &mail).unwrap();

    c.execute("UPDATE settings SET value='\"00\"' WHERE key LIKE 'tls.local.%'", []).unwrap();
    let e = net::imap_connect(&c, &acc).err().expect("another certificate is refused");
    assert!(e.contains("new certificate") && e.contains("Test Connection"), "{e}");
    assert!(net::smtp_send(&c, &acc, &mail).unwrap_err().contains("new certificate"));
    net::test_account(&c, &acc).unwrap();
    assert_eq!(pins(), first, "accepted again after the person's own test");
}

/// Any other server still needs a certificate that an authority signed.
#[test]
fn a_self_signed_certificate_from_elsewhere_is_refused() {
    let (c, mut acc) = need_server!("elsewhere");
    acc.in_security = "starttls".into();
    // the same machine under a name that is not "this computer"
    acc.in_host = "127.0.0.2".into();
    let e = net::imap_connect(&c, &acc).err().unwrap();
    assert!(!e.contains("new certificate"), "{e}");
}

/// The test server says "still here" every second: the wait must end on time all the same.
#[test]
fn a_wait_ends_on_time_on_a_talkative_server() {
    let (c, acc) = need_server!("ontime");
    let started = Instant::now();
    // true only when another test wakes everything up meanwhile
    let woken = net::imap_idle_inbox(&c, &acc, Duration::from_secs(4), &|| false).unwrap();
    let took = started.elapsed();
    assert!(took < Duration::from_secs(12) && (woken || took >= Duration::from_secs(3)), "{took:?}");
}

/// The test database as a file (background jobs open it by its path, like the app).
fn on_disk(c: Connection) -> Connection {
    let path = std::env::temp_dir().join(format!("tamurt-test-{}.sqlite", rand::random::<u64>()));
    c.execute("VACUUM INTO ?1", [path.to_string_lossy()]).unwrap();
    Connection::open(path).unwrap()
}

fn flags_of(c: &Connection, acc: &Account, folder: &str, subject: &str) -> String {
    let mut s = admin(c, acc);
    s.select(folder).unwrap();
    let uids = s.uid_search(format!("SUBJECT \"{subject}\"")).unwrap();
    let set = uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
    let f = s.uid_fetch(&set, "FLAGS").unwrap();
    let out = f.iter().map(|m| format!("{:?}", m.flags())).collect::<Vec<_>>().join(" ");
    let _ = s.logout();
    out
}

#[test]
fn quick_changes_reach_the_server_in_order() {
    let (c, acc) = need_server!("order");
    let c = on_disk(c);
    let mut s = admin(&c, &acc);
    append(&mut s, "INBOX", &mail(1, "Quick changes"));
    let _ = s.logout();
    sync_until_done(&c, &acc);
    let (id, _) = uid_of(&c, &acc, "Quick changes");
    let path = std::path::PathBuf::from(c.path().unwrap());
    // opened (read), starred, then marked unread: within a moment, like a person does
    for op in ["read", "star", "unread", "read", "unread"] {
        crate::commands::push_items(path.clone(), crate::commands::remote_items(&c, &[id]), op);
    }
    crate::commands::server_queue_flush();
    let flags = flags_of(&c, &acc, "INBOX", "Quick changes");
    assert!(flags.contains("Flagged"), "{flags}");
    assert!(!flags.contains("Seen"), "the last change (unread) wins: {flags}");
}

#[test]
fn copies_reach_the_server() {
    let (c, acc) = need_server!("copy");
    let c = on_disk(c);
    let mut s = admin(&c, &acc);
    append(&mut s, "INBOX", &mail(1, "Copy me"));
    s.create("Projects").unwrap();
    let _ = s.logout();
    sync_until_done(&c, &acc);
    let (id, _) = uid_of(&c, &acc, "Copy me");
    let projects: i64 = c.query_row("SELECT id FROM folders WHERE account_id=?1 AND remote_path='Projects'", [acc.id], |r| r.get(0)).unwrap();
    let remote = crate::commands::remote_items(&c, &[id]);
    let copy = crate::commands::copy_message_to(&c, id, projects).unwrap();
    let state = crate::commands::AppState {
        db: std::sync::Mutex::new(Connection::open(c.path().unwrap()).unwrap()),
        db_path: c.path().unwrap().into(),
        screenshot: None,
        open_on_start: None,
        ready: std::sync::Mutex::new(false),
    };
    crate::commands::push_copy(&state, remote, projects, vec![copy]);
    crate::commands::server_queue_flush();
    assert!(!flags_of(&c, &acc, "Projects", "Copy me").is_empty(), "the copy is in Projects on the server");
    assert!(!flags_of(&c, &acc, "INBOX", "Copy me").is_empty(), "and the original stays");
    // the next sync recognises the copy: still one email in Projects here
    sync_until_done(&c, &acc);
    assert_eq!(folder_count(&c, &acc, "Projects"), 1);
}

#[test]
fn filters_change_the_server_too() {
    let (c, acc) = need_server!("filters");
    let c = on_disk(c);
    let mut s = admin(&c, &acc);
    s.create("Projects").unwrap();
    for n in 1..=5 {
        append(&mut s, "INBOX", &mail(n, &format!("Lab notes {n}")));
    }
    let _ = s.logout();
    sync_until_done(&c, &acc);
    let projects: i64 = c.query_row("SELECT id FROM folders WHERE account_id=?1 AND remote_path='Projects'", [acc.id], |r| r.get(0)).unwrap();
    let filter = serde_json::json!({
        "name": "Lab notes to Projects", "enabled": true, "manual": true, "matchAll": true,
        "conditions": [{"field": "subject", "op": "contains", "value": "Lab notes"}],
        "actions": [{"kind": "star", "value": ""}, {"kind": "moveTo", "value": projects}]
    });
    let ids: Vec<i64> = c.prepare("SELECT id FROM messages WHERE account_id=?1 AND subject LIKE 'Lab notes%'").unwrap()
        .query_map([acc.id], |r| r.get(0)).unwrap().flatten().collect();
    assert_eq!(ids.len(), 5);
    crate::commands::batch_moves(&c, || {
        for id in &ids {
            assert!(crate::filters::matches(&c, &filter, *id).unwrap());
            crate::filters::apply_actions(&c, &filter, *id).unwrap();
        }
        Ok(())
    })
    .unwrap();
    crate::commands::server_queue_flush();
    let mut s = admin(&c, &acc);
    s.select("INBOX").unwrap();
    assert!(s.uid_search("SUBJECT \"Lab notes\"").unwrap().is_empty(), "nothing left in the Inbox on the server");
    s.select("Projects").unwrap();
    let moved = s.uid_search("SUBJECT \"Lab notes\" FLAGGED").unwrap();
    assert_eq!(moved.len(), 5, "all five are in Projects on the server, starred");
    let _ = s.logout();
    // and the next sync agrees: nothing comes back to the Inbox
    sync_until_done(&c, &acc);
    assert_eq!(folder_count(&c, &acc, "Projects"), 5);
    assert_eq!(folder_count(&c, &acc, "INBOX"), 0);
}

#[test]
fn undo_right_after_a_move_reaches_the_server() {
    let (c, acc) = need_server!("undo");
    let c = on_disk(c);
    let mut s = admin(&c, &acc);
    append(&mut s, "INBOX", &mail(1, "Oops deleted"));
    s.create("Trash").unwrap();
    let _ = s.logout();
    sync_until_done(&c, &acc);
    let (id, _) = uid_of(&c, &acc, "Oops deleted");
    let by_path = |p: &str| -> i64 { c.query_row("SELECT id FROM folders WHERE account_id=?1 AND remote_path=?2", params![acc.id, p], |r| r.get(0)).unwrap() };
    let (inbox, trash) = (by_path("INBOX"), by_path("Trash"));
    // deleted, then Ctrl+Z at once, then starred: before any sync learns the new server number
    crate::commands::move_everywhere(&c, &[id], trash).unwrap();
    crate::commands::move_everywhere(&c, &[id], inbox).unwrap();
    crate::commands::flag_everywhere(&c, &[id], "star");
    crate::commands::server_queue_flush();
    assert_eq!(server_folders_with(&c, &acc, "Oops deleted"), vec!["INBOX".to_string()], "back in the Inbox only");
    assert!(flags_of(&c, &acc, "INBOX", "Oops deleted").contains("Flagged"));
    sync_until_done(&c, &acc);
    let n: i64 = c.query_row("SELECT COUNT(*) FROM messages WHERE account_id=?1 AND subject='Oops deleted'", [acc.id], |r| r.get(0)).unwrap();
    assert_eq!(n, 1, "and no duplicate here after the next sync");
}

fn server_folders_with(c: &Connection, acc: &crate::db::Account, subject: &str) -> Vec<String> {
    let mut s = admin(c, acc);
    let mut out = vec![];
    for f in ["INBOX", "Trash"] {
        s.select(f).unwrap();
        if !s.uid_search(format!("SUBJECT \"{subject}\"")).unwrap().is_empty() {
            out.push(f.to_string());
        }
    }
    let _ = s.logout();
    out
}

#[test]
fn the_server_finds_old_mail_that_was_never_downloaded() {
    let (c, acc) = need_server!("oldsearch");
    let mut a = admin(&c, &acc);
    let old = |subject: &str, body: &str| {
        format!("From: Landlord <l@example.org>\r\nTo: me@test.example\r\nSubject: {subject}\r\nDate: Mon, 4 Mar 2019 10:00:00 +0000\r\nMessage-ID: <{}@example.org>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n", rand::random::<u32>()).into_bytes()
    };
    append(&mut a, "INBOX", &old("Room 12", "The deposit of the flat in Zürich comes back in May."));
    append(&mut a, "INBOX", &old("Room 13", "Nothing about money."));
    append(&mut a, "INBOX", &mail(1, "New"));
    db::set_setting(&c, "sync.bodyDays", &serde_json::json!(90)).unwrap();
    sync_until_done(&c, &acc);
    let q = |t: &str| crate::search::SearchQuery { text: t.into(), ..Default::default() };
    crate::search::catch_up(&c, Duration::from_secs(5)).unwrap();
    assert!(crate::search::run(&c, &q("deposit")).unwrap().is_empty(), "its text is not on this computer");
    let subjects = |t: &str| crate::search::on_server(&c, &acc, &q(t)).unwrap().into_iter().map(|h| h.header.subject).collect::<Vec<_>>();
    assert_eq!(subjects("deposit"), ["Room 12"]);
    assert_eq!(subjects("deposit from:landlord before:2020"), ["Room 12"]);
    assert_eq!(subjects("Zürich"), ["Room 12"], "letters outside English work too");
    assert!(subjects("deposit after:2020").is_empty(), "the other words still count");
    assert!(subjects("deposit from:sara").is_empty());
}

/// The line that only listens: new mail is saved, has its text and is reported within a
/// moment, over the same connection; what is deleted elsewhere is reported too.
#[test]
fn the_listening_line_brings_new_mail_at_once() {
    let (c, acc) = need_server!("listen");
    the_line_brings_it(c, acc, false);
}

/// Gmail mentions new mail late, so it is asked every few seconds: here the server's own signal
/// is never heard at all, and everything still arrives.
#[test]
fn a_server_that_is_slow_to_say_so_is_asked() {
    let (c, acc) = need_server!("asked");
    the_line_brings_it(c, acc, true);
}

fn the_line_brings_it(c: Connection, acc: db::Account, deaf: bool) {
    let mut a = admin(&c, &acc);
    append(&mut a, "INBOX", &mail(1, "Old"));
    sync_until_done(&c, &acc);
    // a database file, as in the app: the listener and the rounds have connections of their own
    let path = std::env::temp_dir().join(format!("tamurt-listen-{deaf}-{}.db", rand::random::<u32>()));
    c.execute("VACUUM INTO ?1", [path.to_string_lossy()]).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let over = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (p2, acc2, over2) = (path.clone(), acc.clone(), over.clone());
    let listener = std::thread::spawn(move || {
        net::DEAF.with(|d| d.set(deaf));
        let c = Connection::open(&p2).unwrap();
        c.busy_timeout(Duration::from_secs(5)).unwrap();
        let _ = c.execute_batch("PRAGMA journal_mode=WAL;");
        // other tests may wake everything up meanwhile
        while !over2.load(std::sync::atomic::Ordering::SeqCst) {
            let _ = net::watch_inbox(&c, &acc2, &|| over2.load(std::sync::atomic::Ordering::SeqCst), &mut |n| {
                let _ = tx.send((
                    Instant::now(),
                    match n {
                        net::News::Mail(ids) => ids.iter().map(|id| c.query_row("SELECT subject||'|'||(body_state<>0)||'|'||(fresh>0) FROM messages WHERE id=?1", [id], |r| r.get::<_, String>(0)).unwrap()).collect::<Vec<_>>().join(","),
                        net::News::Else => "else".into(),
                        net::News::Redraw => "redraw".into(),
                    },
                ));
            });
        }
    });
    std::thread::sleep(Duration::from_millis(1500));
    let wait = |want: &str| -> Instant {
        loop {
            let (at, what) = rx.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("never heard of {want}"));
            if what == want {
                return at;
            }
        }
    };
    for i in 2..5 {
        let t = Instant::now();
        append(&mut a, "INBOX", &mail(i, &format!("New {i}")));
        let took = wait(&format!("New {i}|1|1")) - t;
        eprintln!("new mail {i} was ready after {took:?}");
        assert!(took < Duration::from_secs(if deaf { 4 } else { 2 }), "{took:?}");
    }
    // a whole round at the same time saves nothing twice and announces nothing again
    let c2 = Connection::open(&path).unwrap();
    c2.busy_timeout(Duration::from_secs(5)).unwrap();
    let round = net::imap_sync(&c2, &acc).unwrap();
    assert!(round.ids.is_empty(), "{:?}", round.ids);
    let n: i64 = c2.query_row("SELECT COUNT(*) FROM messages WHERE subject LIKE 'New %'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 3);
    // read and deleted on another device
    a.select("INBOX").unwrap();
    a.store("1", "+FLAGS (\\Deleted)").unwrap();
    a.expunge().unwrap();
    let t = Instant::now();
    // (another test that wakes everything up at this moment makes it connect again instead)
    match std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(20)).ok()).find(|(_, what)| what == "else") {
        Some((at, _)) => {
            eprintln!("a deletion elsewhere was heard of after {:?}", at - t);
            assert!(!deaf || at - t < Duration::from_secs(5));
        }
        None => panic!("never heard of the deletion"),
    }
    // and deleted at the moment the line is being made again
    let _one = WAKES.lock().unwrap_or_else(|e| e.into_inner());
    for _ in 0..2 {
        while rx.recv_timeout(Duration::from_millis(1500)).is_ok() {}
        // (one more came in since: the number is the same as when the line was made)
        append(&mut a, "INBOX", &mail(50, "One more"));
        wait("One more|1|1");
        net::wake_all();
        a.store("1", "+FLAGS (\\Deleted)").unwrap();
        a.expunge().unwrap();
        assert!(std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(20)).ok()).any(|(_, what)| what == "else"), "missed while connecting again");
    }
    over.store(true, std::sync::atomic::Ordering::SeqCst);
    while !listener.is_finished() {
        net::nudge();
        std::thread::sleep(Duration::from_millis(200));
    }
    listener.join().unwrap();
    let _ = std::fs::remove_file(&path);
}

/// Both ways of saving new mail at once, many times over: each email is there once.
#[test]
fn the_listener_and_the_rounds_never_save_an_email_twice() {
    let (c, acc) = need_server!("race");
    let mut a = admin(&c, &acc);
    append(&mut a, "INBOX", &mail(1, "Old"));
    sync_until_done(&c, &acc);
    let path = std::env::temp_dir().join(format!("tamurt-race-{}.db", rand::random::<u32>()));
    c.execute("VACUUM INTO ?1", [path.to_string_lossy()]).unwrap();
    let open = |p: &std::path::Path| {
        let c = Connection::open(p).unwrap();
        c.busy_timeout(Duration::from_secs(5)).unwrap();
        let _ = c.execute_batch("PRAGMA journal_mode=WAL;");
        c
    };
    let over = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut threads = vec![];
    for listens in [true, false] {
        let (p, acc, over) = (path.clone(), acc.clone(), over.clone());
        threads.push(std::thread::spawn(move || {
            let c = open(&p);
            let done = || over.load(std::sync::atomic::Ordering::SeqCst);
            let mut ids = vec![];
            while !done() {
                if listens {
                    let _ = net::watch_inbox(&c, &acc, &done, &mut |n| if let net::News::Mail(l) = n { ids.extend(l) });
                } else if let Ok(r) = net::imap_sync_inbox(&c, &acc) {
                    ids.extend(r.ids);
                }
            }
            ids
        }));
    }
    for i in 0..40 {
        append(&mut a, "INBOX", &mail(100 + i, &format!("Race {i}")));
        std::thread::sleep(Duration::from_millis(60));
    }
    std::thread::sleep(Duration::from_secs(3));
    over.store(true, std::sync::atomic::Ordering::SeqCst);
    while !threads.iter().all(|t| t.is_finished()) {
        net::nudge();
        std::thread::sleep(Duration::from_millis(200));
    }
    let mut told: Vec<i64> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
    let c2 = open(&path);
    let (n, d): (i64, i64) = c2.query_row("SELECT COUNT(*), COUNT(DISTINCT subject) FROM messages WHERE subject LIKE 'Race %'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((n, d), (40, 40));
    told.sort_unstable();
    let all = told.len();
    told.dedup();
    assert_eq!((all, told.len()), (40, 40), "each one is reported by one of the two, once");
    let _ = std::fs::remove_file(&path);
}
