//! Things that happen at a set time: sending (undo send, scheduled send),
//! snoozed emails coming back, and reminders (remind.rs, waiting.rs).
//! Runs every two seconds; anything that came due while Tamurt was closed
//! happens at the next start.

use crate::db;
use crate::send;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::PathBuf;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

type R<T> = Result<T, String>;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub id: i64,
    pub subject: String,
    pub error: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Back {
    pub id: i64,
    pub subject: String,
    pub from: String,
}

pub fn start(app: AppHandle, db_path: PathBuf) {
    std::thread::spawn(move || loop {
        if let Ok(c) = db::open(&db_path) {
            tick(&app, &c);
        }
        std::thread::sleep(Duration::from_secs(2));
    });
}

fn tick(app: &AppHandle, c: &Connection) {
    let mut changed = false;
    if !db::setting_bool(c, "app.offline", false) {
        if let Ok(list) = send::send_due(c) {
            for (id, subject, r) in list {
                changed = true;
                let _ = app.emit("mail-sent", Sent { id, subject, error: r.err().unwrap_or_default() });
            }
        }
    }
    if let Ok(back) = wake_snoozed(c, db::now_ms()) {
        if !back.is_empty() {
            changed = true;
            crate::tray::notify_new_mail(app, &back.iter().filter_map(|b| back_item(c, b)).collect::<Vec<_>>(), &crate::notify::choice(c));
            let _ = app.emit("snooze-back", back);
        }
    }
    crate::remind::tick(app, c);
    #[cfg(target_os = "android")]
    crate::widgets::tick(c);
    if changed {
        let _ = app.emit("mail-changed", serde_json::json!({ "accountId": 0, "folderIds": [] }));
    }
}

/// A snoozed email that came back, announced like a new one.
fn back_item(c: &Connection, b: &Back) -> Option<send::NewMailItem> {
    let (account_id, folder_id, account): (i64, i64, String) = c
        .query_row("SELECT m.account_id, m.folder_id, a.email FROM messages m JOIN accounts a ON a.id=m.account_id WHERE m.id=?1", [b.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .ok()?;
    let sound = crate::notify::account_pref(c, account_id, "sound").as_str().unwrap_or("default").to_string();
    Some(send::NewMailItem { id: b.id, account_id, account, folder_id, from: b.from.clone(), subject: b.subject.clone(), snippet: "Back from snooze".into(), sound, ..Default::default() })
}

/// Snoozed emails whose time has come go back to the top of their folder, unread.
pub fn wake_snoozed(c: &Connection, now: i64) -> R<Vec<Back>> {
    let rows: Vec<Back> = {
        let mut st = c
            .prepare("SELECT id, subject, CASE WHEN from_name<>'' THEN from_name ELSE from_addr END FROM messages WHERE snooze_until>0 AND snooze_until<=?1")
            .map_err(db::err)?;
        let v = st
            .query_map([now], |r| Ok(Back { id: r.get(0)?, subject: r.get(1)?, from: r.get(2)? }))
            .map_err(db::err)?
            .flatten()
            .collect();
        v
    };
    for b in &rows {
        c.execute("UPDATE messages SET snooze_until=0, resurfaced=?2, is_read=0 WHERE id=?1", params![b.id, now]).map_err(db::err)?;
    }
    if !rows.is_empty() {
        // tell the mail server too: unread again
        let ids: Vec<i64> = rows.iter().map(|b| b.id).collect();
        crate::commands::push_unread(c, &ids);
        crate::setsync::changed();
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,kind,sort_order,created) VALUES(1,'Me','local',1000,0)", []).unwrap();
        c.execute("INSERT INTO accounts(id,name,email,kind) VALUES(2,'Work','me@work.example','imap')", []).unwrap();
        c.execute("INSERT INTO folders(id,account_id,name,role) VALUES(10,2,'Inbox','inbox')", []).unwrap();
        c
    }

    #[test]
    fn snoozed_mail_comes_back_on_time() {
        let c = db();
        c.execute("INSERT INTO messages(id,folder_id,account_id,subject,from_name,is_read,snooze_until,date) VALUES(5,10,2,'Later','Ana',1,5000,100)", []).unwrap();
        assert!(wake_snoozed(&c, 4999).unwrap().is_empty(), "not yet");
        let back = wake_snoozed(&c, 5000).unwrap();
        assert_eq!(back, vec![Back { id: 5, subject: "Later".into(), from: "Ana".into() }]);
        let item = back_item(&c, &back[0]).unwrap();
        assert_eq!((item.folder_id, item.account.as_str(), item.snippet.as_str()), (10, "me@work.example", "Back from snooze"));
        let (snooze, resurfaced, read): (i64, i64, i64) =
            c.query_row("SELECT snooze_until, resurfaced, is_read FROM messages WHERE id=5", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!((snooze, resurfaced, read), (0, 5000, 0), "back on top, unread");
        assert!(wake_snoozed(&c, 9999).unwrap().is_empty(), "only once");
    }

    #[test]
    fn undo_and_scheduled_send_wait_in_the_outbox() {
        let c = db();
        db::ensure_role_folder(&c, 1, "outbox").unwrap();
        let m = send::Compose { account_id: 1, from_addr: "me@here.example".into(), to: vec!["bob@x.example".into()], subject: "Hi".into(), body_text: "hello".into(), ..Default::default() };
        let later = send::queue(&c, &m, db::now_ms() + 60_000, false).unwrap();
        let soon = send::queue(&c, &Compose2::with_subject(&m, "Soon"), db::now_ms() - 1, true).unwrap();
        // the one that is due goes out (a local account just files it in Sent), the scheduled one waits
        let out = send::send_due(&c).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, soon);
        let left: Vec<i64> = c.prepare("SELECT id FROM messages WHERE folder_id IN (SELECT id FROM folders WHERE role='outbox')").unwrap()
            .query_map([], |r| r.get(0)).unwrap().flatten().collect();
        assert_eq!(left, vec![later]);
        let h = db::headers_where(&c, &format!("id={later}"), &[]).unwrap();
        assert!(h[0].send_at > db::now_ms(), "the Outbox shows when it goes out");
        let sent: i64 = c.query_row("SELECT COUNT(*) FROM messages m JOIN folders f ON f.id=m.folder_id WHERE f.role='sent' AND m.subject='Soon'", [], |r| r.get(0)).unwrap();
        assert_eq!(sent, 1);
    }

    struct Compose2;
    impl Compose2 {
        fn with_subject(m: &send::Compose, s: &str) -> send::Compose {
            let mut x = m.clone();
            x.subject = s.into();
            x
        }
    }
}
