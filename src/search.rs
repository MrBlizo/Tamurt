//! Search in all mail: an index of every email and of the text inside attached files, and the
//! words people know from Gmail (from:, has:attachment, before: ...).
//!
//! The index lives in the mail database (SQLite FTS5). Triggers note which emails changed;
//! a background thread reads them in small steps, so new mail is never held up.
use crate::db::{self, err, MsgHeader, R};
use chrono::{Duration as Days, Local, Months, NaiveDate};
use rusqlite::{params, params_from_iter, types::Value, Connection};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Bigger files are found by name only.
const MAX_FILE: i64 = 25_000_000;
/// This much text of a file is searchable.
const MAX_TEXT: usize = 400_000;

pub fn create(conn: &Connection) -> R<()> {
    let new = conn.query_row("SELECT 1 FROM sqlite_master WHERE name='search'", [], |_| Ok(())).is_err();
    if new {
        conn.execute_batch(
            "BEGIN;
             CREATE VIRTUAL TABLE search USING fts5(subject, sender, people, body, content='', contentless_delete=1, prefix='2 3', tokenize='unicode61 remove_diacritics 2');
             CREATE VIRTUAL TABLE search_files USING fts5(name, body, content='', contentless_delete=1, prefix='2 3', tokenize='unicode61 remove_diacritics 2');
             CREATE TABLE search_todo (id INTEGER PRIMARY KEY);
             CREATE TABLE search_files_todo (id INTEGER PRIMARY KEY);
             CREATE TRIGGER search_in AFTER INSERT ON messages BEGIN INSERT OR IGNORE INTO search_todo VALUES (new.id); END;
             CREATE TRIGGER search_up AFTER UPDATE OF subject, from_name, from_addr, to_addrs, cc_addrs, bcc_addrs, body_text ON messages BEGIN INSERT OR IGNORE INTO search_todo VALUES (new.id); END;
             CREATE TRIGGER search_out AFTER DELETE ON messages BEGIN DELETE FROM search WHERE rowid=old.id; DELETE FROM search_todo WHERE id=old.id; END;
             CREATE TRIGGER search_file_in AFTER INSERT ON attachments BEGIN INSERT OR IGNORE INTO search_files_todo VALUES (new.id); END;
             CREATE TRIGGER search_file_out AFTER DELETE ON attachments BEGIN DELETE FROM search_files WHERE rowid=old.id; DELETE FROM search_files_todo WHERE id=old.id; END;
             INSERT INTO search_todo SELECT id FROM messages;
             INSERT INTO search_files_todo SELECT id FROM attachments;
             COMMIT;",
        )
        .map_err(err)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- filling the index

/// Adds waiting emails to the index, newest first, for at most `budget`. True when none are left.
pub fn catch_up(conn: &Connection, budget: Duration) -> R<bool> {
    let started = Instant::now();
    loop {
        let rows: Vec<(i64, [String; 4])> = {
            let mut st = conn
                .prepare_cached(
                    "SELECT m.id, m.subject, m.from_name||' '||m.from_addr, m.to_addrs||' '||m.cc_addrs||' '||m.bcc_addrs, m.body_text
                     FROM messages m WHERE m.id IN (SELECT id FROM search_todo ORDER BY id DESC LIMIT 200)",
                )
                .map_err(err)?;
            let v = st.query_map([], |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]))).map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)?;
            v
        };
        if rows.is_empty() {
            conn.execute("DELETE FROM search_todo", []).map_err(err)?;
            return Ok(true);
        }
        let tx = conn.unchecked_transaction().map_err(err)?;
        for (id, [subject, sender, people, body]) in &rows {
            tx.execute("DELETE FROM search WHERE rowid=?1", [id]).map_err(err)?;
            let body = &body[..cut(body, MAX_TEXT)];
            tx.prepare_cached("INSERT INTO search(rowid, subject, sender, people, body) VALUES (?1,?2,?3,?4,?5)").map_err(err)?.execute(params![id, subject, sender, people, body]).map_err(err)?;
            tx.execute("DELETE FROM search_todo WHERE id=?1", [id]).map_err(err)?;
        }
        tx.commit().map_err(err)?;
        if started.elapsed() >= budget {
            return Ok(false);
        }
    }
}

/// Reads one waiting file into the index; false when none are left.
pub fn next_file(conn: &Connection) -> R<bool> {
    let Ok((id, name, mime, size)) = conn.query_row(
        "SELECT a.id, a.filename, a.mime, a.size FROM attachments a WHERE a.id=(SELECT MAX(id) FROM search_files_todo)",
        [],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?)),
    ) else {
        return Ok(conn.execute("DELETE FROM search_files_todo WHERE id=(SELECT MAX(id) FROM search_files_todo)", []).map_err(err)? > 0);
    };
    let put = |text: &str| -> R<()> {
        conn.execute("DELETE FROM search_files WHERE rowid=?1", [id]).map_err(err)?;
        conn.execute("INSERT INTO search_files(rowid, name, body) VALUES (?1,?2,?3)", params![id, name, text]).map_err(err)?;
        Ok(())
    };
    // first the name alone, and off the list: a file that breaks its reader is never tried twice
    let tx = conn.unchecked_transaction().map_err(err)?;
    put("")?;
    conn.execute("DELETE FROM search_files_todo WHERE id=?1", [id]).map_err(err)?;
    tx.commit().map_err(err)?;
    let kind = kind_of(&name, &mime);
    if !kind.is_empty() && size <= MAX_FILE {
        let data: Option<Vec<u8>> = conn.query_row("SELECT data FROM attachments WHERE id=?1", [id], |r| r.get(0)).unwrap_or(None);
        if let Some(text) = data.and_then(|d| text_in_time(d, kind, Duration::from_secs(20))) {
            let tx = conn.unchecked_transaction().map_err(err)?;
            put(&text[..cut(&text, MAX_TEXT)])?;
            tx.commit().map_err(err)?;
        }
    }
    Ok(true)
}

pub fn start(path: PathBuf) {
    std::thread::spawn(move || loop {
        if let Ok(c) = db::open(&path) {
            // small steps with pauses: reading a large mailbox for the first time must not slow anything down
            while !catch_up(&c, Duration::from_millis(250)).unwrap_or(true) || next_file(&c).unwrap_or(false) {
                std::thread::sleep(Duration::from_millis(40));
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    });
}

fn cut(s: &str, max: usize) -> usize {
    let mut n = s.len().min(max);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    n
}

// ---------------------------------------------------------------- text inside files

fn kind_of(name: &str, mime: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "pdf" => "pdf",
        "docx" | "docm" => "word",
        "pptx" | "pptm" => "slides",
        "xlsx" | "xlsm" | "xls" | "xlsb" | "ods" => "sheet",
        "txt" | "md" | "csv" | "tsv" | "log" | "json" | "xml" | "tex" | "bib" | "yml" | "yaml" => "text",
        "htm" | "html" => "html",
        "eml" => "email",
        _ if mime == "application/pdf" => "pdf",
        _ if mime == "message/rfc822" => "email",
        _ => "",
    }
}

/// Files come from strangers: a damaged one can make its reader fail or never finish, so it
/// gets a thread of its own and a time limit.
fn text_in_time(data: Vec<u8>, kind: &'static str, limit: Duration) -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            let _ = tx.send(std::panic::catch_unwind(move || text_of(&data, kind)).ok().flatten());
        })
        .ok()?;
    rx.recv_timeout(limit).ok().flatten()
}

pub fn text_of(data: &[u8], kind: &str) -> Option<String> {
    match kind {
        "pdf" => pdf_extract::extract_text_from_mem(data).ok(),
        "word" => office(data, |n| n == "word/document.xml" || n.starts_with("word/header") || n.starts_with("word/footer") || n == "word/footnotes.xml"),
        "slides" => office(data, |n| n.ends_with(".xml") && (n.starts_with("ppt/slides/slide") || n.starts_with("ppt/notesSlides/"))),
        "sheet" => {
            let mut out = String::new();
            for s in crate::files::sheets(data).ok()? {
                out.push_str(&s.name);
                for v in s.rows.iter().flatten().filter(|v| !v.is_null()) {
                    out.push(' ');
                    match v.as_str() {
                        Some(t) => out.push_str(t),
                        None => out.push_str(&v.to_string()),
                    }
                    if out.len() > MAX_TEXT {
                        return Some(out);
                    }
                }
                out.push('\n');
            }
            Some(out)
        }
        "text" => Some(String::from_utf8_lossy(data).into_owned()),
        "html" => Some(db::html_to_text(&String::from_utf8_lossy(data))),
        "email" => crate::files::email(data).ok().map(|m| format!("{} {} {} {}", m.subject, m.from, m.to, if m.text.is_empty() { db::html_to_text(&m.html) } else { m.text })),
        _ => None,
    }
}

/// The text of the parts of a Word or PowerPoint file that `want` picks.
fn office(data: &[u8], want: impl Fn(&str) -> bool) -> Option<String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(data)).ok()?;
    let names: Vec<String> = z.file_names().filter_map(|n| Some(n.ok()?.into_owned())).filter(|n| want(n)).collect();
    let mut out = String::new();
    for n in names {
        let mut xml = String::new();
        // a small file can unpack to an enormous one
        if z.by_name(&n).ok()?.take(30_000_000).read_to_string(&mut xml).is_err() {
            continue;
        }
        let mut rest = xml.as_str();
        while let Some(a) = rest.find('<') {
            out.push_str(&rest[..a]);
            let Some(b) = rest[a..].find('>') else { break };
            let tag = &rest[a + 1..a + b];
            // words are cut into runs anywhere; only paragraphs, cells, breaks and tabs separate them
            if ["/w:p", "/a:p", "w:br", "a:br", "w:tab", "/w:tc", "/a:tc"].iter().any(|t| tag.strip_prefix(t).is_some_and(|x| x.is_empty() || x.starts_with([' ', '/']))) {
                out.push(' ');
            }
            rest = &rest[a + b + 1..];
        }
        out.push('\n');
        if out.len() > MAX_TEXT {
            break;
        }
    }
    Some(out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
}

// ---------------------------------------------------------------- the words of a search

#[derive(Debug, Clone, PartialEq)]
enum Atom {
    /// words in the given columns ("" = everywhere, files included)
    Text(&'static str, String),
    File(String),
    Has(String),
    Is(String),
    In(String),
    Tag(String),
    Account(String),
    /// date from (inclusive), to (exclusive)
    Date(Option<i64>, Option<i64>),
    Size(bool, i64),
}

/// All clauses must hold; a clause holds when one of its alternatives does (OR).
#[derive(Debug, Clone, PartialEq)]
struct Clause {
    not: bool,
    any: Vec<Atom>,
}

fn day_start(d: NaiveDate) -> i64 {
    crate::calsync::local_midnight(d)
}

/// "2026-12-24", "24.12.2026", "2026-12", "2026", "today", "yesterday": first day, and the day after the last.
fn span(v: &str, today: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let v = v.trim().to_lowercase().replace('/', "-");
    let one = |d: NaiveDate| Some((d, d.succ_opt()?));
    match v.as_str() {
        "today" => return one(today),
        "yesterday" => return one(today.pred_opt()?),
        _ => {}
    }
    if let Ok(d) = NaiveDate::parse_from_str(&v, "%Y-%m-%d").or_else(|_| NaiveDate::parse_from_str(&v, "%d.%m.%Y")) {
        return one(d);
    }
    if let Some((y, m)) = v.split_once('-') {
        let d = NaiveDate::from_ymd_opt(y.parse().ok().filter(|y| (1970..=9000).contains(y))?, m.parse().ok()?, 1)?;
        return Some((d, d.checked_add_months(Months::new(1))?));
    }
    let y: i32 = v.parse().ok().filter(|y| (1970..=9000).contains(y))?;
    Some((NaiveDate::from_ymd_opt(y, 1, 1)?, NaiveDate::from_ymd_opt(y + 1, 1, 1)?))
}

/// "7d", "2w", "3m", "1y": that long before today.
fn ago(v: &str, today: NaiveDate) -> Option<NaiveDate> {
    let v = v.trim().to_lowercase();
    let unit = v.chars().last()?;
    let n: u32 = v[..v.len() - unit.len_utf8()].parse().ok().filter(|n| *n < 5000)?;
    match unit {
        'd' => today.checked_sub_signed(Days::days(n as i64)),
        'w' => today.checked_sub_signed(Days::weeks(n as i64)),
        'm' => today.checked_sub_months(Months::new(n)),
        'y' => today.checked_sub_months(Months::new(n * 12)),
        _ => None,
    }
}

fn bytes(v: &str) -> Option<i64> {
    let v = v.trim().to_lowercase();
    let v = v.strip_suffix('b').unwrap_or(&v);
    let (n, by) = match v.chars().last()? {
        'k' => (&v[..v.len() - 1], 1024.0),
        'm' => (&v[..v.len() - 1], 1024.0 * 1024.0),
        'g' => (&v[..v.len() - 1], 1024.0 * 1024.0 * 1024.0),
        _ => (v, 1.0),
    };
    n.parse::<f64>().ok().filter(|n| *n >= 0.0).map(|n| (n * by) as i64)
}

fn atom(key: &str, v: &str, today: NaiveDate) -> Option<Atom> {
    let low = v.to_lowercase();
    Some(match key {
        "from" => Atom::Text("sender", v.into()),
        "to" | "cc" | "bcc" => Atom::Text("people", v.into()),
        "subject" => Atom::Text("subject", v.into()),
        "body" | "text" => Atom::Text("body", v.into()),
        "file" | "filename" => Atom::File(v.into()),
        "has" if matches!(low.as_str(), "attachment" | "attachments" | "file" | "files" | "link" | "note") => Atom::Has(low),
        "is" if matches!(low.as_str(), "unread" | "read" | "starred" | "replied" | "forwarded" | "important" | "pinned" | "muted" | "snoozed") => Atom::Is(low),
        "in" => Atom::In(low),
        "tag" | "label" => Atom::Tag(low),
        "account" => Atom::Account(low),
        "after" | "since" => Atom::Date(Some(day_start(span(v, today)?.0)), None),
        "before" => Atom::Date(None, Some(day_start(span(v, today)?.0))),
        "on" | "date" => span(v, today).map(|(a, b)| Atom::Date(Some(day_start(a)), Some(day_start(b))))?,
        "older_than" | "older" => Atom::Date(None, Some(day_start(ago(v, today)?))),
        "newer_than" | "newer" => Atom::Date(Some(day_start(ago(v, today)?)), None),
        "larger" => Atom::Size(true, bytes(v)?),
        "smaller" => Atom::Size(false, bytes(v)?),
        _ => return None,
    })
}

/// Splits at spaces, but keeps "quoted words" and key:"quoted words" together.
fn pieces(text: &str) -> Vec<(String, bool)> {
    let (mut out, mut cur, mut quoted, mut had) = (vec![], String::new(), false, false);
    for c in text.chars() {
        match c {
            '"' | '\u{201c}' | '\u{201d}' | '\u{201e}' => (quoted, had) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push((std::mem::take(&mut cur), had));
                }
                had = false;
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push((cur, had));
    }
    out
}

fn parse(text: &str, plain: &'static str, today: NaiveDate) -> Vec<Clause> {
    let mut out: Vec<Clause> = vec![];
    let mut or = false;
    for (p, quoted) in pieces(text) {
        if p == "OR" && !quoted {
            or = !out.is_empty();
            continue;
        }
        let (not, w) = match p.strip_prefix('-') {
            Some(w) if !w.is_empty() && !quoted || p.starts_with('-') && p.contains(':') => (true, w),
            _ => (false, p.as_str()),
        };
        // "10:30" or "Re:" are words; only known keys with a value are more
        let a = w.split_once(':').filter(|(_, v)| !v.trim().is_empty()).and_then(|(k, v)| atom(&k.to_lowercase(), v, today)).unwrap_or_else(|| Atom::Text(plain, w.into()));
        match out.last_mut() {
            Some(last) if or && last.not == not => last.any.push(a),
            _ => out.push(Clause { not, any: vec![a] }),
        }
        or = false;
    }
    out
}

/// A phrase for FTS5 whose last word may go on; None when there is nothing to look up.
fn phrase(v: &str) -> Option<String> {
    let words: Vec<&str> = v.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    (!words.is_empty()).then(|| format!("\"{}\" *", words.join(" ")))
}

/// Chinese, Japanese and Thai don't put spaces between words, so the index has no words to
/// look up; these are searched letter by letter.
fn no_spaces(v: &str) -> bool {
    v.chars().any(|c| matches!(c as u32, 0x0e00..=0x0e7f | 0x3040..=0x30ff | 0x3400..=0x9fff | 0xf900..=0xfaff))
}

fn mine(conn: &Connection) -> Vec<String> {
    let mut st = match conn.prepare("SELECT lower(email) FROM accounts WHERE email<>''") {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    let v = st.query_map([], |r| r.get(0)).map(|x| x.flatten().collect()).unwrap_or_default();
    v
}

fn role_of(v: &str) -> Option<&'static str> {
    Some(match v {
        "inbox" => "inbox",
        "sent" => "sent",
        "drafts" | "draft" => "drafts",
        "trash" | "bin" | "deleted" => "trash",
        "junk" | "spam" => "junk",
        "archive" | "archived" => "archive",
        "templates" => "templates",
        "outbox" => "outbox",
        _ => return None,
    })
}

/// The plus before m.id keeps SQLite from collecting every match and sorting it: it walks the
/// emails from the newest and stops when there are enough (index idx_msg_date).
fn sql(a: &Atom, conn: &Connection, p: &mut Vec<Value>) -> Option<String> {
    let mut arg = |v: Value| {
        p.push(v);
        p.len()
    };
    let like = |v: &str| Value::Text(format!("%{}%", v.replace(['%', '_'], "")));
    Some(match a {
        Atom::Text(col, v) if matches!(*col, "sender" | "people") && v.eq_ignore_ascii_case("me") => {
            let col = if *col == "sender" { "lower(m.from_addr)" } else { "lower(m.to_addrs||' '||m.cc_addrs||' '||m.bcc_addrs)" };
            let list: Vec<String> = mine(conn).into_iter().map(|e| format!("instr({col}, ?{})>0", arg(Value::Text(e)))).collect();
            if list.is_empty() { "0".into() } else { format!("({})", list.join(" OR ")) }
        }
        Atom::Text(col, v) if no_spaces(v) => {
            let n = arg(like(v));
            let has = |c: &str| col.is_empty() || col.split(' ').any(|x| x == c);
            let mut ors = vec![];
            for (c, s) in [("subject", "m.subject"), ("sender", "m.from_name"), ("people", "m.to_addrs"), ("body", "m.body_text")] {
                if has(c) {
                    ors.push(format!("{s} LIKE ?{n}"));
                }
            }
            if has("files") {
                ors.push(format!("+m.id IN (SELECT message_id FROM attachments WHERE filename LIKE ?{n})"));
            }
            format!("({})", ors.join(" OR "))
        }
        Atom::Text(col, v) => {
            let ph = phrase(v)?;
            let cols: Vec<&str> = col.split(' ').filter(|c| !c.is_empty() && *c != "files").collect();
            let n = arg(Value::Text(if cols.is_empty() { ph.clone() } else { format!("{{{}}} : {ph}", cols.join(" ")) }));
            let hit = format!("SELECT rowid FROM search WHERE search MATCH ?{n}");
            if col.is_empty() || col.contains("files") {
                let f = arg(Value::Text(ph));
                let files = format!("SELECT message_id FROM attachments WHERE id IN (SELECT rowid FROM search_files WHERE search_files MATCH ?{f})");
                // your own notes on emails count as well
                let note = if col.is_empty() {
                    format!(" UNION ALL SELECT id FROM messages WHERE message_id IN (SELECT json_extract(l.value,'$.id') FROM records r, json_each(r.data,'$.links') l WHERE r.kind='page' AND json_extract(l.value,'$.kind')='mail' AND json_extract(r.data,'$.deleted') IS NULL AND json_extract(r.data,'$.title')||' '||json_extract(r.data,'$.text') LIKE ?{})", arg(like(v)))
                } else {
                    String::new()
                };
                format!("+m.id IN ({hit} UNION ALL {files}{note})")
            } else {
                format!("+m.id IN ({hit})")
            }
        }
        Atom::File(v) => {
            let n = arg(like(v));
            format!("+m.id IN (SELECT message_id FROM attachments WHERE filename LIKE ?{n})")
        }
        Atom::Has(v) => match v.as_str() {
            "link" => "m.body_text LIKE '%http%'".into(),
            "note" => "m.message_id IN (SELECT json_extract(l.value,'$.id') FROM records r, json_each(r.data,'$.links') l WHERE r.kind='page' AND json_extract(l.value,'$.kind')='mail' AND json_extract(r.data,'$.deleted') IS NULL)".into(),
            _ => "m.has_attachments=1".into(),
        },
        Atom::Is(v) => match v.as_str() {
            "unread" => "m.is_read=0",
            "read" => "m.is_read=1",
            "starred" => "m.starred=1",
            "replied" => "m.replied=1",
            "forwarded" => "m.forwarded=1",
            "important" => "m.priority<3",
            "pinned" => "m.pinned=1",
            "muted" => "m.muted=1",
            _ => "m.snooze_until>0 AND m.snooze_until<8000000000000000",
        }
        .into(),
        Atom::In(v) if matches!(v.as_str(), "anywhere" | "all") => "1".into(),
        Atom::In(v) => match role_of(v) {
            Some(r) => format!("f.role='{r}'"),
            None => {
                let n = arg(like(v));
                format!("f.name LIKE ?{n}")
            }
        },
        Atom::Tag(v) => {
            let (a, b) = (arg(Value::Text(v.clone())), arg(Value::Text(v.clone())));
            format!("EXISTS (SELECT 1 FROM records t WHERE t.kind='tag' AND (lower(json_extract(t.data,'$.name'))=?{a} OR lower(json_extract(t.data,'$.key'))=?{b}) AND instr(','||m.tags||',', ','||json_extract(t.data,'$.key')||',')>0)")
        }
        Atom::Account(v) => {
            let n = arg(like(v));
            format!("m.account_id IN (SELECT id FROM accounts WHERE email LIKE ?{n} OR name LIKE ?{n})")
        }
        Atom::Date(a, b) => format!("m.date>={} AND m.date<{}", a.unwrap_or(i64::MIN), b.unwrap_or(i64::MAX)),
        Atom::Size(larger, n) => format!("m.size{}{n}", if *larger { ">" } else { "<" }),
    })
}

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchQuery {
    pub text: String,
    /// where plain words are looked up: subject, from, to, body, files (empty = everywhere)
    pub fields: Vec<String>,
    pub folder_ids: Vec<i64>,
    pub account_id: Option<i64>,
    pub limit: i64,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    #[serde(flatten)]
    pub header: MsgHeader,
    /// attached files that hold the words
    pub found_in: Vec<String>,
}

/// The columns for plain words, as one string.
fn plain(fields: &[String]) -> &'static str {
    let has = |f: &str| fields.iter().any(|x| x == f);
    let all = fields.is_empty() || ["subject", "from", "to", "body"].iter().all(|f| has(f));
    if all {
        return "";
    }
    // a handful of fixed strings, so that a query can keep them without copying
    match (has("subject"), has("from"), has("to"), has("body")) {
        (true, true, true, false) => "subject sender people",
        (true, true, false, true) => "subject sender body files",
        (true, false, true, true) => "subject people body files",
        (false, true, true, true) => "sender people body files",
        (true, true, false, false) => "subject sender",
        (true, false, true, false) => "subject people",
        (true, false, false, true) => "subject body files",
        (false, true, true, false) => "sender people",
        (false, true, false, true) => "sender body files",
        (false, false, true, true) => "people body files",
        (true, false, false, false) => "subject",
        (false, true, false, false) => "sender",
        (false, false, true, false) => "people",
        (false, false, false, true) => "body files",
        _ => "",
    }
}

fn where_of(conn: &Connection, q: &SearchQuery, clauses: &[Clause]) -> (String, Vec<Value>) {
    let mut p = vec![];
    let mut all = vec![];
    for c in clauses {
        let any: Vec<String> = c.any.iter().filter_map(|a| sql(a, conn, &mut p)).collect();
        if !any.is_empty() {
            all.push(format!("{}({})", if c.not { "NOT " } else { "" }, any.join(" OR ")));
        }
    }
    let ids = |v: &[i64]| v.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    if !q.folder_ids.is_empty() {
        all.push(format!("m.folder_id IN ({})", ids(&q.folder_ids)));
    }
    if let Some(a) = q.account_id {
        all.push(format!("m.account_id={a}"));
    }
    // the synced settings are nobody's email
    all.push(format!("m.snooze_until<{}", crate::setsync::HIDDEN));
    // like other mail apps: Junk and Trash only when asked for
    if q.folder_ids.is_empty() && !clauses.iter().any(|c| c.any.iter().any(|a| matches!(a, Atom::In(_)))) {
        all.push("f.role NOT IN ('junk','trash')".into());
    }
    (if all.is_empty() { "1".into() } else { all.join(" AND ") }, p)
}

fn hits(conn: &Connection, cond: &str, p: Vec<Value>, limit: i64, clauses: &[Clause]) -> R<Vec<Hit>> {
    let ids: Vec<i64> = {
        let mut st = conn.prepare(&format!("SELECT m.id FROM messages m JOIN folders f ON f.id=m.folder_id WHERE {cond} ORDER BY m.date DESC LIMIT {limit}")).map_err(err)?;
        let v = st.query_map(params_from_iter(p), |r| r.get(0)).map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)?;
        v
    };
    let list = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    let headers = db::headers_where(conn, &format!("id IN ({list}) ORDER BY date DESC"), &[])?;
    // which file holds the words
    let words: Vec<String> = clauses.iter().filter(|c| !c.not).flat_map(|c| &c.any).filter_map(|a| match a { Atom::Text(col, v) if col.is_empty() || col.contains("files") => phrase(v), _ => None }).collect();
    let mut found: std::collections::HashMap<i64, Vec<String>> = Default::default();
    if !words.is_empty() && !no_spaces(&words.join("")) {
        let mut st = conn
            .prepare(&format!("SELECT message_id, filename FROM attachments WHERE message_id IN ({list}) AND id IN (SELECT rowid FROM search_files WHERE search_files MATCH ?1)"))
            .map_err(err)?;
        for (m, f) in st.query_map([words.join(" OR ")], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))).map_err(err)?.flatten() {
            found.entry(m).or_default().push(f);
        }
    }
    Ok(headers.into_iter().map(|h| Hit { found_in: found.remove(&h.id).unwrap_or_default(), header: h }).collect())
}

pub fn run(conn: &Connection, q: &SearchQuery) -> R<Vec<Hit>> {
    let clauses = parse(&q.text, plain(&q.fields), Local::now().date_naive());
    let (cond, p) = where_of(conn, q, &clauses);
    hits(conn, &cond, p, if q.limit <= 0 { 500 } else { q.limit }, &clauses)
}

// ---------------------------------------------------------------- asking the mail server
//
// Tamurt knows every email's sender and subject, but keeps the text of recent mail only.
// The server can look into the text of older mail; it answers with numbers of emails that
// Tamurt already lists.

/// The word this clause makes the server look for, if it does. Gmail also knows the names of
/// attached files; other servers can't be asked for them.
fn server_word(c: &Clause, gmail: bool) -> Option<String> {
    let clean = |v: &str| v.chars().filter(|c| !c.is_control() && !matches!(c, '"' | '\\')).collect::<String>();
    match c.any.as_slice() {
        [Atom::Text(col, v)] if !c.not && (col.is_empty() || col.contains("body")) => Some(clean(v)),
        [Atom::File(v)] if !c.not && gmail => Some(format!("filename:({})", clean(v).replace(['(', ')'], " ").trim())).filter(|w| w.len() > 11),
        _ => None,
    }
}

/// What the server is asked for, as an IMAP SEARCH; None when only plain words would help.
fn for_server(clauses: &[Clause], gmail: bool) -> Option<String> {
    let words: Vec<String> = clauses.iter().filter_map(|c| server_word(c, gmail)).filter(|w| !w.trim().is_empty()).collect();
    if words.is_empty() {
        return None;
    }
    let ascii = words.iter().all(|w| w.is_ascii());
    Some(if gmail {
        format!("{}X-GM-RAW \"{}\"", if ascii { "" } else { "CHARSET UTF-8 " }, words.join(" "))
    } else {
        format!("{}{}", if ascii { "" } else { "CHARSET UTF-8 " }, words.iter().map(|w| format!("TEXT \"{w}\"")).collect::<Vec<_>>().join(" "))
    })
}

/// Emails of one account that only the server knows to hold the words.
pub fn on_server(conn: &Connection, acc: &db::Account, q: &SearchQuery) -> R<Vec<Hit>> {
    let clauses = parse(&q.text, plain(&q.fields), Local::now().date_naive());
    let gmail = crate::net::is_gmail(acc);
    let Some(ask) = for_server(&clauses, gmail) else { return Ok(vec![]) };
    // every email is here in full: the server knows nothing more
    if conn.query_row("SELECT 1 FROM messages WHERE account_id=?1 AND body_state=0 LIMIT 1", [acc.id], |_| Ok(())).is_err() {
        return Ok(vec![]);
    }
    let folders: Vec<(i64, String)> = {
        // Gmail keeps every email in All Mail; elsewhere each folder is asked
        let pick = if gmail { "role='archive'" } else { "role NOT IN ('junk','trash','drafts')" };
        let mut st = conn.prepare(&format!("SELECT id, remote_path FROM folders WHERE account_id=?1 AND remote_path<>'' AND {pick}")).map_err(err)?;
        let v = st.query_map([acc.id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.flatten().collect();
        v
    };
    if crate::graphmail::is_graph(acc) {
        let words: Vec<String> = clauses.iter().filter_map(|c| server_word(c, false)).collect();
        let ids = crate::graphmail::search(conn, acc, &words.join(" "))?;
        return kept(conn, q, clauses, false, &ids);
    }
    let mut s = crate::net::imap_connect(conn, acc)?;
    let (started, mut ids) = (Instant::now(), vec![]);
    for (fid, path) in folders {
        if started.elapsed() > Duration::from_secs(25) {
            break;
        }
        if s.examine(&path).is_err() {
            continue;
        }
        let Ok(uids) = s.uid_search(&ask) else { continue };
        let mut uids: Vec<u32> = uids.into_iter().collect();
        uids.sort_unstable_by(|a, b| b.cmp(a));
        uids.truncate(1000);
        let list = uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
        let mut st = conn.prepare(&format!("SELECT id FROM messages WHERE folder_id=?1 AND remote_uid IN ({list})")).map_err(err)?;
        ids.extend(st.query_map([fid], |r| r.get::<_, i64>(0)).map_err(err)?.flatten());
    }
    let _ = s.logout();
    kept(conn, q, clauses, gmail, &ids)
}

/// Of the emails the server found, those that also fit everything it was not asked.
fn kept(conn: &Connection, q: &SearchQuery, clauses: Vec<Clause>, gmail: bool, ids: &[i64]) -> R<Vec<Hit>> {
    let rest: Vec<Clause> = clauses.into_iter().filter(|c| server_word(c, gmail).is_none()).collect();
    let (cond, p) = where_of(conn, q, &rest);
    let list = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    hits(conn, &format!("{cond} AND m.id IN ({list})"), p, 500, &rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::NewMessage;

    fn setup() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,email,kind) VALUES (1,'Home','me@example.com','imap')", []).unwrap();
        for (id, name, role) in [(1, "Inbox", "inbox"), (2, "Trash", "trash"), (3, "Studies", ""), (4, "Sent", "sent")] {
            c.execute("INSERT INTO folders(id,account_id,name,role,remote_path) VALUES (?1,1,?2,?3,?2)", params![id, name, role]).unwrap();
        }
        c
    }

    fn mail(folder: i64, from: &str, subject: &str, body: &str) -> NewMessage {
        NewMessage { folder_id: folder, account_id: 1, from_name: from.into(), from_addr: format!("{}@example.com", from.to_lowercase()), to: "me@example.com".into(), subject: subject.into(), body_text: body.into(), date: day("2026-12-20"), ..Default::default() }
    }

    fn day(d: &str) -> i64 {
        day_start(NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap()) + 3_600_000
    }

    fn find(c: &Connection, text: &str) -> Vec<String> {
        catch_up(c, Duration::from_secs(5)).unwrap();
        while next_file(c).unwrap() {}
        let mut v: Vec<String> = run(c, &SearchQuery { text: text.into(), ..Default::default() }).unwrap().into_iter().map(|h| h.header.subject).collect();
        v.sort();
        v
    }

    fn file(n: &str) -> (String, String, Vec<u8>) {
        (n.into(), "application/octet-stream".into(), std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files").join(n)).unwrap())
    }

    #[test]
    fn words_are_found_anywhere_in_an_email() {
        let c = setup();
        db::insert_message(&c, &mail(1, "Sara", "Crème brûlée", "The café on Marktgasse opens at 8.")).unwrap();
        db::insert_message(&c, &mail(1, "Tom", "Lab keys", "Room 204, ask Nadia")).unwrap();
        db::insert_message(&c, &mail(1, "Amina", "مرحبا بك", "اجتماع يوم الاثنين")).unwrap();
        db::insert_message(&c, &mail(1, "Li", "会议通知", "明天在图书馆开会")).unwrap();
        assert_eq!(find(&c, "creme"), ["Crème brûlée"], "accents don't matter");
        assert_eq!(find(&c, "markt cafe"), ["Crème brûlée"], "beginnings of words, any order");
        assert_eq!(find(&c, "nadia"), ["Lab keys"]);
        assert_eq!(find(&c, "tom@example.com"), ["Lab keys"]);
        assert_eq!(find(&c, "\"ask nadia\""), ["Lab keys"]);
        assert!(find(&c, "\"nadia ask\"").is_empty(), "quoted words stand together");
        assert_eq!(find(&c, "الاثنين"), ["مرحبا بك"]);
        assert_eq!(find(&c, "图书馆"), ["会议通知"], "no spaces between words");
        assert!(find(&c, "keys creme").is_empty(), "every word counts");
        assert_eq!(find(&c, "keys OR creme").len(), 2);
        assert_eq!(find(&c, "-keys").len(), 3);
        assert_eq!(find(&c, "").len(), 4);
        c.execute("INSERT INTO records(kind,parent_id,data) SELECT 'page',0,json_object('title','Pipes','text','call the plumber','links',json_array(json_object('kind','mail','id',message_id))) FROM messages WHERE subject='Lab keys'", []).unwrap();
        assert_eq!(find(&c, "plumber"), ["Lab keys"], "words of your own note find its email");
        assert_eq!(find(&c, "plumber nadia"), ["Lab keys"]);
        assert_eq!(find(&c, "has:note"), ["Lab keys"]);
        for odd in ["\"", "*", "a* OR", "OR", "(", "-", "from:", "::", "%", "_", "\\", "NEAR(a b)", "x'y", "from:\"", "AND NOT", "10:30", "a\"b", "has:x is:y"] {
            let _ = find(&c, odd);
        }
    }

    #[test]
    fn the_index_follows_changes() {
        let c = setup();
        let id = db::insert_message(&c, &mail(1, "Sara", "Draft", "first version")).unwrap();
        assert_eq!(find(&c, "first").len(), 1);
        db::fill_body(&c, id, &NewMessage { body_text: "second version".into(), attachments: vec![("notes.txt".into(), "text/plain".into(), b"bring umbrellas".to_vec())], ..Default::default() }).unwrap();
        assert!(find(&c, "first").is_empty());
        assert_eq!((find(&c, "second").len(), find(&c, "umbrella").len()), (1, 1));
        c.execute("DELETE FROM messages WHERE id=?1", [id]).unwrap();
        assert!(find(&c, "second").is_empty() && find(&c, "umbrella").is_empty());
        // a new email that gets the same number again
        let id2 = db::insert_message(&c, &mail(1, "Tom", "Other", "third version")).unwrap();
        assert_eq!(id2, id);
        assert!(find(&c, "second").is_empty());
        assert_eq!(find(&c, "third").len(), 1);
        let left: i64 = c.query_row("SELECT COUNT(*) FROM search_files", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0, "files of deleted emails leave too");
    }

    #[test]
    fn text_inside_attached_files_is_found() {
        let c = setup();
        for (n, subject) in [("rental-contract.docx", "Word"), ("roadmap.pptx", "Slides"), ("budget.xlsx", "Excel"), ("budget.xls", "Old Excel"), ("roadmap.pdf", "PDF")] {
            db::insert_message(&c, &NewMessage { attachments: vec![file(n)], ..mail(1, "Sara", subject, "see the file") }).unwrap();
        }
        for (n, kind) in [("rental-contract.docx", "word"), ("roadmap.pptx", "slides"), ("roadmap.pdf", "pdf"), ("budget.xlsx", "sheet")] {
            let t = text_of(&file(n).2, kind).unwrap_or_else(|| panic!("{n}"));
            println!("{n}: {}", t.split_whitespace().take(14).collect::<Vec<_>>().join(" "));
            assert!(t.split_whitespace().count() > 5, "{n}");
        }
        assert_eq!(find(&c, "household"), ["Excel", "Old Excel"]);
        assert!(find(&c, "roadmap").contains(&"PDF".to_string()), "names of files too");
        let h = run(&c, &SearchQuery { text: "household see".into(), ..Default::default() }).unwrap();
        assert_eq!(h.len(), 2, "one word in the email, one in the file");
        assert!(h.iter().all(|x| x.found_in.len() == 1 && x.found_in[0].starts_with("budget.xls")));
        assert_eq!(find(&c, "file:contract"), ["Word"]);
        assert!(run(&c, &SearchQuery { text: "household".into(), fields: vec!["subject".into()], ..Default::default() }).unwrap().is_empty(), "only subjects");
    }

    #[test]
    fn a_damaged_file_is_skipped_and_never_tried_again() {
        let c = setup();
        let mut pdf = file("roadmap.pdf");
        for i in (300..pdf.2.len()).step_by(41) {
            pdf.2[i] ^= 0x55;
        }
        let bad: Vec<_> = [("a.pdf", b"%PDF-1.4 nothing".to_vec()), ("b.docx", b"PK\x03\x04 broken".to_vec()), ("c.xlsx", vec![0; 90]), ("d.pdf", pdf.2)].into_iter().map(|(n, d)| (n.to_string(), "x/y".to_string(), d)).collect();
        db::insert_message(&c, &NewMessage { attachments: bad, ..mail(1, "Sara", "Broken files", "hello") }).unwrap();
        assert_eq!(find(&c, "hello"), ["Broken files"]);
        assert_eq!(c.query_row("SELECT COUNT(*) FROM search_files_todo", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(find(&c, "file:d.pdf"), ["Broken files"]);
        let slow = text_in_time(vec![], "text", Duration::from_millis(500));
        assert_eq!(slow.as_deref(), Some(""));
    }

    #[test]
    fn known_words_narrow_a_search() {
        let c = setup();
        let a = db::insert_message(&c, &NewMessage { date: day("2026-11-03"), attachments: vec![("plan.txt".into(), "text/plain".into(), b"x".to_vec())], ..mail(1, "Sara", "Plan", "https://example.com") }).unwrap();
        let b = db::insert_message(&c, &NewMessage { read: true, starred: true, tags: vec!["$t1".into()], ..mail(3, "Tom", "Thesis", "chapter two") }).unwrap();
        db::insert_message(&c, &mail(2, "Tom", "Old thing", "in the bin")).unwrap();
        db::insert_message(&c, &NewMessage { from_addr: "me@example.com".into(), from_name: "Me".into(), to: "nadia@example.com".into(), ..mail(4, "Me", "Hello Nadia", "hi") }).unwrap();
        c.execute("INSERT INTO records(kind,parent_id,data) VALUES ('tag',0,'{\"name\":\"To Do\",\"key\":\"$t1\"}')", []).unwrap();
        c.execute("UPDATE messages SET pinned=1 WHERE id=?1", [a]).unwrap();
        c.execute("UPDATE messages SET muted=1 WHERE id=?1", [b]).unwrap();
        for (q, want) in [
            ("from:sara", vec!["Plan"]), ("from:me", vec!["Hello Nadia"]), ("to:me from:tom", vec!["Thesis"]), ("to:nadia", vec!["Hello Nadia"]),
            ("has:attachment", vec!["Plan"]), ("has:link", vec!["Plan"]), ("is:starred", vec!["Thesis"]), ("is:unread from:tom", vec![]), ("is:pinned", vec!["Plan"]), ("is:muted", vec!["Thesis"]),
            ("in:trash", vec!["Old thing"]), ("in:studies", vec!["Thesis"]), ("in:anywhere from:tom", vec!["Old thing", "Thesis"]), ("bin", vec![]),
            ("before:2026-12", vec!["Plan"]), ("on:2026-11-03", vec!["Plan"]), ("on:03.11.2026", vec!["Plan"]), ("after:2026-12-01 -from:me", vec!["Thesis"]), ("on:2026 in:inbox", vec!["Plan"]),
            ("tag:\"to do\"", vec!["Thesis"]), ("account:home from:sara", vec!["Plan"]), ("subject:thesis", vec!["Thesis"]), ("subject:chapter", vec![]), ("larger:1m", vec![]), ("smaller:1m from:sara", vec!["Plan"]),
            ("from:sara OR from:tom", vec!["Plan", "Thesis"]), ("-from:sara -from:me", vec!["Thesis"]), ("-has:attachment in:inbox", vec![]),
        ] {
            assert_eq!(find(&c, q), want, "{q}");
        }
    }

    #[test]
    fn dates_and_sizes_are_understood() {
        let t = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        let s = |v: &str| span(v, t).map(|(a, b)| format!("{a} {b}"));
        assert_eq!(s("2026-02").as_deref(), Some("2026-02-01 2026-03-01"));
        assert_eq!(s("2026/12/31").as_deref(), Some("2026-12-31 2027-01-01"));
        assert_eq!(s("yesterday").as_deref(), Some("2026-12-22 2026-12-23"));
        assert_eq!(s("2026-13"), None);
        assert_eq!(ago("3m", t).unwrap().to_string(), "2026-09-23");
        assert_eq!((ago("x", t), ago("5é", t), ago("", t)), (None, None, None));
        assert_eq!((bytes("5m"), bytes("1.5MB"), bytes("300k"), bytes("é")), (Some(5 << 20), Some(1_572_864), Some(300 << 10), None));
    }

    #[test]
    fn the_server_is_asked_for_words_only() {
        let t = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        let ask = |q: &str, g: bool| for_server(&parse(q, "", t), g);
        assert_eq!(ask("rent \"deposit back\" from:sara -old", false).as_deref(), Some("TEXT \"rent\" TEXT \"deposit back\""));
        assert_eq!(ask("rent deposit", true).as_deref(), Some("X-GM-RAW \"rent deposit\""));
        assert_eq!(ask("Zürich", false).as_deref(), Some("CHARSET UTF-8 TEXT \"Zürich\""));
        assert_eq!(ask("from:sara", false), None);
        // Gmail knows the names of attached files, also of emails that aren't here yet
        assert_eq!(ask("filename:xlsx data", true).as_deref(), Some("X-GM-RAW \"filename:(xlsx) data\""));
        assert_eq!(ask("filename:xlsx", false), None);
        assert_eq!(ask("filename:\"a) OR in:spam (\"", true).as_deref(), Some("X-GM-RAW \"filename:(a  OR in:spam)\""));
        assert_eq!(ask("a\\b\r\nX LOGOUT", false).as_deref(), Some("TEXT \"ab\" TEXT \"X\" TEXT \"LOGOUT\""), "nothing gets out of the quotes");
    }

    /// 50,000 emails: every search in under 300 ms (the aim of the plan).
    #[test]
    fn fast_with_fifty_thousand_emails() {
        let c = setup();
        let w = ["meeting", "report", "rent", "travel", "invoice", "coffee", "thesis", "garden", "train", "museum", "bridge", "winter"];
        c.execute_batch("BEGIN").unwrap();
        for i in 0..50_000usize {
            let body: String = (0..60).map(|k| w[(i * 7 + k * (i % 11 + 1)) % w.len()]).collect::<Vec<_>>().join(" ");
            c.execute(
                "INSERT INTO messages(folder_id,account_id,message_id,subject,from_name,from_addr,to_addrs,date,body_text) VALUES (1,1,?1,?2,?3,?4,'me@example.com',?5,?6)",
                params![i.to_string(), format!("{} number {i}", w[i % w.len()]), format!("Person {}", i % 300), format!("p{}@example.com", i % 300), i as i64 * 60_000, format!("{body} unique{i}")],
            )
            .unwrap();
        }
        c.execute_batch("COMMIT").unwrap();
        let t = Instant::now();
        assert!(catch_up(&c, Duration::from_secs(600)).unwrap());
        println!("index: {:?}", t.elapsed());
        let mut worst = Duration::ZERO;
        for q in ["unique49123", "meeting", "me", "rent coffee travel", "from:p12 report", "re", "\"number 777\"", "-winter thesis", "is:unread garden before:1970-02", "train OR museum", ""] {
            let t = Instant::now();
            let n = run(&c, &SearchQuery { text: q.into(), ..Default::default() }).unwrap().len();
            println!("{q:?}: {n} in {:?}", t.elapsed());
            worst = worst.max(t.elapsed());
        }
        assert!(worst < Duration::from_millis(if cfg!(debug_assertions) { 900 } else { 300 }), "{worst:?}");
    }
}
