//! Meetings: inviting people to an event, telling them about changes, and their answers.
//!
//! Google Calendar and Outlook email the guests themselves and collect the answers; Tamurt only
//! says so when it sends the event (calsync.rs). For every other calendar Tamurt writes the
//! invitations (iCalendar in an email, RFC 6047), and an answer that arrives by email is put on
//! the event when the email comes in.

use crate::calsync::{self, provider_for};
use crate::commands::AppState;
use crate::db::{self, Account, Record};
use crate::ical;
use crate::send::{self, addr_of, Compose};
use chrono::{Local, TimeZone, Utc};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use tauri::State;

type R<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn guests(d: &Value) -> Vec<Value> {
    d["guests"].as_array().cloned().unwrap_or_default()
}

fn mail_of(g: &Value) -> String {
    g["email"].as_str().unwrap_or("").trim().to_lowercase()
}

/// Every address that is the person's own.
fn my_addresses(c: &Connection) -> Vec<String> {
    let accounts = db::accounts(c).unwrap_or_default().into_iter().map(|a| a.email);
    let names = db::records(c, "identity").unwrap_or_default().into_iter().filter_map(|r| r.data["email"].as_str().map(String::from));
    accounts.chain(names).map(|e| e.trim().to_lowercase()).filter(|e| !e.is_empty()).collect()
}

fn i_organize(c: &Connection, d: &Value) -> bool {
    d["mine"].as_bool() == Some(true) || my_addresses(c).contains(&mail_of(&d["organizer"]))
}

fn times_changed(a: &Value, b: &Value) -> bool {
    ["start", "end", "allDay", "repeat", "rrule", "repeatUntil"].iter().any(|k| a[*k] != b[*k])
}

/// The window may hold an older copy of an event than the database: answers that came in
/// meanwhile stay.
pub fn keep_answers(old: &Value, new: &mut Value) {
    let had: HashMap<String, Value> = guests(old).iter().map(|g| (mail_of(g), g["status"].clone())).collect();
    for g in new["guests"].as_array_mut().into_iter().flatten() {
        if let Some(s) = had.get(&mail_of(g)) {
            g["status"] = s.clone();
        }
    }
}

/// "Friday, 8 January 2027, 14:00 to 15:00 (Europe/Zurich)"
fn when(d: &Value) -> String {
    let at = |k: &str| Local.timestamp_millis_opt(d[k].as_i64().unwrap_or(0)).single().unwrap_or_default();
    let (a, b) = (at("start"), at("end"));
    let day = |t: &chrono::DateTime<Local>| t.format("%A, %-d %B %Y").to_string();
    if d["allDay"].as_bool() == Some(true) {
        let last = b - chrono::Duration::hours(12);
        return if last.date_naive() <= a.date_naive() { day(&a) } else { format!("{} to {}", day(&a), day(&last)) };
    }
    let end = if a.date_naive() == b.date_naive() { b.format("%H:%M").to_string() } else { format!("{}, {}", day(&b), b.format("%H:%M")) };
    format!("{}, {} to {end} ({})", day(&a), a.format("%H:%M"), calsync::local_zone())
}

/// One email to some of the guests.
#[derive(Debug, Clone, PartialEq)]
struct Letter {
    to: Vec<String>,
    subject: String,
    text: String,
    calendar: String,
}

/// The file of an event made into an invitation or a cancellation.
fn file(method: &str, uid: &str, d: &Value, days: &[(i64, Value)], only: Option<i64>, seq: i64) -> String {
    let text = match only {
        Some(at) => ical::build(uid, false, &Value::Null, &[(at, d.clone())], ""),
        None => ical::build(uid, false, d, days, ""),
    };
    let mut out = String::new();
    for mut cal in ical::parse(&text).kids.into_iter().filter(|k| k.name == "VCALENDAR") {
        cal.set("CALSCALE", Some("CALSCALE:GREGORIAN".into()));
        cal.set("METHOD", Some(format!("METHOD:{method}")));
        for ev in cal.kids.iter_mut().filter(|k| k.name == "VEVENT") {
            // my reminder is mine, and the note to the calendar server is not for the guests
            ev.kids.retain(|k| k.name != "VALARM");
            ev.lines.iter_mut().for_each(|l| *l = l.replacen(";SCHEDULE-AGENT=CLIENT", "", 1));
            ev.set("SEQUENCE", Some(format!("SEQUENCE:{seq}")));
            if method == "CANCEL" {
                ev.set("STATUS", Some("STATUS:CANCELLED".into()));
            } else if ev.get("STATUS").is_none() {
                ev.lines.push("STATUS:CONFIRMED".into());
            }
        }
        cal.write(&mut out);
    }
    out
}

/// The emails that a change needs: `before` and `after` are the event as it was and is (Null when
/// it wasn't there, or is gone). `only`: one day of a repeating event, by when it was planned.
fn letters(uid: &str, before: &Value, after: &Value, days: &[(i64, Value)], only: Option<i64>, seq: i64, word: &str) -> Vec<Letter> {
    let (was, is) = (guests(before), guests(after));
    let has = |l: &[Value], g: &Value| l.iter().any(|x| mail_of(x) == mail_of(g));
    let changed = before.is_null() || ["title", "location", "description", "skip"].iter().any(|k| before[*k] != after[*k] && !(before[*k].is_null() && after[*k].as_array().is_some_and(|a| a.is_empty()))) || times_changed(before, after);
    let gone: Vec<Value> = was.iter().filter(|g| after.is_null() || !has(&is, g)).cloned().collect();
    let asked: Vec<Value> = is.iter().filter(|g| changed || !has(&was, g)).cloned().collect();
    let d = if after.is_null() { before } else { after };
    let title = |d: &Value| d["title"].as_str().unwrap_or("").replace(['\r', '\n'], " ");
    let name = |g: &Value| {
        let n: String = g["name"].as_str().unwrap_or("").chars().filter(|c| !c.is_control() && !"\"<>".contains(*c)).collect();
        if n.trim().is_empty() { mail_of(g) } else { format!("\"{}\" <{}>", n.trim(), mail_of(g)) }
    };
    let text = |first: &str, d: &Value| {
        let mut l = vec![first.to_string(), String::new(), title(d), when(d)];
        l.extend([d["location"].as_str().unwrap_or("").trim().to_string()].into_iter().filter(|s| !s.is_empty()));
        for more in [word, d["description"].as_str().unwrap_or("").trim()] {
            if !more.is_empty() {
                l.extend([String::new(), more.to_string()]);
            }
        }
        l.join("\n")
    };
    let host = match d["organizer"]["name"].as_str().unwrap_or("").trim() { "" => mail_of(&d["organizer"]), n => n.to_string() };
    let mut out = vec![];
    if !gone.is_empty() {
        // someone taken off the list hears that it is off for them; the others hear nothing of it
        let mut d = before.clone();
        d["guests"] = json!(gone);
        out.push(Letter { to: gone.iter().map(name).collect(), subject: format!("Cancelled: {}", title(before)), text: text(&format!("{host} cancelled this event."), before), calendar: file("CANCEL", uid, &d, &[], only, seq) });
    }
    let calendar = if asked.is_empty() { String::new() } else { file("REQUEST", uid, after, days, only, seq) };
    let (news, known): (Vec<Value>, Vec<Value>) = asked.into_iter().partition(|g| !has(&was, g));
    if !news.is_empty() {
        out.push(Letter { to: news.iter().map(name).collect(), subject: format!("Invitation: {}", title(after)), text: text(&format!("{host} invites you."), after), calendar: calendar.clone() });
    }
    if !known.is_empty() {
        out.push(Letter { to: known.iter().map(name).collect(), subject: format!("Changed: {}", title(after)), text: text(&format!("{host} changed this event. Please answer again."), after), calendar });
    }
    out
}

/// The account that writes to the guests: the one with the organizer's address.
fn sender(c: &Connection, d: &Value) -> R<(Account, String, String)> {
    let at = mail_of(&d["organizer"]);
    let all = db::accounts(c)?;
    let who = db::records(c, "identity")?.into_iter().find(|r| r.data["email"].as_str().is_some_and(|e| e.trim().eq_ignore_ascii_case(&at)));
    let can = |a: &&Account| matches!(a.kind.as_str(), "imap" | "pop3");
    let acc = all.iter().find(|a| can(a) && a.email.eq_ignore_ascii_case(&at)).or_else(|| all.iter().find(|a| can(a) && who.as_ref().is_some_and(|w| w.parent_id == a.id)));
    let acc = acc.ok_or("None of your email accounts has the address that organizes this event, so the guests can't be told. Open the event and choose who invites.")?;
    let name = [d["organizer"]["name"].as_str(), who.as_ref().and_then(|w| w.data["name"].as_str()), Some(&acc.full_name)].into_iter().flatten().find(|n| !n.trim().is_empty()).unwrap_or("").to_string();
    Ok((acc.clone(), name, at))
}

/// Puts the emails in the Outbox, from where they go at once, or as soon as there is a connection.
fn post(c: &Connection, d: &Value, list: Vec<Letter>) -> R<()> {
    if list.is_empty() {
        return Ok(());
    }
    let (acc, name, at) = sender(c, d)?;
    for l in list {
        let m = Compose { account_id: acc.id, from_name: name.clone(), from_addr: at.clone(), to: l.to, subject: l.subject, body_text: l.text, calendar: l.calendar, priority: 3, ..Default::default() };
        send::queue(c, &m, db::now_ms(), false)?;
    }
    Ok(())
}

/// A few words to the guests about a change or a cancellation that the calendar service announces
/// without them.
pub fn word(c: &Connection, acc: &Account, d: &Value, what: &str, words: &str) -> R<()> {
    let to: Vec<String> = guests(d).iter().map(mail_of).filter(|e| !e.is_empty() && !e.eq_ignore_ascii_case(&acc.email)).collect();
    if words.trim().is_empty() || to.is_empty() {
        return Ok(());
    }
    let title = d["title"].as_str().unwrap_or("").replace(['\r', '\n'], " ");
    let m = Compose { account_id: acc.id, from_name: acc.full_name.clone(), from_addr: acc.email.clone(), to, subject: format!("{what}: {title}"), body_text: format!("{}\n\n{title}\n{}", words.trim(), when(d)), priority: 3, ..Default::default() };
    send::queue(c, &m, db::now_ms(), false).map(|_| ())
}

fn record(c: &Connection, id: i64) -> R<Option<Record>> {
    Ok(db::records(c, "event")?.into_iter().find(|r| r.id == id))
}

fn days(c: &Connection, master: i64) -> R<Vec<(i64, Value)>> {
    Ok(crate::dav::days_of(&db::records(c, "event")?, master))
}

/// Google and Outlook tell the guests themselves: the account behind such a calendar.
fn service(c: &Connection, calendar: i64) -> Option<Account> {
    calsync::synced_calendar(c, calendar).and_then(|a| db::account(c, a).ok()).filter(|a| provider_for(a).is_some_and(|p| p != "dav"))
}

/// What an event of Tamurt's own (or a CalDAV) calendar needs before its guests hear of it: an id,
/// a version, and no answers to an older time.
fn ready(before: &Value, d: &mut Value) {
    if d["uid"].as_str().unwrap_or("").is_empty() {
        d["uid"] = json!(format!("{:016x}{:016x}@tamurt", rand::random::<u64>(), rand::random::<u64>()));
    }
    d["seq"] = json!(before["seq"].as_i64().map_or(0, |n| n + 1));
    if !before.is_null() && times_changed(before, d) {
        for g in d["guests"].as_array_mut().into_iter().flatten() {
            g["status"] = json!("");
        }
    }
}

/// What became of the invitations.
#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Told {
    pub id: i64,
    /// why they haven't gone yet; they go by themselves later
    pub waiting: String,
}

/// Sends the change to Google or Outlook now, and says what went wrong, if anything did.
fn sync_now(c: &Connection, acc: &Account, id: i64) -> R<String> {
    for _ in 0..40 {
        if !calsync::busy(acc.id) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    let r = calsync::sync_account(c, acc);
    let waits = id > 0 && record(c, id)?.is_some_and(|x| x.data["dirty"].as_bool() == Some(true));
    Ok(match r { Err(e) if waits || id == 0 => e, _ => String::new() })
}

/// Saves an event of a calendar that Tamurt keeps itself, and writes to the guests.
fn save_own(c: &Connection, mut rec: Record, words: &str) -> R<(i64, Option<i64>)> {
    let before = if rec.id > 0 { record(c, rec.id)?.map(|r| r.data).unwrap_or(Value::Null) } else { Value::Null };
    keep_answers(&before, &mut rec.data);
    if !before["uid"].is_null() {
        rec.data["uid"] = before["uid"].clone();
    }
    ready(&before, &mut rec.data);
    let d = rec.data.clone();
    // nothing is saved when nobody can write to the guests
    sender(c, &d)?;
    let tx = c.unchecked_transaction().map_err(err)?;
    let id = db::save_record(c, &rec)?;
    // an event that had no guests until now is news to all of them
    let known = if guests(&before).is_empty() { Value::Null } else { before };
    post(c, &d, letters(d["uid"].as_str().unwrap_or(""), &known, &d, &days(c, id)?, None, d["seq"].as_i64().unwrap_or(0), words))?;
    let account = calsync::note_saved(c, id);
    tx.commit().map_err(err)?;
    Ok((id, account))
}

/// Changes or cancels days of a repeating meeting in such a calendar, and writes to the guests.
fn change_own(c: &Connection, id: i64, day: i64, scope: &str, new: Option<&Value>, words: &str) -> R<Option<i64>> {
    let rec = record(c, id)?.ok_or("This event isn't here any more. It was changed or deleted on another device.")?;
    let master = match rec.data["partOf"].as_i64() { Some(m) => record(c, m)?.ok_or("The repeating event isn't here any more.")?, None => rec.clone() };
    sender(c, &master.data)?;
    let uid = master.data["uid"].as_str().unwrap_or("").to_string();
    let seq = master.data["seq"].as_i64().map_or(0, |n| n + 1);
    let mut old_day = days(c, master.id)?.into_iter().find(|(at, _)| *at == day).map(|(_, d)| d).unwrap_or_else(|| {
        let mut d = master.data.clone();
        d["end"] = json!(day + d["end"].as_i64().unwrap_or(0) - d["start"].as_i64().unwrap_or(0));
        d["start"] = json!(day);
        d
    });
    for (k, v) in [("repeat", json!("none")), ("rrule", json!("")), ("repeatUntil", Value::Null), ("skip", json!([]))] {
        old_day[k] = v;
    }
    let tx = c.unchecked_transaction().map_err(err)?;
    let new = new.map(|n| {
        let mut n = n.clone();
        keep_answers(&master.data, &mut n);
        n
    });
    let account = crate::series::change_in(c, id, day, scope, new.as_ref(), None)?;
    if scope == "one" {
        let now = days(c, master.id)?.into_iter().find(|(at, _)| *at == day).map(|(_, d)| d).filter(|_| new.is_some()).unwrap_or(Value::Null);
        post(c, &master.data, letters(&uid, &old_day, &now, &[], Some(day), seq, words))?;
    }
    if let Some(mut m) = record(c, master.id)? {
        let before = master.data.clone();
        if scope == "one" {
            m.data["seq"] = json!(seq);
        } else {
            ready(&before, &mut m.data);
        }
        db::save_record(c, &m)?;
        if scope != "one" {
            post(c, &m.data, letters(&uid, &before, &m.data, &days(c, m.id)?, None, seq, words))?;
        }
    } else {
        post(c, &master.data, letters(&uid, &master.data, &Value::Null, &[], None, seq, words))?;
    }
    // "this and later" made a second event out of the first: an invitation of its own
    for mut r in db::records(c, "event")?.into_iter().filter(|r| r.parent_id == master.parent_id && r.data["partOf"].is_null() && !guests(&r.data).is_empty() && r.data["uid"].as_str().unwrap_or("").is_empty()) {
        if !i_organize(c, &r.data) {
            continue;
        }
        ready(&Value::Null, &mut r.data);
        r.data["guests"].as_array_mut().into_iter().flatten().for_each(|g| g["status"] = json!(""));
        db::save_record(c, &r)?;
        post(c, &r.data, letters(r.data["uid"].as_str().unwrap_or(""), &Value::Null, &r.data, &days(c, r.id)?, None, 0, words))?;
    }
    tx.commit().map_err(err)?;
    Ok(account)
}

fn cancel_own(c: &Connection, rec: &Record, words: &str) -> R<Option<i64>> {
    let tx = c.unchecked_transaction().map_err(err)?;
    let seq = rec.data["seq"].as_i64().map_or(0, |n| n + 1);
    post(c, &rec.data, letters(rec.data["uid"].as_str().unwrap_or(""), &rec.data, &Value::Null, &[], None, seq, words))?;
    let account = calsync::note_deleting(c, rec.id);
    c.execute("DELETE FROM records WHERE id=?1 OR (kind='event' AND json_extract(data,'$.partOf')=?1)", [rec.id]).map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(account)
}

/// Saves a meeting and tells its guests.
#[tauri::command]
pub async fn save_meeting(app: tauri::AppHandle, state: State<'_, AppState>, rec: Record, words: String) -> R<Told> {
    let path = state.db_path.clone();
    send::blocking(move || {
        let c = db::open(&path)?;
        let mut rec = rec;
        let Some(acc) = service(&c, rec.parent_id) else {
            let (id, account) = save_own(&c, rec, words.trim())?;
            crate::setsync::record_changed("event");
            if let Some(a) = account {
                crate::commands::sync_calendar_soon(&app, path, a);
            }
            return Ok(Told { id, waiting: String::new() });
        };
        rec.data["mine"] = json!(true);
        rec.data["tell"] = json!({ "message": words.trim() });
        if rec.id > 0 {
            crate::commands::keep_server_fields(&c, &mut rec);
        }
        let id = db::save_record(&c, &rec)?;
        calsync::note_saved(&c, id);
        let waiting = sync_now(&c, &acc, id)?;
        let _ = tauri::Emitter::emit(&app, "calendar-changed", acc.id);
        Ok(Told { id, waiting })
    })
    .await
}

/// Changes (`data`) or cancels (null) days of a repeating meeting, or cancels a single one
/// (`scope` empty), and tells its guests.
#[tauri::command]
pub async fn change_meeting(app: tauri::AppHandle, state: State<'_, AppState>, id: i64, day: i64, scope: String, data: Option<Value>, words: String) -> R<Told> {
    let path = state.db_path.clone();
    send::blocking(move || {
        let c = db::open(&path)?;
        let words = words.trim();
        let rec = record(&c, id)?.ok_or("This event isn't here any more. It was changed or deleted on another device.")?;
        let Some(acc) = service(&c, rec.parent_id) else {
            let account = if scope.is_empty() { cancel_own(&c, &rec, words)? } else { change_own(&c, id, day, &scope, data.as_ref(), words)? };
            crate::setsync::record_changed("event");
            if let Some(a) = account {
                crate::commands::sync_calendar_soon(&app, path, a);
            }
            return Ok(Told { id, waiting: String::new() });
        };
        if scope.is_empty() {
            let mut rec = rec;
            rec.data["tell"] = json!({ "message": words });
            db::save_record(&c, &rec)?;
            calsync::note_deleting(&c, id);
            c.execute("DELETE FROM records WHERE id=?1", [id]).map_err(err)?;
        } else {
            crate::series::change(&c, id, day, &scope, data.as_ref(), Some(words))?;
        }
        let waiting = sync_now(&c, &acc, if data.is_some() { id } else { 0 })?;
        let _ = tauri::Emitter::emit(&app, "calendar-changed", acc.id);
        Ok(Told { id, waiting })
    })
    .await
}

// ---------------------------------------------------------------- answers

/// Puts the answers in a new email on the event they are for. Only somebody who was invited can
/// answer, and only from their own address or another one at the same place.
pub fn take_answers(c: &Connection, message: i64, from: &str) -> R<usize> {
    let files: Vec<Vec<u8>> = {
        let mut st = c.prepare("SELECT data FROM attachments WHERE message_id=?1 AND (mime IN ('text/calendar','application/ics') OR lower(filename) LIKE '%.ics') AND size < 500000").map_err(err)?;
        let l = st.query_map([message], |r| r.get(0)).map_err(err)?.flatten().collect();
        l
    };
    let mut n = 0;
    for f in files {
        let text = String::from_utf8_lossy(&f).into_owned();
        n += take_answer(c, &text, from)? as usize;
    }
    Ok(n)
}

fn take_answer(c: &Connection, text: &str, from: &str) -> R<bool> {
    let Some(a) = crate::invite::read(text, &[]).filter(|a| a.method == "reply") else { return Ok(false) };
    let Some(p) = a.people.first().filter(|p| !p.status.is_empty()) else { return Ok(false) };
    let place = |e: &str| e.rsplit('@').next().unwrap_or("").to_lowercase();
    if a.uid.is_empty() || (!addr_of(from).eq_ignore_ascii_case(&p.email) && place(&addr_of(from)) != place(&p.email)) {
        return Ok(false);
    }
    let all = db::records(c, "event")?;
    let Some(master) = all.iter().find(|r| r.data["uid"].as_str() == Some(&a.uid) && r.data["partOf"].is_null() && !guests(&r.data).is_empty()) else { return Ok(false) };
    // an answer for one day goes on that day, when it is one of its own
    let rec = if a.one_day { all.iter().find(|r| r.data["partOf"].as_i64() == Some(master.id) && (r.data["origStart"].as_i64() == Some(a.start) || r.data["start"].as_i64() == Some(a.start))) } else { Some(master) };
    let Some(mut rec) = rec.cloned() else { return Ok(false) };
    // the answer is to an older time than the one that was sent last
    if !a.one_day && a.sequence < master.data["seq"].as_i64().unwrap_or(0) && (rec.data["start"].as_i64() != Some(a.start) || rec.data["end"].as_i64() != Some(a.end)) {
        return Ok(false);
    }
    let mut changed = false;
    for g in rec.data["guests"].as_array_mut().into_iter().flatten() {
        if mail_of(g) == p.email.trim().to_lowercase() && g["status"].as_str() != Some(&p.status) {
            g["status"] = json!(p.status);
            changed = true;
        }
    }
    if changed {
        db::save_record(c, &rec)?;
        calsync::note_saved(c, rec.id);
    }
    Ok(changed)
}

// ---------------------------------------------------------------- free times

/// Microsoft hands out free times only between work and school accounts.
fn personal(email: &str) -> bool {
    let host = email.rsplit('@').next().unwrap_or("").to_lowercase();
    ["outlook.", "hotmail.", "live.", "msn."].iter().any(|h| host.starts_with(h)) || host == "passport.com"
}

fn read_schedules(v: &Value) -> HashMap<String, Vec<(i64, i64)>> {
    let time = |t: &Value| t["dateTime"].as_str().and_then(|s| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").ok()).map(|t| Utc.from_utc_datetime(&t).timestamp_millis());
    v["value"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["error"].is_null())
        .filter_map(|s| {
            let busy = s["scheduleItems"].as_array().into_iter().flatten().filter(|i| !matches!(i["status"].as_str(), Some("free" | "workingElsewhere"))).filter_map(|i| Some((time(&i["start"])?, time(&i["end"])?))).collect();
            Some((s["scheduleId"].as_str()?.to_lowercase(), busy))
        })
        .collect()
}

/// When these people are busy, as far as the calendar service says it. Who isn't in the answer
/// doesn't share it with this account.
#[tauri::command]
pub async fn guest_times(state: State<'_, AppState>, calendar_id: i64, emails: Vec<String>, from: i64, to: i64) -> R<HashMap<String, Vec<(i64, i64)>>> {
    let path = state.db_path.clone();
    send::blocking(move || {
        let c = db::open(&path)?;
        let Some(acc) = service(&c, calendar_id).filter(|a| a.oauth_provider == "microsoft" && !personal(&a.email) && !emails.is_empty()) else { return Ok(HashMap::new()) };
        let at = |ms: i64| json!({ "dateTime": Utc.timestamp_millis_opt(ms).single().unwrap_or_default().format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": "UTC" });
        let ask = json!({ "schedules": emails.iter().take(20).collect::<Vec<_>>(), "startTime": at(from), "endTime": at(to.min(from + 42 * 86_400_000)), "availabilityViewInterval": 30 });
        let v = calsync::call("microsoft-calendar", "POST", "https://graph.microsoft.com/v1.0/me/calendar/getSchedule", &calsync::token(&c, &acc)?, Some(&ask))?;
        Ok(read_schedules(&v))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3_600_000;
    const DAY: i64 = 24 * H;

    fn db() -> (Connection, i64) {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(name,email,full_name,kind) VALUES('Sara','sara@example.com','Sara Idrissi','imap')", []).unwrap();
        let cal = db::save_record(&c, &Record { id: 0, kind: "calendar".into(), parent_id: 0, data: json!({ "name": "Personal" }) }).unwrap();
        (c, cal)
    }

    fn meeting(repeat: &str) -> Value {
        let start = Local.with_ymd_and_hms(2027, 1, 8, 14, 0, 0).unwrap().timestamp_millis();
        json!({ "title": "Release planning", "location": "meet.example.com/roadmap", "description": "Read the draft", "start": start, "end": start + H, "allDay": false, "repeat": repeat, "rrule": "", "repeatUntil": null, "reminder": 15,
            "organizer": { "name": "Sara Idrissi", "email": "sara@example.com" },
            "guests": [{ "name": "Tom, the baker", "email": "Tom@example.org", "status": "" }, { "name": "", "email": "elena@example.net", "status": "" }] })
    }

    /// What waits in the Outbox: (to, subject, the calendar part)
    fn outbox(c: &Connection) -> Vec<(String, String, String)> {
        let mut st = c.prepare("SELECT to_addrs, subject, json_extract(compose_meta,'$.calendar') FROM messages ORDER BY id").unwrap();
        let l: Vec<_> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().flatten().collect();
        drop(st);
        c.execute("DELETE FROM messages", []).unwrap();
        l
    }

    fn save(c: &Connection, cal: i64, id: i64, d: &Value) -> i64 {
        save_own(c, Record { id, kind: "event".into(), parent_id: cal, data: d.clone() }, "").unwrap().0
    }

    fn data(c: &Connection, id: i64) -> Value {
        record(c, id).unwrap().unwrap().data
    }

    fn reply(uid: &str, d: &Value, who: &str, part: &str, seq: i64) -> String {
        let t = |k: &str| Utc.timestamp_millis_opt(d[k].as_i64().unwrap()).unwrap().format("%Y%m%dT%H%M%SZ").to_string();
        format!("BEGIN:VCALENDAR\r\nMETHOD:REPLY\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nSEQUENCE:{seq}\r\nDTSTART:{}\r\nDTEND:{}\r\nORGANIZER:mailto:sara@example.com\r\nATTENDEE;PARTSTAT={part};CN=X:mailto:{who}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n", t("start"), t("end"))
    }

    #[test]
    fn guests_are_invited_told_and_let_go() {
        let (c, cal) = db();
        let id = save(&c, cal, 0, &meeting("none"));
        let out = outbox(&c);
        assert_eq!(out.len(), 1, "one email to everybody");
        assert!(out[0].0.contains("tom@example.org") && out[0].0.contains("elena@example.net"), "{}", out[0].0);
        assert_eq!(out[0].1, "Invitation: Release planning");
        let ics = crate::invite::read(&out[0].2, &["elena@example.net".into()]).unwrap();
        assert_eq!((ics.method.as_str(), ics.sequence, ics.me.as_str(), ics.people.len()), ("request", 0, "elena@example.net", 2));
        assert_eq!(ics.organizer.unwrap().email, "sara@example.com");
        assert_eq!(ics.people[0].name, "Tom, the baker");
        assert!(!out[0].2.contains("VALARM") && !out[0].2.contains("SCHEDULE-AGENT"), "{}", out[0].2);
        // the answers
        let d = data(&c, id);
        let uid = d["uid"].as_str().unwrap().to_string();
        assert!(take_answer(&c, &reply(&uid, &d, "tom@example.org", "ACCEPTED", 0), "Tom <tom@example.org>").unwrap());
        assert!(take_answer(&c, &reply(&uid, &d, "elena@example.net", "TENTATIVE", 0), "elena.rossi@example.net").unwrap(), "another address at the same place");
        assert!(!take_answer(&c, &reply(&uid, &d, "elena@example.net", "DECLINED", 0), "someone@evil.example").unwrap(), "not from her");
        assert!(!take_answer(&c, &reply(&uid, &d, "nobody@example.org", "ACCEPTED", 0), "nobody@example.org").unwrap(), "wasn't invited");
        assert!(!take_answer(&c, &reply("other", &d, "tom@example.org", "DECLINED", 0), "tom@example.org").unwrap());
        let said = |c: &Connection| guests(&data(c, id)).iter().map(|g| g["status"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(said(&c), ["accepted", "tentative"]);
        // one more guest, from a window that doesn't know the answers yet: only the new one hears of it
        let mut more = meeting("none");
        more["guests"].as_array_mut().unwrap().push(json!({ "name": "Omar", "email": "omar@example.org", "status": "" }));
        save(&c, cal, id, &more);
        let out = outbox(&c);
        assert_eq!((out.len(), out[0].0.as_str(), out[0].1.as_str()), (1, "\"Omar\" <omar@example.org>", "Invitation: Release planning"));
        assert_eq!(said(&c), ["accepted", "tentative", ""]);
        assert_eq!(data(&c, id)["uid"], json!(uid), "still the same event");
        // a new time, without Omar: he is let go, the others are asked again
        let mut later = meeting("none");
        for k in ["start", "end"] {
            later[k] = json!(later[k].as_i64().unwrap() + H);
        }
        save(&c, cal, id, &later);
        let out = outbox(&c);
        assert_eq!(out.iter().map(|o| o.1.as_str()).collect::<Vec<_>>(), ["Cancelled: Release planning", "Changed: Release planning"]);
        assert!(out[0].2.contains("METHOD:CANCEL") && out[0].2.contains("omar@example.org") && !out[0].2.contains("elena"), "{}", out[0].2);
        assert!(out[1].2.contains("SEQUENCE:2"), "{}", out[1].2);
        assert_eq!(said(&c), ["", ""]);
        assert!(!take_answer(&c, &reply(&uid, &d, "tom@example.org", "ACCEPTED", 0), "tom@example.org").unwrap(), "that was for the old time");
        assert!(take_answer(&c, &reply(&uid, &data(&c, id), "tom@example.org", "ACCEPTED", 2), "tom@example.org").unwrap());
        // called off
        cancel_own(&c, &record(&c, id).unwrap().unwrap(), "Sorry").unwrap();
        let out = outbox(&c);
        assert_eq!((out.len(), out[0].1.as_str()), (1, "Cancelled: Release planning"));
        assert!(out[0].2.contains("STATUS:CANCELLED") && out[0].2.contains("SEQUENCE:3"));
        assert!(record(&c, id).unwrap().is_none());
    }

    #[test]
    fn a_reminder_of_mine_is_nobody_elses_business() {
        let d = meeting("none");
        let mut e = d.clone();
        e["reminder"] = json!(60);
        assert!(letters("u", &d, &e, &[], None, 1, "").is_empty());
        e["title"] = json!("Planning");
        assert_eq!(letters("u", &d, &e, &[], None, 1, "").len(), 1);
    }

    #[test]
    fn days_of_a_repeating_meeting() {
        let (c, cal) = db();
        let d = meeting("weekly");
        let start = d["start"].as_i64().unwrap();
        let id = save(&c, cal, 0, &d);
        assert!(outbox(&c)[0].2.contains("RRULE:FREQ=WEEKLY"));
        // one day an hour later
        let (w1, w2, w3) = (start + 7 * DAY, start + 14 * DAY, start + 21 * DAY);
        let mut n = meeting("weekly");
        (n["start"], n["end"]) = (json!(w1 + H), json!(w1 + 2 * H));
        change_own(&c, id, w1, "one", Some(&n), "Late train").unwrap();
        let out = outbox(&c);
        assert_eq!((out.len(), out[0].1.as_str()), (1, "Changed: Release planning"));
        let i = crate::invite::read(&out[0].2, &[]).unwrap();
        assert!(i.one_day && i.start == w1 + H && i.method == "request", "{}", out[0].2);
        assert!(!out[0].2.contains("RRULE"));
        // one day off
        change_own(&c, id, w2, "one", None, "").unwrap();
        let out = outbox(&c);
        let i = crate::invite::read(&out[0].2, &[]).unwrap();
        assert!(out.len() == 1 && i.one_day && i.start == w2 && i.method == "cancel", "{out:?}");
        // from the third week on in another place: the old one ends, a new one begins
        let mut n = meeting("weekly");
        (n["start"], n["end"], n["location"]) = (json!(w3), json!(w3 + H), json!("Room 5"));
        change_own(&c, id, w3, "later", Some(&n), "").unwrap();
        let out = outbox(&c);
        assert_eq!(out.iter().map(|o| o.1.as_str()).collect::<Vec<_>>(), ["Changed: Release planning", "Invitation: Release planning"]);
        assert!(out[0].2.contains("UNTIL=") && out[1].2.contains("LOCATION:Room 5"));
        let uid = |t: &str| crate::invite::read(t, &[]).unwrap().uid;
        assert_ne!(uid(&out[0].2), uid(&out[1].2));
        // and all of it off
        change_own(&c, id, start, "all", None, "").unwrap();
        assert!(outbox(&c)[0].2.contains("METHOD:CANCEL"));
        assert!(record(&c, id).unwrap().is_none());
    }

    #[test]
    fn nothing_is_saved_when_nobody_can_write() {
        let (c, cal) = db();
        let mut d = meeting("none");
        d["organizer"]["email"] = json!("gone@example.com");
        assert!(save_own(&c, Record { id: 0, kind: "event".into(), parent_id: cal, data: d }, "").unwrap_err().contains("choose who invites"));
        assert!(db::records(&c, "event").unwrap().is_empty() && outbox(&c).is_empty());
    }

    #[test]
    fn the_email_is_one_that_calendars_read() {
        let d = meeting("none");
        let l = letters("u1", &Value::Null, &d, &[], None, 0, "").remove(0);
        assert!(l.text.starts_with("Sara Idrissi invites you.\n\nRelease planning\nFriday, 8 January 2027, 14:00 to 15:00 ("), "{}", l.text);
        let o = send::Outgoing { from: "Sara <sara@example.com>".into(), to: l.to, subject: l.subject, text: l.text, calendar: l.calendar, ..Default::default() };
        let raw = String::from_utf8(send::build_lettre(&o).unwrap().formatted()).unwrap();
        assert!(raw.contains("text/calendar; charset=utf-8; method=REQUEST"), "{raw}");
        assert!(raw.contains("multipart/alternative") && raw.contains("invite.ics"));
        let m = crate::net::parse_raw(raw.as_bytes(), 1, 1).unwrap();
        assert!(m.attachments.iter().any(|a| crate::invite::read(&String::from_utf8_lossy(&a.2), &[]).is_some_and(|i| i.uid == "u1")));
    }

    #[test]
    fn guests_in_a_calendar_file() {
        let base = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:x\r\nDTSTART:20270108T130000Z\r\nDTEND:20270108T140000Z\r\nSUMMARY:Lab\r\nORGANIZER;CN=Ana:mailto:ana@x.example\r\nATTENDEE;CN=Ana;PARTSTAT=ACCEPTED:mailto:ana@x.example\r\nATTENDEE;CN=Bo;PARTSTAT=DECLINED;X-ODD=1:mailto:bo@x.example\r\nATTENDEE;CUTYPE=ROOM;CN=B5:mailto:b5@x.example\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let e = ical::entries(base).remove(0);
        assert_eq!(e.data["guests"], json!([{ "name": "Bo", "email": "bo@x.example", "status": "declined" }]));
        assert_eq!(e.data["organizer"]["email"], "ana@x.example");
        // another title: the people stay exactly as they were
        let mut d = e.data.clone();
        d["title"] = json!("Lab 2");
        let same = ical::build("x", false, &d, &[], base);
        assert!(same.contains("X-ODD=1") && same.contains("CN=Ana;PARTSTAT=ACCEPTED"), "{same}");
        // one more guest: the room stays, and the server is told that Tamurt writes the emails
        d["guests"].as_array_mut().unwrap().push(json!({ "name": "Cy", "email": "cy@x.example", "status": "" }));
        let more = ical::build("x", false, &d, &[], base).replace("\r\n ", "");
        assert!(more.contains("B5") && more.contains("CN=\"Cy\"") && more.matches("SCHEDULE-AGENT=CLIENT").count() == 2, "{more}");
        assert_eq!(ical::entries(&more).remove(0).data["guests"].as_array().unwrap().len(), 2);
        // nobody left: no meeting any more
        d["guests"] = json!([]);
        let none = ical::build("x", false, &d, &[], base);
        assert!(!none.contains("ORGANIZER") && !none.contains("mailto:bo"), "{none}");
    }

    #[test]
    fn google_and_outlook_people() {
        let g = json!({ "id": "e", "summary": "S", "start": { "dateTime": "2027-01-08T13:00:00Z" }, "end": { "dateTime": "2027-01-08T14:00:00Z" }, "hangoutLink": "https://meet.google.com/abc",
            "organizer": { "email": "sara@example.com", "self": true },
            "attendees": [{ "email": "sara@example.com", "organizer": true, "self": true, "responseStatus": "accepted" }, { "email": "tom@example.org", "displayName": "Tom", "responseStatus": "accepted", "additionalGuests": 1 }, { "email": "room@example.com", "resource": true }] });
        let r = calsync::google_event(&g).unwrap();
        assert!(r.mine && r.guests == vec![json!({ "name": "Tom", "email": "tom@example.org", "status": "accepted" })] && r.join.ends_with("abc"));
        let mut d = json!({});
        assert!(calsync::apply_remote(&mut d, &r) && !calsync::apply_remote(&mut d, &r));
        // the same people at the same time: nothing about them is sent
        let mut b = json!({});
        calsync::invite_people("google-calendar", &mut b, &d, &g);
        assert!(b["attendees"].is_null());
        // one more, who doesn't change what the server knows about the others
        d["guests"].as_array_mut().unwrap().push(json!({ "name": "", "email": "New@example.org" }));
        calsync::invite_people("google-calendar", &mut b, &d, &g);
        let a = b["attendees"].as_array().unwrap();
        assert_eq!(a.len(), 4, "{a:?}");
        assert!(a.iter().any(|x| x["additionalGuests"] == 1 && x["responseStatus"] == "accepted") && a.iter().any(|x| x["resource"] == true) && a.iter().any(|x| x["email"] == "new@example.org"));
        // another time: asked again
        d["start"] = json!(d["start"].as_i64().unwrap() + H);
        calsync::invite_people("google-calendar", &mut b, &d, &g);
        assert!(b["attendees"].as_array().unwrap().iter().any(|x| x["email"] == "tom@example.org" && x["responseStatus"] == "needsAction"));
        // somebody else's meeting: never touched
        d["mine"] = json!(false);
        let mut b = json!({});
        calsync::invite_people("google-calendar", &mut b, &d, &g);
        assert!(b["attendees"].is_null());
        let m = json!({ "id": "e", "subject": "S", "start": { "dateTime": "2027-01-08T13:00:00" }, "end": { "dateTime": "2027-01-08T14:00:00" }, "isOrganizer": true, "organizer": { "emailAddress": { "name": "Sara", "address": "outlook_1@outlook.com" } }, "onlineMeeting": { "joinUrl": "https://teams.microsoft.com/l/1" },
            "attendees": [{ "type": "required", "status": { "response": "tentativelyAccepted" }, "emailAddress": { "name": "Tom", "address": "tom@example.org" } }] });
        let r = calsync::graph_event(&m).unwrap();
        assert!(r.mine && r.guests[0]["status"] == "tentative" && r.join.contains("teams"));
        assert_eq!(calsync::say("google-calendar", true, true), "?sendUpdates=all");
        assert_eq!(calsync::say("google-calendar", false, false), "");
        assert_eq!(calsync::say("microsoft-calendar", true, true), "");
    }

    #[test]
    fn free_times_from_outlook() {
        let v = json!({ "value": [
            { "scheduleId": "Tom@work.example", "scheduleItems": [{ "status": "busy", "start": { "dateTime": "2027-01-08T10:00:00.0000000" }, "end": { "dateTime": "2027-01-08T11:30:00.0000000" } }, { "status": "free", "start": { "dateTime": "2027-01-08T12:00:00.0000000" }, "end": { "dateTime": "2027-01-08T13:00:00.0000000" } }] },
            { "scheduleId": "else@x.example", "error": { "message": "not found" } }] });
        let r = read_schedules(&v);
        assert_eq!(r.len(), 1);
        assert_eq!(r["tom@work.example"], vec![(1_799_402_400_000, 1_799_407_800_000)]);
        assert!(personal("a@hotmail.com") && personal("a@outlook.com") && !personal("a@unibe.ch"));
    }
}
