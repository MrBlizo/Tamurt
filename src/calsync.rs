//! The calendar of a Google or Outlook account, kept the same in Tamurt and on the server.
//!
//! Each synced account gets a calendar of its own in Tamurt ("you@gmail.com"). Events
//! come from Google Calendar or Outlook (Microsoft Graph) with repeating events spread
//! out into their days, so both services look alike. Changes made in Tamurt are marked
//! `dirty` and sent first; deletions wait as `caldel` records until the server has them.
//! Then the server's events in a window around today replace Tamurt's copies, except
//! ones still waiting to be sent. A repeating event made in Tamurt stays one event here
//! (its days on the server are skipped when they come back).
//!
//! The sign-in is a separate, calendar-only one (like Focused Inbox's), so turning the
//! calendar on or off never touches the mail sign-in.

use crate::db::{self, Account, Record};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

type R<T> = Result<T, String>;

const GOOGLE: &str = "https://www.googleapis.com/calendar/v3/calendars/primary/events";
const GRAPH: &str = "https://graph.microsoft.com/v1.0/me";
pub const MS_SCOPE: &str = "offline_access https://graph.microsoft.com/Calendars.ReadWrite https://graph.microsoft.com/Contacts.ReadWrite https://graph.microsoft.com/Tasks.ReadWrite";
const DAY_MS: i64 = 86_400_000;
/// events this far back and ahead are kept in step
const PAST_DAYS: i64 = 180;
const AHEAD_DAYS: i64 = 400;

static ACCESS: Mutex<Option<HashMap<i64, (String, i64)>>> = Mutex::new(None);
/// one sync per account at a time (a timer and a quick sync after an edit can meet)
static BUSY: Mutex<Option<HashSet<i64>>> = Mutex::new(None);

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// "google-calendar" or "microsoft-calendar" for accounts that can sync their calendar.
pub fn provider_for(acc: &Account) -> Option<&'static str> {
    if acc.kind == "dav" {
        return Some("dav");
    }
    match acc.oauth_provider.as_str() {
        "google" => Some("google-calendar"),
        "microsoft" => Some("microsoft-calendar"),
        _ => None,
    }
}

pub fn save_refresh(conn: &Connection, account_id: i64, refresh: &str) -> R<()> {
    conn.execute("UPDATE accounts SET cal_refresh=?2 WHERE id=?1", params![account_id, crate::secrets::seal(refresh)?]).map_err(err)?;
    Ok(())
}

/// Stops syncing: forgets the calendar sign-in and removes the account's calendar from Tamurt
/// (the events stay on the server).
pub fn turn_off(conn: &Connection, account_id: i64) -> R<()> {
    conn.execute("UPDATE accounts SET cal_refresh='' WHERE id=?1", [account_id]).map_err(err)?;
    if let Ok(mut m) = ACCESS.lock() {
        m.get_or_insert_with(HashMap::new).remove(&account_id);
    }
    if let Some(cal) = calendar_of(conn, account_id)? {
        conn.execute("DELETE FROM records WHERE kind IN ('event','task') AND parent_id=?1", [cal.id]).map_err(err)?;
        conn.execute("DELETE FROM records WHERE id=?1", [cal.id]).map_err(err)?;
    }
    if let Some(book) = crate::acctsync::book_of(conn, account_id)? {
        conn.execute("DELETE FROM records WHERE kind IN ('contact','list') AND parent_id=?1", [book.id]).map_err(err)?;
        conn.execute("DELETE FROM records WHERE id=?1", [book.id]).map_err(err)?;
    }
    conn.execute("DELETE FROM records WHERE kind='caldel' AND json_extract(data,'$.accountId')=?1", [account_id]).map_err(err)?;
    Ok(())
}

pub(crate) fn token(conn: &Connection, acc: &Account) -> R<String> {
    if let Some((t, exp)) = ACCESS.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(&acc.id).cloned())) {
        if exp > db::now_ms() + 60_000 {
            return Ok(t);
        }
    }
    let provider = provider_for(acc).ok_or("This account can't sync a calendar.")?;
    let sealed: String = conn.query_row("SELECT cal_refresh FROM accounts WHERE id=?1", [acc.id], |r| r.get(0)).map_err(err)?;
    let refresh = crate::secrets::open(&sealed);
    if refresh.is_empty() {
        return Err("Calendar sync isn't turned on for this account.".into());
    }
    let (access, new_refresh, expires_in) = crate::net::refresh_for_scope(conn, provider, &refresh, MS_SCOPE)?;
    if !new_refresh.is_empty() && new_refresh != refresh {
        save_refresh(conn, acc.id, &new_refresh)?;
    }
    if let Ok(mut m) = ACCESS.lock() {
        m.get_or_insert_with(HashMap::new).insert(acc.id, (access.clone(), db::now_ms() + expires_in * 1000));
    }
    Ok(access)
}

/// The account's calendar in Tamurt, if it has one.
pub fn calendar_of(conn: &Connection, account_id: i64) -> R<Option<Record>> {
    Ok(db::records(conn, "calendar")?.into_iter().find(|r| r.data["sync"]["accountId"].as_i64() == Some(account_id)))
}

/// The calendar a record belongs to, when it is a synced one: (calendar, account id).
pub fn synced_calendar(conn: &Connection, calendar_id: i64) -> Option<i64> {
    let data: String = conn.query_row("SELECT data FROM records WHERE id=?1 AND kind='calendar'", [calendar_id], |r| r.get(0)).ok()?;
    serde_json::from_str::<Value>(&data).ok()?["sync"]["accountId"].as_i64()
}

fn ensure_calendar(conn: &Connection, acc: &Account) -> R<Record> {
    if let Some(c) = calendar_of(conn, acc.id)? {
        return Ok(c);
    }
    let color = if acc.oauth_provider == "google" { "#1a73e8" } else { "#0f6cbd" };
    let rec = Record {
        id: 0,
        kind: "calendar".into(),
        parent_id: 0,
        data: json!({ "name": acc.email, "color": color, "visible": true, "readOnly": false,
                      "sync": { "accountId": acc.id, "provider": provider_for(acc).unwrap_or("") } }),
    };
    let id = db::save_record(conn, &rec)?;
    Ok(Record { id, ..rec })
}

/// An event as the server has it, in Tamurt's terms.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Remote {
    pub id: String,
    /// the repeating event this day belongs to
    pub series: String,
    pub title: String,
    pub location: String,
    pub description: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub reminder: Option<i64>,
    /// everybody invited but the organizer: name, email, status (as in invite.rs)
    pub guests: Vec<Value>,
    pub organizer: Value,
    /// this account organizes the meeting
    pub mine: bool,
    /// the page of the video call that belongs to the event
    pub join: String,
}

pub(crate) fn local_midnight(d: NaiveDate) -> i64 {
    Local
        .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .map(|t| t.timestamp_millis())
        .unwrap_or_else(|| Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).timestamp_millis())
}

pub(crate) fn local_date(ms: i64) -> NaiveDate {
    Local.timestamp_millis_opt(ms).single().map(|t| t.date_naive()).unwrap_or_else(|| Utc.timestamp_millis_opt(ms).single().unwrap_or_default().date_naive())
}

fn rfc3339(ms: i64) -> String {
    Utc.timestamp_millis_opt(ms).single().unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

// ---------------------------------------------------------------- Google Calendar

/// Who is invited: (guests, organizer, whether that is this account).
fn google_people(v: &Value) -> (Vec<Value>, Value, bool) {
    let all: Vec<&Value> = v["attendees"].as_array().into_iter().flatten().filter(|a| a["resource"].as_bool() != Some(true)).collect();
    if all.is_empty() {
        return (vec![], Value::Null, false);
    }
    let guests = all
        .iter()
        .filter(|a| a["organizer"].as_bool() != Some(true))
        .map(|a| {
            let status = match a["responseStatus"].as_str() { Some("accepted") => "accepted", Some("tentative") => "tentative", Some("declined") => "declined", _ => "" };
            json!({ "name": a["displayName"].as_str().unwrap_or(""), "email": a["email"].as_str().unwrap_or(""), "status": status })
        })
        .collect();
    let o = &v["organizer"];
    (guests, json!({ "name": o["displayName"].as_str().unwrap_or(""), "email": o["email"].as_str().unwrap_or("") }), o["self"].as_bool() == Some(true))
}

fn graph_people(v: &Value) -> (Vec<Value>, Value, bool) {
    let who = |a: &Value| (a["emailAddress"]["name"].as_str().unwrap_or("").to_string(), a["emailAddress"]["address"].as_str().unwrap_or("").to_string());
    let host = who(&v["organizer"]);
    let guests: Vec<Value> = v["attendees"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["type"].as_str() != Some("resource") && !who(a).1.eq_ignore_ascii_case(&host.1))
        .map(|a| {
            let status = match a["status"]["response"].as_str() { Some("accepted") => "accepted", Some("tentativelyAccepted") => "tentative", Some("declined") => "declined", _ => "" };
            let (name, email) = who(a);
            json!({ "name": if name.eq_ignore_ascii_case(&email) { String::new() } else { name }, "email": email, "status": status })
        })
        .collect();
    if guests.is_empty() {
        return (guests, Value::Null, false);
    }
    (guests, json!({ "name": host.0, "email": host.1 }), v["isOrganizer"].as_bool() == Some(true))
}

fn same_people(a: &[Value], b: &[Value]) -> bool {
    let set = |l: &[Value]| l.iter().filter_map(|g| g["email"].as_str()).map(|e| e.trim().to_lowercase()).collect::<std::collections::BTreeSet<_>>();
    set(a) == set(b)
}

/// Puts the guests of `d` into what goes to the server. `before` is the event as the server has
/// it (Null for a new one): people it already knows keep their answers, unless the time changed
/// and they are asked again, and rooms stay booked.
pub(crate) fn invite_people(provider: &str, body: &mut Value, d: &Value, before: &Value) {
    let Some(guests) = d["guests"].as_array().filter(|_| d["mine"].as_bool() == Some(true)) else { return };
    let google = provider == "google-calendar";
    let had = if google { google_people(before).0 } else { graph_people(before).0 };
    let moved = google && !before.is_null() && google_event(before).is_some_and(|r| r.start != d["start"].as_i64().unwrap_or(0) || r.end != d["end"].as_i64().unwrap_or(0));
    if !before.is_null() && same_people(guests, &had) && !moved {
        return;
    }
    let email = |a: &Value| if google { a["email"].as_str() } else { a["emailAddress"]["address"].as_str() }.unwrap_or("").to_lowercase();
    let known: Vec<&Value> = before["attendees"].as_array().into_iter().flatten().collect();
    let fixed = |a: &&&Value| if google { a["resource"].as_bool() == Some(true) || a["organizer"].as_bool() == Some(true) } else { a["type"].as_str() == Some("resource") };
    let mut list: Vec<Value> = known.iter().filter(fixed).map(|a| (*a).clone()).collect();
    for g in guests {
        let at = g["email"].as_str().unwrap_or("").trim().to_lowercase();
        if at.is_empty() || list.iter().any(|a| email(a) == at) {
            continue;
        }
        let mut a = known.iter().find(|a| email(a) == at).map(|a| (*a).clone()).unwrap_or_else(|| {
            let name = g["name"].as_str().unwrap_or("");
            if google {
                json!({ "email": at, "displayName": name })
            } else {
                json!({ "type": "required", "emailAddress": { "address": at, "name": if name.is_empty() { &at } else { name } } })
            }
        });
        if moved {
            a["responseStatus"] = json!("needsAction");
        }
        list.push(a);
    }
    body["attendees"] = json!(list);
}

/// Added to an address of Google Calendar: whether it emails the guests. (Outlook always does.)
pub(crate) fn say(provider: &str, meeting: bool, tell: bool) -> &'static str {
    match (provider, meeting) {
        ("google-calendar", true) => if tell { "?sendUpdates=all" } else { "?sendUpdates=none" },
        _ => "",
    }
}

pub fn google_event(v: &Value) -> Option<Remote> {
    if v["status"].as_str() == Some("cancelled") {
        return None;
    }
    let (start, end, all_day) = if let Some(d) = v["start"]["date"].as_str() {
        let s = NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()?;
        let e = v["end"]["date"].as_str().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).unwrap_or(s.succ_opt()?);
        (local_midnight(s), local_midnight(e), true)
    } else {
        let s = DateTime::parse_from_rfc3339(v["start"]["dateTime"].as_str()?).ok()?.timestamp_millis();
        let e = v["end"]["dateTime"].as_str().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| t.timestamp_millis()).unwrap_or(s + 3_600_000);
        (s, e, false)
    };
    let reminder = if v["reminders"]["useDefault"].as_bool() == Some(true) {
        Some(10)
    } else {
        v["reminders"]["overrides"].as_array().and_then(|a| a.iter().filter_map(|o| o["minutes"].as_i64()).min())
    };
    let (guests, organizer, mine) = google_people(v);
    Some(Remote {
        guests,
        organizer,
        mine,
        join: v["hangoutLink"].as_str().unwrap_or("").to_string(),
        id: v["id"].as_str()?.to_string(),
        series: v["recurringEventId"].as_str().unwrap_or("").to_string(),
        title: v["summary"].as_str().unwrap_or("(no title)").to_string(),
        location: v["location"].as_str().unwrap_or("").to_string(),
        description: v["description"].as_str().unwrap_or("").to_string(),
        start,
        end,
        all_day,
        reminder,
    })
}

fn rrule(d: &Value) -> Option<String> {
    let rule = crate::ical::rule_of(d)?;
    // Google counts the last day with the time of the event in it
    Some(format!("RRULE:{}", match (rule.split_once(";UNTIL="), d["repeatUntil"].as_i64()) {
        (Some((head, _)), Some(u)) if d["allDay"].as_bool() != Some(true) && Local.timestamp_millis_opt(u).single().is_some_and(|t| t.format("%H%M%S").to_string() == "235959") => {
            format!("{head};UNTIL={}", Utc.timestamp_millis_opt(u).single()?.format("%Y%m%dT235959Z"))
        }
        _ => rule,
    }))
}

/// The time zone this device is in, by name (Europe/Zurich); UTC if it can't be told.
pub(crate) fn local_zone() -> String {
    iana_time_zone::get_timezone().ok().filter(|z| !z.is_empty()).unwrap_or_else(|| "UTC".into())
}

pub fn google_body(d: &Value) -> Value {
    google_body_in(d, &local_zone())
}

/// Google wants the time zone with every timed event: a repeating one is refused without it
/// ("Missing time zone definition for start time"), and it decides where the repeats fall
/// when clocks change.
pub fn google_body_in(d: &Value, zone: &str) -> Value {
    let (start, end) = (d["start"].as_i64().unwrap_or(0), d["end"].as_i64().unwrap_or(0));
    let all_day = d["allDay"].as_bool().unwrap_or(false);
    let when = |ms: i64| {
        if all_day { json!({ "date": local_date(ms).format("%Y-%m-%d").to_string() }) } else { json!({ "dateTime": rfc3339(ms), "timeZone": zone }) }
    };
    let mut b = json!({
        "summary": d["title"].as_str().unwrap_or(""),
        "location": d["location"].as_str().unwrap_or(""),
        "description": d["description"].as_str().unwrap_or(""),
        "start": when(start),
        "end": when(if all_day && end <= start { start + DAY_MS } else { end }),
        "reminders": match d["reminder"].as_i64() {
            Some(m) => json!({ "useDefault": false, "overrides": [{ "method": "popup", "minutes": m }] }),
            None => json!({ "useDefault": false, "overrides": [] }),
        },
    });
    if let Some(r) = rrule(d) {
        b["recurrence"] = json!([r]);
    }
    b
}

// ---------------------------------------------------------------- Outlook (Microsoft Graph)

fn graph_time(v: &Value) -> Option<NaiveDateTime> {
    let t = v["dateTime"].as_str()?;
    NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S%.f").or_else(|_| NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S")).ok()
}

/// Graph is asked for UTC times. An all-day event is midnight to midnight in its own
/// time zone; turned into UTC that can be the evening before, so the date is taken
/// from the middle of its first day.
pub fn graph_event(v: &Value) -> Option<Remote> {
    if v["isCancelled"].as_bool() == Some(true) {
        return None;
    }
    let s = graph_time(&v["start"])?;
    let e = graph_time(&v["end"]).unwrap_or(s + chrono::Duration::hours(1));
    let all_day = v["isAllDay"].as_bool().unwrap_or(false);
    let (start, end) = if all_day {
        let day = |t: NaiveDateTime| (t + chrono::Duration::hours(12)).date();
        let (ds, de) = (day(s), day(e));
        (local_midnight(ds), local_midnight(if de > ds { de } else { ds.succ_opt()? }))
    } else {
        (Utc.from_utc_datetime(&s).timestamp_millis(), Utc.from_utc_datetime(&e).timestamp_millis())
    };
    let (guests, organizer, mine) = graph_people(v);
    Some(Remote {
        guests,
        organizer,
        mine,
        join: v["onlineMeeting"]["joinUrl"].as_str().unwrap_or("").to_string(),
        id: v["id"].as_str()?.to_string(),
        series: v["seriesMasterId"].as_str().unwrap_or("").to_string(),
        title: v["subject"].as_str().filter(|s| !s.is_empty()).unwrap_or("(no title)").to_string(),
        location: v["location"]["displayName"].as_str().unwrap_or("").to_string(),
        description: v["body"]["content"].as_str().or(v["bodyPreview"].as_str()).unwrap_or("").trim().to_string(),
        start,
        end,
        all_day,
        reminder: if v["isReminderOn"].as_bool() == Some(true) { v["reminderMinutesBeforeStart"].as_i64() } else { None },
    })
}

/// The device's time zone under the name Outlook uses ("W. Europe Standard Time"). Graph takes
/// every zone that Windows knows, but only some of the names other systems use.
pub(crate) fn windows_zone(iana: &str) -> Option<&'static str> {
    crate::zones::ZONES.iter().find(|(_, names)| names.split(' ').any(|n| n.eq_ignore_ascii_case(iana))).map(|(w, _)| *w)
}

pub fn graph_body(d: &Value) -> Value {
    let local = |ms: i64| Local.timestamp_millis_opt(ms).single().map(|t| t.naive_local()).unwrap_or_default();
    match windows_zone(&local_zone()) {
        Some(zone) => graph_body_in(d, zone, local),
        None => graph_body_in(d, "UTC", |ms| Utc.timestamp_millis_opt(ms).single().unwrap_or_default().naive_utc()),
    }
}

/// Timed events carry the clock time and the zone it belongs to. Sent as UTC, a weekly 9:00
/// meeting would move to 8:00 or 10:00 when the clocks change, and one late in the evening
/// would repeat on the wrong day.
pub fn graph_body_in(d: &Value, zone: &str, clock: impl Fn(i64) -> NaiveDateTime) -> Value {
    let (start, end) = (d["start"].as_i64().unwrap_or(0), d["end"].as_i64().unwrap_or(0));
    let all_day = d["allDay"].as_bool().unwrap_or(false);
    let when = |ms: i64| {
        if all_day {
            json!({ "dateTime": format!("{}T00:00:00", local_date(ms).format("%Y-%m-%d")), "timeZone": "UTC" })
        } else {
            json!({ "dateTime": clock(ms).format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": zone })
        }
    };
    let end = if all_day && end <= start { start + DAY_MS } else { end };
    let mut b = json!({
        "subject": d["title"].as_str().unwrap_or(""),
        "body": { "contentType": "text", "content": d["description"].as_str().unwrap_or("") },
        "location": { "displayName": d["location"].as_str().unwrap_or("") },
        "start": when(start),
        "end": when(end),
        "isAllDay": all_day,
        "isReminderOn": d["reminder"].as_i64().is_some(),
        "reminderMinutesBeforeStart": d["reminder"].as_i64().unwrap_or(15),
    });
    // the repeats are counted in the same zone as the times
    let first = if all_day { local_date(start) } else { clock(start).date() };
    if let Some(r) = crate::series::graph_recurrence(d, first) {
        b["recurrence"] = r;
    }
    b
}

// ---------------------------------------------------------------- talking to the server

fn explain(provider: &str, code: u16, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    let msg = v["error"]["message"].as_str().or(v["error_description"].as_str()).unwrap_or(body).to_string();
    if provider == "google-calendar" && (body.contains("accessNotConfigured") || body.contains("SERVICE_DISABLED")) {
        return "Google Calendar isn't switched on for Tamurt yet. It will work once the developer enables the Google Calendar API.".into();
    }
    match code {
        401 => "The calendar sign-in has expired. Turn calendar sync off and on again in Settings > Accounts.".into(),
        403 => format!("The calendar refused Tamurt: {msg}"),
        _ => format!("The calendar server answered {code}: {msg}"),
    }
}

pub(crate) fn call(provider: &str, method: &str, url: &str, token: &str, body: Option<&Value>) -> R<Value> {
    let agent = crate::net::agent()?;
    let mut req = agent.request(method, url).set("Authorization", &format!("Bearer {token}"));
    if provider == "microsoft-calendar" {
        req = req.set("Prefer", "outlook.timezone=\"UTC\", outlook.body-content-type=\"text\"");
    }
    let resp = match body {
        Some(b) => req.send_json(b.clone()),
        None => req.call(),
    };
    match resp {
        Ok(r) => {
            let text = r.into_string().map_err(err)?;
            Ok(if text.trim().is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap_or(Value::Null) })
        }
        // already gone from the server: that's what a delete wanted
        Err(ureq::Error::Status(404 | 410, _)) if method == "DELETE" => Ok(Value::Null),
        // made by an earlier try whose answer never came back
        Err(ureq::Error::Status(409, _)) if method == "POST" && url.starts_with(GOOGLE) && body.is_some_and(|b| b["id"].is_string()) => Ok(Value::Null),
        Err(ureq::Error::Status(code, r)) => Err(explain(provider, code, &r.into_string().unwrap_or_default())),
        Err(e) => Err(format!("Couldn't reach the calendar: {e}")),
    }
}

pub(crate) fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn list_remote(provider: &str, token: &str) -> R<Vec<Remote>> {
    let now = db::now_ms();
    let (from, to) = (now - PAST_DAYS * DAY_MS, now + AHEAD_DAYS * DAY_MS);
    let mut out = vec![];
    if provider == "google-calendar" {
        let mut page = String::new();
        for _ in 0..40 {
            let url = format!(
                "{GOOGLE}?singleEvents=true&maxResults=2500&timeMin={}&timeMax={}{}",
                enc(&rfc3339(from)),
                enc(&rfc3339(to)),
                if page.is_empty() { String::new() } else { format!("&pageToken={}", enc(&page)) }
            );
            let v = call(provider, "GET", &url, token, None)?;
            out.extend(v["items"].as_array().into_iter().flatten().filter_map(google_event));
            match v["nextPageToken"].as_str() {
                Some(p) if !p.is_empty() => page = p.to_string(),
                _ => break,
            }
        }
    } else {
        let mut url = format!(
            "{GRAPH}/calendarView?startDateTime={}&endDateTime={}&$top=500&$select=id,subject,location,body,bodyPreview,start,end,isAllDay,seriesMasterId,isReminderOn,reminderMinutesBeforeStart,isCancelled,attendees,organizer,isOrganizer,onlineMeeting",
            enc(&rfc3339(from)),
            enc(&rfc3339(to))
        );
        for _ in 0..40 {
            let v = call(provider, "GET", &url, token, None)?;
            out.extend(v["value"].as_array().into_iter().flatten().filter_map(graph_event));
            match v["@odata.nextLink"].as_str() {
                Some(n) => url = n.to_string(),
                None => break,
            }
        }
    }
    Ok(out)
}

fn event_url(provider: &str, id: &str) -> String {
    if provider == "google-calendar" { format!("{GOOGLE}/{}", enc(id)) } else { format!("{GRAPH}/events/{}", enc(id)) }
}

fn push_event(provider: &str, token: &str, d: &Value) -> R<String> {
    let google = provider == "google-calendar";
    let mut body = if google { google_body(d) } else { graph_body(d) };
    let id = d["remoteId"].as_str().unwrap_or("");
    let (meeting, tell) = (d["mine"].as_bool() == Some(true) && d["guests"].is_array(), d["tell"].is_object());
    let v = if id.is_empty() {
        let url = if google { GOOGLE.to_string() } else { format!("{GRAPH}/events") };
        invite_people(provider, &mut body, d, &Value::Null);
        // sent with a name of its own, so trying again never makes a second one
        if let Some(own) = d["newId"].as_str() {
            body[if google { "id" } else { "transactionId" }] = json!(own);
        }
        match call(provider, "POST", &format!("{url}{}", say(provider, meeting, tell)), token, Some(&body))? {
            Value::Null if google && d["newId"].is_string() => {
                body.as_object_mut().map(|o| o.remove("id"));
                call(provider, "PATCH", &format!("{GOOGLE}/{}", d["newId"].as_str().unwrap_or("")), token, Some(&body))?
            }
            v => v,
        }
    } else {
        let url = event_url(provider, id);
        if meeting && tell {
            invite_people(provider, &mut body, d, &call(provider, "GET", &url, token, None)?);
        } else if meeting && !google {
            // Outlook emails the guests about every change, so only what is mine alone goes there
            body = json!({ "isReminderOn": body["isReminderOn"], "reminderMinutesBeforeStart": body["reminderMinutesBeforeStart"] });
        }
        call(provider, "PATCH", &format!("{url}{}", say(provider, meeting, tell)), token, Some(&body))?
    };
    Ok(v["id"].as_str().unwrap_or(id).to_string())
}

/// The server has `was` now (as `sent`, when it was changed on the way), and `set` is what it says about it. What was changed in Tamurt while it was on
/// its way stays, and goes with the next sync; what was deleted meanwhile is deleted there too.
pub(crate) fn settle(conn: &Connection, was: &Record, sent: &Value, set: &[(&str, Value)]) -> R<()> {
    conn.execute_batch("BEGIN IMMEDIATE").map_err(err)?;
    let r = settle_inner(conn, was, sent, set);
    conn.execute_batch(if r.is_ok() { "COMMIT" } else { "ROLLBACK" }).map_err(err)?;
    if let (Some(id), Ok(mut s)) = (set.iter().find(|(k, _)| *k == "remoteId").and_then(|(_, v)| v.as_str()), SENT.lock()) {
        s.get_or_insert_with(HashMap::new).insert(id.to_string(), db::now_ms());
    }
    r
}

/// The servers' lists can be some minutes behind: what was sent a moment ago isn't gone from
/// the server because its list doesn't show it yet.
static SENT: Mutex<Option<HashMap<String, i64>>> = Mutex::new(None);

pub(crate) fn just_sent(id: &str) -> bool {
    let Ok(mut s) = SENT.lock() else { return false };
    let now = db::now_ms();
    let s = s.get_or_insert_with(HashMap::new);
    s.retain(|_, at| now - *at < 10 * 60_000);
    s.contains_key(id)
}

fn settle_inner(conn: &Connection, was: &Record, sent: &Value, set: &[(&str, Value)]) -> R<()> {
    let now: Option<String> = conn.query_row("SELECT data FROM records WHERE id=?1", [was.id], |r| r.get(0)).optional().map_err(err)?;
    let Some(now) = now else {
        let new = |k: &str| set.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone());
        if let (true, Some(id), Some(account)) = (was.data["remoteId"].as_str().unwrap_or("").is_empty(), new("remoteId"), synced_home(conn, was)) {
            let list = new("remoteList").unwrap_or_else(|| json!(""));
            let home: String = conn.query_row("SELECT COALESCE(json_extract(data,'$.sync.href'),'') FROM records WHERE id=?1", [was.parent_id], |r| r.get(0)).unwrap_or_default();
            db::save_record(conn, &Record { id: 0, kind: "caldel".into(), parent_id: 0, data: json!({ "home": home, "accountId": account, "remoteId": id, "what": was.kind, "list": list }) })?;
        }
        return Ok(());
    };
    let mut d: Value = serde_json::from_str(&now).map_err(err)?;
    let mut old = was.data.clone();
    let told = d["tell"] == old["tell"];
    for x in [&mut d, &mut old] {
        if let Some(o) = x.as_object_mut() {
            o.remove("dirty");
            o.remove("newId");
        }
    }
    let same = d == old;
    if same {
        d = sent.clone();
        d.as_object_mut().map(|o| ["dirty", "newId"].iter().for_each(|k| drop(o.remove(*k))));
    }
    if told {
        d.as_object_mut().map(|o| o.remove("tell"));
    }
    if !same {
        d["dirty"] = json!(true);
    }
    for (k, v) in set {
        d[*k] = v.clone();
    }
    conn.execute("UPDATE records SET data=?2 WHERE id=?1", params![was.id, d.to_string()]).map_err(err)?;
    Ok(())
}

/// The account whose calendar or address book a record is in.
fn synced_home(conn: &Connection, rec: &Record) -> Option<i64> {
    if rec.kind == "contact" { crate::acctsync::synced_book(conn, rec.parent_id) } else { synced_calendar(conn, rec.parent_id) }
}

/// What a sync did.
#[derive(Debug, Default, serde::Serialize)]
pub struct Outcome {
    pub sent: usize,
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
    /// problems with contacts or tasks (the calendar itself synced)
    pub notes: Vec<String>,
}

/// Puts the server's copy of an event into Tamurt's event data; true when something changed.
pub fn apply_remote(d: &mut Value, r: &Remote) -> bool {
    let new = json!({
        "title": r.title, "location": r.location, "description": r.description,
        "start": r.start, "end": r.end, "allDay": r.all_day, "reminder": r.reminder, "series": r.series,
    });
    let mut changed = false;
    for (k, v) in new.as_object().unwrap() {
        if d[k] != *v {
            d[k] = v.clone();
            changed = true;
        }
    }
    // most events have none of these, and they shouldn't all be written again for that
    for (k, v, some) in [("guests", json!(r.guests), !r.guests.is_empty()), ("organizer", r.organizer.clone(), !r.organizer.is_null()), ("mine", json!(r.mine), r.mine), ("join", json!(r.join), !r.join.is_empty())] {
        if (some || !d[k].is_null()) && d[k] != v {
            d[k] = v;
            changed = true;
        }
    }
    if d["remoteId"].as_str() != Some(r.id.as_str()) {
        d["remoteId"] = json!(r.id);
        changed = true;
    }
    if d["repeat"].as_str().is_none() {
        d["repeat"] = json!("none");
        changed = true;
    }
    changed
}

/// Brings the server's events into the calendar `cal` (the pure part of a sync, tested below).
pub fn merge(conn: &Connection, cal: i64, remote: &[Remote], window: (i64, i64)) -> R<Outcome> {
    let mut out = Outcome::default();
    let local: Vec<Record> = db::records(conn, "event")?.into_iter().filter(|r| r.parent_id == cal).collect();
    // repeating events made in Tamurt stay one event; their days from the server are skipped
    let masters: HashSet<String> = local
        .iter()
        .filter(|r| r.data["repeat"].as_str().unwrap_or("none") != "none")
        .filter_map(|r| r.data["remoteId"].as_str().filter(|s| !s.is_empty()).map(String::from))
        .collect();
    // one on its way has no id from the server yet, only the name it was sent with
    let name = |r: &Record| ["remoteId", "newId"].iter().find_map(|k| r.data[*k].as_str().filter(|s| !s.is_empty()).map(String::from));
    let by_remote: HashMap<String, &Record> = local.iter().filter_map(|r| Some((name(r)?, r))).collect();
    let mut seen: HashSet<String> = HashSet::new();
    for r in remote {
        if !r.series.is_empty() && masters.contains(&r.series) {
            seen.insert(r.series.clone());
            continue;
        }
        seen.insert(r.id.clone());
        match by_remote.get(&r.id) {
            Some(rec) if rec.data["dirty"].as_bool() == Some(true) => {} // ours waits to be sent
            Some(rec) => {
                let mut d = rec.data.clone();
                if apply_remote(&mut d, r) {
                    db::save_record(conn, &Record { data: d, ..(*rec).clone() })?;
                    out.changed += 1;
                }
            }
            None => {
                let mut d = json!({});
                apply_remote(&mut d, r);
                db::save_record(conn, &Record { id: 0, kind: "event".into(), parent_id: cal, data: d })?;
                out.added += 1;
            }
        }
    }
    for rec in &local {
        let Some(id) = rec.data["remoteId"].as_str().filter(|s| !s.is_empty()) else { continue };
        let start = rec.data["start"].as_i64().unwrap_or(0);
        let in_window = start >= window.0 && start <= window.1 || masters.contains(id);
        if in_window && rec.data["dirty"].as_bool() != Some(true) && !seen.contains(id) && !just_sent(id) {
            conn.execute("DELETE FROM records WHERE id=?1", [rec.id]).map_err(err)?;
            out.removed += 1;
        }
    }
    Ok(out)
}

/// Whether this account's calendar is syncing right now.
pub fn busy(account_id: i64) -> bool {
    BUSY.lock().ok().is_some_and(|b| b.as_ref().is_some_and(|b| b.contains(&account_id)))
}

/// Sends Tamurt's changes, then brings in the server's events.
pub fn sync_account(conn: &Connection, acc: &Account) -> R<Outcome> {
    {
        let mut b = BUSY.lock().map_err(err)?;
        if !b.get_or_insert_with(HashSet::new).insert(acc.id) {
            return Ok(Outcome::default());
        }
    }
    let r = if acc.kind == "dav" {
        crate::dav::sync(conn, acc).map(|(c, notes)| Outcome { sent: 0, added: c.added, changed: c.changed, removed: c.removed, notes })
    } else {
        sync_inner(conn, acc)
    };
    if let Ok(mut b) = BUSY.lock() {
        b.get_or_insert_with(HashSet::new).remove(&acc.id);
    }
    r
}

fn sync_inner(conn: &Connection, acc: &Account) -> R<Outcome> {
    let provider = provider_for(acc).ok_or("This account can't sync a calendar.")?;
    let token = token(conn, acc)?;
    let cal = ensure_calendar(conn, acc)?;
    let mut sent = 0;
    // deletions made in Tamurt
    for del in db::records(conn, "caldel")?.into_iter().filter(|r| r.data["accountId"].as_i64() == Some(acc.id)) {
        let id = del.data["remoteId"].as_str().unwrap_or("");
        if !id.is_empty() {
            let url = match del.data["what"].as_str().unwrap_or("event") {
                "contact" => crate::acctsync::contact_url(provider, id),
                "task" => crate::acctsync::task_url(provider, del.data["list"].as_str().unwrap_or(""), id),
                _ => event_url(provider, id),
            };
            let word = del.data["tell"]["message"].as_str().unwrap_or("");
            let gone = match del.data["tell"].is_object() {
                true if provider == "microsoft-calendar" => call(provider, "POST", &format!("{url}/cancel"), &token, Some(&json!({ "comment": word }))),
                tell => call(provider, "DELETE", &format!("{url}{}", say(provider, tell, tell)), &token, None),
            };
            if gone.is_ok() && !word.is_empty() && provider == "google-calendar" {
                crate::meet::word(conn, acc, &del.data["event"], "Cancelled", word)?;
            }
            if let Err(e) = gone {
                // a service whose access wasn't given (contacts or tasks unticked) keeps its queue
                if del.data["what"].as_str().unwrap_or("event") == "event" {
                    return Err(e);
                }
                continue;
            }
        }
        conn.execute("DELETE FROM records WHERE id=?1", [del.id]).map_err(err)?;
        sent += 1;
    }
    // new and changed events; one the server refuses stays waiting and doesn't hold up the rest
    let mut refused: Vec<String> = vec![];
    for mut rec in db::records(conn, "event")?.into_iter().filter(|r| r.parent_id == cal.id && r.data["dirty"].as_bool() == Some(true)) {
        if rec.data["remoteId"].as_str().unwrap_or("").is_empty() && !rec.data["newId"].is_string() {
            let own = hex::encode(rand::random::<[u8; 16]>());
            conn.execute("UPDATE records SET data=json_set(data,'$.newId',?2) WHERE id=?1", params![rec.id, own]).map_err(err)?;
            rec.data["newId"] = json!(own);
        }
        let id = match push_event(provider, &token, &rec.data) {
            Ok(id) => id,
            Err(e) => {
                refused.push(format!("\"{}\": {e}", rec.data["title"].as_str().unwrap_or("(no title)")));
                continue;
            }
        };
        // neither service passes on a few words with a change, so they go as an email
        let word = rec.data["tell"]["message"].as_str().unwrap_or("").to_string();
        if !word.is_empty() && !rec.data["remoteId"].as_str().unwrap_or("").is_empty() {
            crate::meet::word(conn, acc, &rec.data, "Changed", &word)?;
        }
        settle(conn, &rec, &rec.data, &[("remoteId", json!(id))])?;
        sent += 1;
    }
    let remote = list_remote(provider, &token)?;
    let now = db::now_ms();
    let mut out = merge(conn, cal.id, &remote, (now - PAST_DAYS * DAY_MS, now + AHEAD_DAYS * DAY_MS))?;
    out.sent = sent;
    // contacts and tasks: each on its own, so one that wasn't allowed doesn't stop the others
    if let Err(e) = crate::acctsync::sync_contacts(conn, acc, provider, &token) {
        out.notes.push(format!("Contacts: {e}"));
    }
    if let Err(e) = crate::acctsync::sync_tasks(conn, acc, provider, &token, cal.id) {
        out.notes.push(format!("Tasks: {e}"));
    }
    db::set_setting(conn, &format!("calendar.lastSync.{}", acc.id), &json!(now))?;
    if let Some(first) = refused.first() {
        let more = if refused.len() > 1 { format!(" ({} more events weren't sent either)", refused.len() - 1) } else { String::new() };
        return Err(format!("Event {first}{more}"));
    }
    Ok(out)
}

/// The account whose synced calendar or address book holds this record, with its kind.
fn owner(conn: &Connection, id: i64) -> Option<(i64, String, Value)> {
    let (kind, parent, data): (String, i64, String) =
        conn.query_row("SELECT kind, parent_id, data FROM records WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).ok()?;
    let account = match kind.as_str() {
        "event" | "task" => synced_calendar(conn, parent)?,
        "contact" => crate::acctsync::synced_book(conn, parent)?,
        _ => return None,
    };
    Some((account, kind, serde_json::from_str(&data).ok()?))
}

/// An event, task or contact of a synced account was saved in Tamurt: mark it to be sent.
/// Returns the account to sync, if any.
pub fn note_saved(conn: &Connection, id: i64) -> Option<i64> {
    let (account, _, d) = owner(conn, id)?;
    // a changed day travels in the file of its repeating event
    let id = d["partOf"].as_i64().unwrap_or(id);
    conn.execute("UPDATE records SET data=json_set(data,'$.dirty',json('true')) WHERE id=?1", params![id]).ok()?;
    Some(account)
}

/// An event, task or contact is about to be deleted in Tamurt: remember to delete it on the server too.
pub fn note_deleting(conn: &Connection, id: i64) -> Option<i64> {
    let (account, kind, d) = owner(conn, id)?;
    if let Some(master) = d["partOf"].as_i64() {
        return note_saved(conn, master);
    }
    let remote = d["remoteId"].as_str().unwrap_or("");
    if !remote.is_empty() {
        let home: String = conn
            .query_row("SELECT COALESCE(json_extract(h.data,'$.sync.href'),'') FROM records r JOIN records h ON h.id=r.parent_id WHERE r.id=?1", [id], |r| r.get(0))
            .unwrap_or_default();
        let mut data = json!({ "home": home, "accountId": account, "remoteId": remote, "what": kind, "list": d["remoteList"].as_str().unwrap_or("") });
        if d["tell"].is_object() {
            data["tell"] = d["tell"].clone();
            data["event"] = json!({ "title": d["title"], "start": d["start"], "end": d["end"], "allDay": d["allDay"], "guests": d["guests"] });
        }
        db::save_record(conn, &Record { id: 0, kind: "caldel".into(), parent_id: 0, data }).ok()?;
    }
    Some(account)
}

/// Syncs every account that has calendar sync on; returns how many accounts synced.
/// Web calendars are fetched again when their copy is older than `web_age` milliseconds.
pub fn sync_all(conn: &Connection, web_age: i64) -> (usize, Vec<String>) {
    let mut n = 0;
    let mut errors = vec![];
    for acc in db::accounts(conn).unwrap_or_default().into_iter().filter(|a| a.calendar_sync && !crate::notify::paused(conn, a.id)) {
        match sync_account(conn, &acc) {
            Ok(o) => {
                n += 1;
                if acc.kind == "dav" {
                    errors.extend(o.notes.into_iter().map(|p| format!("{}: {p}", acc.name)));
                }
            }
            Err(e) => errors.push(format!("{}: {e}", if acc.email.is_empty() { &acc.name } else { &acc.email })),
        }
    }
    // calendars on the web, a few times a day
    let (m, e) = crate::dav::refresh_due(conn, web_age);
    errors.extend(e);
    (n + m, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (Connection, i64) {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        let cal = db::save_record(&c, &Record { id: 0, kind: "calendar".into(), parent_id: 0, data: json!({ "name": "me@gmail.com", "sync": { "accountId": 1 } }) }).unwrap();
        (c, cal)
    }

    #[test]
    fn google_events_are_read() {
        let timed = google_event(&json!({
            "id": "abc", "status": "confirmed", "summary": "Group meeting", "location": "ExWi B5",
            "start": { "dateTime": "2026-12-25T10:00:00+01:00" }, "end": { "dateTime": "2026-12-25T11:00:00+01:00" },
            "reminders": { "useDefault": false, "overrides": [{ "method": "popup", "minutes": 30 }, { "method": "email", "minutes": 60 }] }
        }))
        .unwrap();
        assert_eq!(timed.title, "Group meeting");
        assert_eq!(timed.start, Utc.with_ymd_and_hms(2026, 12, 25, 9, 0, 0).unwrap().timestamp_millis());
        assert_eq!(timed.end - timed.start, 3_600_000);
        assert_eq!(timed.reminder, Some(30));
        assert!(!timed.all_day);
        let day = google_event(&json!({ "id": "d", "summary": "Holiday", "start": { "date": "2026-12-25" }, "end": { "date": "2026-12-26" }, "recurringEventId": "s1" })).unwrap();
        assert!(day.all_day);
        assert_eq!(day.start, local_midnight(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap()));
        assert_eq!(day.series, "s1");
        assert!(google_event(&json!({ "id": "x", "status": "cancelled" })).is_none());
    }

    #[test]
    fn outlook_events_are_read() {
        let timed = graph_event(&json!({
            "id": "AAMk", "subject": "DEMI & CHEAC", "start": { "dateTime": "2026-12-24T13:00:00.0000000", "timeZone": "UTC" },
            "end": { "dateTime": "2026-12-24T14:30:00.0000000", "timeZone": "UTC" }, "isAllDay": false,
            "isReminderOn": true, "reminderMinutesBeforeStart": 15, "location": { "displayName": "Room 2" }, "body": { "content": " Agenda " }
        }))
        .unwrap();
        assert_eq!(timed.start, Utc.with_ymd_and_hms(2026, 12, 24, 13, 0, 0).unwrap().timestamp_millis());
        assert_eq!(timed.reminder, Some(15));
        assert_eq!(timed.location, "Room 2");
        assert_eq!(timed.description, "Agenda");
        // an all-day event in Bern comes back in UTC as the evening before
        let day = graph_event(&json!({ "id": "D", "subject": "Christmas", "isAllDay": true,
            "start": { "dateTime": "2026-12-24T23:00:00.0000000" }, "end": { "dateTime": "2026-12-25T23:00:00.0000000" } })).unwrap();
        assert_eq!(day.start, local_midnight(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap()));
        assert_eq!(day.end, local_midnight(NaiveDate::from_ymd_opt(2026, 12, 26).unwrap()));
        assert!(graph_event(&json!({ "id": "C", "isCancelled": true, "start": { "dateTime": "2026-12-24T13:00:00" } })).is_none());
    }

    #[test]
    fn events_are_written_for_each_service() {
        let start = Utc.with_ymd_and_hms(2027, 1, 4, 9, 0, 0).unwrap().timestamp_millis();
        let d = json!({ "title": "Lab", "start": start, "end": start + 3_600_000, "allDay": false, "repeat": "weekly", "reminder": 10, "description": "", "location": "" });
        let g = google_body_in(&d, "Europe/Zurich");
        assert_eq!(g["start"]["dateTime"], "2027-01-04T09:00:00Z");
        assert_eq!(g["start"]["timeZone"], "Europe/Zurich", "a repeating event carries its time zone");
        assert_eq!(g["end"]["timeZone"], "Europe/Zurich");
        assert!(!local_zone().is_empty());
        assert_eq!(g["recurrence"][0], "RRULE:FREQ=WEEKLY");
        assert_eq!(g["reminders"]["overrides"][0]["minutes"], 10);
        let m = graph_body(&d);
        let zurich = |ms: i64| { // +1 in winter, +2 from 28 March 2027
            let h = if ms < 1_806_195_600_000 { 1 } else { 2 };
            Utc.timestamp_millis_opt(ms + h * 3_600_000).unwrap().naive_utc()
        };
        let z = graph_body_in(&d, windows_zone("Europe/Zurich").unwrap(), zurich);
        assert_eq!((z["start"]["dateTime"].as_str(), z["start"]["timeZone"].as_str()), (Some("2027-01-04T10:00:00"), Some("W. Europe Standard Time")));
        assert_eq!(z["end"]["timeZone"], "W. Europe Standard Time");
        // half past midnight on Tuesday in Zurich is still Monday in UTC: it repeats on Tuesdays
        let night = json!({ "title": "Night", "start": start + 52_200_000, "end": start + 55_800_000, "repeat": "weekly" });
        let n = graph_body_in(&night, "W. Europe Standard Time", zurich);
        assert_eq!((n["start"]["dateTime"].as_str(), n["recurrence"]["range"]["startDate"].as_str()), (Some("2027-01-05T00:30:00"), Some("2027-01-05")));
        assert_eq!(n["recurrence"]["pattern"]["daysOfWeek"][0], "tuesday");
        assert_eq!(windows_zone("Africa/Casablanca"), Some("Morocco Standard Time"));
        assert_eq!(windows_zone("Nowhere/Land"), None);
        assert_eq!(m["recurrence"]["pattern"]["type"], "weekly");
        assert!(m["isReminderOn"].as_bool().unwrap());
        let day = local_midnight(NaiveDate::from_ymd_opt(2027, 1, 6).unwrap());
        let a = json!({ "title": "Away", "start": day, "end": day + DAY_MS, "allDay": true, "repeat": "none", "reminder": null });
        assert_eq!(google_body(&a)["start"]["date"], "2027-01-06");
        assert_eq!(google_body(&a)["end"]["date"], "2027-01-07");
        assert!(google_body(&a)["recurrence"].is_null());
        assert_eq!(graph_body(&a)["start"]["dateTime"], "2027-01-06T00:00:00");
        assert!(!graph_body(&a)["isReminderOn"].as_bool().unwrap());
    }

    #[test]
    fn the_server_copy_is_merged_in() {
        let (c, cal) = db();
        let now = db::now_ms();
        let ev = |id: &str, title: &str, series: &str| Remote {
            id: id.into(), series: series.into(), title: title.into(), location: String::new(), description: String::new(),
            start: now + DAY_MS, end: now + DAY_MS + 3_600_000, all_day: false, reminder: None, ..Default::default()
        };
        let w = (now - 10 * DAY_MS, now + 10 * DAY_MS);
        let o = merge(&c, cal, &[ev("a", "Seminar", ""), ev("b", "Lunch", "")], w).unwrap();
        assert_eq!((o.added, o.changed, o.removed), (2, 0, 0));
        // renamed on the phone, and Lunch deleted there
        let o = merge(&c, cal, &[ev("a", "Seminar moved", "")], w).unwrap();
        assert_eq!((o.added, o.changed, o.removed), (0, 1, 1));
        let titles: Vec<String> = db::records(&c, "event").unwrap().iter().map(|r| r.data["title"].as_str().unwrap().to_string()).collect();
        assert_eq!(titles, vec!["Seminar moved"]);
        // an edit in Tamurt not sent yet is kept as it is
        let rec = db::records(&c, "event").unwrap().remove(0);
        db::save_record(&c, &Record { data: json!({ "title": "Mine", "remoteId": "a", "dirty": true, "start": now }), ..rec }).unwrap();
        let o = merge(&c, cal, &[ev("a", "Seminar moved", "")], w).unwrap();
        assert_eq!(o.changed, 0);
        assert_eq!(db::records(&c, "event").unwrap()[0].data["title"], "Mine");
        // a repeating event made in Tamurt: its days from the server don't come in as copies
        db::save_record(&c, &Record { id: 0, kind: "event".into(), parent_id: cal, data: json!({ "title": "Gym", "repeat": "weekly", "remoteId": "series1", "start": now }) }).unwrap();
        let o = merge(&c, cal, &[ev("a", "Seminar moved", ""), ev("series1_1", "Gym", "series1"), ev("series1_2", "Gym", "series1")], w).unwrap();
        assert_eq!((o.added, o.removed), (0, 0));
        assert_eq!(db::records(&c, "event").unwrap().len(), 2);
    }

    #[test]
    fn removing_an_account_takes_its_synced_copies_along() {
        let (c, cal) = db();
        c.execute("INSERT INTO accounts(id,kind,name,email,cal_refresh) VALUES(1,'imap','Gmail','me@gmail.com','sealed')", []).unwrap();
        let save = |kind: &str, parent: i64, data: Value| db::save_record(&c, &Record { id: 0, kind: kind.into(), parent_id: parent, data }).unwrap();
        let book = save("book", 0, json!({ "name": "me@gmail.com", "sync": { "accountId": 1 } }));
        save("event", cal, json!({ "title": "Talk" }));
        save("task", cal, json!({ "title": "Call back" }));
        save("contact", book, json!({ "name": "Ana" }));
        let own = save("calendar", 0, json!({ "name": "My Calendar" }));
        save("event", own, json!({ "title": "Mine" }));
        crate::send::remove_account(&c, 1).unwrap();
        let left = |kind: &str| db::records(&c, kind).unwrap().len();
        assert_eq!((left("event"), left("task"), left("contact"), left("book"), left("calendar")), (1, 0, 0, 0, 1));
        assert_eq!(c.query_row("SELECT COUNT(*) FROM accounts WHERE id=1", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn edits_and_deletions_in_tamurt_are_queued() {
        let (c, cal) = db();
        let id = db::save_record(&c, &Record { id: 0, kind: "event".into(), parent_id: cal, data: json!({ "title": "Talk", "remoteId": "r9" }) }).unwrap();
        assert_eq!(note_saved(&c, id), Some(1));
        assert_eq!(db::records(&c, "event").unwrap()[0].data["dirty"], true);
        assert_eq!(note_deleting(&c, id), Some(1));
        let q = db::records(&c, "caldel").unwrap();
        assert_eq!(q[0].data["remoteId"], "r9");
        // events in Tamurt's own calendars are left alone
        let own = db::save_record(&c, &Record { id: 0, kind: "calendar".into(), parent_id: 0, data: json!({ "name": "My Calendar" }) }).unwrap();
        let e = db::save_record(&c, &Record { id: 0, kind: "event".into(), parent_id: own, data: json!({ "title": "x" }) }).unwrap();
        assert_eq!(note_saved(&c, e), None);
    }

    /// What is changed while a copy is on its way to the server stays, and goes with the next sync.
    #[test]
    fn a_change_during_sending_is_not_lost() {
        let (c, cal) = db();
        c.execute("INSERT INTO accounts(id,kind,name,email,cal_refresh) VALUES(1,'imap','Gmail','me@gmail.com','sealed')", []).unwrap();
        let id = db::save_record(&c, &Record { id: 0, kind: "event".into(), parent_id: cal, data: json!({ "title": "Plan", "start": 5, "dirty": true, "newId": "abc" }) }).unwrap();
        let sent = db::records(&c, "event").unwrap().remove(0);
        // moved to another hour while the server was answering
        db::save_record(&c, &Record { data: json!({ "title": "Plan", "start": 9, "dirty": true, "newId": "abc" }), ..sent.clone() }).unwrap();
        settle(&c, &sent, &sent.data, &[("remoteId", json!("g1"))]).unwrap();
        let now = db::records(&c, "event").unwrap().remove(0);
        assert_eq!((now.data["start"].as_i64(), now.data["remoteId"].as_str(), now.data["dirty"].as_bool(), now.data["newId"].is_null()), (Some(9), Some("g1"), Some(true), true));
        // the same without a change: done
        settle(&c, &now, &now.data, &[("remoteId", json!("g1"))]).unwrap();
        assert!(db::records(&c, "event").unwrap()[0].data["dirty"].is_null());
        // deleted meanwhile: the server's new copy is deleted too, and doesn't come back
        c.execute("DELETE FROM records WHERE id=?1", [id]).unwrap();
        settle(&c, &sent, &sent.data, &[("remoteId", json!("g1"))]).unwrap();
        let q = db::records(&c, "caldel").unwrap();
        assert_eq!((q.len(), q[0].data["remoteId"].as_str(), q[0].data["accountId"].as_i64()), (1, Some("g1"), Some(1)));
    }

    /// The answer to a new event got lost on the way: the server lists it under the name it was
    /// sent with, and it isn't taken for a second event.
    #[test]
    fn an_event_without_an_answer_is_not_doubled() {
        let (c, cal) = db();
        let now = db::now_ms();
        db::save_record(&c, &Record { id: 0, kind: "event".into(), parent_id: cal, data: json!({ "title": "Plan", "start": now, "dirty": true, "newId": "abc", "taskId": 4 }) }).unwrap();
        let there = google_event(&json!({ "id": "abc", "summary": "Plan", "start": { "dateTime": "2027-01-06T10:00:00Z" }, "end": { "dateTime": "2027-01-06T11:00:00Z" } })).unwrap();
        let o = merge(&c, cal, &[there], (now - DAY_MS, now + DAY_MS)).unwrap();
        assert_eq!((o.added, db::records(&c, "event").unwrap().len()), (0, 1));
    }

    /// A list that is a moment behind doesn't delete what was just sent.
    #[test]
    fn what_was_just_sent_stays_while_the_list_is_behind() {
        let (c, cal) = db();
        let now = db::now_ms();
        db::save_record(&c, &Record { id: 0, kind: "event".into(), parent_id: cal, data: json!({ "title": "New", "start": now, "dirty": true }) }).unwrap();
        let r = db::records(&c, "event").unwrap().remove(0);
        settle(&c, &r, &r.data, &[("remoteId", json!("just-now"))]).unwrap();
        let w = (now - DAY_MS, now + DAY_MS);
        assert_eq!(merge(&c, cal, &[], w).unwrap().removed, 0);
        SENT.lock().unwrap().as_mut().unwrap().insert("just-now".into(), now - 11 * 60_000);
        assert_eq!(merge(&c, cal, &[], w).unwrap().removed, 1, "later it counts");
    }
}
