//! Import from Thunderbird: accounts, address books, calendars and local folders.
//!
//! Thunderbird's own files are only read, never changed: each database is copied
//! to a temporary file first (Thunderbird may be running and holding it open).
//! Passwords are not imported (Thunderbird keeps them encrypted with its own key);
//! Gmail and Outlook accounts sign in with one click, others ask for the password.

use crate::db::{self, Record};
use crate::net;
use rusqlite::{params, Connection, OpenFlags};
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

type R<T> = Result<T, String>;
fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct TbAccount {
    pub email: String,
    pub full_name: String,
    pub kind: String,
    pub in_host: String,
    pub in_port: i64,
    pub in_security: String,
    pub username: String,
    pub out_host: String,
    pub out_port: i64,
    pub out_security: String,
    pub out_username: String,
    pub auth: String,
    pub oauth_provider: String,
    /// already set up in Tamurt: skipped
    pub exists: bool,
}

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct TbScan {
    pub profile: String,
    pub profiles: Vec<String>,
    pub accounts: Vec<TbAccount>,
    pub contacts: usize,
    pub events: usize,
    pub local_folders: Vec<(String, usize)>,
}

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct TbImported {
    pub accounts: usize,
    pub contacts: usize,
    pub events: usize,
    pub messages: usize,
    pub folders: usize,
    pub notes: Vec<String>,
}

/// Thunderbird profile folders on this computer, the default one first.
pub fn find_profiles() -> Vec<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Thunderbird"))
    } else {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".thunderbird"))
    };
    let Some(base) = base else { return vec![] };
    profiles_in(&base)
}

pub fn profiles_in(base: &Path) -> Vec<PathBuf> {
    let Ok(ini) = std::fs::read_to_string(base.join("profiles.ini")) else { return vec![] };
    let mut out: Vec<(bool, PathBuf)> = vec![];
    let (mut path, mut relative, mut default) = (None::<String>, true, false);
    let flush = |path: &mut Option<String>, relative: bool, default: bool, out: &mut Vec<(bool, PathBuf)>| {
        if let Some(p) = path.take() {
            let full = if relative { base.join(&p) } else { PathBuf::from(&p) };
            if full.join("prefs.js").exists() {
                out.push((default, full));
            }
        }
    };
    for line in ini.lines().map(str::trim) {
        if line.starts_with('[') {
            flush(&mut path, relative, default, &mut out);
            relative = true;
            default = false;
        } else if let Some(v) = line.strip_prefix("Path=") {
            path = Some(v.replace('\\', "/"));
        } else if let Some(v) = line.strip_prefix("IsRelative=") {
            relative = v != "0";
        } else if line == "Default=1" {
            default = true;
        }
    }
    flush(&mut path, relative, default, &mut out);
    // the [Install...] section names the profile Thunderbird really opens
    for line in ini.lines().map(str::trim) {
        if let Some(v) = line.strip_prefix("Default=").filter(|v| v.contains('/') || v.contains('.')) {
            let p = base.join(v.replace('\\', "/"));
            for o in out.iter_mut() {
                o.0 = o.1 == p;
            }
        }
    }
    out.sort_by_key(|(d, _)| !d);
    out.into_iter().map(|(_, p)| p).collect()
}

/// Reads prefs.js: user_pref("key", value);
pub fn read_prefs(profile: &Path) -> HashMap<String, String> {
    let mut m = HashMap::new();
    let Ok(text) = std::fs::read_to_string(profile.join("prefs.js")) else { return m };
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("user_pref(\"") else { continue };
        let Some(end) = rest.find("\",") else { continue };
        let key = &rest[..end];
        let mut val = rest[end + 2..].trim().trim_end_matches(';').trim().trim_end_matches(')').trim().to_string();
        if val.starts_with('"') && val.ends_with('"') && val.len() >= 2 {
            val = val[1..val.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\");
        }
        m.insert(key.to_string(), val);
    }
    m
}

fn security(socket_type: &str) -> String {
    match socket_type {
        "3" => "ssl",
        "2" => "starttls",
        _ => "none",
    }
    .into()
}

pub fn accounts_from_prefs(p: &HashMap<String, String>) -> Vec<TbAccount> {
    let get = |k: String| p.get(&k).cloned().unwrap_or_default();
    let mut out = vec![];
    for acc in get("mail.accountmanager.accounts".into()).split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let server = get(format!("mail.account.{acc}.server"));
        let kind = get(format!("mail.server.{server}.type"));
        if kind != "imap" && kind != "pop3" {
            continue; // local folders, news and feeds
        }
        let ident = get(format!("mail.account.{acc}.identities"));
        let ident = ident.split(',').next().unwrap_or("").trim().to_string();
        let email = get(format!("mail.identity.{ident}.useremail"));
        let host = get(format!("mail.server.{server}.hostname"));
        let sock = get(format!("mail.server.{server}.socketType"));
        let in_security = if sock.is_empty() { "ssl".to_string() } else { security(&sock) };
        let default_port = match (kind.as_str(), in_security.as_str()) {
            ("imap", "ssl") => 993,
            ("imap", _) => 143,
            (_, "ssl") => 995,
            _ => 110,
        };
        let port = get(format!("mail.server.{server}.port")).parse().unwrap_or(default_port);
        let oauth = get(format!("mail.server.{server}.authMethod")) == "10";
        let hl = host.to_lowercase();
        let provider = if hl.contains("gmail") || hl.contains("googlemail") {
            "google"
        } else if hl.contains("outlook") || hl.contains("office365") || hl.contains("hotmail") || hl.contains("live.com") {
            "microsoft"
        } else {
            ""
        };
        let smtp = {
            let s = get(format!("mail.identity.{ident}.smtpServer"));
            if s.is_empty() { get("mail.smtp.defaultserver".into()) } else { s }
        };
        let out_host = get(format!("mail.smtpserver.{smtp}.hostname"));
        let try_ssl = get(format!("mail.smtpserver.{smtp}.try_ssl"));
        let out_security = if try_ssl.is_empty() { "ssl".to_string() } else { security(&try_ssl) };
        let out_port = get(format!("mail.smtpserver.{smtp}.port"))
            .parse()
            .unwrap_or(if out_security == "ssl" { 465 } else { 587 });
        out.push(TbAccount {
            email: if email.is_empty() { get(format!("mail.server.{server}.userName")) } else { email },
            full_name: get(format!("mail.identity.{ident}.fullName")),
            kind,
            in_host: host,
            in_port: port,
            in_security,
            username: get(format!("mail.server.{server}.userName")),
            out_host,
            out_port,
            out_security,
            out_username: get(format!("mail.smtpserver.{smtp}.username")),
            // Gmail and Outlook sign in through the browser in Tamurt, whatever Thunderbird used
            auth: if oauth || !provider.is_empty() { "oauth2".into() } else { "password".into() },
            oauth_provider: provider.into(),
            exists: false,
        });
    }
    out
}

/// Opens a copy of a Thunderbird database, read-only, so Thunderbird's file is never touched.
fn open_copy(path: &Path) -> Option<(Connection, PathBuf)> {
    if !path.exists() {
        return None;
    }
    let tmp = std::env::temp_dir().join(format!("tamurt-tb-{}-{}", std::process::id(), rand::random::<u32>()));
    std::fs::copy(path, &tmp).ok()?;
    for ext in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{ext}", path.display()));
        if side.exists() {
            let _ = std::fs::copy(&side, PathBuf::from(format!("{}{ext}", tmp.display())));
        }
    }
    let c = Connection::open_with_flags(&tmp, OpenFlags::SQLITE_OPEN_READ_WRITE).ok()?;
    Some((c, tmp))
}

fn remove_copy(tmp: &Path) {
    let _ = std::fs::remove_file(tmp);
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", tmp.display()));
    }
}

/// Simple vCard reading for Thunderbird 102+ (which keeps each card as a vCard).
fn from_vcard(v: &str) -> HashMap<&'static str, String> {
    let mut m = HashMap::new();
    let unfolded = v.replace("\r\n ", "").replace("\n ", "");
    for line in unfolded.lines() {
        let Some((head, val)) = line.split_once(':') else { continue };
        let name = head.split(';').next().unwrap_or("").to_ascii_uppercase();
        let val = val.replace("\\,", ",").replace("\\;", ";").replace("\\n", "\n");
        let key = match name.as_str() {
            "FN" => "displayName",
            "NICKNAME" => "nickname",
            "TITLE" => "jobTitle",
            "NOTE" => "notes",
            "URL" => "website",
            "BDAY" => "birthday",
            "ORG" => {
                m.insert("org", val.split(';').next().unwrap_or("").to_string());
                continue;
            }
            "N" => {
                let parts: Vec<&str> = val.split(';').collect();
                m.insert("lastName", parts.first().unwrap_or(&"").to_string());
                m.insert("firstName", parts.get(1).unwrap_or(&"").to_string());
                continue;
            }
            "EMAIL" => {
                if m.contains_key("email") {
                    "email2"
                } else {
                    "email"
                }
            }
            "TEL" => {
                let h = head.to_ascii_lowercase();
                if h.contains("cell") {
                    "phoneMobile"
                } else if h.contains("home") {
                    "phoneHome"
                } else {
                    "phoneWork"
                }
            }
            _ => continue,
        };
        m.entry(key).or_insert(val);
    }
    m
}

/// Contacts from every Thunderbird address book (abook*.sqlite and history.sqlite).
pub fn read_contacts(profile: &Path) -> Vec<(String, serde_json::Value)> {
    let mut out = vec![];
    let Ok(dir) = std::fs::read_dir(profile) else { return out };
    let mut files: Vec<PathBuf> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            (n.starts_with("abook") || n == "history.sqlite") && n.ends_with(".sqlite")
        })
        .collect();
    files.sort();
    for f in files {
        let book = if f.file_name().and_then(|n| n.to_str()) == Some("history.sqlite") { "collected" } else { "personal" };
        let Some((c, tmp)) = open_copy(&f) else { continue };
        let mut cards: HashMap<String, HashMap<String, String>> = HashMap::new();
        if let Ok(mut st) = c.prepare("SELECT card, name, value FROM properties") {
            if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2).unwrap_or_default()))) {
                for (card, name, value) in rows.flatten() {
                    cards.entry(card).or_default().insert(name, value);
                }
            }
        }
        drop(c);
        remove_copy(&tmp);
        let mut keys: Vec<_> = cards.keys().cloned().collect();
        keys.sort();
        for k in keys {
            let p = &cards[&k];
            let g = |n: &str| p.get(n).cloned().unwrap_or_default();
            let mut d: HashMap<&'static str, String> = HashMap::new();
            if let Some(v) = p.get("_vCard") {
                d = from_vcard(v);
            }
            for (tb, ours) in [
                ("FirstName", "firstName"),
                ("LastName", "lastName"),
                ("DisplayName", "displayName"),
                ("NickName", "nickname"),
                ("PrimaryEmail", "email"),
                ("SecondEmail", "email2"),
                ("WorkPhone", "phoneWork"),
                ("HomePhone", "phoneHome"),
                ("CellularNumber", "phoneMobile"),
                ("Company", "org"),
                ("JobTitle", "jobTitle"),
                ("Department", "department"),
                ("WebPage1", "website"),
                ("HomeAddress", "address"),
                ("HomeCity", "city"),
                ("HomeState", "region"),
                ("HomeZipCode", "postal"),
                ("HomeCountry", "country"),
                ("Notes", "notes"),
            ] {
                let v = g(tb);
                if !v.is_empty() {
                    d.entry(ours).or_insert(v);
                }
            }
            let email = d.get("email").cloned().unwrap_or_default();
            if email.is_empty() && d.get("displayName").map_or(true, |s| s.is_empty()) {
                continue;
            }
            let mut v = json!({ "firstName": "", "lastName": "", "displayName": "", "email": "", "favorite": false });
            for (k, val) in d {
                v[k] = json!(val);
            }
            out.push((book.to_string(), v));
        }
    }
    out
}

/// Events from Thunderbird's local calendars (calendar-data/local.sqlite).
pub fn read_events(profile: &Path) -> Vec<(String, serde_json::Value)> {
    let mut out = vec![];
    let Some((c, tmp)) = open_copy(&profile.join("calendar-data").join("local.sqlite")) else { return out };
    let props: HashMap<(String, String), String> = c
        .prepare("SELECT item_id, key, value FROM cal_properties")
        .and_then(|mut st| {
            let v = st
                .query_map([], |r| Ok(((r.get::<_, String>(0)?, r.get::<_, String>(1)?), r.get::<_, String>(2).unwrap_or_default())))?
                .flatten()
                .collect();
            Ok(v)
        })
        .unwrap_or_default();
    if let Ok(mut st) = c.prepare("SELECT cal_id, id, title, event_start, event_end, event_start_tz FROM cal_events") {
        if let Ok(rows) = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                r.get::<_, Option<String>>(5)?.unwrap_or_default(),
            ))
        }) {
            for (cal, id, title, start, end, tz) in rows.flatten() {
                let (start, end) = (start / 1000, end / 1000); // PRTime is microseconds
                let all_day = tz == "floating" && (end - start) % 86_400_000 == 0 && end > start;
                let prop = |k: &str| props.get(&(id.clone(), k.to_string())).cloned().unwrap_or_default();
                out.push((
                    cal,
                    json!({
                        "title": title, "location": prop("LOCATION"), "start": start, "end": end.max(start),
                        "allDay": all_day, "repeat": "none", "reminder": null, "description": prop("DESCRIPTION")
                    }),
                ));
            }
        }
    }
    drop(c);
    remove_copy(&tmp);
    out
}

/// Thunderbird's "Local Folders": mbox files, with subfolders in "<name>.sbd".
pub fn local_folders(profile: &Path) -> Vec<(String, PathBuf)> {
    let root = profile.join("Mail").join("Local Folders");
    let mut out = vec![];
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            if p.is_file() && !name.contains('.') && std::fs::metadata(&p).map(|m| m.len() > 0).unwrap_or(false) {
                out.push((format!("{prefix}{name}"), p.clone()));
            } else if p.is_dir() && name.ends_with(".sbd") {
                walk(&p, &format!("{prefix}{}/", name.trim_end_matches(".sbd")), out);
            }
        }
    }
    walk(&root, "", &mut out);
    out
}

/// Splits an mbox file into messages ("From " lines start each one; ">From " is unescaped).
pub fn split_mbox(data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = vec![];
    let mut cur: Vec<u8> = vec![];
    let mut started = false;
    for line in data.split_inclusive(|b| *b == b'\n') {
        if line.starts_with(b"From ") && (cur.is_empty() || cur.ends_with(b"\n\n") || cur.ends_with(b"\r\n\r\n") || !started) {
            if started && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            started = true;
            continue;
        }
        if !started {
            started = true; // a file without "From " separators: one message
        }
        if line.starts_with(b">From ") {
            cur.extend_from_slice(&line[1..]);
        } else {
            cur.extend_from_slice(line);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn count_mbox(p: &Path) -> usize {
    std::fs::read(p).map(|d| split_mbox(&d).len()).unwrap_or(0)
}

pub fn scan(conn: &Connection, profile: Option<&Path>) -> R<TbScan> {
    let all = find_profiles();
    let Some(p) = profile.map(PathBuf::from).or_else(|| all.first().cloned()) else {
        return Err("Thunderbird isn't installed for this Windows user, or it has no profile yet.".into());
    };
    scan_profile(conn, &p, all.iter().map(|x| x.display().to_string()).collect())
}

pub fn scan_profile(conn: &Connection, p: &Path, profiles: Vec<String>) -> R<TbScan> {
    let prefs = read_prefs(p);
    let mut accounts = accounts_from_prefs(&prefs);
    for a in accounts.iter_mut() {
        a.exists = conn
            .query_row("SELECT COUNT(*) FROM accounts WHERE lower(email)=lower(?1)", [&a.email], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
            > 0;
    }
    Ok(TbScan {
        profile: p.display().to_string(),
        profiles,
        accounts,
        contacts: read_contacts(p).len(),
        events: read_events(p).len(),
        local_folders: local_folders(p).into_iter().map(|(n, f)| { let c = count_mbox(&f); (n, c) }).filter(|(_, c)| *c > 0).collect(),
    })
}

pub struct Parts {
    pub accounts: bool,
    pub contacts: bool,
    pub calendar: bool,
    pub local_folders: bool,
}

pub fn import(conn: &Connection, profile: &Path, parts: &Parts) -> R<TbImported> {
    let mut res = TbImported::default();
    if parts.accounts {
        for a in accounts_from_prefs(&read_prefs(profile)) {
            let known: i64 = conn
                .query_row("SELECT COUNT(*) FROM accounts WHERE lower(email)=lower(?1)", [&a.email], |r| r.get(0))
                .map_err(err)?;
            if known > 0 || a.email.is_empty() {
                continue;
            }
            let order: i64 = conn
                .query_row("SELECT COALESCE(MAX(sort_order),0)+1 FROM accounts WHERE kind<>'local'", [], |r| r.get(0))
                .map_err(err)?;
            conn.execute(
                "INSERT INTO accounts(name,email,full_name,kind,in_host,in_port,in_security,out_host,out_port,out_security,username,out_username,password,auth,oauth_provider,check_on_start,check_every,leave_on_server,junk_enabled,junk_move,junk_mark_read,sort_order,created)
                 VALUES(?1,?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'',?12,?13,1,10,1,1,1,0,?14,?15)",
                params![a.email, a.full_name, a.kind, a.in_host, a.in_port, a.in_security, a.out_host, a.out_port, a.out_security, a.username, a.out_username, a.auth, a.oauth_provider, order, db::now_ms()],
            )
            .map_err(err)?;
            let id = conn.last_insert_rowid();
            for role in ["inbox", "drafts", "sent", "archive", "junk", "trash"] {
                db::ensure_role_folder(conn, id, role)?;
            }
            db::save_record(conn, &Record { id: 0, kind: "identity".into(), parent_id: id, data: json!({
                "name": a.full_name, "email": a.email, "replyTo": "", "organization": "", "signature": "", "signatureHtml": false, "isDefault": true, "composeHtml": true
            })})?;
            res.accounts += 1;
        }
        if res.accounts > 0 {
            res.notes.push("Accounts were added without passwords: Gmail and Outlook need one click on \"Sign in...\" in Account Settings; for others, enter the password there.".into());
        }
    }
    if parts.contacts {
        let books = db::records(conn, "book")?;
        let book_id = |kind: &str| books.iter().find(|b| b.data["kind"] == kind).map(|b| b.id).or_else(|| books.first().map(|b| b.id)).unwrap_or(0);
        let existing: Vec<String> = db::records(conn, "contact")?
            .iter()
            .filter_map(|c| c.data["email"].as_str().map(|e| e.to_lowercase()))
            .filter(|e| !e.is_empty())
            .collect();
        let mut seen: std::collections::HashSet<String> = existing.into_iter().collect();
        for (book, data) in read_contacts(profile) {
            let email = data["email"].as_str().unwrap_or("").to_lowercase();
            if !email.is_empty() && !seen.insert(email) {
                continue;
            }
            db::save_record(conn, &Record { id: 0, kind: "contact".into(), parent_id: book_id(&book), data })?;
            res.contacts += 1;
        }
    }
    if parts.calendar {
        let mut cal_for: HashMap<String, i64> = HashMap::new();
        let prefs = read_prefs(profile);
        for (cal, data) in read_events(profile) {
            let id = match cal_for.get(&cal) {
                Some(id) => *id,
                None => {
                    let name = prefs
                        .iter()
                        .find(|(k, v)| k.starts_with("calendar.registry.") && k.ends_with(".name") && **v != "" && prefs.get(&k.replace(".name", ".uri")).map_or(false, |u| u.contains(&cal)))
                        .map(|(_, v)| v.clone())
                        .unwrap_or_else(|| "Thunderbird calendar".into());
                    let id = db::save_record(conn, &Record { id: 0, kind: "calendar".into(), parent_id: 0, data: json!({ "name": format!("{name} (Thunderbird)"), "color": "#7b3fc4", "visible": true }) })?;
                    cal_for.insert(cal.clone(), id);
                    id
                }
            };
            db::save_record(conn, &Record { id: 0, kind: "event".into(), parent_id: id, data })?;
            res.events += 1;
        }
    }
    if parts.local_folders {
        let local: i64 = conn.query_row("SELECT id FROM accounts WHERE kind='local' ORDER BY id LIMIT 1", [], |r| r.get(0)).map_err(err)?;
        let parent = db::create_folder(conn, local, None, "Thunderbird", "", "")?;
        let mut made: HashMap<String, i64> = HashMap::new();
        for (name, file) in local_folders(profile) {
            let data = std::fs::read(&file).map_err(err)?;
            let msgs = split_mbox(&data);
            if msgs.is_empty() {
                continue;
            }
            // nested folders keep their place: "Projects/2026" goes inside "Projects"
            let mut pid = parent;
            let mut path = String::new();
            for part in name.split('/') {
                path = if path.is_empty() { part.to_string() } else { format!("{path}/{part}") };
                pid = match made.get(&path) {
                    Some(id) => *id,
                    None => {
                        let id = db::create_folder(conn, local, Some(pid), part, "", "")?;
                        res.folders += 1;
                        made.insert(path.clone(), id);
                        id
                    }
                };
            }
            let tx = conn.unchecked_transaction().map_err(err)?;
            for raw in msgs {
                if let Some(nm) = net::parse_raw(&raw, pid, local) {
                    db::insert_message(&tx, &nm)?;
                    res.messages += 1;
                }
            }
            tx.commit().map_err(err)?;
        }
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small but realistic Thunderbird profile, written by hand.
    fn fake_profile() -> PathBuf {
        let base = std::env::temp_dir().join(format!("tb-test-{}", rand::random::<u32>()));
        let p = base.join("Profiles").join("abcd.default-release");
        std::fs::create_dir_all(p.join("Mail/Local Folders/Projects.sbd")).unwrap();
        std::fs::create_dir_all(p.join("calendar-data")).unwrap();
        std::fs::write(
            base.join("profiles.ini"),
            "[Profile0]\nName=default-release\nIsRelative=1\nPath=Profiles/abcd.default-release\n\n[Install123]\nDefault=Profiles/abcd.default-release\nLocked=1\n",
        )
        .unwrap();
        std::fs::write(
            p.join("prefs.js"),
            r#"// Mozilla User Preferences
user_pref("mail.accountmanager.accounts", "account1,account2,account3");
user_pref("mail.account.account1.identities", "id1");
user_pref("mail.account.account1.server", "server1");
user_pref("mail.account.account2.server", "server2");
user_pref("mail.account.account3.identities", "id3");
user_pref("mail.account.account3.server", "server3");
user_pref("mail.identity.id1.fullName", "Ibrahim Test");
user_pref("mail.identity.id1.useremail", "ibrahim.test@gmail.com");
user_pref("mail.identity.id1.smtpServer", "smtp1");
user_pref("mail.identity.id3.fullName", "Work Me");
user_pref("mail.identity.id3.useremail", "me@work.example");
user_pref("mail.identity.id3.smtpServer", "smtp3");
user_pref("mail.server.server1.authMethod", 10);
user_pref("mail.server.server1.hostname", "imap.gmail.com");
user_pref("mail.server.server1.port", 993);
user_pref("mail.server.server1.socketType", 3);
user_pref("mail.server.server1.type", "imap");
user_pref("mail.server.server1.userName", "ibrahim.test@gmail.com");
user_pref("mail.server.server2.hostname", "Local Folders");
user_pref("mail.server.server2.type", "none");
user_pref("mail.server.server3.hostname", "mail.work.example");
user_pref("mail.server.server3.port", 995);
user_pref("mail.server.server3.socketType", 3);
user_pref("mail.server.server3.type", "pop3");
user_pref("mail.server.server3.userName", "me");
user_pref("mail.smtpserver.smtp1.hostname", "smtp.gmail.com");
user_pref("mail.smtpserver.smtp1.port", 465);
user_pref("mail.smtpserver.smtp1.try_ssl", 3);
user_pref("mail.smtpserver.smtp3.hostname", "smtp.work.example");
user_pref("mail.smtpserver.smtp3.port", 587);
user_pref("mail.smtpserver.smtp3.try_ssl", 2);
user_pref("mail.smtpserver.smtp3.username", "me");
user_pref("calendar.registry.cal1.name", "Home");
user_pref("calendar.registry.cal1.uri", "moz-storage-calendar://cal1");
"#,
        )
        .unwrap();
        let ab = Connection::open(p.join("abook.sqlite")).unwrap();
        ab.execute_batch(
            "CREATE TABLE properties (card TEXT, name TEXT, value TEXT);
             INSERT INTO properties VALUES ('c1','FirstName','Amina'),('c1','LastName','Haddad'),('c1','DisplayName','Amina Haddad'),('c1','PrimaryEmail','amina@example.org'),('c1','CellularNumber','+41 79 000 00 00');
             INSERT INTO properties VALUES ('c2','_vCard','BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Youssef Alaoui\r\nN:Alaoui;Youssef;;;\r\nEMAIL;PREF=1:youssef@example.org\r\nORG:Uni Bern\r\nEND:VCARD\r\n');",
        )
        .unwrap();
        drop(ab);
        let hist = Connection::open(p.join("history.sqlite")).unwrap();
        hist.execute_batch(
            "CREATE TABLE properties (card TEXT, name TEXT, value TEXT);
             INSERT INTO properties VALUES ('h1','PrimaryEmail','amina@example.org'),('h2','PrimaryEmail','shop@example.com'),('h2','DisplayName','Shop');",
        )
        .unwrap();
        drop(hist);
        let cal = Connection::open(p.join("calendar-data/local.sqlite")).unwrap();
        cal.execute_batch(
            "CREATE TABLE cal_events (cal_id TEXT, id TEXT, title TEXT, event_start INTEGER, event_end INTEGER, event_start_tz TEXT);
             CREATE TABLE cal_properties (item_id TEXT, key TEXT, value TEXT);
             INSERT INTO cal_events VALUES ('cal1','e1','PhD start',1798761600000000,1798848000000000,'floating');
             INSERT INTO cal_events VALUES ('cal1','e2','Meet Prof. Arenz',1798794000000000,1798797600000000,'Europe/Zurich');
             INSERT INTO cal_properties VALUES ('e2','LOCATION','Freiestrasse 3, Bern');",
        )
        .unwrap();
        drop(cal);
        std::fs::write(
            p.join("Mail/Local Folders/Saved"),
            "From - Mon Jan 01 00:00:00 2024\r\nFrom: a@example.org\r\nSubject: First saved\r\nMessage-ID: <s1@x>\r\n\r\nHello\r\n>From the archive\r\n\r\nFrom - Tue Jan 02 00:00:00 2024\r\nFrom: b@example.org\r\nSubject: Second saved\r\nMessage-ID: <s2@x>\r\n\r\nBye\r\n",
        )
        .unwrap();
        std::fs::write(p.join("Mail/Local Folders/Saved.msf"), "index").unwrap();
        std::fs::write(p.join("Mail/Local Folders/Projects"), "").unwrap();
        std::fs::write(
            p.join("Mail/Local Folders/Projects.sbd/2026"),
            "From - Wed Jan 03 00:00:00 2024\r\nFrom: c@example.org\r\nSubject: Nested one\r\n\r\nx\r\n",
        )
        .unwrap();
        std::fs::write(p.join("Mail/Local Folders/Trash"), "").unwrap();
        base
    }

    fn tamurt_db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        db::ensure_defaults(&c).unwrap();
        c.execute("INSERT INTO accounts(name,kind,sort_order,created) VALUES('On This Computer','local',1000,0)", []).unwrap();
        c
    }

    #[test]
    fn finds_the_profile_thunderbird_uses() {
        let base = fake_profile();
        let ps = profiles_in(&base);
        assert_eq!(ps.len(), 1);
        assert!(ps[0].ends_with("abcd.default-release"));
    }

    #[test]
    fn reads_accounts_contacts_events_and_local_folders() {
        let base = fake_profile();
        let p = profiles_in(&base).remove(0);
        let c = tamurt_db();
        let scan = scan_profile(&c, &p, vec![]).unwrap();
        assert_eq!(scan.accounts.len(), 2, "IMAP and POP accounts, not Local Folders");
        let g = &scan.accounts[0];
        assert_eq!((g.email.as_str(), g.auth.as_str(), g.oauth_provider.as_str(), g.in_port), ("ibrahim.test@gmail.com", "oauth2", "google", 993));
        let w = &scan.accounts[1];
        assert_eq!((w.kind.as_str(), w.in_security.as_str(), w.out_security.as_str(), w.out_port), ("pop3", "ssl", "starttls", 587));
        assert_eq!(scan.contacts, 4, "two cards, two collected addresses");
        assert_eq!(scan.events, 2);
        assert_eq!(scan.local_folders, vec![("Projects/2026".to_string(), 1), ("Saved".to_string(), 2)]);

        let profile_files_before: Vec<(PathBuf, u64)> = walk_sizes(&p);
        let r = import(&c, &p, &Parts { accounts: true, contacts: true, calendar: true, local_folders: true }).unwrap();
        assert_eq!((r.accounts, r.events, r.messages), (2, 2, 3));
        assert_eq!(r.contacts, 3, "amina is in both books: imported once");
        let saved: String = c.query_row("SELECT body_text FROM messages WHERE subject='First saved'", [], |r| r.get(0)).unwrap();
        assert!(saved.contains("From the archive"), "mbox escape undone: {saved:?}");
        let nested_parent: String = c
            .query_row(
                "SELECT p.name FROM messages m JOIN folders f ON f.id=m.folder_id JOIN folders p ON p.id=f.parent_id WHERE m.subject='Nested one'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(nested_parent, "Projects");
        let youssef = db::records(&c, "contact").unwrap().into_iter().find(|x| x.data["email"] == "youssef@example.org").unwrap();
        assert_eq!(youssef.data["org"], "Uni Bern");
        let ev = db::records(&c, "event").unwrap();
        let start = ev.iter().find(|e| e.data["title"] == "PhD start").unwrap();
        assert_eq!(start.data["allDay"], true);
        let meet = ev.iter().find(|e| e.data["title"] == "Meet Prof. Arenz").unwrap();
        assert_eq!(meet.data["location"], "Freiestrasse 3, Bern");
        assert_eq!(walk_sizes(&p), profile_files_before, "Thunderbird's files are untouched");

        // a second import adds nothing twice
        let again = import(&c, &p, &Parts { accounts: true, contacts: true, calendar: false, local_folders: false }).unwrap();
        assert_eq!((again.accounts, again.contacts), (0, 0));
    }

    fn walk_sizes(p: &Path) -> Vec<(PathBuf, u64)> {
        let mut v = vec![];
        fn rec(d: &Path, v: &mut Vec<(PathBuf, u64)>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    rec(&p, v);
                } else {
                    v.push((p.clone(), std::fs::metadata(&p).unwrap().len()));
                }
            }
        }
        rec(p, &mut v);
        v.sort();
        v
    }

    #[test]
    fn mbox_splitting() {
        let m = split_mbox(b"From a\nSubject: 1\n\nbody\nFrom here on, text\n\nFrom b\nSubject: 2\n\nx\n");
        assert_eq!(m.len(), 2, "a 'From ' inside a paragraph does not split");
        assert!(String::from_utf8_lossy(&m[0]).contains("From here on"));
    }
}
