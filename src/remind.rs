//! Event reminders, also with Tamurt's window closed.
//!
//! Repeating events are worked out here with the same rules as the interface
//! (ui/src/recur.ts); tests/recur.json holds days made by that code, so the two stay alike.
//! A reminder is known by its event's start and title, not by its record, because a sync
//! may replace the record. What was dismissed or snoozed is kept in "reminders.state".

use crate::db::{self, R};
use chrono::{DateTime, Datelike, Duration, Local, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Utc};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};

const MIN: i64 = 60_000;
const DAY: i64 = 86_400_000;
const STATE: &str = "reminders.state";

// ---------------------------------------------------------------- repeat rules

#[derive(Default, Debug)]
struct Rule {
    freq: String,
    interval: i64,
    count: usize,
    by_day: Vec<(i64, i64)>,
    by_month_day: Vec<i64>,
    by_month: Vec<i64>,
    by_set_pos: Vec<i64>,
    wkst: i64,
}

const DAYS: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];

fn parse_rule(text: &str) -> Rule {
    let up = text.to_uppercase();
    let get = |k: &str| up.split(';').filter_map(|p| p.split_once('=')).find(|(n, _)| n.trim() == k).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    let nums = |k: &str| get(k).split(',').filter_map(|x| x.trim().parse::<i64>().ok()).collect::<Vec<_>>();
    let day = |s: &str| DAYS.iter().position(|d| *d == s).map(|d| d as i64);
    Rule {
        freq: get("FREQ"),
        interval: get("INTERVAL").parse::<i64>().unwrap_or(1).max(1),
        count: get("COUNT").parse().unwrap_or(0),
        by_day: get("BYDAY")
            .split(',')
            .filter_map(|x| {
                let x = x.trim();
                let at = x.len().checked_sub(2)?;
                let (n, d) = (x.get(..at)?, day(x.get(at..)?)?);
                Some((if n.is_empty() { 0 } else { n.parse().ok()? }, d))
            })
            .collect(),
        by_month_day: nums("BYMONTHDAY"),
        by_month: nums("BYMONTH"),
        by_set_pos: nums("BYSETPOS"),
        wkst: day(&get("WKST")).unwrap_or(1),
    }
}

fn rule_of(d: &Value) -> Option<Rule> {
    let r = match d["repeat"].as_str().unwrap_or("none") {
        "daily" => parse_rule("FREQ=DAILY"),
        "weekdays" => parse_rule("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"),
        "weekly" => parse_rule("FREQ=WEEKLY"),
        "monthly" => parse_rule("FREQ=MONTHLY"),
        "yearly" => parse_rule("FREQ=YEARLY"),
        "custom" => parse_rule(d["rrule"].as_str().unwrap_or("")),
        _ => return None,
    };
    (!r.freq.is_empty()).then_some(r)
}

fn weekday(d: NaiveDate) -> i64 {
    d.weekday().num_days_from_sunday() as i64
}

fn month_len(y: i32, m: u32) -> i64 {
    let next = if m == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1) } else { NaiveDate::from_ymd_opt(y, m + 1, 1) };
    next.and_then(|n| n.pred_opt()).map(|d| d.day() as i64).unwrap_or(28)
}

/// The nth of a list, counted from 1, or from the end with a minus.
fn nth<T: Copy>(list: &[T], n: i64) -> Option<T> {
    let i = if n > 0 { n - 1 } else { list.len() as i64 + n };
    usize::try_from(i).ok().and_then(|i| list.get(i).copied())
}

fn pick(list: Vec<NaiveDate>, pos: &[i64]) -> Vec<NaiveDate> {
    if pos.is_empty() {
        return list;
    }
    let mut out: Vec<NaiveDate> = pos.iter().filter_map(|p| nth(&list, *p)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn on_days(r: &Rule, all: impl Fn() -> Vec<NaiveDate>) -> Vec<NaiveDate> {
    let mut out = vec![];
    for (n, d) in &r.by_day {
        let hits: Vec<NaiveDate> = all().into_iter().filter(|x| weekday(*x) == *d).collect();
        if *n == 0 {
            out.extend(hits);
        } else {
            out.extend(nth(&hits, *n));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn in_month(r: &Rule, y: i32, m: u32, first: NaiveDate) -> Vec<NaiveDate> {
    let n = month_len(y, m);
    let date = |d: i64| u32::try_from(d).ok().and_then(|d| NaiveDate::from_ymd_opt(y, m, d));
    let wanted: Vec<i64> = r.by_month_day.iter().map(|x| if *x > 0 { *x } else { n + x + 1 }).collect();
    if !r.by_day.is_empty() {
        let mut out = on_days(r, || (1..=n).filter_map(date).collect());
        if !wanted.is_empty() {
            out.retain(|d| wanted.contains(&(d.day() as i64)));
        }
        return out;
    }
    let mut out: Vec<NaiveDate> = if wanted.is_empty() { vec![first.day() as i64] } else { wanted }.into_iter().filter_map(date).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The days of one period (a day, week, month or year) of the rule, `i` periods after the first.
fn period(r: &Rule, first: NaiveDate, i: i64) -> Option<Vec<NaiveDate>> {
    let k = i * r.interval;
    let month_ok = |d: NaiveDate| r.by_month.is_empty() || r.by_month.contains(&(d.month() as i64));
    Some(match r.freq.as_str() {
        "DAILY" => {
            let d = first.checked_add_signed(Duration::days(k))?;
            let n = month_len(d.year(), d.month());
            let ok = (r.by_day.is_empty() || r.by_day.iter().any(|x| x.1 == weekday(d)))
                && month_ok(d)
                && (r.by_month_day.is_empty() || r.by_month_day.iter().any(|x| (if *x > 0 { *x } else { n + x + 1 }) == d.day() as i64));
            if ok { vec![d] } else { vec![] }
        }
        "WEEKLY" => {
            let start = first.checked_add_signed(Duration::days(k * 7 - (weekday(first) - r.wkst + 7) % 7))?;
            let days: Vec<i64> = if r.by_day.is_empty() { vec![weekday(first)] } else { r.by_day.iter().map(|x| x.1).collect() };
            pick((0..7).filter_map(|j| start.checked_add_signed(Duration::days(j))).filter(|d| days.contains(&weekday(*d)) && month_ok(*d)).collect(), &r.by_set_pos)
        }
        "MONTHLY" => {
            let at = first.month0() as i64 + k;
            let (y, m) = (first.year() + at.div_euclid(12) as i32, at.rem_euclid(12) as u32 + 1);
            if r.by_month.is_empty() || r.by_month.contains(&(m as i64)) { pick(in_month(r, y, m, first), &r.by_set_pos) } else { vec![] }
        }
        "YEARLY" => {
            let y = first.year() + k as i32;
            if !r.by_day.is_empty() && r.by_month.is_empty() && r.by_month_day.is_empty() {
                // "the 20th Monday of the year"
                let jan = NaiveDate::from_ymd_opt(y, 1, 1)?;
                pick(on_days(r, || jan.iter_days().take_while(|d| d.year() == y).collect()), &r.by_set_pos)
            } else {
                let mut months: Vec<u32> = if !r.by_month.is_empty() {
                    r.by_month.iter().filter_map(|m| u32::try_from(*m).ok()).collect()
                } else if !r.by_month_day.is_empty() {
                    (1..=12).collect()
                } else {
                    vec![first.month()]
                };
                months.sort_unstable();
                pick(months.into_iter().flat_map(|m| in_month(r, y, m, first)).collect(), &r.by_set_pos)
            }
        }
        _ => return None,
    })
}

/// Every day from `first` on that the rule gives, until `last`.
fn rule_days(r: &Rule, first: NaiveDate, last: NaiveDate) -> Vec<NaiveDate> {
    let mut out = vec![];
    let mut empty = 0i64;
    for i in 0..40_000 {
        let Some(list) = period(r, first, i) else { return out };
        for d in &list {
            if *d < first {
                continue;
            }
            if *d > last {
                return out;
            }
            out.push(*d);
            if r.count > 0 && out.len() >= r.count {
                return out;
            }
        }
        // a rule that never hits (30 February) ends the search
        empty = if list.is_empty() { empty + 1 } else { 0 };
        let step = match r.freq.as_str() { "DAILY" => 1, "MONTHLY" => 28, "YEARLY" => 365, _ => 0 };
        if empty > 1500 || (list.is_empty() && step > 0 && first + Duration::days(empty * r.interval * step) > last) {
            return out;
        }
    }
    out
}

// ---------------------------------------------------------------- clock times

/// The zone of an event; none is this computer's own, whose clock the system knows best
/// (a country can change its hours after this version of Tamurt was built).
fn zone_of(d: &Value) -> Option<chrono_tz::Tz> {
    if d["allDay"].as_bool() == Some(true) {
        return None;
    }
    d["zone"].as_str().filter(|z| *z != crate::calsync::local_zone()).and_then(|z| z.parse().ok())
}

fn wall(ms: i64, z: Option<chrono_tz::Tz>) -> NaiveDateTime {
    let t = DateTime::<Utc>::from_timestamp_millis(ms).unwrap_or_default();
    match z {
        Some(z) => t.with_timezone(&z).naive_local(),
        None => t.with_timezone(&Local).naive_local(),
    }
}

/// The moment when the zone's clocks show `w`. An hour the clocks skip in spring counts as the next one.
fn moment(w: NaiveDateTime, z: Option<chrono_tz::Tz>) -> i64 {
    fn at<T: TimeZone>(z: &T, w: NaiveDateTime) -> Option<i64> {
        match z.from_local_datetime(&w) {
            LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Some(t.timestamp_millis()),
            LocalResult::None => None,
        }
    }
    let get = |w| match z {
        Some(z) => at(&z, w),
        None => at(&Local, w),
    };
    get(w).or_else(|| get(w - Duration::hours(1)).map(|t| t + 60 * MIN)).unwrap_or_else(|| w.and_utc().timestamp_millis())
}

/// When an event starts between `from` and `to`, without the days taken out of a series.
pub fn starts(d: &Value, from: i64, to: i64) -> Vec<i64> {
    let start = d["start"].as_i64().unwrap_or(0);
    let Some(r) = rule_of(d) else {
        return if start >= from && start < to { vec![start] } else { vec![] };
    };
    let z = zone_of(d);
    let w = wall(start, z);
    let (first, time) = (w.date(), w.time());
    let until = d["repeatUntil"].as_i64().filter(|u| *u > 0).unwrap_or(i64::MAX);
    let last = wall(until.min(to), z).date() + Duration::days(2);
    // a rule that has run for years starts its search nearer (not when days are counted)
    let mut base = first;
    if r.count == 0 && from - start > 800 * DAY {
        let days = (wall(from, z).date() - first).num_days() - 370;
        let step = match r.freq.as_str() { "DAILY" => r.interval, "WEEKLY" => r.interval * 7, _ => 0 };
        if step > 0 {
            base = first + Duration::days(days.div_euclid(step) * step);
        }
    }
    let skip: HashSet<i64> = d["skip"].as_array().map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
    let mut out = vec![];
    for day in rule_days(&r, base, last) {
        let t = moment(day.and_time(time), z);
        if t > until || t >= to {
            break;
        }
        if t >= from && !skip.contains(&t) {
            out.push(t);
        }
    }
    out
}

// ---------------------------------------------------------------- what is due

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Due {
    pub key: String,
    pub title: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub location: String,
    /// the page of an online meeting, when the event has one
    pub join: String,
    /// the sent email nobody has answered (waiting.rs), and its folder; 0 for an event
    pub mail: i64,
    pub folder_id: i64,
    /// when it asked for attention (the reminder's time, or the end of a snooze)
    #[serde(skip)]
    pub at: i64,
    /// the note that rings (notes.rs)
    pub note: String,
    /// "event", "mail" for a sent email that waits for an answer, "note", or "morning" for the overview of the day
    pub kind: &'static str,
}

const MEETINGS: [&str; 10] = ["zoom.us", "zoom.com", "meet.google.com", "teams.microsoft.com", "teams.live.com", "webex.com", "whereby.com", "meet.jit.si", "gotomeeting.com", "bigbluebutton.org"];

/// The link of an online meeting in an event's place or description. Only the pages of
/// known meeting services count, and only over https.
pub fn join_link(texts: &[&str]) -> Option<String> {
    for t in texts {
        let mut rest = *t;
        while let Some(i) = rest.find("https://") {
            let url: String = rest[i..].chars().take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '<' | '>' | '\\' | ')')).collect();
            rest = &rest[i + 8..];
            let clean = url.trim_end_matches(['.', ',', ';']).replace("&amp;", "&");
            let (host, path) = clean[8..].split_once('/').unwrap_or((&clean[8..], ""));
            let host = host.to_lowercase();
            if !path.is_empty() && !host.contains('@') && MEETINGS.iter().any(|m| host == *m || host.ends_with(&format!(".{m}"))) {
                return Some(clean);
            }
        }
    }
    None
}

fn state(c: &Connection) -> Value {
    db::get_setting(c, STATE).filter(|v| v.is_object()).unwrap_or(Value::Null)
}

fn key_of(start: i64, title: &str) -> String {
    format!("{start}|{}", title.trim().to_lowercase())
}

/// Every reminder with a time up to `to` whose event isn't over: (when, the event).
fn upcoming(c: &Connection, now: i64, to: i64) -> R<Vec<Due>> {
    let events = db::records(c, "event")?;
    // days that were changed stand as events of their own
    let mut moved: HashMap<i64, HashSet<i64>> = HashMap::new();
    for e in &events {
        if let (Some(m), Some(o)) = (e.data["partOf"].as_i64(), e.data["origStart"].as_i64()) {
            moved.entry(m).or_default().insert(o);
        }
    }
    // the same event in two calendars rings once
    let mut out: BTreeMap<String, Due> = BTreeMap::new();
    for e in &events {
        let d = &e.data;
        let Some(before) = d["reminder"].as_i64() else { continue };
        if d["status"].as_str() == Some("cancelled") {
            continue;
        }
        let start = d["start"].as_i64().unwrap_or(0);
        let len = (d["end"].as_i64().unwrap_or(start) - start).max(0);
        for s in starts(d, now - len - 10 * MIN, to + before * MIN + 1) {
            if moved.get(&e.id).is_some_and(|m| m.contains(&s)) {
                continue;
            }
            let title = d["title"].as_str().unwrap_or("").trim().to_string();
            let (place, text) = (d["location"].as_str().unwrap_or(""), d["description"].as_str().unwrap_or(""));
            let due = Due {
                key: key_of(s, &title),
                title: if title.is_empty() { "Event".into() } else { title },
                start: s,
                end: s + len,
                all_day: d["allDay"].as_bool().unwrap_or(false),
                location: place.to_string(),
                join: join_link(&[d["join"].as_str().unwrap_or(""), place, text, d["url"].as_str().unwrap_or("")]).unwrap_or_default(),
                mail: 0,
                folder_id: 0,
                note: String::new(),
                at: s - before * MIN,
                kind: "event",
            };
            match out.get(&due.key) {
                Some(have) if have.at <= due.at => {}
                _ => { out.insert(due.key.clone(), due); }
            }
        }
    }
    let mut v: Vec<Due> = out.into_values().collect();
    v.sort_by_key(|d| (d.at, d.start));
    Ok(v)
}

fn on(c: &Connection) -> bool {
    db::setting_bool(c, "cal.alarmPopups", true)
}

fn sound(c: &Connection) -> bool {
    db::setting_bool(c, "cal.reminderSound", true)
}

const MORNING: &str = "morning";

/// When the overview of the day comes next ("today.brief": "08:00", empty = off); one counts
/// until three hours after its time. "today.briefWork" leaves Saturday and Sunday out.
fn mornings(c: &Connection, now: i64) -> Vec<i64> {
    let at = db::get_setting(c, "today.brief");
    let Some(t) = at.as_ref().and_then(|v| v.as_str()).and_then(|s| chrono::NaiveTime::parse_from_str(s, "%H:%M").ok()) else { return vec![] };
    let work = db::setting_bool(c, "today.briefWork", false);
    let today = wall(now, None).date();
    (0..5)
        .map(|n| today + Duration::days(n))
        .filter(|d| !work || d.weekday().number_from_monday() < 6)
        .filter_map(|d| match Local.from_local_datetime(&d.and_time(t)) {
            LocalResult::Single(x) | LocalResult::Ambiguous(x, _) => Some(x.timestamp_millis()),
            LocalResult::None => None,
        })
        .filter(|x| now - x < 3 * 60 * MIN)
        .take(2)
        .collect()
}

/// "Thursday, 7 January" and "2 events, the first at 10:30: Seminar. 3 tasks. 4 unread emails."
fn morning_text(c: &Connection, now: i64) -> R<(String, String)> {
    let day = wall(now, None);
    let title = day.format("%A, %-d %B").to_string();
    let start = day.date().and_hms_opt(0, 0, 0).and_then(|d| Local.from_local_datetime(&d).earliest()).map_or(now, |d| d.timestamp_millis());
    let v = crate::widgets::day(c, now, start)?;
    if v["locked"] == true {
        return Ok((title, "Open Tamurt to see your day.".into()));
    }
    let n = |k: &str, one: &str, more: &str| match v[k].as_i64().unwrap_or(0) {
        0 => None,
        1 => Some(format!("1 {one}")),
        x => Some(format!("{x} {more}")),
    };
    let events: Vec<&Value> = v["events"].as_array().map(|e| e.iter().filter(|e| e["at"].as_i64().unwrap_or(0) < start + DAY).collect()).unwrap_or_default();
    let mut out = vec![];
    let timed = events.iter().find(|e| e["allDay"] != true);
    if let Some(e) = timed.or(events.first()) {
        let what = e["title"].as_str().unwrap_or("Event");
        let when = if e["allDay"] == true { "all day".into() } else { format!("{}{}", if events.len() > 1 { "the first at " } else { "at " }, wall(e["at"].as_i64().unwrap_or(0), None).format("%H:%M")) };
        out.push(format!("{} {}, {when}: {what}", events.len(), if events.len() == 1 { "event" } else { "events" }));
    }
    out.extend(n("tasks", "task", "tasks"));
    let late = crate::waiting::list(c)?.iter().filter(|w| w.due < start + DAY).count();
    if late > 0 {
        out.push(format!("{late} {} no reply yet", if late == 1 { "email has" } else { "emails have" }));
    }
    if out.is_empty() {
        out.push("Nothing planned today".into());
    }
    out.extend(n("unread", "unread email", "unread emails"));
    Ok((title, out.join(". ") + "."))
}

/// Reminders to show now, and when the next one comes (looking eight days ahead).
pub fn due(c: &Connection, now: i64) -> R<(Vec<Due>, Option<i64>)> {
    let (mut list, mut next): (Vec<Due>, Option<i64>) = (vec![], None);
    // sent emails without an answer: they stay due until they are dismissed, however late it is
    for w in crate::waiting::list(c)? {
        if w.due > now {
            next = Some(next.map_or(w.due, |n| n.min(w.due)));
            continue;
        }
        let title = if w.to.is_empty() { "No reply yet".to_string() } else { format!("No reply from {}", w.to) };
        list.push(Due { key: w.key, title, start: w.sent, end: w.sent, all_day: false, location: w.subject, join: String::new(), mail: w.mail, folder_id: w.folder_id, note: String::new(), at: w.due, kind: "mail" });
    }
    for n in crate::notes::rings(c)? {
        if n.at > now {
            next = Some(next.map_or(n.at, |x| x.min(n.at)));
        } else {
            list.push(Due { key: n.key, title: n.title, start: n.at, end: n.at, all_day: false, location: n.text, join: String::new(), mail: 0, folder_id: 0, note: n.sid, at: n.at, kind: "note" });
        }
    }
    for at in mornings(c, now) {
        let key = key_of(at, MORNING);
        let at = match state(c)["until"][&key].as_i64() {
            Some(u) if u < 0 => 0,
            Some(u) => u,
            None => at,
        };
        if at > now {
            next = Some(next.map_or(at, |n| n.min(at)));
        } else if at > 0 && now - at < 3 * 60 * MIN {
            let (title, text) = morning_text(c, now)?;
            list.push(Due { key, title, start: at, end: at, all_day: false, location: text, join: String::new(), mail: 0, folder_id: 0, note: String::new(), at, kind: "morning" });
        }
    }
    if !on(c) {
        return Ok((list, next));
    }
    let mut st = state(c);
    if st["since"].as_i64().is_none() {
        // the first time: nothing from before rings all at once
        st = json!({ "since": now, "until": {}, "told": {} });
        db::set_setting(c, STATE, &st)?;
    }
    let since = st["since"].as_i64().unwrap_or(0) - 10 * MIN;
    for mut d in upcoming(c, now, now + 8 * DAY)? {
        match st["until"][&d.key].as_i64() {
            Some(u) if u < 0 => continue,
            Some(u) => d.at = u,
            None if d.at < since => continue,
            None => {}
        }
        if d.at > now {
            next = Some(next.map_or(d.at, |n| n.min(d.at)));
        } else if d.end > now - 10 * MIN {
            list.push(d);
        }
    }
    Ok((list, next))
}

/// Dismisses reminders (`until` below 0) or brings them back at a later time.
pub fn set(c: &Connection, keys: &[String], until: i64, now: i64) -> R<()> {
    let mut rest = vec![];
    for k in keys {
        if !crate::waiting::answer(c, k, until)? && !crate::notes::answer(c, k, until, now)? {
            rest.push(k.clone());
        }
    }
    let keys = &rest[..];
    let mut st = state(c);
    if !st.is_object() {
        st = json!({ "since": now });
    }
    for part in ["until", "told"] {
        let mut m = st[part].as_object().cloned().unwrap_or_default();
        // events of a month ago need no memory
        m.retain(|k, _| k.split('|').next().and_then(|s| s.parse::<i64>().ok()).is_some_and(|s| s > now - 31 * DAY));
        if part == "until" {
            keys.iter().for_each(|k| { m.insert(k.clone(), json!(until)); });
        }
        st[part] = Value::Object(m);
    }
    db::set_setting(c, STATE, &st)
}

/// Due reminders that weren't announced yet, marked as announced; and when the next one comes.
pub fn fresh(c: &Connection, now: i64) -> R<(Vec<Due>, Option<i64>)> {
    let (list, next) = due(c, now)?;
    let mut st = state(c);
    let new: Vec<Due> = list.into_iter().filter(|d| st["told"][&d.key].as_i64() != Some(d.at)).collect();
    if !new.is_empty() {
        if !st["told"].is_object() {
            st["told"] = json!({});
        }
        for d in &new {
            st["told"][&d.key] = json!(d.at);
        }
        db::set_setting(c, STATE, &st)?;
    }
    Ok((new, next))
}

/// "13:00 – 14:00, Zoom", with the day when it isn't today.
pub fn line(d: &Due, now: i64) -> String {
    if d.kind == "mail" {
        let subject = if d.location.trim().is_empty() { "(no subject)" } else { d.location.trim() };
        return format!("{subject}, sent {}", wall(d.start, None).format("%a %-d %b"));
    }
    if d.kind == MORNING {
        return d.location.clone();
    }
    if d.kind == "note" {
        return if d.location.trim().is_empty() { "A note you wanted to be reminded of".into() } else { d.location.clone() };
    }
    let (s, e, n) = (wall(d.start, None), wall(d.end, None), wall(now, None));
    let day = match (s.date() - n.date()).num_days() {
        0 => String::new(),
        1 => "Tomorrow, ".into(),
        _ => format!("{}, ", s.format("%a %-d %b")),
    };
    let time = if d.all_day {
        if day.is_empty() { "Today, all day".into() } else { format!("{day}all day") }
    } else if s.date() == e.date() && e > s {
        format!("{day}{} – {}", s.format("%H:%M"), e.format("%H:%M"))
    } else {
        format!("{day}{}", s.format("%H:%M"))
    };
    if d.location.trim().is_empty() || d.location.starts_with("https://") { time } else { format!("{time}, {}", d.location.trim()) }
}

// ---------------------------------------------------------------- telling the person

/// The buttons of a reminder's notification: (long text, short text for a phone, what it does).
#[cfg_attr(not(any(windows, target_os = "android")), allow(dead_code))]
pub fn buttons(d: &Due) -> Vec<(&'static str, &'static str, &'static str)> {
    let mut v = vec![];
    if d.kind == "note" {
        v.extend([("Remind me in an hour", "In an hour", "snooze-60"), ("Remind me tomorrow", "Tomorrow", "tomorrow")]);
    } else if d.kind == MORNING {
        v.push(("Remind me in an hour", "In an hour", "snooze-60"));
    } else if d.kind == "mail" {
        if d.mail > 0 {
            v.push(("Follow up", "Follow up", "reply"));
        }
        v.extend([("Remind me tomorrow", "Tomorrow", "tomorrow"), ("Remind me next week", "Next week", "week")]);
    } else if d.join.is_empty() {
        v.extend([("Snooze for 1 minute", "Snooze 1 min", "snooze-1"), ("Snooze for 5 minutes", "5 min", "snooze-5"), ("Snooze for 15 minutes", "15 min", "snooze-15")]);
    } else {
        v.extend([("Join", "Join", "join"), ("Snooze for 5 minutes", "Snooze 5 min", "snooze-5"), ("Snooze for 15 minutes", "15 min", "snooze-15")]);
    }
    v
}

static LOOK_AT: AtomicI64 = AtomicI64::new(0);

/// A reminder changed: look again at once.
pub fn look_now() {
    LOOK_AT.store(0, Ordering::Relaxed);
}

/// Looks for reminders that came due; the scheduler calls it every few seconds.
pub fn tick(app: &tauri::AppHandle, c: &Connection) {
    use tauri::Emitter;
    let now = db::now_ms();
    // the calendar is read once a minute, and at the moment a reminder comes due
    let planned = LOOK_AT.load(Ordering::Relaxed);
    if now < planned && planned - now <= MIN {
        return;
    }
    let Ok((new, next)) = fresh(c, now) else { return };
    LOOK_AT.store(next.unwrap_or(i64::MAX).min(now + MIN), Ordering::Relaxed);
    #[cfg(target_os = "android")]
    let _ = crate::android::alarm_at(next.unwrap_or(0));
    let answered = crate::waiting::gone();
    if !answered.is_empty() {
        take_away(app, &answered);
        let _ = app.emit("reminders", 0);
    }
    if new.is_empty() {
        return;
    }
    let _ = app.emit("reminders", new.len());
    if crate::tray::blocked(app) {
        // the system hides Tamurt's notifications: the window is the only place left to say so
        let _ = app.emit("notifications-blocked", new.iter().map(|d| d.title.as_str()).collect::<Vec<_>>().join(", "));
    }
    crate::tray::remind(app, &new, now, sound(c));
}

/// Android's alarm or background check, often with Tamurt closed: announces what is due and
/// sets the next alarm.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn once(path: &std::path::Path) -> R<()> {
    let c = db::open(path)?;
    let now = db::now_ms();
    let (new, next) = fresh(&c, now)?;
    #[cfg(target_os = "android")]
    {
        for k in crate::waiting::gone() {
            let _ = crate::android::remind_done(&k);
        }
        for d in &new {
            crate::android::remind(d, &line(d, now), sound(&c))?;
        }
        crate::android::alarm_at(next.unwrap_or(0))?;
    }
    let _ = (new, next);
    Ok(())
}

#[cfg_attr(not(any(windows, target_os = "android")), allow(dead_code))]
/// A reminder's button (see `buttons`), or "dismiss". The open window follows.
pub fn act(c: &Connection, app: Option<&tauri::AppHandle>, key: &str, what: &str) -> R<()> {
    let now = db::now_ms();
    let until = match what {
        "tomorrow" => crate::waiting::morning(now, 1),
        "week" => crate::waiting::morning(now, 7),
        _ => what.strip_prefix("snooze-").and_then(|m| m.parse::<i64>().ok()).map_or(-1, |m| now + m * MIN),
    };
    set(c, &[key.to_string()], until, now)?;
    look_now();
    if let Some(a) = app {
        use tauri::Emitter;
        let _ = a.emit("reminders", 0);
    }
    Ok(())
}

#[tauri::command]
pub fn reminders_due(state: tauri::State<crate::commands::AppState>) -> R<Vec<Due>> {
    Ok(due(&*state.db.lock().map_err(db::err)?, db::now_ms())?.0)
}

/// Settings > "Show a test notification".
#[tauri::command]
pub fn notification_test(app: tauri::AppHandle, state: tauri::State<crate::commands::AppState>) -> R<()> {
    if crate::tray::blocked(&app) {
        return Err("blocked".into());
    }
    let loud = sound(&*state.db.lock().map_err(db::err)?);
    let now = db::now_ms();
    let d = Due { key: "0|test".into(), title: "Test reminder".into(), start: now, end: now + 45 * MIN, all_day: false, location: String::new(), join: String::new(), mail: 0, folder_id: 0, note: String::new(), at: now, kind: "event" };
    crate::tray::remind(&app, &[d], now, loud);
    Ok(())
}

/// Opens the page of the system's settings where Tamurt's notifications are switched on.
#[tauri::command]
pub fn open_notification_settings() -> R<()> {
    #[cfg(target_os = "android")]
    return crate::android::open_settings("notifications");
    #[cfg(windows)]
    return crate::mailto::open_settings_page("ms-settings:notifications").map_err(|_| "Windows Settings did not open. Open it yourself: System > Notifications > Tamurt.".into());
    #[cfg(not(any(windows, target_os = "android")))]
    Ok(())
}

/// Takes the notifications of these reminders away.
pub fn take_away(app: &tauri::AppHandle, keys: &[String]) {
    #[cfg(target_os = "android")]
    for k in keys {
        let _ = crate::android::remind_done(k);
    }
    #[cfg(windows)]
    for k in keys {
        crate::notify::windows_reminder_done(app, k);
    }
    let _ = (app, keys);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(s: &str) -> i64 {
        moment(NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap(), None)
    }

    fn add(c: &Connection, data: Value) -> i64 {
        db::save_record(c, &db::Record { id: 0, kind: "event".into(), parent_id: 1, data }).unwrap()
    }

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c
    }

    /// The same days as the interface works out (made by ui-tests/unit/recur_days.mjs).
    #[test]
    fn repeats_like_the_interface() {
        let cases: Vec<Value> = serde_json::from_str(include_str!("../tests/recur.json")).unwrap();
        assert!(cases.len() > 40);
        for x in &cases {
            let got = starts(&x["event"], x["from"].as_i64().unwrap(), x["to"].as_i64().unwrap());
            let want: Vec<i64> = x["starts"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
            assert_eq!(got, want, "{}", x["event"]);
        }
    }

    #[test]
    fn the_morning_overview() {
        let c = db();
        let set = |k: &str, v: Value| db::set_setting(&c, k, &v).unwrap();
        set("cal.alarmPopups", json!(false));
        // a Friday
        let (six, eight) = (ms("2027-01-08 06:00"), ms("2027-01-08 08:00"));
        assert_eq!(due(&c, eight).unwrap().0.len(), 0, "off until it is wanted");
        set("today.brief", json!("08:00"));
        set("today.briefWork", json!(true));
        add(&c, json!({ "title": "Seminar", "start": ms("2027-01-08 10:30"), "end": ms("2027-01-08 11:30"), "location": "Room 204" }));
        for h in ["13:00", "14:00", "15:00", "16:00"] {
            add(&c, json!({ "title": "Call", "start": ms(&format!("2027-01-08 {h}")), "end": ms(&format!("2027-01-08 {h}")) + 30 * MIN }));
        }
        add(&c, json!({ "title": "Tomorrow's", "start": ms("2027-01-09 09:00"), "end": ms("2027-01-09 10:00") }));
        db::save_record(&c, &db::Record { id: 0, kind: "task".into(), parent_id: 1, data: json!({ "title": "Rent", "due": ms("2027-01-08 17:00"), "completed": false }) }).unwrap();
        assert_eq!(fresh(&c, six).unwrap().1, Some(eight));
        let (new, next) = fresh(&c, eight).unwrap();
        assert_eq!((new.len(), new[0].title.as_str(), new[0].kind), (1, "Friday, 8 January", "morning"));
        assert_eq!(line(&new[0], eight), "5 events, the first at 10:30: Seminar. 1 task.");
        assert_eq!(next, Some(ms("2027-01-11 08:00")), "the weekend stays quiet");
        assert!(fresh(&c, eight + MIN).unwrap().0.is_empty(), "told once");
        self::set(&c, &[new[0].key.clone()], eight + 60 * MIN, eight + MIN).unwrap();
        assert_eq!(due(&c, eight + 2 * MIN).unwrap().1, Some(eight + 60 * MIN));
        let (again, _) = fresh(&c, eight + 60 * MIN).unwrap();
        self::set(&c, &[again[0].key.clone()], -1, eight + 61 * MIN).unwrap();
        assert!(due(&c, eight + 62 * MIN).unwrap().0.is_empty());
        assert!(due(&c, ms("2027-01-11 12:00")).unwrap().0.is_empty(), "a computer switched on at noon says nothing");
        assert_eq!(due(&c, ms("2027-01-11 09:00")).unwrap().0[0].location, "1 task.");
    }

    #[test]
    fn a_reminder_rings_once_and_stays_dismissed_after_a_sync() {
        let c = db();
        let t = ms("2026-12-24 13:00");
        let ev = json!({ "title": "DEMI", "start": t, "end": t + 60 * MIN, "repeat": "weekly", "reminder": 15, "location": "Zoom", "description": "https://ucph.zoom.us/j/662?pwd=a&amp;x=1" });
        due(&c, t - 3 * DAY).unwrap();
        let id = add(&c, ev.clone());
        add(&c, ev.clone()); // the same event in a second calendar
        let (list, next) = due(&c, t - 20 * MIN).unwrap();
        assert!(list.is_empty(), "too early");
        assert_eq!(next, Some(t - 15 * MIN));
        let (new, _) = fresh(&c, t - 15 * MIN).unwrap();
        assert_eq!(new.len(), 1);
        assert_eq!(new[0].join, "https://ucph.zoom.us/j/662?pwd=a&x=1");
        assert_eq!(line(&new[0], t - 15 * MIN), "13:00 – 14:00, Zoom");
        assert!(fresh(&c, t - 14 * MIN).unwrap().0.is_empty(), "announced once");
        assert_eq!(due(&c, t - 14 * MIN).unwrap().0.len(), 1, "but still open");
        // snoozed for ten minutes, then it rings again
        set(&c, &[new[0].key.clone()], t - 4 * MIN, t - 14 * MIN).unwrap();
        assert!(due(&c, t - 5 * MIN).unwrap().0.is_empty());
        assert_eq!(fresh(&c, t - 4 * MIN).unwrap().0.len(), 1);
        set(&c, &[new[0].key.clone()], -1, t).unwrap();
        // the sync replaces the record: it was dismissed, so it stays away
        c.execute("DELETE FROM records WHERE id=?1", [id]).unwrap();
        add(&c, ev);
        let (list, next) = due(&c, t + MIN).unwrap();
        assert!(list.is_empty());
        assert_eq!(next, Some(t + 7 * DAY - 15 * MIN), "next week's");
    }

    #[test]
    fn moved_cancelled_and_old_events_do_not_ring() {
        let c = db();
        let t = ms("2026-12-24 09:00");
        due(&c, t - DAY).unwrap();
        let id = add(&c, json!({ "title": "Lab", "start": t - 7 * DAY, "end": t - 7 * DAY + 60 * MIN, "repeat": "weekly", "reminder": 0 }));
        add(&c, json!({ "title": "Lab", "start": t + 120 * MIN, "end": t + 180 * MIN, "repeat": "none", "reminder": 0, "partOf": id, "origStart": t }));
        add(&c, json!({ "title": "Off", "start": t, "end": t + 60 * MIN, "repeat": "none", "reminder": 0, "status": "cancelled" }));
        add(&c, json!({ "title": "Quiet", "start": t, "end": t + 60 * MIN, "repeat": "none", "reminder": null }));
        assert!(due(&c, t).unwrap().0.is_empty());
        assert_eq!(due(&c, t + 120 * MIN).unwrap().0.len(), 1, "the changed day rings at its new time");
        db::set_setting(&c, "cal.alarmPopups", &json!(false)).unwrap();
        assert_eq!(due(&c, t + 120 * MIN).unwrap(), (vec![], None));
    }

    #[test]
    fn only_meeting_pages_get_a_join_button() {
        assert_eq!(join_link(&["Room 2", "<a href=\"https://meet.google.com/abc-defg-hij\">Join</a>"]).as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        assert_eq!(join_link(&["See https://example.com/a and https://teams.microsoft.com/l/meetup-join/19%3a."]).as_deref(), Some("https://teams.microsoft.com/l/meetup-join/19%3a"));
        for bad in ["https://zoom.us.example.com/j/1", "https://zoom.us@example.com/j/1", "http://zoom.us/j/1", "https://zoom.us", "no link"] {
            assert_eq!(join_link(&[bad]), None, "{bad}");
        }
    }
}
