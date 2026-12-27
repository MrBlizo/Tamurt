//! iCalendar files (RFC 5545), read into Tamurt's events and tasks and written back.
//!
//! Calendar servers hand out one small file per event: the event itself and any days of it
//! that were changed. Tamurt understands the usual fields. Everything else in the file (rooms,
//! video calls, other programs' notes) is kept as it came when a changed event goes back.

use crate::calsync::{local_date, local_midnight, local_zone};
use crate::invite::{address, fold, plain, prop, status_of, unfold, when, zone, Prop};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Offset, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use serde_json::{json, Value};

const DAY_MS: i64 = 86_400_000;
const DAYS: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];

/// A part of a file between BEGIN and END: its own lines and the parts inside it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Comp {
    pub name: String,
    pub lines: Vec<String>,
    pub kids: Vec<Comp>,
}

impl Comp {
    pub fn new(name: &str) -> Self {
        Comp { name: name.into(), ..Default::default() }
    }

    pub fn get(&self, name: &str) -> Option<Prop<'_>> {
        self.lines.iter().filter_map(|l| prop(l)).find(|p| p.name == name)
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = Prop<'a>> + 'a {
        self.lines.iter().filter_map(|l| prop(l)).filter(move |p| p.name == name)
    }

    pub fn text(&self, name: &str) -> String {
        self.get(name).map(|p| plain(p.value)).unwrap_or_default()
    }

    /// Replaces every line of this name with `line`; None takes them away.
    pub fn set(&mut self, name: &str, line: Option<String>) {
        let at = self.lines.iter().position(|l| prop(l).is_some_and(|p| p.name == name));
        self.lines.retain(|l| prop(l).is_none_or(|p| p.name != name));
        if let Some(l) = line {
            let at = at.unwrap_or(self.lines.len()).min(self.lines.len());
            self.lines.insert(at, l);
        }
    }

    pub fn write(&self, out: &mut String) {
        if !self.name.is_empty() {
            fold(&format!("BEGIN:{}", self.name), out);
        }
        self.lines.iter().for_each(|l| fold(l, out));
        self.kids.iter().for_each(|k| k.write(out));
        if !self.name.is_empty() {
            fold(&format!("END:{}", self.name), out);
        }
    }
}

/// Reads a file into its parts. Lines outside every BEGIN are left out, and an END without a
/// BEGIN changes nothing, so a damaged file still gives what can be read.
pub fn parse(text: &str) -> Comp {
    let mut stack = vec![Comp::default()];
    for l in unfold(text) {
        let l = l.trim_end();
        let word = |w: &str| l.get(..w.len()).filter(|h| h.eq_ignore_ascii_case(w)).map(|_| l[w.len()..].trim().to_ascii_uppercase());
        if let Some(n) = word("BEGIN:") {
            if stack.len() < 40 {
                stack.push(Comp::new(&n));
            }
        } else if word("END:").is_some() {
            if stack.len() > 1 {
                let c = stack.pop().unwrap_or_default();
                if let Some(up) = stack.last_mut() {
                    up.kids.push(c);
                }
            }
        } else if stack.len() > 1 && !l.is_empty() {
            if let Some(c) = stack.last_mut() {
                c.lines.push(l.to_string());
            }
        }
    }
    while stack.len() > 1 {
        let c = stack.pop().unwrap_or_default();
        if let Some(up) = stack.last_mut() {
            up.kids.push(c);
        }
    }
    stack.pop().unwrap_or_default()
}

/// Text as the format wants it: commas, semicolons and line breaks escaped.
pub fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace(['\n', '\r'], "\\n")
}

// ---------------------------------------------------------------- repeating

/// The value of one part of a rule ("INTERVAL" of "FREQ=WEEKLY;INTERVAL=2").
pub fn rule_part(rule: &str, key: &str) -> Option<String> {
    rule.split(';').filter_map(|p| p.split_once('=')).find(|(n, _)| n.trim().eq_ignore_ascii_case(key)).map(|(_, v)| v.trim().to_ascii_uppercase())
}

/// A rule in Tamurt's terms: (repeat, rrule, repeatUntil). The simple kinds have names; the rest
/// is "custom" and keeps its rule, without the end date, which Tamurt has separately.
pub fn read_rule(rule: &str, start: i64) -> (String, String, Option<i64>) {
    let until = rule_part(rule, "UNTIL").and_then(|u| {
        if u.len() > 8 && u.ends_with('Z') {
            NaiveDateTime::parse_from_str(&u, "%Y%m%dT%H%M%SZ").ok().map(|t| t.and_utc().timestamp_millis())
        } else {
            NaiveDate::parse_from_str(u.get(..8)?, "%Y%m%d").ok().map(|d| local_midnight(d) + DAY_MS - 1)
        }
    });
    let first = local_date(start);
    let freq = rule_part(rule, "FREQ").unwrap_or_default();
    let mut days: Vec<String> = rule_part(rule, "BYDAY").map(|d| d.split(',').map(str::to_string).collect()).unwrap_or_default();
    days.sort_unstable();
    let only = |keys: &[&str]| rule.split(';').filter_map(|p| p.split_once('=')).all(|(k, v)| {
        let k = k.trim().to_ascii_uppercase();
        k == "FREQ" || k == "UNTIL" || k == "WKST" || (k == "INTERVAL" && v.trim() == "1") || keys.contains(&k.as_str())
    });
    let today = DAYS[first.weekday().num_days_from_sunday() as usize];
    let same = |key: &str, n: u32| rule_part(rule, key).is_none_or(|v| v == n.to_string());
    let simple = match freq.as_str() {
        "DAILY" if only(&[]) => "daily",
        "WEEKLY" | "DAILY" if only(&["BYDAY"]) && days == ["FR", "MO", "TH", "TU", "WE"] => "weekdays",
        "WEEKLY" if only(&["BYDAY"]) && (days.is_empty() || days == [today]) => "weekly",
        "MONTHLY" if only(&["BYMONTHDAY"]) && same("BYMONTHDAY", first.day()) => "monthly",
        "YEARLY" if only(&["BYMONTHDAY", "BYMONTH"]) && same("BYMONTHDAY", first.day()) && same("BYMONTH", first.month()) => "yearly",
        "" => "none",
        _ => "custom",
    };
    let kept = if simple == "custom" {
        rule.split(';').filter(|p| !p.trim().to_ascii_uppercase().starts_with("UNTIL=") && !p.trim().is_empty()).collect::<Vec<_>>().join(";")
    } else {
        String::new()
    };
    (simple.into(), kept, until)
}

/// The rule of an event of Tamurt's, without "RRULE:"; None when it doesn't repeat.
pub fn rule_of(d: &Value) -> Option<String> {
    let base = match d["repeat"].as_str()? {
        "daily" => "FREQ=DAILY".to_string(),
        "weekdays" => "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".into(),
        "weekly" => "FREQ=WEEKLY".into(),
        "monthly" => "FREQ=MONTHLY".into(),
        "yearly" => "FREQ=YEARLY".into(),
        "custom" => d["rrule"].as_str().filter(|r| rule_part(r, "FREQ").is_some())?.to_string(),
        _ => return None,
    };
    let until = d["repeatUntil"].as_i64().map(|u| {
        if d["allDay"].as_bool() == Some(true) {
            format!(";UNTIL={}", local_date(u).format("%Y%m%d"))
        } else {
            format!(";UNTIL={}", Utc.timestamp_millis_opt(u).single().unwrap_or_default().format("%Y%m%dT%H%M%SZ"))
        }
    });
    // a rule has either an end date or a number of times
    let base = if until.is_some() { base.split(';').filter(|p| !p.to_ascii_uppercase().starts_with("COUNT=")).collect::<Vec<_>>().join(";") } else { base };
    Some(base + &until.unwrap_or_default())
}

// ---------------------------------------------------------------- reading

/// One event, one changed day of a repeating event, or one task.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub uid: String,
    /// for a changed day: when that day was planned at first
    pub orig: Option<i64>,
    pub task: bool,
    pub data: Value,
}

fn trigger_minutes(c: &Comp, start: i64) -> Option<i64> {
    c.kids
        .iter()
        .filter(|a| a.name == "VALARM")
        .filter_map(|a| {
            let p = a.get("TRIGGER")?;
            if p.param("RELATED").eq_ignore_ascii_case("END") {
                return None;
            }
            let v = p.value.trim();
            if v.len() >= 15 && !v.contains('P') {
                let at = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%SZ").ok()?.and_utc().timestamp_millis();
                return Some((start - at) / 60_000).filter(|m| *m >= 0);
            }
            let ms = crate::invite::duration(v);
            if v.starts_with('-') { Some(ms / 60_000) } else { (ms == 0).then_some(0) }
        })
        .min()
}

fn is_room(p: &Prop) -> bool {
    matches!(p.param("CUTYPE").to_ascii_uppercase().as_str(), "ROOM" | "RESOURCE")
}

/// Who is invited, without the organizer and the rooms, and who organizes it.
fn people(c: &Comp) -> (Vec<Value>, Value) {
    let who = |p: &Prop| (plain(p.param("CN")), address(p.value));
    let host = c.get("ORGANIZER").map(|p| who(&p));
    let guests = c
        .all("ATTENDEE")
        .filter(|p| !is_room(p))
        .map(|p| (who(&p), status_of(p.param("PARTSTAT"))))
        .filter(|((_, e), _)| host.as_ref().is_none_or(|h| !h.1.eq_ignore_ascii_case(e)))
        .map(|((name, email), status)| json!({ "name": if name.eq_ignore_ascii_case(&email) { String::new() } else { name }, "email": email, "status": status }))
        .collect();
    (guests, host.map(|(name, email)| json!({ "name": name, "email": email })).unwrap_or(Value::Null))
}

/// `ATTENDEE;CN="Tom Keller";...:mailto:tom@example.com`
fn person_line(name: &str, p: &Value, more: &str) -> String {
    let clean = |k: &str| p[k].as_str().unwrap_or("").chars().filter(|c| !c.is_control() && *c != '"').collect::<String>();
    let (cn, email) = (clean("name"), clean("email"));
    format!("{name};CN=\"{}\"{more}:mailto:{email}", if cn.is_empty() { &email } else { &cn })
}

/// The guests of `d` in the event. Tamurt emails them itself, so the server is told not to
/// (SCHEDULE-AGENT, RFC 6638): otherwise they would be invited twice.
fn put_people(c: &mut Comp, d: &Value) {
    let rooms: Vec<String> = c.lines.iter().filter(|l| prop(l).is_some_and(|p| p.name == "ATTENDEE" && is_room(&p))).cloned().collect();
    let guests: Vec<&Value> = d["guests"].as_array().into_iter().flatten().collect();
    c.set("ATTENDEE", None);
    c.set("ORGANIZER", (!guests.is_empty() && d["organizer"]["email"].is_string()).then(|| person_line("ORGANIZER", &d["organizer"], "")));
    for g in guests {
        let part = match g["status"].as_str() { Some("accepted") => "ACCEPTED", Some("tentative") => "TENTATIVE", Some("declined") => "DECLINED", _ => "NEEDS-ACTION" };
        c.lines.push(person_line("ATTENDEE", g, &format!(";CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT={part};RSVP=TRUE;SCHEDULE-AGENT=CLIENT")));
    }
    c.lines.extend(rooms);
}

/// The event's own fields, as Tamurt keeps them.
fn event_data(c: &Comp, lines: &[String]) -> Option<Value> {
    let s = c.get("DTSTART")?;
    let (start, all_day) = when(&s, lines)?;
    let len = c.get("DURATION").map(|p| crate::invite::duration(p.value));
    let end = c.get("DTEND").and_then(|p| when(&p, lines)).map(|w| w.0).filter(|e| *e >= start);
    let mut end = end.unwrap_or(start + len.unwrap_or(if all_day { DAY_MS } else { 0 }));
    if all_day && end == start {
        end = start + DAY_MS;
    }
    let (repeat, rrule, until) = c.get("RRULE").map(|p| read_rule(p.value, start)).unwrap_or(("none".into(), String::new(), None));
    let skip: Vec<i64> = c
        .all("EXDATE")
        .flat_map(|p| p.value.split(',').filter_map(|v| when(&Prop { name: p.name.clone(), params: p.params.clone(), value: v }, lines)).map(|w| w.0).collect::<Vec<_>>())
        .collect();
    let mut d = json!({
        "title": Some(c.text("SUMMARY")).filter(|t| !t.is_empty()).unwrap_or("(no title)".into()),
        "location": c.text("LOCATION"), "description": c.text("DESCRIPTION"),
        "start": start, "end": end, "allDay": all_day, "reminder": trigger_minutes(c, start),
        "repeat": repeat, "rrule": rrule, "repeatUntil": until, "skip": skip,
        "status": match c.text("STATUS").to_ascii_uppercase().as_str() { "TENTATIVE" => "tentative", "CANCELLED" => "cancelled", _ => "confirmed" },
        "category": c.text("CATEGORIES").split(',').next().unwrap_or(""),
    });
    let (guests, organizer) = people(c);
    d["guests"] = json!(guests);
    d["organizer"] = if guests.is_empty() { Value::Null } else { organizer };
    // a repeating event keeps its clock time where it takes place, also when clocks change here
    let tz = s.param("TZID");
    if !all_day && d["repeat"] != "none" {
        d["zone"] = json!(if s.value.trim().ends_with('Z') { "UTC".to_string() } else { zone(tz).map(|z| z.name().to_string()).unwrap_or_else(local_zone) });
    }
    Some(d)
}

fn task_data(c: &Comp, lines: &[String]) -> Option<Value> {
    let time = |n: &str| c.get(n).and_then(|p| when(&p, lines)).map(|w| w.0);
    let title = c.text("SUMMARY");
    let done = c.text("STATUS").eq_ignore_ascii_case("COMPLETED") || c.get("COMPLETED").is_some();
    let percent: i64 = c.text("PERCENT-COMPLETE").parse().unwrap_or(0);
    let parent = c.all("RELATED-TO").find(|p| matches!(p.param("RELTYPE").to_ascii_uppercase().as_str(), "" | "PARENT")).map(|p| p.value.trim().to_string());
    Some(json!({
        "title": if title.is_empty() { "(no title)".into() } else { title }, "description": c.text("DESCRIPTION"),
        "due": time("DUE"), "start": time("DTSTART"),
        "priority": match c.text("PRIORITY").parse::<i64>().unwrap_or(0) { 0 => 5, p => p },
        "percent": if done { 100 } else { percent.clamp(0, 99) }, "completed": done, "completedAt": time("COMPLETED"),
        "parentUid": parent.unwrap_or_default(),
    }))
}

/// Everything in a file that Tamurt shows: events, their changed days, and tasks.
pub fn entries(text: &str) -> Vec<Entry> {
    let lines = unfold(text);
    let mut out = vec![];
    for cal in parse(text).kids.iter().filter(|c| c.name == "VCALENDAR") {
        for c in &cal.kids {
            let data = match c.name.as_str() {
                "VEVENT" => event_data(c, &lines),
                "VTODO" => task_data(c, &lines),
                _ => None,
            };
            let Some(mut data) = data else { continue };
            let orig = c.get("RECURRENCE-ID").and_then(|p| when(&p, &lines)).map(|w| w.0);
            if orig.is_some() {
                // one day only, whatever the file says
                data["repeat"] = json!("none");
                data["rrule"] = json!("");
                data["skip"] = json!([]);
            }
            let uid = c.get("UID").map(|p| p.value.trim().to_string()).unwrap_or_default();
            out.push(Entry { uid, orig, task: c.name == "VTODO", data });
        }
    }
    out
}

// ---------------------------------------------------------------- writing

fn wall(ms: i64, z: Tz) -> NaiveDateTime {
    z.timestamp_millis_opt(ms).single().map(|t| t.naive_local()).unwrap_or_default()
}

/// "DTSTART;TZID=Europe/Zurich:20261224T090000", a plain date, or a time in UTC.
fn time_line(name: &str, ms: i64, all_day: bool, z: Option<Tz>) -> String {
    match z {
        _ if all_day => format!("{name};VALUE=DATE:{}", local_date(ms).format("%Y%m%d")),
        Some(z) if z != Tz::UTC => format!("{name};TZID={}:{}", z.name(), wall(ms, z).format("%Y%m%dT%H%M%S")),
        _ => format!("{name}:{}", Utc.timestamp_millis_opt(ms).single().unwrap_or_default().format("%Y%m%dT%H%M%SZ")),
    }
}

fn offset_at(z: Tz, t: DateTime<Utc>) -> i32 {
    z.offset_from_utc_datetime(&t.naive_utc()).fix().local_minus_utc()
}

fn offset_text(secs: i32) -> String {
    format!("{}{:02}{:02}", if secs < 0 { '-' } else { '+' }, secs.abs() / 3600, secs.abs() / 60 % 60)
}

/// The zone's description that the format asks for: its offset, and the days clocks change.
fn vtimezone(z: Tz, year: i32) -> Comp {
    let mut c = Comp::new("VTIMEZONE");
    c.lines.push(format!("TZID:{}", z.name()));
    let first = Utc.with_ymd_and_hms(year, 1, 1, 0, 0, 0).single().unwrap_or_default();
    let mut changes = vec![];
    let (mut t, mut now) = (first, offset_at(z, first));
    while t.year() == year {
        let next = t + Duration::hours(1);
        let o = offset_at(z, next);
        if o != now {
            changes.push((next, now, o));
            now = o;
        }
        t = next;
    }
    if changes.len() != 2 {
        let mut s = Comp::new("STANDARD");
        let o = offset_text(now);
        s.lines = vec!["DTSTART:19700101T000000".into(), format!("TZOFFSETFROM:{o}"), format!("TZOFFSETTO:{o}")];
        c.kids.push(s);
        return c;
    }
    for (at, before, after) in changes {
        let local = at.naive_utc() + Duration::seconds(before as i64);
        let last = (local.date() + Duration::days(7)).month() != local.month();
        let nth = if last { -1 } else { (local.day() as i32 - 1) / 7 + 1 };
        let mut s = Comp::new(if after > before { "DAYLIGHT" } else { "STANDARD" });
        // the first such day in 1970: the rule holds from there on
        let day = DAYS[local.weekday().num_days_from_sunday() as usize];
        let start = nth_day(1970, local.month(), local.weekday().num_days_from_sunday(), nth).unwrap_or(local.date());
        s.lines = vec![
            format!("DTSTART:{}T{}", start.format("%Y%m%d"), local.format("%H%M%S")),
            format!("RRULE:FREQ=YEARLY;BYMONTH={};BYDAY={nth}{day}", local.month()),
            format!("TZOFFSETFROM:{}", offset_text(before)),
            format!("TZOFFSETTO:{}", offset_text(after)),
        ];
        c.kids.push(s);
    }
    c
}

fn nth_day(year: i32, month: u32, weekday: u32, nth: i32) -> Option<NaiveDate> {
    let first = NaiveDate::from_ymd_opt(year, month, 1)?;
    let next = if month == 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1)? } else { NaiveDate::from_ymd_opt(year, month + 1, 1)? };
    let mut hits: Vec<NaiveDate> = first.iter_days().take_while(|d| *d < next).filter(|d| d.weekday().num_days_from_sunday() == weekday).collect();
    if nth < 0 { hits.pop() } else { hits.get(nth as usize - 1).copied() }
}

fn text_line(name: &str, v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.trim().is_empty()).map(|s| format!("{name}:{}", esc(s)))
}

/// Puts Tamurt's fields into the event `c`. Only what differs from what the event already says is
/// written, so times keep the zone they were given in.
fn put_event(c: &mut Comp, d: &Value, lines: &[String], orig: Option<i64>, master_zone: Option<Tz>, stamp: &str) {
    let old = event_data(c, lines).unwrap_or(Value::Null);
    let differs = |k: &str| old.is_null() || old[k] != d[k];
    let all_day = d["allDay"].as_bool().unwrap_or(false);
    let (start, end) = (d["start"].as_i64().unwrap_or(0), d["end"].as_i64().unwrap_or(0));
    let repeats = rule_of(d).is_some();
    let named = |s: &Value| s.as_str().and_then(|z| z.parse::<Tz>().ok());
    // a repeating event must say in which zone; a single one is clear in UTC
    let kept = c.get("DTSTART").and_then(|p| zone(p.param("TZID")));
    let z = if repeats { named(&d["zone"]).or(kept).or_else(|| local_zone().parse().ok()) } else { kept.or(master_zone) };
    for (k, name) in [("title", "SUMMARY"), ("location", "LOCATION"), ("description", "DESCRIPTION")] {
        if differs(k) {
            c.set(name, text_line(name, &d[k]));
        }
    }
    if differs("start") || differs("end") || differs("allDay") || (repeats && old["repeat"] == "none") {
        c.set("DTSTART", Some(time_line("DTSTART", start, all_day, z)));
        c.set("DURATION", None);
        c.set("DTEND", Some(time_line("DTEND", if all_day && end <= start { start + DAY_MS } else { end }, all_day, z)));
    }
    if orig.is_none() {
        let rule = rule_of(d);
        if old.is_null() || rule_of(&old) != rule {
            c.set("RRULE", rule.map(|r| format!("RRULE:{r}")));
        }
        let skips: Vec<i64> = d["skip"].as_array().into_iter().flatten().filter_map(|v| v.as_i64()).collect();
        let had: Vec<i64> = old["skip"].as_array().into_iter().flatten().filter_map(|v| v.as_i64()).collect();
        if skips != had {
            c.set("EXDATE", None);
            c.lines.extend(skips.iter().map(|s| time_line("EXDATE", *s, all_day, z)));
        }
    }
    if differs("reminder") {
        c.kids.retain(|k| k.name != "VALARM" || k.text("ACTION").eq_ignore_ascii_case("EMAIL"));
        if let Some(m) = d["reminder"].as_i64() {
            let mut a = Comp::new("VALARM");
            a.lines = vec!["ACTION:DISPLAY".into(), "DESCRIPTION:Reminder".into(), format!("TRIGGER:-PT{m}M")];
            c.kids.push(a);
        }
    }
    let list = |v: &Value| v["guests"].as_array().cloned().unwrap_or_default();
    if list(&old) != list(d) {
        put_people(c, d);
    }
    if differs("status") {
        c.set("STATUS", d["status"].as_str().filter(|s| !s.is_empty()).map(|s| format!("STATUS:{}", s.to_ascii_uppercase())));
    }
    finish(c, stamp);
}

fn put_task(c: &mut Comp, d: &Value, lines: &[String], stamp: &str) {
    let old = task_data(c, lines).filter(|_| c.get("UID").is_some() && c.lines.len() > 1).unwrap_or(Value::Null);
    let differs = |k: &str| old.is_null() || old[k] != d[k];
    for (k, name) in [("title", "SUMMARY"), ("description", "DESCRIPTION")] {
        if differs(k) {
            c.set(name, text_line(name, &d[k]));
        }
    }
    for (k, name) in [("start", "DTSTART"), ("due", "DUE")] {
        if differs(k) {
            c.set(name, d[k].as_i64().map(|ms| {
                // midnight means a day without a time
                let day = chrono::Local.timestamp_millis_opt(ms).single().is_some_and(|t| t.num_seconds_from_midnight() == 0);
                time_line(name, ms, day, None)
            }));
        }
    }
    if differs("priority") {
        c.set("PRIORITY", d["priority"].as_i64().filter(|p| *p != 5).map(|p| format!("PRIORITY:{p}")));
    }
    if differs("percent") || differs("completed") {
        let done = d["completed"].as_bool().unwrap_or(false);
        let percent = if done { 100 } else { d["percent"].as_i64().unwrap_or(0) };
        c.set("PERCENT-COMPLETE", (percent > 0).then(|| format!("PERCENT-COMPLETE:{percent}")));
        c.set("STATUS", Some(format!("STATUS:{}", if done { "COMPLETED" } else if percent > 0 { "IN-PROCESS" } else { "NEEDS-ACTION" })));
        c.set("COMPLETED", done.then(|| time_line("COMPLETED", d["completedAt"].as_i64().unwrap_or_else(crate::db::now_ms), false, None)));
    }
    if differs("parentUid") {
        c.set("RELATED-TO", d["parentUid"].as_str().filter(|u| !u.is_empty()).map(|u| format!("RELATED-TO:{u}")));
    }
    finish(c, stamp);
}

fn finish(c: &mut Comp, stamp: &str) {
    c.set("DTSTAMP", Some(format!("DTSTAMP:{stamp}")));
    c.set("LAST-MODIFIED", Some(format!("LAST-MODIFIED:{stamp}")));
    let n = c.text("SEQUENCE").parse::<i64>().map(|n| n + 1).unwrap_or(0);
    c.set("SEQUENCE", Some(format!("SEQUENCE:{n}")));
}

/// The file for one event with its changed days, or one task. `base` is the file as the server
/// had it; what Tamurt doesn't know in it stays.
pub fn build(uid: &str, task: bool, data: &Value, days: &[(i64, Value)], base: &str) -> String {
    let lines = unfold(base);
    let mut cal = parse(base).kids.into_iter().find(|c| c.name == "VCALENDAR").unwrap_or_else(|| {
        let mut c = Comp::new("VCALENDAR");
        c.lines = vec!["VERSION:2.0".into(), "PRODID:-//MrBlizo//Tamurt//EN".into()];
        c
    });
    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let kind = if task { "VTODO" } else { "VEVENT" };
    let orig_of = |c: &Comp| c.get("RECURRENCE-ID").and_then(|p| when(&p, &lines)).map(|w| w.0);
    let (old, rest): (Vec<Comp>, Vec<Comp>) = std::mem::take(&mut cal.kids).into_iter().partition(|c| c.name == kind);
    let fresh = || {
        let mut c = Comp::new(kind);
        c.lines.push(format!("UID:{uid}"));
        c
    };
    let mut master = old.iter().find(|c| orig_of(c).is_none()).cloned().unwrap_or_else(fresh);
    if task {
        put_task(&mut master, data, &lines, &stamp);
        cal.kids = rest;
        cal.kids.push(master);
    } else {
        // no event itself: only one day of somebody's repeating event is known here
        let whole = !data.is_null();
        if whole {
            put_event(&mut master, data, &lines, None, None, &stamp);
        }
        let start = master.get("DTSTART").map(|p| zone(p.param("TZID"))).unwrap_or(None);
        let all_day = if whole { data } else { days.first().map_or(data, |d| &d.1) }["allDay"].as_bool().unwrap_or(false);
        let mut made = if whole { vec![master] } else { vec![] };
        for (at, d) in days {
            let mut c = old.iter().find(|c| orig_of(c) == Some(*at)).cloned().unwrap_or_else(fresh);
            if c.get("RECURRENCE-ID").is_none() {
                c.lines.push(time_line("RECURRENCE-ID", *at, all_day, start));
            }
            put_event(&mut c, d, &lines, Some(*at), start, &stamp);
            made.push(c);
        }
        cal.kids = rest;
        // every zone named in the event is described in the file
        for z in made.iter().flat_map(|c| c.lines.iter()).filter_map(|l| prop(l)).map(|p| p.param("TZID").to_string()).filter(|z| !z.is_empty()).collect::<std::collections::BTreeSet<_>>() {
            if !cal.kids.iter().any(|k| k.name == "VTIMEZONE" && k.get("TZID").is_some_and(|p| p.value == z)) {
                if let Ok(tz) = z.parse::<Tz>() {
                    cal.kids.insert(0, vtimezone(tz, local_date(data["start"].as_i64().unwrap_or(0)).year()));
                }
            }
        }
        cal.kids.extend(made);
    }
    let mut out = String::new();
    cal.write(&mut out);
    out
}

/// A whole calendar as one file ("Export Calendar").
pub fn export(entries: &[Entry]) -> String {
    let mut out = Comp::new("VCALENDAR");
    out.lines = vec!["VERSION:2.0".into(), "PRODID:-//MrBlizo//Tamurt//EN".into()];
    for m in entries.iter().filter(|e| e.orig.is_none()) {
        let days: Vec<(i64, Value)> = entries.iter().filter(|e| e.uid == m.uid && e.orig.is_some()).map(|e| (e.orig.unwrap_or(0), e.data.clone())).collect();
        for k in parse(&build(&m.uid, m.task, &m.data, &days, "")).kids.into_iter().flat_map(|c| c.kids) {
            if k.name != "VTIMEZONE" {
                out.kids.push(k);
            } else if !out.kids.contains(&k) {
                out.kids.insert(0, k);
            }
        }
    }
    let mut s = String::new();
    out.write(&mut s);
    s
}

/// Lines of the first event, for places that only need to look (tests).
#[cfg(test)]
fn first(text: &str) -> Comp {
    parse(text).kids[0].kids.iter().find(|c| c.name == "VEVENT" || c.name == "VTODO").unwrap().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(s: &str) -> i64 {
        DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis()
    }

    const MEETING: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//App//EN\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Zurich\r\nBEGIN:STANDARD\r\nDTSTART:19701025T030000\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:abc-1\r\nDTSTART;TZID=Europe/Zurich:20261207T090000\r\nDTEND;TZID=Europe/Zurich:20261207T100000\r\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH;UNTIL=20270301T225959Z\r\nEXDATE;TZID=Europe/Zurich:20261224T090000\r\nSUMMARY:Group meeting\\, room 5\r\nATTENDEE;CN=\"Ana\":mailto:ana@x.example\r\nX-OTHER-APP:keep me\r\nSEQUENCE:3\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT30M\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:abc-1\r\nRECURRENCE-ID;TZID=Europe/Zurich:20261221T090000\r\nDTSTART;TZID=Europe/Zurich:20261221T140000\r\nDTEND;TZID=Europe/Zurich:20261221T150000\r\nSUMMARY:Group meeting (moved)\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn a_repeating_event_with_a_moved_and_a_missing_day() {
        let e = entries(MEETING);
        assert_eq!(e.len(), 2);
        let d = &e[0].data;
        assert_eq!((d["title"].as_str(), d["reminder"].as_i64(), d["zone"].as_str()), (Some("Group meeting, room 5"), Some(30), Some("Europe/Zurich")));
        assert_eq!(d["start"], json!(ms("2026-12-07T08:00:00Z")));
        assert_eq!((d["repeat"].as_str(), d["rrule"].as_str()), (Some("custom"), Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH")));
        assert_eq!(d["repeatUntil"], json!(ms("2027-03-01T22:59:59Z")));
        assert_eq!(d["skip"], json!([ms("2026-12-24T08:00:00Z")]));
        assert_eq!(e[1].orig, Some(ms("2026-12-21T08:00:00Z")));
        assert_eq!(e[1].data["start"], json!(ms("2026-12-21T13:00:00Z")));
    }

    #[test]
    fn a_change_keeps_what_tamurt_does_not_know() {
        let e = entries(MEETING);
        let mut d = e[0].data.clone();
        d["title"] = json!("Lab meeting; new room");
        d["skip"] = json!([ms("2026-12-24T08:00:00Z"), ms("2027-01-04T08:00:00Z")]);
        let out = build("abc-1", false, &d, &[(e[1].orig.unwrap(), e[1].data.clone())], MEETING);
        assert!(out.contains("X-OTHER-APP:keep me") && out.contains("ATTENDEE;CN=\"Ana\":mailto:ana@x.example"));
        assert!(out.contains("SUMMARY:Lab meeting\\; new room") && out.contains("SEQUENCE:4"));
        assert!(out.contains("DTSTART;TZID=Europe/Zurich:20261207T090000"), "times that didn't change stay as they were written");
        assert!(out.contains("EXDATE;TZID=Europe/Zurich:20270104T090000"));
        assert_eq!(out.matches("BEGIN:VTIMEZONE").count(), 1);
        let back = entries(&out);
        assert_eq!(back.len(), 2);
        for k in ["title", "start", "end", "rrule", "repeatUntil", "skip", "reminder"] {
            assert_eq!(back[0].data[k], d[k], "{k}");
        }
        assert_eq!(back[1].data["title"], json!("Group meeting (moved)"));
        // the moved day was put back: it goes from the file
        assert_eq!(entries(&build("abc-1", false, &d, &[], MEETING)).len(), 1);
    }

    #[test]
    fn a_new_repeating_event_describes_its_zone() {
        let start = ms("2026-06-02T07:00:00Z");
        let d = json!({ "title": "Yoga", "location": "", "description": "Bring\na mat", "start": start, "end": start + 3_600_000, "allDay": false,
            "repeat": "weekly", "zone": "Europe/Zurich", "reminder": 15, "status": "confirmed" });
        let moved = json!({ "title": "Yoga", "start": start + 7 * DAY_MS + 3_600_000, "end": start + 7 * DAY_MS + 7_200_000, "allDay": false, "repeat": "none", "reminder": 15, "status": "confirmed" });
        let out = build("u1", false, &d, &[(start + 7 * DAY_MS, moved)], "");
        assert!(out.contains("DTSTART;TZID=Europe/Zurich:20260602T090000") && out.contains("RRULE:FREQ=WEEKLY"));
        assert!(out.contains("RECURRENCE-ID;TZID=Europe/Zurich:20260609T090000") && out.contains("DTSTART;TZID=Europe/Zurich:20260609T100000"), "{out}");
        let z = parse(&out).kids[0].kids[0].clone();
        let all: Vec<String> = z.kids.iter().flat_map(|k| std::iter::once(k.name.clone()).chain(k.lines.clone())).collect();
        assert_eq!(all, ["DAYLIGHT", "DTSTART:19700329T020000", "RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU", "TZOFFSETFROM:+0100", "TZOFFSETTO:+0200",
            "STANDARD", "DTSTART:19701025T030000", "RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU", "TZOFFSETFROM:+0200", "TZOFFSETTO:+0100"]);
        let e = entries(&out);
        assert_eq!((e[0].data["repeat"].as_str(), e[0].data["description"].as_str(), e[0].data["start"].as_i64()), (Some("weekly"), Some("Bring\na mat"), Some(start)));
        // New York changes on the second Sunday of March and the first of November
        let ny = vtimezone("America/New_York".parse().unwrap(), 2026);
        let mut s = String::new();
        ny.write(&mut s);
        assert!(s.contains("BYMONTH=3;BYDAY=2SU") && s.contains("BYMONTH=11;BYDAY=1SU") && s.contains("TZOFFSETTO:-0400"), "{s}");
        let mut s = String::new();
        vtimezone("Asia/Tokyo".parse().unwrap(), 2026).write(&mut s);
        assert!(s.contains("TZOFFSETTO:+0900") && !s.contains("RRULE"));
    }

    #[test]
    fn whole_days_stay_days() {
        let day = |y, m, d| local_midnight(NaiveDate::from_ymd_opt(y, m, d).unwrap());
        let d = json!({ "title": "Holiday", "start": day(2026, 12, 25), "end": day(2026, 12, 27), "allDay": true, "repeat": "yearly", "reminder": null, "status": "confirmed" });
        let out = build("h", false, &d, &[], "");
        assert!(out.contains("DTSTART;VALUE=DATE:20261225") && out.contains("DTEND;VALUE=DATE:20261227") && !out.contains("VTIMEZONE") && !out.contains("VALARM"));
        let e = &entries(&out)[0].data;
        assert_eq!((e["start"].as_i64(), e["end"].as_i64(), e["allDay"].as_bool(), e["repeat"].as_str()), (Some(day(2026, 12, 25)), Some(day(2026, 12, 27)), Some(true), Some("yearly")));
    }

    #[test]
    fn rules_get_their_names() {
        let monday = ms("2026-12-07T12:00:00Z");
        let kind = |r: &str| read_rule(r, monday).0;
        assert_eq!(kind("FREQ=DAILY"), "daily");
        assert_eq!(kind("FREQ=DAILY;INTERVAL=3"), "custom");
        assert_eq!(kind("FREQ=WEEKLY;BYDAY=MO;WKST=SU"), "weekly");
        assert_eq!(kind("FREQ=WEEKLY;BYDAY=TU"), "custom", "it starts on a Monday");
        assert_eq!(kind("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"), "weekdays");
        assert_eq!(kind("FREQ=MONTHLY;BYMONTHDAY=7"), "monthly");
        assert_eq!(kind("FREQ=MONTHLY;BYDAY=1MO"), "custom");
        assert_eq!(kind("FREQ=YEARLY;BYMONTH=12"), "yearly");
        assert_eq!(kind("FREQ=WEEKLY;COUNT=5"), "custom");
        assert_eq!(rule_of(&json!({ "repeat": "custom", "rrule": "FREQ=WEEKLY;COUNT=5", "repeatUntil": ms("2027-01-01T00:00:00Z"), "allDay": false })).unwrap(), "FREQ=WEEKLY;UNTIL=20270101T000000Z");
        assert_eq!(rule_of(&json!({ "repeat": "none" })), None);
        assert_eq!(rule_of(&json!({ "repeat": "custom", "rrule": "" })), None, "a rule without a frequency isn't one");
    }

    #[test]
    fn tasks_and_their_sub_tasks() {
        let text = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VTODO\nUID:t1\nSUMMARY:Paper\nDUE;VALUE=DATE:20270115\nPRIORITY:1\nEND:VTODO\nBEGIN:VTODO\nUID:t2\nSUMMARY:Figures\nRELATED-TO:t1\nSTATUS:COMPLETED\nCOMPLETED:20261220T100000Z\nEND:VTODO\nEND:VCALENDAR";
        let e = entries(text);
        assert_eq!((e[0].data["priority"].as_i64(), e[0].data["completed"].as_bool(), e[0].data["percent"].as_i64()), (Some(1), Some(false), Some(0)));
        assert_eq!((e[1].data["parentUid"].as_str(), e[1].data["completed"].as_bool(), e[1].data["percent"].as_i64()), (Some("t1"), Some(true), Some(100)));
        let mut d = e[0].data.clone();
        d["percent"] = json!(50);
        let out = build("t1", true, &d, &[], &format!("BEGIN:VCALENDAR\n{}\nEND:VCALENDAR", "BEGIN:VTODO\nUID:t1\nSUMMARY:Paper\nDUE;VALUE=DATE:20270115\nPRIORITY:1\nEND:VTODO"));
        assert!(out.contains("STATUS:IN-PROCESS") && out.contains("PERCENT-COMPLETE:50") && out.contains("DUE;VALUE=DATE:20270115"));
        let done = build("n", true, &json!({ "title": "New", "completed": true, "percent": 100, "completedAt": ms("2026-12-20T10:00:00Z"), "priority": 5, "parentUid": "t1" }), &[], "");
        assert!(done.contains("COMPLETED:20261220T100000Z") && done.contains("RELATED-TO:t1") && !done.contains("PRIORITY"));
        assert_eq!(first(&done).text("SUMMARY"), "New");
    }

    #[test]
    fn damaged_files_do_no_harm() {
        assert!(entries("").is_empty() && entries("not a calendar").is_empty());
        assert_eq!(entries("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:x\nDTSTART:20261224T100000Z\nSUMMARY:Cut off").len(), 1, "what is there is read");
        assert!(entries("BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:nonsense\nEND:VEVENT\nEND:VCALENDAR").is_empty());
        let deep = "BEGIN:X\n".repeat(5000);
        parse(&deep);
        assert_eq!(parse("END:VEVENT\nEND:VEVENT"), Comp::default());
    }

    #[test]
    fn exported_calendars_read_back() {
        let e = entries(MEETING);
        let back = entries(&export(&e));
        assert_eq!(back.len(), 2);
        assert_eq!((&back[0].data["title"], &back[0].data["skip"], back[1].orig), (&e[0].data["title"], &e[0].data["skip"], e[1].orig));
    }
}
