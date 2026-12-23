//! Meeting invitations in emails (iCalendar, RFC 5545 and 5546): reads what is being asked,
//! and writes the answer that the organizer's calendar understands.
use crate::{commands::AppState, db, zones::ZONES};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc, Weekday};
use serde::Serialize;
use tauri::State;

type R<T> = Result<T, String>;

#[derive(Serialize, Debug, Default, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub name: String,
    pub email: String,
    /// accepted, tentative, declined, or "" while waiting for an answer
    pub status: String,
}

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Invite {
    /// request, cancel, reply, or publish (nobody expects an answer)
    pub method: String,
    pub uid: String,
    pub sequence: i64,
    pub title: String,
    pub location: String,
    pub description: String,
    /// link to the video call
    pub join: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// as in Tamurt's calendar; "other" when Tamurt's calendar can't repeat that way
    pub repeat: String,
    pub repeat_until: Option<i64>,
    /// one day of a repeating event
    pub one_day: bool,
    pub organizer: Option<Person>,
    pub people: Vec<Person>,
    /// which of the person's addresses was invited
    pub me: String,
    pub my_status: String,
}

#[derive(Serialize, Debug)]
pub struct Answer {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub calendar: String,
}

pub(crate) struct Prop<'a> {
    pub name: String,
    pub params: Vec<(String, String)>,
    pub value: &'a str,
}

impl Prop<'_> {
    pub fn param(&self, k: &str) -> &str {
        self.params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("")
    }
}

/// Long lines are folded: a line that starts with a space continues the one before.
pub(crate) fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for l in text.lines() {
        match (l.strip_prefix(' ').or_else(|| l.strip_prefix('\t')), out.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => out.push(l.to_string()),
        }
    }
    out
}

/// NAME;PARAM=value;PARAM="quoted: value":VALUE
pub(crate) fn prop(line: &str) -> Option<Prop<'_>> {
    let (mut quoted, mut cuts, mut colon) = (false, vec![], None);
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => cuts.push(i),
            ':' if !quoted => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let mut ends = cuts.clone();
    ends.push(colon);
    let name = line[..ends[0]].trim().to_ascii_uppercase();
    let params = cuts
        .iter()
        .zip(ends.iter().skip(1))
        .filter_map(|(a, b)| line[a + 1..*b].split_once('='))
        .map(|(k, v)| (k.to_ascii_uppercase(), v.trim_matches('"').to_string()))
        .collect();
    Some(Prop { name, params, value: line[colon + 1..].trim_end() })
}

pub(crate) fn plain(v: &str) -> String {
    let mut out = String::new();
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(x) => out.push(x),
            None => {}
        }
    }
    out.trim().to_string()
}

fn address(v: &str) -> String {
    let v = v.trim();
    let v = if v.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("mailto:")) { &v[7..] } else { v };
    v.trim().to_string()
}

fn status_of(partstat: &str) -> String {
    match partstat.to_ascii_uppercase().as_str() {
        "ACCEPTED" => "accepted",
        "TENTATIVE" => "tentative",
        "DECLINED" => "declined",
        _ => "",
    }
    .into()
}

/// A zone by its name in the file: "Europe/Zurich", Outlook's "W. Europe Standard Time", or
/// "/mozilla.org/20050126_1/Europe/Zurich".
pub(crate) fn zone(id: &str) -> Option<chrono_tz::Tz> {
    let id = id.trim().trim_matches('"');
    if let Ok(z) = id.parse() {
        return Some(z);
    }
    if let Some((_, names)) = ZONES.iter().find(|(w, _)| w.eq_ignore_ascii_case(id)) {
        return names.split(' ').find_map(|n| n.parse().ok());
    }
    let parts: Vec<&str> = id.split('/').collect();
    (2..=3).filter(|n| parts.len() > *n).find_map(|n| parts[parts.len() - n..].join("/").parse().ok())
}

/// The winter offset that the file itself gives for a zone nobody knows ("Customized Time Zone").
fn offset_in_file(lines: &[String], id: &str) -> Option<i64> {
    let at = lines.iter().position(|l| prop(l).is_some_and(|p| p.name == "TZID" && p.value == id))?;
    let block = lines[at..].iter().take_while(|l| !l.eq_ignore_ascii_case("END:VTIMEZONE"));
    let mut standard = false;
    let mut any = None;
    for l in block {
        standard = if l.eq_ignore_ascii_case("BEGIN:STANDARD") { true } else if l.eq_ignore_ascii_case("BEGIN:DAYLIGHT") { false } else { standard };
        let Some(p) = prop(l).filter(|p| p.name == "TZOFFSETTO") else { continue };
        let (sign, d) = p.value.split_at_checked(1)?;
        let secs = (d.get(..2)?.parse::<i64>().ok()? * 3600 + d.get(2..4)?.parse::<i64>().ok()? * 60) * if sign == "-" { -1 } else { 1 };
        any = Some(secs);
        if standard {
            break;
        }
    }
    any
}

/// (time in ms, whether it is a whole day)
pub(crate) fn when(p: &Prop, lines: &[String]) -> Option<(i64, bool)> {
    let v = p.value.trim();
    if v.len() == 8 {
        return Some((crate::calsync::local_midnight(NaiveDate::parse_from_str(v, "%Y%m%d").ok()?), true));
    }
    let t = NaiveDateTime::parse_from_str(v.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
    if v.ends_with('Z') {
        return Some((t.and_utc().timestamp_millis(), false));
    }
    let id = p.param("TZID");
    // a clock time that doesn't exist (the hour that spring skips) counts as one hour later
    fn at<Z: TimeZone>(z: &Z, t: NaiveDateTime) -> Option<i64> {
        z.from_local_datetime(&t).earliest().or_else(|| z.from_local_datetime(&(t + Duration::hours(1))).earliest()).map(|x| x.timestamp_millis())
    }
    let ms = if id.is_empty() {
        at(&Local, t)
    } else if let Some(z) = zone(id) {
        at(&z, t)
    } else if let Some(off) = offset_in_file(lines, id) {
        Some(t.and_utc().timestamp_millis() - off * 1000)
    } else {
        at(&Local, t)
    };
    Some((ms?, false))
}

/// "P1DT2H30M" in milliseconds.
pub(crate) fn duration(v: &str) -> i64 {
    let (mut total, mut n) = (0i64, 0i64);
    for c in v.chars() {
        let unit = match c {
            '0'..='9' => {
                n = (n * 10 + c as i64 - '0' as i64).min(100_000);
                continue;
            }
            'W' => 604_800,
            'D' => 86_400,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => 0,
        };
        total += n * unit;
        n = 0;
    }
    total * 1000
}

/// RRULE as one of the repeats Tamurt's calendar has, and its last day.
fn repeat(rule: &str, start: i64) -> (String, Option<i64>) {
    let part = |k: &str| rule.split(';').filter_map(|p| p.split_once('=')).find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.to_ascii_uppercase());
    let days = part("BYDAY").unwrap_or_default();
    let mut list: Vec<&str> = days.split(',').filter(|d| !d.is_empty()).collect();
    list.sort_unstable();
    let first = Local.timestamp_millis_opt(start).single().unwrap_or_default();
    let odd = part("INTERVAL").is_some_and(|i| i != "1") || part("BYSETPOS").is_some();
    let kind = match part("FREQ").unwrap_or_default().as_str() {
        _ if odd => "other",
        "DAILY" if list.is_empty() => "daily",
        "DAILY" | "WEEKLY" if list == ["FR", "MO", "TH", "TU", "WE"] => "weekdays",
        "WEEKLY" if list.len() <= 1 => "weekly",
        "MONTHLY" if list.is_empty() && !part("BYMONTHDAY").is_some_and(|d| d.contains(',') || d.starts_with('-')) => "monthly",
        "YEARLY" if list.is_empty() => "yearly",
        _ => "other",
    };
    let until = part("UNTIL").and_then(|u| {
        let day = u.get(..8)?;
        if u.ends_with('Z') {
            NaiveDateTime::parse_from_str(&u, "%Y%m%dT%H%M%SZ").ok().map(|t| t.and_utc().timestamp_millis())
        } else {
            NaiveDate::parse_from_str(day, "%Y%m%d").ok().map(|d| crate::calsync::local_midnight(d) + 86_399_000)
        }
    });
    let counted = part("COUNT").and_then(|c| c.parse::<u32>().ok()).filter(|c| (1..=5000).contains(c)).and_then(|c| {
        let more = c - 1;
        let last = match kind {
            "daily" => first.checked_add_signed(Duration::days(more as i64)),
            "weekly" => first.checked_add_signed(Duration::weeks(more as i64)),
            "monthly" => first.checked_add_months(chrono::Months::new(more)),
            "yearly" => first.checked_add_months(chrono::Months::new(more * 12)),
            "weekdays" => {
                let (mut d, mut left) = (first, more);
                while left > 0 {
                    d += Duration::days(1);
                    if !matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
                        left -= 1;
                    }
                }
                Some(d)
            }
            _ => None,
        }?;
        Some(last.timestamp_millis() + 1000)
    });
    (kind.into(), until.or(counted))
}

/// The lines of the event: the repeating event itself rather than one changed day of it.
fn event(lines: &[String]) -> Option<&[String]> {
    let mut found: Option<&[String]> = None;
    let mut from = 0;
    while let Some(a) = lines[from..].iter().position(|l| l.trim().eq_ignore_ascii_case("BEGIN:VEVENT")).map(|i| i + from) {
        let b = lines[a..].iter().position(|l| l.trim().eq_ignore_ascii_case("END:VEVENT")).map_or(lines.len(), |i| i + a);
        let ev = &lines[a + 1..b];
        if !ev.iter().any(|l| l.to_ascii_uppercase().starts_with("RECURRENCE-ID")) {
            return Some(ev);
        }
        found = found.or(Some(ev));
        from = b;
    }
    found
}

/// The event's own lines, without the reminders inside it.
fn own<'a>(ev: &'a [String]) -> impl Iterator<Item = Prop<'a>> + 'a {
    let mut inside = false;
    ev.iter().filter_map(move |l| {
        let p = prop(l)?;
        match p.name.as_str() {
            "BEGIN" => inside = true,
            "END" => {
                inside = false;
                return None;
            }
            _ => {}
        }
        (!inside).then_some(p)
    })
}

fn is_link(s: &str) -> bool {
    s.starts_with("https://") && !s.contains(char::is_whitespace)
}

/// Reads an invitation; `mine` are the person's own addresses.
pub fn read(text: &str, mine: &[String]) -> Option<Invite> {
    let lines = unfold(text);
    let ev = event(&lines)?;
    let method = lines.iter().filter_map(|l| prop(l)).find(|p| p.name == "METHOD").map(|p| p.value.trim().to_ascii_lowercase()).unwrap_or_default();
    let mut i = Invite { method: if method.is_empty() { "publish".into() } else { method }, repeat: "none".into(), ..Default::default() };
    let (mut rule, mut len, mut end) = (String::new(), None, None);
    for p in own(ev) {
        match p.name.as_str() {
            "UID" => i.uid = p.value.trim().into(),
            "SEQUENCE" => i.sequence = p.value.trim().parse().unwrap_or(0),
            "SUMMARY" => i.title = plain(p.value),
            "LOCATION" => i.location = plain(p.value),
            "DESCRIPTION" => i.description = plain(p.value),
            "RECURRENCE-ID" => i.one_day = true,
            "RRULE" => rule = p.value.into(),
            "DURATION" => len = Some(duration(p.value)),
            "STATUS" if p.value.trim().eq_ignore_ascii_case("CANCELLED") => i.method = "cancel".into(),
            "DTSTART" => (i.start, i.all_day) = when(&p, &lines)?,
            "DTEND" => end = when(&p, &lines).map(|w| w.0),
            "X-GOOGLE-CONFERENCE" | "X-MICROSOFT-SKYPETEAMSMEETINGURL" | "X-MICROSOFT-ONLINEMEETINGEXTERNALLINK" if is_link(p.value.trim()) => i.join = p.value.trim().into(),
            "ORGANIZER" => i.organizer = Some(Person { name: plain(p.param("CN")), email: address(p.value), status: String::new() }),
            "ATTENDEE" if !matches!(p.param("CUTYPE").to_ascii_uppercase().as_str(), "ROOM" | "RESOURCE") => {
                i.people.push(Person { name: plain(p.param("CN")), email: address(p.value), status: status_of(p.param("PARTSTAT")) })
            }
            _ => {}
        }
    }
    if i.start == 0 {
        return None;
    }
    let usual = if i.all_day { 86_400_000 } else { len.unwrap_or(3_600_000) };
    i.end = end.filter(|e| *e >= i.start).unwrap_or(i.start + len.unwrap_or(usual));
    if i.all_day && i.end == i.start {
        i.end += 86_400_000;
    }
    if !rule.is_empty() && !i.one_day {
        (i.repeat, i.repeat_until) = repeat(&rule, i.start);
    }
    if i.join.is_empty() && is_link(&i.location) {
        i.join = i.location.clone();
    }
    if i.title.is_empty() {
        i.title = "(no title)".into();
    }
    if let Some(me) = i.people.iter().find(|p| mine.iter().any(|m| m.trim().eq_ignore_ascii_case(&p.email))) {
        (i.me, i.my_status) = (me.email.clone(), me.status.clone());
    }
    Some(i)
}

/// At most 75 bytes on a line; what follows starts with a space.
pub(crate) fn fold(line: &str, out: &mut String) {
    let mut room = 75;
    for c in line.chars() {
        if c.len_utf8() > room {
            out.push_str("\r\n ");
            room = 74;
        }
        out.push(c);
        room -= c.len_utf8();
    }
    out.push_str("\r\n");
}

/// The answer to an invitation: the event as it came, with only this person in it.
pub fn answer(text: &str, me: &str, name: &str, status: &str, now: DateTime<Utc>) -> R<Answer> {
    let (partstat, word, verb) = match status {
        "accepted" => ("ACCEPTED", "Accepted", "accepted"),
        "tentative" => ("TENTATIVE", "Maybe", "answered maybe to"),
        "declined" => ("DECLINED", "Declined", "declined"),
        _ => return Err(format!("'{status}' is not an answer. Choose accepted, tentative or declined.")),
    };
    let inv = read(text, &[me.to_string()]).ok_or("This invitation could not be read, so no answer was sent. You can reply by email instead.")?;
    let to = inv.organizer.map(|o| o.email).filter(|e| e.contains('@')).ok_or("This invitation doesn't say who organizes it, so there is nobody to answer.")?;
    let clean = |s: &str| s.chars().filter(|c| !c.is_control() && *c != '"').collect::<String>();
    let me = clean(if inv.me.is_empty() { me } else { &inv.me });
    let name = clean(name);
    let lines = unfold(text);
    let ev = event(&lines).ok_or("This invitation has no event in it.")?;
    let mut out = String::new();
    for l in ["BEGIN:VCALENDAR", "PRODID:-//MrBlizo//Tamurt//EN", "VERSION:2.0", "CALSCALE:GREGORIAN", "METHOD:REPLY"] {
        fold(l, &mut out);
    }
    let mut in_zone = false;
    for l in &lines {
        let l = l.trim_end();
        in_zone |= l.eq_ignore_ascii_case("BEGIN:VTIMEZONE");
        if in_zone {
            fold(l, &mut out);
        }
        in_zone &= !l.eq_ignore_ascii_case("END:VTIMEZONE");
    }
    fold("BEGIN:VEVENT", &mut out);
    let mut inside = false;
    for l in ev {
        let key = prop(l).map(|p| p.name).unwrap_or_default();
        inside |= key == "BEGIN";
        if !inside && matches!(key.as_str(), "UID" | "SEQUENCE" | "RECURRENCE-ID" | "DTSTART" | "DTEND" | "DURATION" | "SUMMARY" | "ORGANIZER") {
            fold(l.trim_end(), &mut out);
        }
        inside &= key != "END";
    }
    fold(&format!("DTSTAMP:{}", now.format("%Y%m%dT%H%M%SZ")), &mut out);
    fold(&format!("ATTENDEE;PARTSTAT={partstat};CN=\"{}\":mailto:{me}", if name.is_empty() { &me } else { &name }), &mut out);
    fold("END:VEVENT", &mut out);
    fold("END:VCALENDAR", &mut out);
    let title = clean(&inv.title.replace('\n', " "));
    Ok(Answer { to, subject: format!("{word}: {title}"), text: format!("{} has {verb} this invitation: {title}", if name.is_empty() { &me } else { &name }), calendar: out })
}

fn attachment_text(state: &State<AppState>, id: i64) -> R<String> {
    let c = db::open(&state.db_path)?;
    let data: Vec<u8> = c.query_row("SELECT data FROM attachments WHERE id=?1", [id], |r| r.get(0)).map_err(db::err)?;
    Ok(String::from_utf8_lossy(&data).into_owned())
}

#[tauri::command(async)]
pub fn read_invite(state: State<AppState>, id: i64, mine: Vec<String>) -> R<Option<Invite>> {
    Ok(read(&attachment_text(&state, id)?, &mine))
}

#[tauri::command(async)]
pub fn invite_answer(state: State<AppState>, id: i64, me: String, name: String, status: String) -> R<Answer> {
    answer(&attachment_text(&state, id)?, &me, &name, &status, Utc::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOGLE: &str = "BEGIN:VCALENDAR\r\nPRODID:-//Google Inc//Google Calendar 70.9054//EN\r\nVERSION:2.0\r\nCALSCALE:GREGORIAN\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nDTSTART:20270112T090000Z\r\nDTEND:20270112T100000Z\r\nDTSTAMP:20261223T101500Z\r\nORGANIZER;CN=Sara Keller:mailto:sara@example.com\r\nUID:abc123@google.com\r\nATTENDEE;CUTYPE=INDIVIDUAL;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=\r\n TRUE;CN=\"Tom: the baker\";X-NUM-GUESTS=0:mailto:Tom@Example.com\r\nATTENDEE;PARTSTAT=ACCEPTED;CN=Sara Keller:mailto:sara@example.com\r\nATTENDEE;CUTYPE=RESOURCE;CN=Room 204:mailto:room@example.com\r\nX-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\r\nSEQUENCE:2\r\nLOCATION:Room 204\\, 2nd floor\r\nDESCRIPTION:Bring:\\n- the plan\\n- coffee\r\nSUMMARY:Planning\\; week 2\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:This is a reminder\r\nTRIGGER:-P0DT0H10M0S\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    fn utc(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        Utc.with_ymd_and_hms(y, m, d, h, min, 0).unwrap().timestamp_millis()
    }

    fn outlook(zone: &str, start: &str, rule: &str) -> String {
        format!("BEGIN:VCALENDAR\nMETHOD:REQUEST\nPRODID:Microsoft Exchange Server 2010\nVERSION:2.0\nBEGIN:VTIMEZONE\nTZID:{zone}\nBEGIN:STANDARD\nDTSTART:16010101T030000\nTZOFFSETFROM:+0200\nTZOFFSETTO:+0100\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=10\nEND:STANDARD\nBEGIN:DAYLIGHT\nDTSTART:16010101T020000\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0200\nEND:DAYLIGHT\nEND:VTIMEZONE\nBEGIN:VEVENT\nORGANIZER;CN=Nadia:mailto:nadia@example.com\nATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE;CN=Me:mailto:me@example.com\nUID:040000008200E00074C5B7101A82E008\nSUMMARY;LANGUAGE=en-US:Weekly\nDTSTART;TZID={zone}:{start}\nDURATION:PT1H30M\n{rule}SEQUENCE:0\nEND:VEVENT\nEND:VCALENDAR\n")
    }

    #[test]
    fn an_invitation_from_google_is_read() {
        let i = read(GOOGLE, &["other@example.com".into(), "tom@example.com".into()]).unwrap();
        assert_eq!((i.method.as_str(), i.uid.as_str(), i.sequence), ("request", "abc123@google.com", 2));
        assert_eq!((i.start, i.end, i.all_day), (utc(2027, 1, 12, 9, 0), utc(2027, 1, 12, 10, 0), false));
        assert_eq!((i.title.as_str(), i.location.as_str()), ("Planning; week 2", "Room 204, 2nd floor"));
        assert_eq!(i.description, "Bring:\n- the plan\n- coffee", "the reminder's text is not the event's");
        assert_eq!(i.join, "https://meet.google.com/abc-defg-hij");
        assert_eq!(i.organizer.unwrap().email, "sara@example.com");
        assert_eq!(i.people.len(), 2, "rooms are not people");
        assert_eq!(i.people[0].name, "Tom: the baker");
        assert_eq!((i.me.as_str(), i.my_status.as_str(), i.people[1].status.as_str()), ("Tom@Example.com", "", "accepted"));
    }

    #[test]
    fn times_are_read_in_the_zone_of_the_file() {
        let start = |z: &str, s: &str| read(&outlook(z, s, ""), &[]).unwrap().start;
        assert_eq!(start("W. Europe Standard Time", "20270112T100000"), utc(2027, 1, 12, 9, 0), "winter");
        assert_eq!(start("W. Europe Standard Time", "20270712T100000"), utc(2027, 7, 12, 8, 0), "summer");
        assert_eq!(start("America/New_York", "20270712T100000"), utc(2027, 7, 12, 14, 0));
        assert_eq!(start("/mozilla.org/20050126_1/Europe/Zurich", "20270712T100000"), utc(2027, 7, 12, 8, 0));
        assert_eq!(start("Customized Time Zone", "20270112T100000"), utc(2027, 1, 12, 9, 0), "from the file's own rules");
        assert_eq!(start("Europe/Zurich", "20270328T023000"), utc(2027, 3, 28, 1, 30), "a time that spring skips");
        let i = read(&outlook("Europe/Zurich", "20270112T100000", ""), &[]).unwrap();
        assert_eq!(i.end - i.start, 90 * 60_000, "a length instead of an end");
        let day = read("BEGIN:VEVENT\nUID:1\nDTSTART;VALUE=DATE:20270112\nSUMMARY:Off\nEND:VEVENT", &[]).unwrap();
        assert!(day.all_day && day.method == "publish" && day.end - day.start > 80_000_000);
    }

    #[test]
    fn repeats_become_tamurts_or_say_that_they_can_not() {
        let r = |rule: &str| {
            let i = read(&outlook("UTC", "20270112T100000", &format!("RRULE:{rule}\n")), &[]).unwrap();
            (i.repeat, i.repeat_until.map(|u| (u - i.start) / 86_400_000))
        };
        assert_eq!(r("FREQ=WEEKLY;INTERVAL=1;BYDAY=TU;WKST=MO"), ("weekly".into(), None));
        assert_eq!(r("FREQ=WEEKLY;COUNT=3;BYDAY=TU"), ("weekly".into(), Some(14)));
        assert_eq!(r("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;COUNT=5"), ("weekdays".into(), Some(6)), "over a weekend");
        assert_eq!(r("FREQ=DAILY;UNTIL=20270115T100000Z"), ("daily".into(), Some(3)));
        assert_eq!(r("FREQ=MONTHLY;BYMONTHDAY=12").0, "monthly");
        assert_eq!(r("FREQ=YEARLY;BYMONTH=1;BYMONTHDAY=12").0, "yearly");
        for odd in ["FREQ=WEEKLY;INTERVAL=2;BYDAY=TU", "FREQ=WEEKLY;BYDAY=TU,TH", "FREQ=MONTHLY;BYDAY=2TU", "FREQ=MONTHLY;BYMONTHDAY=-1", "FREQ=HOURLY"] {
            assert_eq!(r(odd).0, "other", "{odd}");
        }
    }

    #[test]
    fn an_answer_says_who_and_what() {
        let a = answer(GOOGLE, "tom@example.com", "Tom \"T\"\r\nBcc: x@y.z", "accepted", Utc.with_ymd_and_hms(2026, 12, 23, 12, 0, 0).unwrap()).unwrap();
        assert_eq!((a.to.as_str(), a.subject.as_str()), ("sara@example.com", "Accepted: Planning; week 2"));
        assert!(a.calendar.lines().all(|l| l.len() <= 75), "folded");
        let flat = unfold(&a.calendar);
        for want in ["METHOD:REPLY", "UID:abc123@google.com", "SEQUENCE:2", "DTSTAMP:20261223T120000Z", "DTSTART:20270112T090000Z", "ORGANIZER;CN=Sara Keller:mailto:sara@example.com"] {
            assert!(flat.iter().any(|l| l == want), "{want}");
        }
        let who: Vec<&String> = flat.iter().filter(|l| l.starts_with("ATTENDEE")).collect();
        assert_eq!(who, ["ATTENDEE;PARTSTAT=ACCEPTED;CN=\"Tom TBcc: x@y.z\":mailto:Tom@Example.com"], "only this person, on one line");
        assert!(!a.calendar.contains("VALARM"));
        // what we write, we can read
        let back = read(&a.calendar, &[]).unwrap();
        assert_eq!((back.method.as_str(), back.people[0].status.as_str(), back.start), ("reply", "accepted", utc(2027, 1, 12, 9, 0)));
        let z = answer(&outlook("W. Europe Standard Time", "20270112T100000", ""), "me@example.com", "Me", "declined", Utc::now()).unwrap();
        assert!(z.calendar.contains("BEGIN:VTIMEZONE") && z.calendar.contains("PARTSTAT=DECLINED"));
        assert!(answer(GOOGLE, "tom@example.com", "Tom", "perhaps", Utc::now()).is_err());
        assert!(answer("BEGIN:VEVENT\nUID:1\nDTSTART:20270112T090000Z\nEND:VEVENT", "a@b.c", "", "accepted", Utc::now()).is_err(), "nobody to answer");
    }

    #[test]
    fn broken_files_do_no_harm() {
        for t in ["", "BEGIN:VEVENT", "BEGIN:VEVENT\nDTSTART:99999999T999999Z\nEND:VEVENT", "BEGIN:VEVENT\nDTSTART;TZID=é:2027\nEND:VEVENT", " \n:\n;=:\nBEGIN:VEVENT\nDTSTART:20270112T090000Z\nDURATION:P999999999999W\nRRULE:FREQ=DAILY;COUNT=4999999\nORGANIZER:é\nEND:VEVENT", "BEGIN:VTIMEZONE\nTZID:X\nTZOFFSETTO:é\nEND:VTIMEZONE\nBEGIN:VEVENT\nDTSTART;TZID=X:20270112T090000\nEND:VEVENT"] {
            let _ = read(t, &[]);
            let _ = answer(t, "a@b.c", "", "accepted", Utc::now());
        }
        let c = read(&GOOGLE.replace("METHOD:REQUEST", "METHOD:CANCEL"), &[]).unwrap();
        assert_eq!(c.method, "cancel");
    }

    #[test]
    fn the_email_carries_the_answer_where_calendars_look() {
        let a = answer(GOOGLE, "tom@example.com", "Tom", "tentative", Utc::now()).unwrap();
        let mail = crate::send::build_lettre(&crate::send::Outgoing { from: "Tom <tom@example.com>".into(), to: vec![a.to.clone()], subject: a.subject.clone(), text: a.text.clone(), calendar: a.calendar.clone(), ..Default::default() }).unwrap();
        let raw = mail.formatted();
        let text = String::from_utf8_lossy(&raw).into_owned();
        assert!(text.contains("multipart/alternative") && text.contains("text/calendar; charset=utf-8; method=REPLY"), "{text}");
        // and Tamurt finds the calendar part of such an email, like the ones Google and Outlook send
        let back = crate::net::parse_raw(&raw, 1, 1).unwrap();
        let cal = back.attachments.iter().find(|x| x.1 == "text/calendar").expect("the calendar part is an attachment");
        assert_eq!(read(&String::from_utf8_lossy(&cal.2), &[]).unwrap().people[0].status, "tentative");
        assert!(back.body_text.contains("answered maybe"));
    }
}
