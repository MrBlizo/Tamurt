//! Hears of new mail at once, and tells about it.
//!
//! Each account has one connection that does nothing but listen to its Inbox. New mail is
//! fetched over that same open connection and announced right away, while the engine
//! (engine.rs) goes through the other folders in its own time. On Android this also runs
//! without Tamurt's window, when only its background service is alive (`Native.watch`).
//!
//! What still has to be announced stands in the database (`messages.fresh`, the time it came
//! in), so a connection that breaks or a program that is stopped halfway loses no notification.

use crate::db::{self, err, Account, R};
use crate::net::{self, News};
use crate::send::{self, NewMailItem};
use rusqlite::{params, Connection};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::Emitter;

static UP: AtomicBool = AtomicBool::new(false);
static WATCHED: Mutex<Option<HashSet<i64>>> = Mutex::new(None);

/// Whether the accounts are being listened to in this process.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn up() -> bool {
    UP.load(Ordering::SeqCst)
}

/// Listens to every account from now on; a second call changes nothing.
pub fn start(db_path: &Path) {
    if UP.swap(true, Ordering::SeqCst) {
        return;
    }
    let path = db_path.to_path_buf();
    std::thread::spawn(move || loop {
        let ids: Vec<i64> = db::open(&path)
            .and_then(|c| Ok(db::accounts(&c)?.into_iter().filter(|a| a.kind == "imap" && !crate::notify::paused(&c, a.id)).map(|a| a.id).collect()))
            .unwrap_or_default();
        for id in ids {
            let mut w = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
            if w.get_or_insert_with(HashSet::new).insert(id) {
                let path = path.clone();
                std::thread::spawn(move || {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| listen(&path, id)));
                    WATCHED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).remove(&id);
                });
            }
        }
        // soon after an account was added or resumed too
        crate::engine::pause(Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(500));
    });
}

fn listen(path: &PathBuf, id: i64) {
    net::be_quick();
    let mut failures = 0u32;
    loop {
        let Ok(c) = db::open(path) else { return };
        let Ok(acc) = db::account(&c, id) else { return }; // account removed
        if acc.kind != "imap" || crate::notify::paused(&c, id) {
            return;
        }
        if db::setting_bool(&c, "app.offline", false) {
            crate::engine::pause(Duration::from_secs(10));
            continue;
        }
        let stop = || db::setting_bool(&c, "app.offline", false) || crate::notify::paused(&c, id) || db::account(&c, id).is_err();
        let began = Instant::now();
        let r = net::watch_inbox(&c, &acc, &stop, &mut |news| match news {
            News::Mail(ids) => {
                announce(&c, &acc, &ids);
                redraw(&acc);
                crate::engine::kick(id, false);
            }
            News::Redraw => redraw(&acc),
            News::Else => crate::engine::kick(id, true),
        });
        match r {
            Ok(()) => failures = 0,
            Err(e) => {
                eprintln!("listening to {}: {e}", acc.name);
                // a line that held for a while was cut (a router, the server's own limit): right back
                failures = if began.elapsed() > Duration::from_secs(90) { 0 } else { (failures + 1).min(6) };
                crate::engine::pause(Duration::from_secs(if failures == 0 { 1 } else { 5u64 << (failures - 1) }.min(180)));
            }
        }
    }
}

fn redraw(acc: &Account) {
    if let Some(app) = crate::app_handle() {
        let _ = app.emit("mail-changed", serde_json::json!({ "accountId": acc.id, "folderIds": [] }));
    }
}

/// New unread mail in an Inbox: its notification is still to come.
pub fn mark(c: &Connection, id: i64) -> R<()> {
    c.execute(
        "UPDATE messages SET fresh=?2 WHERE id=?1 AND is_read=0 AND (SELECT role FROM folders WHERE id=messages.folder_id)='inbox'",
        params![id, db::now_ms()],
    )
    .map_err(err)
    .map(|_| ())
}

/// How long an email's text may take before it is announced without it.
const TEXT_WAIT: i64 = 20_000;
/// After this long a notification says nothing new any more.
const STALE: i64 = 24 * 3_600_000;

/// Runs filters and junk checks on the new mail of an account and shows its notifications.
/// `now`: emails that are ready, whether their text came or not. Returns what came in.
pub fn announce(c: &Connection, acc: &Account, now: &[i64]) -> Vec<NewMailItem> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let list = match waiting(c, acc.id, now) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("new mail: {e}");
            return vec![];
        }
    };
    let (mut items, mut told) = (vec![], vec![]);
    for (id, since) in list {
        match send::process_incoming(c, acc, id) {
            Ok(m) => {
                items.push(m);
                told.push(id);
            }
            // busy for a moment: the next look tries again, but not for ever
            Err(e) => {
                eprintln!("new mail: {e}");
                if db::now_ms() - since > 10 * 60_000 {
                    told.push(id);
                }
            }
        }
    }
    if !items.is_empty() {
        let choice = crate::notify::choice(c);
        match crate::app_handle() {
            Some(app) => {
                crate::tray::notify_new_mail(app, &items, &choice);
                let _ = app.emit("mail-new", items.clone());
            }
            #[cfg(any(target_os = "android", target_os = "ios"))]
            None => crate::tray::announce(&items, &choice),
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            None => {}
        }
    }
    for id in told {
        let _ = c.execute("UPDATE messages SET fresh=0 WHERE id=?1", [id]);
    }
    items
}

fn waiting(c: &Connection, account: i64, now: &[i64]) -> R<Vec<(i64, i64)>> {
    let t = db::now_ms();
    // read or moved meanwhile, or from long ago: nothing to say any more
    c.execute(
        "UPDATE messages SET fresh=0 WHERE fresh>0 AND account_id=?1 AND (is_read=1 OR fresh<?2 OR folder_id NOT IN (SELECT id FROM folders WHERE role='inbox'))",
        params![account, t - STALE],
    )
    .map_err(err)?;
    let mut st = c.prepare("SELECT id, fresh, body_state FROM messages WHERE fresh>0 AND account_id=?1 ORDER BY date").map_err(err)?;
    let rows = st.query_map([account], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))).map_err(err)?;
    Ok(rows.flatten().filter(|(id, since, body)| *body != 0 || now.contains(id) || t - since > TEXT_WAIT).map(|(id, since, _)| (id, since)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mailbox() -> (Connection, Account, i64) {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,kind,name,email) VALUES(1,'imap','Me','me@x.example')", []).unwrap();
        let inbox = db::create_folder(&c, 1, None, "Inbox", "inbox", "INBOX").unwrap();
        (c, db::Account { id: 1, email: "me@x.example".into(), kind: "imap".into(), ..Default::default() }, inbox)
    }

    fn put(c: &Connection, folder: i64, subject: &str, body: bool) -> i64 {
        let id = db::insert_message(c, &db::NewMessage { folder_id: folder, account_id: 1, subject: subject.into(), from_addr: "a@x.example".into(), date: db::now_ms(), ..Default::default() }).unwrap();
        c.execute("UPDATE messages SET body_state=?2 WHERE id=?1", params![id, body as i64]).unwrap();
        id
    }

    #[test]
    fn each_new_email_is_announced_once_and_none_is_lost() {
        let (c, acc, inbox) = mailbox();
        let (a, b) = (put(&c, inbox, "A", true), put(&c, inbox, "B", false));
        mark(&c, a).unwrap();
        mark(&c, b).unwrap();
        // the check that saved them broke off: the next one still announces what is complete
        let names = |l: Vec<NewMailItem>| l.into_iter().map(|m| m.subject).collect::<Vec<_>>();
        assert_eq!(names(announce(&c, &acc, &[])), ["A"]);
        assert!(announce(&c, &acc, &[]).is_empty(), "once");
        // without its text after a while, or when it is known to be ready
        c.execute("UPDATE messages SET fresh=fresh-30000 WHERE id=?1", [b]).unwrap();
        assert_eq!(names(announce(&c, &acc, &[])), ["B"]);
        let d = put(&c, inbox, "D", false);
        mark(&c, d).unwrap();
        assert!(announce(&c, &acc, &[]).is_empty());
        assert_eq!(names(announce(&c, &acc, &[d])), ["D"]);
    }

    #[test]
    fn read_moved_and_old_mail_stays_quiet() {
        let (c, acc, inbox) = mailbox();
        let other = db::create_folder(&c, 1, None, "Projects", "", "Projects").unwrap();
        let ids: Vec<i64> = (0..3).map(|i| put(&c, inbox, &format!("{i}"), true)).collect();
        ids.iter().for_each(|i| mark(&c, *i).unwrap());
        c.execute("UPDATE messages SET is_read=1 WHERE id=?1", [ids[0]]).unwrap();
        c.execute("UPDATE messages SET folder_id=?2 WHERE id=?1", params![ids[1], other]).unwrap();
        c.execute("UPDATE messages SET fresh=1 WHERE id=?1", [ids[2]]).unwrap();
        assert!(announce(&c, &acc, &ids).is_empty());
        let elsewhere = put(&c, other, "In a folder", true);
        mark(&c, elsewhere).unwrap();
        assert!(announce(&c, &acc, &[elsewhere]).is_empty(), "only the Inbox speaks up");
    }
}
