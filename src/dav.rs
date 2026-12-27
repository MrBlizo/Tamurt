//! Calendars, tasks and contacts on CalDAV and CardDAV servers (iCloud, Nextcloud, Fastmail,
//! mailbox.org, GMX, a company's own server...), kept the same in Tamurt and on the server.
//!
//! Such an account is a row in `accounts` with kind "dav": in_host is the calendar address,
//! out_host the contacts address. Each calendar and address book on the server gets one in
//! Tamurt. A sync sends Tamurt's changes first, then asks the server what each file's version
//! (etag) is and fetches only the files that changed. When both sides changed the same event,
//! Tamurt's fields go into the server's newer file, so nothing else in it is lost.

use crate::db::{self, Account, Record};
use crate::{ical, vcard};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::time::Duration;

type R<T> = Result<T, String>;

/// web calendars are looked at again after four hours
pub const WEB_AGE: i64 = 4 * 3_600_000;

const CAL: &str = "urn:ietf:params:xml:ns:caldav";
const CARD: &str = "urn:ietf:params:xml:ns:carddav";

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ---------------------------------------------------------------- addresses

/// (scheme, host with port, path) of an address.
fn split(url: &str) -> Option<(&str, &str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let at = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(at);
    (!host.is_empty()).then_some((scheme, host, if path.is_empty() { "/" } else { path }))
}

fn host_of(url: &str) -> String {
    split(url).map(|(_, h, _)| h.rsplit('@').next().unwrap_or(h).split(':').next().unwrap_or("").to_ascii_lowercase()).unwrap_or_default()
}

/// The full address of something the server named, seen from the page that named it.
pub fn join(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.contains("://") {
        return href.into();
    }
    let Some((scheme, host, path)) = split(base) else { return href.into() };
    if let Some(rest) = href.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    if href.starts_with('/') {
        return format!("{scheme}://{host}{href}");
    }
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    format!("{scheme}://{host}{dir}{href}")
}

/// What the person typed, as an address: https unless they said otherwise.
pub fn clean_address(s: &str) -> R<String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(String::new());
    }
    let s = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let (scheme, host, _) = split(&s).ok_or_else(|| format!("\"{s}\" is not a server address. Type it like https://cloud.example.com."))?;
    let local = matches!(host_of(&s).as_str(), "localhost" | "127.0.0.1" | "[::1]");
    match scheme.to_ascii_lowercase().as_str() {
        "https" => {}
        "http" if local => {}
        "http" => return Err("That address starts with http://, which would send your password unprotected. Use https://.".into()),
        _ => return Err(format!("Tamurt can't use addresses that start with {scheme}://. Use https://.")),
    }
    if host.contains('@') || host.contains(char::is_whitespace) {
        return Err("Type only the server's address here; the user name and password have their own boxes.".into());
    }
    Ok(s)
}

/// Whether the password may go to `to` when the account belongs to `home`: the same server, or
/// one of the same provider (iCloud sends each person to p01-caldav.icloud.com and the like).
fn trusted(home: &str, to: &str) -> bool {
    let (a, b) = (host_of(home), host_of(to));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return to.starts_with("https://") || home.starts_with("http://");
    }
    let end = |h: &str| {
        let l: Vec<&str> = h.split('.').collect();
        // co.uk, com.au: the owner's part is one longer
        let n = if l.len() >= 3 && l[l.len() - 1].len() == 2 && l[l.len() - 2].len() <= 3 { 3 } else { 2 };
        l[l.len().saturating_sub(n)..].join(".")
    };
    to.starts_with("https://") && a.parse::<std::net::IpAddr>().is_err() && a.contains('.') && end(&a) == end(&b)
}

// ---------------------------------------------------------------- talking to the server

struct Answer {
    code: u16,
    etag: String,
    location: String,
    /// where the answer came from after any redirects
    url: String,
    body: String,
}

fn agent() -> R<ureq::Agent> {
    let tls = native_tls::TlsConnector::new().map_err(err)?;
    Ok(ureq::AgentBuilder::new()
        .tls_connector(std::sync::Arc::new(tls))
        .redirects(0)
        .timeout_connect(Duration::from_secs(20))
        .timeout(Duration::from_secs(90))
        .user_agent(concat!("Tamurt/", env!("CARGO_PKG_VERSION")))
        .build())
}

/// For addresses without a password: redirects are simply followed.
fn agent_following() -> R<ureq::Agent> {
    let tls = native_tls::TlsConnector::new().map_err(err)?;
    Ok(ureq::AgentBuilder::new().tls_connector(std::sync::Arc::new(tls)).timeout_connect(Duration::from_secs(20)).timeout(Duration::from_secs(60)).user_agent(concat!("Tamurt/", env!("CARGO_PKG_VERSION"))).build())
}

/// One request. Redirects are followed here, because the password may only follow to a server
/// of the same provider, and because a PROPFIND must stay a PROPFIND.
fn ask(acc: &Account, method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>) -> R<Answer> {
    use base64::Engine;
    let agent = agent()?;
    let home = if acc.in_host.is_empty() { &acc.out_host } else { &acc.in_host };
    let homes = [home.as_str(), acc.out_host.as_str()];
    let mut url = url.to_string();
    for _ in 0..6 {
        if !homes.iter().any(|h| trusted(h, &url)) {
            return Err(format!("The server sent Tamurt on to {}, which isn't part of the address you gave. Tamurt stopped there and kept your password.", host_of(&url)));
        }
        let login = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", acc.username, acc.password));
        let mut r = agent.request(method, &url).set("Authorization", &format!("Basic {login}"));
        for (k, v) in headers {
            r = r.set(k, v);
        }
        let res = match body {
            Some(b) => r.send_string(b),
            None => r.call(),
        };
        let res = match res {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(e) => return Err(format!("Couldn't reach {}: {e}", host_of(&url))),
        };
        let code = res.status();
        let location = res.header("Location").unwrap_or("").to_string();
        if matches!(code, 301 | 302 | 303 | 307 | 308) && !location.is_empty() {
            url = join(&url, &location);
            continue;
        }
        let etag = res.header("ETag").unwrap_or("").to_string();
        let mut text = vec![];
        res.into_reader().take(80_000_000).read_to_end(&mut text).map_err(err)?;
        return Ok(Answer { code, etag, location: if location.is_empty() { String::new() } else { join(&url, &location) }, url, body: String::from_utf8_lossy(&text).into_owned() });
    }
    Err("The server kept sending Tamurt from one address to the next. Check the address.".into())
}

fn explain(a: &Answer) -> String {
    match a.code {
        401 => "The server didn't accept the user name or password. Some providers (iCloud, Fastmail, GMX, WEB.DE with two-step sign-in) want an app password, which you make in your account settings there.".into(),
        403 => "The server doesn't allow that for your account.".into(),
        404 | 405 | 501 => "There is no calendar or contacts service at that address. Check it, or ask your provider for the CalDAV address.".into(),
        507 => "Your storage on the server is full.".into(),
        c => format!("The server answered with error {c}."),
    }
}

/// One thing in a server's list: its address and its properties as XML text.
#[derive(Debug, Default, Clone)]
struct Item {
    href: String,
    status: u16,
    name: String,
    color: String,
    ctag: String,
    etag: String,
    data: String,
    calendar: bool,
    book: bool,
    events: bool,
    tasks: bool,
    writable: bool,
    principal: String,
    cal_home: String,
    card_home: String,
}

/// Reads a multistatus answer.
fn items(a: &Answer) -> R<Vec<Item>> {
    let opt = roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: 4_000_000, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(&a.body, opt).map_err(|_| "The server's answer could not be read. Is this a CalDAV address?".to_string())?;
    let mut out = vec![];
    for r in doc.descendants().filter(|n| n.has_tag_name(("DAV:", "response"))) {
        let text = |n: roxmltree::Node| n.text().unwrap_or("").trim().to_string();
        let mut it = Item { status: 200, events: true, tasks: true, writable: true, ..Default::default() };
        if let Some(h) = r.children().find(|n| n.has_tag_name(("DAV:", "href"))) {
            it.href = join(&a.url, &text(h));
        }
        let code = |n: roxmltree::Node| n.text().and_then(|t| t.split_whitespace().nth(1)?.parse::<u16>().ok()).unwrap_or(200);
        if let Some(s) = r.children().find(|n| n.has_tag_name(("DAV:", "status"))) {
            it.status = code(s);
        }
        for ps in r.children().filter(|n| n.has_tag_name(("DAV:", "propstat"))) {
            if ps.children().find(|n| n.has_tag_name(("DAV:", "status"))).map(code).unwrap_or(200) >= 300 {
                continue;
            }
            let first = |n: roxmltree::Node| n.descendants().find(|x| x.has_tag_name(("DAV:", "href"))).map(|h| join(&a.url, h.text().unwrap_or("").trim())).unwrap_or_default();
            for p in ps.children().filter(|n| n.has_tag_name(("DAV:", "prop"))).flat_map(|n| n.children()).filter(|n| n.is_element()) {
                match p.tag_name().name() {
                    "displayname" => it.name = text(p),
                    "calendar-color" => it.color = text(p).chars().take(7).collect(),
                    "getctag" => it.ctag = text(p),
                    "getetag" => it.etag = text(p),
                    "calendar-data" | "address-data" => it.data = p.text().unwrap_or("").to_string(),
                    "resourcetype" => {
                        it.calendar = p.children().any(|n| n.has_tag_name((CAL, "calendar")));
                        it.book = p.children().any(|n| n.has_tag_name((CARD, "addressbook")));
                    }
                    "supported-calendar-component-set" => {
                        let has = |k: &str| p.children().any(|n| n.attribute("name").is_some_and(|v| v.eq_ignore_ascii_case(k)));
                        (it.events, it.tasks) = (has("VEVENT"), has("VTODO"));
                    }
                    "current-user-privilege-set" => {
                        let names: HashSet<&str> = p.descendants().map(|n| n.tag_name().name()).collect();
                        it.writable = ["write", "all", "write-content", "bind"].iter().any(|k| names.contains(k));
                    }
                    "current-user-principal" => it.principal = first(p),
                    "calendar-home-set" => it.cal_home = first(p),
                    "addressbook-home-set" => it.card_home = first(p),
                    _ => {}
                }
            }
        }
        out.push(it);
    }
    Ok(out)
}

const WHO: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="urn:ietf:params:xml:ns:carddav"><d:prop><d:current-user-principal/><c:calendar-home-set/><a:addressbook-home-set/><d:resourcetype/><d:displayname/></d:prop></d:propfind>"#;
const LIST: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:i="http://apple.com/ns/ical/" xmlns:s="http://calendarserver.org/ns/"><d:prop><d:resourcetype/><d:displayname/><i:calendar-color/><s:getctag/><c:supported-calendar-component-set/><d:current-user-privilege-set/></d:prop></d:propfind>"#;
const ETAGS: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:getetag/><d:resourcetype/></d:prop></d:propfind>"#;
const XML: (&str, &str) = ("Content-Type", "application/xml; charset=utf-8");

fn propfind(acc: &Account, url: &str, depth: &str, body: &str) -> R<Vec<Item>> {
    let a = ask(acc, "PROPFIND", url, &[("Depth", depth), XML], Some(body))?;
    if a.code >= 300 {
        return Err(explain(&a));
    }
    items(&a)
}

/// Where the person's calendars (or address books) are, found the way RFC 6764 describes:
/// the address itself, then /.well-known/, then the person's own page on the server.
fn home(acc: &Account, address: &str, cards: bool) -> R<String> {
    let pick = |i: &Item| if cards { i.card_home.clone() } else { i.cal_home.clone() };
    let mut starts = vec![address.to_string()];
    if let Some((s, h, _)) = split(address) {
        starts.push(format!("{s}://{h}/.well-known/{}", if cards { "carddav" } else { "caldav" }));
        starts.push(format!("{s}://{h}/"));
    }
    let mut why = String::new();
    let mut seen = HashSet::new();
    for start in starts {
        if !seen.insert(start.clone()) {
            continue;
        }
        let list = match propfind(acc, &start, "0", WHO) {
            Ok(l) => l,
            Err(e) => {
                let refused = e.contains("user name or password");
                if why.is_empty() || refused {
                    why = e;
                }
                if refused {
                    break;
                }
                continue;
            }
        };
        for i in &list {
            if (cards && i.book) || (!cards && i.calendar) {
                return Ok(i.href.clone()); // the address of one calendar was given
            }
            if !pick(i).is_empty() {
                return Ok(pick(i));
            }
            if !i.principal.is_empty() {
                if let Some(h) = propfind(acc, &i.principal, "0", WHO)?.iter().map(pick).find(|h| !h.is_empty()) {
                    return Ok(h);
                }
            }
        }
    }
    Err(if why.is_empty() { "The server didn't say where your calendars are. Type the full CalDAV address from your provider.".into() } else { why })
}

fn collections(acc: &Account, cards: bool) -> R<Vec<Item>> {
    let address = if cards { &acc.out_host } else { &acc.in_host };
    if address.is_empty() {
        return Ok(vec![]);
    }
    let h = home(acc, address, cards)?;
    let mut list = propfind(acc, &h, "1", LIST)?;
    list.retain(|i| if cards { i.book } else { i.calendar && (i.events || i.tasks) });
    Ok(list)
}

// ---------------------------------------------------------------- one calendar or address book

fn enc_xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn path_of(url: &str) -> String {
    split(url).map(|(_, _, p)| p.to_string()).unwrap_or_default()
}

/// Two spellings of one address (percent signs, host) count as the same file.
fn key(url: &str) -> String {
    let p = path_of(url);
    let b = p.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Each file's version in a collection.
fn versions(acc: &Account, url: &str) -> R<Vec<(String, String)>> {
    let own = key(url);
    Ok(propfind(acc, url, "1", ETAGS)?
        .into_iter()
        .filter(|i| !i.etag.is_empty() && !i.calendar && !i.book && key(&i.href).trim_end_matches('/') != own.trim_end_matches('/') && !i.href.ends_with('/'))
        .map(|i| (i.href, i.etag))
        .collect())
}

/// The files themselves, forty at a time.
fn fetch(acc: &Account, url: &str, hrefs: &[String], cards: bool) -> R<Vec<(String, String, String)>> {
    let (ns, name, data) = if cards { (CARD, "addressbook-multiget", "address-data") } else { (CAL, "calendar-multiget", "calendar-data") };
    let mut out = vec![];
    for part in hrefs.chunks(40) {
        let list: String = part.iter().map(|h| format!("<d:href>{}</d:href>", enc_xml(&path_of(h)))).collect();
        let body = format!(r#"<?xml version="1.0" encoding="utf-8"?><x:{name} xmlns:d="DAV:" xmlns:x="{ns}"><d:prop><d:getetag/><x:{data}/></d:prop>{list}</x:{name}>"#);
        let a = ask(acc, "REPORT", url, &[("Depth", "1"), XML], Some(&body))?;
        if a.code >= 300 {
            return Err(explain(&a));
        }
        let got = items(&a)?;
        out.extend(got.into_iter().filter(|i| i.status < 300 && !i.data.is_empty()).map(|i| (i.href, i.etag, i.data)));
    }
    Ok(out)
}

fn new_uid() -> String {
    let b: [u8; 16] = rand::random();
    let h = hex::encode(b);
    format!("{}-{}-4{}-a{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..32])
}

fn is_dirty(r: &Record) -> bool {
    r.data["dirty"].as_bool() == Some(true)
}

fn s<'a>(d: &'a Value, k: &str) -> &'a str {
    d[k].as_str().unwrap_or("")
}

/// The changed days of a repeating event.
pub fn days_of(all: &[Record], master: i64) -> Vec<(i64, Value)> {
    all.iter().filter(|r| r.data["partOf"].as_i64() == Some(master)).filter_map(|r| Some((r.data["origStart"].as_i64()?, r.data.clone()))).collect()
}

/// Both sides changed the same item: `mine` keeps what was changed here since `old`, the file both
/// started from, and takes everything else from the server's `new` one.
fn merge_untouched(mine: &mut Value, old: &str, new: &str, cards: bool) {
    let read = |f: &str| -> Option<Value> {
        if cards {
            return vcard::read(f).map(|x| x.1);
        }
        let e = ical::entries(f);
        e.iter().find(|e| e.orig.is_none()).or(e.first()).map(|e| e.data.clone())
    };
    let (Some(old), Some(new)) = (read(old), read(new)) else { return };
    for (k, v) in new.as_object().into_iter().flatten() {
        if mine[k] == old[k] {
            mine[k] = v.clone();
        }
    }
}

/// Sends one changed record.
fn send(conn: &Connection, acc: &Account, url: &str, rec: &Record, all: &[Record]) -> R<()> {
    let cards = rec.kind == "contact";
    let uid = if s(&rec.data, "uid").is_empty() { new_uid() } else { s(&rec.data, "uid").to_string() };
    let (mut href, mut etag, mut base) = (s(&rec.data, "remoteId").to_string(), s(&rec.data, "etag").to_string(), s(&rec.data, "file").to_string());
    let days = days_of(all, rec.id);
    let mut mine = rec.data.clone();
    for round in 0..2 {
        let file = if cards {
            vcard::build(&uid, &mine, &base)
        } else if let Some(at) = rec.data["onlyDay"].as_i64() {
            ical::build(&uid, false, &Value::Null, &[(at, mine.clone())], &base)
        } else {
            ical::build(&uid, rec.kind == "task", &mine, &days, &base)
        };
        let fresh = href.is_empty();
        let to = if fresh { format!("{}/{uid}.{}", url.trim_end_matches('/'), if cards { "vcf" } else { "ics" }) } else { href.clone() };
        let kind = if cards { "text/vcard; charset=utf-8" } else { "text/calendar; charset=utf-8" };
        let mut h = vec![("Content-Type", kind)];
        if fresh {
            h.push(("If-None-Match", "*"));
        } else if !etag.is_empty() {
            h.push(("If-Match", etag.as_str()));
        }
        let a = ask(acc, "PUT", &to, &h, Some(&file))?;
        match a.code {
            200..=299 => {
                let at = if a.location.is_empty() { a.url.clone() } else { a.location.clone() };
                // a server that changes what it stores gives no version: the next look fetches it
                let mut d = mine.clone();
                d["remoteId"] = json!(at);
                d["uid"] = json!(uid);
                d["etag"] = json!(a.etag);
                d["file"] = json!(file);
                d.as_object_mut().map(|o| o.remove("dirty"));
                db::save_record(conn, &Record { data: d, ..rec.clone() })?;
                return Ok(());
            }
            // changed on the server meanwhile: put Tamurt's change into the newer file
            412 | 409 if round == 0 && !fresh => {
                match fetch(acc, url, std::slice::from_ref(&href), cards)?.into_iter().next() {
                    Some((h, e, f)) => {
                        // what wasn't touched here takes the server's newer value
                        merge_untouched(&mut mine, &base, &f, cards);
                        (href, etag, base) = (h, e, f);
                    }
                    // deleted there, changed here: the change wins and the event comes back
                    None => (href, etag, base) = (String::new(), String::new(), String::new()),
                }
            }
            404 | 410 if round == 0 && !fresh => (href, etag, base) = (String::new(), String::new(), String::new()),
            _ => return Err(explain(&a)),
        }
    }
    Err("The same item keeps changing on the server. Tamurt will try again.".into())
}

/// What a sync changed in Tamurt.
#[derive(Debug, Default, PartialEq)]
pub struct Changed {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

/// Puts one file from the server into Tamurt. `have` is the record that stands for it now.
fn store(conn: &Connection, parent: i64, have: Option<&Record>, all: &[Record], href: &str, etag: &str, file: &str, cards: bool) -> R<bool> {
    let keep = |d: &mut Value, new: &Value| {
        for (k, v) in new.as_object().into_iter().flatten() {
            d[k] = v.clone();
        }
    };
    let mark = |d: &mut Value, uid: &str| {
        d["remoteId"] = json!(href);
        d["etag"] = json!(etag);
        d["file"] = json!(file);
        d["uid"] = json!(uid);
    };
    if cards {
        let Some((uid, data)) = vcard::read(file) else { return Ok(false) };
        let mut d = have.map(|r| r.data.clone()).unwrap_or(json!({ "favorite": false }));
        keep(&mut d, &data);
        mark(&mut d, &uid);
        db::save_record(conn, &Record { id: have.map_or(0, |r| r.id), kind: "contact".into(), parent_id: parent, data: d })?;
        return Ok(true);
    }
    let entries = ical::entries(file);
    let Some(first) = entries.iter().find(|e| e.orig.is_none()).or(entries.first()) else { return Ok(false) };
    let mut d = have.map(|r| r.data.clone()).unwrap_or(json!({}));
    keep(&mut d, &first.data);
    mark(&mut d, &first.uid);
    // the invitation was for one day of someone else's repeating event
    if let Some(at) = first.orig {
        d["onlyDay"] = json!(at);
    }
    let id = db::save_record(conn, &Record { id: have.map_or(0, |r| r.id), kind: if first.task { "task" } else { "event" }.into(), parent_id: parent, data: d })?;
    // its changed days: the server's list replaces Tamurt's
    let mut old: HashMap<i64, i64> = all.iter().filter(|r| r.data["partOf"].as_i64() == Some(id)).filter_map(|r| Some((r.data["origStart"].as_i64()?, r.id))).collect();
    if first.orig.is_none() {
        for e in entries.iter().filter(|e| e.uid == first.uid) {
            let Some(at) = e.orig else { continue };
            let mut d = e.data.clone();
            d["partOf"] = json!(id);
            d["origStart"] = json!(at);
            db::save_record(conn, &Record { id: old.remove(&at).unwrap_or(0), kind: "event".into(), parent_id: parent, data: d })?;
        }
    }
    for gone in old.values() {
        conn.execute("DELETE FROM records WHERE id=?1", [gone]).map_err(err)?;
    }
    Ok(true)
}

fn drop_record(conn: &Connection, id: i64) -> R<()> {
    conn.execute("DELETE FROM records WHERE id=?1 OR (kind='event' AND json_extract(data,'$.partOf')=?1)", [id]).map_err(err)?;
    Ok(())
}

/// Syncs one calendar or address book `home` (a record of Tamurt's) with its collection.
fn sync_one(conn: &Connection, acc: &Account, home: &Record, ctag: &str, problems: &mut Vec<String>) -> R<Changed> {
    let url = s(&home.data["sync"], "href").to_string();
    let cards = home.kind == "book";
    let kinds: &[&str] = if cards { &["contact"] } else { &["event", "task"] };
    let load = || -> R<Vec<Record>> {
        let mut v = vec![];
        for k in kinds {
            v.extend(db::records(conn, k)?.into_iter().filter(|r| r.parent_id == home.id));
        }
        Ok(v)
    };
    let mut sent = 0;
    for del in db::records(conn, "caldel")?.into_iter().filter(|r| s(&r.data, "home") == url) {
        let a = ask(acc, "DELETE", s(&del.data, "remoteId"), &[], None)?;
        if a.code < 300 || matches!(a.code, 404 | 410) {
            conn.execute("DELETE FROM records WHERE id=?1", [del.id]).map_err(err)?;
            sent += 1;
        } else {
            problems.push(format!("Not deleted on the server: {}", explain(&a)));
        }
    }
    let all = load()?;
    for rec in all.iter().filter(|r| is_dirty(r) && r.data["partOf"].is_null()) {
        match send(conn, acc, &url, rec, &all) {
            Ok(()) => sent += 1,
            Err(e) => {
                let name = Some(s(&rec.data, "title")).filter(|t| !t.is_empty()).unwrap_or(s(&rec.data, "displayName"));
                problems.push(format!("\"{name}\": {e}"));
            }
        }
    }
    let mut out = Changed::default();
    // nothing sent, and the server says nothing changed: done with one small question
    if sent == 0 && !ctag.is_empty() && s(&home.data["sync"], "ctag") == ctag {
        return Ok(out);
    }
    let there = versions(acc, &url)?;
    let all = load()?;
    let here: HashMap<String, &Record> = all.iter().filter(|r| !s(&r.data, "remoteId").is_empty()).map(|r| (key(s(&r.data, "remoteId")), r)).collect();
    let waiting = |r: &Record| is_dirty(r) || all.iter().any(|x| x.data["partOf"].as_i64() == Some(r.id) && is_dirty(x));
    let want: Vec<String> = there
        .iter()
        .filter(|(h, e)| here.get(&key(h)).is_none_or(|r| s(&r.data, "etag") != e && !waiting(r)))
        .map(|(h, _)| h.clone())
        .collect();
    let tx = conn.unchecked_transaction().map_err(err)?;
    for (href, etag, file) in fetch(acc, &url, &want, cards)? {
        let have = here.get(&key(&href)).copied();
        if store(conn, home.id, have, &all, &href, &etag, &file, cards)? {
            if have.is_some() { out.changed += 1 } else { out.added += 1 }
        }
    }
    let left: HashSet<String> = there.iter().map(|(h, _)| key(h)).collect();
    for (k, r) in &here {
        if !left.contains(k) && !waiting(r) {
            drop_record(conn, r.id)?;
            out.removed += 1;
        }
    }
    let mut h = home.clone();
    // what was refused is tried again next time, so the collection doesn't count as settled
    h.data["sync"]["ctag"] = json!(if problems.is_empty() { ctag } else { "" });
    db::save_record(conn, &h)?;
    tx.commit().map_err(err)?;
    Ok(out)
}

// ---------------------------------------------------------------- the account

const COLORS: [&str; 7] = ["#0e9f9a", "#2f6fd6", "#8a4fd1", "#c2410c", "#2e9e4f", "#b4237a", "#5b6b7f"];

fn local_homes(conn: &Connection, acc: i64) -> R<Vec<Record>> {
    let mut v = db::records(conn, "calendar")?;
    v.extend(db::records(conn, "book")?);
    v.retain(|r| r.data["sync"]["accountId"].as_i64() == Some(acc));
    Ok(v)
}

/// Brings the account's calendars and address books up to date.
pub fn sync(conn: &Connection, acc: &Account) -> R<(Changed, Vec<String>)> {
    let mut total = Changed::default();
    let mut problems = vec![];
    for cards in [false, true] {
        let list = match collections(acc, cards) {
            Ok(l) => l,
            // no contacts service at a calendar server is no reason to stop
            Err(e) if cards && !acc.in_host.is_empty() => {
                if !e.contains("There is no calendar") && !e.contains("didn't say where") {
                    problems.push(format!("Contacts: {e}"));
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        let have = local_homes(conn, acc.id)?;
        for (n, c) in list.iter().enumerate() {
            let found = have.iter().find(|r| (r.kind == "book") == cards && key(s(&r.data["sync"], "href")).trim_end_matches('/') == key(&c.href).trim_end_matches('/'));
            let home = match found {
                Some(r) => r.clone(),
                None => {
                    let name = if c.name.is_empty() { acc.name.clone() } else { c.name.clone() };
                    let sync = json!({ "accountId": acc.id, "href": c.href, "ctag": "", "provider": "dav", "events": c.events, "tasks": c.tasks });
                    let rec = if cards {
                        Record { id: 0, kind: "book".into(), parent_id: 0, data: json!({ "name": name, "kind": "personal", "sync": sync, "readOnly": !c.writable }) }
                    } else {
                        let color = if c.color.len() == 7 { c.color.clone() } else { COLORS[n % COLORS.len()].into() };
                        Record { id: 0, kind: "calendar".into(), parent_id: 0, data: json!({ "name": name, "color": color, "visible": true, "readOnly": !c.writable, "sync": sync }) }
                    };
                    let id = db::save_record(conn, &rec)?;
                    Record { id, ..rec }
                }
            };
            match sync_one(conn, acc, &home, &c.ctag, &mut problems) {
                Ok(x) => {
                    total.added += x.added;
                    total.changed += x.changed;
                    total.removed += x.removed;
                }
                Err(e) => problems.push(format!("{}: {e}", s(&home.data, "name"))),
            }
        }
        // a calendar deleted on the server goes here too (never when the list came back empty)
        if !list.is_empty() {
            for r in have.iter().filter(|r| (r.kind == "book") == cards) {
                if !list.iter().any(|c| key(&c.href).trim_end_matches('/') == key(s(&r.data["sync"], "href")).trim_end_matches('/')) {
                    drop_home(conn, r)?;
                }
            }
        }
    }
    Ok((total, problems))
}

fn drop_home(conn: &Connection, r: &Record) -> R<()> {
    conn.execute("DELETE FROM records WHERE parent_id=?1 AND kind IN ('event','task','contact','list')", [r.id]).map_err(err)?;
    conn.execute("DELETE FROM records WHERE id=?1", [r.id]).map_err(err)?;
    Ok(())
}

/// Adds an account after trying it; returns its id and what was found.
pub fn add(conn: &Connection, name: &str, calendars: &str, contacts: &str, username: &str, password: &str) -> R<(i64, String)> {
    let (cal, mut card) = (clean_address(calendars)?, clean_address(contacts)?);
    if cal.is_empty() && card.is_empty() {
        return Err("Type the address of the server.".into());
    }
    if username.trim().is_empty() || password.is_empty() {
        return Err("Type your user name and password for this server.".into());
    }
    let try_cards = card.is_empty();
    if try_cards {
        card = cal.clone(); // most servers have both at one address
    }
    let acc = Account { name: name.trim().into(), kind: "dav".into(), in_host: cal, out_host: card, username: username.trim().into(), password: password.into(), ..Default::default() };
    let cals = if acc.in_host.is_empty() { vec![] } else { collections(&acc, false)? };
    let books = match collections(&acc, true) {
        Ok(b) => b,
        Err(_) if try_cards => vec![],
        Err(e) => return Err(format!("Contacts: {e}")),
    };
    if cals.is_empty() && books.is_empty() {
        return Err("The sign-in works, but there is no calendar or address book in this account.".into());
    }
    let known = db::accounts(conn)?;
    if known.iter().any(|a| a.kind == "dav" && a.in_host == acc.in_host && a.username.eq_ignore_ascii_case(&acc.username)) {
        return Err("This account is already in Tamurt.".into());
    }
    let label = if acc.name.is_empty() { acc.username.clone() } else { acc.name.clone() };
    let email = if acc.username.contains('@') { acc.username.clone() } else { String::new() };
    conn.execute(
        "INSERT INTO accounts(name,email,kind,in_host,out_host,username,password,sort_order,created) VALUES(?1,?2,'dav',?3,?4,?5,?6,900,?7)",
        rusqlite::params![label, email, acc.in_host, acc.out_host, acc.username, crate::secrets::seal(password)?, db::now_ms()],
    )
    .map_err(err)?;
    let id = conn.last_insert_rowid();
    let acc = db::account(conn, id)?;
    let (done, problems) = match sync(conn, &acc) {
        Ok(x) => x,
        Err(e) => {
            remove(conn, id)?;
            return Err(e);
        }
    };
    let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut found = vec![];
    if !cals.is_empty() {
        found.push(count(cals.len(), "calendar", "calendars"));
    }
    if !books.is_empty() {
        found.push(count(books.len(), "address book", "address books"));
    }
    let mut msg = format!("{} synced ({} items).", found.join(" and "), done.added);
    if let Some(p) = problems.first() {
        msg.push_str(&format!(" {p}"));
    }
    Ok((id, msg))
}

/// Whether the server lets this account in.
pub fn check(acc: &Account) -> R<()> {
    collections(acc, acc.in_host.is_empty()).map(|_| ())
}

/// Takes the account and its copies out of Tamurt; the server keeps everything.
pub fn remove(conn: &Connection, id: i64) -> R<()> {
    for h in local_homes(conn, id)? {
        drop_home(conn, &h)?;
    }
    conn.execute("DELETE FROM records WHERE kind='caldel' AND json_extract(data,'$.accountId')=?1", [id]).map_err(err)?;
    conn.execute("DELETE FROM accounts WHERE id=?1 AND kind='dav'", [id]).map_err(err)?;
    Ok(())
}

// ---------------------------------------------------------------- web calendars

/// Subscribes to a calendar on the web (holidays, a sports club, a shared calendar's link).
pub fn subscribe(conn: &Connection, address: &str, name: &str) -> R<(i64, usize)> {
    let a = address.trim();
    let a = a.strip_prefix("webcal://").or_else(|| a.strip_prefix("webcals://")).unwrap_or(a);
    let url = clean_address(a)?;
    if url.is_empty() {
        return Err("Paste the address of the calendar.".into());
    }
    if db::records(conn, "calendar")?.iter().any(|r| s(&r.data["sync"], "url") == url) {
        return Err("You already have this calendar.".into());
    }
    let rec = Record { id: 0, kind: "calendar".into(), parent_id: 0, data: json!({ "name": name.trim(), "color": "#8a4fd1", "visible": true, "readOnly": true, "sync": { "url": url, "provider": "web" } }) };
    // an address that doesn't work leaves nothing behind
    let got = download(&rec)?.ok_or("The calendar's server sent nothing. Try again later.")?;
    keep(conn, rec, got)
}

/// Fetches a web calendar: (its version, the file), or None when it hasn't changed.
fn download(cal: &Record) -> R<Option<(String, String)>> {
    let mut r = agent_following()?.get(s(&cal.data["sync"], "url")).set("Accept", "text/calendar, */*");
    if !s(&cal.data["sync"], "etag").is_empty() {
        r = r.set("If-None-Match", s(&cal.data["sync"], "etag"));
    }
    let res = match r.call() {
        Ok(r) => r,
        Err(ureq::Error::Status(401 | 403, _)) => return Err("That calendar is private. Ask its owner for the link meant for sharing.".into()),
        Err(ureq::Error::Status(404 | 410, _)) => return Err("There is no calendar at that address any more.".into()),
        Err(ureq::Error::Status(c, _)) => return Err(format!("The calendar's server answered with error {c}.")),
        Err(e) => return Err(format!("Couldn't reach the calendar: {e}")),
    };
    if res.status() == 304 {
        return Ok(None);
    }
    let etag = res.header("ETag").unwrap_or("").to_string();
    let mut bytes = vec![];
    res.into_reader().take(30_000_000).read_to_end(&mut bytes).map_err(err)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if !text.contains("BEGIN:VCALENDAR") {
        return Err("That address is a web page, not a calendar. Look there for a link that says iCal, ICS or Subscribe.".into());
    }
    Ok(Some((etag, text)))
}

/// Puts a fetched web calendar into Tamurt; returns its record and how many events it has.
fn keep(conn: &Connection, mut cal: Record, (etag, text): (String, String)) -> R<(i64, usize)> {
    cal.data["sync"]["last"] = json!(db::now_ms());
    cal.data["sync"]["etag"] = json!(etag);
    if s(&cal.data, "name").is_empty() {
        let own = ical::parse(&text).kids.first().map(|k| k.text("X-WR-CALNAME")).filter(|n| !n.is_empty());
        cal.data["name"] = json!(own.unwrap_or_else(|| host_of(s(&cal.data["sync"], "url"))));
    }
    let tx = conn.unchecked_transaction().map_err(err)?;
    let id = db::save_record(conn, &cal)?;
    let n = replace_events(conn, id, &text)?;
    tx.commit().map_err(err)?;
    Ok((id, n))
}

/// Brings a web calendar up to date.
pub fn refresh(conn: &Connection, cal: &Record) -> R<()> {
    match download(cal)? {
        Some(got) => {
            keep(conn, cal.clone(), got)?;
        }
        None => {
            let mut c = cal.clone();
            c.data["sync"]["last"] = json!(db::now_ms());
            db::save_record(conn, &c)?;
        }
    }
    Ok(())
}

/// The whole calendar at once: events that stayed the same keep their record.
fn replace_events(conn: &Connection, cal: i64, text: &str) -> R<usize> {
    let entries = ical::entries(text);
    let old: Vec<Record> = db::records(conn, "event")?.into_iter().filter(|r| r.parent_id == cal).collect();
    let mut by_uid: HashMap<(String, i64), &Record> = old.iter().map(|r| ((s(&r.data, "uid").to_string(), r.data["origStart"].as_i64().unwrap_or(0)), r)).collect();
    let mut masters: HashMap<&str, i64> = HashMap::new();
    let mut n = 0;
    for days in [false, true] {
        for e in entries.iter().filter(|e| !e.task && e.orig.is_some() == days) {
            let mut d = e.data.clone();
            d["uid"] = json!(e.uid);
            // reminders of someone else's calendar would ring for everyone who subscribes
            d["reminder"] = Value::Null;
            if let Some(at) = e.orig {
                d["origStart"] = json!(at);
                if let Some(m) = masters.get(e.uid.as_str()) {
                    d["partOf"] = json!(m);
                }
            }
            let have = by_uid.remove(&(e.uid.clone(), e.orig.unwrap_or(0)));
            let id = match have {
                Some(r) if r.data == d => r.id,
                _ => db::save_record(conn, &Record { id: have.map_or(0, |r| r.id), kind: "event".into(), parent_id: cal, data: d })?,
            };
            if !days {
                masters.insert(&e.uid, id);
            }
            n += 1;
        }
    }
    for r in by_uid.values() {
        conn.execute("DELETE FROM records WHERE id=?1", [r.id]).map_err(err)?;
    }
    Ok(n)
}

/// Web calendars whose copy is older than `age` ms; returns how many changed and the problems.
pub fn refresh_due(conn: &Connection, age: i64) -> (usize, Vec<String>) {
    let mut problems = vec![];
    let mut n = 0;
    for c in db::records(conn, "calendar").unwrap_or_default().into_iter().filter(|c| !s(&c.data["sync"], "url").is_empty()) {
        if db::now_ms() - c.data["sync"]["last"].as_i64().unwrap_or(0) < age {
            continue;
        }
        match refresh(conn, &c) {
            Ok(_) => n += 1,
            Err(e) => problems.push(format!("{}: {e}", s(&c.data, "name"))),
        }
    }
    (n, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(join("https://a.example/x/y", "/z/"), "https://a.example/z/");
        assert_eq!(join("https://a.example/x/y", "z.ics"), "https://a.example/x/z.ics");
        assert_eq!(join("https://a.example", "https://b.example/q"), "https://b.example/q");
        assert_eq!(clean_address(" cloud.example.com ").unwrap(), "https://cloud.example.com");
        assert!(clean_address("http://cloud.example.com").unwrap_err().contains("unprotected"));
        assert!(clean_address("http://localhost:5232").is_ok() && clean_address("ftp://x").is_err() && clean_address("https://me:pw@x.example").is_err());
        assert_eq!(key("https://a.example/me%40x/1.ics"), key("https://b.example/me@x/1.ics"));
    }

    #[test]
    fn the_password_stays_with_the_provider() {
        let home = "https://caldav.icloud.com/";
        assert!(trusted(home, "https://p42-caldav.icloud.com:443/123/"));
        assert!(!trusted(home, "https://icloud.com.evil.example/") && !trusted(home, "http://caldav.icloud.com/"));
        assert!(!trusted("https://dav.shop.co.uk/", "https://evil.co.uk/") && trusted("https://dav.shop.co.uk/", "https://cal.shop.co.uk/"));
        assert!(!trusted("https://10.0.0.5/", "https://9.0.0.5/") && trusted("http://localhost:5232/", "http://localhost:5232/me/"));
    }

    #[test]
    fn lists_are_read() {
        let body = r#"<?xml version="1.0"?><multistatus xmlns="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:A="http://apple.com/ns/ical/" xmlns:S="http://calendarserver.org/ns/">
          <response><href>/me/home/</href><propstat><prop><resourcetype><collection/></resourcetype></prop><status>HTTP/1.1 200 OK</status></propstat></response>
          <response><href>/me/work/</href><propstat><prop><resourcetype><collection/><C:calendar/></resourcetype><displayname>Work &amp; more</displayname><A:calendar-color>#FF2968FF</A:calendar-color><S:getctag>7</S:getctag>
            <C:supported-calendar-component-set><C:comp name="VEVENT"/></C:supported-calendar-component-set><current-user-privilege-set><privilege><read/></privilege></current-user-privilege-set></prop><status>HTTP/1.1 200 OK</status></propstat>
            <propstat><prop><getetag/></prop><status>HTTP/1.1 404 Not Found</status></propstat></response></multistatus>"#;
        let l = items(&Answer { code: 207, etag: String::new(), location: String::new(), url: "https://a.example/me/".into(), body: body.into() }).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!((l[1].href.as_str(), l[1].name.as_str(), l[1].color.as_str(), l[1].ctag.as_str()), ("https://a.example/me/work/", "Work & more", "#FF2968", "7"));
        assert!(l[1].calendar && l[1].events && !l[1].tasks && !l[1].writable && !l[0].calendar);
        assert!(items(&Answer { code: 200, etag: String::new(), location: String::new(), url: String::new(), body: "<html>".into() }).is_err());
    }

    #[test]
    fn a_web_calendar_keeps_its_records() {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        let ics = |t: &str| format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nSUMMARY:{t}\nDTSTART:20261224T100000Z\nRRULE:FREQ=DAILY\nBEGIN:VALARM\nTRIGGER:-PT10M\nEND:VALARM\nEND:VEVENT\nBEGIN:VEVENT\nUID:a\nRECURRENCE-ID:20261225T100000Z\nSUMMARY:Late\nDTSTART:20261225T120000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:b\nSUMMARY:Other\nDTSTART:20261226T100000Z\nEND:VEVENT\nEND:VCALENDAR");
        assert_eq!(replace_events(&c, 9, &ics("One")).unwrap(), 3);
        let before = db::records(&c, "event").unwrap();
        let master = before.iter().find(|r| r.data["title"] == "One").unwrap();
        assert!(master.data["reminder"].is_null(), "no alarms from someone else's calendar");
        assert_eq!(before.iter().find(|r| r.data["title"] == "Late").unwrap().data["partOf"], json!(master.id));
        replace_events(&c, 9, &ics("Two").replace("UID:b", "UID:c")).unwrap();
        let after = db::records(&c, "event").unwrap();
        assert_eq!(after.len(), 3);
        assert_eq!(after.iter().find(|r| r.data["title"] == "Two").unwrap().id, master.id, "the same event keeps its record");
    }

    // ------------------------------------------------ against a real server
    // tests/radicale/start.sh /tmp/tamurt-radicale 15232
    // TAMURT_TEST_DAV=http://127.0.0.1:15232 cargo test --lib dav

    fn device(server: &str) -> (Connection, i64) {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        let (id, msg) = add(&c, "Home server", server, "", "sara", "test-only").unwrap();
        assert!(msg.starts_with("1 calendar and 1 address book synced"), "{msg}");
        (c, id)
    }

    fn go(c: &Connection, id: i64) -> Changed {
        let (x, problems) = sync(c, &db::account(c, id).unwrap()).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        x
    }

    fn find(c: &Connection, kind: &str, title: &str) -> Option<Record> {
        db::records(c, kind).unwrap().into_iter().find(|r| r.data["title"] == title || r.data["displayName"] == title)
    }

    fn save(c: &Connection, mut r: Record) -> i64 {
        r.data["dirty"] = json!(true);
        db::save_record(c, &r).unwrap()
    }

    #[test]
    fn two_devices_and_a_real_server() {
        let Ok(server) = std::env::var("TAMURT_TEST_DAV") else { return };
        let e = add(&{ let c = Connection::open_in_memory().unwrap(); db::migrate(&c).unwrap(); c }, "", &server, "", "sara", "wrong").unwrap_err();
        assert!(e.contains("user name or password"), "{e}");
        let ((pc, a), (phone, b)) = (device(&server), device(&server));
        let cal = |c: &Connection| db::records(c, "calendar").unwrap().into_iter().find(|r| r.data["name"] == "Work").unwrap().id;
        let book = |c: &Connection| db::records(c, "book").unwrap().into_iter().find(|r| r.data["name"] == "People").unwrap().id;
        assert_eq!(db::records(&pc, "calendar").unwrap()[0].data["color"], "#2f6fd6");
        // a repeating event with one day moved and one taken out, made on the PC
        let day = 86_400_000;
        let start = (db::now_ms() / day) * day + 9 * 3_600_000;
        let id = save(&pc, Record { id: 0, kind: "event".into(), parent_id: cal(&pc), data: json!({ "title": "Lab; meeting", "location": "Room 5", "description": "a\nb", "start": start, "end": start + 3_600_000, "allDay": false,
            "repeat": "custom", "rrule": "FREQ=DAILY;INTERVAL=2", "repeatUntil": null, "reminder": 15, "status": "confirmed", "skip": [] }) });
        crate::series::change(&pc, id, start + 2 * day, "one", Some(&json!({ "title": "Moved", "location": "", "description": "", "start": start + 2 * day + 7_200_000, "end": start + 2 * day + 9_000_000, "allDay": false, "reminder": null, "status": "confirmed" })), None).unwrap();
        crate::series::change(&pc, id, start + 4 * day, "one", None, None).unwrap();
        save(&pc, Record { id: 0, kind: "contact".into(), parent_id: book(&pc), data: json!({ "displayName": "Ana Lopes", "firstName": "Ana", "lastName": "Lopes", "email": "ana@x.example", "phoneMobile": "+41 79" }) });
        let parent = save(&pc, Record { id: 0, kind: "task".into(), parent_id: cal(&pc), data: json!({ "title": "Paper", "description": "", "due": null, "start": null, "priority": 1, "percent": 0, "completed": false, "uid": "paper-1", "parentUid": "" }) });
        assert!(parent > 0);
        save(&pc, Record { id: 0, kind: "task".into(), parent_id: cal(&pc), data: json!({ "title": "Figures", "description": "", "due": null, "start": null, "priority": 5, "percent": 0, "completed": false, "parentUid": "paper-1" }) });
        go(&pc, a);
        assert!(!db::records(&pc, "event").unwrap().iter().any(is_dirty), "everything was sent");
        assert_eq!(go(&pc, a), Changed::default(), "a second sync has nothing to do");
        // ...is on the phone
        assert_eq!(go(&phone, b).added, 4);
        let m = find(&phone, "event", "Lab; meeting").unwrap();
        assert_eq!((m.data["rrule"].as_str(), m.data["skip"].clone(), m.data["description"].as_str(), m.data["reminder"].as_i64()), (Some("FREQ=DAILY;INTERVAL=2"), json!([start + 4 * day]), Some("a\nb"), Some(15)));
        let k = find(&phone, "event", "Moved").unwrap();
        assert_eq!((k.data["partOf"].as_i64(), k.data["origStart"].as_i64(), k.data["start"].as_i64()), (Some(m.id), Some(start + 2 * day), Some(start + 2 * day + 7_200_000)));
        assert_eq!(find(&phone, "contact", "Ana Lopes").unwrap().data["phoneMobile"], "+41 79");
        assert_eq!(find(&phone, "task", "Figures").unwrap().data["parentUid"], "paper-1");
        // both sides change the same event: the phone's title and the PC's place both survive
        let mut p = m.clone();
        p.data["title"] = json!("Lab meeting (new)");
        save(&phone, p);
        go(&phone, b);
        let mut q = find(&pc, "event", "Lab; meeting").unwrap();
        q.data["location"] = json!("Room 9");
        save(&pc, q);
        go(&pc, a);
        go(&phone, b);
        go(&pc, a);
        let on = |c: &Connection| db::records(c, "event").unwrap().into_iter().find(|r| r.data["repeat"] == "custom").unwrap().data;
        for c in [&phone, &pc] {
            assert_eq!((on(c)["location"].as_str(), on(c)["title"].as_str()), (Some("Room 9"), Some("Lab meeting (new)")), "each side's own change survives");
        }
        // the moved day goes back to normal on the phone
        let k = find(&phone, "event", "Moved").unwrap();
        crate::calsync::note_deleting(&phone, k.id);
        phone.execute("DELETE FROM records WHERE id=?1", [k.id]).unwrap();
        go(&phone, b);
        go(&pc, a);
        assert!(find(&pc, "event", "Moved").is_none());
        // changed on one, deleted on the other: the change wins
        let t = find(&pc, "task", "Paper").unwrap();
        crate::calsync::note_deleting(&pc, t.id);
        pc.execute("DELETE FROM records WHERE id=?1", [t.id]).unwrap();
        go(&pc, a);
        let mut t = find(&phone, "task", "Paper").unwrap();
        t.data["percent"] = json!(50);
        save(&phone, t);
        go(&phone, b);
        go(&pc, a);
        assert_eq!(find(&pc, "task", "Paper").unwrap().data["percent"], 50);
        // a contact deleted on the PC leaves the phone too
        let ct = find(&pc, "contact", "Ana Lopes").unwrap();
        assert_eq!(crate::calsync::note_deleting(&pc, ct.id), Some(a));
        pc.execute("DELETE FROM records WHERE id=?1", [ct.id]).unwrap();
        go(&pc, a);
        assert_eq!(go(&phone, b).removed, 1);
        // taking the account out of Tamurt leaves the server alone
        remove(&pc, a).unwrap();
        assert!(db::records(&pc, "event").unwrap().is_empty() && db::records(&pc, "calendar").unwrap().is_empty());
        go(&phone, b);
        assert!(find(&phone, "task", "Paper").is_some());
        for r in db::records(&phone, "event").unwrap().into_iter().chain(db::records(&phone, "task").unwrap()).filter(|r| r.data["partOf"].is_null()) {
            crate::calsync::note_deleting(&phone, r.id);
            phone.execute("DELETE FROM records WHERE id=?1", [r.id]).unwrap();
        }
        go(&phone, b);
    }
}
