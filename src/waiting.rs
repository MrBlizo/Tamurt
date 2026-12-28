//! "Remind me if nobody replies."
//!
//! A sent email can wait for an answer until a day of your choice. An answer ends the wait
//! quietly; without one, the reminder rings like an event's (remind.rs) and stays until it is
//! dismissed or moved to another day. Kept as "followup" records.

use crate::db::{self, Record, R};
use chrono::{Duration, Local, LocalResult, TimeZone};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::json;
use std::sync::Mutex;

const DAY: i64 = 86_400_000;
const KIND: &str = "followup";

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    /// what the reminder is called in remind.rs
    pub key: String,
    /// the sent email, wherever it is now (0: it isn't here any more)
    pub mail: i64,
    pub folder_id: i64,
    pub message_id: String,
    pub subject: String,
    /// "Nadia", or "Nadia and 2 others"
    pub to: String,
    pub sent: i64,
    pub due: i64,
    /// an email somebody sent you, that waits for their next one
    pub theirs: bool,
}

/// Reminders that an answer has just ended: their notification goes (remind.rs).
static GONE: Mutex<Vec<String>> = Mutex::new(vec![]);

pub fn gone() -> Vec<String> {
    GONE.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default()
}

/// Another device said that this email was answered, or that nobody waits for it any more.
pub fn ended(r: &Record) {
    if let (Some(due), Ok(mut g)) = (r.data["due"].as_i64(), GONE.lock()) {
        g.push(key_of(due, r.id));
    }
}

fn key_of(due: i64, id: i64) -> String {
    format!("{due}|{KIND}:{id}")
}

/// The record behind a reminder, when the reminder is one of these.
fn record_of(c: &Connection, key: &str) -> Option<Record> {
    let (due, id) = key.split_once('|').and_then(|(d, r)| Some((d.parse::<i64>().ok()?, r.strip_prefix(KIND)?.strip_prefix(':')?.parse::<i64>().ok()?)))?;
    db::records(c, KIND).ok()?.into_iter().find(|r| r.id == id && r.data["due"].as_i64() == Some(due))
}

/// Your own addresses, in small letters.
fn own(c: &Connection) -> R<Vec<String>> {
    let mut v: Vec<String> = db::accounts(c)?.into_iter().map(|a| a.email.to_lowercase()).collect();
    v.extend(db::records(c, "identity")?.iter().filter_map(|r| r.data["email"].as_str().map(str::to_lowercase)));
    v.retain(|a| !a.is_empty());
    Ok(v)
}

/// Mail that a machine wrote: it bounced, or somebody is on holiday. Nobody has answered yet.
fn automatic(from: &str, subject: &str) -> bool {
    let (f, s) = (from.to_lowercase(), subject.trim().to_lowercase());
    ["mailer-daemon@", "postmaster@"].iter().any(|x| f.starts_with(x))
        || ["automatic reply", "auto reply", "auto-reply", "autoreply", "auto:", "out of office", "réponse automatique", "automatische antwort", "respuesta automática", "risposta automatica", "رد تلقائي"].iter().any(|x| s.starts_with(x))
}

/// Has somebody else answered this email?
fn answered(c: &Connection, me: &[String], message_id: &str, sent: i64, since: i64) -> R<bool> {
    if message_id.is_empty() {
        return Ok(false);
    }
    // an answer names the email it answers; a later one in the conversation names it among others.
    // Clocks differ, so the search starts a day early.
    let mut st = c
        .prepare_cached(
            "SELECT from_addr, subject FROM messages WHERE in_reply_to=?1 AND date>=?3
             UNION ALL SELECT from_addr, subject FROM messages WHERE date>=MAX(?2, ?3) AND in_reply_to<>?1 AND instr(refs, ?1)>0",
        )
        .map_err(db::err)?;
    let rows = st.query_map(params![message_id, sent - DAY, since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(db::err)?;
    for (from, subject) in rows.flatten() {
        if !me.contains(&from.to_lowercase()) && !automatic(&from, &subject) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// "Nadia Benali <n@x.example>, b@y.example" is "Nadia Benali and 1 other".
fn who(to: &str) -> String {
    let mut quoted = false;
    let list: Vec<&str> = to.split(|c| { if c == '"' { quoted = !quoted; } c == ',' && !quoted }).map(str::trim).filter(|s| !s.is_empty()).collect();
    let Some(first) = list.first() else { return String::new() };
    let name = first.split('<').next().unwrap_or("").trim().trim_matches('"').trim();
    let name = if name.is_empty() { first.trim_matches(['<', '>', ' ']) } else { name };
    match list.len() - 1 {
        0 => name.to_string(),
        1 => format!("{name} and 1 other"),
        n => format!("{name} and {n} others"),
    }
}

/// Every email that still waits for an answer, the next day first. Those that were answered end here.
pub fn list(c: &Connection) -> R<Vec<Waiting>> {
    let recs = db::records(c, KIND)?;
    let mut out = vec![];
    let mut me = None;
    for mut r in recs {
        if r.data["done"].as_bool().unwrap_or(false) {
            continue;
        }
        if me.is_none() {
            me = Some(own(c)?);
        }
        let due = r.data["due"].as_i64().unwrap_or(0);
        let sent = r.data["sent"].as_i64().unwrap_or(due - 8 * DAY); // reminders from before 2.0.1
        let mid = r.data["messageId"].as_str().unwrap_or("").to_string();
        if answered(c, me.as_deref().unwrap_or_default(), &mid, sent, r.data["since"].as_i64().unwrap_or(0))? {
            r.data["done"] = json!(true);
            r.data["replied"] = json!(true);
            db::save_record(c, &r)?;
            crate::setsync::changed();
            ended(&r);
            continue;
        }
        let at = crate::commands::where_is(c, &mid)?.unwrap_or((0, 0));
        out.push(Waiting {
            key: key_of(due, r.id),
            mail: at.1,
            folder_id: at.0,
            message_id: mid,
            subject: r.data["subject"].as_str().unwrap_or("").into(),
            to: who(r.data["to"].as_str().unwrap_or("")),
            sent,
            due,
            theirs: r.data["since"].as_i64().is_some(),
        });
    }
    out.sort_by_key(|w| w.due);
    Ok(out)
}

/// Starts to wait for an answer to an email that is on its way.
pub fn start(c: &Connection, account: i64, message_id: &str, subject: &str, to: &str, sent: i64, due: i64) -> R<()> {
    let old = db::records(c, KIND)?.into_iter().find(|r| r.data["messageId"].as_str() == Some(message_id));
    db::save_record(c, &Record {
        id: old.map(|r| r.id).unwrap_or(0),
        kind: KIND.into(),
        parent_id: account,
        data: json!({ "messageId": message_id, "subject": subject, "to": to, "sent": sent, "due": due, "done": false }),
    })?;
    crate::setsync::changed();
    Ok(())
}

/// The server gave an email that waits for an answer another Message-ID.
pub fn renamed(c: &Connection, old: &str, new: &str) -> R<()> {
    for mut r in db::records(c, KIND)?.into_iter().filter(|r| r.data["messageId"].as_str() == Some(old)) {
        r.data["messageId"] = json!(new);
        db::save_record(c, &r)?;
        crate::setsync::changed();
    }
    Ok(())
}

/// Waits for an answer to emails you sent before; `due` 0 stops waiting. Among several, those
/// that can't wait (answered, or not yours) are passed over.
pub fn set(c: &Connection, ids: &[i64], due: i64) -> R<()> {
    let me = own(c)?;
    let (mut done, mut why) = (0, "");
    for id in ids {
        let Some((account, mid, subject, to, from, date, from_name)) = c
            .query_row("SELECT account_id, message_id, subject, to_addrs, from_addr, date, from_name FROM messages WHERE id=?1", [id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, i64>(5)?, r.get::<_, String>(6)?))
            })
            .optional()
            .map_err(db::err)?
        else {
            continue;
        };
        if due <= 0 {
            c.execute("DELETE FROM records WHERE kind=?1 AND json_extract(data,'$.messageId')=?2", params![KIND, mid]).map_err(db::err)?;
            crate::setsync::changed();
            done += 1;
            continue;
        }
        let mine = me.contains(&from.to_lowercase());
        if mid.is_empty() {
            why = "This email has no number of its own, so Tamurt can't tell which email answers it.";
        } else if !mine {
            // an email somebody sent you: what counts is what they write from now on
            let name = if from_name.trim().is_empty() { from } else { format!("\"{}\"", from_name.trim().replace('"', "")) };
            start(c, account, &mid, &subject, &name, date, due)?;
            let mut r = db::records(c, KIND)?.into_iter().find(|r| r.data["messageId"].as_str() == Some(mid.as_str())).ok_or("The reminder was not saved.")?;
            r.data["since"] = json!(db::now_ms());
            db::save_record(c, &r)?;
            done += 1;
        } else if answered(c, &me, &mid, date, 0)? {
            why = "Somebody has already answered this email.";
        } else {
            start(c, account, &mid, &subject, &to, date, due)?;
            done += 1;
        }
    }
    if done == 0 && !why.is_empty() { Err(why.into()) } else { Ok(()) }
}

/// A reminder was answered: `until` below 0 ends the wait, a time moves it. False: not one of these.
pub fn answer(c: &Connection, key: &str, until: i64) -> R<bool> {
    let Some(mut r) = record_of(c, key) else { return Ok(false) };
    if until < 0 { r.data["done"] = json!(true) } else { r.data["due"] = json!(until) }
    db::save_record(c, &r)?;
    crate::setsync::changed();
    Ok(true)
}

/// Nine in the morning some days from now, on this device's clock.
pub fn morning(now: i64, days: i64) -> i64 {
    let day = Local.timestamp_millis_opt(now).single().unwrap_or_else(Local::now).date_naive() + Duration::days(days);
    match day.and_hms_opt(9, 0, 0).map(|t| Local.from_local_datetime(&t)) {
        Some(LocalResult::Single(t) | LocalResult::Ambiguous(t, _)) => t.timestamp_millis(),
        _ => now + days * DAY,
    }
}

#[tauri::command]
pub fn waiting_list(state: tauri::State<crate::commands::AppState>) -> R<Vec<Waiting>> {
    list(&*state.db.lock().map_err(db::err)?)
}

/// For emails (`ids`), or for one that is waiting already (`key`); `due` 0 stops waiting.
#[tauri::command]
pub fn waiting_set(app: tauri::AppHandle, state: tauri::State<crate::commands::AppState>, ids: Vec<i64>, key: Option<String>, due: i64) -> R<()> {
    use tauri::Emitter;
    let gone: Vec<String> = {
        let c = state.db.lock().map_err(db::err)?;
        let before = list(&c)?;
        match &key {
            Some(k) => answer(&c, k, if due > 0 { due } else { -1 }).map(|_| ())?,
            None => set(&c, &ids, due)?,
        }
        let after: Vec<String> = list(&c)?.into_iter().map(|w| w.key).collect();
        before.into_iter().map(|w| w.key).filter(|k| !after.contains(k)).collect()
    };
    // a notification that hangs there is about the old day
    crate::remind::take_away(&app, &gone);
    crate::remind::look_now();
    let _ = app.emit("reminders", 0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,email,kind) VALUES(2,'Work','Me@work.example','imap'),(3,'Home','me@home.example','imap')", []).unwrap();
        c.execute("INSERT INTO folders(id,account_id,name,role) VALUES(10,2,'Inbox','inbox'),(11,2,'Sent','sent'),(12,3,'Inbox','inbox')", []).unwrap();
        c
    }

    fn mail(c: &Connection, folder: i64, mid: &str, from: &str, subject: &str, date: i64, irt: &str, refs: &str) -> i64 {
        c.execute(
            "INSERT INTO messages(folder_id,account_id,message_id,from_addr,to_addrs,subject,date,in_reply_to,refs) VALUES(?1,(SELECT account_id FROM folders WHERE id=?1),?2,?3,'Nadia Benali <n@x.example>, b@y.example',?4,?5,?6,?7)",
            params![folder, mid, from, subject, date, irt, refs],
        )
        .unwrap();
        c.last_insert_rowid()
    }

    #[test]
    fn an_answer_ends_the_wait_and_a_machine_does_not() {
        let c = db();
        let t = 1_800_000_000_000;
        let a = mail(&c, 11, "<a@me>", "me@work.example", "Quote", t, "", "");
        let b = mail(&c, 11, "<b@me>", "me@work.example", "Plan", t, "", "");
        set(&c, &[a, b], t + 3 * DAY).unwrap();
        assert_eq!(list(&c).unwrap().iter().map(|w| (w.mail, w.to.as_str(), w.folder_id)).collect::<Vec<_>>(), [(a, "Nadia Benali and 1 other", 11), (b, "Nadia Benali and 1 other", 11)]);
        // my own reminder, a bounce and a holiday note are no answers
        mail(&c, 11, "<a2@me>", "Me@Work.example", "Re: Quote", t + 1, "<a@me>", "<a@me>");
        mail(&c, 10, "<x1>", "MAILER-DAEMON@mx.example", "Undelivered", t + 1, "<a@me>", "");
        mail(&c, 10, "<x2>", "n@x.example", "Automatic reply: Quote", t + 1, "<a@me>", "<a@me>");
        assert_eq!(list(&c).unwrap().len(), 2);
        // a real one, to another of my addresses, further down the conversation
        mail(&c, 12, "<x3>", "b@y.example", "Re: Quote", t + 2, "<a2@me>", "<a@me> <a2@me>");
        assert_eq!(list(&c).unwrap().iter().map(|w| w.mail).collect::<Vec<_>>(), [b]);
        assert!(set(&c, &[a], t + 4 * DAY).is_err(), "it was answered already");
        // the email moved: it is still found
        c.execute("UPDATE messages SET folder_id=10 WHERE id=?1", [b]).unwrap();
        assert_eq!(list(&c).unwrap()[0].folder_id, 10);
        set(&c, &[b], 0).unwrap();
        assert!(list(&c).unwrap().is_empty());
    }

    #[test]
    fn microsoft_names_a_sent_email_anew_and_answers_still_count() {
        let c = db();
        let t = 1_800_000_000_000;
        let a = mail(&c, 11, "<a@me>", "me@work.example", "Quote", t, "", "");
        c.execute("UPDATE messages SET remote_uid=0 WHERE id=?1", [a]).unwrap();
        set(&c, &[a], t + 3 * DAY).unwrap();
        assert_eq!(crate::net::adopt_sent(&c, 11, "<new@prod.outlook.com>", "Other", t, 5).unwrap(), None);
        assert_eq!(crate::net::adopt_sent(&c, 11, "<new@prod.outlook.com>", "Quote", t + 4000, 5).unwrap(), Some(a), "the server's copy is the same email");
        assert_eq!(crate::net::adopt_sent(&c, 11, "<n2@prod.outlook.com>", "Quote", t + 4000, 6).unwrap(), None, "and only once");
        assert_eq!(list(&c).unwrap()[0].mail, a);
        mail(&c, 10, "<x3>", "n@x.example", "Re: Quote", t + 9000, "<new@prod.outlook.com>", "<new@prod.outlook.com>");
        assert!(list(&c).unwrap().is_empty());
    }

    #[test]
    fn an_email_from_somebody_waits_for_their_next_one() {
        let c = db();
        let now = db::now_ms();
        let first = mail(&c, 10, "<in>", "n@x.example", "Report", now - 5 * DAY, "", "");
        // what came before, and what I answer, doesn't count
        mail(&c, 10, "<in2>", "n@x.example", "Re: Report", now - 4 * DAY, "<in>", "<in>");
        set(&c, &[first], now + 2 * DAY).unwrap();
        mail(&c, 11, "<out>", "me@work.example", "Re: Report", now + 1000, "<in>", "<in>");
        let l = list(&c).unwrap();
        assert_eq!((l.len(), l[0].mail, l[0].theirs, l[0].due), (1, first, true, now + 2 * DAY));
        // moving it to another day keeps what it waits for
        answer(&c, &l[0].key, now + 3 * DAY).unwrap();
        assert!(list(&c).unwrap()[0].theirs);
        mail(&c, 10, "<in3>", "n@x.example", "Re: Report", now + 2000, "<out>", "<in> <out>");
        assert!(list(&c).unwrap().is_empty());
    }

    #[test]
    fn it_rings_until_it_is_answered_even_without_a_calendar() {
        let c = db();
        let t = 1_800_000_000_000;
        db::set_setting(&c, "cal.alarmPopups", &json!(false)).unwrap();
        let a = mail(&c, 11, "<a@me>", "me@work.example", "Quote", t, "", "");
        set(&c, &[a], t + 20 * DAY).unwrap();
        let (new, next) = crate::remind::fresh(&c, t).unwrap();
        assert!(new.is_empty());
        assert_eq!(next, Some(t + 20 * DAY), "Android's alarm is set for it, however far away");
        // the computer was off that day
        let late = t + 23 * DAY;
        let (new, _) = crate::remind::fresh(&c, late).unwrap();
        assert_eq!((new.len(), new[0].title.as_str(), new[0].mail), (1, "No reply from Nadia Benali and 1 other", a));
        assert!(crate::remind::line(&new[0], late).contains("Quote"));
        assert!(crate::remind::fresh(&c, late + 1).unwrap().0.is_empty(), "announced once");
        assert_eq!(crate::remind::due(&c, late + 1).unwrap().0.len(), 1, "but still open");
        // "Tomorrow": it goes away and rings again then
        crate::remind::set(&c, &[new[0].key.clone()], late + DAY, late).unwrap();
        assert!(crate::remind::due(&c, late + 2).unwrap().0.is_empty());
        let (again, _) = crate::remind::fresh(&c, late + DAY).unwrap();
        assert_eq!(again.len(), 1);
        crate::remind::set(&c, &[again[0].key.clone()], -1, late + DAY).unwrap();
        assert!(list(&c).unwrap().is_empty());
        let tom = morning(t, 1);
        assert!(tom > t && tom - t <= 2 * DAY);
    }

    #[test]
    fn a_reminder_of_an_older_version_still_works() {
        let c = db();
        let t = 1_800_000_000_000;
        db::save_record(&c, &Record { id: 0, kind: KIND.into(), parent_id: 2, data: json!({ "messageId": "<o@me>", "sentId": 7, "subject": "Old", "to": "bob@x.example", "from": "me@work.example", "due": t, "done": false }) }).unwrap();
        assert_eq!((list(&c).unwrap()[0].to.as_str(), list(&c).unwrap()[0].mail), ("bob@x.example", 0));
        mail(&c, 10, "<r>", "bob@x.example", "Re: Old", t - DAY, "<z>", "<o@me> <z>");
        assert!(list(&c).unwrap().is_empty());
    }

    #[test]
    fn names_of_the_people_who_should_answer() {
        assert_eq!(who("\"Benali, Nadia\" <n@x.example>"), "Benali, Nadia");
        assert_eq!(who("<n@x.example>, b@y, c@z"), "n@x.example and 2 others");
        assert_eq!(who(""), "");
    }
}
