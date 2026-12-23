//! Automatic replies ("out of office"). The mail provider sends them, so they also go out
//! while every device is off:
//!
//! - Outlook: the mailbox's own setting, through Microsoft Graph, with a separate sign-in that
//!   only covers mailbox settings.
//! - Servers with Sieve (Dovecot and others: mailbox.org, Posteo, many universities and web
//!   hosts): a "vacation" rule. The server keeps its rules in one script, which can already hold
//!   the person's own rules. Tamurt puts its part between two marked lines and touches nothing else.

use crate::db::{self, Account};
use crate::net;
use chrono::{Local, NaiveDate, TimeZone, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};

type R<T> = Result<T, String>;

const GRAPH: &str = "https://graph.microsoft.com/v1.0/me/mailboxSettings";
pub const MS_SCOPE: &str = "offline_access https://graph.microsoft.com/MailboxSettings.ReadWrite";
const BEGIN: &str = "# Tamurt automatic reply: begin (changed in Tamurt)";
const END: &str = "# Tamurt automatic reply: end";
const NAME: &str = "tamurt";

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoReply {
    pub on: bool,
    /// first and last day (ms, local midnight); None: from now, until it is turned off
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub subject: String,
    pub text: String,
    /// the same person gets it at most once in this many days (Sieve)
    pub days: i64,
    /// only to people in the address book (Outlook)
    pub contacts_only: bool,
}

/// How this account's provider can do it: "outlook", "sieve", "gmail" (only on Gmail's own page) or "".
pub fn way(acc: &Account) -> &'static str {
    if acc.oauth_provider == "microsoft" {
        "outlook"
    } else if acc.oauth_provider == "google" || acc.in_host.contains("gmail") {
        "gmail"
    } else if acc.kind == "imap" && !net::is_bridge(acc) {
        "sieve"
    } else {
        ""
    }
}

// ---------------------------------------------------------------- Outlook

fn token(c: &Connection, acc: &Account) -> R<Option<String>> {
    let sealed: String = c.query_row("SELECT auto_refresh FROM accounts WHERE id=?1", [acc.id], |r| r.get(0)).map_err(err)?;
    let refresh = crate::secrets::open(&sealed);
    if refresh.is_empty() {
        return Ok(None);
    }
    let (access, new, _) = net::refresh_for_scope(c, "microsoft", &refresh, MS_SCOPE)?;
    if !new.is_empty() && new != refresh {
        keep_token(c, acc.id, &new)?;
    }
    Ok(Some(access))
}

fn keep_token(c: &Connection, id: i64, refresh: &str) -> R<()> {
    c.execute("UPDATE accounts SET auto_refresh=?2 WHERE id=?1", params![id, crate::secrets::seal(refresh)?]).map_err(err)?;
    Ok(())
}

fn html_of(text: &str) -> String {
    text.trim().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>")
}

fn day_time(ms: i64) -> String {
    Utc.timestamp_millis_opt(ms).single().unwrap_or_default().format("%Y-%m-%dT%H:%M:%S").to_string()
}

pub fn graph_body(a: &AutoReply) -> Value {
    let mut s = json!({
        "status": if !a.on { "disabled" } else if a.from.is_some() || a.to.is_some() { "scheduled" } else { "alwaysEnabled" },
        "externalAudience": if a.contacts_only { "contactsOnly" } else { "all" },
        "internalReplyMessage": html_of(&a.text), "externalReplyMessage": html_of(&a.text),
    });
    if s["status"] == "scheduled" {
        let from = a.from.unwrap_or_else(db::now_ms);
        // the last day counts in full
        let to = a.to.map(|t| t + 86_400_000).unwrap_or(from + 366 * 86_400_000);
        s["scheduledStartDateTime"] = json!({ "dateTime": day_time(from), "timeZone": "UTC" });
        s["scheduledEndDateTime"] = json!({ "dateTime": day_time(to), "timeZone": "UTC" });
    }
    json!({ "automaticRepliesSetting": s })
}

pub fn from_graph(v: &Value) -> AutoReply {
    let s = &v["automaticRepliesSetting"];
    let time = |k: &str| {
        let t = s[k]["dateTime"].as_str()?;
        chrono::NaiveDateTime::parse_from_str(t.get(..19)?, "%Y-%m-%dT%H:%M:%S").ok().map(|t| t.and_utc().timestamp_millis())
    };
    let status = s["status"].as_str().unwrap_or("disabled").to_ascii_lowercase();
    let scheduled = status == "scheduled";
    AutoReply {
        on: status != "disabled",
        from: scheduled.then(|| time("scheduledStartDateTime")).flatten(),
        to: scheduled.then(|| time("scheduledEndDateTime")).flatten().map(|t| t - 86_400_000),
        text: db::html_to_text(s["externalReplyMessage"].as_str().unwrap_or("")),
        contacts_only: s["externalAudience"].as_str().is_some_and(|a| a.eq_ignore_ascii_case("contactsOnly")),
        days: 1,
        ..Default::default()
    }
}

// ---------------------------------------------------------------- Sieve scripts

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace(['\r', '\n'], " "))
}

/// The rule itself, with the extensions it needs.
fn rule(a: &AutoReply, addresses: &[String]) -> (Vec<&'static str>, String) {
    let mut need = vec!["vacation"];
    let day = |ms: i64| Local.timestamp_millis_opt(ms).single().unwrap_or_default().format("%Y-%m-%d").to_string();
    let mut tests = vec![];
    if a.from.is_some() || a.to.is_some() {
        need.extend(["date", "relational"]);
        if let Some(f) = a.from {
            tests.push(format!("currentdate :value \"ge\" \"date\" \"{}\"", day(f)));
        }
        if let Some(t) = a.to {
            tests.push(format!("currentdate :value \"le\" \"date\" \"{}\"", day(t)));
        }
    }
    let mut v = format!("vacation :days {}", a.days.clamp(1, 30));
    if !a.subject.trim().is_empty() {
        v.push_str(&format!(" :subject {}", quoted(a.subject.trim())));
    }
    if !addresses.is_empty() {
        v.push_str(&format!(" :addresses [{}]", addresses.iter().map(|x| quoted(x)).collect::<Vec<_>>().join(", ")));
    }
    // lines that start with a dot are doubled inside a multi-line text
    let text = a.text.trim().replace("\r\n", "\n").lines().map(|l| if l.starts_with('.') { format!(".{l}") } else { l.to_string() }).collect::<Vec<_>>().join("\r\n");
    v.push_str(&format!(" text:\r\n{text}\r\n.\r\n;"));
    let body = match tests.len() {
        0 => v,
        1 => format!("if {} {{\r\n{v}\r\n}}", tests[0]),
        _ => format!("if allof ({}) {{\r\n{v}\r\n}}", tests.join(", ")),
    };
    (need, body)
}

/// The person's own script without Tamurt's part.
pub fn without(script: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for l in script.split_inclusive('\n') {
        let t = l.trim_end();
        if t == BEGIN {
            inside = true;
        }
        if !inside {
            out.push_str(l);
        }
        if t == END {
            inside = false;
        }
    }
    out
}

/// Where the script's rules start: after its `require` lines and the comments before them.
fn after_requires(script: &str) -> usize {
    let b = script.as_bytes();
    let (mut i, mut end) = (0, 0);
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b[i..].starts_with(b"#") {
            i = script[i..].find('\n').map_or(b.len(), |n| i + n + 1);
        } else if b[i..].starts_with(b"/*") {
            i = script[i..].find("*/").map_or(b.len(), |n| i + n + 2);
        } else if script.get(i..i + 7).is_some_and(|w| w.eq_ignore_ascii_case("require")) {
            let Some(n) = script[i..].find(';') else { return end };
            i += n + 1;
            end = i;
        } else {
            return end;
        }
    }
}

/// The script with Tamurt's part put in, right after what it requires, so none of the person's
/// own rules (a "stop", a "discard") can keep the reply from going out. None: nothing is left.
pub fn put_in(script: &str, a: &AutoReply, addresses: &[String]) -> Option<String> {
    let own = without(script);
    if !a.on {
        return (!own.trim().is_empty()).then_some(own);
    }
    let (need, body) = rule(a, addresses);
    let need = need.iter().map(|n| quoted(n)).collect::<Vec<_>>().join(", ");
    let at = after_requires(&own);
    // "require" may stand only above all rules: Tamurt's line goes to the very top
    Some(format!("{BEGIN}\r\nrequire [{need}];\r\n{END}\r\n{}\r\n{BEGIN}\r\n{body}\r\n{END}\r\n{}", own[..at].trim_end(), own[at..].trim_start_matches(['\r', '\n'])))
}

// ---------------------------------------------------------------- ManageSieve (RFC 5804)

trait Wire: Read + Write {}
impl<T: Read + Write> Wire for T {}

struct Sieve {
    s: BufReader<Box<dyn Wire>>,
    sieve: Vec<String>,
    starttls: bool,
    plain: bool,
}

/// One line of an answer, with texts that came as {length} blocks put in place.
impl Sieve {
    fn read_line(&mut self) -> R<String> {
        let mut out = vec![];
        loop {
            let mut l = vec![];
            let n = (&mut self.s).take(1_000_000).read_until(b'\n', &mut l).map_err(|e| format!("The server for rules stopped answering: {e}"))?;
            if n == 0 {
                return Err("The server for rules closed the connection.".into());
            }
            let t = String::from_utf8_lossy(&l).trim_end().to_string();
            let size = t.strip_suffix('}').and_then(|h| h.rsplit_once('{')).and_then(|(h, n)| Some((h.len(), n.trim_end_matches('+').parse::<usize>().ok()?)));
            match size.filter(|(_, n)| *n < 5_000_000) {
                Some((head, n)) => {
                    out.extend_from_slice(&t.as_bytes()[..head]);
                    let mut text = vec![0; n];
                    self.s.read_exact(&mut text).map_err(err)?;
                    out.extend(text);
                }
                None => {
                    out.extend(t.as_bytes());
                    return Ok(String::from_utf8_lossy(&out).into_owned());
                }
            }
        }
    }

    /// The lines before the final OK. NO and BYE are errors, with the server's reason.
    fn answer(&mut self) -> R<Vec<String>> {
        let mut out = vec![];
        loop {
            let l = self.read_line()?;
            let up = l.to_ascii_uppercase();
            if up == "OK" || up.starts_with("OK ") {
                return Ok(out);
            }
            if up == "NO" || up.starts_with("NO ") || up == "BYE" || up.starts_with("BYE ") {
                return Err(l[2..].trim().trim_matches('"').to_string());
            }
            out.push(l);
        }
    }

    fn say(&mut self, cmd: &str) -> R<Vec<String>> {
        let w = self.s.get_mut();
        w.write_all(cmd.as_bytes()).and_then(|_| w.write_all(b"\r\n")).and_then(|_| w.flush()).map_err(err)?;
        self.answer()
    }

    fn learn(&mut self, lines: &[String]) {
        for l in lines {
            let mut w = l.splitn(2, ' ').map(|x| x.trim().trim_matches('"'));
            let (k, v) = (w.next().unwrap_or("").to_ascii_uppercase(), w.next().unwrap_or(""));
            match k.as_str() {
                "SIEVE" => self.sieve = v.split_whitespace().map(|x| x.to_ascii_lowercase()).collect(),
                "STARTTLS" => self.starttls = true,
                "SASL" => self.plain = v.to_ascii_uppercase().split_whitespace().any(|m| m == "PLAIN"),
                _ => {}
            }
        }
    }

    /// The scripts' names, and the one in use.
    fn scripts(&mut self) -> R<(Vec<String>, Option<String>)> {
        let mut active = None;
        let mut names = vec![];
        for l in self.say("LISTSCRIPTS")? {
            let on = l.to_ascii_uppercase().ends_with(" ACTIVE");
            let n = if on { &l[..l.len() - 7] } else { l.as_str() };
            let n = n.trim();
            let n = n.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(n).replace("\\\"", "\"").replace("\\\\", "\\");
            if on {
                active = Some(n.clone());
            }
            names.push(n);
        }
        Ok((names, active))
    }

    fn get(&mut self, name: &str) -> R<String> {
        Ok(self.say(&format!("GETSCRIPT {}", quoted(name)))?.join("\n"))
    }

    fn put(&mut self, name: &str, script: &str) -> R<()> {
        self.say(&format!("PUTSCRIPT {} {{{}+}}\r\n{script}", quoted(name), script.len())).map(|_| ()).map_err(|e| format!("The server refused the automatic reply: {e}"))
    }
}

/// The usual port for rules; a test server can name another one.
fn port(c: &Connection) -> i64 {
    db::get_setting(c, "sieve.port").and_then(|v| v.as_i64()).unwrap_or(4190)
}

fn sieve(c: &Connection, acc: &Account) -> R<Sieve> {
    use base64::Engine;
    let p = port(c);
    let none = |_| format!("{} doesn't offer automatic replies to mail apps. Look for \"Out of office\" or \"Vacation\" in the settings on your provider's website.", acc.in_host);
    let stream = net::tcp(&acc.in_host, p).map_err(none)?;
    let raw = stream.try_clone().map_err(err)?;
    let mut s = Sieve { s: BufReader::new(Box::new(stream)), sieve: vec![], starttls: false, plain: false };
    let hello = s.answer().map_err(|e| none(e))?;
    s.learn(&hello);
    let local = net::this_computer(&acc.in_host);
    if s.starttls {
        s.say("STARTTLS")?;
        drop(s);
        let tls = net::secure(c, &acc.in_host, p, raw)?;
        s = Sieve { s: BufReader::new(Box::new(tls)), sieve: vec![], starttls: false, plain: false };
        let hello = s.answer()?;
        s.learn(&hello);
    } else if !local {
        return Err("The server's rules service has no secure connection, so Tamurt did not send your password.".into());
    }
    if !s.plain {
        return Err("The server's rules service wants a kind of sign-in that Tamurt doesn't have.".into());
    }
    let login = base64::engine::general_purpose::STANDARD.encode(format!("\0{}\0{}", acc.username, acc.password));
    s.say(&format!("AUTHENTICATE \"PLAIN\" \"{login}\"")).map_err(|e| format!("The server didn't accept your password for its rules: {e}"))?;
    Ok(s)
}

fn addresses(c: &Connection, acc: &Account) -> Vec<String> {
    let mut v: Vec<String> = db::records(c, "identity").unwrap_or_default().iter().filter(|r| r.parent_id == acc.id).filter_map(|r| r.data["email"].as_str().map(|e| e.trim().to_lowercase())).chain([acc.email.trim().to_lowercase()]).filter(|e| e.contains('@')).collect();
    v.sort();
    v.dedup();
    v
}

/// What is set now: the server knows whether it is on, Tamurt remembers the words and days.
pub fn read(c: &Connection, acc: &Account) -> R<AutoReply> {
    let kept: AutoReply = db::get_setting(c, &format!("autoreply.{}", acc.id)).and_then(|v| serde_json::from_value(v).ok()).unwrap_or(AutoReply { days: 7, ..Default::default() });
    match way(acc) {
        "outlook" => match token(c, acc)? {
            Some(t) => {
                let now = from_graph(&graph(&t, "GET", None)?);
                Ok(if now.text.is_empty() && !now.on { AutoReply { on: false, ..kept } } else { AutoReply { days: 1, ..now } })
            }
            None => Ok(AutoReply { on: false, ..kept }), // not signed in for this yet
        },
        "sieve" => {
            let mut s = sieve(c, acc)?;
            if !s.sieve.iter().any(|x| x == "vacation") {
                return Err("The server has rules but no automatic replies. Look in the settings on your provider's website.".into());
            }
            let on = match s.scripts()?.1 {
                Some(n) => s.get(&n)?.contains(BEGIN),
                None => false,
            };
            let _ = s.say("LOGOUT");
            Ok(AutoReply { on, ..kept })
        }
        _ => Err("This account's provider doesn't let mail apps set automatic replies.".into()),
    }
}

fn graph(token: &str, method: &str, body: Option<&Value>) -> R<Value> {
    crate::calsync::call("microsoft-mailbox", method, GRAPH, token, body).map_err(|e| e.replace("The calendar server", "Outlook").replace("the calendar", "Outlook").replace("The calendar", "Outlook"))
}

pub fn write(c: &Connection, acc: &Account, a: &AutoReply) -> R<()> {
    if a.on && a.text.trim().is_empty() {
        return Err("Write what the automatic reply should say.".into());
    }
    if let (Some(f), Some(t)) = (a.from, a.to) {
        if t < f {
            return Err("The last day is before the first one.".into());
        }
    }
    match way(acc) {
        "outlook" => {
            let t = match token(c, acc)? {
                Some(t) => t,
                None => {
                    let t = net::oauth_sign_in(c, "microsoft-autoreply", &acc.email)?;
                    if t.refresh.is_empty() {
                        return Err("The sign-in didn't last. Try again.".into());
                    }
                    keep_token(c, acc.id, &t.refresh)?;
                    t.access
                }
            };
            graph(&t, "PATCH", Some(&graph_body(a)))?;
        }
        "sieve" => {
            let mut s = sieve(c, acc)?;
            let (names, active) = s.scripts()?;
            let name = active.clone().unwrap_or_else(|| NAME.into());
            let old = if names.contains(&name) { s.get(&name)? } else { String::new() };
            // what the server doesn't know can't be used: dates need two extensions
            let missing: Vec<&str> = rule(a, &[]).0.into_iter().filter(|n| a.on && !s.sieve.iter().any(|x| x == n)).collect();
            if missing.contains(&"vacation") {
                return Err("The server has rules but no automatic replies. Look in the settings on your provider's website.".into());
            }
            if !missing.is_empty() {
                return Err("This server can't start and stop the reply by date. Leave the days empty and turn it on and off yourself.".into());
            }
            match put_in(&old, a, &addresses(c, acc)) {
                Some(script) => {
                    s.put(&name, &script)?;
                    s.say(&format!("SETACTIVE {}", quoted(&name)))?;
                }
                None if names.contains(&name) => {
                    // only Tamurt's part was in it
                    s.say("SETACTIVE \"\"")?;
                    s.say(&format!("DELETESCRIPT {}", quoted(&name)))?;
                }
                None => {}
            }
            let _ = s.say("LOGOUT");
        }
        _ => return Err("This account's provider doesn't let mail apps set automatic replies.".into()),
    }
    db::set_setting(c, &format!("autoreply.{}", acc.id), &serde_json::to_value(a).map_err(err)?)
}

/// Which accounts have a reply running today, for the reminder at the top of the window.
pub fn running(c: &Connection) -> Vec<i64> {
    let today = Local::now().date_naive();
    let day = |ms: i64| Local.timestamp_millis_opt(ms).single().map(|t| t.date_naive()).unwrap_or(NaiveDate::MIN);
    db::accounts(c)
        .unwrap_or_default()
        .into_iter()
        .filter(|a| {
            let r: Option<AutoReply> = db::get_setting(c, &format!("autoreply.{}", a.id)).and_then(|v| serde_json::from_value(v).ok());
            r.is_some_and(|r| r.on && r.from.is_none_or(|f| day(f) <= today) && r.to.is_none_or(|t| day(t) >= today))
        })
        .map(|a| a.id)
        .collect()
}

// ---------------------------------------------------------------- commands

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Now {
    way: &'static str,
    reply: AutoReply,
    error: String,
}

#[tauri::command]
pub async fn autoreply_read(state: tauri::State<'_, crate::commands::AppState>, account_id: i64) -> R<Now> {
    let path = state.db_path.clone();
    crate::send::blocking(move || {
        let c = db::open(&path)?;
        let acc = db::account(&c, account_id)?;
        let way = way(&acc);
        if !matches!(way, "outlook" | "sieve") {
            return Ok(Now { way, reply: AutoReply::default(), error: String::new() });
        }
        Ok(match read(&c, &acc) {
            Ok(reply) => Now { way, reply, error: String::new() },
            Err(error) => Now { way, reply: AutoReply::default(), error },
        })
    })
    .await
}

#[tauri::command]
pub async fn autoreply_write(state: tauri::State<'_, crate::commands::AppState>, account_id: i64, reply: AutoReply) -> R<()> {
    let path = state.db_path.clone();
    crate::send::blocking(move || {
        let c = db::open(&path)?;
        write(&c, &db::account(&c, account_id)?, &reply)
    })
    .await
}

#[tauri::command]
pub fn autoreply_running(state: tauri::State<crate::commands::AppState>) -> R<Vec<i64>> {
    Ok(running(&*state.db.lock().map_err(err)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> i64 {
        crate::calsync::local_midnight(NaiveDate::from_ymd_opt(2026, 12, d).unwrap())
    }

    fn away() -> AutoReply {
        AutoReply { on: true, from: Some(day(24)), to: Some(day(31)), subject: "Away \"until\" January".into(), text: "I am away.\n.hidden line\nمرحبا".into(), days: 7, contacts_only: false }
    }

    #[test]
    fn the_persons_own_rules_stay() {
        let own = "# my rules\r\nrequire [\"fileinto\"];\r\nrequire \"imap4flags\";\r\n\r\nif header :contains \"subject\" \"[list]\" {\r\n  fileinto \"Lists\";\r\n  stop;\r\n}\r\n";
        let s = put_in(own, &away(), &["me@x.example".into()]).unwrap();
        assert!(s.starts_with(BEGIN) && s.contains("require [\"vacation\", \"date\", \"relational\"];"));
        assert!(s.find("vacation :days 7").unwrap() < s.find("fileinto \"Lists\"").unwrap(), "before a rule that stops");
        assert!(s.find("imap4flags").unwrap() < s.find("vacation :days").unwrap(), "after everything the script requires");
        assert!(s.contains("\r\n..hidden line\r\n") && s.contains(":subject \"Away \\\"until\\\" January\""));
        assert!(s.contains("if allof (currentdate :value \"ge\" \"date\" \"2026-12-24\", currentdate :value \"le\" \"date\" \"2026-12-31\")"));
        // changed again: one copy only; turned off: the script is as it was
        let again = put_in(&s, &AutoReply { text: "New".into(), ..away() }, &[]).unwrap();
        assert_eq!((again.matches("vacation :days").count(), again.matches(BEGIN).count()), (1, 2));
        let off = put_in(&again, &AutoReply::default(), &[]).unwrap();
        assert_eq!(off.replace("\r\n", "").replace(' ', ""), own.replace("\r\n", "").replace(' ', ""));
        assert_eq!(put_in(&put_in("", &away(), &[]).unwrap(), &AutoReply::default(), &[]), None, "nothing of Tamurt's is left behind");
    }

    #[test]
    fn requires_are_found_where_they_are() {
        assert_eq!(after_requires("if true { keep; }"), 0);
        assert_eq!(after_requires("/* a; */ require \"x\"; keep;"), 21);
        assert_eq!(after_requires("REQUIRE [\"a\",\n\"b\"];\nkeep;"), 19);
        assert_eq!(after_requires("# only a comment"), 0);
    }

    #[test]
    fn outlook_reads_and_writes() {
        let b = graph_body(&away());
        let s = &b["automaticRepliesSetting"];
        assert_eq!((s["status"].as_str(), s["externalAudience"].as_str()), (Some("scheduled"), Some("all")));
        assert_eq!(s["externalReplyMessage"], "I am away.<br>.hidden line<br>مرحبا");
        let back = from_graph(&b);
        assert_eq!((back.on, back.from, back.to, back.text.as_str()), (true, away().from, away().to, "I am away.\n.hidden line\nمرحبا"));
        assert_eq!(graph_body(&AutoReply { on: true, text: "x".into(), ..Default::default() })["automaticRepliesSetting"]["status"], "alwaysEnabled");
        assert!(!from_graph(&graph_body(&AutoReply::default())).on);
    }

    #[test]
    fn who_can_do_it() {
        let a = |host: &str, oauth: &str| Account { kind: "imap".into(), in_host: host.into(), oauth_provider: oauth.into(), ..Default::default() };
        assert_eq!((way(&a("outlook.office365.com", "microsoft")), way(&a("imap.gmail.com", "google")), way(&a("imap.mailbox.org", "")), way(&a("imap.gmail.com", ""))), ("outlook", "gmail", "sieve", "gmail"));
    }

    /// tests/dovecot/start.sh, then TAMURT_TEST_IMAP=127.0.0.1:10143 cargo test --lib autoreply
    #[test]
    fn a_real_server_takes_and_forgets_it() {
        let Ok(v) = std::env::var("TAMURT_TEST_IMAP") else { return };
        let (host, imap) = v.rsplit_once(':').unwrap();
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        db::set_setting(&c, "sieve.port", &json!(imap.parse::<i64>().unwrap() + 47)).unwrap();
        let user = format!("sieve-{}@test.example", rand::random::<u32>());
        c.execute("INSERT INTO accounts(id,name,email,kind,in_host,in_port,in_security,username,password) VALUES(1,'S',?1,'imap',?2,?3,'none',?1,'secret')", params![user, host, imap]).unwrap();
        let acc = db::account(&c, 1).unwrap();
        assert!(!read(&c, &acc).unwrap().on);
        // the person has rules already
        let own = "require [\"fileinto\"];\r\nif header :contains \"subject\" \"[list]\" { fileinto \"Lists\"; stop; }\r\n";
        let mut s = sieve(&c, &acc).unwrap();
        s.put("mine", own).unwrap();
        s.say("SETACTIVE \"mine\"").unwrap();
        write(&c, &acc, &away()).unwrap();
        let now = read(&c, &acc).unwrap();
        assert_eq!((now.on, now.text), (true, away().text));
        let mut s = sieve(&c, &acc).unwrap();
        assert_eq!(s.scripts().unwrap(), (vec!["mine".to_string()], Some("mine".to_string())));
        assert!(s.get("mine").unwrap().contains("fileinto \"Lists\"") && s.get("mine").unwrap().contains("مرحبا"));
        write(&c, &acc, &AutoReply { on: false, ..away() }).unwrap();
        assert!(!read(&c, &acc).unwrap().on);
        assert!(!s.get("mine").unwrap().contains("vacation"));
        assert_eq!(running(&c), Vec::<i64>::new());
        // no rules before: nothing stays behind
        s.say("SETACTIVE \"\"").unwrap();
        s.say("DELETESCRIPT \"mine\"").unwrap();
        write(&c, &acc, &AutoReply { from: None, to: None, ..away() }).unwrap();
        assert_eq!(running(&c), vec![1]);
        write(&c, &acc, &AutoReply { on: false, ..away() }).unwrap();
        assert_eq!(s.scripts().unwrap(), (vec![], None));
        assert!(write(&c, &acc, &AutoReply { on: true, ..Default::default() }).unwrap_err().contains("Write what"));
        let mut wrong = acc.clone();
        wrong.password = "nope".into();
        assert!(sieve(&c, &wrong).err().unwrap().contains("didn't accept"));
    }
}
