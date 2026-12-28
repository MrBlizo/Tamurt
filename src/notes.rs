//! Notes: a page of their own beside Mail, Calendar, Contacts and Tasks.
//!
//! A note is a "page" record. It is known by its `sid` on every device, and travels with the
//! settings (setsync.rs), encrypted in a hidden folder of the person's own mailbox. Its pictures
//! are kept once each in `note_pics` and lie in the mailbox as encrypted emails of their own, so
//! that changing a word doesn't send every picture again.
//!
//! Nothing that was written is lost: two devices that changed the same text both keep theirs.

use crate::db::{self, err, Record, R};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use tauri::State;

pub const KIND: &str = "page";
const DAY: i64 = 86_400_000;
/// A deleted note can be brought back for this long.
const KEPT: i64 = 30 * DAY;
/// A picture no note shows any more goes later still: a note that was undone may need it.
const PICTURES_KEPT: i64 = 45 * DAY;
const LARGEST: usize = 8 * 1024 * 1024;
/// What belongs together as "the text": both sides changed it means both are kept.
const TEXT: [&str; 4] = ["title", "html", "text", "updated"];

pub fn migrate(c: &Connection) -> R<()> {
    // `sent`: it is in the mailbox; `seen`: when a note last showed it
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS note_pics (hash TEXT PRIMARY KEY, mime TEXT NOT NULL, data BLOB NOT NULL, sent INTEGER NOT NULL DEFAULT 0, seen INTEGER NOT NULL DEFAULT 0);",
    )
    .map_err(err)
}

pub(crate) fn hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    h.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect()
}

fn text_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

pub fn find(c: &Connection, sid: &str) -> R<Option<Record>> {
    if sid.is_empty() {
        return Ok(None);
    }
    c.query_row("SELECT id,parent_id,data FROM records WHERE kind=?1 AND json_extract(data,'$.sid')=?2", params![KIND, sid], |r| {
        Ok(Record { id: r.get(0)?, kind: KIND.into(), parent_id: r.get(1)?, data: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(Value::Null) })
    })
    .optional()
    .map_err(err)
}

// ---------------------------------------------------------------- the notes on emails from before 2.1

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Notes on emails (up to 2.0) become notes of the new kind, linked to their email. The old one
/// stays, marked, so a device that has no 2.1 yet still shows it. Every device makes the same
/// note of it, so moving in on two devices makes one.
pub fn move_in(c: &Connection) -> R<()> {
    for mut r in db::records(c, "note")? {
        let (mid, text) = (text_of(&r.data, "messageId").to_string(), text_of(&r.data, "text").trim().to_string());
        let sid = hash(&[&mid, &text]);
        if text.is_empty() || r.data["moved"].as_str() == Some(&sid) {
            continue;
        }
        if find(c, &sid)?.is_none() {
            let at = r.data["updated"].as_i64().unwrap_or(0);
            let subject = text_of(&r.data, "subject");
            let first = text.lines().next().unwrap_or("").trim();
            // one short line is the title; a longer text keeps every word in the note
            let (title, body) = if first.chars().count() <= 80 { (first.to_string(), text[text.lines().next().unwrap_or("").len()..].trim().to_string()) } else { (String::new(), text.clone()) };
            let html: String = body.lines().map(|l| if l.trim().is_empty() { "<div><br></div>".into() } else { format!("<div>{}</div>", escape(l)) }).collect();
            db::save_record(c, &Record { id: 0, kind: KIND.into(), parent_id: 0, data: json!({
                "sid": sid, "title": title, "html": html, "text": body, "tags": [], "pinned": false, "created": at, "updated": at, "rev": at,
                "links": [{"kind": "mail", "id": mid, "title": subject}],
            }) })?;
        }
        r.data["moved"] = json!(sid);
        db::save_record(c, &r)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- reading and writing

pub fn list(c: &Connection) -> R<Vec<Value>> {
    let mut v: Vec<Value> = db::records(c, KIND)?.into_iter().map(|r| r.data).filter(|d| d["sid"].is_string()).collect();
    v.sort_by_key(|d| -d["updated"].as_i64().unwrap_or(0));
    Ok(v)
}

/// Whether two versions say the same.
fn same_text(a: &Value, b: &Value) -> bool {
    text_of(a, "title") == text_of(b, "title") && text_of(a, "html") == text_of(b, "html")
}

/// The version that lost, as a note of its own. Every device makes the same one of it.
pub fn other_version(v: &Value) -> Value {
    let mut o = v.clone();
    o["sid"] = json!(hash(&["other version", text_of(v, "sid"), text_of(v, "title"), text_of(v, "html")]));
    let t = text_of(v, "title").trim();
    o["title"] = json!(if t.is_empty() { "Other version".into() } else { format!("{t} (other version)") });
    // it was about the same day and the same place in the list; it must not ring twice
    o["remind"] = Value::Null;
    o["pinned"] = json!(false);
    o
}

/// Saves a note. `base` is the `rev` the editor started from: if the note was changed since (on
/// another device), what is stored is kept as a note of its own and not written over.
pub fn save(c: &Connection, mut note: Value, base: i64, now: i64) -> R<Value> {
    if !note.is_object() {
        return Err("This note could not be saved: it is empty.".into());
    }
    if text_of(&note, "sid").is_empty() {
        note["sid"] = json!(format!("{:016x}{:08x}", rand::random::<u64>(), rand::random::<u32>()));
    }
    let old = find(c, text_of(&note, "sid"))?;
    let tx = c.unchecked_transaction().map_err(err)?;
    if let Some(o) = &old {
        if o.data["rev"].as_i64().unwrap_or(0) != base && !same_text(&o.data, &note) && o.data["deleted"].is_null() {
            keep_other(&tx, &o.data)?;
        }
    }
    note["rev"] = json!(now.max(old.as_ref().map_or(0, |o| o.data["rev"].as_i64().unwrap_or(0) + 1)));
    if note["created"].as_i64().is_none() {
        note["created"] = json!(now);
    }
    if old.as_ref().is_none_or(|o| !same_text(&o.data, &note)) {
        note["updated"] = json!(now);
    }
    db::save_record(&tx, &Record { id: old.map_or(0, |o| o.id), kind: KIND.into(), parent_id: 0, data: note.clone() })?;
    tx.commit().map_err(err)?;
    Ok(note)
}

fn keep_other(c: &Connection, v: &Value) -> R<()> {
    let o = other_version(v);
    if find(c, text_of(&o, "sid"))?.is_none() {
        db::save_record(c, &Record { id: 0, kind: KIND.into(), parent_id: 0, data: o })?;
    }
    Ok(())
}

pub fn erase(c: &Connection, sids: &[String]) -> R<()> {
    for s in sids {
        c.execute("DELETE FROM records WHERE kind=?1 AND json_extract(data,'$.sid')=?2", params![KIND, s]).map_err(err)?;
    }
    Ok(())
}

/// Deleted notes and pictures that nobody can want any more.
pub fn sweep(c: &Connection, now: i64) -> R<bool> {
    let n = c.execute("DELETE FROM records WHERE kind=?1 AND CAST(json_extract(data,'$.deleted') AS INTEGER) BETWEEN 1 AND ?2", params![KIND, now - KEPT]).map_err(err)?;
    for h in wanted(c)? {
        c.execute("UPDATE note_pics SET seen=?2 WHERE hash=?1", params![h, now]).map_err(err)?;
    }
    c.execute("DELETE FROM note_pics WHERE seen<?1", [now - PICTURES_KEPT]).map_err(err)?;
    Ok(n > 0)
}

// ---------------------------------------------------------------- two devices changed the same note

/// Puts two versions together that both came from `base` (null: nobody knows from what). Returns
/// the note, and the text that lost if both had changed it.
pub fn together(base: &Value, mine: &Value, theirs: &Value, mine_later: bool) -> (Value, Option<Value>) {
    let (win, lose) = if mine_later { (mine, theirs) } else { (theirs, mine) };
    let (Some(w), Some(l)) = (win.as_object(), lose.as_object()) else {
        // one side deleted it for good: what was written since then is worth more
        let (gone_wins, left) = (win.is_null(), if win.is_null() { lose } else { win });
        return if gone_wins && (left.is_null() || same_text(left, base)) { (Value::Null, None) } else { (left.clone(), None) };
    };
    let mut out = w.clone();
    let mut other = None;
    if !same_text(win, lose) {
        if base.is_object() && same_text(win, base) {
            for k in TEXT {
                out.insert(k.into(), l.get(k).cloned().unwrap_or(Value::Null));
            }
        } else if !(base.is_object() && same_text(lose, base)) && lose["deleted"].is_null() {
            other = Some(other_version(lose));
        }
    }
    if base.is_object() {
        for (k, v) in l {
            // what only the other side changed (a tag, a pin, a reminder)
            if !TEXT.contains(&k.as_str()) && k != "rev" && win[k] == base[k] && *v != base[k] {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    // written on after it was deleted elsewhere: it lives
    if win["deleted"].is_number() && base.is_object() && base["deleted"].is_null() && !same_text(lose, base) {
        out.insert("deleted".into(), Value::Null);
    }
    out.insert("rev".into(), json!(w.get("rev").and_then(Value::as_i64).unwrap_or(0).max(l.get("rev").and_then(Value::as_i64).unwrap_or(0))));
    (Value::Object(out), other)
}

// ---------------------------------------------------------------- pictures

/// The pictures in a note's text: <img data-pic="...">.
fn pics_in(html: &str) -> impl Iterator<Item = &str> {
    html.split("data-pic=\"").skip(1).filter_map(|p| p.split('"').next()).filter(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Every picture that some note shows.
pub fn wanted(c: &Connection) -> R<BTreeSet<String>> {
    Ok(db::records(c, KIND)?.iter().flat_map(|r| pics_in(text_of(&r.data, "html")).map(String::from).collect::<Vec<_>>()).collect())
}

pub fn pic_name(data: &[u8]) -> String {
    Sha256::digest(data).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The real kind of a picture; only what a web page may safely show counts as one.
fn picture_kind(data: &[u8]) -> Option<&'static str> {
    match data {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

pub fn add_pic(c: &Connection, data: &[u8], sent: bool, now: i64) -> R<String> {
    let kind = picture_kind(data).ok_or("This is not a picture that Tamurt can keep in a note. Use a PNG, JPEG, GIF or WebP picture.")?;
    if data.len() > LARGEST {
        return Err("This picture is too large for a note (more than 8 MB). Make it smaller first.".into());
    }
    let h = pic_name(data);
    c.execute(
        "INSERT INTO note_pics(hash,mime,data,sent,seen) VALUES (?1,?2,?3,?4,?5) ON CONFLICT(hash) DO UPDATE SET seen=?5, sent=max(sent,?4)",
        params![h, kind, data, sent as i64, now],
    )
    .map_err(err)?;
    Ok(h)
}

pub fn pic(c: &Connection, h: &str) -> R<Option<(String, Vec<u8>)>> {
    c.query_row("SELECT mime,data FROM note_pics WHERE hash=?1", [h], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(err)
}

// ---------------------------------------------------------------- reminders (remind.rs)

pub struct Ring {
    pub key: String,
    pub sid: String,
    pub title: String,
    pub text: String,
    pub at: i64,
}

fn ring_key(at: i64, sid: &str) -> String {
    format!("{at}|{KIND}:{sid}")
}

/// Notes with a reminder, the next one first.
pub fn rings(c: &Connection) -> R<Vec<Ring>> {
    let mut v: Vec<Ring> = db::records(c, KIND)?
        .iter()
        .filter(|r| r.data["deleted"].is_null())
        .filter_map(|r| {
            let (at, sid) = (r.data["remind"].as_i64().filter(|t| *t > 0)?, r.data["sid"].as_str()?);
            let first = text_of(&r.data, "text").lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string();
            let title = text_of(&r.data, "title").trim().to_string();
            let (title, text) = if title.is_empty() { (if first.is_empty() { "Note".into() } else { first }, String::new()) } else { (title, first) };
            let text = text.chars().take(140).collect();
            Some(Ring { key: ring_key(at, sid), sid: sid.into(), title, text, at })
        })
        .collect();
    v.sort_by_key(|r| r.at);
    Ok(v)
}

/// A reminder was answered: `until` below 0 ends it, a time moves it. False: not a note's.
pub fn answer(c: &Connection, key: &str, until: i64, now: i64) -> R<bool> {
    let Some((at, sid)) = key.split_once('|').and_then(|(a, r)| Some((a.parse::<i64>().ok()?, r.strip_prefix(KIND)?.strip_prefix(':')?))) else { return Ok(false) };
    if let Some(mut r) = find(c, sid)?.filter(|r| r.data["remind"].as_i64() == Some(at)) {
        r.data["remind"] = if until < 0 { Value::Null } else { json!(until) };
        r.data["rev"] = json!(now.max(r.data["rev"].as_i64().unwrap_or(0) + 1));
        db::save_record(c, &r)?;
        crate::setsync::changed();
    }
    Ok(true)
}

// ---------------------------------------------------------------- commands

use crate::commands::AppState;

#[tauri::command]
pub fn notes_list(state: State<AppState>) -> R<Vec<Value>> {
    list(&*state.db.lock().map_err(err)?)
}

#[tauri::command]
pub fn note_save(app: tauri::AppHandle, state: State<AppState>, note: Value, base: i64) -> R<Value> {
    let (out, old) = {
        let c = state.db.lock().map_err(err)?;
        let before = |c: &Connection| rings(c).map(|v| v.into_iter().map(|r| r.key).collect::<Vec<_>>());
        let had = before(&c)?;
        let out = save(&c, note, base, db::now_ms())?;
        let has = before(&c)?;
        (out, had.into_iter().filter(|k| !has.contains(k)).collect::<Vec<_>>())
    };
    // a reminder that was moved or taken off: its notification goes, the next one is looked for
    crate::remind::take_away(&app, &old);
    crate::remind::look_now();
    crate::setsync::note_changed();
    Ok(out)
}

#[tauri::command]
pub fn notes_erase(state: State<AppState>, sids: Vec<String>) -> R<()> {
    erase(&*state.db.lock().map_err(err)?, &sids)?;
    crate::setsync::changed();
    Ok(())
}

/// Keeps a picture and says its name; the note's text only names it.
#[tauri::command]
pub fn note_pic_add(state: State<AppState>, data_b64: String) -> R<String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let data = STANDARD.decode(data_b64).map_err(|_| "The picture could not be read. Try it once more.".to_string())?;
    add_pic(&*state.db.lock().map_err(err)?, &data, false, db::now_ms())
}

/// A picture as a data address; None while it is still on its way from another device.
#[tauri::command]
pub fn note_pic(state: State<AppState>, hash: String) -> R<Option<String>> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    Ok(pic(&*state.db.lock().map_err(err)?, &hash)?.map(|(m, d)| format!("data:{m};base64,{}", STANDARD.encode(d))))
}

/// The number an email has here now, for a note's link to it: (folder, email), 0 when it is gone.
#[tauri::command]
pub fn note_mail(state: State<AppState>, message_id: String) -> R<(i64, i64)> {
    Ok(crate::commands::where_is(&*state.db.lock().map_err(err)?, &message_id)?.unwrap_or((0, 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c
    }
    fn titles(c: &Connection) -> Vec<String> {
        let mut v: Vec<String> = list(c).unwrap().iter().map(|n| text_of(n, "title").to_string()).collect();
        v.sort();
        v
    }

    #[test]
    fn old_notes_move_in_once_and_say_the_same() {
        let c = db();
        let add = |mid: &str, text: &str| db::save_record(&c, &Record { id: 0, kind: "note".into(), parent_id: 0, data: json!({"messageId": mid, "subject": "Rent", "text": text, "updated": 5}) }).unwrap();
        add("<a@x>", "Ask about <heating>\nCall Monday");
        let id = add("<b@x>", &"long ".repeat(40));
        move_in(&c).unwrap();
        move_in(&c).unwrap();
        let l = list(&c).unwrap();
        assert_eq!(l.len(), 2);
        let a = l.iter().find(|n| n["links"][0]["id"] == "<a@x>").unwrap();
        assert_eq!((text_of(a, "title"), text_of(a, "html")), ("Ask about <heating>", "<div>Call Monday</div>"));
        let b = l.iter().find(|n| n["links"][0]["id"] == "<b@x>").unwrap();
        assert_eq!(text_of(b, "title"), "");
        assert!(text_of(b, "text").starts_with("long long"));
        // deleted here for good: it doesn't come back by itself
        erase(&c, &[text_of(b, "sid").to_string()]).unwrap();
        move_in(&c).unwrap();
        assert_eq!(list(&c).unwrap().len(), 1);
        // an older Tamurt on another device changed it: what it says is kept too
        db::save_record(&c, &Record { id, kind: "note".into(), parent_id: 0, data: json!({"messageId": "<b@x>", "subject": "Rent", "text": "New words", "updated": 9}) }).unwrap();
        move_in(&c).unwrap();
        assert_eq!(titles(&c), ["Ask about <heating>", "New words"]);
    }

    #[test]
    fn an_editor_never_writes_over_what_came_in() {
        let c = db();
        let n = save(&c, json!({"title": "Trip", "html": "<div>one</div>", "text": "one"}), 0, 100).unwrap();
        let rev = n["rev"].as_i64().unwrap();
        let mut two = n.clone();
        two["html"] = json!("<div>two</div>");
        let two = save(&c, two, rev, 200).unwrap();
        assert_eq!(list(&c).unwrap().len(), 1, "the same editor goes on");
        // another device's text came in while the editor still holds the first one
        let mut late = n.clone();
        late["html"] = json!("<div>three</div>");
        save(&c, late, rev, 300).unwrap();
        assert_eq!(titles(&c), ["Trip", "Trip (other version)"]);
        assert!(two["rev"].as_i64() > n["rev"].as_i64());
        // a pin is no new text
        let cur = list(&c).unwrap().into_iter().find(|n| n["title"] == "Trip").unwrap();
        let mut pin = cur.clone();
        pin["pinned"] = json!(true);
        let pin = save(&c, pin, cur["rev"].as_i64().unwrap(), 400).unwrap();
        assert_eq!(pin["updated"], cur["updated"]);
    }

    #[test]
    fn two_versions_go_together() {
        let base = json!({"sid": "s", "title": "T", "html": "a", "pinned": false, "tags": [], "deleted": null, "rev": 1});
        let with = |f: &[(&str, Value)]| { let mut v = base.clone(); for (k, x) in f { v[*k] = x.clone(); } v };
        // one wrote, the other pinned: both count, whoever was later
        for later in [true, false] {
            let (v, other) = together(&base, &with(&[("html", json!("b"))]), &with(&[("pinned", json!(true))]), later);
            assert_eq!((v["html"].as_str(), v["pinned"].as_bool(), other.is_none()), (Some("b"), Some(true), true));
        }
        // both wrote: the later one stays, the other is kept beside it, the same on both devices
        let (x, y) = (with(&[("html", json!("x"))]), with(&[("html", json!("y"))]));
        let (v, other) = together(&base, &x, &y, true);
        let (w, other2) = together(&base, &y, &x, false);
        assert_eq!((v, other.clone()), (w, other2));
        assert_eq!(other.unwrap()["html"], "y");
        // written on after it was put into Deleted elsewhere: it stays
        let (v, other) = together(&base, &with(&[("html", json!("more"))]), &with(&[("deleted", json!(9))]), false);
        assert_eq!((v["html"].as_str(), v["deleted"].is_null(), other.is_none()), (Some("more"), true, true));
        // and deleted for good only when nobody wrote
        assert_eq!(together(&base, &base, &Value::Null, false).0, Value::Null);
        assert_eq!(together(&base, &with(&[("html", json!("more"))]), &Value::Null, false).0["html"], "more");
    }

    #[test]
    fn pictures_are_kept_once_and_go_when_nobody_needs_them() {
        let c = db();
        let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
        assert!(add_pic(&c, b"<svg onload=x>", false, 1).is_err());
        let h = add_pic(&c, &png, false, 1).unwrap();
        assert_eq!(add_pic(&c, &png, false, 2).unwrap(), h);
        let n = save(&c, json!({"title": "P", "html": format!("<img data-pic=\"{h}\"><img data-pic=\"../etc\">")}), 0, 5).unwrap();
        assert_eq!(wanted(&c).unwrap().into_iter().collect::<Vec<_>>(), [h.clone()]);
        sweep(&c, 100 * DAY).unwrap();
        assert!(pic(&c, &h).unwrap().is_some());
        let mut gone = n.clone();
        gone["deleted"] = json!(100 * DAY);
        save(&c, gone, n["rev"].as_i64().unwrap(), 100 * DAY).unwrap();
        assert!(!sweep(&c, 120 * DAY).unwrap(), "it can still be brought back");
        assert!(sweep(&c, 131 * DAY).unwrap());
        sweep(&c, 190 * DAY).unwrap();
        assert!(pic(&c, &h).unwrap().is_none());
    }

    #[test]
    fn a_note_rings_until_it_is_answered() {
        let c = db();
        let n = save(&c, json!({"title": "", "html": "<div>Return the books</div>", "text": "\nReturn the books\nBoth", "remind": 1000}), 0, 5).unwrap();
        let r = rings(&c).unwrap();
        assert_eq!((r[0].title.as_str(), r[0].at), ("Return the books", 1000));
        assert!(!answer(&c, "1000|lab", -1, 7).unwrap());
        assert!(answer(&c, &r[0].key, 5000, 7).unwrap());
        assert_eq!(rings(&c).unwrap()[0].at, 5000);
        assert!(answer(&c, &r[0].key, -1, 8).unwrap(), "the old time is not this reminder any more");
        assert_eq!(rings(&c).unwrap().len(), 1);
        answer(&c, &rings(&c).unwrap()[0].key, -1, 9).unwrap();
        assert!(rings(&c).unwrap().is_empty());
        assert_eq!(list(&c).unwrap()[0]["updated"], n["updated"]);
    }
}
