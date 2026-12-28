//! Moving in from another mail app: Outlook files (.pst, .ost, .msg), mail archives (.mbox from
//! Thunderbird, Apple Mail and Google Takeout), single emails (.eml), calendars (.ics), contacts
//! (.vcf, .csv), and .zip files or folders that hold them. The files are only read.
//!
//! Everything lands on this device, in a folder with the file's name. Importing a file twice
//! makes no copies: what is there already is left out.

use crate::commands::AppState;
use crate::db::{self, err, Record, R};
use crate::pst::{Item, Props, Pst, Val};
use base64::Engine;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, State};

static STOP: AtomicBool = AtomicBool::new(false);
/// One email larger than this is not an email.
const MOST: usize = 200_000_000;

#[derive(Serialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub path: String,
    pub name: String,
    /// "outlook", "mbox", "email", "calendar", "contacts", "archive", "folder"
    pub kind: String,
    pub size: u64,
    /// the folders with emails in them, and how many
    pub folders: Vec<(String, usize)>,
    pub emails: usize,
    pub contacts: usize,
    pub events: usize,
    pub tasks: usize,
    pub notes: usize,
    pub error: String,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Choice {
    pub mail: bool,
    pub contacts: bool,
    pub calendar: bool,
    pub notes: bool,
    /// folders the person left out: "<file>|<folder>"
    pub without: Vec<String>,
}

#[derive(Serialize, Default, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    pub emails: usize,
    pub folders: usize,
    pub contacts: usize,
    pub events: usize,
    pub tasks: usize,
    pub notes: usize,
    /// were here already
    pub known: usize,
    /// could not be read
    pub broken: usize,
    pub stopped: bool,
    pub problems: Vec<String>,
}

fn kind_of(p: &Path) -> &'static str {
    if p.is_dir() {
        return "folder";
    }
    match p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "pst" | "ost" => "outlook",
        "msg" => "email",
        "eml" | "emlx" => "email",
        "mbox" | "mbx" | "mbs" | "" => "mbox",
        "ics" | "ical" => "calendar",
        "vcf" | "csv" => "contacts",
        "zip" => "archive",
        _ => "",
    }
}

// ---------------------------------------------------------------- where things go

/// Takes in what a file holds. `Counting` only counts, for the page before the import.
trait Sink {
    fn stop(&self) -> bool {
        false
    }
    /// Whether emails of this folder are wanted.
    fn wants(&mut self, folder: &str) -> bool;
    fn mail(&mut self, folder: &str, raw: &[u8], read: bool, star: bool) -> R<()>;
    fn contact(&mut self, data: Value) -> R<()>;
    /// An .ics text with one event or task (and its changed days).
    fn calendar(&mut self, text: &str) -> R<()>;
    fn note(&mut self, title: &str, text: &str, at: i64) -> R<()>;
    fn broken(&mut self);
}

struct Counting(Found);

impl Sink for Counting {
    fn wants(&mut self, _: &str) -> bool {
        true
    }
    fn mail(&mut self, folder: &str, _: &[u8], _: bool, _: bool) -> R<()> {
        self.0.emails += 1;
        match self.0.folders.iter_mut().find(|f| f.0 == folder) {
            Some(f) => f.1 += 1,
            None => self.0.folders.push((folder.into(), 1)),
        }
        Ok(())
    }
    fn contact(&mut self, _: Value) -> R<()> {
        self.0.contacts += 1;
        Ok(())
    }
    fn calendar(&mut self, text: &str) -> R<()> {
        for e in crate::ical::entries(text).iter().filter(|e| e.orig.is_none()) {
            if e.task { self.0.tasks += 1 } else { self.0.events += 1 }
        }
        Ok(())
    }
    fn note(&mut self, _: &str, _: &str, _: i64) -> R<()> {
        self.0.notes += 1;
        Ok(())
    }
    fn broken(&mut self) {}
}

struct Keeping<'a> {
    c: &'a Connection,
    choice: &'a Choice,
    file: String,
    local: i64,
    /// the folder with the file's name
    top: Option<i64>,
    made: HashMap<String, i64>,
    ids: HashMap<i64, HashSet<String>>,
    emails: HashSet<String>,
    calendar: Option<i64>,
    done: Done,
    told: &'a mut dyn FnMut(&Done),
    open: usize,
}

impl Keeping<'_> {
    fn folder(&mut self, path: &str) -> R<i64> {
        if let Some(id) = self.made.get(path) {
            return Ok(*id);
        }
        let c = self.c;
        let same = |parent: Option<i64>, name: &str, account: i64| -> Option<i64> { c.query_row("SELECT id FROM folders WHERE account_id=?1 AND parent_id IS ?2 AND name=?3 AND role=''", params![account, parent, name], |r| r.get(0)).ok() };
        let top = match self.top {
            Some(t) => t,
            None => {
                let t = match same(None, &self.file, self.local) {
                    Some(t) => t,
                    None => db::create_folder(c, self.local, None, &self.file, "", "")?,
                };
                self.top = Some(t);
                t
            }
        };
        let (mut id, mut so_far) = (top, String::new());
        for part in path.split('/').filter(|p| !p.trim().is_empty()) {
            so_far = if so_far.is_empty() { part.to_string() } else { format!("{so_far}/{part}") };
            id = match self.made.get(&so_far) {
                Some(id) => *id,
                None => {
                    let f = match same(Some(id), part, self.local) {
                        Some(f) => f,
                        None => {
                            self.done.folders += 1;
                            db::create_folder(c, self.local, Some(id), part, "", "")?
                        }
                    };
                    self.made.insert(so_far.clone(), f);
                    f
                }
            };
        }
        self.made.insert(path.into(), id);
        Ok(id)
    }

    fn count(&mut self) -> R<()> {
        self.open += 1;
        // many small writes in one go: a hundred times faster, and Stop loses little
        if self.open >= 200 {
            self.open = 0;
            self.c.execute_batch("COMMIT; BEGIN").map_err(err)?;
        }
        if self.open % 20 == 0 {
            (self.told)(&self.done);
        }
        Ok(())
    }

    fn calendar_id(&mut self) -> R<i64> {
        if let Some(id) = self.calendar {
            return Ok(id);
        }
        let old = db::records(self.c, "calendar")?.into_iter().find(|r| r.data["name"].as_str() == Some(&self.file) && r.data["sync"].is_null());
        let id = match old {
            Some(r) => r.id,
            None => db::save_record(self.c, &Record { id: 0, kind: "calendar".into(), parent_id: 0, data: json!({ "name": self.file, "color": "#7b3fc4", "visible": true }) })?,
        };
        self.calendar = Some(id);
        Ok(id)
    }
}

impl Sink for Keeping<'_> {
    fn stop(&self) -> bool {
        STOP.load(Ordering::Relaxed)
    }
    fn wants(&mut self, folder: &str) -> bool {
        self.choice.mail && !self.choice.without.contains(&format!("{}|{folder}", self.file))
    }
    fn mail(&mut self, folder: &str, raw: &[u8], read: bool, star: bool) -> R<()> {
        if !self.wants(folder) {
            return Ok(());
        }
        let id = self.folder(folder)?;
        let Some(mut m) = crate::net::parse_raw(raw, id, self.local) else {
            self.done.broken += 1;
            return Ok(());
        };
        if m.message_id.is_empty() {
            // the same email gets the same name each time the file is imported
            use sha2::Digest;
            m.message_id = format!("<{}@import.tamurt.local>", sha2::Sha256::digest(raw).iter().take(16).map(|b| format!("{b:02x}")).collect::<String>());
        }
        if !self.ids.contains_key(&id) {
            let mut st = self.c.prepare("SELECT message_id FROM messages WHERE folder_id=?1").map_err(err)?;
            let known = st.query_map([id], |r| r.get(0)).map_err(err)?.flatten().collect();
            self.ids.insert(id, known);
        }
        if !self.ids.get_mut(&id).is_some_and(|s| s.insert(m.message_id.clone())) {
            self.done.known += 1;
            return Ok(());
        }
        m.read = read;
        m.starred = star;
        db::insert_message(self.c, &m)?;
        self.done.emails += 1;
        self.count()
    }
    fn contact(&mut self, data: Value) -> R<()> {
        if !self.choice.contacts {
            return Ok(());
        }
        let key = data["email"].as_str().filter(|e| !e.is_empty()).or(data["displayName"].as_str()).unwrap_or("").to_lowercase();
        if key.is_empty() {
            return Ok(());
        }
        if !self.emails.insert(key) {
            self.done.known += 1;
            return Ok(());
        }
        let book = db::records(self.c, "book")?.into_iter().find(|b| b.data["kind"] == "personal" && b.data["sync"].is_null()).map_or(0, |b| b.id);
        db::save_record(self.c, &Record { id: 0, kind: "contact".into(), parent_id: book, data })?;
        self.done.contacts += 1;
        self.count()
    }
    fn calendar(&mut self, text: &str) -> R<()> {
        if !self.choice.calendar {
            return Ok(());
        }
        let list = crate::ical::entries(text);
        if list.is_empty() {
            return Ok(());
        }
        let cal = self.calendar_id()?;
        let count = |c: &Connection| c.query_row("SELECT COUNT(*) FROM records WHERE kind IN ('event','task') AND parent_id=?1 AND json_extract(data,'$.partOf') IS NULL", [cal], |r| r.get::<_, i64>(0)).unwrap_or(0) as usize;
        let before = count(self.c);
        let tasks = list.iter().filter(|e| e.task && e.orig.is_none()).count();
        let all = list.iter().filter(|e| e.orig.is_none()).count();
        crate::commands::add_entries(self.c, cal, &list)?;
        let new = count(self.c).saturating_sub(before);
        self.done.known += all.saturating_sub(new);
        let new_tasks = tasks.min(new);
        self.done.tasks += new_tasks;
        self.done.events += new - new_tasks;
        self.count()
    }
    fn note(&mut self, title: &str, text: &str, at: i64) -> R<()> {
        if !self.choice.notes {
            return Ok(());
        }
        let sid = crate::notes::hash(&["import", title, text]);
        if crate::notes::find(self.c, &sid)?.is_some() {
            self.done.known += 1;
            return Ok(());
        }
        let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let html: String = text.lines().map(|l| if l.trim().is_empty() { "<div><br></div>".into() } else { format!("<div>{}</div>", esc(l)) }).collect();
        db::save_record(self.c, &Record { id: 0, kind: "page".into(), parent_id: 0, data: json!({
            "sid": sid, "title": title, "html": html, "text": text, "tags": [], "pinned": false, "created": at, "updated": at, "rev": at, "links": [],
        }) })?;
        self.done.notes += 1;
        self.count()
    }
    fn broken(&mut self) {
        self.done.broken += 1;
    }
}

// ---------------------------------------------------------------- Outlook's items

const ADDRESS: [u8; 16] = [0x04, 0x20, 0x06, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const APPOINTMENT: [u8; 16] = [0x02, 0x20, 0x06, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const TASK: [u8; 16] = [0x03, 0x20, 0x06, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const COMMON: [u8; 16] = [0x08, 0x20, 0x06, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
type Names = HashMap<([u8; 16], u32), u16>;

fn page(p: &Props) -> &'static encoding_rs::Encoding {
    let n = [0x3ffd, 0x3fde].iter().find_map(|k| p.get(k)).map_or(1252, Val::int);
    crate::tnef::page(n as u32)
}

fn words(p: &Props, id: u16) -> String {
    p.get(&id).filter(|v| matches!(v.kind, 0x1e | 0x1f)).map(|v| v.text(page(p)).trim().to_string()).unwrap_or_default()
}

fn whole(p: &Props, id: u16) -> String {
    p.get(&id).filter(|v| matches!(v.kind, 0x1e | 0x1f)).map(|v| v.text(page(p))).unwrap_or_default()
}

fn named<'a>(p: &'a Props, names: &Names, set: [u8; 16], id: u32) -> Option<&'a Val> {
    p.get(names.get(&(set, id))?)
}

fn named_words(p: &Props, names: &Names, set: [u8; 16], id: u32) -> String {
    named(p, names, set, id).filter(|v| matches!(v.kind, 0x1e | 0x1f)).map(|v| v.text(page(p)).trim().to_string()).unwrap_or_default()
}

/// One line of a header: nothing in it may start a line of its own.
fn line(s: &str) -> String {
    s.split(['\r', '\n', '\0']).map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

fn person(name: &str, address: &str) -> String {
    let (n, a) = (line(name).replace(['"', '\\'], ""), line(address));
    // inside a company Outlook writes "/O=EXCHANGE/..." where the address should be
    let a = if a.contains('@') && !a.contains(' ') { a } else { String::new() };
    match (n.is_empty() || n.eq_ignore_ascii_case(&a), a.is_empty()) {
        (true, false) => a,
        (false, false) => format!("\"{n}\" <{a}>"),
        (false, true) if n.contains('@') && !n.contains(' ') => n,
        (false, true) => format!("\"{n}\" <>"),
        _ => String::new(),
    }
}

fn base64_lines(d: &[u8]) -> String {
    let s = base64::engine::general_purpose::STANDARD.encode(d);
    let mut out = String::with_capacity(s.len() + s.len() / 38);
    for l in s.as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(l).unwrap_or(""));
        out.push_str("\r\n");
    }
    out
}

/// (html, text) of an item, from whichever form Outlook kept.
fn body(p: &Props) -> (String, String) {
    let mut html = match p.get(&0x1013) {
        Some(v) if v.kind == 0x102 => {
            let cp = p.get(&0x3fde).map_or(65001, Val::int);
            crate::tnef::page(cp as u32).decode(&v.data).0.into_owned()
        }
        Some(_) => whole(p, 0x1013),
        None => String::new(),
    };
    let mut text = whole(p, 0x1000);
    if html.trim().is_empty() || text.trim().is_empty() {
        if let Some((h, t)) = p.get(&0x1009).and_then(|v| crate::tnef::unpack(&v.data)).map(|r| crate::tnef::from_rtf(&r)) {
            if html.trim().is_empty() {
                html = h;
            }
            if text.trim().is_empty() {
                text = t;
            }
        }
    }
    (html.replace('\0', ""), text.replace('\0', ""))
}

/// An Outlook item as the source of an ordinary email.
fn to_raw(i: &Item, depth: u8) -> Vec<u8> {
    let p = &i.props;
    let mut head = String::new();
    let mut have = HashSet::new();
    // the headers it came with, but not those about its form: the parts are put together anew
    let mut keep = false;
    for l in whole(p, 0x7d).lines() {
        if l.starts_with([' ', '\t']) {
            if keep {
                head.push_str(l.trim_end());
                head.push_str("\r\n");
            }
            continue;
        }
        let Some((k, _)) = l.split_once(':').filter(|(k, _)| !k.is_empty() && k.bytes().all(|b| b.is_ascii_graphic())) else {
            keep = false;
            continue;
        };
        let k = k.to_ascii_lowercase();
        keep = !k.starts_with("content-") && k != "mime-version";
        if keep {
            head.push_str(l.trim_end());
            head.push_str("\r\n");
            have.insert(k);
        }
    }
    let mut add = |k: &str, v: String| {
        if !v.trim().is_empty() && !have.contains(&k.to_ascii_lowercase()) {
            head.push_str(&format!("{k}: {}\r\n", line(&v)));
        }
    };
    let first = |ids: &[u16]| ids.iter().map(|k| words(p, *k)).find(|v| v.contains('@')).unwrap_or_default();
    let from = first(&[0x5d02, 0x5d0a, 0x0065, 0x5d01, 0x0c1f]);
    let name = [0x0042, 0x0c1a].iter().map(|k| words(p, *k)).find(|v| !v.is_empty()).unwrap_or_default();
    add("From", person(&name, &from));
    for (kind, k) in [(1, "To"), (2, "Cc"), (3, "Bcc")] {
        let list: Vec<String> = i
            .people
            .iter()
            .filter(|r| r.get(&0x0c15).map_or(1, |v| v.int() & 0xf) == kind)
            .map(|r| {
                let a = [0x39fe, 0x3003].iter().map(|k| words(r, *k)).find(|a| a.contains('@')).unwrap_or_default();
                person(&words(r, 0x3001), &a)
            })
            .filter(|s| !s.is_empty())
            .collect();
        add(k, list.join(", "));
    }
    add("Subject", subject(p));
    let at = [0x0039, 0x0e06, 0x3007].iter().find_map(|k| p.get(k).and_then(Val::time));
    if let Some(d) = at.and_then(chrono::DateTime::from_timestamp_millis) {
        add("Date", d.to_rfc2822());
    }
    add("Message-ID", words(p, 0x1035));
    add("In-Reply-To", words(p, 0x1042));
    add("References", words(p, 0x1039));
    match p.get(&0x17).map(Val::int) {
        Some(2) => add("X-Priority", "1".into()),
        Some(0) => add("X-Priority", "5".into()),
        _ => {}
    }
    let (html, text) = body(p);
    let mut out = head.into_bytes();
    out.extend_from_slice(b"MIME-Version: 1.0\r\n");
    let part = |kind: &str, s: &str| format!("Content-Type: {kind}; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}", base64_lines(s.as_bytes()));
    let mark = |n: u8| format!("=_tamurt_{depth}_{n}");
    let words = if html.trim().is_empty() {
        part("text/plain", &text)
    } else if text.trim().is_empty() {
        part("text/html", &html)
    } else {
        let m = mark(1);
        format!("Content-Type: multipart/alternative; boundary=\"{m}\"\r\n\r\n--{m}\r\n{}\r\n--{m}\r\n{}\r\n--{m}--\r\n", part("text/plain", &text), part("text/html", &html))
    };
    let mut files: Vec<(String, Vec<u8>)> = vec![];
    for (n, (f, inner)) in i.files.iter().enumerate() {
        let g = |k: u16| crate::movein::words(f, k);
        if let Some(inner) = inner {
            files.push(("Content-Type: message/rfc822\r\nContent-Disposition: attachment\r\n\r\n".into(), to_raw(inner, depth + 1)));
            continue;
        }
        let Some(data) = f.get(&0x3701).filter(|v| v.kind == 0x102 && !v.data.is_empty()) else { continue };
        let mut name = [0x3707, 0x3704, 0x3001].iter().map(|k| g(*k)).find(|v| !v.is_empty()).unwrap_or(format!("file {}", n + 1));
        name = line(&name).replace(['"', '\\', '/'], "_");
        let kind = Some(line(&g(0x370e))).filter(|k| k.contains('/') && !k.contains(' ')).unwrap_or_else(|| crate::tnef::mime_of(&name).into());
        let cid = line(&g(0x3712)).trim_matches(['<', '>']).to_string();
        let inline = !cid.is_empty() && html.contains(&format!("cid:{cid}"));
        let mut h = format!("Content-Type: {kind}; name=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: {}; filename=\"{name}\"\r\n", if inline { "inline" } else { "attachment" });
        if !cid.is_empty() {
            h.push_str(&format!("Content-ID: <{cid}>\r\n"));
        }
        files.push((h + "\r\n", base64_lines(&data.data).into_bytes()));
    }
    if files.is_empty() {
        out.extend_from_slice(words.as_bytes());
        return out;
    }
    let m = mark(0);
    out.extend_from_slice(format!("Content-Type: multipart/mixed; boundary=\"{m}\"\r\n\r\n--{m}\r\n{words}").as_bytes());
    for (h, d) in files {
        out.extend_from_slice(format!("\r\n--{m}\r\n{h}").as_bytes());
        out.extend_from_slice(&d);
    }
    out.extend_from_slice(format!("\r\n--{m}--\r\n").as_bytes());
    out
}

/// Outlook marks where "Re: " ends with two characters in front of the subject.
fn subject(p: &Props) -> String {
    let s = whole(p, 0x37);
    let s = s.strip_prefix('\u{1}').map_or(s.as_str(), |r| r.get(r.chars().next().map_or(0, char::len_utf8)..).unwrap_or(""));
    s.trim().to_string()
}

fn contact(i: &Item, names: &Names) -> Option<Value> {
    let p = &i.props;
    let w = |k: u16| words(p, k);
    // "Email 1": its address, or what was typed when the address is a company's own form
    let mail = |n: u32| [0x8083 + n * 0x10, 0x8084 + n * 0x10, 0x8080 + n * 0x10].iter().map(|k| named_words(p, names, ADDRESS, *k)).find_map(|a| a.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '\'')).find(|x| x.contains('@')).map(String::from)).unwrap_or_default();
    let either = |a: u16, b: u32| Some(w(a)).filter(|s| !s.is_empty()).unwrap_or_else(|| named_words(p, names, ADDRESS, b));
    let birthday = p.get(&0x3a42).and_then(Val::time).and_then(|t| chrono::DateTime::from_timestamp_millis(t + 12 * 3_600_000)).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
    let (first, last) = (w(0x3a06), w(0x3a11));
    let name = [w(0x3001), format!("{first} {last}").trim().to_string(), subject(p), w(0x3a16), mail(0)].into_iter().find(|s| !s.is_empty())?;
    Some(json!({
        "firstName": first, "lastName": last, "displayName": name, "nickname": w(0x3a4f), "email": mail(0), "email2": mail(1),
        "phoneWork": w(0x3a08), "phoneHome": w(0x3a09), "phoneMobile": w(0x3a1c), "org": w(0x3a16), "jobTitle": w(0x3a17), "department": w(0x3a18), "website": Some(w(0x3a51)).filter(|s| !s.is_empty()).unwrap_or(w(0x3a50)),
        "address": either(0x3a5d, 0x8045), "city": either(0x3a59, 0x8046), "region": either(0x3a5c, 0x8047), "postal": either(0x3a5b, 0x8048), "country": either(0x3a5a, 0x8049),
        "birthday": birthday, "notes": body(p).1.trim(),
    }))
}

fn stamp(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default().format("%Y%m%dT%H%M%SZ").to_string()
}

/// Minutes since 1601 on the clock of the event's own time zone.
fn clock(minutes: u32) -> chrono::NaiveDateTime {
    chrono::DateTime::from_timestamp(minutes as i64 * 60 - 11_644_473_600, 0).unwrap_or_default().naive_utc()
}

/// The time zone's Windows name in a "time zone definition".
fn zone_name(v: &Val) -> Option<String> {
    let d = &v.data;
    let n = *d.get(6)? as usize | (*d.get(7)? as usize) << 8;
    let u: Vec<u16> = d.get(8..8 + n * 2)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some(String::from_utf16_lossy(&u)).filter(|s| !s.trim().is_empty())
}

struct Repeat {
    rule: String,
    skip: Vec<chrono::NaiveDateTime>,
    /// changed days: when it was planned, from, to, title, place
    changed: Vec<(chrono::NaiveDateTime, chrono::NaiveDateTime, chrono::NaiveDateTime, Option<String>, Option<String>)>,
}

/// Outlook's own form of a repeating event (MS-OXOCAL 2.2.1.44).
fn repeat(d: &[u8], until_zone: &dyn Fn(chrono::NaiveDateTime) -> String) -> Option<Repeat> {
    let mut at = 0;
    let mut take = |n: usize| -> Option<u32> {
        let b = d.get(at..at + n)?;
        at += n;
        Some(b.iter().rev().fold(0, |a, x| a << 8 | *x as u32))
    };
    take(4)?;
    let (freq, kind) = (take(2)?, take(2)?);
    take(2)?;
    take(4)?;
    let period = take(4)?.max(1);
    take(4)?;
    let days = |mask: u32| ["SU", "MO", "TU", "WE", "TH", "FR", "SA"].iter().enumerate().filter(|(n, _)| mask & (1 << n) != 0).map(|(_, d)| *d).collect::<Vec<_>>().join(",");
    let mut rule = match kind {
        0 => format!("FREQ=DAILY;INTERVAL={}", (period / 1440).max(1)),
        1 => format!("FREQ=WEEKLY;INTERVAL={period};BYDAY={}", days(take(4)?)),
        2 | 4 | 0xa | 0xc => {
            let day = take(4)?;
            // the 31st of every month means the last day where a month is shorter
            let real = day.to_string();
            let day = if day >= 31 || kind == 4 { "-1".to_string() } else { day.to_string() };
            if freq == 0x200d { format!("FREQ=YEARLY;INTERVAL={};BYMONTH=@;BYMONTHDAY={}", (period / 12).max(1), if kind == 4 { "-1".into() } else { real }) } else { format!("FREQ=MONTHLY;INTERVAL={period};BYMONTHDAY={day}") }
        }
        3 | 0xb => {
            let (mask, nth) = (take(4)?, take(4)?);
            let nth = if nth >= 5 { "-1".to_string() } else { nth.to_string() };
            let which = if mask.count_ones() == 1 { format!("BYDAY={nth}{}", days(mask)) } else { format!("BYDAY={};BYSETPOS={nth}", days(mask)) };
            if freq == 0x200d { format!("FREQ=YEARLY;INTERVAL={};BYMONTH=@;{which}", (period / 12).max(1)) } else { format!("FREQ=MONTHLY;INTERVAL={period};{which}") }
        }
        _ => return None,
    };
    let (end, count) = (take(4)?, take(4)?);
    take(4)?;
    let gone: Vec<u32> = (0..take(4)?.min(5000)).map_while(|_| take(4)).collect();
    for _ in 0..take(4)?.min(5000) {
        take(4)?;
    }
    let (first, last) = (take(4)?, take(4)?);
    if rule.contains("BYMONTH=@") {
        use chrono::Datelike;
        rule = rule.replace('@', &clock(first).month().to_string());
    }
    let (mut from, mut changed) = (0, vec![]);
    if take(4).is_some() && take(4).is_some() {
        from = take(4).unwrap_or(0);
        take(4);
        for _ in 0..take(2).unwrap_or(0) {
            let (Some(a), Some(b), Some(o), Some(flags)) = (take(4), take(4), take(4), take(2)) else { break };
            let mut text = || -> Option<String> {
                take(2)?;
                let n = take(2)?;
                (0..n).map(|_| take(1).map(|b| b as u8 as char)).collect()
            };
            let title = if flags & 1 != 0 { text() } else { None };
            for bit in [2, 4, 8] {
                if flags & bit != 0 {
                    take(4);
                }
            }
            let mut text = || -> Option<String> {
                take(2)?;
                let n = take(2)?;
                (0..n).map(|_| take(1).map(|b| b as u8 as char)).collect()
            };
            let place = if flags & 0x10 != 0 { text() } else { None };
            for bit in [0x20, 0x40, 0x80, 0x100] {
                if flags & bit != 0 {
                    take(4);
                }
            }
            changed.push((clock(o), clock(a), clock(b), title, place));
        }
    }
    match end & 0xff {
        0x21 => rule.push_str(&format!(";UNTIL={}", until_zone(clock(last + from)))),
        0x22 => rule.push_str(&format!(";COUNT={count}")),
        _ => {}
    }
    let moved: HashSet<_> = changed.iter().map(|c| c.0).collect();
    let skip = gone.into_iter().map(|d| clock(d + from)).filter(|d| !moved.contains(d) && !moved.iter().any(|m| m.date() == d.date())).collect();
    Some(Repeat { rule, skip, changed })
}

/// An Outlook appointment or task as the text of a calendar file.
fn calendar(i: &Item, names: &Names, task: bool) -> Option<String> {
    use chrono::TimeZone;
    let p = &i.props;
    let esc = crate::ical::esc;
    let set = if task { TASK } else { APPOINTMENT };
    let time = |k: u32| named(p, names, set, k).and_then(Val::time);
    let flag = |s: [u8; 16], k: u32| named(p, names, s, k).is_some_and(|v| v.int() != 0);
    let title = subject(p);
    let uid = {
        use sha2::Digest;
        let made = p.get(&0x3007).map_or(0, Val::int);
        let key = format!("{title}|{made}|{:?}", if task { time(0x8105) } else { time(0x820d) });
        sha2::Sha256::digest(key.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect::<String>()
    };
    let mut o = format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:{}\r\nUID:{uid}@import.tamurt\r\nSUMMARY:{}\r\n", if task { "VTODO" } else { "VEVENT" }, esc(&title));
    let text = body(p).1;
    if !text.trim().is_empty() {
        o.push_str(&format!("DESCRIPTION:{}\r\n", esc(text.trim())));
    }
    if task {
        // tasks are planned for a day, kept as midnight without a time zone
        for (k, n) in [(0x8104, "DTSTART"), (0x8105, "DUE")] {
            if let Some(d) = time(k).and_then(chrono::DateTime::from_timestamp_millis) {
                o.push_str(&format!("{n};VALUE=DATE:{}\r\n", d.format("%Y%m%d")));
            }
        }
        if flag(TASK, 0x811c) {
            o.push_str("STATUS:COMPLETED\r\n");
        }
        o.push_str(match p.get(&0x17).map(Val::int) { Some(2) => "PRIORITY:1\r\n", Some(0) => "PRIORITY:9\r\n", _ => "" });
        return Some(o + "END:VTODO\r\nEND:VCALENDAR\r\n");
    }
    let (start, end) = (time(0x820d).or_else(|| p.get(&0x60).and_then(Val::time))?, time(0x820e).or_else(|| p.get(&0x61).and_then(Val::time)));
    let end = end.unwrap_or(start).max(start);
    let name = [0x8260, 0x825e].iter().find_map(|k| named(p, names, APPOINTMENT, *k).and_then(zone_name)).filter(|n| crate::invite::zone(n).is_some());
    let zone = name.as_deref().and_then(crate::invite::zone);
    let wall = |ms: i64| match zone {
        Some(z) => z.timestamp_millis_opt(ms).single().map(|d| d.naive_local()),
        None => chrono::Local.timestamp_millis_opt(ms).single().map(|d| d.naive_local()),
    }
    .unwrap_or_default();
    let all_day = flag(APPOINTMENT, 0x8215);
    let own = name.unwrap_or_else(crate::calsync::local_zone);
    let when = |n: &str, d: chrono::NaiveDateTime| if all_day { format!("{n};VALUE=DATE:{}\r\n", d.format("%Y%m%d")) } else { format!("{n};TZID=\"{own}\":{}\r\n", d.format("%Y%m%dT%H%M%S")) };
    let place = named_words(p, names, APPOINTMENT, 0x8208);
    let repeats = named(p, names, APPOINTMENT, 0x8216).filter(|_| flag(APPOINTMENT, 0x8223)).and_then(|v| {
        repeat(&v.data, &|d| {
            if all_day {
                return d.format("%Y%m%d").to_string();
            }
            let utc = match zone {
                Some(z) => z.from_local_datetime(&d).earliest().map(|d| d.timestamp_millis()),
                None => chrono::Local.from_local_datetime(&d).earliest().map(|d| d.timestamp_millis()),
            };
            stamp(utc.unwrap_or_default())
        })
    });
    if repeats.is_some() || all_day {
        o.push_str(&when("DTSTART", wall(start)));
        o.push_str(&when("DTEND", wall(end)));
    } else {
        o.push_str(&format!("DTSTART:{}\r\nDTEND:{}\r\n", stamp(start), stamp(end)));
    }
    if !place.is_empty() {
        o.push_str(&format!("LOCATION:{}\r\n", esc(&place)));
    }
    if flag(COMMON, 0x8503) {
        o.push_str(&format!("BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT{}M\r\nEND:VALARM\r\n", named(p, names, COMMON, 0x8501).map_or(15, |v| v.int().clamp(0, 40_320))));
    }
    let mut more = String::new();
    if let Some(r) = repeats {
        o.push_str(&format!("RRULE:{}\r\n", r.rule));
        for d in r.skip {
            o.push_str(&when("EXDATE", d));
        }
        for (orig, from, to, t, l) in r.changed {
            more.push_str(&format!(
                "BEGIN:VEVENT\r\nUID:{uid}@import.tamurt\r\nSUMMARY:{}\r\n{}{}{}LOCATION:{}\r\nEND:VEVENT\r\n",
                esc(t.as_deref().unwrap_or(&title)), when("RECURRENCE-ID", orig), when("DTSTART", from), when("DTEND", to), esc(l.as_deref().unwrap_or(&place))
            ));
        }
    }
    Some(format!("{o}END:VEVENT\r\n{more}END:VCALENDAR\r\n"))
}

fn outlook_item(i: &Item, folder: &str, names: &Names, out: &mut dyn Sink) -> R<()> {
    let class = words(&i.props, 0x1a).to_ascii_uppercase();
    let is = |c: &str| class == c || class.starts_with(&format!("{c}."));
    if is("IPM.CONTACT") {
        // what Outlook collected by itself is not the person's address book
        if folder.ends_with("Recipient Cache") || folder.ends_with("MeContact") {
            return Ok(());
        }
        return contact(i, names).map_or(Ok(()), |c| out.contact(c));
    }
    if is("IPM.APPOINTMENT") || is("IPM.TASK") {
        return calendar(i, names, is("IPM.TASK")).map_or(Ok(()), |t| out.calendar(&t));
    }
    if is("IPM.STICKYNOTE") {
        let text = body(&i.props).1;
        let first = text.lines().next().unwrap_or("").trim().to_string();
        let at = i.props.get(&0x3008).or(i.props.get(&0x3007)).and_then(Val::time).unwrap_or_else(db::now_ms);
        let (t, b) = if first.chars().count() <= 80 { (first, text.split_once('\n').map_or("", |s| s.1).trim().to_string()) } else { (String::new(), text.trim().to_string()) };
        return if t.is_empty() && b.is_empty() { Ok(()) } else { out.note(&t, &b, at) };
    }
    // emails, answers to invitations, reports about delivery; not Outlook's own bookkeeping
    if !(is("IPM.NOTE") || is("IPM.SCHEDULE") || is("IPM.POST") || class.starts_with("REPORT.") || class == "IPM" || class.is_empty()) {
        return Ok(());
    }
    if !out.wants(folder) {
        return Ok(());
    }
    let read = i.props.get(&0x0e07).is_none_or(|v| v.int() & 1 != 0);
    out.mail(folder, &to_raw(i, 0), read, i.props.get(&0x1090).is_some_and(|v| v.int() == 2))
}

fn outlook(path: &Path, out: &mut dyn Sink) -> R<()> {
    let mut p = Pst::open(path)?;
    let names = p.names.clone();
    for f in p.folders()? {
        for id in &f.items {
            if out.stop() {
                return Ok(());
            }
            match p.item(*id) {
                Ok(i) => outlook_item(&i, &f.path, &names, out)?,
                Err(_) => out.broken(),
            }
        }
    }
    Ok(())
}

/// How many of what an Outlook file holds, without reading every email in full.
fn outlook_count(path: &Path) -> R<Found> {
    let mut p = Pst::open(path)?;
    let mut f = Found::default();
    for d in p.folders()? {
        let mut n = 0;
        for id in &d.items {
            let class = p.class(*id).to_ascii_uppercase();
            let is = |c: &str| class == c || class.starts_with(&format!("{c}."));
            if is("IPM.CONTACT") {
                f.contacts += !(d.path.ends_with("Recipient Cache") || d.path.ends_with("MeContact")) as usize;
            } else if is("IPM.APPOINTMENT") {
                f.events += 1;
            } else if is("IPM.TASK") {
                f.tasks += 1;
            } else if is("IPM.STICKYNOTE") {
                f.notes += 1;
            } else if is("IPM.NOTE") || is("IPM.SCHEDULE") || is("IPM.POST") || class.starts_with("REPORT.") || class == "IPM" {
                n += 1;
            }
        }
        if n > 0 {
            f.folders.push((d.path, n));
        }
        f.emails += n;
    }
    Ok(f)
}

/// An email saved by Outlook as a file of its own (MS-OXMSG): a small file system with one
/// stream per field.
fn msg(r: impl Read + std::io::Seek) -> R<(Item, Names)> {
    let mut f = cfb::CompoundFile::open(r).map_err(|_| "This is not an Outlook email file.")?;
    let names = {
        let mut get = |n: &str| -> Vec<u8> {
            let mut b = vec![];
            if let Ok(mut s) = f.open_stream(format!("/__nameid_version1.0/{n}")) {
                let _ = s.read_to_end(&mut b);
            }
            b
        };
        crate::pst::names_of(&get("__substg1.0_00020102"), &get("__substg1.0_00030102"))
    };
    let i = msg_item(&mut f, PathBuf::from("/"), 0)?;
    Ok((i, names))
}

fn msg_item<F: Read + std::io::Seek>(f: &mut cfb::CompoundFile<F>, dir: PathBuf, depth: u8) -> R<Item> {
    let kids: Vec<(String, bool)> = f.read_storage(&dir).map_err(err)?.map(|e| (e.name().to_string(), e.is_storage())).collect();
    let mut i = Item { props: msg_props(f, &dir, if depth == 0 { 32 } else { 24 }), ..Default::default() };
    for (k, _) in kids.iter().filter(|k| k.1) {
        let at = dir.join(k);
        if k.starts_with("__recip_version1.0_") {
            i.people.push(msg_props(f, &at, 8));
        } else if k.starts_with("__attach_version1.0_") {
            let p = msg_props(f, &at, 8);
            let inner = at.join("__substg1.0_3701000D");
            let inner = if depth < 4 && f.is_storage(&inner) && p.get(&0x3705).map(Val::int) == Some(5) { msg_item(f, inner, depth + 1).ok().map(Box::new) } else { None };
            i.files.push((p, inner));
        }
    }
    Ok(i)
}

fn msg_props<F: Read + std::io::Seek>(f: &mut cfb::CompoundFile<F>, dir: &Path, head: usize) -> Props {
    let mut out = Props::new();
    let mut fixed = vec![];
    if let Ok(mut s) = f.open_stream(dir.join("__properties_version1.0")) {
        let _ = s.read_to_end(&mut fixed);
    }
    for e in fixed.get(head..).unwrap_or(&[]).chunks_exact(16) {
        let (kind, id) = (u16::from_le_bytes([e[0], e[1]]), u16::from_le_bytes([e[2], e[3]]));
        if !matches!(kind, 0x1e | 0x1f | 0x102 | 0x0d) && kind & 0x1000 == 0 {
            out.insert(id, Val { kind, data: e[8..16].to_vec() });
        }
    }
    let names: Vec<String> = f.read_storage(dir).map(|l| l.filter(|e| e.is_stream()).map(|e| e.name().to_string()).collect()).unwrap_or_default();
    for n in names {
        let Some(tag) = n.strip_prefix("__substg1.0_").filter(|t| t.len() == 8).and_then(|t| u32::from_str_radix(t, 16).ok()) else { continue };
        let mut data = vec![];
        if f.open_stream(dir.join(&n)).is_ok_and(|mut s| s.read_to_end(&mut data).is_ok()) {
            out.insert((tag >> 16) as u16, Val { kind: tag as u16, data });
        }
    }
    out
}

// ---------------------------------------------------------------- the other kinds of files

/// Reads an mbox file email by email, however large it is.
fn mbox(r: impl Read, f: &mut dyn FnMut(&[u8]) -> R<bool>) -> R<()> {
    let mut r = BufReader::with_capacity(1 << 20, r);
    let (mut cur, mut row): (Vec<u8>, Vec<u8>) = (vec![], vec![]);
    let (mut blank, mut any) = (true, false);
    loop {
        row.clear();
        if r.read_until(b'\n', &mut row).map_err(err)? == 0 {
            break;
        }
        if blank && row.starts_with(b"From ") {
            if any && !cur.is_empty() && !f(&cur)? {
                return Ok(());
            }
            cur.clear();
            (any, blank) = (true, false);
            continue;
        }
        any = true;
        blank = row == b"\n" || row == b"\r\n";
        // ">From " at the start of a line stands for "From ", and one more ">" for each time it was packed
        let quoted = row.first() == Some(&b'>') && row.iter().position(|c| *c != b'>').is_some_and(|n| row[n..].starts_with(b"From "));
        if cur.len() < MOST {
            cur.extend_from_slice(if quoted { &row[1..] } else { &row });
        }
    }
    if any && !cur.is_empty() {
        f(&cur)?;
    }
    Ok(())
}

fn header<'a>(raw: &'a [u8], name: &str) -> Option<std::borrow::Cow<'a, str>> {
    // only the headers are looked at: an email can be large
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").or_else(|| raw.windows(2).position(|w| w == b"\n\n")).unwrap_or(raw.len()).min(200_000);
    let head = String::from_utf8_lossy(&raw[..end.min(raw.len())]).replace("\r\n ", " ").replace("\r\n\t", " ").replace("\n ", " ").replace("\n\t", " ");
    let want = format!("{}:", name.to_ascii_lowercase());
    head.lines().find(|l| l.get(..want.len()).is_some_and(|k| k.eq_ignore_ascii_case(&want))).map(|l| std::borrow::Cow::Owned(l[want.len()..].trim().to_string()))
}

/// Google Takeout puts every email in one file; its labels say where each one belongs:
/// (folder, unread, starred).
fn labels(raw: &[u8]) -> Option<(String, bool, bool)> {
    let v = header(raw, "X-Gmail-Labels")?;
    // names with other letters are written as =?UTF-8?Q?...?=
    let v = mail_parser::MessageParser::default().parse(format!("Subject: {v}\r\n\r\n").as_bytes()).and_then(|m| m.subject().map(String::from)).unwrap_or(v.into_owned());
    let list: Vec<&str> = v.split(',').map(|l| l.trim().trim_matches('"')).filter(|l| !l.is_empty()).collect();
    let has = |n: &str| list.iter().any(|l| l.eq_ignore_ascii_case(n));
    let folder = if has("Trash") { "Trash" } else if has("Spam") { "Spam" } else if has("Drafts") || has("Draft") { "Drafts" } else if has("Sent") && !has("Inbox") { "Sent" } else {
        let own = list.iter().find(|l| !["inbox", "important", "opened", "unread", "starred", "archived", "sent", "chat"].contains(&l.to_lowercase().as_str()) && !l.to_lowercase().starts_with("category "));
        if has("Inbox") { "Inbox" } else { own.copied().unwrap_or("Archive") }
    };
    Some((folder.to_string(), has("Unread"), has("Starred")))
}

fn one_mail(raw: &[u8], folder: &str, takeout: bool, out: &mut dyn Sink) -> R<()> {
    if let Some((f, unread, star)) = labels(raw).filter(|_| takeout) {
        return out.mail(&f, raw, !unread, star);
    }
    // Thunderbird and Unix mail write what was read into the email itself
    let status = header(raw, "Status").unwrap_or_default();
    let flags = header(raw, "X-Mozilla-Status").and_then(|s| u32::from_str_radix(s.trim(), 16).ok());
    if flags.is_some_and(|f| f & 8 != 0) {
        return Ok(()); // deleted, and only waiting to be swept away
    }
    let read = flags.map_or(status.is_empty() || status.contains('R'), |f| f & 1 != 0);
    let star = flags.is_some_and(|f| f & 4 != 0) || header(raw, "X-Status").is_some_and(|s| s.contains('F'));
    out.mail(folder, raw, read, star)
}

/// Apple Mail's .emlx: a line with the length, the email, and Apple's own notes.
fn emlx(raw: &[u8]) -> &[u8] {
    let Some(n) = raw.iter().take(20).position(|b| *b == b'\n') else { return raw };
    match std::str::from_utf8(&raw[..n]).ok().and_then(|s| s.trim().parse::<usize>().ok()) {
        Some(len) => raw.get(n + 1..n + 1 + len).unwrap_or(&raw[n + 1..]),
        None => raw,
    }
}

fn vcards(text: &str, out: &mut dyn Sink) -> R<()> {
    let mut cur = String::new();
    for l in text.lines() {
        if l.trim().eq_ignore_ascii_case("BEGIN:VCARD") {
            cur.clear();
        }
        cur.push_str(l);
        cur.push('\n');
        if l.trim().eq_ignore_ascii_case("END:VCARD") {
            if let Some((_, d)) = crate::vcard::read(&cur) {
                out.contact(d)?;
            }
            cur.clear();
        }
    }
    Ok(())
}

fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let first = text.lines().next().unwrap_or("");
    let sep = [',', ';', '\t'].into_iter().max_by_key(|s| first.matches(*s).count()).unwrap_or(',');
    let (mut rows, mut row, mut cell, mut quoted) = (vec![], vec![], String::new(), false);
    let mut it = text.chars().peekable();
    while let Some(ch) = it.next() {
        match ch {
            '"' if quoted && it.peek() == Some(&'"') => {
                cell.push('"');
                it.next();
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => row.push(std::mem::take(&mut cell)),
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell).trim_end_matches('\r').to_string());
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// Contacts as Outlook, Google and others write them into a table.
fn csv(text: &str, out: &mut dyn Sink) -> R<()> {
    let rows = csv_rows(text.trim_start_matches('\u{feff}'));
    let Some(head) = rows.first() else { return Ok(()) };
    let clean = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let head: Vec<String> = head.iter().map(|h| clean(h)).collect();
    let col = |names: &[&str]| names.iter().find_map(|n| head.iter().position(|h| h == n));
    let of = [
        ("firstName", col(&["firstname", "givenname"])), ("lastName", col(&["lastname", "familyname", "surname"])), ("displayName", col(&["name", "displayname", "fullname", "fileas"])), ("nickname", col(&["nickname"])),
        ("email", col(&["emailaddress", "email1value", "email", "email1", "primaryemail", "mail"])), ("email2", col(&["email2address", "email2value", "email2", "secondaryemail"])),
        ("phoneWork", col(&["businessphone", "workphone"])), ("phoneHome", col(&["homephone", "phone2value", "phone"])), ("phoneMobile", col(&["mobilephone", "mobile", "phone1value", "mobilenumber"])),
        ("org", col(&["company", "organization1name", "organizationname", "organization"])), ("jobTitle", col(&["jobtitle", "organization1title", "organizationtitle", "title"])), ("department", col(&["department", "organizationdepartment"])),
        ("website", col(&["webpage", "website1value", "website"])), ("address", col(&["homestreet", "address1street", "businessstreet", "homeaddress"])), ("city", col(&["homecity", "address1city", "businesscity"])),
        ("region", col(&["homestate", "address1region", "businessstate"])), ("postal", col(&["homepostalcode", "address1postalcode", "businesspostalcode", "homezipcode"])), ("country", col(&["homecountryregion", "homecountry", "address1country", "businesscountryregion"])),
        ("birthday", col(&["birthday"])), ("notes", col(&["notes"])),
    ];
    if of[4].1.is_none() && of[0].1.is_none() && of[2].1.is_none() {
        return Err("This table has no names or email addresses in columns that Tamurt knows.".into());
    }
    for r in &rows[1..] {
        let mut d = json!({});
        for (k, c) in &of {
            d[*k] = json!(c.and_then(|c| r.get(c)).map(|v| v.trim()).unwrap_or(""));
        }
        // Google writes several values into one cell
        d["email"] = json!(d["email"].as_str().unwrap_or("").split(" ::: ").next().unwrap_or(""));
        if d["displayName"] == "" {
            let n = format!("{} {}", d["firstName"].as_str().unwrap_or(""), d["lastName"].as_str().unwrap_or("")).trim().to_string();
            d["displayName"] = json!(if n.is_empty() { d["email"].as_str().unwrap_or("").to_string() } else { n });
        }
        // other ways of writing a day can't be told apart (3/4 is March or April)
        if !d["birthday"].as_str().unwrap_or("").chars().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == '-' } else { c.is_ascii_digit() }) {
            d["birthday"] = json!("");
        }
        if d["displayName"] != "" {
            out.contact(d)?;
        }
    }
    Ok(())
}

fn text_of(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) if b.starts_with(&[0xff, 0xfe]) => encoding_rs::UTF_16LE.decode(b).0.into_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(b).0.into_owned(),
    }
}

fn slurp(r: &mut dyn Read) -> R<Vec<u8>> {
    let mut b = vec![];
    r.take(MOST as u64).read_to_end(&mut b).map_err(err)?;
    Ok(b)
}

/// One file by its name; `folder` is where its emails go. Something Tamurt can't use is left alone.
fn stream(name: &str, folder: &str, r: &mut dyn Read, out: &mut dyn Sink) -> R<bool> {
    let low = name.to_lowercase();
    let end = |e: &str| low.ends_with(e);
    if end(".mbox") || end(".mbx") || end(".mbs") || (!low.contains('.') && !low.starts_with('.')) {
        let mut takeout = None;
        mbox(r, &mut |raw| {
            if header(raw, "From").is_none() && header(raw, "Date").is_none() && header(raw, "Subject").is_none() {
                return Ok(true); // not an email
            }
            let t = *takeout.get_or_insert_with(|| header(raw, "X-Gmail-Labels").is_some());
            one_mail(raw, folder, t, out)?;
            Ok(!out.stop())
        })?;
    } else if end(".eml") {
        one_mail(&slurp(r)?, folder, false, out)?;
    } else if end(".emlx") {
        one_mail(emlx(&slurp(r)?), folder, false, out)?;
    } else if end(".msg") {
        let (i, names) = msg(std::io::Cursor::new(slurp(r)?))?;
        outlook_item(&i, folder, &names, out)?;
    } else if end(".ics") || end(".ical") {
        out.calendar(&text_of(&slurp(r)?))?;
    } else if end(".vcf") {
        vcards(&text_of(&slurp(r)?), out)?;
    } else if end(".csv") {
        csv(&text_of(&slurp(r)?), out)?;
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// "Takeout/Mail/All mail.mbox" and "Work/2024/letter.eml": the folder the emails go into.
fn place(path: &str) -> String {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    let dir = dir.trim_start_matches("Takeout/").trim_start_matches("Mail/");
    let dir = if dir == "Takeout" || dir == "Mail" { "" } else { dir };
    let low = file.to_lowercase();
    if low.ends_with(".eml") || low.ends_with(".emlx") || low.ends_with(".msg") {
        return dir.to_string();
    }
    // Thunderbird: "Projects.sbd/2024"; Apple Mail: "Projects.mbox/mbox"
    let stem = file.rsplit_once('.').map_or(file, |f| f.0);
    let dir = dir.replace(".sbd", "").replace(".mbox", "");
    if stem == "mbox" { dir } else if dir.is_empty() { stem.to_string() } else { format!("{dir}/{stem}") }
}

fn read(path: &Path, out: &mut dyn Sink) -> R<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    match kind_of(path) {
        "outlook" => outlook(path, out),
        "archive" => {
            let mut z = zip::ZipArchive::new(BufReader::new(std::fs::File::open(path).map_err(err)?)).map_err(|_| "This .zip file is damaged.")?;
            for n in 0..z.len() {
                if out.stop() {
                    return Ok(());
                }
                let Ok(mut f) = z.by_index(n) else { out.broken(); continue };
                let inside = f.name().map(|n| n.replace('\\', "/")).unwrap_or_else(|_| format!("Import/{n}"));
                if f.is_dir() || inside.contains("__MACOSX") {
                    continue;
                }
                let file = inside.rsplit('/').next().unwrap_or("").to_string();
                if stream(&file, &place(&inside), &mut f, out).is_err() {
                    out.broken();
                }
            }
            Ok(())
        }
        "folder" => {
            let mut todo = vec![path.to_path_buf()];
            while let Some(d) = todo.pop() {
                let mut list: Vec<PathBuf> = std::fs::read_dir(&d).map_err(err)?.flatten().map(|e| e.path()).collect();
                list.sort();
                for p in list {
                    if out.stop() {
                        return Ok(());
                    }
                    if p.is_dir() {
                        todo.push(p);
                        continue;
                    }
                    let inside = p.strip_prefix(path).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                    let file = inside.rsplit('/').next().unwrap_or("").to_string();
                    let Ok(mut f) = std::fs::File::open(&p) else { out.broken(); continue };
                    if stream(&file, &place(&inside), &mut f, out).is_err() {
                        out.broken();
                    }
                }
            }
            Ok(())
        }
        "" => Err("Tamurt can't read this kind of file. Choose .pst, .ost, .mbox, .eml, .msg, .zip, .ics, .vcf or .csv.".into()),
        _ => {
            let mut f = std::fs::File::open(path).map_err(|e| format!("The file could not be opened: {e}"))?;
            if f.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
                return Err("This file is empty.".into());
            }
            stream(&name, "", &mut f, out).map(|_| ())
        }
    }
}

fn short(path: &Path) -> String {
    let n = if path.is_dir() { path.file_name() } else { path.file_stem() };
    n.map(|n| n.to_string_lossy().trim().to_string()).filter(|n| !n.is_empty()).unwrap_or("Import".into())
}

/// Opening an .ost while Outlook runs fails with a Windows message nobody understands.
fn plain(e: String) -> String {
    if e.contains("os error 32") || e.contains("os error 33") { "Another program uses this file. Close Outlook and try again.".into() } else { e }
}

pub fn look(path: &Path) -> Found {
    let kind = kind_of(path);
    let base = Found { path: path.display().to_string(), name: short(path), kind: kind.into(), size: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0), ..Default::default() };
    let got = if kind == "outlook" {
        outlook_count(path)
    } else {
        let mut n = Counting(Found::default());
        read(path, &mut n).map(|_| n.0)
    };
    match got {
        Ok(f) => {
            let none = f.emails + f.contacts + f.events + f.tasks + f.notes == 0;
            Found { path: base.path, name: base.name, kind: base.kind, size: base.size, error: if none { "Nothing in this file can be imported.".into() } else { String::new() }, ..f }
        }
        Err(e) => Found { error: plain(e), ..base },
    }
}

pub fn run(c: &Connection, paths: &[PathBuf], choice: &Choice, told: &mut dyn FnMut(&Done)) -> R<Done> {
    let local = db::local_account_id(c)?;
    let known: HashSet<String> = db::records(c, "contact")?.iter().filter_map(|r| r.data["email"].as_str().filter(|e| !e.is_empty()).or(r.data["displayName"].as_str()).map(str::to_lowercase)).collect();
    let mut k = Keeping { c, choice, file: String::new(), local, top: None, made: HashMap::new(), ids: HashMap::new(), emails: known, calendar: None, done: Done::default(), told, open: 0 };
    for p in paths {
        k.file = short(p);
        (k.top, k.calendar) = (None, None);
        k.made.clear();
        c.execute_batch("BEGIN").map_err(err)?;
        let r = read(p, &mut k);
        // what came in before something went wrong stays
        c.execute_batch("COMMIT").map_err(err)?;
        k.open = 0;
        if let Err(e) = r {
            k.done.problems.push(format!("{}: {}", k.file, plain(e)));
        }
        if k.stop() {
            k.done.stopped = true;
            break;
        }
    }
    (k.told)(&k.done);
    Ok(k.done)
}

// ---------------------------------------------------------------- for the interface

/// Outlook's files where Outlook keeps them on this computer.
#[tauri::command(async)]
pub fn movein_nearby() -> Vec<Found> {
    let mut dirs: Vec<PathBuf> = vec![];
    if cfg!(windows) {
        let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
        if let Some(h) = var("USERPROFILE") {
            for d in ["Documents", "OneDrive\\Documents"] {
                dirs.push(h.join(d).join("Outlook Files"));
            }
        }
        if let Some(l) = var("LOCALAPPDATA") {
            dirs.push(l.join("Microsoft").join("Outlook"));
        }
    }
    let mut out: Vec<Found> = dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|l| l.flatten().map(|e| e.path()))
        .filter(|p| kind_of(p) == "outlook")
        .map(|p| Found { path: p.display().to_string(), name: short(&p), kind: "outlook".into(), size: std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0), ..Default::default() })
        .collect();
    out.sort_by_key(|f| std::cmp::Reverse(f.size));
    out
}

/// Lets the person choose files, or a folder of them.
#[tauri::command]
pub async fn movein_pick(app: AppHandle, folder: bool) -> R<Vec<String>> {
    crate::send::blocking(move || {
        #[cfg(desktop)]
        {
            use tauri_plugin_dialog::DialogExt;
            let d = app.dialog().file().set_directory(crate::commands::downloads_dir());
            let got = if folder {
                d.set_title("Choose a folder with emails").blocking_pick_folder().map(|p| vec![p])
            } else {
                d.set_title("Choose files to import").add_filter("Mail, calendars and contacts", &["pst", "ost", "mbox", "mbx", "eml", "emlx", "msg", "zip", "ics", "vcf", "csv"]).add_filter("All files", &["*"]).blocking_pick_files()
            };
            got.unwrap_or_default().into_iter().map(|p| p.into_path().map(|p| p.display().to_string()).map_err(err)).collect()
        }
        #[cfg(target_os = "android")]
        {
            let _ = (app, folder);
            Ok(crate::android::pick_file()?.into_iter().collect())
        }
        #[cfg(not(any(desktop, target_os = "android")))]
        {
            let _ = (app, folder);
            Ok(vec![])
        }
    })
    .await
}

#[tauri::command]
pub async fn movein_look(paths: Vec<String>) -> R<Vec<Found>> {
    crate::send::blocking(move || Ok(paths.iter().map(|p| look(Path::new(p))).collect())).await
}

#[tauri::command]
pub async fn movein_run(app: AppHandle, state: State<'_, AppState>, paths: Vec<String>, choice: Choice) -> R<Done> {
    let db = state.db_path.clone();
    let done = crate::send::blocking(move || {
        STOP.store(false, Ordering::Relaxed);
        let c = db::open(&db)?;
        let mut last = std::time::Instant::now();
        let app2 = app.clone();
        let r = run(&c, &paths.iter().map(PathBuf::from).collect::<Vec<_>>(), &choice, &mut |d| {
            if last.elapsed().as_millis() > 150 {
                last = std::time::Instant::now();
                let _ = app2.emit("movein-progress", d.clone());
            }
        })?;
        let _ = app.emit("calendar-changed", 0);
        let _ = app.emit("mail-changed", json!({ "accountId": 0, "folderIds": [] }));
        Ok(r)
    })
    .await?;
    Ok(done)
}

#[tauri::command]
pub fn movein_stop() {
    STOP.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        db::save_record(&c, &Record { id: 0, kind: "book".into(), parent_id: 0, data: json!({ "name": "Personal", "kind": "personal" }) }).unwrap();
        c
    }
    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("tamurt-movein-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn all() -> Choice {
        Choice { mail: true, contacts: true, calendar: true, notes: true, without: vec![] }
    }
    fn rows(c: &Connection, sql: &str) -> Vec<String> {
        let mut st = c.prepare(sql).unwrap();
        let v = st.query_map([], |r| r.get(0)).unwrap().flatten().collect();
        v
    }

    fn put(d: &Path, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
        let p = d.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
        p
    }
    fn mail(n: usize, more: &str) -> String {
        format!("From: Tom <tom@example.com>\nTo: me@example.com\nSubject: Letter {n}\nDate: Fri, 18 Dec 2026 10:00:00 +0000\nMessage-ID: <l{n}@example.com>\n{more}\nHello {n}\n\n>From here on it is quoted.\n")
    }

    #[test]
    fn mail_archives() {
        let (c, d) = (store(), dir());
        let one = |n, more: &str| format!("From tom@example.com Fri Dec 18 10:00:00 2026\n{}\n", mail(n, more));
        let thunderbird = put(&d, "Projects.mbox", one(1, "X-Mozilla-Status: 0005\n") + &one(2, "X-Mozilla-Status: 0000\n") + &one(3, "X-Mozilla-Status: 0009\n"));
        let takeout = put(&d, "All mail.mbox", one(4, "X-Gmail-Labels: Inbox,Important,Unread\n") + &one(5, "X-Gmail-Labels: Archived,Trips/Rome,Starred,Opened\n") + &one(6, "X-Gmail-Labels: =?UTF-8?Q?Sent,Opened?=\n") + &one(7, "X-Gmail-Labels: Archived,Opened\n"));
        let f = look(&takeout);
        assert_eq!((f.emails, f.folders.len(), f.error.as_str()), (4, 4, ""));
        let r = run(&c, &[thunderbird.clone(), takeout], &all(), &mut |_| {}).unwrap();
        assert_eq!((r.emails, r.known, r.broken, r.problems.len()), (6, 0, 0, 0), "the deleted one stays out: {r:?}");
        let where_ = "SELECT COALESCE(g.name||'/','')||COALESCE(p.name||'/','')||f.name||' '||m.subject||' '||m.is_read||m.starred FROM messages m JOIN folders f ON f.id=m.folder_id LEFT JOIN folders p ON p.id=f.parent_id LEFT JOIN folders g ON g.id=p.parent_id ORDER BY m.id";
        assert_eq!(rows(&c, where_), ["Projects Letter 1 11", "Projects Letter 2 00", "All mail/Inbox Letter 4 00", "All mail/Trips/Rome Letter 5 11", "All mail/Sent Letter 6 10", "All mail/Archive Letter 7 10"]);
        assert!(rows(&c, "SELECT body_text FROM messages LIMIT 1")[0].contains("\nFrom here on"), "taken out of its quotes");
        // the same file again, and one folder left out
        let r = run(&c, &[thunderbird], &all(), &mut |_| {}).unwrap();
        assert_eq!((r.emails, r.known), (0, 2));
        let more = put(&d, "More.mbox", one(8, "X-Gmail-Labels: Inbox\n") + &one(9, "X-Gmail-Labels: Spam\n"));
        let r = run(&c, &[more], &Choice { without: vec!["More|Spam".into()], ..all() }, &mut |_| {}).unwrap();
        assert_eq!((r.emails, r.known), (1, 0));
        // nothing that Tamurt can use
        assert!(!look(&put(&d, "notes.xyz", "x")).error.is_empty() && !look(&put(&d, "empty.mbox", "")).error.is_empty() && !look(&put(&d, "fake.pst", vec![0u8; 900])).error.is_empty());
        let r = run(&c, &[put(&d, "fake.pst", vec![0u8; 900])], &all(), &mut |_| {}).unwrap();
        assert_eq!(r.problems.len(), 1);
    }

    #[test]
    fn zips_folders_contacts_and_calendars() {
        let (c, d) = (store(), dir());
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Seminar\r\nDTSTART:20270107T100000Z\r\nDTEND:20270107T110000Z\r\nEND:VEVENT\r\nBEGIN:VTODO\r\nUID:t\r\nSUMMARY:Pack\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
        let zip = d.join("takeout.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
            use std::io::Write;
            for (n, t) in [("Takeout/Mail/Work.mbox", format!("From x\n{}", mail(1, ""))), ("Takeout/Calendar/me.ics", ics.into()), ("Takeout/Contacts/All.vcf", "BEGIN:VCARD\nFN:Ana\nEMAIL:ana@example.com\nEND:VCARD\n".into()), ("Takeout/readme.html", "<p>".into()), ("Letters/2024/a.eml", mail(2, ""))] {
                z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(t.as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        let f = look(&zip);
        assert_eq!((f.emails, f.contacts, f.events, f.tasks, f.error.as_str()), (2, 1, 1, 1, ""));
        let r = run(&c, &[zip.clone()], &all(), &mut |_| {}).unwrap();
        assert_eq!((r.emails, r.contacts, r.events, r.tasks, r.broken), (2, 1, 1, 1, 0));
        assert_eq!(rows(&c, "SELECT f.name||'<'||p.name FROM messages m JOIN folders f ON f.id=m.folder_id JOIN folders p ON p.id=f.parent_id ORDER BY m.id"), ["Work<takeout", "2024<Letters"]);
        assert_eq!(run(&c, &[zip], &all(), &mut |_| {}).unwrap().known, 5);
        // a folder of single emails, one of them Apple's
        let e = mail(3, "");
        put(&d, "old/2023/b.emlx", format!("{}\n{e}<plist></plist>", e.len()));
        put(&d, "old/c.eml", mail(4, ""));
        let r = run(&c, &[d.join("old")], &all(), &mut |_| {}).unwrap();
        assert_eq!(r.emails, 2);
        assert!(!rows(&c, "SELECT body_text FROM messages WHERE subject='Letter 3'")[0].contains("plist"));
        // tables of contacts: Outlook's and Google's
        let o = put(&d, "outlook.csv", "\u{feff}\"First Name\",\"Last Name\",\"Company\",\"Mobile Phone\",\"E-mail Address\",\"Notes\",\"Birthday\"\r\n\"Tom\",\"Keller\",\"Alps, Inc\",\"+41 79\",\"Tom@example.com\",\"two\nlines \"\"q\"\"\",\"3/4/1990\"\r\n\"\",\"\",\"\",\"\",\"\",\"\",\"\"\r\n");
        let g = put(&d, "google.csv", "First Name,Last Name,Organization Name,E-mail 1 - Label,E-mail 1 - Value,Phone 1 - Value\nLina,Moreau,Uni,* ,lina@example.com ::: l@x.ch,+33\nTom,K,,,tom@example.com,\n");
        let r = run(&c, &[o, g], &all(), &mut |_| {}).unwrap();
        assert_eq!((r.contacts, r.known), (2, 1), "Tom is there already");
        assert_eq!(rows(&c, "SELECT json_extract(data,'$.displayName')||'|'||json_extract(data,'$.org')||'|'||json_extract(data,'$.phoneMobile')||'|'||json_extract(data,'$.email')||'|'||json_extract(data,'$.birthday') FROM records WHERE kind='contact' ORDER BY id"), ["Ana|||ana@example.com|", "Tom Keller|Alps, Inc|+41 79|Tom@example.com|", "Lina Moreau|Uni|+33|lina@example.com|"]);
        assert!(!look(&put(&d, "bad.csv", "a,b\n1,2\n")).error.is_empty());
    }

    #[test]
    fn an_email_saved_by_outlook() {
        use std::io::Write;
        let (c, d) = (store(), dir());
        let p = d.join("Plan.msg");
        {
            let mut f = cfb::create(&p).unwrap();
            let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
            let mut put = |dir: &str, name: &str, data: Vec<u8>| f.create_stream(format!("{dir}/{name}")).unwrap().write_all(&data).unwrap();
            let fixed = |list: &[(u16, u16, u64)], head: usize| -> Vec<u8> {
                let mut b = vec![0u8; head];
                for (id, kind, v) in list {
                    b.extend(kind.to_le_bytes());
                    b.extend(id.to_le_bytes());
                    b.extend(6u32.to_le_bytes());
                    b.extend(v.to_le_bytes());
                }
                b
            };
            let at = (1_797_588_000_000u64 + 11_644_473_600_000) * 10_000;
            put("", "__properties_version1.0", fixed(&[(0x39, 0x40, at), (0x0e07, 3, 0), (0x17, 3, 2)], 32));
            put("", "__substg1.0_001A001F", wide("IPM.Note"));
            put("", "__substg1.0_0037001F", wide("\u{1}\u{4}RE: Zürich plan"));
            put("", "__substg1.0_0042001F", wide("Tom Keller"));
            put("", "__substg1.0_0065001F", wide("/O=EXCHANGE/CN=TOM"));
            put("", "__substg1.0_5D02001F", wide("tom@example.com"));
            put("", "__substg1.0_1000001F", wide("See the file.\r\n"));
            f.create_storage("/__recip_version1.0_#00000000").unwrap();
            f.create_storage("/__attach_version1.0_#00000000").unwrap();
            let mut put = |dir: &str, name: &str, data: Vec<u8>| f.create_stream(format!("{dir}/{name}")).unwrap().write_all(&data).unwrap();
            put("/__recip_version1.0_#00000000", "__properties_version1.0", fixed(&[(0x0c15, 3, 2)], 8));
            put("/__recip_version1.0_#00000000", "__substg1.0_3001001F", wide("Lina \"M\" Moreau"));
            put("/__recip_version1.0_#00000000", "__substg1.0_39FE001F", wide("lina@example.com"));
            put("/__attach_version1.0_#00000000", "__properties_version1.0", fixed(&[(0x3705, 3, 1)], 8));
            put("/__attach_version1.0_#00000000", "__substg1.0_3707001F", wide("Übersicht.pdf"));
            put("/__attach_version1.0_#00000000", "__substg1.0_37010102", b"%PDF-1.4 x".to_vec());
        }
        let r = run(&c, &[p], &all(), &mut |_| {}).unwrap();
        assert_eq!((r.emails, r.broken, r.problems.len()), (1, 0, 0));
        assert_eq!(rows(&c, "SELECT from_name||'|'||from_addr||'|'||cc_addrs||'|'||subject||'|'||body_text||'|'||date||'|'||is_read||'|'||priority||'|'||has_attachments FROM messages"), ["Tom Keller|tom@example.com|Lina M Moreau <lina@example.com>|RE: Zürich plan|See the file.\r\n|1797588000000|0|1|1"]);
        assert_eq!(rows(&c, "SELECT filename||':'||size||':'||mime FROM attachments"), ["Übersicht.pdf:10:application/pdf"]);
    }

    #[test]
    fn repeating_the_way_outlook_writes_it() {
        let n = |v: u32| v.to_le_bytes().to_vec();
        let h = |v: u16| v.to_le_bytes().to_vec();
        let day = |y, m, d| (chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap().signed_duration_since(chrono::NaiveDate::from_ymd_opt(1601, 1, 1).unwrap()).num_minutes()) as u32;
        let blob = |freq: u16, kind: u16, period: u32, own: Vec<u32>, end: u32, count: u32, gone: Vec<u32>, first: u32, last: u32| -> Vec<u8> {
            let mut b = [h(0x3004), h(0x3004), h(freq), h(kind), h(0), n(0), n(period), n(0)].concat();
            own.iter().for_each(|o| b.extend(n(*o)));
            b.extend([n(end), n(count), n(1), n(gone.len() as u32)].concat());
            gone.iter().for_each(|g| b.extend(n(*g)));
            b.extend([n(0), n(first), n(last), n(0x3006), n(0x3009), n(600), n(660), h(0)].concat());
            b
        };
        let z = |d: chrono::NaiveDateTime| d.format("%Y%m%dT%H%M%SZ").to_string();
        let r = |b: Vec<u8>| repeat(&b, &z).unwrap();
        let two = r(blob(0x200b, 1, 2, vec![0b10010], 0x2021, 9, vec![day(2027, 1, 7)], day(2027, 1, 4), day(2027, 3, 1)));
        assert_eq!(two.rule, "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH;UNTIL=20270301T100000Z");
        assert_eq!(two.skip[0].to_string(), "2027-01-07 10:00:00");
        assert_eq!(r(blob(0x200c, 3, 1, vec![0b111110, 5], 0x2023, 0, vec![], day(2027, 1, 29), 0)).rule, "FREQ=MONTHLY;INTERVAL=1;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1");
        assert_eq!(r(blob(0x200c, 3, 1, vec![0b100, 2], 0x2022, 6, vec![], day(2027, 1, 12), 0)).rule, "FREQ=MONTHLY;INTERVAL=1;BYDAY=2TU;COUNT=6");
        assert_eq!(r(blob(0x200d, 2, 12, vec![31], 0x2023, 0, vec![], day(2027, 12, 31), 0)).rule, "FREQ=YEARLY;INTERVAL=1;BYMONTH=12;BYMONTHDAY=31");
        assert_eq!(r(blob(0x200a, 0, 2880, vec![], 0x2023, 0, vec![], day(2027, 1, 1), 0)).rule, "FREQ=DAILY;INTERVAL=2");
        assert!(repeat(&[1, 2, 3], &z).is_none());
    }

    /// Real Outlook files: TAMURT_TEST_PST=<folder> cargo test --lib movein::tests::real -- --nocapture
    #[test]
    fn real_ones() {
        let Some(d) = std::env::var_os("TAMURT_TEST_PST") else { return };
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let c = store();
            let f = look(&e.path());
            println!("== {} {} emails {} contacts {} events {} tasks {} notes {} {:?}", f.name, f.error, f.emails, f.contacts, f.events, f.tasks, f.notes, f.folders);
            let t = std::time::Instant::now();
            let one = run(&c, &[e.path()], &all(), &mut |_| {}).unwrap();
            println!("   {one:?} in {:?}", t.elapsed());
            assert_eq!((one.emails + one.known, one.broken), (f.emails + one.known, 0));
            for l in rows(&c, "SELECT f.name||' | '||m.from_name||' <'||m.from_addr||'> to '||substr(m.to_addrs,1,60)||' | '||substr(m.subject,1,50)||' | '||datetime(m.date/1000,'unixepoch')||' | '||length(m.body_html)||'/'||length(m.body_text)||' files '||(SELECT group_concat(filename||':'||size) FROM attachments a WHERE a.message_id=m.id) FROM messages m JOIN folders f ON f.id=m.folder_id LIMIT 9").iter().chain(&rows(&c, "SELECT f.name||' | '||m.from_name||' <'||m.from_addr||'> to '||substr(m.to_addrs,1,60)||' | '||substr(m.subject,1,50)||' | '||length(m.body_html)||'/'||length(m.body_text)||' no files' FROM messages m JOIN folders f ON f.id=m.folder_id WHERE NOT EXISTS (SELECT 1 FROM attachments a WHERE a.message_id=m.id) LIMIT 5")).chain(&rows(&c, "SELECT kind||' '||substr(data,1,400) FROM records WHERE kind IN ('contact','task','page') OR (kind='event' AND (json_extract(data,'$.repeat')<>'none' OR json_extract(data,'$.allDay')=0)) LIMIT 14")) {
                println!("   {l}");
            }
            let two = run(&c, &[e.path()], &all(), &mut |_| {}).unwrap();
            assert_eq!((two.emails, two.contacts, two.events, two.tasks, two.notes, two.folders), (0, 0, 0, 0, 0, 0), "a second import makes no copies");
        }
    }
}
