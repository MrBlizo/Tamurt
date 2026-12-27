//! Changing a repeating event: only this day, this and the later days, or all of them.
//!
//! In Tamurt a repeating event is one record; days taken out are in its `skip`, and changed
//! days are records of their own (`partOf` the event, `origStart` the day they stand for).
//! Google and Outlook hand Tamurt each day as an event of its own (`series` names the
//! repeating event), so there "all" and "this and later" are changed on the server.

use crate::calsync::{self, call, enc, local_date, provider_for, token};
use crate::db::{self, Record};
use crate::ical::{rule_of, rule_part, read_rule};
use chrono::{Datelike, Duration, Local, NaiveDateTime, TimeZone};
use rusqlite::{params, Connection};
use serde_json::{json, Value};

type R<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn clock(ms: i64) -> NaiveDateTime {
    Local.timestamp_millis_opt(ms).single().unwrap_or_default().naive_local()
}

fn at(t: NaiveDateTime) -> i64 {
    // a time that the clocks skip counts as an hour later
    Local.from_local_datetime(&t).earliest().or_else(|| Local.from_local_datetime(&(t + Duration::hours(1))).earliest()).map(|t| t.timestamp_millis()).unwrap_or(0)
}

/// Moves a time by a change of clock time: 9:00 to 10:00 is an hour later on every day, also
/// across the days when clocks change.
fn moved(ms: i64, by: Duration) -> i64 {
    at(clock(ms) + by)
}

/// "MO,TH" two days later is "WE,SA".
fn turn_days(rule: &str, days: i64) -> String {
    const D: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];
    let weekly = rule_part(rule, "FREQ").as_deref() == Some("WEEKLY");
    if days % 7 == 0 || !weekly {
        return rule.into();
    }
    rule.split(';')
        .map(|p| match p.split_once('=') {
            Some((k, v)) if k.eq_ignore_ascii_case("BYDAY") => {
                let mut l: Vec<usize> = v.split(',').filter_map(|d| D.iter().position(|x| x.eq_ignore_ascii_case(d.trim()))).map(|i| (i as i64 + days).rem_euclid(7) as usize).collect();
                l.sort_unstable();
                format!("BYDAY={}", l.iter().map(|i| D[*i]).collect::<Vec<_>>().join(","))
            }
            _ => p.to_string(),
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// The whole series after one of its days was changed from `old` to `new`: only what was
/// changed is taken over, and times move as far as that day's did.
pub fn carry_over(master: &Value, old: &Value, new: &Value) -> (Value, Duration) {
    let mut m = master.clone();
    for k in ["title", "location", "description", "reminder", "category", "status", "guests", "organizer", "mine"] {
        if !new[k].is_null() && new[k] != old[k] || (k == "reminder" && new.get(k).is_some() && new[k] != old[k]) {
            m[k] = new[k].clone();
        }
    }
    let t = |d: &Value, k: &str| d[k].as_i64().unwrap_or(0);
    let by = clock(t(new, "start")) - clock(t(old, "start"));
    let (len, was) = (t(new, "end") - t(new, "start"), t(old, "end") - t(old, "start"));
    if by != Duration::zero() || len != was || new["allDay"] != old["allDay"] {
        let start = moved(t(master, "start"), by);
        m["start"] = json!(start);
        m["end"] = json!(start + len);
        m["allDay"] = new["allDay"].clone();
        let days = (clock(t(new, "start")).date() - clock(t(old, "start")).date()).num_days();
        if let Some(r) = master["rrule"].as_str().filter(|r| !r.is_empty()) {
            m["rrule"] = json!(turn_days(r, days));
        }
        for list in ["skip"] {
            if let Some(a) = master[list].as_array() {
                m[list] = json!(a.iter().filter_map(|v| v.as_i64()).map(|v| moved(v, by)).collect::<Vec<_>>());
            }
        }
    }
    // the way it repeats was changed as well
    if new["repeat"].as_str().is_some_and(|r| r != "none") && ["repeat", "rrule", "repeatUntil"].iter().any(|k| new[*k] != old[*k] && !old["repeat"].is_null()) {
        for k in ["repeat", "rrule", "repeatUntil"] {
            m[k] = new[k].clone();
        }
    }
    (m, by)
}

/// Ends a series before the day `day`: its last moment is just before that day's.
fn end_before(m: &mut Value, day: i64) {
    m["repeatUntil"] = json!(if m["allDay"].as_bool() == Some(true) { day - 43_200_000 } else { day - 1000 });
}

fn clean(d: &mut Value) {
    if let Some(o) = d.as_object_mut() {
        for k in ["remoteId", "etag", "file", "uid", "partOf", "origStart", "series", "dirty", "skip", "onlyDay"] {
            o.remove(k);
        }
    }
}

fn record(c: &Connection, id: i64) -> R<Record> {
    c.query_row("SELECT id, kind, parent_id, data FROM records WHERE id=?1", [id], |r| {
        Ok(Record { id: r.get(0)?, kind: r.get(1)?, parent_id: r.get(2)?, data: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or(Value::Null) })
    })
    .map_err(|_| "This event isn't here any more. It was changed or deleted on another device.".into())
}

fn days(c: &Connection, master: i64) -> R<Vec<Record>> {
    Ok(db::records(c, "event")?.into_iter().filter(|r| r.data["partOf"].as_i64() == Some(master)).collect())
}

/// Changes (`new`) or deletes (None) one day, this and later days, or all days of the
/// repeating event that `id` is, or is a day of. `day` is when the chosen day was planned.
/// Returns the account whose calendar must sync, if any.
///
/// With `tell`, the guests of a meeting hear about it, with these words added (may be empty).
/// Only Google and Outlook do that here; for other calendars meet.rs writes the emails.
pub fn change(c: &Connection, id: i64, day: i64, scope: &str, new: Option<&Value>, tell: Option<&str>) -> R<Option<i64>> {
    // Google and Outlook are asked over the network: no transaction is kept open for that
    let parent = record(c, id)?.parent_id;
    if calsync::synced_calendar(c, parent).and_then(|a| db::account(c, a).ok()).is_some_and(|a| a.kind != "dav") {
        return change_in(c, id, day, scope, new, tell);
    }
    let tx = c.unchecked_transaction().map_err(err)?;
    let done = change_in(c, id, day, scope, new, tell)?;
    tx.commit().map_err(err)?;
    Ok(done)
}

/// The same, inside a transaction of the caller's.
pub(crate) fn change_in(c: &Connection, id: i64, day: i64, scope: &str, new: Option<&Value>, tell: Option<&str>) -> R<Option<i64>> {
    let rec = record(c, id)?;
    let account = calsync::synced_calendar(c, rec.parent_id);
    if rec.data["series"].as_str().is_some_and(|s| !s.is_empty()) {
        return remote_change(c, &rec, account.ok_or("This calendar isn't synced any more.")?, scope, new, tell).map(Some);
    }
    let master = match rec.data["partOf"].as_i64() {
        Some(m) => record(c, m)?,
        None => rec.clone(),
    };
    // Google and Outlook: one day of an event that Tamurt itself made and sent
    let by_day = account.and_then(|a| db::account(c, a).ok()).filter(|a| provider_for(a).is_some_and(|p| p != "dav"));
    if let (Some(acc), "one") = (&by_day, scope) {
        return one_day_remote(c, acc, &master, day, new, tell).map(Some);
    }
    let first = master.data["start"].as_i64().unwrap_or(0);
    let scope = if scope == "later" && day <= first { "all" } else { scope };
    let kids = days(c, master.id)?;
    let of_day = kids.iter().find(|k| k.data["origStart"].as_i64() == Some(day));
    let mut m = master.data.clone();
    // the chosen day as it was, to see what the person changed
    let old_day = || {
        let mut o = of_day.map(|k| k.data.clone()).unwrap_or_else(|| master.data.clone());
        if of_day.is_none() {
            let len = master.data["end"].as_i64().unwrap_or(0) - first;
            o["start"] = json!(day);
            o["end"] = json!(day + len);
        }
        for k in ["repeat", "rrule", "repeatUntil"] {
            o[k] = master.data[k].clone();
        }
        o
    };
    let mut also = None;
    match (scope, new) {
        ("one", Some(n)) => {
            let mut d = n.clone();
            clean(&mut d);
            for (k, v) in [("repeat", json!("none")), ("rrule", json!("")), ("repeatUntil", Value::Null), ("partOf", json!(master.id)), ("origStart", json!(day))] {
                d[k] = v;
            }
            db::save_record(c, &Record { id: of_day.map_or(0, |k| k.id), kind: "event".into(), parent_id: master.parent_id, data: d })?;
        }
        ("one", None) => {
            let mut skip: Vec<i64> = m["skip"].as_array().into_iter().flatten().filter_map(|v| v.as_i64()).collect();
            if !skip.contains(&day) {
                skip.push(day);
            }
            m["skip"] = json!(skip);
            if let Some(k) = of_day {
                c.execute("DELETE FROM records WHERE id=?1", [k.id]).map_err(err)?;
            }
        }
        ("later", n) => {
            end_before(&mut m, day);
            let later: Vec<&Record> = kids.iter().filter(|k| k.data["origStart"].as_i64().unwrap_or(0) >= day).collect();
            let mut moved_to = None;
            if let Some(n) = n {
                let (_, by) = carry_over(&master.data, &old_day(), n);
                let mut d = n.clone();
                clean(&mut d);
                d["skip"] = json!(m["skip"].as_array().into_iter().flatten().filter_map(|v| v.as_i64()).filter(|v| *v >= day).map(|v| moved(v, by)).collect::<Vec<_>>());
                d["zone"] = master.data["zone"].clone();
                let id = db::save_record(c, &Record { id: 0, kind: "event".into(), parent_id: master.parent_id, data: d })?;
                also = Some(id);
                moved_to = Some((id, by));
            }
            for k in later {
                match moved_to {
                    Some((to, by)) if k.data["origStart"].as_i64() != Some(day) => {
                        let mut d = k.data.clone();
                        d["partOf"] = json!(to);
                        d["origStart"] = json!(moved(d["origStart"].as_i64().unwrap_or(0), by));
                        db::save_record(c, &Record { data: d, ..k.clone() })?;
                    }
                    _ => {
                        c.execute("DELETE FROM records WHERE id=?1", [k.id]).map_err(err)?;
                    }
                }
            }
        }
        ("all", Some(n)) => {
            let (d, by) = carry_over(&master.data, &old_day(), n);
            m = d;
            for k in &kids {
                let mut d = k.data.clone();
                d["origStart"] = json!(moved(d["origStart"].as_i64().unwrap_or(0), by));
                db::save_record(c, &Record { data: d, ..k.clone() })?;
            }
        }
        ("all", None) => {
            let account = calsync::note_deleting(c, master.id);
            c.execute("DELETE FROM records WHERE id=?1 OR (kind='event' AND json_extract(data,'$.partOf')=?1)", params![master.id]).map_err(err)?;
            return Ok(account);
        }
        _ => return Err(format!("Unknown choice for a repeating event: {scope}")),
    }
    db::save_record(c, &Record { data: m, ..master.clone() })?;
    if let Some(id) = also {
        calsync::note_saved(c, id);
    }
    Ok(calsync::note_saved(c, master.id))
}

// ---------------------------------------------------------------- Google and Outlook

const GOOGLE: &str = "https://www.googleapis.com/calendar/v3/calendars/primary/events";
const GRAPH: &str = "https://graph.microsoft.com/v1.0/me/events";
const WEEK: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
const SHORT: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];
const INDEX: [(&str, i64); 5] = [("first", 1), ("second", 2), ("third", 3), ("fourth", 4), ("last", -1)];

/// How often an Outlook event repeats, from a rule; None when Outlook can't repeat that way.
pub fn graph_recurrence(d: &Value, first: chrono::NaiveDate) -> Option<Value> {
    let rule = rule_of(d)?;
    let part = |k: &str| rule_part(&rule, k);
    let interval: i64 = part("INTERVAL").and_then(|i| i.parse().ok()).unwrap_or(1);
    let days: Vec<(i64, usize)> = part("BYDAY")
        .map(|v| {
            v.split(',')
                .filter_map(|d| {
                    let (n, day) = d.split_at(d.len().checked_sub(2)?);
                    Some((n.parse().unwrap_or(0), SHORT.iter().position(|s| *s == day)?))
                })
                .collect()
        })
        .unwrap_or_default();
    let names = |l: &[(i64, usize)]| l.iter().map(|(_, d)| WEEK[*d]).collect::<Vec<_>>();
    let nth = days.first().map(|d| d.0).filter(|n| *n != 0).or_else(|| part("BYSETPOS").and_then(|p| p.parse().ok()));
    let index = nth.and_then(|n| INDEX.iter().find(|i| i.1 == n)).map(|i| i.0);
    let month = part("BYMONTH").and_then(|m| m.parse::<u32>().ok()).unwrap_or(first.month());
    let day = part("BYMONTHDAY").and_then(|m| m.parse::<u32>().ok()).unwrap_or(first.day());
    let p = match part("FREQ")?.as_str() {
        "DAILY" if days.is_empty() => json!({ "type": "daily", "interval": interval }),
        "DAILY" | "WEEKLY" => {
            let l = if days.is_empty() { vec![WEEK[first.weekday().num_days_from_sunday() as usize]] } else { names(&days) };
            json!({ "type": "weekly", "interval": interval, "daysOfWeek": l, "firstDayOfWeek": "monday" })
        }
        "MONTHLY" if days.is_empty() => json!({ "type": "absoluteMonthly", "interval": interval, "dayOfMonth": day }),
        "MONTHLY" => json!({ "type": "relativeMonthly", "interval": interval, "daysOfWeek": names(&days), "index": index? }),
        "YEARLY" if days.is_empty() => json!({ "type": "absoluteYearly", "interval": interval, "dayOfMonth": day, "month": month }),
        "YEARLY" => json!({ "type": "relativeYearly", "interval": interval, "daysOfWeek": names(&days), "index": index?, "month": month }),
        _ => return None,
    };
    let start = first.format("%Y-%m-%d").to_string();
    let range = match (d["repeatUntil"].as_i64(), part("COUNT").and_then(|c| c.parse::<i64>().ok())) {
        (Some(u), _) => json!({ "type": "endDate", "startDate": start, "endDate": local_date(u).format("%Y-%m-%d").to_string() }),
        (None, Some(n)) => json!({ "type": "numbered", "startDate": start, "numberOfOccurrences": n }),
        _ => json!({ "type": "noEnd", "startDate": start }),
    };
    Some(json!({ "pattern": p, "range": range }))
}

/// The same the other way: an Outlook event's way of repeating as a rule.
pub fn graph_rule(r: &Value) -> Option<String> {
    let p = &r["pattern"];
    let n = p["interval"].as_i64().unwrap_or(1);
    let every = if n > 1 { format!(";INTERVAL={n}") } else { String::new() };
    let days: Vec<&str> = p["daysOfWeek"].as_array().into_iter().flatten().filter_map(|d| WEEK.iter().position(|w| d.as_str() == Some(w)).map(|i| SHORT[i])).collect();
    let nth = INDEX.iter().find(|i| p["index"].as_str() == Some(i.0)).map(|i| i.1).unwrap_or(1);
    let on = days.iter().map(|d| format!("{nth}{d}")).collect::<Vec<_>>().join(",");
    let (month, day) = (p["month"].as_i64().unwrap_or(1), p["dayOfMonth"].as_i64().unwrap_or(1));
    let mut s = match p["type"].as_str()? {
        "daily" => format!("FREQ=DAILY{every}"),
        "weekly" => format!("FREQ=WEEKLY{every};BYDAY={}", days.join(",")),
        "absoluteMonthly" => format!("FREQ=MONTHLY{every};BYMONTHDAY={day}"),
        "relativeMonthly" => format!("FREQ=MONTHLY{every};BYDAY={on}"),
        "absoluteYearly" => format!("FREQ=YEARLY{every};BYMONTH={month};BYMONTHDAY={day}"),
        "relativeYearly" => format!("FREQ=YEARLY{every};BYMONTH={month};BYDAY={on}"),
        _ => return None,
    };
    match r["range"]["type"].as_str() {
        Some("endDate") => s.push_str(&format!(";UNTIL={}", r["range"]["endDate"].as_str().unwrap_or("").replace('-', ""))),
        Some("numbered") => s.push_str(&format!(";COUNT={}", r["range"]["numberOfOccurrences"].as_i64().unwrap_or(1))),
        _ => {}
    }
    Some(s)
}

fn event_url(provider: &str, id: &str) -> String {
    format!("{}/{}", if provider == "google-calendar" { GOOGLE } else { GRAPH }, enc(id))
}

/// A repeating event as the server has it, in Tamurt's terms.
fn series_data(provider: &str, v: &Value) -> Option<Value> {
    let google = provider == "google-calendar";
    let r = if google { calsync::google_event(v)? } else { calsync::graph_event(v)? };
    let mut d = json!({});
    calsync::apply_remote(&mut d, &r);
    let rule = if google {
        v["recurrence"].as_array().into_iter().flatten().filter_map(|l| l.as_str()?.strip_prefix("RRULE:").map(String::from)).next()
    } else {
        graph_rule(&v["recurrence"])
    }?;
    let (repeat, rrule, until) = read_rule(&rule, r.start);
    d["repeat"] = json!(repeat);
    d["rrule"] = json!(rrule);
    d["repeatUntil"] = json!(until);
    Some(d)
}

/// The repeating event behind one of its days ("series"), for the editor to show how it repeats.
pub fn master_of(c: &Connection, id: i64) -> R<Value> {
    let rec = record(c, id)?;
    let acc = db::account(c, calsync::synced_calendar(c, rec.parent_id).ok_or("This calendar isn't synced any more.")?)?;
    let provider = provider_for(&acc).ok_or("This account can't sync a calendar.")?;
    let v = call(provider, "GET", &event_url(provider, rec.data["series"].as_str().unwrap_or("")), &token(c, &acc)?, None)?;
    series_data(provider, &v).ok_or_else(|| "The server didn't say how this event repeats.".into())
}

/// What goes to the server for a series: Google keeps its days taken out beside the rule.
fn body(provider: &str, d: &Value, before: &Value) -> Value {
    if provider != "google-calendar" {
        return calsync::graph_body(d);
    }
    let mut b = calsync::google_body(d);
    if let (Some(new), Some(old)) = (b["recurrence"].as_array().cloned(), before["recurrence"].as_array()) {
        let kept = old.iter().filter(|l| !l.as_str().unwrap_or("").starts_with("RRULE")).cloned();
        b["recurrence"] = json!(new.into_iter().chain(kept).collect::<Vec<_>>());
    }
    b
}

fn remote_change(c: &Connection, rec: &Record, account: i64, scope: &str, new: Option<&Value>, tell: Option<&str>) -> R<i64> {
    let acc = db::account(c, account)?;
    let provider = provider_for(&acc).ok_or("This account can't sync a calendar.")?;
    if scope == "one" {
        match new {
            Some(n) => {
                let mut d = n.clone();
                for (k, v) in [("repeat", json!("none")), ("rrule", json!("")), ("remoteId", rec.data["remoteId"].clone()), ("series", rec.data["series"].clone())] {
                    d[k] = v;
                }
                if let Some(t) = tell {
                    d["tell"] = json!({ "message": t });
                }
                db::save_record(c, &Record { data: d, ..rec.clone() })?;
                calsync::note_saved(c, rec.id);
            }
            None => {
                if let Some(t) = tell {
                    let mut d = rec.data.clone();
                    d["tell"] = json!({ "message": t });
                    db::save_record(c, &Record { data: d, ..rec.clone() })?;
                }
                calsync::note_deleting(c, rec.id);
                c.execute("DELETE FROM records WHERE id=?1", [rec.id]).map_err(err)?;
            }
        }
        return Ok(account);
    }
    let t = token(c, &acc)?;
    let url = event_url(provider, rec.data["series"].as_str().unwrap_or(""));
    let before = call(provider, "GET", &url, &t, None)?;
    let master = series_data(provider, &before).ok_or("The server didn't say how this event repeats, so Tamurt can only change this one day.")?;
    let day = rec.data["start"].as_i64().unwrap_or(0);
    let scope = if day <= master["start"].as_i64().unwrap_or(0) { "all" } else { scope };
    // this day as it was: with the series' way of repeating, so an unchanged one counts as unchanged
    let mut old = rec.data.clone();
    for k in ["repeat", "rrule", "repeatUntil"] {
        old[k] = master[k].clone();
    }
    let google = provider == "google-calendar";
    let said = calsync::say(provider, master["mine"].as_bool() == Some(true) || new.is_some_and(|n| n["mine"].as_bool() == Some(true)), tell.is_some());
    let words = tell.unwrap_or("");
    match (scope, new) {
        ("all", None) => {
            if tell.is_some() && !google {
                call(provider, "POST", &format!("{url}/cancel"), &t, Some(&json!({ "comment": words })))?;
            } else {
                call(provider, "DELETE", &format!("{url}{said}"), &t, None)?;
                crate::meet::word(c, &acc, &rec.data, "Cancelled", words)?;
            }
        }
        ("all", Some(n)) => {
            let (d, _) = carry_over(&master, &old, n);
            let mut b = body(provider, &d, &before);
            if tell.is_some() {
                calsync::invite_people(provider, &mut b, &d, &before);
            }
            call(provider, "PATCH", &format!("{url}{said}"), &t, Some(&b))?;
            crate::meet::word(c, &acc, &d, "Changed", words)?;
        }
        ("later", n) => {
            // the new part first: if that fails, nothing is lost
            if let Some(n) = n {
                let mut d = n.clone();
                clean(&mut d);
                let mut b = body(provider, &d, &Value::Null);
                calsync::invite_people(provider, &mut b, &d, &Value::Null);
                call(provider, "POST", &format!("{}{said}", if google { GOOGLE } else { GRAPH }), &t, Some(&b))?;
            }
            let mut m = master.clone();
            end_before(&mut m, day);
            call(provider, "PATCH", &format!("{url}{said}"), &t, Some(&json!({ "recurrence": body(provider, &m, &before)["recurrence"] })))?;
            crate::meet::word(c, &acc, &rec.data, if new.is_some() { "Changed" } else { "Cancelled" }, words)?;
        }
        _ => return Err(format!("Unknown choice for a repeating event: {scope}")),
    }
    Ok(account)
}

/// One day of a repeating event that Tamurt made and Google or Outlook has: the day is changed
/// there, and from then on Tamurt shows the event's days as the server hands them out.
fn one_day_remote(c: &Connection, acc: &db::Account, master: &Record, day: i64, new: Option<&Value>, tell: Option<&str>) -> R<i64> {
    let provider = provider_for(acc).ok_or("This account can't sync a calendar.")?;
    if master.data["remoteId"].as_str().unwrap_or("").is_empty() || master.data["dirty"].as_bool() == Some(true) {
        calsync::sync_account(c, acc)?;
    }
    let master = record(c, master.id)?;
    let id = master.data["remoteId"].as_str().filter(|s| !s.is_empty()).ok_or("This event hasn't reached the server yet. Try again when you are online.")?;
    let t = token(c, acc)?;
    let time = |ms: i64| enc(&chrono::Utc.timestamp_millis_opt(ms).single().unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
    let (from, to) = (time(day - 86_400_000), time(day + 2 * 86_400_000));
    let url = if provider == "google-calendar" { format!("{GOOGLE}/{}/instances?timeMin={from}&timeMax={to}", enc(id)) } else { format!("{GRAPH}/{}/instances?startDateTime={from}&endDateTime={to}", enc(id)) };
    let v = call(provider, "GET", &url, &t, None)?;
    let list = if provider == "google-calendar" { &v["items"] } else { &v["value"] };
    let hit = list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| if provider == "google-calendar" { calsync::google_event(x) } else { calsync::graph_event(x) })
        .find(|r| (r.start - day).abs() < 3_600_000 || (r.all_day && local_date(r.start) == local_date(day)))
        .ok_or("The server doesn't have that day any more. Sync the calendar and try again.")?;
    let meeting = master.data["mine"].as_bool() == Some(true) && master.data["guests"].is_array();
    let (words, url) = (tell.unwrap_or(""), event_url(provider, &hit.id));
    let said = calsync::say(provider, meeting, tell.is_some());
    match new {
        Some(n) => {
            let mut d = n.clone();
            d["repeat"] = json!("none");
            let mut b = body(provider, &d, &Value::Null);
            if let Some(o) = b.as_object_mut() {
                o.remove("recurrence");
            }
            if tell.is_some() {
                calsync::invite_people(provider, &mut b, &d, &call(provider, "GET", &url, &t, None)?);
            }
            call(provider, "PATCH", &format!("{url}{said}"), &t, Some(&b))?;
            crate::meet::word(c, acc, &d, "Changed", words)?;
        }
        None if meeting && tell.is_some() && provider != "google-calendar" => {
            call(provider, "POST", &format!("{url}/cancel"), &t, Some(&json!({ "comment": words })))?;
        }
        None => {
            call(provider, "DELETE", &format!("{url}{said}"), &t, None)?;
            let mut d = master.data.clone();
            (d["start"], d["end"]) = (json!(hit.start), json!(hit.end));
            crate::meet::word(c, acc, &d, "Cancelled", words)?;
        }
    }
    // not "deleted": the server's own days take its place with the next sync
    c.execute("DELETE FROM records WHERE id=?1", [master.id]).map_err(err)?;
    Ok(acc.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(s: &str) -> i64 {
        at(NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap())
    }

    fn weekly() -> Value {
        json!({ "title": "Meeting", "location": "A", "description": "", "start": ms("2026-12-07 09:00"), "end": ms("2026-12-07 10:00"), "allDay": false,
            "repeat": "custom", "rrule": "FREQ=WEEKLY;BYDAY=MO,TH", "repeatUntil": null, "reminder": 15, "skip": [ms("2026-12-24 09:00")] })
    }

    fn db() -> (Connection, i64) {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        let cal = db::save_record(&c, &Record { id: 0, kind: "calendar".into(), parent_id: 0, data: json!({ "name": "Home" }) }).unwrap();
        let id = db::save_record(&c, &Record { id: 0, kind: "event".into(), parent_id: cal, data: weekly() }).unwrap();
        (c, id)
    }

    fn all(c: &Connection) -> Vec<Record> {
        db::records(c, "event").unwrap()
    }

    fn day(start: &str, title: &str) -> Value {
        let mut d = weekly();
        d["start"] = json!(ms(start));
        d["end"] = json!(ms(start) + 3_600_000);
        d["title"] = json!(title);
        d
    }

    #[test]
    fn only_this_day() {
        let (c, id) = db();
        change(&c, id, ms("2026-12-10 09:00"), "one", Some(&day("2026-12-10 14:00", "Moved")), None).unwrap();
        let l = all(&c);
        assert_eq!(l.len(), 2);
        let k = &l[1];
        assert_eq!((k.data["partOf"].as_i64(), k.data["origStart"].as_i64(), k.data["repeat"].as_str(), k.data["title"].as_str()), (Some(id), Some(ms("2026-12-10 09:00")), Some("none"), Some("Moved")));
        assert_eq!(l[0].data["title"], "Meeting", "the rest stays");
        // the same day again changes the same record; deleting it takes the day out
        change(&c, k.id, ms("2026-12-10 09:00"), "one", Some(&day("2026-12-10 15:00", "Again")), None).unwrap();
        assert_eq!(all(&c).len(), 2);
        change(&c, k.id, ms("2026-12-10 09:00"), "one", None, None).unwrap();
        let l = all(&c);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].data["skip"], json!([ms("2026-12-24 09:00"), ms("2026-12-10 09:00")]));
    }

    #[test]
    fn this_and_later() {
        let (c, id) = db();
        change(&c, id, ms("2026-12-10 09:00"), "one", Some(&day("2026-12-10 14:00", "Early change")), None).unwrap();
        change(&c, id, ms("2026-12-28 09:00"), "one", Some(&day("2026-12-28 14:00", "Late change")), None).unwrap();
        change(&c, id, ms("2026-12-21 09:00"), "later", Some(&day("2026-12-21 10:00", "New time")), None).unwrap();
        let l = all(&c);
        let by = |t: &str| l.iter().find(|r| r.data["title"] == t).unwrap_or_else(|| panic!("{t} is missing"));
        assert_eq!(by("Meeting").data["repeatUntil"], json!(ms("2026-12-21 09:00") - 1000));
        assert_eq!(by("New time").data["start"], json!(ms("2026-12-21 10:00")));
        assert_eq!(by("New time").data["skip"], json!([ms("2026-12-24 10:00")]), "the day taken out stays out, at its new time");
        assert_eq!(by("Early change").data["partOf"], json!(id));
        assert_eq!((&by("Late change").data["partOf"], &by("Late change").data["origStart"]), (&json!(by("New time").id), &json!(ms("2026-12-28 10:00"))));
        change(&c, by("New time").id, ms("2026-12-31 10:00"), "later", None, None).unwrap();
        assert!(all(&c).iter().any(|r| r.data["title"] == "New time" && r.data["repeatUntil"].as_i64() == Some(ms("2026-12-31 10:00") - 1000)));
    }

    #[test]
    fn all_days() {
        let (c, id) = db();
        change(&c, id, ms("2026-12-10 09:00"), "one", Some(&day("2026-12-10 14:00", "Moved")), None).unwrap();
        // Monday the 14th becomes Tuesday the 15th at 11: every day moves by one, two hours later
        let mut n = day("2026-12-15 11:00", "Meeting");
        n["location"] = json!("B");
        change(&c, id, ms("2026-12-14 09:00"), "all", Some(&n), None).unwrap();
        let l = all(&c);
        let m = &l.iter().find(|r| r.id == id).unwrap().data;
        assert_eq!((m["start"].as_i64(), m["rrule"].as_str(), m["location"].as_str()), (Some(ms("2026-12-08 11:00")), Some("FREQ=WEEKLY;BYDAY=TU,FR"), Some("B")));
        assert_eq!(m["skip"], json!([ms("2026-12-25 11:00")]));
        assert_eq!(l.iter().find(|r| r.id != id).unwrap().data["origStart"], json!(ms("2026-12-11 11:00")));
        change(&c, id, ms("2026-12-15 11:00"), "all", None, None).unwrap();
        assert!(all(&c).is_empty(), "its changed days go with it");
    }

    #[test]
    fn only_what_changed_is_carried_over() {
        let m = weekly();
        let old = day("2026-12-14 09:00", "Changed that day");
        let mut new = old.clone();
        new["location"] = json!("C");
        new["reminder"] = Value::Null;
        let (d, _) = carry_over(&m, &old, &new);
        assert_eq!((d["title"].as_str(), d["location"].as_str(), d["start"].as_i64()), (Some("Meeting"), Some("C"), m["start"].as_i64()));
        assert!(d["reminder"].is_null(), "taking the reminder away counts as a change");
        new["rrule"] = json!("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH");
        assert_eq!(carry_over(&m, &old, &new).0["rrule"], new["rrule"]);
    }

    #[test]
    fn outlook_repeats_go_both_ways() {
        let first = chrono::NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(); // the second Tuesday
        for rule in ["FREQ=DAILY;INTERVAL=3", "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,TH", "FREQ=MONTHLY;BYDAY=2TU", "FREQ=MONTHLY;BYDAY=-1FR", "FREQ=MONTHLY;INTERVAL=3;BYMONTHDAY=8", "FREQ=YEARLY;BYMONTH=12;BYDAY=2TU", "FREQ=WEEKLY;BYDAY=TU;COUNT=6"] {
            let r = graph_recurrence(&json!({ "repeat": "custom", "rrule": rule, "allDay": false }), first).unwrap();
            assert_eq!(graph_rule(&r).unwrap(), rule);
        }
        assert_eq!(graph_recurrence(&json!({ "repeat": "custom", "rrule": "FREQ=HOURLY" }), first), None);
        assert_eq!(graph_recurrence(&json!({ "repeat": "weekdays" }), first).unwrap()["pattern"]["daysOfWeek"].as_array().unwrap().len(), 5);
    }

    #[test]
    fn a_google_series_is_read_and_keeps_its_exceptions() {
        let v = json!({ "id": "s1", "summary": "Sync", "start": { "dateTime": "2026-12-07T09:00:00+01:00" }, "end": { "dateTime": "2026-12-07T10:00:00+01:00" },
            "recurrence": ["RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO", "EXDATE;TZID=Europe/Zurich:20261221T090000"] });
        let d = series_data("google-calendar", &v).unwrap();
        assert_eq!((d["repeat"].as_str(), d["rrule"].as_str()), (Some("custom"), Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO")));
        let b = body("google-calendar", &d, &v);
        assert_eq!(b["recurrence"], json!(["RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO", "EXDATE;TZID=Europe/Zurich:20261221T090000"]));
    }
}
