//! The same notes, tags, filters, signatures, snippets and settings on every device.
//!
//! They lie encrypted in a folder of the person's own mailbox that Tamurt hides, so no other
//! service is involved and the mail provider can't read them. The key never leaves the devices:
//! the person carries it over once, as a code or inside the QR picture that moves the accounts.
//!
//! Every tag, filter, setting ... is an entry of its own with the time it was changed. Two copies
//! are put together entry by entry, the later change wins, and the order doesn't matter. So two
//! devices that write at the same moment both leave their message behind, and the next one that
//! looks makes one of the two. Passwords and sign-ins are never part of it.

use crate::db::{self, err, Account, Record, R};
use crate::net::{self, ImapSession};
use crate::AppState;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};

pub const FOLDER: &str = "Tamurt settings";
/// The pictures of notes, each an encrypted email of its own. They stand apart because Tamurt up
/// to 2.0 reads everything in the first folder as settings.
const PICTURES: &str = "Tamurt pictures";
const SUBJECT: &str = "Tamurt settings (please keep)";
const PICTURE_SUBJECT: &str = "Tamurt picture (please keep)";
const MARK: &str = "@settings.tamurt.app>";
/// Emails snoozed until here are Tamurt's own and are never shown (Gmail repeats them in All Mail).
pub const HIDDEN: i64 = 8_000_000_000_000_000;
const DAY: i64 = 86_400_000;

/// What is the same on every device. Sizes of panes, the theme and windows belong to one device.
const SETTINGS: [&str; 43] = [
    "app.accent", "view.threaded", "view.newestFirst", "view.actions", "view.actionWords", "view.bodyAs", "view.dateFormat", "read.markRead", "read.markReadDelay", "read.closeOnMove", "read.plainMono",
    "notify.quiet", "notify.primaryOnly", "notify.showPreview", "compose.html", "compose.font", "compose.color", "compose.replyPosition", "compose.sigBelowQuote", "compose.forwardAs",
    "compose.autocomplete", "compose.collectAddresses", "compose.spellcheck", "compose.attachReminder", "compose.attachKeywords", "compose.autosaveMinutes", "compose.undoSeconds",
    "privacy.remoteContent", "privacy.remoteAllowed", "privacy.scamDetect", "privacy.trackers", "junk.trustContacts", "cal.weekStart", "cal.weekNumbers", "cal.dayStart", "cal.dayEnd", "cal.defaultLength",
    "cal.defaultReminder", "cal.reminderSound", "cal.zone2", "cal.birthdays", "keys.custom", "survey.done",
];
/// Records without a name of their own that all devices agree on carry this one.
const NAMELESS: [&str; 3] = ["filter", "snippet", "quickstep"];
const KINDS: [&str; 10] = ["tag", "blocked", "search", "note", "page", "followup", "identity", "filter", "snippet", "quickstep"];
const SEP: char = '\t';

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    /// null: it was deleted
    pub v: Value,
    pub t: i64,
    /// a note: the time of the version it was made from, to notice two that were made of the same one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<i64>,
}
impl Entry {
    fn new(v: Value, t: i64) -> Self {
        Self { v, t, p: None }
    }
}
pub type Doc = BTreeMap<String, Entry>;

// ---------------------------------------------------------------- the code and the encryption

const ABC: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

fn check(secret: &[u8]) -> u8 {
    Sha256::digest([b"tamurt code ".as_slice(), secret].concat())[0]
}

/// 16 random bytes and one to notice typing mistakes, as "7KQ2-M9XT-...".
pub fn new_code() -> String {
    write_code(&rand::random::<[u8; 16]>())
}

fn write_code(secret: &[u8; 16]) -> String {
    let mut bits = secret.to_vec();
    bits.push(check(secret));
    let (mut out, mut acc, mut n) = (String::new(), 0u32, 0);
    let mut put = |v: u32| {
        if out.len() % 5 == 4 {
            out.push('-');
        }
        out.push(ABC[(v & 31) as usize] as char);
    };
    for b in bits {
        acc = (acc << 8) | b as u32;
        n += 8;
        while n >= 5 {
            n -= 5;
            put(acc >> n);
        }
    }
    put(acc << (5 - n));
    out
}

fn read_code(code: &str) -> R<[u8; 16]> {
    let wrong = || "This code isn't right. Check it once more on your other device.".to_string();
    let (mut out, mut acc, mut n) = (vec![], 0u32, 0);
    for c in code.chars().filter(|c| c.is_alphanumeric()) {
        // letters that look like digits are taken for them
        let c = match c.to_ascii_uppercase() { 'O' => '0', 'I' | 'L' => '1', c => c };
        let v = ABC.iter().position(|a| *a as char == c).ok_or_else(wrong)? as u32;
        acc = (acc << 5) | v;
        n += 5;
        if n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
    }
    if out.len() != 17 || check(&out[..16]) != out[16] {
        return Err(wrong());
    }
    out[..16].try_into().map_err(|_| wrong())
}

fn cipher(code: &str) -> R<Aes256Gcm> {
    let key = Sha256::digest([b"tamurt settings 1 ".as_slice(), &read_code(code)?].concat());
    Aes256Gcm::new_from_slice(&key).map_err(err)
}
const ABOUT: &[u8] = b"tamurt settings 1";

fn seal(code: &str, data: &[u8], about: &[u8]) -> R<Vec<u8>> {
    let nonce: [u8; 12] = rand::random();
    let sealed = cipher(code)?.encrypt(Nonce::from_slice(&nonce), Payload { msg: data, aad: about }).map_err(err)?;
    Ok([nonce.as_slice(), &sealed].concat())
}

/// None: written with another code, or damaged.
fn unseal(code: &str, data: &[u8], about: &[u8]) -> R<Option<Vec<u8>>> {
    if data.len() < 28 {
        return Ok(None);
    }
    Ok(cipher(code)?.decrypt(Nonce::from_slice(&data[..12]), Payload { msg: &data[12..], aad: about }).ok())
}

fn lock(code: &str, doc: &Doc) -> R<Vec<u8>> {
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&serde_json::to_vec(&json!({"v": 1, "entries": doc})).map_err(err)?).map_err(err)?;
    seal(code, &z.finish().map_err(err)?, ABOUT)
}

/// None: written with another code.
fn unlock(code: &str, data: &[u8]) -> R<Option<Doc>> {
    let Some(z) = unseal(code, data, ABOUT)? else { return Ok(None) };
    let mut text = String::new();
    flate2::read::DeflateDecoder::new(&z[..]).take(60_000_000).read_to_string(&mut text).map_err(err)?;
    let v: Value = serde_json::from_str(&text).map_err(err)?;
    if v["v"] != 1 {
        return Err("Your settings were written by a newer Tamurt. Update Tamurt on this device.".into());
    }
    Ok(Some(serde_json::from_value(v["entries"].clone()).map_err(err)?))
}

const BEGIN: &str = "-----BEGIN TAMURT SETTINGS-----";
const END: &str = "-----END TAMURT SETTINGS-----";

fn envelope(acc: &Account, sealed: &[u8], subject: &str, name: &str) -> Vec<u8> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let b64 = STANDARD.encode(sealed);
    let lines: Vec<&str> = b64.as_bytes().chunks(76).map(|c| std::str::from_utf8(c).unwrap_or("")).collect();
    format!(
        "From: Tamurt <{0}>\r\nTo: <{0}>\r\nSubject: {subject}\r\nDate: {1}\r\nMessage-ID: <{name}{MARK}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=us-ascii\r\nContent-Transfer-Encoding: 7bit\r\n\r\nTamurt keeps your notes, tags, filters, signatures and settings here, encrypted,\r\nso they are the same on all your devices. You can turn this off in Tamurt.\r\n\r\n{BEGIN}\r\n{2}\r\n{END}\r\n",
        acc.email, chrono::Utc::now().to_rfc2822(), lines.join("\r\n")
    )
    .into_bytes()
}

fn inside(raw: &[u8]) -> Option<Vec<u8>> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let t = String::from_utf8_lossy(raw);
    let a = t.find(BEGIN)? + BEGIN.len();
    let b = t[a..].find(END)? + a;
    STANDARD.decode(t[a..b].chars().filter(|c| !c.is_whitespace()).collect::<String>()).ok()
}

/// Whether an email is one of Tamurt's own settings messages.
pub fn is_ours(message_id: &str) -> bool {
    message_id.ends_with(MARK) || message_id.ends_with(MARK.trim_end_matches('>'))
}

// ---------------------------------------------------------------- what this device has

pub fn migrate(c: &Connection) -> R<()> {
    // `value`: the entry as all devices have it; `mine`: how it reads on this one (a filter's folder
    // can be missing here); `here`: 0 while this device has no place for it (an account it lacks)
    c.execute_batch("CREATE TABLE IF NOT EXISTS sync_base (key TEXT PRIMARY KEY, value TEXT NOT NULL, t INTEGER NOT NULL, mine TEXT NOT NULL DEFAULT 'null', here INTEGER NOT NULL DEFAULT 1);").map_err(err)
}

struct Places {
    by_id: HashMap<i64, String>,
    by_mail: HashMap<String, i64>,
}

fn places(c: &Connection) -> R<Places> {
    let mut p = Places { by_id: HashMap::new(), by_mail: HashMap::new() };
    for a in db::accounts(c)? {
        // the folders kept only on the device are the same place everywhere
        let name = if a.kind == "local" { "local".into() } else { a.email.trim().to_lowercase() };
        p.by_mail.entry(name.clone()).or_insert(a.id);
        p.by_id.insert(a.id, name);
    }
    Ok(p)
}

/// The account an entry belongs to, if it belongs to one.
fn account_of(key: &str) -> Option<&str> {
    let mut w = key.split(SEP);
    matches!(w.next()?, "filter" | "identity" | "color" | "snooze" | "followup").then(|| w.next()).flatten()
}

/// A folder's number means nothing on another device: its account and path do.
fn folder_out(c: &Connection, p: &Places, id: i64) -> Option<Value> {
    let (acc, path, name, role): (i64, String, String, String) = c.query_row("SELECT account_id, remote_path, name, role FROM folders WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).ok()?;
    Some(json!({"account": p.by_id.get(&acc)?, "path": path, "name": name, "role": role}))
}

fn folder_in(c: &Connection, p: &Places, f: &Value) -> Option<i64> {
    let acc = p.by_mail.get(f["account"].as_str()?)?;
    let one = |sql: &str, v: &str| (!v.is_empty()).then(|| c.query_row(&format!("SELECT id FROM folders WHERE account_id=?1 AND {sql} LIMIT 1"), params![acc, v], |r| r.get(0)).ok()).flatten();
    let s = |k: &str| f[k].as_str().unwrap_or("");
    one("remote_path=?2", s("path")).or_else(|| one("role=?2", s("role"))).or_else(|| (s("path").is_empty()).then(|| one("name=?2", s("name"))).flatten())
}

/// The steps of a filter or quick step that name a folder.
fn steps<'a>(kind: &str, data: &'a mut Value) -> Vec<&'a mut Value> {
    let (list, word, does): (&str, &str, &[&str]) = if kind == "filter" { ("actions", "kind", &["moveTo", "copyTo"]) } else { ("steps", "do", &["move"]) };
    data[list].as_array_mut().map(|a| a.iter_mut().filter(|s| s[word].as_str().is_some_and(|w| does.contains(&w))).collect()).unwrap_or_default()
}

fn to_share(c: &Connection, p: &Places, kind: &str, mut data: Value) -> Value {
    if matches!(kind, "filter" | "quickstep") {
        for s in steps(kind, &mut data) {
            let id = s["value"].as_i64().or_else(|| s["value"].as_str().and_then(|v| v.parse().ok())).filter(|i| *i > 0);
            let at = match id {
                Some(i) => folder_out(c, p, i).unwrap_or(Value::Null),
                None => s["folder"].clone(),
            };
            if let Some(o) = s.as_object_mut() {
                o.insert("value".into(), json!(""));
                o.insert("folder".into(), at);
            }
        }
    }
    data
}

fn to_here(c: &Connection, p: &Places, kind: &str, mut data: Value) -> Value {
    if matches!(kind, "filter" | "quickstep") {
        for s in steps(kind, &mut data) {
            let id = folder_in(c, p, &s["folder"]);
            if let (Some(i), Some(o)) = (id, s.as_object_mut()) {
                o.insert("value".into(), json!(i));
                o.remove("folder");
            }
        }
    }
    data
}

fn key_of(p: &Places, r: &Record) -> Option<String> {
    let s = |k: &str| r.data[k].as_str().map(|v| v.trim().replace(SEP, " ")).filter(|v| !v.is_empty());
    Some(match r.kind.as_str() {
        "tag" => format!("tag{SEP}{}", s("key")?),
        "blocked" => format!("blocked{SEP}{}", s("address")?.to_lowercase()),
        "search" => format!("search{SEP}{}", s("text")?),
        "note" => format!("note{SEP}{}", s("messageId")?),
        "followup" => format!("followup{SEP}{}{SEP}{}", p.by_id.get(&r.parent_id)?, s("messageId")?),
        "identity" => format!("identity{SEP}{}{SEP}{}", p.by_id.get(&r.parent_id)?, s("email")?.to_lowercase()),
        "filter" => format!("filter{SEP}{}{SEP}{}", p.by_id.get(&r.parent_id)?, s("sid")?),
        k => format!("{k}{SEP}{}", s("sid")?),
    })
}

fn all_records(c: &Connection) -> R<Vec<Record>> {
    let mut v = vec![];
    for k in KINDS {
        v.extend(db::records(c, k)?);
    }
    Ok(v)
}

/// Gives nameless records their name; a copy that was made of one gets a new one. Filters whose
/// folder was not here yet find it as soon as it is.
fn tidy(c: &Connection, p: &Places) -> R<()> {
    crate::notes::move_in(c)?;
    let mut seen = BTreeSet::new();
    for mut r in all_records(c)?.into_iter().filter(|r| NAMELESS.contains(&r.kind.as_str())) {
        let had = r.data.clone();
        let sid = r.data["sid"].as_str().unwrap_or("").to_string();
        if sid.is_empty() || !seen.insert((r.kind.clone(), sid)) {
            r.data["sid"] = json!(format!("{:016x}", rand::random::<u64>()));
        }
        r.data = to_here(c, p, &r.kind, r.data);
        if r.data != had {
            db::save_record(c, &r)?;
        }
    }
    Ok(())
}

fn collect(c: &Connection, p: &Places) -> R<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    for k in SETTINGS {
        if let Some(v) = db::get_setting(c, k) {
            out.insert(format!("set{SEP}{k}"), v);
        }
    }
    let colors = db::get_setting(c, "accounts.colors").unwrap_or(Value::Null);
    for (id, mail) in &p.by_id {
        if let Some(v) = colors.get(id.to_string()).filter(|v| v.is_string()) {
            out.insert(format!("color{SEP}{mail}"), v.clone());
        }
    }
    // emails put aside until a day; those that come back are told by leaving it out
    let mut st = c.prepare_cached("SELECT account_id, message_id, snooze_until FROM messages WHERE snooze_until>0 AND snooze_until<?1 AND message_id<>''").map_err(err)?;
    let put_aside = st.query_map([HIDDEN], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))).map_err(err)?;
    for (acc, mid, until) in put_aside.flatten() {
        if let Some(mail) = p.by_id.get(&acc) {
            out.insert(format!("snooze{SEP}{mail}{SEP}{mid}"), json!(until));
        }
    }
    for r in all_records(c)? {
        // an email that was answered waits no more, on any device
        if r.kind == "followup" && r.data["done"] == true {
            continue;
        }
        if let Some(k) = key_of(p, &r) {
            // the first of two that say the same
            out.entry(k).or_insert_with(|| to_share(c, p, &r.kind, r.data));
        }
    }
    Ok(out)
}

fn put(c: &Connection, p: &Places, key: &str, v: &Value) -> R<()> {
    let mut w = key.splitn(2, SEP);
    let (kind, rest) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
    match kind {
        "set" if SETTINGS.contains(&rest) => {
            if v.is_null() { c.execute("DELETE FROM settings WHERE key=?1", [rest]).map(|_| ()).map_err(err) } else { db::set_setting(c, rest, v) }
        }
        "color" => {
            let Some(id) = p.by_mail.get(rest) else { return Ok(()) };
            let mut m = db::get_setting(c, "accounts.colors").and_then(|v| v.as_object().cloned()).unwrap_or_else(Map::new);
            if v.is_null() { m.remove(&id.to_string()); } else { m.insert(id.to_string(), v.clone()); }
            db::set_setting(c, "accounts.colors", &Value::Object(m))
        }
        "snooze" => {
            let Some((mail, mid)) = rest.split_once(SEP) else { return Ok(()) };
            // a time that has passed is not worth waking an email for a second time
            let until = v.as_i64().filter(|t| *t > db::now_ms()).unwrap_or(0);
            c.execute("UPDATE messages SET snooze_until=?3 WHERE message_id=?1 AND account_id=?2 AND snooze_until<?4", params![mid, p.by_mail.get(mail), until, HIDDEN]).map(|_| ()).map_err(err)
        }
        "page" => match (crate::notes::find(c, rest)?, v.is_null()) {
            (_, true) => crate::notes::erase(c, &[rest.to_string()]),
            (old, false) => db::save_record(c, &Record { id: old.map_or(0, |r| r.id), kind: "page".into(), parent_id: 0, data: v.clone() }).map(|_| ()),
        },
        k if KINDS.contains(&k) => {
            let old = db::records(c, k)?.into_iter().find(|r| key_of(p, r).as_deref() == Some(key));
            if v.is_null() {
                // an account always keeps the address it sends from
                match old.filter(|r| k != "identity" || r.data["isDefault"] != true) {
                    Some(r) => {
                        if k == "followup" {
                            crate::waiting::ended(&r);
                        }
                        c.execute("DELETE FROM records WHERE id=?1", [r.id]).map(|_| ()).map_err(err)
                    }
                    None => Ok(()),
                }
            } else {
                let parent = account_of(key).and_then(|a| p.by_mail.get(a)).copied().unwrap_or(0);
                let id = old.as_ref().map(|r| r.id).unwrap_or(0);
                let mut data = to_here(c, p, k, v.clone());
                if k == "identity" && data["isDefault"] == true {
                    // one default address in each account
                    for mut r in db::records(c, "identity")?.into_iter().filter(|r| r.parent_id == parent && r.id != id && r.data["isDefault"] == true) {
                        r.data["isDefault"] = json!(false);
                        db::save_record(c, &r)?;
                    }
                } else if k == "identity" && old.as_ref().is_some_and(|r| r.data["isDefault"] == true) && db::records(c, "identity")?.iter().filter(|r| r.parent_id == parent).count() == 1 {
                    data["isDefault"] = json!(true);
                }
                db::save_record(c, &Record { id, kind: k.into(), parent_id: parent, data }).map(|_| ())
            }
        }
        // from a newer Tamurt: kept for the others, not used here
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------- putting two sides together

/// The later change wins; two at the very same moment are settled the same way everywhere.
fn later<'a>(a: &'a Entry, b: &'a Entry) -> &'a Entry {
    if (b.t, b.v.to_string()) > (a.t, a.v.to_string()) { b } else { a }
}

pub fn merge(into: &mut Doc, other: Doc) {
    let mut copies = vec![];
    for (k, e) in other {
        let Some(mine) = into.get(&k) else {
            into.insert(k, e);
            continue;
        };
        let e_wins = later(mine, &e) != mine;
        // two devices wrote on from the same version of a note: the text that loses is kept too
        if k.starts_with(PAGE) && mine.p.is_some() && mine.p == e.p && !mine.v.is_null() && !e.v.is_null() {
            if let (_, Some(o)) = crate::notes::together(&Value::Null, &mine.v, &e.v, !e_wins) {
                copies.push((o, mine.t.min(e.t)));
            }
        }
        if e_wins {
            into.insert(k, e);
        }
    }
    for (o, t) in copies {
        into.entry(format!("{PAGE}{}", o["sid"].as_str().unwrap_or(""))).or_insert(Entry::new(o, t));
    }
}

const PAGE: &str = "page\t";

/// Fields the other devices left empty keep what this one has (a signature written only here).
fn filled(theirs: &Value, mine: &Value) -> Value {
    let (Some(t), Some(m)) = (theirs.as_object(), mine.as_object()) else { return theirs.clone() };
    let mut out = t.clone();
    let empty = |v: Option<&Value>| v.is_none_or(|v| v.is_null() || v == "");
    for k in ["signature", "replyTo", "organization", "name"] {
        if empty(out.get(k)) && !empty(m.get(k)) {
            out.insert(k.into(), m[k].clone());
            if k == "signature" {
                out.insert("signatureHtml".into(), m.get("signatureHtml").cloned().unwrap_or(json!(false)));
            }
        }
    }
    Value::Object(out)
}

/// Brings this device and what the others wrote together. Returns what all should have now, and
/// whether something changed here. `join`: this device is new to it, so the others' word counts.
pub fn exchange(c: &Connection, theirs: &Doc, join: bool, now: i64) -> R<(Doc, bool)> {
    let p = places(c)?;
    let tx = c.unchecked_transaction().map_err(err)?;
    tidy(&tx, &p)?;
    if join {
        tx.execute("DELETE FROM sync_base", []).map_err(err)?;
        same_ones(&tx, &p, theirs)?;
    }
    let local = collect(&tx, &p)?;
    struct Base { e: Entry, mine: Value, here: bool }
    let base: BTreeMap<String, Base> = {
        let mut st = tx.prepare("SELECT key,value,t,mine,here FROM sync_base").map_err(err)?;
        let v = st
            .query_map([], |r| {
                let read = |t: String| serde_json::from_str(&t).unwrap_or(Value::Null);
                Ok((r.get(0)?, Base { e: Entry::new(read(r.get(1)?), r.get(2)?), mine: read(r.get(3)?), here: r.get::<_, i64>(4)? != 0 }))
            })
            .map_err(err)?
            .flatten()
            .collect();
        v
    };
    let keys: BTreeSet<&String> = local.keys().chain(base.keys()).chain(theirs.keys()).collect();
    let (mut doc, mut touched, mut others) = (Doc::new(), vec![], vec![]);
    for k in keys {
        let mine = local.get(k).cloned().unwrap_or(Value::Null);
        let (b, r) = (base.get(k), theirs.get(k));
        let reachable = account_of(k).is_none_or(|a| p.by_mail.contains_key(a));
        // no clock is trusted alone: a change is always later than what it changes
        let after = |e: Option<&Entry>| e.map_or(now, |e| now.max(e.t + 1));
        let own = match b {
            Some(b) if !reachable || !b.here || b.mine == mine => Some(b.e.clone()),
            Some(b) => Some(Entry { v: mine.clone(), t: after(Some(&b.e)), p: k.starts_with(PAGE).then_some(b.e.t) }),
            None if !reachable || mine.is_null() => None,
            None if join && r.is_some() => {
                let r = r.unwrap();
                if k.starts_with(PAGE) && !r.v.is_null() {
                    others.extend(crate::notes::together(&Value::Null, &mine, &r.v, false).1);
                }
                let both = if k.starts_with("identity") && !r.v.is_null() { filled(&r.v, &mine) } else { r.v.clone() };
                (both != r.v).then(|| Entry::new(both, after(Some(r))))
            }
            None => Some(Entry::new(mine.clone(), after(r.filter(|r| r.v != mine)))),
        };
        let now_all = match (&own, r) {
            // the same on both sides is no change
            (Some(o), Some(r)) if o.v == r.v => r.clone(),
            // a note that was changed on both sides since they last agreed
            (Some(o), Some(r)) if k.starts_with(PAGE) && b.is_some_and(|b| b.e.v != o.v && b.e.v != r.v) => {
                let was = b.map_or(&Value::Null, |b| &b.e.v);
                let (v, other) = crate::notes::together(was, &o.v, &r.v, later(o, r) == o);
                others.extend(other);
                if v == r.v { r.clone() } else { Entry { v, t: o.t.max(r.t) + 1, p: Some(r.t) } }
            }
            (Some(o), Some(r)) => later(o, r).clone(),
            (Some(o), None) => o.clone(),
            (None, Some(r)) => r.clone(),
            (None, None) => continue,
        };
        // what was deleted long ago is forgotten
        if now_all.v.is_null() && now - now_all.t > 180 * DAY {
            tx.execute("DELETE FROM sync_base WHERE key=?1", [k]).map_err(err)?;
            continue;
        }
        // an email that hasn't arrived here yet is put aside when it does
        let waits = k.starts_with("snooze\t") && !k.rsplit(SEP).next().is_some_and(|m| crate::commands::where_is(&tx, m).is_ok_and(|w| w.is_some()));
        if reachable && !waits && now_all.v != mine {
            put(&tx, &p, k, &now_all.v)?;
            touched.push(k.clone());
        }
        doc.insert(k.clone(), now_all);
    }
    for o in others {
        let k = format!("{PAGE}{}", o["sid"].as_str().unwrap_or(""));
        if !doc.contains_key(&k) {
            put(&tx, &p, &k, &o)?;
            touched.push(k.clone());
            doc.insert(k, Entry::new(o, now));
        }
    }
    // how the new ones read here, so that they are not taken for changes next time
    let after = if touched.is_empty() { local } else { collect(&tx, &p)? };
    for (k, e) in &doc {
        let here = account_of(k).is_none_or(|a| p.by_mail.contains_key(a));
        let mine = after.get(k).cloned().unwrap_or(Value::Null);
        if base.get(k).is_some_and(|b| b.e.v == e.v && b.e.t == e.t && b.mine == mine && b.here == here) {
            continue;
        }
        tx.execute("INSERT OR REPLACE INTO sync_base(key,value,t,mine,here) VALUES (?1,?2,?3,?4,?5)", params![k, e.v.to_string(), e.t, mine.to_string(), here as i64]).map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok((doc, !touched.is_empty()))
}

/// Joining: a filter or snippet that says the same as one of the others is that one.
fn same_ones(c: &Connection, p: &Places, theirs: &Doc) -> R<()> {
    let bare = |v: &Value| { let mut v = v.clone(); if let Some(o) = v.as_object_mut() { o.remove("sid"); o.remove("order"); } v };
    let mut free: Vec<(&str, &Entry)> = theirs.iter().filter(|(k, e)| !e.v.is_null() && NAMELESS.iter().any(|n| k.split(SEP).next() == Some(n))).map(|(k, e)| (k.as_str(), e)).collect();
    for mut r in all_records(c)?.into_iter().filter(|r| NAMELESS.contains(&r.kind.as_str())) {
        let mine = bare(&to_share(c, p, &r.kind, r.data.clone()));
        let home = key_of(p, &r).unwrap_or_default();
        let home = home.rsplit_once(SEP).map(|(a, _)| a).unwrap_or("");
        if let Some(i) = free.iter().position(|(k, e)| k.rsplit_once(SEP).map(|(a, _)| a) == Some(home) && bare(&e.v) == mine) {
            r.data["sid"] = free.remove(i).1.v["sid"].clone();
            db::save_record(c, &r)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- the mailbox

/// Finds the folder, or makes it. Some servers keep every folder under INBOX.
fn folder(s: &mut ImapSession, want: &str, make: bool) -> R<Option<String>> {
    let (mut found, mut delim, mut under) = (None, "/".to_string(), false);
    for n in s.list(None, Some("*")).map_err(err)?.iter() {
        let d = n.delimiter().unwrap_or("/").to_string();
        if n.name().rsplit(d.as_str()).next() == Some(want) {
            found = Some(n.name().to_string());
        }
        under |= n.name().to_uppercase().starts_with(&format!("INBOX{d}"));
        delim = d;
    }
    if found.is_some() || !make {
        return Ok(found);
    }
    if s.create(want).is_ok() {
        return Ok(Some(want.into()));
    }
    let path = format!("INBOX{delim}{want}");
    s.create(&path).map_err(|e| format!("The mail server didn't let Tamurt make a folder for your settings{}: {e}", if under { "" } else { " (or it is full)" }))?;
    Ok(Some(path))
}

struct Found {
    path: Option<String>,
    uids: Vec<u32>,
    doc: Doc,
    /// messages written with another code
    foreign: usize,
    /// UIDNEXT of the folder at this look
    next: u32,
}

fn fetch(s: &mut ImapSession, code: &str, make: bool) -> R<Found> {
    let mut out = Found { path: folder(s, FOLDER, make)?, uids: vec![], doc: Doc::new(), foreign: 0, next: 0 };
    let Some(path) = &out.path else { return Ok(out) };
    let folder = s.select(path).map_err(err)?;
    out.next = folder.uid_next.unwrap_or(0);
    if folder.exists == 0 {
        return Ok(out);
    }
    for f in s.uid_fetch("1:*", "(UID BODY.PEEK[])").map_err(err)?.iter() {
        let (Some(uid), Some(sealed)) = (f.uid, f.body().and_then(inside)) else { continue };
        match unlock(code, &sealed)? {
            Some(d) => {
                merge(&mut out.doc, d);
                out.uids.push(uid);
            }
            None => out.foreign += 1,
        }
    }
    Ok(out)
}

fn write(s: &mut ImapSession, acc: &Account, code: &str, path: &str, doc: &Doc, old: &[u32]) -> R<()> {
    s.append(path, &envelope(acc, &lock(code, doc)?, SUBJECT, &format!("{:016x}", rand::random::<u64>()))).flag(imap::types::Flag::Seen).finish().map_err(err)?;
    // the new one is there: the ones it was made from can go
    remove(s, acc, path, old, SUBJECT)
}

fn remove(s: &mut ImapSession, acc: &Account, path: &str, uids: &[u32], subject: &str) -> R<()> {
    if uids.is_empty() {
        return Ok(());
    }
    s.select(path).map_err(err)?;
    let set = uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
    if net::is_gmail(acc) {
        // deleting there only takes the label off, and the email would stay in All Mail
        let mut trash = None;
        for n in s.list(None, Some("*")).map_err(err)?.iter() {
            if n.attributes().iter().any(|a| matches!(a, imap_proto::NameAttribute::Trash)) {
                trash = Some(n.name().to_string());
            }
        }
        let trash = trash.unwrap_or_else(|| "[Gmail]/Trash".into());
        s.uid_mv(&set, &trash).map_err(err)?;
        s.select(&trash).map_err(err)?;
        let gone = s.uid_search(format!("SUBJECT \"{subject}\"")).map_err(err)?;
        if gone.is_empty() {
            return Ok(());
        }
        let set = gone.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
        s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)").map_err(err)?;
        s.uid_expunge(&set).map_err(err)?;
        return Ok(());
    }
    let uidplus = s.capabilities().map(|c| c.has_str("UIDPLUS")).unwrap_or(false);
    s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)").map_err(err)?;
    if uidplus { s.uid_expunge(&set).map_err(err)?; } else { s.expunge().map_err(err)?; }
    Ok(())
}

// ---------------------------------------------------------------- on and off

fn setup(c: &Connection) -> Option<(i64, String)> {
    let v = db::get_setting(c, "sync.own")?;
    let code = crate::secrets::open(v["code"].as_str()?);
    (!code.is_empty()).then_some((v["account"].as_i64()?, code))
}

fn keep(c: &Connection, account: i64, code: &str) -> R<()> {
    db::set_setting(c, "sync.own", &json!({"account": account, "code": crate::secrets::seal(code)?}))
}

static BUSY: Mutex<()> = Mutex::new(());
/// Something was changed on this device (a time), and is waiting to be written.
static CHANGED: AtomicI64 = AtomicI64::new(0);
static RESTART: AtomicBool = AtomicBool::new(false);

pub fn changed() {
    CHANGED.store(db::now_ms(), Ordering::Relaxed);
}

/// A note is written in many small steps: they go out together, some seconds after the last one.
pub fn note_changed() {
    CHANGED.store(db::now_ms() + 5000, Ordering::Relaxed);
}

pub fn setting_changed(key: &str) {
    if SETTINGS.contains(&key) || key == "accounts.colors" {
        changed();
    }
}

pub fn record_changed(kind: &str) {
    if KINDS.contains(&kind) {
        changed();
    }
}

/// One round. Returns whether something changed on this device.
pub fn round(c: &Connection) -> R<bool> {
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let Some((id, code)) = setup(c) else { return Ok(false) };
    let acc = db::account(c, id).map_err(|_| "The account that keeps your settings was removed. Turn sync off and on again.".to_string())?;
    let mut s = net::imap_connect(c, &acc)?;
    let found = fetch(&mut s, &code, true)?;
    if found.uids.is_empty() && found.foreign > 0 {
        return Err("Sync was started again with a new code on another device. Turn it off here, then on again with that code.".into());
    }
    let r = apply(c, &mut s, &acc, &code, &found, false);
    let _ = s.logout();
    r
}

fn apply(c: &Connection, s: &mut ImapSession, acc: &Account, code: &str, found: &Found, join: bool) -> R<bool> {
    let (doc, touched) = exchange(c, &found.doc, join, db::now_ms())?;
    if doc != found.doc || found.uids.len() != 1 {
        write(s, acc, code, found.path.as_deref().unwrap_or(FOLDER), &doc, &found.uids)?;
    }
    db::set_setting(c, "sync.last", &json!(db::now_ms()))?;
    db::set_setting(c, "sync.seen", &json!(found.next))?;
    // the text is safe already: a picture that fails is tried again the next time
    let got = pictures(c, s, acc, code)?;
    Ok(touched || got)
}

/// What a picture's email is called: its name in the notes, which only the devices can work out.
fn picture_name(code: &str, hash: &str) -> R<String> {
    let d = Sha256::digest([b"tamurt picture name ".as_slice(), &read_code(code)?, hash.as_bytes()].concat());
    Ok(d.iter().take(16).map(|b| format!("{b:02x}")).collect())
}
const PICTURE: &[u8] = b"tamurt picture 1";

/// Puts new pictures into the mailbox, brings those of other devices here, and takes away what
/// no note shows any more. Returns whether one arrived.
fn pictures(c: &Connection, s: &mut ImapSession, acc: &Account, code: &str) -> R<bool> {
    let wanted = crate::notes::wanted(c)?;
    let here: BTreeMap<String, bool> = {
        let mut st = c.prepare("SELECT hash, sent FROM note_pics").map_err(err)?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0))).map_err(err)?.flatten().collect();
        v
    };
    let missing: Vec<&String> = wanted.iter().filter(|h| !here.contains_key(*h)).collect();
    let new: Vec<&String> = here.iter().filter(|(h, sent)| !**sent && wanted.contains(*h)).map(|(h, _)| h).collect();
    let cleaned = db::get_setting(c, "sync.cleaned").and_then(|v| v.as_i64()).unwrap_or(0);
    let clean = db::now_ms() - cleaned > 7 * DAY;
    if missing.is_empty() && new.is_empty() && !clean {
        return Ok(false);
    }
    let Some(path) = folder(s, PICTURES, !new.is_empty())? else { return Ok(false) };
    s.select(&path).map_err(err)?;
    let mut there: HashMap<String, u32> = HashMap::new();
    if s.select(&path).map_err(err)?.exists > 0 {
        for f in s.uid_fetch("1:*", "(UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])").map_err(err)?.iter() {
            let head = f.header().map(|h| String::from_utf8_lossy(h).into_owned()).unwrap_or_default();
            if let (Some(uid), Some(name)) = (f.uid, head.split('<').nth(1).and_then(|m| m.split('@').next())) {
                there.insert(name.to_string(), uid);
            }
        }
    }
    let mut got = false;
    for h in missing {
        let Some(uid) = there.get(&picture_name(code, h)?) else { continue };
        for f in s.uid_fetch(uid.to_string(), "(UID BODY.PEEK[])").map_err(err)?.iter() {
            let Some(data) = f.body().and_then(inside).map(|b| unseal(code, &b, PICTURE)).transpose()?.flatten() else { continue };
            if crate::notes::pic_name(&data) == *h {
                got |= crate::notes::add_pic(c, &data, true, db::now_ms()).is_ok();
            }
        }
    }
    for h in new {
        let name = picture_name(code, h)?;
        if !there.contains_key(&name) {
            if let Some((_, data)) = crate::notes::pic(c, h)? {
                s.append(&path, &envelope(acc, &seal(code, &data, PICTURE)?, PICTURE_SUBJECT, &name)).flag(imap::types::Flag::Seen).finish().map_err(err)?;
            }
        }
        c.execute("UPDATE note_pics SET sent=1 WHERE hash=?1", [h]).map_err(err)?;
    }
    if clean {
        // a picture this device has forgotten was not shown by any note for weeks (notes.rs)
        let known: BTreeSet<String> = wanted.iter().chain(here.keys()).map(|h| picture_name(code, h)).collect::<R<_>>()?;
        let old: Vec<u32> = there.iter().filter(|(n, _)| !known.contains(*n)).map(|(_, u)| *u).collect();
        if !old.is_empty() {
            s.select(&path).map_err(err)?;
            let days = s.uid_search(format!("BEFORE {}", (chrono::Utc::now() - chrono::Duration::days(60)).format("%d-%b-%Y"))).map_err(err)?;
            remove(s, acc, &path, &old.into_iter().filter(|u| days.contains(u)).collect::<Vec<_>>(), PICTURE_SUBJECT)?;
        }
        db::set_setting(c, "sync.cleaned", &json!(db::now_ms()))?;
    }
    Ok(got)
}

/// Starts it. Without a code: this is the first device, and the answer is the code for the others.
pub fn begin(c: &Connection, account: i64, code: Option<&str>, fresh: bool) -> R<String> {
    let acc = db::account(c, account)?;
    if acc.kind != "imap" || crate::graphmail::is_graph(&acc) {
        return Err("Your settings need an account whose mail stays on the server (IMAP).".into());
    }
    if let Some(code) = code {
        read_code(code)?; // a typing mistake is found before anything else happens
    }
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = net::imap_connect(c, &acc)?;
    let own = code.map(|k| write_code(&read_code(k).unwrap_or_default())).unwrap_or_else(new_code);
    let found = fetch(&mut s, &own, true)?;
    if code.is_some() && found.uids.is_empty() {
        return Err(if found.foreign > 0 { "This code belongs to other settings than the ones in this mailbox. Check it once more on your other device." } else { "There are no Tamurt settings in this mailbox yet. Choose the same account as on your other device." }.into());
    }
    if code.is_none() && found.foreign > 0 {
        if !fresh {
            return Err("exists".into());
        }
        let path = found.path.clone().unwrap_or_default();
        s.select(&path).map_err(err)?;
        let all: Vec<u32> = s.uid_search("ALL").map_err(err)?.into_iter().collect();
        remove(&mut s, &acc, &path, &all, SUBJECT)?;
    }
    c.execute("UPDATE note_pics SET sent=0", []).map_err(err)?;
    apply(c, &mut s, &acc, &own, &found, true)?;
    let _ = s.logout();
    keep(c, account, &own)?;
    RESTART.store(true, Ordering::Relaxed);
    Ok(own)
}

pub fn end(c: &Connection, erase: bool) -> R<()> {
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    if let (true, Some((id, _))) = (erase, setup(c)) {
        let acc = db::account(c, id)?;
        let mut s = net::imap_connect(c, &acc)?;
        if let Some(path) = folder(&mut s, FOLDER, false)? {
            s.select(&path).map_err(err)?;
            let all: Vec<u32> = s.uid_search("ALL").map_err(err)?.into_iter().collect();
            remove(&mut s, &acc, &path, &all, SUBJECT)?;
            s.select("INBOX").map_err(err)?;
            let _ = s.delete(&path);
        }
        if let Some(path) = folder(&mut s, PICTURES, false)? {
            s.select(&path).map_err(err)?;
            let all: Vec<u32> = s.uid_search("ALL").map_err(err)?.into_iter().collect();
            remove(&mut s, &acc, &path, &all, PICTURE_SUBJECT)?;
            s.select("INBOX").map_err(err)?;
            let _ = s.delete(&path);
        }
        let _ = s.logout();
    }
    c.execute("DELETE FROM settings WHERE key IN ('sync.own','sync.last','sync.seen','sync.cleaned')", []).map_err(err)?;
    c.execute("DELETE FROM sync_base", []).map_err(err)?;
    Ok(())
}

/// For the QR picture that moves accounts: which of them keeps the settings, and the code.
pub fn for_move(c: &Connection, ids: &[i64]) -> Option<Value> {
    let (id, code) = setup(c).filter(|(id, _)| ids.contains(id))?;
    Some(json!({"account": db::account(c, id).ok()?.email, "code": code}))
}

/// The other end of the picture: joins on the next round, which happens at once.
pub fn from_move(c: &Connection, v: &Value) -> R<()> {
    let (Some(mail), Some(code)) = (v["account"].as_str(), v["code"].as_str()) else { return Ok(()) };
    if setup(c).is_some() || read_code(code).is_err() {
        return Ok(());
    }
    if let Some(a) = db::accounts(c)?.into_iter().find(|a| a.kind == "imap" && a.email.eq_ignore_ascii_case(mail)) {
        db::set_setting(c, "sync.join", &json!({"account": a.id, "code": crate::secrets::seal(code)?}))?;
        RESTART.store(true, Ordering::Relaxed);
    }
    Ok(())
}

fn finish_join(c: &Connection) -> R<bool> {
    let Some(v) = db::get_setting(c, "sync.join") else { return Ok(false) };
    let code = crate::secrets::open(v["code"].as_str().unwrap_or(""));
    begin(c, v["account"].as_i64().unwrap_or(0), Some(&code), false)?;
    c.execute("DELETE FROM settings WHERE key='sync.join'", []).map_err(err)?;
    Ok(true)
}

/// Runs for as long as Tamurt does: writes changes a few seconds after they were made, and hears
/// from the mail server when another device wrote.
pub fn start(app: AppHandle, path: std::path::PathBuf) {
    let say = |app: &AppHandle, r: &R<bool>| match r {
        Ok(true) => { let _ = app.emit("settings-synced", true); let _ = app.emit("sync-state", ""); }
        Ok(false) => { let _ = app.emit("sync-state", ""); }
        Err(e) => { let _ = app.emit("sync-state", e.as_str()); }
    };
    let (app2, path2) = (app.clone(), path.clone());
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(700));
        let at = CHANGED.load(Ordering::Relaxed);
        if at == 0 || db::now_ms() - at < 3000 {
            continue;
        }
        let Ok(c) = db::open(&path2) else { continue };
        if setup(&c).is_none() || db::setting_bool(&c, "app.offline", false) {
            CHANGED.store(0, Ordering::Relaxed);
            continue;
        }
        // a change made while this one is written starts the clock again
        let _ = CHANGED.compare_exchange(at, 0, Ordering::Relaxed, Ordering::Relaxed);
        let r = round(&c);
        if r.is_err() {
            let _ = CHANGED.compare_exchange(0, db::now_ms() + 30_000, Ordering::Relaxed, Ordering::Relaxed);
        }
        say(&app2, &r);
    });
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(6));
        loop {
            RESTART.store(false, Ordering::Relaxed);
            let mut rest = 5;
            if let Ok(c) = db::open(&path) {
                if !db::setting_bool(&c, "app.offline", false) {
                    if db::get_setting(&c, "sync.join").is_some() {
                        let r = finish_join(&c);
                        rest = if r.is_err() { 40 } else { 1 };
                        say(&app, &r);
                    }
                    if let Some((id, _)) = setup(&c) {
                        let r = round(&c);
                        say(&app, &r);
                        rest = match (&r, db::account(&c, id)) {
                            (Ok(_), Ok(acc)) => match listen(&c, &acc) {
                                Ok(true) => 0,
                                Ok(false) => 1,
                                Err(_) => 20,
                            },
                            _ => 60,
                        };
                    }
                }
            }
            let end = std::time::Instant::now() + Duration::from_secs(rest);
            while std::time::Instant::now() < end && !RESTART.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    });
}

/// Waits until another device writes. A server that can't tell is asked every 40 seconds.
fn listen(c: &Connection, acc: &Account) -> R<bool> {
    let mut s = net::imap_connect(c, acc)?;
    let Some(path) = folder(&mut s, FOLDER, false)? else { return Ok(false) };
    let idle = s.capabilities().map(|k| k.has_str("IDLE")).unwrap_or(false);
    let _ = s.logout();
    let stop = || RESTART.load(Ordering::Relaxed);
    // a change that came right after the last look counts as well
    let seen = db::get_setting(c, "sync.seen").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    net::imap_idle(c, acc, &path, seen, Duration::from_secs(if idle { 600 } else { 40 }), &stop)
}

// ---------------------------------------------------------------- commands

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncState {
    on: bool,
    joining: bool,
    account_id: i64,
    last: i64,
}

#[tauri::command]
pub fn sync_state(state: State<AppState>) -> R<SyncState> {
    let c = state.db.lock().map_err(err)?;
    let own = setup(&c);
    Ok(SyncState {
        on: own.is_some(),
        joining: db::get_setting(&c, "sync.join").is_some(),
        account_id: own.map(|o| o.0).unwrap_or(0),
        last: db::get_setting(&c, "sync.last").and_then(|v| v.as_i64()).unwrap_or(0),
    })
}

/// The code, to show it to the person for another device.
#[tauri::command]
pub fn sync_code(state: State<AppState>) -> R<String> {
    setup(&*state.db.lock().map_err(err)?).map(|s| s.1).ok_or_else(|| "Sync is off.".into())
}

#[tauri::command]
pub async fn sync_begin(app: AppHandle, state: State<'_, AppState>, account_id: i64, code: Option<String>, fresh: bool) -> R<String> {
    let path = state.db_path.clone();
    let r = crate::send::blocking(move || begin(&db::open(&path)?, account_id, code.as_deref(), fresh)).await?;
    let _ = app.emit("settings-synced", true);
    Ok(r)
}

#[tauri::command]
pub async fn sync_end(state: State<'_, AppState>, erase: bool) -> R<()> {
    let path = state.db_path.clone();
    crate::send::blocking(move || end(&db::open(&path)?, erase)).await
}

#[tauri::command]
pub async fn sync_now(app: AppHandle, state: State<'_, AppState>) -> R<()> {
    let path = state.db_path.clone();
    if crate::send::blocking(move || round(&db::open(&path)?)).await? {
        let _ = app.emit("settings-synced", true);
    }
    Ok(())
}

/// Every value the interface keeps in memory, after another device changed some.
#[tauri::command]
pub fn all_settings(state: State<AppState>) -> R<Map<String, Value>> {
    let c = state.db.lock().map_err(err)?;
    let mut st = c.prepare("SELECT key, value FROM settings").map_err(err)?;
    let rows: Vec<(String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.flatten().collect();
    Ok(rows.into_iter().filter(|(k, _)| SETTINGS.contains(&k.as_str()) || k == "accounts.colors").filter_map(|(k, v)| Some((k, serde_json::from_str(&v).ok()?))).collect())
}

/// The folder of a settings message is never shown.
pub fn hides(path: &str) -> bool {
    [FOLDER, PICTURES].iter().any(|f| path == *f || path.ends_with(&format!("/{f}")) || path.ends_with(&format!(".{f}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{rngs::StdRng, Rng, SeedableRng};

    const T: i64 = 1_798_000_000_000;

    fn device(mails: &[&str]) -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        db::ensure_defaults(&c).unwrap();
        for (i, m) in mails.iter().enumerate() {
            let id = 10 + i as i64;
            c.execute("INSERT INTO accounts(id,name,email,kind) VALUES (?1,?2,?2,'imap')", params![id, m]).unwrap();
            c.execute("INSERT INTO folders(id,account_id,name,role,remote_path) VALUES (?1,?2,'Bills','','Bills')", params![id * 100 + mails.len() as i64, id]).unwrap();
            db::save_record(&c, &Record { id: 0, kind: "identity".into(), parent_id: id, data: json!({"name": "", "email": m, "signature": "", "signatureHtml": false, "isDefault": true}) }).unwrap();
        }
        c
    }

    fn add(c: &Connection, kind: &str, parent: i64, data: Value) -> i64 {
        db::save_record(c, &Record { id: 0, kind: kind.into(), parent_id: parent, data }).unwrap()
    }

    fn list(c: &Connection, kind: &str) -> Vec<Value> {
        db::records(c, kind).unwrap().into_iter().map(|r| r.data).collect()
    }

    fn change(c: &Connection, kind: &str, f: impl Fn(&mut Value) -> bool) {
        for mut r in db::records(c, kind).unwrap() {
            if f(&mut r.data) {
                db::save_record(c, &r).unwrap();
            }
        }
    }

    #[test]
    fn codes_survive_people() {
        for _ in 0..200 {
            let code = new_code();
            assert_eq!(code.len(), 34, "{code}");
            assert_eq!(write_code(&read_code(&code).unwrap()), code);
            assert!(read_code(&code.to_lowercase().replace('-', " ")).is_ok());
        }
        let code = write_code(&[7; 16]);
        let mut wrong = 0;
        for i in 0..code.len() {
            let mut b = code.clone().into_bytes();
            if b[i] != b'-' { b[i] = if b[i] == b'Z' { b'Y' } else { b'Z' }; wrong += read_code(std::str::from_utf8(&b).unwrap()).is_err() as i32; }
        }
        assert!(wrong >= 27, "one wrong letter is noticed ({wrong} of 28)");
        assert!(read_code("").is_err() && read_code("hello").is_err());
    }

    #[test]
    fn only_the_code_opens_it() {
        let (a, b) = (new_code(), new_code());
        let doc: Doc = [("set\tx".to_string(), Entry::new(json!("geheim"), 5))].into();
        let sealed = lock(&a, &doc).unwrap();
        assert!(!sealed.windows(6).any(|w| w == b"geheim"));
        assert_eq!(unlock(&a, &sealed).unwrap(), Some(doc));
        assert_eq!(unlock(&b, &sealed).unwrap(), None);
        let mut bent = sealed.clone();
        bent[20] ^= 1;
        assert_eq!(unlock(&a, &bent).unwrap(), None, "a changed message is not used");
        let mail = envelope(&Account { email: "me@x.org".into(), ..Default::default() }, &sealed, SUBJECT, "12ab");
        assert_eq!(inside(&mail).unwrap(), sealed);
        assert!(is_ours(&net::parse_raw(&mail, 1, 1).unwrap().message_id));
    }

    #[test]
    fn a_pc_and_a_phone_agree() {
        let pc = device(&["me@x.org", "work@y.org"]);
        let phone = device(&["me@x.org"]);
        change(&pc, "identity", |d| { let hit = d["email"] == "me@x.org"; if hit { d["signature"] = json!("Aya"); } hit });
        change(&phone, "tag", |d| { let hit = d["key"] == "work"; if hit { d["color"] = json!("#000000"); } hit });
        add(&phone, "snippet", 0, json!({"name": "Phone one", "short": "", "html": "x"}));
        add(&pc, "filter", 10, json!({"name": "Bills", "actions": [{"kind": "moveTo", "value": 1002}, {"kind": "addTag", "value": "work"}]}));
        add(&pc, "filter", 11, json!({"name": "Only at work", "actions": []}));
        db::set_setting(&pc, "compose.undoSeconds", &json!(20)).unwrap();
        db::set_setting(&pc, "accounts.colors", &json!({"10": "#112233", "11": "#445566"})).unwrap();
        db::set_setting(&pc, "view.folderPaneWidth", &json!(300)).unwrap();

        let (d1, _) = exchange(&pc, &Doc::new(), true, T).unwrap();
        let (d2, touched) = exchange(&phone, &d1, true, T + 1000).unwrap();
        assert!(touched);
        assert_eq!(list(&phone, "identity").len(), 1);
        assert_eq!(list(&phone, "identity")[0]["signature"], "Aya");
        let f = list(&phone, "filter");
        assert_eq!((f.len(), &f[0]["actions"][0]["value"]), (1, &json!(1001)), "the same folder has another number there; the other account's filter waits");
        assert_eq!(db::get_setting(&phone, "compose.undoSeconds"), Some(json!(20)));
        assert_eq!(db::get_setting(&phone, "accounts.colors"), Some(json!({"10": "#112233"})));
        assert_eq!(db::get_setting(&phone, "view.folderPaneWidth"), None, "sizes stay with the device");
        assert!(list(&phone, "tag").iter().any(|t| t["key"] == "work" && t["color"] != "#000000"), "joining: the others' word counts");

        let (d3, touched) = exchange(&pc, &d2, false, T + 2000).unwrap();
        assert!(touched && list(&pc, "snippet").len() == 1);
        assert_eq!(d3, d2, "nothing left to write");
        assert_eq!(exchange(&phone, &d3, false, T + 3000).unwrap(), (d3.clone(), false), "and it stays quiet");

        // both change different things, and both the same thing: later wins
        change(&pc, "snippet", |d| { d["html"] = json!("from pc"); true });
        change(&phone, "filter", |d| { d["name"] = json!("Invoices"); true });
        let (a, _) = exchange(&pc, &d3, false, T + 4000).unwrap();
        change(&phone, "snippet", |d| { d["html"] = json!("from phone"); true });
        let (b, _) = exchange(&phone, &d3, false, T + 5000).unwrap();
        // written at the same moment: two messages, put together by whoever looks next
        let mut both = a.clone();
        merge(&mut both, b.clone());
        let mut other = b;
        merge(&mut other, a);
        assert_eq!(both, other);
        exchange(&pc, &both, false, T + 6000).unwrap();
        exchange(&phone, &both, false, T + 6000).unwrap();
        for c in [&pc, &phone] {
            assert_eq!(list(c, "snippet")[0]["html"], "from phone");
            assert!(list(c, "filter").iter().any(|f| f["name"] == "Invoices"));
        }
        assert_eq!(list(&pc, "filter").iter().find(|f| f["name"] == "Invoices").unwrap()["actions"][0]["value"], 1002, "its folder here is still right");

        // deleted on the phone, gone on the PC; the PC's own work filter is untouched by a device that can't see it
        phone.execute("DELETE FROM records WHERE kind='snippet'", []).unwrap();
        let (d, _) = exchange(&phone, &both, false, T + 7000).unwrap();
        exchange(&pc, &d, false, T + 8000).unwrap();
        assert!(list(&pc, "snippet").is_empty() && list(&pc, "filter").iter().any(|f| f["name"] == "Only at work"));

        // the phone gets the second account later: its filter, colour and signature come by themselves
        phone.execute("INSERT INTO accounts(id,name,email,kind) VALUES (30,'w','Work@y.org','imap')", []).unwrap();
        exchange(&phone, &d, false, T + 9000).unwrap();
        assert!(db::records(&phone, "filter").unwrap().iter().any(|f| f.data["name"] == "Only at work" && f.parent_id == 30));
        assert_eq!(db::get_setting(&phone, "accounts.colors").unwrap()["30"], "#445566");
        // an address book of 1 default identity each is kept even when the others deleted it
        pc.execute("DELETE FROM records WHERE kind='identity' AND parent_id=10", []).unwrap();
        let (d, _) = exchange(&pc, &d, false, T + 10_000).unwrap();
        exchange(&phone, &d, false, T + 11_000).unwrap();
        assert!(db::records(&phone, "identity").unwrap().iter().any(|r| r.parent_id == 10));
    }

    #[test]
    fn a_folder_that_is_not_there_yet_is_found_later() {
        let (pc, phone) = (device(&["me@x.org"]), device(&["me@x.org"]));
        phone.execute("DELETE FROM folders WHERE name='Bills'", []).unwrap();
        add(&pc, "filter", 10, json!({"name": "B", "actions": [{"kind": "moveTo", "value": "1001"}]}));
        add(&pc, "quickstep", 0, json!({"name": "Q", "steps": [{"do": "move", "value": 1001}]}));
        let (d, _) = exchange(&pc, &Doc::new(), true, T).unwrap();
        let (d2, _) = exchange(&phone, &d, true, T + 1).unwrap();
        assert_eq!(list(&phone, "filter")[0]["actions"][0]["value"], "", "it moves nothing meanwhile");
        phone.execute("INSERT INTO folders(id,account_id,name,role,remote_path) VALUES (77,10,'Bills','','Bills')", []).unwrap();
        let (d3, _) = exchange(&phone, &d2, false, T + 2).unwrap();
        assert_eq!((list(&phone, "filter")[0]["actions"][0]["value"].clone(), list(&phone, "quickstep")[0]["steps"][0]["value"].clone()), (json!(77), json!(77)));
        assert_eq!(d3, d2, "finding it is not a change for the others");
    }

    #[test]
    fn joining_keeps_what_only_this_device_has() {
        let (pc, phone) = (device(&["me@x.org"]), device(&["me@x.org"]));
        let same = json!({"name": "Thanks", "short": ";t", "html": "Thank you"});
        add(&pc, "snippet", 0, same.clone());
        add(&phone, "snippet", 0, same);
        change(&phone, "identity", |d| { d["signature"] = json!("Written here"); true });
        let (d, _) = exchange(&pc, &Doc::new(), true, T).unwrap();
        let (d, _) = exchange(&phone, &d, true, T + 1).unwrap();
        exchange(&pc, &d, false, T + 2).unwrap();
        assert_eq!((list(&pc, "snippet").len(), list(&phone, "snippet").len()), (1, 1), "the same snippet isn't there twice");
        assert_eq!(list(&pc, "identity")[0]["signature"], "Written here");
    }

    /// Three devices do random things in any order, with clocks that are hours apart: in the end all have the same.
    #[test]
    fn everyone_ends_up_the_same() {
        for seed in 0..60 {
            let mut r = StdRng::seed_from_u64(seed);
            let dev: Vec<Connection> = (0..3).map(|_| device(&["me@x.org"])).collect();
            let skew = [0i64, r.gen_range(-9_000_000..9_000_000), r.gen_range(-9_000_000..9_000_000)];
            let mut box_: Vec<Doc> = vec![];
            let mut joined = [false; 3];
            let mut now = T;
            for step in 0..90 {
                now += r.gen_range(1..40_000);
                let i = r.gen_range(0..3);
                let c = &dev[i];
                match r.gen_range(0..6) {
                    0 => { add(c, "snippet", 0, json!({"name": format!("S{step}"), "html": "a"})); }
                    1 => change(c, "snippet", |d| { d["html"] = json!(format!("b{step}")); true }),
                    2 => { c.execute("DELETE FROM records WHERE id IN (SELECT id FROM records WHERE kind='snippet' ORDER BY random() LIMIT 1)", []).unwrap(); }
                    3 => change(c, "tag", |d| { let hit = d["key"] == "work"; if hit { d["name"] = json!(format!("W{step}")); } hit }),
                    _ => {
                        let mut seen = Doc::new();
                        let read = box_.len();
                        box_.iter().for_each(|d| merge(&mut seen, d.clone()));
                        let (d, _) = exchange(c, &seen, !joined[i], now + skew[i]).unwrap();
                        joined[i] = true;
                        if d != seen || read != 1 {
                            // sometimes another device writes before the old ones are removed
                            if r.gen_bool(0.7) { box_.clear(); }
                            box_.push(d);
                        }
                    }
                }
            }
            for _ in 0..3 {
                for (i, c) in dev.iter().enumerate() {
                    now += 1000;
                    let mut seen = Doc::new();
                    box_.iter().for_each(|d| merge(&mut seen, d.clone()));
                    let (d, _) = exchange(c, &seen, !joined[i], now + skew[i]).unwrap();
                    joined[i] = true;
                    box_ = vec![d];
                }
            }
            let look = |c: &Connection| { let mut v: Vec<String> = list(c, "snippet").into_iter().chain(list(c, "tag")).map(|v| v.to_string()).collect(); v.sort(); v };
            assert_eq!(look(&dev[0]), look(&dev[1]), "seed {seed}");
            assert_eq!(look(&dev[1]), look(&dev[2]), "seed {seed}");
        }
    }

    /// Notes: whatever is written on any device, in any order, is still there in the end.
    #[test]
    fn no_text_of_a_note_is_ever_lost() {
        let now_of = |c: &Connection| crate::notes::list(c).unwrap();
        for seed in 0..80 {
            let mut r = StdRng::seed_from_u64(seed);
            let dev: Vec<Connection> = (0..3).map(|_| device(&["me@x.org"])).collect();
            let skew = [0i64, r.gen_range(-9_000_000..9_000_000), r.gen_range(-9_000_000..9_000_000)];
            let mut box_: Vec<Doc> = vec![];
            let mut joined = [false; 3];
            let mut now = T;
            let look = |i: usize, box_: &mut Vec<Doc>, joined: &mut [bool; 3], now: i64, late: bool| {
                let mut seen = Doc::new();
                let read = box_.len();
                box_.iter().for_each(|d| merge(&mut seen, d.clone()));
                let (d, _) = exchange(&dev[i], &seen, !joined[i], now + skew[i]).unwrap();
                joined[i] = true;
                if d != seen || read != 1 {
                    if !late { box_.clear(); }
                    box_.push(d);
                }
            };
            // every word that was written and not written over on the same device
            let mut last: BTreeMap<(usize, String), String> = BTreeMap::new();
            for step in 0..70 {
                now += r.gen_range(1..40_000);
                let i = r.gen_range(0..3);
                let mine = now_of(&dev[i]);
                match r.gen_range(0..6) {
                    0 | 1 => {
                        let word = format!("word{step}");
                        let mut n = if mine.is_empty() || r.gen_bool(0.3) { json!({"title": "N"}) } else { mine[r.gen_range(0..mine.len())].clone() };
                        // writing goes on at the end: what stood there stays
                        n["html"] = json!(format!("{} {word}", n["html"].as_str().unwrap_or("")));
                        let base = n["rev"].as_i64().unwrap_or(0);
                        let n = crate::notes::save(&dev[i], n, base, now + skew[i]).unwrap();
                        last.insert((i, n["sid"].as_str().unwrap().into()), word);
                    }
                    2 if !mine.is_empty() => {
                        let mut n = mine[r.gen_range(0..mine.len())].clone();
                        n["pinned"] = json!(n["pinned"] != true);
                        let base = n["rev"].as_i64().unwrap_or(0);
                        crate::notes::save(&dev[i], n, base, now + skew[i]).unwrap();
                    }
                    3 if joined == [true; 3] => {
                        // two devices look at the same moment, and both write
                        let j = (i + 1) % 3;
                        let mut both = box_.clone();
                        look(i, &mut both, &mut joined, now, false);
                        let mut other = box_.clone();
                        look(j, &mut other, &mut joined, now + 1, false);
                        both.extend(other);
                        both.dedup();
                        box_ = both;
                    }
                    _ => { let late = r.gen_bool(0.3); look(i, &mut box_, &mut joined, now, late); }
                }
            }
            for _ in 0..3 {
                for i in 0..3 {
                    now += 1000;
                    look(i, &mut box_, &mut joined, now, false);
                }
            }
            let all = |i: usize| { let mut v: Vec<String> = now_of(&dev[i]).into_iter().map(|v| v.to_string()).collect(); v.sort(); v };
            assert_eq!(all(0), all(1), "seed {seed}");
            assert_eq!(all(1), all(2), "seed {seed}");
            let text = all(0).join("\n");
            for w in last.values() {
                assert!(text.contains(&format!("{w} ")) || text.contains(&format!("{w}\"")), "seed {seed}: {w} is lost");
            }
        }
    }

    #[test]
    fn snoozed_and_waiting_emails_are_the_same_everywhere() {
        let (pc, phone) = (device(&["me@x.org"]), device(&["me@x.org"]));
        let mail = |c: &Connection| c.execute("INSERT INTO messages(folder_id,account_id,message_id,subject,date) VALUES((SELECT id FROM folders LIMIT 1),10,'<m@x>','Hi',5)", []).unwrap();
        let until = |c: &Connection| c.query_row("SELECT snooze_until FROM messages", [], |r| r.get::<_, i64>(0)).unwrap();
        mail(&pc);
        let day = db::now_ms() + DAY;
        pc.execute("UPDATE messages SET snooze_until=?1", [day]).unwrap();
        crate::waiting::start(&pc, 10, "<sent@x>", "Offer", "a@b.org", 5, day).unwrap();
        let (d, _) = exchange(&pc, &Doc::new(), true, T).unwrap();
        // the email comes to the phone later than the news about it
        let (d, _) = exchange(&phone, &d, true, T + 1).unwrap();
        assert_eq!(exchange(&phone, &d, false, T + 2).unwrap(), (d.clone(), false), "it waits quietly");
        mail(&phone);
        let (d, touched) = exchange(&phone, &d, false, T + 3).unwrap();
        assert!(touched && until(&phone) == day);
        assert_eq!(crate::waiting::list(&phone).unwrap().len(), 1);
        // back now on the phone, and nobody waits any more
        phone.execute("UPDATE messages SET snooze_until=0", []).unwrap();
        let w = crate::waiting::list(&phone).unwrap();
        crate::waiting::answer(&phone, &w[0].key, -1).unwrap();
        let (d, _) = exchange(&phone, &d, false, T + 4).unwrap();
        exchange(&pc, &d, false, T + 5).unwrap();
        assert_eq!(until(&pc), 0);
        assert!(crate::waiting::list(&pc).unwrap().is_empty());
    }

    /// tests/dovecot/start.sh, then TAMURT_TEST_IMAP=127.0.0.1:10143 cargo test --lib setsync
    #[test]
    fn through_a_real_mailbox() {
        let Ok(v) = std::env::var("TAMURT_TEST_IMAP") else { return };
        let (host, port) = v.rsplit_once(':').unwrap();
        let user = format!("setsync-{}@test.example", rand::random::<u32>());
        let dir = std::env::temp_dir().join(format!("tamurt-setsync-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let make = |n: &str| {
            let c = db::open(&dir.join(n)).unwrap();
            db::migrate(&c).unwrap();
            db::ensure_defaults(&c).unwrap();
            c.execute("INSERT INTO accounts(id,name,email,kind,in_host,in_port,in_security,username,password,auth) VALUES(5,'S',?1,'imap',?2,?3,'none',?1,'secret','password')", params![user, host, port.parse::<i64>().unwrap()]).unwrap();
            c
        };
        let (pc, phone) = (make("pc.sqlite"), make("phone.sqlite"));
        let acc = db::account(&pc, 5).unwrap();
        add(&pc, "snippet", 0, json!({"name": "Hello", "short": "", "html": "Hi"}));
        let e = begin(&phone, 5, Some(&new_code()), false).unwrap_err();
        assert!(e.contains("no Tamurt settings"), "{e}");
        let code = begin(&pc, 5, None, false).unwrap();
        assert_eq!(begin(&phone, 5, None, false).unwrap_err(), "exists");
        assert!(begin(&phone, 5, Some(&new_code()), false).unwrap_err().contains("other settings"));
        begin(&phone, 5, Some(&code.to_lowercase()), false).unwrap();
        assert_eq!(list(&phone, "snippet").len(), 1);

        // the phone listens; a change on the PC is there within seconds
        let heard = {
            let path = dir.join("phone.sqlite");
            std::thread::spawn(move || {
                let c = db::open(&path).unwrap();
                let at = std::time::Instant::now();
                let acc = db::account(&c, 5).unwrap();
                RESTART.store(false, Ordering::Relaxed);
                // as in the app: a wait can end early (the computer woke up), then it listens again
                while at.elapsed() < Duration::from_secs(20) {
                    listen(&c, &acc).unwrap();
                    if round(&c).unwrap() {
                        break;
                    }
                }
                at.elapsed()
            })
        };
        std::thread::sleep(Duration::from_millis(1500));
        change(&pc, "snippet", |d| { d["html"] = json!("Changed"); true });
        round(&pc).unwrap();
        assert!(heard.join().unwrap() < Duration::from_secs(10));
        assert_eq!(list(&phone, "snippet")[0]["html"], "Changed");

        // a change that comes between two waits is heard at once, not at the end of the next one
        round(&phone).unwrap();
        change(&pc, "snippet", |d| { d["html"] = json!("Between"); true });
        round(&pc).unwrap();
        RESTART.store(false, Ordering::Relaxed);
        let at = std::time::Instant::now();
        assert!(listen(&phone, &acc).unwrap() && at.elapsed() < Duration::from_secs(5));
        round(&phone).unwrap();
        assert_eq!(list(&phone, "snippet")[0]["html"], "Between");
        change(&pc, "snippet", |d| { d["html"] = json!("Changed"); true });
        round(&pc).unwrap();
        round(&phone).unwrap();

        // a note with a picture: the picture travels once, by itself
        let png = [vec![0x89, b'P', b'N', b'G'], (0..90_000u32).map(|i| (i * 7 % 251) as u8).collect()].concat();
        let h = crate::notes::add_pic(&pc, &png, false, db::now_ms()).unwrap();
        let n = crate::notes::save(&pc, json!({"title": "Room", "html": format!("<img data-pic=\"{h}\">")}), 0, 5).unwrap();
        round(&pc).unwrap();
        assert!(round(&phone).unwrap());
        assert_eq!(crate::notes::pic(&phone, &h).unwrap().unwrap().1, png);
        let mut two = crate::notes::list(&phone).unwrap().remove(0);
        two["title"] = json!("The room");
        crate::notes::save(&phone, two, n["rev"].as_i64().unwrap(), 6).unwrap();
        round(&phone).unwrap();
        round(&pc).unwrap();
        assert_eq!(crate::notes::list(&pc).unwrap()[0]["title"], "The room");

        // one small message is all that is there, and the folder stays out of the mail list
        let mut s = net::imap_connect(&pc, &acc).unwrap();
        assert_eq!(s.select(FOLDER).unwrap().exists, 1);
        assert_eq!(s.select(PICTURES).unwrap().exists, 1);
        net::imap_sync(&pc, &acc).unwrap();
        assert_eq!(pc.query_row("SELECT COUNT(*) FROM folders WHERE remote_path LIKE ?1", ["Tamurt%"], |r| r.get::<_, i64>(0)).unwrap(), 0);
        // a copy in a folder that is shown (as in Gmail's All Mail) is never listed
        let copy = envelope(&acc, &lock(&code, &Doc::new()).unwrap(), SUBJECT, "77");
        s.append("INBOX", &copy).finish().unwrap();
        net::imap_sync(&pc, &acc).unwrap();
        assert_eq!(pc.query_row("SELECT COUNT(*) FROM messages WHERE snooze_until=0", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(pc.query_row("SELECT COUNT(*) FROM messages WHERE snooze_until=?1", [HIDDEN], |r| r.get::<_, i64>(0)).unwrap(), 1);

        // started again with a new code elsewhere: this one says so and overwrites nothing
        end(&phone, false).unwrap();
        begin(&phone, 5, None, true).unwrap();
        change(&pc, "snippet", |d| { d["html"] = json!("Lost?"); true });
        assert!(round(&pc).unwrap_err().contains("new code"));
        round(&phone).unwrap();
        assert_eq!(list(&phone, "snippet")[0]["html"], "Changed");
        end(&phone, true).unwrap();
        assert!(s.select(PICTURES).is_err());
        assert!(s.select(FOLDER).is_err(), "turned off for good: nothing stays in the mailbox");
        std::fs::remove_dir_all(dir).ok();
    }
}
