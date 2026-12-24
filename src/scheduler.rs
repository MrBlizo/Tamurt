//! Things that happen at a set time: sending (undo send, scheduled send),
//! snoozed emails coming back, and follow-up reminders.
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

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FollowUp {
    pub sent_id: i64,
    pub subject: String,
    pub to: String,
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
            let _ = app.emit("snooze-back", back);
        }
    }
    crate::remind::tick(app, c);
    if let Ok(due) = due_follow_ups(c, db::now_ms()) {
        if !due.is_empty() {
            let _ = app.emit("follow-up", due);
        }
    }
    if changed {
        let _ = app.emit("mail-changed", serde_json::json!({ "accountId": 0, "folderIds": [] }));
    }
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
    }
    Ok(rows)
}

/// Sent emails with a "remind me" whose time has come and that nobody answered.
/// An answer that arrives before then cancels the reminder quietly.
pub fn due_follow_ups(c: &Connection, now: i64) -> R<Vec<FollowUp>> {
    let mut out = vec![];
    for r in db::records(c, "followup")? {
        if r.data["done"].as_bool().unwrap_or(false) {
            continue;
        }
        let mid = r.data["messageId"].as_str().unwrap_or("").to_string();
        let me = r.data["from"].as_str().unwrap_or("").to_lowercase();
        let replied: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE account_id=?1 AND lower(from_addr)<>?3 AND (in_reply_to=?2 OR instr(refs, ?2)>0)",
                params![r.parent_id, mid, me],
                |x| x.get(0),
            )
            .unwrap_or(0);
        let due = r.data["due"].as_i64().unwrap_or(i64::MAX);
        if replied == 0 && due > now {
            continue;
        }
        let mut data = r.data.clone();
        data["done"] = serde_json::json!(true);
        data["replied"] = serde_json::json!(replied > 0);
        db::save_record(c, &db::Record { id: r.id, kind: r.kind.clone(), parent_id: r.parent_id, data })?;
        if replied == 0 {
            out.push(FollowUp {
                sent_id: r.data["sentId"].as_i64().unwrap_or(0),
                subject: r.data["subject"].as_str().unwrap_or("").into(),
                to: r.data["to"].as_str().unwrap_or("").into(),
            });
        }
    }
    Ok(out)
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
        let (snooze, resurfaced, read): (i64, i64, i64) =
            c.query_row("SELECT snooze_until, resurfaced, is_read FROM messages WHERE id=5", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!((snooze, resurfaced, read), (0, 5000, 0), "back on top, unread");
        assert!(wake_snoozed(&c, 9999).unwrap().is_empty(), "only once");
    }

    #[test]
    fn follow_up_fires_only_without_an_answer() {
        let c = db();
        let rec = |mid: &str, due: i64| {
            db::save_record(&c, &db::Record { id: 0, kind: "followup".into(), parent_id: 2, data: serde_json::json!({
                "messageId": mid, "sentId": 1, "subject": format!("About {mid}"), "to": "bob@x.example", "from": "me@work.example", "due": due, "done": false
            })}).unwrap();
        };
        rec("<a@me>", 1000);
        rec("<b@me>", 1000);
        rec("<c@me>", 9000);
        // Bob answered b (in a thread that references it); my own follow-up mail does not count
        c.execute("INSERT INTO messages(folder_id,account_id,from_addr,subject,in_reply_to,refs) VALUES(10,2,'bob@x.example','Re','<z@x>','<b@me> <z@x>')", []).unwrap();
        c.execute("INSERT INTO messages(folder_id,account_id,from_addr,subject,in_reply_to) VALUES(10,2,'me@work.example','Re','<a@me>')", []).unwrap();
        let due = due_follow_ups(&c, 2000).unwrap();
        assert_eq!(due.len(), 1, "a is due and unanswered; b was answered; c is not due yet");
        assert_eq!(due[0].subject, "About <a@me>");
        assert!(due_follow_ups(&c, 2000).unwrap().is_empty(), "a reminder fires once");
        assert_eq!(due_follow_ups(&c, 9000).unwrap().len(), 1, "c fires when its day comes");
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
