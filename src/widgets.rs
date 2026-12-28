//! What Tamurt's widgets on Android's home screen show (Widgets.kt), as one JSON text:
//! what comes next, unread mail, the newest email and a note. With the app lock on, only
//! the date and the number of unread emails leave Tamurt.

use crate::db::{self, err, Record, R};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const DAY: i64 = 86_400_000;
// the interface's colours for a face without a picture (ui/src/util.ts avatarColor)
const FACES: [&str; 8] = ["#0e7c86", "#2f6fd6", "#8a4fd1", "#c2410c", "#2e9e4f", "#b4237a", "#5b6b7f", "#a16207"];

fn face(name: &str) -> &'static str {
    let mut h: u32 = 0;
    for ch in name.chars() {
        h = h.wrapping_mul(31).wrapping_add(ch.encode_utf16(&mut [0; 2])[0] as u32);
    }
    FACES[h as usize % FACES.len()]
}

fn initials(name: &str) -> String {
    let base = name.split('@').next().unwrap_or("");
    let clean: String = base.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let p: Vec<&str> = clean.split_whitespace().collect();
    let first = |w: Option<&&str>| w.and_then(|w| w.chars().next()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    match p.len() {
        0 => "?".into(),
        1 => first(p.first()),
        _ => first(p.first()) + &first(p.last()),
    }
}

/// "Tom" for Tom Keller; names that aren't two plain words stay whole.
fn short(name: &str) -> String {
    let w: Vec<&str> = name.split_whitespace().collect();
    match w[..] {
        [a, b] if a.chars().chain(b.chars()).all(|c| c.is_alphabetic() || c == '-' || c == '\'') => a.into(),
        _ => name.trim().into(),
    }
}

/// "Tom, Lina and one more"
fn people(names: &[String], unread: i64) -> String {
    let shown = names.len().min(2);
    let list = names[..shown].join(", ");
    match unread - shown as i64 {
        _ if shown == 0 => String::new(),
        n if n <= 0 && shown == 2 => format!("{} and {}", names[0], names[1]),
        n if n <= 0 => list,
        1 => format!("{list} and one more"),
        n => format!("{list} and {n} more"),
    }
}

/// The next events from `now` to the end of the day after next, the earliest first.
fn next_events(c: &Connection, now: i64, today: i64, most: usize) -> R<Vec<Value>> {
    let hidden: HashSet<i64> = db::records(c, "calendar")?.iter().filter(|r| r.data["visible"].as_bool() == Some(false)).map(|r| r.id).collect();
    let events = db::records(c, "event")?;
    // days that were changed stand as events of their own
    let mut moved: HashMap<i64, HashSet<i64>> = HashMap::new();
    for e in &events {
        if let (Some(m), Some(o)) = (e.data["partOf"].as_i64(), e.data["origStart"].as_i64()) {
            moved.entry(m).or_default().insert(o);
        }
    }
    let (mut out, mut seen) = (vec![], HashSet::new());
    for e in events.iter().filter(|e| !hidden.contains(&e.parent_id) && e.data["status"].as_str() != Some("cancelled")) {
        let d = &e.data;
        let start = d["start"].as_i64().unwrap_or(0);
        let len = (d["end"].as_i64().unwrap_or(start) - start).max(0);
        let all_day = d["allDay"].as_bool().unwrap_or(false);
        for s in crate::remind::starts(d, today.min(now - len), today + 3 * DAY) {
            // a day-long event counts until its day is over
            let over = if all_day { s + len.max(DAY) <= now } else { s + len.max(60_000) <= now };
            let title = d["title"].as_str().unwrap_or("").trim();
            if over || moved.get(&e.id).is_some_and(|m| m.contains(&s)) || !seen.insert((s, title.to_lowercase())) {
                continue;
            }
            let place = d["location"].as_str().unwrap_or("").trim();
            let online = !d["join"].as_str().unwrap_or("").is_empty() || crate::remind::join_link(&[place, d["description"].as_str().unwrap_or("")]).is_some();
            let place = if place.contains("://") || (place.is_empty() && online) { if online { "Video call" } else { "" } } else { place };
            out.push(json!({ "at": s, "allDay": all_day, "title": if title.is_empty() { "Event" } else { title }, "place": place }));
        }
    }
    // what lasts all day stands after what has a time on the same day
    out.sort_by_key(|e| (if e["allDay"] == true { e["at"].as_i64().unwrap_or(0).max(today) + DAY - 1 } else { e["at"].as_i64().unwrap_or(0) }, e["title"].to_string()));
    out.truncate(most);
    Ok(out)
}

/// `today`: when the day of `now` began, on this phone's clock.
pub fn content(c: &Connection, now: i64, today: i64) -> R<Value> {
    build(c, now, today, 3)
}

/// The same with every event of the day, for the overview in the morning (remind.rs).
pub fn day(c: &Connection, now: i64, today: i64) -> R<Value> {
    build(c, now, today, 200)
}

fn build(c: &Connection, now: i64, today: i64, most: usize) -> R<Value> {
    let locked = db::setting_bool(c, "lock.enabled", false) && db::get_setting(c, "lock.pinHash").is_some();
    const INBOX: &str = "FROM messages m JOIN folders f ON f.id=m.folder_id WHERE f.role='inbox' AND m.snooze_until=0";
    let unread: i64 = c.query_row(&format!("SELECT COUNT(*) {INBOX} AND m.is_read=0"), [], |r| r.get(0)).map_err(err)?;
    if locked {
        return Ok(json!({ "locked": true, "unread": unread, "today": today }));
    }
    let name = |n: String, a: String| if n.trim().is_empty() { a.split('@').next().unwrap_or("").to_string() } else { n.trim().to_string() };
    let mut st = c.prepare(&format!("SELECT m.from_name, m.from_addr {INBOX} AND m.is_read=0 ORDER BY m.date DESC LIMIT 30")).map_err(err)?;
    let mut names: Vec<String> = vec![];
    for who in st.query_map([], |r| Ok(short(&name(r.get(0)?, r.get(1)?)))).map_err(err)?.flatten() {
        if !who.is_empty() && !names.contains(&who) {
            names.push(who);
        }
    }
    use rusqlite::OptionalExtension;
    let mail = c
        .query_row(&format!("SELECT m.id, m.from_name, m.from_addr, m.subject, m.date, m.is_read {INBOX} ORDER BY m.date DESC LIMIT 1"), [], |r| {
            let who = name(r.get(1)?, r.get(2)?);
            let subject: String = r.get(3)?;
            Ok(json!({ "id": r.get::<_, i64>(0)?, "face": face(&who), "initials": initials(&who), "name": who, "subject": if subject.trim().is_empty() { "(no subject)" } else { subject.trim() }, "at": r.get::<_, i64>(4)?, "read": r.get::<_, i64>(5)? != 0 }))
        })
        .optional()
        .map_err(err)?;
    let mut open: Vec<Record> = db::records(c, "task")?.into_iter().filter(|t| t.data["completed"].as_bool() != Some(true)).collect();
    let due = |t: &Record| t.data["due"].as_i64().filter(|d| *d > 0);
    let tasks = open.iter().filter(|t| due(t).is_some_and(|d| d < today + DAY)).count();
    // what is due comes first; without a day, the important ones
    open.sort_by_key(|t| (due(t).unwrap_or(i64::MAX), t.data["priority"].as_i64().filter(|p| *p > 0).unwrap_or(5), t.id));
    let todo: Vec<Value> = open.iter().take(6).map(|t| json!({ "id": t.id, "title": t.data["title"].as_str().unwrap_or("Task"), "due": due(t).unwrap_or(0) })).collect();
    let notes = crate::notes::list(c)?;
    let live = || notes.iter().filter(|n| n["deleted"].is_null() && n["links"].as_array().is_none_or(|l| l.is_empty() || n["pinned"] == true));
    let note = live().find(|n| n["pinned"] == true).or_else(|| live().next()).map(|n| {
        let s = |k: &str| n[k].as_str().unwrap_or("").trim().to_string();
        let mut lines = s("text").lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect::<Vec<_>>();
        let title = if s("title").is_empty() && !lines.is_empty() { lines.remove(0) } else { s("title") };
        json!({ "sid": s("sid"), "title": if title.is_empty() { "Note" } else { &title }, "text": lines.join("\n").chars().take(240).collect::<String>(), "pinned": n["pinned"] == true })
    });
    Ok(json!({ "locked": false, "today": today, "unread": unread, "names": people(&names, unread), "mail": mail, "events": next_events(c, now, today, most)?, "tasks": tasks, "open": open.len(), "todo": todo, "note": note }))
}

/// Ticks a task off, with its open parts; false when it is gone or done already.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn tick_task(c: &Connection, id: i64) -> R<bool> {
    let all = db::records(c, "task")?;
    let Some(t) = all.iter().find(|t| t.id == id && t.data["completed"].as_bool() != Some(true)) else { return Ok(false) };
    let uid = t.data["uid"].as_str().unwrap_or("");
    let parts = all.iter().filter(|k| !uid.is_empty() && k.parent_id == t.parent_id && k.data["parentUid"].as_str() == Some(uid) && k.data["completed"].as_bool() != Some(true));
    for r in std::iter::once(t).chain(parts) {
        let mut r = r.clone();
        r.data["completed"] = json!(true);
        r.data["percent"] = json!(100);
        r.data["completedAt"] = json!(db::now_ms());
        let id = db::save_record(c, &r)?;
        crate::calsync::note_saved(c, id);
    }
    Ok(true)
}

/// The same with this device's clock, for Widgets.kt.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn text(path: &std::path::Path) -> R<String> {
    use chrono::{Local, TimeZone};
    let now = Local::now();
    let today = now.date_naive().and_hms_opt(0, 0, 0).and_then(|d| Local.from_local_datetime(&d).earliest()).map_or(now.timestamp_millis(), |d| d.timestamp_millis());
    Ok(content(&db::open(path)?, now.timestamp_millis(), today)?.to_string())
}

/// Settings > Home screen widgets.
#[tauri::command]
pub fn add_widget(kind: String) -> R<()> {
    #[cfg(target_os = "android")]
    if crate::android::add_widget(&kind)? {
        return Ok(());
    }
    let _ = kind;
    Err("This home screen can't add it from here. Hold an empty place on the home screen, choose Widgets, then Tamurt.".into())
}

/// While Tamurt runs: the widgets are drawn again when what they show has changed.
#[cfg(target_os = "android")]
pub fn tick(c: &Connection) {
    use std::sync::Mutex;
    static LAST: Mutex<(u32, String)> = Mutex::new((0, String::new()));
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    last.0 += 1;
    if last.0 % 8 != 1 || !crate::android::has_widgets() {
        return;
    }
    let Some(path) = c.path().filter(|p| !p.is_empty()) else { return };
    match text(std::path::Path::new(path)) {
        Ok(now) if now != last.1 => {
            if crate::android::draw_widgets(&now).is_ok() {
                last.1 = now;
            }
        }
        Err(e) => eprintln!("widgets: {e}"),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: i64 = 1_799_276_400_000; // a midnight
    const H: i64 = 3_600_000;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute_batch(
            "INSERT INTO accounts(id,name,email,kind) VALUES(1,'a','me@example.com','imap');
             INSERT INTO folders(id,account_id,name,role) VALUES(1,1,'Inbox','inbox'),(2,1,'Junk','junk');",
        )
        .unwrap();
        c
    }
    fn mail(c: &Connection, folder: i64, name: &str, addr: &str, subject: &str, at: i64, read: bool) {
        c.execute("INSERT INTO messages(folder_id,account_id,from_name,from_addr,subject,date,is_read) VALUES(?1,1,?2,?3,?4,?5,?6)", rusqlite::params![folder, name, addr, subject, at, read]).unwrap();
    }
    fn rec(c: &Connection, kind: &str, parent: i64, data: Value) -> i64 {
        db::save_record(c, &db::Record { id: 0, kind: kind.into(), parent_id: parent, data }).unwrap()
    }

    #[test]
    fn unread_and_newest_mail() {
        let c = db();
        let v = content(&c, TODAY + 9 * H, TODAY).unwrap();
        assert_eq!((v["unread"].as_i64(), v["names"].as_str(), v["mail"].is_null(), v["note"].is_null()), (Some(0), Some(""), true, true));
        mail(&c, 1, "Lina Moreau", "lina@example.com", "Weekend", TODAY + H, false);
        assert_eq!(content(&c, TODAY + 9 * H, TODAY).unwrap()["names"], "Lina");
        mail(&c, 1, "", "news@example.org", "  ", TODAY + 2 * H, false);
        mail(&c, 1, "Tom Keller", "tom@example.com", "Q1 roadmap", TODAY + 3 * H, false);
        mail(&c, 1, "Tom Keller", "tom@example.com", "Read one", TODAY - H, true);
        mail(&c, 2, "Spam Er", "x@example.com", "Junk is left out", TODAY + 8 * H, false);
        let v = content(&c, TODAY + 9 * H, TODAY).unwrap();
        assert_eq!((v["unread"].as_i64(), v["names"].as_str()), (Some(3), Some("Tom, news and one more")));
        assert_eq!((v["mail"]["name"].as_str(), v["mail"]["subject"].as_str(), v["mail"]["initials"].as_str()), (Some("Tom Keller"), Some("Q1 roadmap"), Some("TK")));
        assert_eq!(people(&["Tom".into(), "Lina".into()], 2), "Tom and Lina");
        assert_eq!((short("University of Bern").as_str(), short("Miles & More").as_str()), ("University of Bern", "Miles & More"));
        // the same colour as in the app (avatarColor in util.ts)
        assert_eq!(face("Tom Keller"), "#b4237a");
    }

    #[test]
    fn what_comes_next() {
        let c = db();
        let shown = rec(&c, "calendar", 0, json!({ "name": "a", "visible": true }));
        let hidden = rec(&c, "calendar", 0, json!({ "name": "b", "visible": false }));
        let ev = |cal: i64, title: &str, from: i64, to: i64, more: Value| {
            let mut d = json!({ "title": title, "start": TODAY + from, "end": TODAY + to, "repeat": "none" });
            for (k, x) in more.as_object().unwrap() {
                d[k] = x.clone();
            }
            rec(&c, "event", cal, d)
        };
        ev(shown, "Over", 7 * H, 8 * H, json!({}));
        ev(shown, "Running", 8 * H, 10 * H, json!({ "location": "Room 204" }));
        ev(shown, "Holiday", 0, DAY, json!({ "allDay": true }));
        ev(shown, "Review", 14 * H, 15 * H, json!({ "location": "https://meet.google.com/abc-defg-hij" }));
        ev(shown, "Off", 13 * H, 14 * H, json!({ "status": "cancelled" }));
        ev(hidden, "Hidden", 12 * H, 13 * H, json!({}));
        let daily = ev(shown, "Daily", 11 * H - 5 * DAY, 12 * H - 5 * DAY, json!({ "repeat": "daily" }));
        ev(shown, "Daily moved", 16 * H, 17 * H, json!({ "partOf": daily, "origStart": TODAY + 11 * H }));
        let v = content(&c, TODAY + 9 * H, TODAY).unwrap();
        let t: Vec<&str> = v["events"].as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap()).collect();
        assert_eq!(t, ["Running", "Review", "Daily moved"]);
        assert_eq!((v["events"][0]["place"].as_str(), v["events"][1]["place"].as_str()), (Some("Room 204"), Some("Video call")));
        let late = content(&c, TODAY + 20 * H, TODAY).unwrap();
        assert_eq!((late["events"][0]["title"].as_str(), late["events"][1]["title"].as_str()), (Some("Holiday"), Some("Daily")), "then tomorrow");
        for (due, done) in [(TODAY + 17 * H, false), (TODAY - DAY, false), (TODAY + 17 * H, true), (TODAY + 2 * DAY, false)] {
            rec(&c, "task", 0, json!({ "title": "x", "due": due, "completed": done }));
        }
        assert_eq!(content(&c, TODAY + 9 * H, TODAY).unwrap()["tasks"], 2);
    }

    #[test]
    fn tasks_are_listed_and_ticked() {
        let c = db();
        let t = |title: &str, due: i64, more: Value| {
            let mut d = json!({ "title": title, "due": if due == 0 { Value::Null } else { json!(due) }, "completed": false, "percent": 0, "priority": 5 });
            for (k, x) in more.as_object().unwrap() {
                d[k] = x.clone();
            }
            rec(&c, "task", 0, d)
        };
        t("Some day", 0, json!({}));
        t("Important", 0, json!({ "priority": 1 }));
        t("Friday", TODAY + 2 * DAY, json!({}));
        let draft = t("Draft", TODAY + 17 * H, json!({ "uid": "u1" }));
        t("Late", TODAY - DAY, json!({}));
        t("Read it once more", 0, json!({ "parentUid": "u1" }));
        let v = content(&c, TODAY + 9 * H, TODAY).unwrap();
        let names = |v: &Value| v["todo"].as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(&v), ["Late", "Draft", "Friday", "Important", "Some day", "Read it once more"]);
        assert_eq!((v["tasks"].as_i64(), v["open"].as_i64()), (Some(2), Some(6)));
        assert!(tick_task(&c, draft).unwrap() && !tick_task(&c, draft).unwrap() && !tick_task(&c, 9999).unwrap());
        assert_eq!(names(&content(&c, TODAY, TODAY).unwrap()), ["Late", "Friday", "Important", "Some day"], "its part goes with it");
    }

    #[test]
    fn the_pinned_note_and_the_lock() {
        let c = db();
        let n = |title: &str, text: &str, pinned: bool, updated: i64, more: Value| {
            let mut d = json!({ "sid": format!("s{updated}"), "title": title, "text": text, "pinned": pinned, "updated": updated, "links": [], "deleted": null });
            for (k, x) in more.as_object().unwrap() {
                d[k] = x.clone();
            }
            rec(&c, "page", 0, d)
        };
        n("", "Milk\nBread", false, 1, json!({}));
        assert_eq!(content(&c, TODAY, TODAY).unwrap()["note"], json!({ "sid": "s1", "title": "Milk", "text": "Bread", "pinned": false }));
        n("Moving in", "Bring the contract\n\nand one photo", true, 2, json!({}));
        n("Newer", "", false, 3, json!({}));
        n("Gone", "", true, 4, json!({ "deleted": 5 }));
        let v = content(&c, TODAY, TODAY).unwrap();
        assert_eq!((v["note"]["title"].as_str(), v["note"]["text"].as_str()), (Some("Moving in"), Some("Bring the contract\nand one photo")));
        mail(&c, 1, "Tom Keller", "tom@example.com", "Secret", TODAY, false);
        db::set_setting(&c, "lock.enabled", &json!(true)).unwrap();
        db::set_setting(&c, "lock.pinHash", &json!("x")).unwrap();
        let v = content(&c, TODAY, TODAY).unwrap();
        assert_eq!(v, json!({ "locked": true, "unread": 1, "today": TODAY }), "nothing private leaves a locked Tamurt");
    }
}
