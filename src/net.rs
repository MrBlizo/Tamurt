//! Real mail networking: server auto-detection, IMAP and POP3 receiving,
//! SMTP sending and OAuth 2 sign-in (with the person's own app key).

use crate::db::{self, err, Account, NewMessage, R};
use base64::Engine;
use mail_parser::MimeHeaders;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerCfg {
    pub protocol: String, // imap | pop3 | smtp
    pub host: String,
    pub port: i64,
    pub security: String, // ssl | starttls | none
    pub username: String,
    pub auth: String, // password | oauth2
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DetectResult {
    pub source: String,
    pub incoming: Vec<ServerCfg>,
    pub outgoing: Option<ServerCfg>,
    pub oauth_provider: String,
    pub log: Vec<String>,
    /// what to do at the provider before signing in
    pub help: Option<crate::providers::SetupHelp>,
}

pub(crate) fn cfg(protocol: &str, host: &str, port: i64, security: &str, user: &str, auth: &str) -> ServerCfg {
    ServerCfg { protocol: protocol.into(), host: host.into(), port, security: security.into(), username: user.into(), auth: auth.into() }
}

/// Who hosts a domain's mail, read from its MX servers.
enum Host {
    /// a provider Tamurt knows, and a domain of the built-in list with its settings
    Known(&'static str, &'static str),
    /// Proton Mail, reached through its Bridge app
    Proton,
}

fn hosted_by(mx: &[String]) -> Option<Host> {
    let any = |pat: &str| mx.iter().any(|h| h.ends_with(pat));
    if any(".mail.protection.outlook.com") || any(".olc.protection.outlook.com") {
        return Some(Host::Known("Microsoft 365", "outlook.com"));
    }
    if any("google.com") || any("googlemail.com") {
        return Some(Host::Known("Google Workspace", "gmail.com"));
    }
    if any(".zoho.com") || any(".zoho.eu") || any(".zoho.in") {
        return Some(Host::Known("Zoho Mail", "zoho.com"));
    }
    if any(".mail.icloud.com") {
        return Some(Host::Known("iCloud Mail", "icloud.com"));
    }
    if any(".messagingengine.com") {
        return Some(Host::Known("Fastmail", "fastmail.com"));
    }
    if any(".yandex.net") || any(".yandex.ru") {
        return Some(Host::Known("Yandex Mail", "yandex.com"));
    }
    if any(".infomaniak.ch") || any(".infomaniak.com") {
        return Some(Host::Known("Infomaniak", "ik.me"));
    }
    if any(".mailbox.org") {
        return Some(Host::Known("mailbox.org", "mailbox.org"));
    }
    if any(".protonmail.ch") || any(".proton.me") {
        return Some(Host::Proton);
    }
    None
}

/// The registrable domain of a host, roughly: "mx1.mail.hostpoint.ch" -> "hostpoint.ch",
/// "mx00.ionos.co.uk" -> "ionos.co.uk".
fn base_domain(host: &str) -> String {
    let parts: Vec<&str> = host.trim_end_matches('.').split('.').filter(|p| !p.is_empty()).collect();
    let n = parts.len();
    if n <= 2 {
        return parts.join(".");
    }
    let second = parts[n - 2];
    let take = if parts[n - 1].len() == 2 && matches!(second, "co" | "com" | "ac" | "org" | "net" | "gov" | "edu") { 3 } else { 2 };
    parts[n - take..].join(".")
}

/// MX servers of a domain, best first, through DNS-over-HTTPS (no system DNS library needed).
fn mx_hosts(a: &ureq::Agent, domain: &str) -> Vec<String> {
    for url in [
        format!("https://cloudflare-dns.com/dns-query?name={domain}&type=MX"),
        format!("https://dns.google/resolve?name={domain}&type=MX"),
    ] {
        if let Ok(text) = a.get(&url).set("Accept", "application/dns-json").call().and_then(|r| r.into_string().map_err(ureq::Error::from)) {
            let hosts = parse_mx(&text);
            if !hosts.is_empty() {
                return hosts;
            }
        }
    }
    vec![]
}

fn parse_mx(json: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    let mut out: Vec<(i64, String)> = v["Answer"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|r| r["type"].as_i64() == Some(15))
                .filter_map(|r| {
                    let data = r["data"].as_str()?;
                    let mut it = data.split_whitespace();
                    let pref = it.next()?.parse::<i64>().ok()?;
                    let host = it.next()?.trim_end_matches('.').to_lowercase();
                    (!host.is_empty()).then_some((pref, host))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out.dedup_by(|a, b| a.1 == b.1);
    out.into_iter().map(|(_, h)| h).collect()
}

/// Thunderbird's provider database (the same one Thunderbird's own setup uses).
fn ispdb(a: &ureq::Agent, domain: &str, email: &str) -> Option<DetectResult> {
    let text = a.get(&format!("https://autoconfig.thunderbird.net/v1.1/{domain}")).call().ok()?.into_string().ok()?;
    let mut r = parse_autoconfig(&text, email)?;
    r.source = "ispdb".into();
    Some(r)
}

/// Reads Microsoft's realm answer: Some(organisation name) when the address belongs to a
/// Microsoft 365 organisation ("Managed" or "Federated"), None for anything else.
fn microsoft_365_org(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    match v["NameSpaceType"].as_str()? {
        "Managed" | "Federated" => Some(v["FederationBrandName"].as_str().unwrap_or("").trim().to_string()),
        _ => None,
    }
}

pub(crate) fn agent() -> R<ureq::Agent> {
    let tls = native_tls::TlsConnector::new().map_err(err)?;
    Ok(ureq::AgentBuilder::new()
        .tls_connector(std::sync::Arc::new(tls))
        .timeout(Duration::from_secs(8))
        .build())
}

fn xml_blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let mut out = vec![];
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i..];
        if let Some(j) = after.find(&close) {
            out.push(&after[..j]);
            rest = &after[j + close.len()..];
        } else {
            break;
        }
    }
    out
}

fn xml_val(block: &str, tag: &str) -> String {
    xml_blocks(block, tag)
        .first()
        .and_then(|b| b.find('>').map(|i| b[i + 1..].trim().to_string()))
        .unwrap_or_default()
}

fn parse_autoconfig(xml: &str, email: &str) -> Option<DetectResult> {
    let local = email.split('@').next().unwrap_or("");
    let domain = email.split('@').nth(1).unwrap_or("");
    let fill = |s: String| s.replace("%EMAILADDRESS%", email).replace("%EMAILLOCALPART%", local).replace("%EMAILDOMAIN%", domain);
    let sec = |s: &str| match s.to_uppercase().as_str() {
        "SSL" => "ssl",
        "STARTTLS" => "starttls",
        _ => "none",
    };
    let auth = |s: &str| if s.contains("OAuth2") { "oauth2" } else { "password" };
    let mut res = DetectResult { source: "autoconfig".into(), ..Default::default() };
    for b in xml_blocks(xml, "incomingServer") {
        let proto = if b.contains("type=\"pop3\"") { "pop3" } else if b.contains("type=\"imap\"") { "imap" } else { continue };
        res.incoming.push(cfg(proto, &xml_val(b, "hostname"), xml_val(b, "port").parse().unwrap_or(0), sec(&xml_val(b, "socketType")), &fill(xml_val(b, "username")), auth(&xml_val(b, "authentication"))));
    }
    if let Some(b) = xml_blocks(xml, "outgoingServer").first() {
        res.outgoing = Some(cfg("smtp", &xml_val(b, "hostname"), xml_val(b, "port").parse().unwrap_or(0), sec(&xml_val(b, "socketType")), &fill(xml_val(b, "username")), auth(&xml_val(b, "authentication"))));
    }
    if res.incoming.is_empty() { None } else { Some(res) }
}

fn port_open(host: &str, port: i64) -> bool {
    match (host, port as u16).to_socket_addrs() {
        Ok(mut addrs) => addrs.next().map(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok()).unwrap_or(false),
        Err(_) => false,
    }
}

/// Finds server settings for an address: built-in list, the domain's own
/// published autoconfig file, then guessing common host names and ports.
pub fn autodetect(email: &str) -> R<DetectResult> {
    let mut r = find_settings(email)?;
    if r.help.is_none() {
        r.help = r.incoming.first().and_then(|i| crate::providers::help_for(&i.host));
    }
    Ok(r)
}

fn find_settings(email: &str) -> R<DetectResult> {
    use crate::providers::{self, known as known_provider};
    let domain = email.split('@').nth(1).ok_or("Please enter a full email address")?.trim().to_lowercase();
    if let Some(r) = known_provider(&domain, email) {
        return Ok(r);
    }
    if providers::is_proton(&domain) {
        return Ok(providers::proton(email, vec![format!("{domain} is Proton Mail.")], providers::BRIDGE_IMAP, providers::BRIDGE_SMTP));
    }
    let mut log = vec![format!("{domain} is not in the built-in provider list.")];
    if let Ok(a) = agent() {
        for url in [
            format!("https://autoconfig.{domain}/mail/config-v1.1.xml?emailaddress={email}"),
            format!("https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml?emailaddress={email}"),
        ] {
            log.push(format!("Looking for published settings at {url}"));
            if let Ok(resp) = a.get(&url).call() {
                if let Ok(text) = resp.into_string() {
                    if let Some(mut r) = parse_autoconfig(&text, email) {
                        log.push("Found settings published by the mail provider.".into());
                        r.log = log;
                        return Ok(r);
                    }
                }
            }
        }
    }
    // Work and university addresses: who really hosts the mail?
    if let Ok(a) = agent() {
        // Thunderbird's public provider database knows many hosts by domain
        log.push(format!("Looking in Thunderbird's provider database for {domain}..."));
        if let Some(mut r) = ispdb(&a, &domain, email) {
            log.push(format!("Found {domain} in Thunderbird's provider database."));
            r.log = log;
            return Ok(r);
        }
        // the domain's mail servers (MX) show Google Workspace, Microsoft 365, Zoho...
        log.push(format!("Looking up the mail servers of {domain}..."));
        let mx = mx_hosts(&a, &domain);
        if !mx.is_empty() {
            log.push(format!("Mail for {domain} goes to {}.", mx.join(", ")));
            match hosted_by(&mx) {
                Some(Host::Known(name, like)) => {
                    if let Some(mut r) = known_provider(like, email) {
                        log.push(format!("{domain} uses {name}.{}", if r.oauth_provider.is_empty() { "" } else { " Sign in with your work or school account." }));
                        r.source = "mx".into();
                        r.log = log;
                        return Ok(r);
                    }
                }
                Some(Host::Proton) => {
                    log.push(format!("{domain} is on Proton Mail."));
                    return Ok(providers::proton(email, log, providers::BRIDGE_IMAP, providers::BRIDGE_SMTP));
                }
                None => {
                    // a hosting company: ask the database about the mail server's own domain
                    let base = base_domain(&mx[0]);
                    if base != domain {
                        log.push(format!("Looking in Thunderbird's provider database for {base}..."));
                        if let Some(mut r) = ispdb(&a, &base, email) {
                            log.push(format!("Found the mail host {base} in Thunderbird's provider database."));
                            r.source = "mx".into();
                            r.log = log;
                            return Ok(r);
                        }
                    }
                }
            }
        }
        // Microsoft 365 organisations whose mail passes through their own filter first
        log.push("Asking Microsoft whether this address uses Microsoft 365...".into());
        let url = format!("https://login.microsoftonline.com/getuserrealm.srf?login={}&json=1", urlenc(email));
        if let Ok(text) = a.get(&url).call().and_then(|r| r.into_string().map_err(ureq::Error::from)) {
            if let Some(org) = microsoft_365_org(&text) {
                if let Some(mut r) = known_provider("outlook.com", email) {
                    log.push(format!("{domain} uses Microsoft 365{}. Sign in with your work or school account.", if org.is_empty() { String::new() } else { format!(" ({org})") }));
                    r.source = "microsoft365".into();
                    r.log = log;
                    return Ok(r);
                }
            }
        }
    }
    log.push("Trying common server names...".into());
    let mut res = DetectResult { source: "guess".into(), ..Default::default() };
    for (proto, hosts, ports) in [
        ("imap", vec![format!("imap.{domain}"), format!("mail.{domain}")], vec![(993, "ssl"), (143, "starttls")]),
        ("pop3", vec![format!("pop.{domain}"), format!("pop3.{domain}"), format!("mail.{domain}")], vec![(995, "ssl"), (110, "starttls")]),
    ] {
        'h: for h in &hosts {
            for (p, s) in &ports {
                if port_open(h, *p) {
                    log.push(format!("{proto}: {h}:{p} answers"));
                    res.incoming.push(cfg(proto, h, *p, s, email, "password"));
                    break 'h;
                }
            }
        }
    }
    'o: for h in [format!("smtp.{domain}"), format!("mail.{domain}")] {
        for (p, s) in [(465, "ssl"), (587, "starttls")] {
            if port_open(&h, p) {
                log.push(format!("smtp: {h}:{p} answers"));
                res.outgoing = Some(cfg("smtp", &h, p, s, email, "password"));
                break 'o;
            }
        }
    }
    if res.incoming.is_empty() {
        res.source = "none".into();
        log.push("No settings found. Enter them manually.".into());
    }
    res.log = log;
    Ok(res)
}

// ---------------------------------------------------------------- OAuth 2

pub struct OAuthProvider {
    pub auth_url: &'static str,
    pub token_url: &'static str,
    pub scope: &'static str,
}

pub fn oauth_provider(name: &str) -> Option<OAuthProvider> {
    match name {
        // read-only Graph sign-in for Outlook's Focused / Other (same app key as "microsoft")
        "microsoft-graph" => Some(OAuthProvider {
            auth_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scope: "openid email offline_access https://graph.microsoft.com/Mail.Read",
        }),
        // the account's calendar (same app keys as the mail sign-in)
        // the mailbox's automatic replies, and nothing else
        "microsoft-autoreply" => Some(OAuthProvider {
            auth_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scope: "openid email offline_access https://graph.microsoft.com/MailboxSettings.ReadWrite",
        }),
        "google-calendar" => Some(OAuthProvider {
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth",
            token_url: "https://oauth2.googleapis.com/token",
            scope: "openid email https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/contacts https://www.googleapis.com/auth/tasks",
        }),
        "microsoft-calendar" => Some(OAuthProvider {
            auth_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scope: "openid email offline_access https://graph.microsoft.com/Calendars.ReadWrite https://graph.microsoft.com/Contacts.ReadWrite https://graph.microsoft.com/Tasks.ReadWrite",
        }),
        // work and school mail where IMAP is switched off, and shared mailboxes (graphmail.rs)
        "microsoft-mail" | "microsoft-mail-shared" => Some(OAuthProvider {
            auth_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scope: if name == "microsoft-mail" { crate::graphmail::SCOPE } else { crate::graphmail::SHARED_SCOPE },
        }),
        "google" => Some(OAuthProvider {
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth",
            token_url: "https://oauth2.googleapis.com/token",
            // one scope only: with more, Google shows tick boxes that people leave unticked
            scope: "https://mail.google.com/",
        }),
        "microsoft" => Some(OAuthProvider {
            auth_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scope: "openid profile email offline_access https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/POP.AccessAsUser.All https://outlook.office.com/SMTP.Send",
        }),
        _ => None,
    }
}

fn b64url(data: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

fn urldec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16) {
                    Ok(v) => { out.push(v); i += 3; continue; }
                    Err(_) => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Reads the email address from an OpenID id_token. It came straight from the provider's
/// token endpoint over TLS, so only the payload is read; the signature isn't checked.
fn id_token_email(id_token: &str) -> String {
    let Some(payload) = id_token.split('.').nth(1) else { return String::new() };
    let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')) else { return String::new() };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return String::new() };
    v["email"].as_str().or(v["preferred_username"].as_str()).unwrap_or("").to_string()
}

fn urlenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn open_browser(url: &str) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "android")]
    {
        let _ = crate::android::open_url(url);
    }
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

pub struct Tokens {
    pub access: String,
    pub refresh: String,
    pub expires_in: i64,
}

/// Tamurt's own sign-in keys, put in at build time from GitHub secrets so they are not in
/// the source. Desktop apps can't keep these truly secret; Google and Microsoft treat
/// installed-app keys as public and rely on the browser sign-in and PKCE instead.
pub fn built_in_keys(provider: &str) -> Option<(&'static str, &'static str)> {
    let (id, secret) = match provider {
        "google" => (option_env!("TAMURT_GOOGLE_CLIENT_ID"), option_env!("TAMURT_GOOGLE_CLIENT_SECRET")),
        "microsoft" => (option_env!("TAMURT_MS_CLIENT_ID"), Some("")),
        _ => (None, None),
    };
    match id {
        Some(id) if !id.trim().is_empty() => Some((id.trim(), secret.unwrap_or("").trim())),
        _ => None,
    }
}

fn client_keys(conn: &Connection, provider: &str) -> R<(String, String)> {
    let provider = match provider {
        "microsoft-graph" | "microsoft-calendar" | "microsoft-autoreply" | "microsoft-mail" | "microsoft-mail-shared" => "microsoft",
        "google-calendar" => "google",
        p => p,
    };
    let mut id = db::get_setting(conn, &format!("oauth.{provider}.clientId")).and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_default();
    let mut secret = db::get_setting(conn, &format!("oauth.{provider}.clientSecret")).and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_default();
    if id.trim().is_empty() {
        if let Some((bid, bsecret)) = built_in_keys(provider) {
            id = bid.to_string();
            secret = bsecret.to_string();
        }
    }
    if id.trim().is_empty() {
        return Err(format!(
            "Sign-in with {} needs an app key. Add your own OAuth client ID in Settings > Privacy and security > Sign-in app keys, or use a password / app password instead.",
            if provider == "google" { "Google" } else { "Microsoft" }
        ));
    }
    Ok((id.trim().to_string(), secret.trim().to_string()))
}

/// Opens the provider's sign-in page in the browser and waits for the redirect.
pub fn oauth_sign_in(conn: &Connection, provider: &str, login_hint: &str) -> R<Tokens> {
    let p = oauth_provider(provider).ok_or("Unknown sign-in provider")?;
    let (client_id, secret) = client_keys(conn, provider)?;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(err)?;
    let port = listener.local_addr().map_err(err)?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let verifier: String = (0..64).map(|_| {
        let c = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
        c[rand::random::<usize>() % c.len()] as char
    }).collect();
    use sha2::Digest;
    let challenge = b64url(&sha2::Sha256::digest(verifier.as_bytes()));
    let state = format!("{:x}", rand::random::<u64>());
    // Always show the account chooser, so the browser's default account isn't picked
    // silently when the user is signed in to several.
    let prompt = if provider == "google" { "select_account consent" } else { "select_account" };
    let url = format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}&access_type=offline&prompt={}&login_hint={}",
        p.auth_url, urlenc(&client_id), urlenc(&redirect), urlenc(p.scope), challenge, state, urlenc(prompt), urlenc(login_hint)
    );
    open_browser(&url);
    listener.set_nonblocking(true).map_err(err)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(300);
    let code = loop {
        if std::time::Instant::now() > deadline {
            return Err("Sign-in timed out after 5 minutes.".into());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).ok();
                let mut reader = BufReader::new(stream.try_clone().map_err(err)?);
                let mut line = String::new();
                reader.read_line(&mut line).map_err(err)?;
                let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                let query = path.split('?').nth(1).unwrap_or("");
                let mut code = String::new();
                let mut got_state = String::new();
                let mut error = String::new();
                for kv in query.split('&') {
                    let mut it = kv.splitn(2, '=');
                    let k = it.next().unwrap_or("");
                    let v = urldec(it.next().unwrap_or(""));
                    match k {
                        "code" => code = v,
                        "state" => got_state = v,
                        "error" => error = v,
                        _ => {}
                    }
                }
                let body = if code.is_empty() {
                    "<h2>Tamurt sign-in was not completed.</h2><p>You can close this tab.</p>"
                } else {
                    "<h2>You're signed in to Tamurt.</h2><p>You can close this tab and go back to Tamurt.</p>"
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                if !error.is_empty() {
                    return Err(format!("Sign-in was refused: {error}"));
                }
                if code.is_empty() {
                    continue;
                }
                if got_state != state {
                    return Err("Sign-in answer did not match (state mismatch).".into());
                }
                break code;
            }
            Err(_) => std::thread::sleep(Duration::from_millis(150)),
        }
    };
    let a = agent()?;
    let mut form = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code),
        ("redirect_uri", redirect),
        ("client_id", client_id),
        ("code_verifier", verifier),
    ];
    if !secret.is_empty() {
        form.push(("client_secret", secret));
    }
    let pairs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let resp: serde_json::Value = match a.post(p.token_url).send_form(&pairs) {
        Ok(r) => r.into_json().map_err(err)?,
        Err(ureq::Error::Status(_, r)) => r.into_json().unwrap_or_default(),
        Err(e) => return Err(err(e)),
    };
    if resp["access_token"].as_str().unwrap_or("").is_empty() {
        let why = resp["error_description"].as_str().or(resp["error"].as_str()).unwrap_or("no access token in the answer");
        return Err(format!("The sign-in service refused Tamurt: {why}"));
    }
    // Google lets people untick single permissions; without mail access IMAP refuses the token.
    let granted = resp["scope"].as_str().unwrap_or("");
    let mail_scope = match provider {
        "google" => "https://mail.google.com/",
        "microsoft-graph" => "Mail.Read",
        "google-calendar" => "calendar.events",
        "microsoft-calendar" => "Calendars.ReadWrite",
        "microsoft-autoreply" => "MailboxSettings.ReadWrite",
        "microsoft-mail" => "Mail.ReadWrite",
        "microsoft-mail-shared" => "Mail.ReadWrite.Shared",
        _ => "IMAP.AccessAsUser.All",
    };
    if !granted.is_empty() && !granted.contains(mail_scope) {
        return Err(format!(
            "Tamurt wasn't given the access it asked for. Sign in again and make sure the box for {} is ticked before you click Continue.",
            match provider {
                "google" => "\"Read, compose, send and permanently delete all your email from Gmail\"",
                "google-calendar" | "microsoft-calendar" => "your calendar",
                "microsoft-autoreply" => "your mailbox settings",
                _ => "reading and sending your mail",
            }
        ));
    }
    // The account picked in the browser must be the one being added.
    let chosen = id_token_email(resp["id_token"].as_str().unwrap_or(""));
    if !chosen.is_empty() && !login_hint.trim().is_empty() && !chosen.eq_ignore_ascii_case(login_hint.trim()) && !(provider.starts_with("microsoft-mail") && same_office(&chosen, login_hint.trim())) {
        return Err(format!(
            "You signed in as {chosen} in the browser, but this account is {}. Try again and choose {} in the account list.",
            login_hint.trim(),
            login_hint.trim()
        ));
    }
    Ok(Tokens {
        access: resp["access_token"].as_str().unwrap_or("").into(),
        refresh: resp["refresh_token"].as_str().unwrap_or("").into(),
        expires_in: resp["expires_in"].as_i64().unwrap_or(3600),
    })
}

/// At work people often sign in with another address than the one they write with
/// (jdoe@uni.example and jane.doe@chem.uni.example).
fn same_office(a: &str, b: &str) -> bool {
    let d = |x: &str| x.rsplit('@').next().map(|d| base_domain(&d.to_lowercase())).unwrap_or_default();
    !d(a).is_empty() && d(a) == d(b) && !["outlook.com", "hotmail.com", "live.com", "msn.com", "gmail.com"].contains(&d(a).as_str())
}

/// Swaps a refresh token for an access token for one scope (Microsoft gives each
/// service its own token). Returns (access, new refresh or "", seconds valid).
pub fn refresh_for_scope(conn: &Connection, provider: &str, refresh: &str, scope: &str) -> R<(String, String, i64)> {
    let p = oauth_provider(provider).ok_or("Unknown sign-in provider")?;
    let (client_id, secret) = client_keys(conn, provider)?;
    let mut form = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", refresh.to_string()),
        ("client_id", client_id),
    ];
    // Microsoft gives one token per service, named by its scope; Google's token covers what was granted
    if !provider.starts_with("google") {
        form.push(("scope", scope.to_string()));
    }
    if !secret.is_empty() {
        form.push(("client_secret", secret));
    }
    let pairs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let resp: serde_json::Value = match agent()?.post(p.token_url).send_form(&pairs) {
        Ok(r) => r.into_json().map_err(err)?,
        Err(ureq::Error::Status(_, r)) => r.into_json().unwrap_or_default(),
        Err(e) => return Err(err(e)),
    };
    let access = resp["access_token"].as_str().unwrap_or("").to_string();
    if access.is_empty() {
        let why = resp["error_description"].as_str().or(resp["error"].as_str()).unwrap_or("no access token in the answer");
        return Err(format!("{} refused the sign-in: {why}", if provider.starts_with("google") { "Google" } else { "Microsoft" }));
    }
    Ok((access, resp["refresh_token"].as_str().unwrap_or("").to_string(), resp["expires_in"].as_i64().unwrap_or(3600)))
}

/// Returns a fresh access token for an OAuth account, refreshing when needed.
pub fn access_token(conn: &Connection, acc: &Account) -> R<String> {
    let (access, refresh, expiry): (String, String, i64) = conn
        .query_row("SELECT oauth_access, oauth_refresh, oauth_expiry FROM accounts WHERE id=?1", [acc.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(err)?;
    let (access, refresh) = (crate::secrets::open(&access), crate::secrets::open(&refresh));
    if !access.is_empty() && expiry > db::now_ms() + 60_000 {
        return Ok(access);
    }
    if refresh.is_empty() {
        return Err("This account needs you to sign in again (Settings > Accounts > Sign in).".into());
    }
    let p = oauth_provider(&acc.oauth_provider).ok_or("Unknown sign-in provider")?;
    let (client_id, secret) = client_keys(conn, &acc.oauth_provider)?;
    let mut form = vec![("grant_type", "refresh_token".to_string()), ("refresh_token", refresh.clone()), ("client_id", client_id)];
    if !secret.is_empty() {
        form.push(("client_secret", secret));
    }
    if crate::graphmail::is_graph(acc) {
        form.push(("scope", if crate::graphmail::is_shared(acc) { crate::graphmail::SHARED_SCOPE } else { crate::graphmail::SCOPE }.to_string()));
    }
    let pairs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let resp: serde_json::Value = match agent()?.post(p.token_url).send_form(&pairs) {
        Ok(r) => r.into_json().map_err(err)?,
        Err(ureq::Error::Status(s, r)) if s < 500 => {
            let why = r.into_json::<serde_json::Value>().unwrap_or_default();
            let code = why["error"].as_str().unwrap_or("");
            // the sign-in ended (a new password, access taken back): only the person can renew it
            return Err(if code == "invalid_grant" || code == "interaction_required" { "The sign-in ended. Sign in again in Settings > Accounts.".into() } else { format!("The sign-in could not be renewed ({}).", if code.is_empty() { s.to_string() } else { code.into() }) });
        }
        Err(e) => return Err(err(e)),
    };
    let access = resp["access_token"].as_str().unwrap_or("").to_string();
    if access.is_empty() {
        return Err("Could not refresh the sign-in. Please sign in again.".into());
    }
    let exp = db::now_ms() + resp["expires_in"].as_i64().unwrap_or(3600) * 1000;
    conn.execute("UPDATE accounts SET oauth_access=?2, oauth_expiry=?3 WHERE id=?1", params![acc.id, crate::secrets::seal(&access)?, exp]).map_err(err)?;
    // Microsoft gives a new long-term key each time; the first one ends after 90 days
    if let Some(new) = resp["refresh_token"].as_str().filter(|n| !n.is_empty() && *n != refresh) {
        conn.execute("UPDATE accounts SET oauth_refresh=?2 WHERE id=?1", params![acc.id, crate::secrets::seal(new)?]).map_err(err)?;
    }
    Ok(access)
}

pub fn save_tokens(conn: &Connection, account_id: i64, t: &Tokens) -> R<()> {
    conn.execute(
        "UPDATE accounts SET oauth_access=?2, oauth_refresh=CASE WHEN ?3='' THEN oauth_refresh ELSE ?3 END, oauth_expiry=?4 WHERE id=?1",
        params![account_id, crate::secrets::seal(&t.access)?, crate::secrets::seal(&t.refresh)?, db::now_ms() + t.expires_in * 1000],
    )
    .map_err(err)?;
    Ok(())
}

// ---------------------------------------------------------------- parsing

/// The attachments of a parsed email: name, type, bytes and Content-ID (for pictures
/// the email shows inside its text as "cid:...").
fn att_parts(msg: &mail_parser::Message) -> Vec<(String, String, Vec<u8>, String)> {
    let list: Vec<_> = msg.attachments()
        .map(|att| {
            let name = att.attachment_name().unwrap_or("attachment").to_string();
            let mime = att
                .content_type()
                .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")))
                .unwrap_or_else(|| "application/octet-stream".into());
            let cid = att.content_id().unwrap_or("").trim().trim_start_matches('<').trim_end_matches('>').to_string();
            (name, mime, att.contents().to_vec(), cid)
        })
        .collect();
    if !list.iter().any(|a| crate::tnef::is_wrapper(&a.0, &a.1)) {
        return list;
    }
    // winmail.dat: the files inside it, instead of a file that nothing opens
    let mut out = vec![];
    for a in list {
        match crate::tnef::is_wrapper(&a.0, &a.1).then(|| crate::tnef::open(&a.2)).flatten() {
            Some(o) => out.extend(o.files.into_iter().map(|f| (f.name, f.mime, f.data, f.cid))),
            None => out.push(a),
        }
    }
    out
}

/// The text Outlook hid in winmail.dat, for an email that shows none itself.
fn hidden_text(msg: &mail_parser::Message) -> Option<(String, String)> {
    let o = msg.attachments().find(|a| crate::tnef::is_wrapper(a.attachment_name().unwrap_or(""), &a.content_type().map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or(""))).unwrap_or_default())).and_then(|a| crate::tnef::open(a.contents()))?;
    (!o.html.trim().is_empty() || !o.text.trim().is_empty()).then_some((o.html, o.text))
}

/// Content-IDs of an email's attachments, in the order Tamurt stored them
/// (name, type, size, cid). Opens encrypted mail like parse_raw does.
pub fn content_ids(raw: &[u8], from_addr: &str) -> Vec<(String, String, usize, String)> {
    let Some(msg) = mail_parser::MessageParser::default().parse(raw) else { return vec![] };
    let inner = crate::openpgp::open(raw, from_addr).or_else(|| crate::smime::open(raw, from_addr)).and_then(|(i, _)| i);
    let parts = match inner.as_deref().and_then(|i| mail_parser::MessageParser::default().parse(i)) {
        Some(p) => att_parts(&p),
        None => att_parts(&msg),
    };
    parts.into_iter().map(|(n, m, d, c)| (n, m, d.len(), c)).collect()
}

pub fn parse_raw(raw: &[u8], folder_id: i64, account_id: i64) -> Option<NewMessage> {
    let msg = mail_parser::MessageParser::default().parse(raw)?;
    let addr_list = |a: Option<&mail_parser::Address>| -> String {
        a.map(|a| {
            a.iter()
                .map(|x| match (x.name(), x.address()) {
                    (Some(n), Some(e)) => format!("{n} <{e}>"),
                    (None, Some(e)) => e.to_string(),
                    (Some(n), None) => n.to_string(),
                    _ => String::new(),
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
    };
    let from = msg.from().and_then(|a| a.first());
    let attachments: Vec<(String, String, Vec<u8>)> = att_parts(&msg).into_iter().map(|(n, m, d, _)| (n, m, d)).collect();
    let mut html = msg.body_html(0).map(|s| s.to_string()).unwrap_or_default();
    let mut text = msg.body_text(0).map(|s| s.to_string()).unwrap_or_default();
    if db::html_to_text(&html).trim().is_empty() && text.trim().is_empty() {
        if let Some((h, t)) = hidden_text(&msg) {
            (html, text) = (h, t);
        }
    }
    let refs = match msg.references() {
        mail_parser::HeaderValue::Text(t) => format!("<{t}>"),
        mail_parser::HeaderValue::TextList(l) => l.iter().map(|t| format!("<{t}>")).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    };
    let priority = msg
        .header_raw("X-Priority")
        .and_then(|v| v.trim().chars().next())
        .and_then(|c| c.to_digit(10))
        .map(|d| d as i64)
        .unwrap_or(3);
    let from_addr = from.and_then(|f| f.address()).unwrap_or("").to_string();
    // OpenPGP: show the decrypted content, and remember what was checked
    let (mut html, mut text, mut attachments, mut security) = (html, text, attachments, String::new());
    if let Some((inner, sec)) = crate::openpgp::open(raw, &from_addr).or_else(|| crate::smime::open(raw, &from_addr)) {
        if let Some(inner) = inner.as_deref().and_then(|i| mail_parser::MessageParser::default().parse(i).map(|p| (i, p))) {
            let (_, p) = inner;
            html = p.body_html(0).map(|s| s.to_string()).unwrap_or_default();
            text = p.body_text(0).map(|s| s.to_string()).unwrap_or_default();
            attachments = att_parts(&p).into_iter().map(|(n, m, d, _)| (n, m, d)).filter(|a| !a.1.contains("pkcs7-signature")).collect();
        } else if sec.encrypted {
            html = String::new();
            text = if sec.error.is_empty() { "This message is encrypted and could not be opened.".into() } else { sec.error.clone() };
            attachments = vec![];
        } else {
            // signed: the signature file is not an attachment the reader needs
            attachments.retain(|a| a.1 != "application/pgp-signature" && !a.1.contains("pkcs7-signature"));
        }
        security = sec.to_json();
    }
    Some(NewMessage {
        folder_id,
        account_id,
        message_id: msg.message_id().map(|s| format!("<{s}>")).unwrap_or_default(),
        in_reply_to: msg.in_reply_to().as_text().map(|s| format!("<{s}>")).unwrap_or_default(),
        refs,
        from_name: from.and_then(|f| f.name()).unwrap_or("").to_string(),
        from_addr,
        to: addr_list(msg.to()),
        cc: addr_list(msg.cc()),
        bcc: String::new(),
        reply_to: addr_list(msg.reply_to()),
        subject: msg.subject().unwrap_or("").to_string(),
        date: msg.date().map(|d| d.to_timestamp() * 1000).unwrap_or_else(db::now_ms),
        body_html: if html.is_empty() { String::new() } else { html },
        body_text: text,
        read: false,
        starred: false,
        priority,
        tags: vec![],
        remote_uid: 0,
        raw: Some(raw.to_vec()),
        attachments,
        compose_meta: String::new(),
        security,
        unsub: crate::unsub::parse(raw),
    })
}

// ---------------------------------------------------------------- IMAP

enum Wire {
    Plain(TcpStream),
    Tls(native_tls::TlsStream<TcpStream>),
}

/// A connection to a mail server, encrypted or not.
pub struct AnyStream {
    wire: Wire,
    /// when the current wait for push mail ends, whatever the server says in the meantime
    until: Option<(std::time::Instant, u64)>,
}

/// A wait looks up this often, so that a nudge is noticed.
const SLICE: Duration = Duration::from_secs(10);
static NUDGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn nudges() -> u64 {
    NUDGES.load(std::sync::atomic::Ordering::SeqCst)
}

/// Every waiting connection asks its server whether something came in, and finds out that way
/// whether it is still alive. A sleeping phone counts no time, so Android's alarm does this.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn nudge() {
    NUDGES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

impl AnyStream {
    fn plain(s: TcpStream) -> Self {
        AnyStream { wire: Wire::Plain(s), until: None }
    }
    fn tls(s: native_tls::TlsStream<TcpStream>) -> Self {
        AnyStream { wire: Wire::Tls(s), until: None }
    }
    fn tcp(&self) -> &TcpStream {
        match &self.wire {
            Wire::Plain(s) => s,
            Wire::Tls(s) => s.get_ref(),
        }
    }
}
impl Read for AnyStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if let Some((until, nudge)) = self.until {
                let left = until.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() || nudge != nudges() {
                    return Err(std::io::ErrorKind::TimedOut.into());
                }
                self.tcp().set_read_timeout(Some(left.min(SLICE)))?;
            }
            let r = match &mut self.wire {
                Wire::Plain(s) => s.read(buf),
                Wire::Tls(s) => s.read(buf),
            };
            match r {
                Ok(n) => {
                    came_in(n);
                    return Ok(n);
                }
                // only a part of the wait is over
                Err(e) if self.until.is_some() && matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// Who wants to know how much of a large email has come in, on this thread.
struct Meter {
    got: i64,
    all: i64,
    said: std::time::Instant,
    tell: std::rc::Rc<dyn Fn(i64, i64)>,
}

thread_local! {
    static METER: std::cell::RefCell<Option<Meter>> = const { std::cell::RefCell::new(None) };
}

fn came_in(n: usize) {
    let tell = METER.with(|m| {
        let mut m = m.borrow_mut();
        let m = m.as_mut()?;
        m.got += n as i64;
        // a few times a second is enough for a bar
        (m.said.elapsed() >= Duration::from_millis(120)).then(|| {
            m.said = std::time::Instant::now();
            (m.tell.clone(), m.got.min(m.all), m.all)
        })
    });
    if let Some((f, got, all)) = tell {
        f(got, all);
    }
}

/// Runs `f`, a download of `all` bytes, and tells how far it is.
fn metered<T>(all: i64, tell: &std::rc::Rc<dyn Fn(i64, i64)>, f: impl FnOnce() -> T) -> T {
    METER.with(|m| *m.borrow_mut() = Some(Meter { got: 0, all, said: std::time::Instant::now(), tell: tell.clone() }));
    let r = f();
    METER.with(|m| *m.borrow_mut() = None);
    r
}

impl Write for AnyStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match &mut self.wire {
            Wire::Plain(s) => s.write(buf),
            Wire::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match &mut self.wire {
            Wire::Plain(s) => s.flush(),
            Wire::Tls(s) => s.flush(),
        }
    }
}

// ---------------------------------------------------------------- servers on this computer
//
// Proton Mail Bridge is a mail server on the person's own computer. No authority can vouch for
// 127.0.0.1, so it signs its certificate itself. Tamurt accepts such a certificate from this
// computer only, remembers it the first time, and refuses a different one afterwards: another
// program that takes Bridge's place must not get the password.

pub fn this_computer(host: &str) -> bool {
    matches!(host.trim(), "127.0.0.1" | "localhost" | "::1")
}

/// Proton Mail Bridge, as opposed to an ordinary mail server someone runs on their own
/// computer: Bridge listens on 1143, or a little above when that is taken. A Proton address
/// can only come through Bridge, whatever its port.
pub fn is_bridge(acc: &Account) -> bool {
    let domain = acc.email.rsplit('@').next().unwrap_or("").to_lowercase();
    this_computer(&acc.in_host) && ((1143..1200).contains(&acc.in_port) || crate::providers::is_proton(&domain))
}

fn pin_key(host: &str, port: i64) -> String {
    format!("tls.local.{}:{port}", host.trim())
}

/// Forgets the remembered certificates of an account's servers on this computer
/// (the person is testing the connection, so a new certificate is expected).
fn forget_pins(conn: &Connection, acc: &Account) {
    for (h, p) in [(&acc.in_host, acc.in_port), (&acc.out_host, acc.out_port)] {
        if this_computer(h) {
            let _ = conn.execute("DELETE FROM settings WHERE key=?1", [pin_key(h, p)]);
        }
    }
}

/// Makes a connection secure. Certificates are always checked, except as described above.
pub(crate) fn secure(conn: &Connection, host: &str, port: i64, stream: TcpStream) -> R<native_tls::TlsStream<TcpStream>> {
    let failed = |e: native_tls::HandshakeError<TcpStream>| format!("Secure connection failed: {e}");
    if !this_computer(host) {
        return native_tls::TlsConnector::new().map_err(err)?.connect(host, stream).map_err(failed);
    }
    let tls = native_tls::TlsConnector::builder().danger_accept_invalid_certs(true).danger_accept_invalid_hostnames(true).build().map_err(err)?;
    let s = tls.connect(host, stream).map_err(failed)?;
    let der = s.peer_certificate().map_err(err)?.ok_or("The server on this computer sent no certificate.")?.to_der().map_err(err)?;
    let print = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&der));
    let key = pin_key(host, port);
    match db::get_setting(conn, &key).and_then(|v| v.as_str().map(String::from)) {
        Some(known) if known == print => {}
        Some(_) => {
            return Err(format!(
                "The mail server on this computer ({host}:{port}) has a new certificate, so Tamurt did not send your password. This is normal after Proton Mail Bridge was installed again: open Settings > Accounts for this account and click Test Connection to accept it."
            ))
        }
        None => db::set_setting(conn, &key, &serde_json::json!(print))?,
    }
    Ok(s)
}

/// The library that sends mail can't compare certificates itself, so this looks at the one of
/// an outgoing server on this computer first.
fn check_local_smtp(conn: &Connection, acc: &Account) -> R<()> {
    if !this_computer(&acc.out_host) || acc.out_security == "none" {
        return Ok(());
    }
    let mut stream = tcp(&acc.out_host, acc.out_port)?;
    if acc.out_security == "starttls" {
        let mut r = BufReader::new(stream);
        let answer = |r: &mut BufReader<TcpStream>, say: &[u8], want: &str| -> R<()> {
            r.get_mut().write_all(say).map_err(err)?;
            loop {
                let mut l = String::new();
                if r.read_line(&mut l).map_err(err)? == 0 || !l.starts_with(want) {
                    return Err(format!("The outgoing server on this computer did not accept a secure connection. {}", l.trim()));
                }
                if l.as_bytes().get(3) != Some(&b'-') {
                    return Ok(());
                }
            }
        };
        answer(&mut r, b"", "220")?;
        answer(&mut r, b"EHLO tamurt\r\n", "250")?;
        answer(&mut r, b"STARTTLS\r\n", "220")?;
        stream = r.into_inner();
    }
    let mut s = secure(conn, &acc.out_host, acc.out_port, stream)?;
    let _ = s.write_all(b"QUIT\r\n");
    let _ = s.shutdown();
    Ok(())
}

fn smtp_tls(acc: &Account) -> R<lettre::transport::smtp::client::Tls> {
    use lettre::transport::smtp::client::{Tls, TlsParameters};
    let local = this_computer(&acc.out_host);
    let params = TlsParameters::builder(acc.out_host.clone())
        .dangerous_accept_invalid_certs(local)
        .dangerous_accept_invalid_hostnames(local)
        .build()
        .map_err(err)?;
    Ok(match acc.out_security.as_str() {
        "ssl" => Tls::Wrapper(params),
        "starttls" => Tls::Required(params),
        _ => Tls::None,
    })
}

pub(crate) fn tcp(host: &str, port: i64) -> R<TcpStream> {
    let addr = (host, port as u16).to_socket_addrs().map_err(|e| format!("Can't find server {host}: {e}"))?.next().ok_or("No address")?;
    let s = TcpStream::connect_timeout(&addr, Duration::from_secs(15)).map_err(|e| {
        if this_computer(host) {
            format!("Nothing answers on this computer at {host}:{port}. If this is a Proton account, start Proton Mail Bridge; Tamurt then connects by itself.")
        } else {
            format!("Can't connect to {host}:{port}: {e}")
        }
    })?;
    s.set_read_timeout(Some(patience())).ok();
    s.set_nodelay(true).ok();
    Ok(s)
}

thread_local! {
    static QUICK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// This thread listens for new mail: a line that doesn't answer within seconds is dead, and
/// every second it is held on to is a second without news.
pub fn be_quick() {
    QUICK.with(|q| q.set(true));
}

fn patience() -> Duration {
    if QUICK.with(|q| q.get()) { Duration::from_secs(20) } else { READ_TIMEOUT }
}

/// How long any read from a mail server may wait.
pub const READ_TIMEOUT: Duration = Duration::from_secs(60);

impl imap::extensions::idle::SetReadTimeout for AnyStream {
    /// After each IDLE wait the imap crate asks for "no timeout". A connection that died
    /// without a sign (new Wi-Fi, a router dropping it, the phone switching to mobile data)
    /// would then block the next read forever and push mail would stop until a restart, so
    /// "no timeout" means the usual one.
    ///
    /// A timeout is the length of the whole wait, not of each read: servers send "still here"
    /// lines, and one that does so often would otherwise start the time over again and again,
    /// and the wait would never end.
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> imap::Result<()> {
        self.until = timeout.map(|t| (std::time::Instant::now() + t, nudges()));
        self.tcp().set_read_timeout(Some(timeout.unwrap_or_else(patience))).map_err(imap::Error::Io)
    }
}

/// The address this device uses to reach the internet, or None when it's offline. Nothing
/// is sent: a UDP socket only picks its route. A change means a new network.
pub fn local_route() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    s.connect(("1.1.1.1", 53)).ok()?;
    s.local_addr().ok().map(|a| a.ip())
}

struct XOAuth2 {
    user: String,
    token: String,
}
impl imap::Authenticator for XOAuth2 {
    type Response = String;
    fn process(&self, _: &[u8]) -> Self::Response {
        format!("user={}\x01auth=Bearer {}\x01\x01", self.user, self.token)
    }
}

pub type ImapSession = imap::Session<AnyStream>;

pub fn imap_connect(conn: &Connection, acc: &Account) -> R<ImapSession> {
    imap_connect_kept(conn, acc).map(|(s, _)| s)
}

// ---------------------------------------------------------------- waking up after sleep
//
// A computer that sleeps loses its connections, but nothing tells the program: a
// connection waiting for push mail would wait on a dead line. Tamurt keeps a handle on
// each waiting connection, and when it notices that the computer slept (or the user
// asks for mail), it cuts them: every account then checks again at once.

/// One entry for each wait, not for each account: when an account's worker is replaced, the
/// old and the new one can wait side by side, and neither may take the other's place.
fn waiting() -> &'static std::sync::Mutex<std::collections::HashMap<u64, TcpStream>> {
    static W: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, TcpStream>>> = std::sync::OnceLock::new();
    W.get_or_init(Default::default)
}

static WAKE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Counts wake-ups; a worker that sees it change stops waiting and checks again.
pub fn wake_generation() -> u64 {
    WAKE.load(std::sync::atomic::Ordering::SeqCst)
}

/// Ends every wait for push mail now (after sleep, a network change, or "Get Messages").
pub fn wake_all() {
    WAKE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut w) = waiting().lock() {
        for (_, t) in w.drain() {
            let _ = t.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// Like imap_connect, plus a handle on the network connection (to cut it when waking up).
pub fn imap_connect_kept(conn: &Connection, acc: &Account) -> R<(ImapSession, Option<TcpStream>)> {
    let stream = tcp(&acc.in_host, acc.in_port)?;
    let handle = stream.try_clone().ok();
    let client = match acc.in_security.as_str() {
        "ssl" => {
            let s = secure(conn, &acc.in_host, acc.in_port, stream)?;
            let mut c = imap::Client::new(AnyStream::tls(s));
            c.read_greeting().map_err(err)?;
            c
        }
        "starttls" => {
            let mut r = BufReader::new(stream);
            let mut line = String::new();
            r.read_line(&mut line).map_err(err)?; // greeting
            r.get_mut().write_all(b"pw0 STARTTLS\r\n").map_err(err)?;
            loop {
                line.clear();
                if r.read_line(&mut line).map_err(err)? == 0 {
                    return Err("Server closed the connection during STARTTLS".into());
                }
                if line.starts_with("pw0 ") {
                    if !line.to_uppercase().starts_with("PW0 OK") {
                        return Err(format!("STARTTLS refused: {}", line.trim()));
                    }
                    break;
                }
            }
            let s = secure(conn, &acc.in_host, acc.in_port, r.into_inner())?;
            imap::Client::new(AnyStream::tls(s))
        }
        _ => {
            let mut c = imap::Client::new(AnyStream::plain(stream));
            c.read_greeting().map_err(err)?;
            c
        }
    };
    let user = if acc.username.is_empty() { acc.email.clone() } else { acc.username.clone() };
    if acc.auth == "oauth2" {
        let token = access_token(conn, acc)?;
        client.authenticate("XOAUTH2", &XOAuth2 { user, token }).map_err(|(e, _)| {
            format!("The server refused the sign-in ({e}). Open Settings > Accounts for this account and click \"Sign in...\" to sign in again.")
        })
    } else {
        client.login(user, &acc.password).map_err(|(e, _)| format!("Login failed: {e}"))
    }
    .map(|s| (s, handle))
}

fn role_for(name: &str, attrs: &[imap_proto::NameAttribute]) -> &'static str {
    use imap_proto::NameAttribute as A;
    for a in attrs {
        match a {
            A::Sent => return "sent",
            A::Drafts => return "drafts",
            A::Trash => return "trash",
            A::Junk => return "junk",
            A::Archive | A::All => return "archive",
            _ => {}
        }
    }
    if name.eq_ignore_ascii_case("INBOX") {
        return "inbox";
    }
    let leaf = name.rsplit(['/', '.']).next().unwrap_or(name).to_lowercase();
    match leaf.as_str() {
        "inbox" => "inbox",
        "sent" | "sent items" | "sent mail" | "sent messages" => "sent",
        "drafts" | "draft" => "drafts",
        "trash" | "deleted items" | "deleted messages" | "bin" => "trash",
        "junk" | "spam" | "junk e-mail" | "junk email" => "junk",
        "archive" | "archives" | "all mail" => "archive",
        "templates" => "templates",
        _ => "",
    }
}

/// Decodes IMAP's "modified UTF-7" folder names (RFC 3501 5.1.3), so an Arabic
/// or accented folder name reads as itself. Bad input is returned unchanged.
pub fn mutf7_decode(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(end) = after.find('-') else { return s.to_string() };
        let chunk = &after[..end];
        if chunk.is_empty() {
            out.push('&');
        } else {
            let b64 = chunk.replace(',', "/");
            let Ok(bytes) = base64::engine::general_purpose::STANDARD_NO_PAD.decode(b64.as_bytes()) else { return s.to_string() };
            if bytes.len() % 2 != 0 {
                return s.to_string();
            }
            let units: Vec<u16> = bytes.chunks(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect();
            match String::from_utf16(&units) {
                Ok(t) => out.push_str(&t),
                Err(_) => return s.to_string(),
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Microsoft's outgoing servers keep a copy of what they send in Sent: a second one from Tamurt
/// would show every email twice.
pub fn keeps_sent(acc: &Account) -> bool {
    let out = acc.out_host.to_ascii_lowercase();
    acc.in_host.contains("gmail") || is_bridge(acc) || crate::graphmail::is_graph(acc) || (is_outlook(acc) && (out.contains("office365") || out.contains("outlook.")))
}

/// The email Tamurt sent, when the server lists its copy with a Message-ID of its own (Microsoft
/// does that). It takes the new one over, since answers name that; so does its reminder.
pub fn adopt_sent(c: &Connection, folder: i64, message_id: &str, subject: &str, date: i64, uid: i64) -> R<Option<i64>> {
    let mine: Option<(i64, String)> = c
        .query_row("SELECT id, message_id FROM messages WHERE folder_id=?1 AND remote_uid=0 AND subject=?2 AND abs(date-?3)<600000 ORDER BY abs(date-?3) LIMIT 1", params![folder, subject, date], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(err)?;
    let Some((id, old)) = mine else { return Ok(None) };
    c.execute("UPDATE messages SET remote_uid=?2, message_id=CASE WHEN ?3='' THEN message_id ELSE ?3 END WHERE id=?1", params![id, uid, message_id]).map_err(err)?;
    if !message_id.is_empty() && !old.is_empty() && old != message_id {
        crate::waiting::renamed(c, &old, message_id)?;
    }
    Ok(Some(id))
}

fn is_outlook(acc: &Account) -> bool {
    let h = acc.in_host.to_ascii_lowercase();
    h.contains("outlook.") || h.contains("office365") || h.contains("hotmail") || h.ends_with("live.com")
}

/// Provider folders that only add clutter, hidden in Tamurt and not synced.
/// They stay on the server: Gmail and Outlook need them.
pub fn hidden_folder(provider: &str, path: &str) -> bool {
    if crate::setsync::hides(path) {
        return true;
    }
    match provider {
        // [Gmail] only holds the real folders; Important and Starred repeat mail from other folders
        "gmail" => {
            let p = path.strip_prefix("[Gmail]/").or_else(|| path.strip_prefix("[Google Mail]/"));
            path == "[Gmail]" || path == "[Google Mail]" || matches!(p, Some("Important") | Some("Starred") | Some("Chats"))
        }
        // Outlook's housekeeping folders (Tamurt has its own Outbox)
        "outlook" => {
            let top = path.split('/').next().unwrap_or(path);
            matches!(top, "Notes" | "Outbox" | "Sync Issues" | "Journal" | "Conversation History" | "Calendar" | "Contacts" | "Tasks")
        }
        // Proton repeats every email in these two
        "bridge" => matches!(path, "All Mail" | "Starred"),
        _ => false,
    }
}

fn provider_of(acc: &Account) -> &'static str {
    if is_gmail(acc) {
        "gmail"
    } else if is_outlook(acc) {
        "outlook"
    } else if is_bridge(acc) {
        "bridge"
    } else {
        ""
    }
}

/// The name Tamurt shows for a server folder.
fn display_name(path: &str, leaf: &str, role: &str) -> String {
    if role == "inbox" {
        return "Inbox".into();
    }
    if path.ends_with("/All Mail") && (path.starts_with("[Gmail]") || path.starts_with("[Google Mail]")) {
        return "All Mail".into();
    }
    mutf7_decode(leaf)
}

/// One sync at a time per account (the background worker and "Get Messages" share it).
pub fn sync_lock(account_id: i64) -> std::sync::Arc<std::sync::Mutex<()>> {
    use std::sync::{Arc, Mutex, OnceLock};
    static LOCKS: OnceLock<Mutex<std::collections::HashMap<i64, Arc<Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(Default::default);
    map.lock().unwrap_or_else(|e| e.into_inner()).entry(account_id).or_default().clone()
}

pub struct Incoming {
    /// new unread messages, for notifications
    pub ids: Vec<i64>,
    pub errors: Vec<String>,
    /// folders whose list changed
    pub changed: Vec<i64>,
    /// older mail or bodies are still waiting: run another round soon
    pub more: bool,
}

/// How many headers one round downloads per folder, and how many full bodies per account.
const HEADERS_PER_ROUND: usize = 1000;
const BODIES_PER_ROUND: usize = 3000;
/// A round stops downloading bodies after this long, so new mail is never held up.
const BODY_TIME_PER_ROUND: Duration = Duration::from_secs(8);

fn folder_rank(role: &str) -> i32 {
    match role {
        "inbox" => 0,
        "sent" => 1,
        "drafts" => 2,
        "" | "templates" => 3,
        "junk" => 4,
        "trash" => 5,
        _ => 6, // archive / All Mail: biggest, last
    }
}

/// One sync round: folders, new headers, server-side changes, then some bodies.
/// `on_folder` is called after each folder so the list can refresh at once.
pub fn imap_sync(conn: &Connection, acc: &Account) -> R<Incoming> {
    imap_sync_with(conn, acc, &mut |_| {})
}

pub fn imap_sync_with(conn: &Connection, acc: &Account, on_folder: &mut dyn FnMut(i64)) -> R<Incoming> {
    let lock = sync_lock(acc.id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::sync(conn, acc, on_folder);
    }
    let mut s = imap_connect(conn, acc)?;
    let out = sync_session(conn, acc, &mut s, on_folder);
    let _ = s.logout();
    out
}

/// Quick check of the Inbox alone (after a push), so new mail shows within a second or two.
pub fn imap_sync_inbox(conn: &Connection, acc: &Account) -> R<Incoming> {
    let lock = sync_lock(acc.id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::sync_inbox(conn, acc);
    }
    let fid: Option<i64> = conn
        .query_row("SELECT id FROM folders WHERE account_id=?1 AND upper(remote_path)='INBOX'", [acc.id], |r| r.get(0))
        .optional()
        .map_err(err)?;
    let Some(fid) = fid else { return Ok(Incoming { ids: vec![], errors: vec![], changed: vec![], more: true }) };
    let mut s = imap_connect(conn, acc)?;
    if s.capabilities().map(|c| c.has_str("CONDSTORE")).unwrap_or(false) {
        let _ = s.run_command_and_check_ok("ENABLE CONDSTORE");
    }
    let f = sync_folder(conn, acc, &mut s, fid, "INBOX")?;
    // the new emails' text, so the alert and the list show a preview right away
    if !f.new_unread.is_empty() {
        let list: Vec<(i64, i64)> = f
            .new_unread
            .iter()
            .filter_map(|id| conn.query_row("SELECT id, remote_uid FROM messages WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).ok())
            .collect();
        s.select("INBOX").map_err(err)?;
        for chunk in list.chunks(25) {
            let _ = fill_bodies(conn, acc, &mut s, chunk);
        }
    }
    let _ = s.logout();
    Ok(Incoming { ids: f.new_unread, errors: vec![], changed: if f.changed { vec![fid] } else { vec![] }, more: f.more })
}

fn sync_session(conn: &Connection, acc: &Account, s: &mut ImapSession, on_folder: &mut dyn FnMut(i64)) -> R<Incoming> {
    // CONDSTORE lets each check ask only for what changed since the last one
    if s.capabilities().map(|c| c.has_str("CONDSTORE")).unwrap_or(false) {
        let _ = s.run_command_and_check_ok("ENABLE CONDSTORE");
    }
    let names = s.list(None, Some("*")).map_err(err)?;
    let mut out = Incoming { ids: vec![], errors: vec![], changed: vec![], more: false };
    let mut entries: Vec<(String, String, &'static str, bool)> = vec![];
    for n in names.iter() {
        let noselect = n.attributes().iter().any(|a| matches!(a, imap_proto::NameAttribute::NoSelect));
        let delim = n.delimiter().unwrap_or("/").to_string();
        entries.push((n.name().to_string(), delim, role_for(n.name(), n.attributes()), noselect));
    }
    drop(names);
    // parents before children, so each child finds its parent folder
    entries.sort_by_key(|e| e.0.matches(e.1.as_str()).count());
    let provider = provider_of(acc);
    entries.retain(|e| !hidden_folder(provider, &e.0));
    // folders under a hidden container ([Gmail]/Sent Mail ...) move up to the account level
    for container in ["[Gmail]", "[Google Mail]"] {
        if hidden_folder(provider, container) {
            conn.execute(
                "UPDATE folders SET parent_id=NULL WHERE parent_id IN (SELECT id FROM folders WHERE account_id=?1 AND remote_path=?2)",
                params![acc.id, container],
            )
            .map_err(err)?;
        }
    }
    let mut selectable: Vec<(i64, String, &'static str)> = vec![];
    for (path, delim, role, noselect) in entries {
        let fid = ensure_remote_folder(conn, acc, &path, &delim, role)?;
        if !noselect {
            selectable.push((fid, path, role));
        }
    }
    // folders deleted on the server: drop them here too (not the local ones)
    let known: std::collections::HashSet<&str> = selectable.iter().map(|(_, p, _)| p.as_str()).collect();
    let local: Vec<(i64, String)> = {
        let mut st = conn.prepare("SELECT id, remote_path FROM folders WHERE account_id=?1 AND remote_path<>''").map_err(err)?;
        let v = st.query_map([acc.id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.flatten().collect();
        v
    };
    for (id, path) in local {
        if known.contains(path.as_str()) {
            continue;
        }
        let hidden = hidden_folder(provider, &path);
        let is_parent_only = !hidden
            && conn.query_row("SELECT COUNT(*) FROM folders WHERE parent_id=?1", [id], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
        if is_parent_only {
            continue;
        }
        // emails only Tamurt has (moved here and not yet on the server) keep the folder alive
        let local_only: i64 = conn
            .query_row("SELECT COUNT(*) FROM messages WHERE folder_id=?1 AND remote_uid=0", [id], |r| r.get(0))
            .unwrap_or(0);
        if local_only == 0 {
            conn.execute("UPDATE folders SET parent_id=NULL WHERE parent_id=?1", [id]).map_err(err)?;
            conn.execute("DELETE FROM messages WHERE folder_id=?1", [id]).map_err(err)?;
            conn.execute("DELETE FROM folders WHERE id=?1", [id]).map_err(err)?;
        }
    }
    selectable.sort_by_key(|(_, p, r)| (folder_rank(r), p.clone()));
    for (fid, path, _) in &selectable {
        match sync_folder(conn, acc, s, *fid, path) {
            Ok(f) => {
                out.ids.extend(f.new_unread);
                out.more |= f.more;
                if f.changed {
                    out.changed.push(*fid);
                    on_folder(*fid);
                }
            }
            Err(e) => out.errors.push(format!("{path}: {e}")),
        }
    }
    match fetch_bodies(conn, acc, s, BODIES_PER_ROUND) {
        Ok((n, more)) => {
            out.more |= more;
            if n > 0 {
                on_folder(0);
            }
        }
        Err(e) => out.errors.push(format!("downloading messages: {e}")),
    }
    Ok(out)
}

fn ensure_remote_folder(conn: &Connection, acc: &Account, path: &str, delim: &str, role: &'static str) -> R<i64> {
    if let Some(id) = conn
        .query_row("SELECT id FROM folders WHERE account_id=?1 AND remote_path=?2", params![acc.id, path], |r| r.get(0))
        .optional()
        .map_err(err)?
    {
        return Ok(id);
    }
    let (parent_path, leaf) = match path.rfind(delim) {
        Some(i) if !delim.is_empty() => (Some(path[..i].to_string()), path[i + delim.len()..].to_string()),
        _ => (None, path.to_string()),
    };
    let parent = parent_path
        .and_then(|pp| conn.query_row("SELECT id FROM folders WHERE account_id=?1 AND remote_path=?2", params![acc.id, pp], |r| r.get(0)).ok());
    // adopt an empty local folder of the same role (made when the account was added)
    let adopt: Option<i64> = if role.is_empty() {
        None
    } else {
        conn.query_row("SELECT id FROM folders WHERE account_id=?1 AND role=?2 AND remote_path=''", params![acc.id, role], |r| r.get(0)).ok()
    };
    let display = display_name(path, &leaf, role);
    if let Some(a) = adopt {
        conn.execute("UPDATE folders SET remote_path=?2, name=?3 WHERE id=?1", params![a, path, display]).map_err(err)?;
        return Ok(a);
    }
    db::create_folder(conn, acc.id, parent, &display, role, path)
}

struct FolderSync {
    new_unread: Vec<i64>,
    changed: bool,
    more: bool,
}

const HEADERS: &str = "(UID FLAGS RFC822.SIZE BODY.PEEK[HEADER])";

/// Saves emails the server listed (their headers; the text follows). Unread ones from number
/// `new_from` on are new mail: they are returned, and marked to be announced (watch.rs).
/// The round through all folders and the one listening to the Inbox can meet here, so an
/// email that is there already is left alone.
fn store_headers(conn: &Connection, acc: &Account, fid: i64, fetched: &imap::types::Fetches, new_from: u32) -> R<Vec<i64>> {
    let role: String = conn.query_row("SELECT role FROM folders WHERE id=?1", [fid], |r| r.get(0)).map_err(err)?;
    let own_sent = role == "sent" && is_outlook(acc);
    let mut new = vec![];
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate).map_err(err)?;
    for f in fetched.iter() {
        let uid = f.uid.unwrap_or(0) as i64;
        let Some(header) = f.header() else { continue };
        if tx.query_row("SELECT 1 FROM messages WHERE folder_id=?1 AND remote_uid=?2", params![fid, uid], |_| Ok(())).optional().map_err(err)?.is_some() {
            continue;
        }
        let Some(mut nm) = parse_raw(header, fid, acc.id) else { continue };
        nm.remote_uid = uid;
        for fl in f.flags() {
            match fl {
                imap::types::Flag::Seen => nm.read = true,
                imap::types::Flag::Flagged => nm.starred = true,
                _ => {}
            }
        }
        // a message we moved here ourselves: just remember its new number
        if !nm.message_id.is_empty() {
            let mine: Option<i64> = tx
                .query_row(
                    "SELECT id FROM messages WHERE folder_id=?1 AND message_id=?2 AND remote_uid=0",
                    params![fid, nm.message_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?;
            if let Some(d) = mine {
                tx.execute("UPDATE messages SET remote_uid=?2 WHERE id=?1", params![d, uid]).map_err(err)?;
                continue;
            }
        }
        if own_sent && adopt_sent(&tx, fid, &nm.message_id, &nm.subject, nm.date, uid)?.is_some() {
            continue;
        }
        let unread = !nm.read;
        let id = db::insert_message(&tx, &nm)?;
        // tags live here only: the copy in another folder already has them
        if !nm.message_id.is_empty() {
            tx.execute(
                "UPDATE messages SET tags=COALESCE((SELECT o.tags FROM messages o WHERE o.message_id=messages.message_id AND o.account_id=messages.account_id AND o.id<>messages.id AND o.tags<>'' LIMIT 1), tags) WHERE id=?1 AND tags=''",
                [id],
            )
            .map_err(err)?;
        }
        if crate::setsync::is_ours(&nm.message_id) {
            // Gmail lists the synced settings in All Mail too: counted, never shown or downloaded
            tx.execute("UPDATE messages SET snooze_until=?2, is_read=1, body_state=1 WHERE id=?1", params![id, crate::setsync::HIDDEN]).map_err(err)?;
            continue;
        }
        let size = f.size.unwrap_or(0) as i64;
        let multipart_mixed = String::from_utf8_lossy(header).to_ascii_lowercase().contains("multipart/mixed");
        tx.execute(
            "UPDATE messages SET body_state=0, size=MAX(size, ?2), has_attachments=?3 WHERE id=?1",
            params![id, size, multipart_mixed as i64],
        )
        .map_err(err)?;
        // only mail that arrived since the last check is "new"; not the history download
        if unread && uid as u32 >= new_from {
            crate::watch::mark(&tx, id)?;
            new.push(id);
        }
    }
    tx.commit().map_err(err)?;
    Ok(new)
}

/// Brings one folder in line with the server:
/// new mail (headers first, newest first, the whole history over a few rounds),
/// mail deleted or moved away on the server, and read / star changes made elsewhere.
fn sync_folder(conn: &Connection, acc: &Account, s: &mut ImapSession, fid: i64, path: &str) -> R<FolderSync> {
    let mbox = s.select(path).map_err(err)?;
    let validity = mbox.uid_validity.unwrap_or(0) as i64;
    let uid_next = mbox.uid_next.unwrap_or(0) as i64;
    let server_modseq = mbox.highest_mod_seq.unwrap_or(0) as i64;
    let (old_validity, old_next, old_modseq, complete): (i64, i64, i64, bool) = conn
        .query_row("SELECT uid_validity, uid_next, modseq, complete FROM folders WHERE id=?1", [fid], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0))
        })
        .map_err(err)?;
    let mut res = FolderSync { new_unread: vec![], changed: false, more: false };

    // the server renumbered the folder: start it over
    if old_validity != 0 && old_validity != validity {
        conn.execute("DELETE FROM messages WHERE folder_id=?1 AND remote_uid>0", [fid]).map_err(err)?;
        conn.execute("UPDATE folders SET uid_validity=?2, uid_next=0, modseq=0, complete=0, last_uid=0 WHERE id=?1", params![fid, validity])
            .map_err(err)?;
        return sync_folder(conn, acc, s, fid, path).map(|mut r| {
            r.changed = true;
            r
        });
    }

    let local: std::collections::HashMap<u32, (i64, bool, bool)> = {
        let mut st = conn.prepare("SELECT remote_uid, id, is_read, starred FROM messages WHERE folder_id=?1 AND remote_uid>0").map_err(err)?;
        let v = st
            .query_map([fid], |r| Ok((r.get::<_, i64>(0)? as u32, (r.get(1)?, r.get::<_, i64>(2)? != 0, r.get::<_, i64>(3)? != 0))))
            .map_err(err)?
            .flatten()
            .collect();
        v
    };

    // same message count and nothing new since last time: skip the full listing
    let unchanged_list = complete && uid_next == old_next && local.len() as u32 == mbox.exists;
    if !unchanged_list && mbox.exists > 0 {
        let server: std::collections::HashSet<u32> = s.uid_search("ALL").map_err(err)?;
        // gone from the server (deleted or moved in another app)
        let gone: Vec<i64> = local.iter().filter(|(u, _)| !server.contains(u)).map(|(_, v)| v.0).collect();
        if !gone.is_empty() {
            let tx = conn.unchecked_transaction().map_err(err)?;
            for id in &gone {
                tx.execute("DELETE FROM messages WHERE id=?1", [id]).map_err(err)?;
            }
            tx.commit().map_err(err)?;
            res.changed = true;
        }
        // new on the server, newest first
        let mut missing: Vec<u32> = server.iter().filter(|u| !local.contains_key(u)).copied().collect();
        missing.sort_unstable_by(|a, b| b.cmp(a));
        if missing.len() > HEADERS_PER_ROUND {
            res.more = true;
            missing.truncate(HEADERS_PER_ROUND);
        }
        // never synced by this engine yet (a new account, or mail from before 0.4): no notifications
        let first_fill = old_next == 0;
        for chunk in missing.chunks(100) {
            let set = chunk.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
            let fetched = s.uid_fetch(&set, HEADERS).map_err(err)?;
            res.new_unread.extend(store_headers(conn, acc, fid, &fetched, if first_fill { u32::MAX } else { old_next.max(1) as u32 })?);
            res.changed = true;
        }
    } else if mbox.exists == 0 && !local.is_empty() {
        conn.execute("DELETE FROM messages WHERE folder_id=?1 AND remote_uid>0", [fid]).map_err(err)?;
        res.changed = true;
    }

    // read / star made on another device
    let need_flags = !local.is_empty() && (server_modseq == 0 || server_modseq != old_modseq);
    if need_flags {
        let query = if server_modseq > 0 && old_modseq > 0 {
            format!("(UID FLAGS) (CHANGEDSINCE {old_modseq})")
        } else {
            "(UID FLAGS)".into()
        };
        let fetched = s.uid_fetch("1:*", &query).map_err(err)?;
        let tx = conn.unchecked_transaction().map_err(err)?;
        for f in fetched.iter() {
            let Some(uid) = f.uid else { continue };
            let Some(&(id, was_read, was_star)) = local.get(&uid) else { continue };
            let read = f.flags().iter().any(|x| matches!(x, imap::types::Flag::Seen));
            let star = f.flags().iter().any(|x| matches!(x, imap::types::Flag::Flagged));
            if read != was_read || star != was_star {
                tx.execute("UPDATE messages SET is_read=?2, starred=?3 WHERE id=?1", params![id, read as i64, star as i64]).map_err(err)?;
                res.changed = true;
            }
        }
        tx.commit().map_err(err)?;
    }

    conn.execute(
        "UPDATE folders SET uid_validity=?2, uid_next=?3, modseq=?4, complete=?5, last_uid=MAX(last_uid, ?3 - 1) WHERE id=?1",
        params![fid, validity, uid_next, server_modseq, (!res.more) as i64],
    )
    .map_err(err)?;
    if path.eq_ignore_ascii_case("INBOX") && acc.focused {
        match crate::focused::sync(conn, acc, fid) {
            Ok(n) if n > 0 => res.changed = true,
            Ok(_) => {}
            Err(e) => eprintln!("focused inbox: {e}"),
        }
    }
    // four searches through the whole Inbox: only when something in it is different
    if path.eq_ignore_ascii_case("INBOX") && is_gmail(acc) && (res.changed || server_modseq == 0 || server_modseq != old_modseq) {
        if let Err(e) = gmail_categories(conn, s, fid) {
            eprintln!("gmail categories: {e}");
        }
    }
    if is_gmail(acc) {
        match gmail_threads(conn, s, fid) {
            Ok(n) if n > 0 => {
                if db::apply_gmail_threads(conn, acc.id).unwrap_or(0) > 0 {
                    res.changed = true;
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("gmail threads: {e}"),
        }
    }
    Ok(res)
}

/// Gmail's own conversation number (X-GM-THRID) for the emails of the selected folder
/// that don't have one yet, so Tamurt groups conversations exactly like Gmail.
fn gmail_threads(conn: &Connection, s: &mut ImapSession, fid: i64) -> R<usize> {
    let uids: Vec<i64> = {
        let mut st = conn.prepare("SELECT remote_uid FROM messages WHERE folder_id=?1 AND remote_uid>0 AND gm_thrid=0").map_err(err)?;
        let v = st.query_map([fid], |r| r.get(0)).map_err(err)?.flatten().collect();
        v
    };
    let mut n = 0;
    for chunk in uids.chunks(2000) {
        let raw = s.run_command_and_read_response(format!("UID FETCH {} (UID X-GM-THRID)", uid_ranges(chunk))).map_err(err)?;
        let pairs = parse_gm_thrids(&raw);
        let tx = conn.unchecked_transaction().map_err(err)?;
        for (uid, thr) in pairs {
            n += tx
                .execute("UPDATE messages SET gm_thrid=?3 WHERE folder_id=?1 AND remote_uid=?2 AND gm_thrid<>?3", params![fid, uid as i64, thr as i64])
                .map_err(err)?;
        }
        tx.commit().map_err(err)?;
    }
    Ok(n)
}

/// "1,2,3,7,8" -> "1:3,7:8"
fn uid_ranges(uids: &[i64]) -> String {
    let mut v = uids.to_vec();
    v.sort_unstable();
    v.dedup();
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < v.len() {
        let mut j = i;
        while j + 1 < v.len() && v[j + 1] == v[j] + 1 {
            j += 1;
        }
        out.push(if i == j { v[i].to_string() } else { format!("{}:{}", v[i], v[j]) });
        i = j + 1;
    }
    out.join(",")
}

/// Reads (UID, X-GM-THRID) pairs from raw FETCH lines, whatever order the items come in.
pub fn parse_gm_thrids(raw: &[u8]) -> Vec<(u32, u64)> {
    let text = String::from_utf8_lossy(raw);
    let num_after = |line: &str, key: &str| -> Option<u64> {
        let up = line.to_ascii_uppercase();
        let at = up.find(key)? + key.len();
        line[at..].trim_start().split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
    };
    text.lines()
        .filter(|l| l.starts_with("* ") && l.to_ascii_uppercase().contains(" FETCH "))
        .filter_map(|l| Some((num_after(l, "UID ")? as u32, num_after(l, "X-GM-THRID ")?)))
        .collect()
}

/// Downloads the full text of messages that so far only have headers:
/// Inbox first, newest first. Returns how many were filled and whether more wait.
fn fetch_bodies(conn: &Connection, acc: &Account, s: &mut ImapSession, budget: usize) -> R<(usize, bool)> {
    let rows: Vec<(i64, i64, String)> = {
        let mut st = conn
            .prepare(
                "SELECT m.id, m.remote_uid, f.remote_path FROM messages m JOIN folders f ON f.id=m.folder_id
                 WHERE m.account_id=?1 AND m.body_state=0 AND m.remote_uid>0 AND f.remote_path<>'' AND m.date>=?3
                 ORDER BY CASE f.role WHEN 'inbox' THEN 0 WHEN 'sent' THEN 1 WHEN 'drafts' THEN 2 WHEN 'archive' THEN 4 ELSE 3 END, m.date DESC
                 LIMIT ?2",
            )
            .map_err(err)?;
        // whole emails are kept automatically for the last N days (setting sync.bodyDays, default 90,
        // 0 = all); older ones download when opened, so a big account does not fill the disk
        let days = db::get_setting(conn, "sync.bodyDays").and_then(|v| v.as_i64()).unwrap_or(90);
        let since = if days <= 0 { 0 } else { db::now_ms() - days * 86_400_000 };
        let v = st
            .query_map(params![acc.id, budget as i64 + 1, since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(err)?
            .flatten()
            .collect();
        v
    };
    let more = rows.len() > budget;
    let mut by_folder: std::collections::BTreeMap<String, Vec<(i64, i64)>> = Default::default();
    for (id, uid, path) in rows.into_iter().take(budget) {
        by_folder.entry(path).or_default().push((id, uid));
    }
    let mut filled = 0;
    let started = std::time::Instant::now();
    let mut stopped_early = false;
    'folders: for (path, list) in by_folder {
        s.select(&path).map_err(err)?;
        for chunk in list.chunks(25) {
            if started.elapsed() > BODY_TIME_PER_ROUND {
                stopped_early = true;
                break 'folders;
            }
            filled += fill_bodies(conn, acc, s, chunk)?;
        }
    }
    Ok((filled, more || stopped_early))
}

fn fill_bodies(conn: &Connection, acc: &Account, s: &mut ImapSession, list: &[(i64, i64)]) -> R<usize> {
    let set = list.iter().map(|(_, u)| u.to_string()).collect::<Vec<_>>().join(",");
    let fetched = s.uid_fetch(&set, "(UID BODY.PEEK[])").map_err(err)?;
    let mut n = 0;
    for f in fetched.iter() {
        let Some(uid) = f.uid else { continue };
        let Some(&(id, _)) = list.iter().find(|(_, u)| *u == uid as i64) else { continue };
        let Some(body) = f.body() else { continue };
        let Some(nm) = parse_raw(body, 0, acc.id) else { continue };
        db::fill_body(conn, id, &nm)?;
        n += 1;
    }
    Ok(n)
}

/// Downloads one message right now (it was opened before the background download reached it).
/// `progress` hears how many bytes of how many have come.
pub fn fetch_body_now(conn: &Connection, acc: &Account, id: i64, progress: std::rc::Rc<dyn Fn(i64, i64)>) -> R<()> {
    let (uid, path): (i64, String) = conn
        .query_row(
            "SELECT m.remote_uid, f.remote_path FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(err)?;
    if uid <= 0 || path.is_empty() {
        return Ok(());
    }
    // opened twice, or the list changed while it was coming in: one download, and the others wait for it
    let turn = {
        let mut m = DOWNLOADS.lock().map_err(err)?;
        m.get_or_insert_with(Default::default).entry(id).or_default().clone()
    };
    let _turn = turn.lock().map_err(err)?;
    let here = |c: &Connection| c.query_row("SELECT body_state<>0 FROM messages WHERE id=?1", [id], |r| r.get::<_, bool>(0)).map_err(err);
    if here(conn)? {
        return Ok(());
    }
    if crate::graphmail::is_graph(acc) {
        crate::graphmail::fetch_now(conn, acc, id, uid)?;
        if let Ok(mut m) = DOWNLOADS.lock() {
            m.get_or_insert_with(Default::default).remove(&id);
        }
        return Ok(());
    }
    let size: i64 = conn.query_row("SELECT size FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
    let mut s = imap_connect(conn, acc)?;
    s.select(&path).map_err(err)?;
    if size > LARGE {
        // in one go: asking for a large email piece by piece makes the server prepare all of it
        // again for every piece (20 MB from Gmail took over two minutes that way)
        progress(0, size);
        let got = metered(size, &progress, || s.uid_fetch(uid.to_string(), "(UID BODY.PEEK[])")).map_err(err)?;
        let raw = got.iter().find_map(|f| f.body()).unwrap_or(&[]);
        if raw.is_empty() {
            return Err("The mail server didn't send this email. It may have been deleted or moved.".into());
        }
        progress(size, size);
        db::fill_body(conn, id, &parse_raw(raw, 0, acc.id).ok_or("This email could not be read.")?)?;
    } else {
        fill_bodies(conn, acc, &mut s, &[(id, uid)])?;
    }
    let _ = s.logout();
    if let Ok(mut m) = DOWNLOADS.lock() {
        m.get_or_insert_with(Default::default).remove(&id);
    }
    Ok(())
}

/// Downloads a handful of emails over one connection per folder.
pub fn download_bodies(conn: &Connection, ids: &[i64]) -> R<()> {
    let mut by: std::collections::BTreeMap<(i64, String), Vec<(i64, i64)>> = Default::default();
    for id in ids {
        let row = conn.query_row(
            "SELECT m.account_id, f.remote_path, m.remote_uid, m.size FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.id=?1 AND m.body_state=0",
            [id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)),
        );
        let Ok((acc, path, uid, size)) = row else { continue };
        if uid <= 0 || path.is_empty() {
            continue;
        }
        if size > LARGE {
            fetch_body_now(conn, &db::account(conn, acc)?, *id, std::rc::Rc::new(|_, _| {}))?;
        } else {
            by.entry((acc, path)).or_default().push((*id, uid));
        }
    }
    for ((acc, path), list) in by {
        let acc = db::account(conn, acc)?;
        if crate::graphmail::is_graph(&acc) {
            crate::graphmail::fetch_many(conn, &acc, &list)?;
            continue;
        }
        let mut s = imap_connect(conn, &acc)?;
        s.select(&path).map_err(err)?;
        fill_bodies(conn, &acc, &mut s, &list)?;
        let _ = s.logout();
    }
    Ok(())
}

/// Emails above this size are downloaded in pieces of it.
const LARGE: i64 = 1_000_000;
type Turns = std::collections::HashMap<i64, std::sync::Arc<std::sync::Mutex<()>>>;
static DOWNLOADS: std::sync::Mutex<Option<Turns>> = std::sync::Mutex::new(None);

/// What the connection listening to an Inbox has to say.
pub enum News {
    /// new unread emails, saved and ready to be announced
    Mail(Vec<i64>),
    /// the list looks different
    Redraw,
    /// something was read, moved or deleted elsewhere: look at the Inbox again
    Else,
}

/// Emails up to this size come with their text before they are announced.
const WITH_TEXT: i64 = 400_000;
/// How long one IDLE lasts before the server is asked whether anything was missed.
const TURN: Duration = Duration::from_secs(if cfg!(target_os = "android") { 120 } else { 60 });

/// How often a server is asked itself while it is listened to. Gmail has a new email within a
/// second or two, but says so 5 to 20 seconds later; every other server says it at once. A phone
/// asks only while its screen is on, so that a sleeping one can sleep.
fn asks(acc: &Account) -> Option<Duration> {
    #[cfg(test)]
    if DEAF.with(|d| d.get()) {
        return Some(Duration::from_secs(1));
    }
    #[cfg(target_os = "android")]
    if !crate::android::in_use() {
        return None;
    }
    is_gmail(acc).then_some(Duration::from_secs(4))
}

#[cfg(test)]
thread_local! {
    /// A server that never mentions new mail, for the tests.
    pub static DEAF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Listens to an account's Inbox over one connection until it is stopped or cut, and brings in
/// what arrives over that same connection.
pub fn watch_inbox(conn: &Connection, acc: &Account, stop: &dyn Fn() -> bool, tell: &mut dyn FnMut(News)) -> R<()> {
    let generation = wake_generation();
    let over = || stop() || wake_generation() != generation;
    if crate::graphmail::is_graph(acc) {
        while !over() {
            if crate::graphmail::wait(conn, acc, Duration::from_secs(600), &over)? && !stop() {
                let inc = imap_sync_inbox(conn, acc)?;
                for id in &inc.ids {
                    crate::watch::mark(conn, *id)?;
                }
                let quiet = inc.ids.is_empty();
                if !quiet {
                    tell(News::Mail(inc.ids));
                } else if !inc.changed.is_empty() {
                    tell(News::Redraw);
                }
                if quiet {
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
        return Ok(());
    }
    // the first round fills a new account; from then on there is a "new since"
    let place = || {
        conn.query_row("SELECT id, uid_validity, uid_next FROM folders WHERE account_id=?1 AND upper(remote_path)='INBOX'", [acc.id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        })
        .optional()
        .map(|p| p.filter(|p| p.2 > 0))
        .map_err(err)
    };
    let (fid, validity, next) = loop {
        if let Some(p) = place()? {
            break p;
        }
        if over() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(2));
    };
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 32);
    let slot = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (mut s, handle) = imap_connect_kept(conn, acc)?;
    if let (Some(h), Ok(mut w)) = (handle, waiting().lock()) {
        w.insert(slot, h);
    }
    let r = watch_on(conn, acc, &mut s, (fid, validity, next as u32), &over, tell);
    if let Ok(mut w) = waiting().lock() {
        w.remove(&slot);
    }
    if wake_generation() != generation {
        // cut on purpose (the computer woke up, or mail was asked for): connect again now
        return Ok(());
    }
    let _ = s.logout();
    r
}

fn watch_on(conn: &Connection, acc: &Account, s: &mut ImapSession, (fid, validity, next): (i64, i64, u32), over: &dyn Fn() -> bool, tell: &mut dyn FnMut(News)) -> R<()> {
    use imap::extensions::idle::WaitOutcome;
    use imap::types::UnsolicitedResponse as U;
    let push = s.capabilities().map_err(err)?.has_str("IDLE");
    let mbox = s.select("INBOX").map_err(err)?;
    if validity != 0 && mbox.uid_validity.unwrap_or(0) as i64 != validity {
        // the server renumbered the folder: the next round starts it over
        tell(News::Else);
        std::thread::sleep(Duration::from_secs(5));
        return Ok(());
    }
    let mut since = next;
    let ask = |s: &mut ImapSession| s.status("INBOX", "(MESSAGES UNSEEN UIDNEXT)").ok().map(|m| (m.exists, m.unseen, m.uid_next.unwrap_or(0)));
    let count = |s: &mut ImapSession| ask(s).map(|m| (m.0, m.1));
    let mut stood = count(s);
    let mut pushed = false;
    // read or deleted elsewhere while this line was down
    if stood.is_some_and(|now| last_count(acc, now).is_some_and(|was| was != now)) {
        tell(News::Else);
    }
    loop {
        take_new(conn, acc, s, fid, &mut since, pushed, tell)?;
        pushed = false;
        let mut other = false;
        if push {
            // what the server said between two waits counts too
            let (new, old) = (std::cell::Cell::new(false), std::cell::Cell::new(false));
            let hear = |r: &U| match r {
                U::Exists(_) => new.set(true),
                U::Expunge(_) | U::Fetch { .. } | U::Vanished { .. } => old.set(true),
                _ => {}
            };
            s.take_all_unsolicited().for_each(|r| hear(&r));
            let (began, nudged) = (std::time::Instant::now(), nudges());
            while !new.get() && !old.get() {
                let every = asks(acc);
                let outcome = s
                    .idle()
                    .timeout(every.unwrap_or(TURN))
                    .keepalive(false)
                    .wait_while(|r| {
                        #[cfg(test)]
                        if DEAF.with(|d| d.get()) {
                            return true;
                        }
                        let more = !matches!(r, U::Exists(_) | U::Expunge(_) | U::Fetch { .. } | U::Vanished { .. });
                        hear(&r);
                        more
                    })
                    .map_err(err)?;
                if every.is_some() && outcome == WaitOutcome::TimedOut && nudged == nudges() && began.elapsed() < TURN {
                    // a short question in between: are there new numbers, or did something go?
                    if over() {
                        return Ok(());
                    }
                    let Some(now) = ask(s) else { break };
                    if now.2 > since {
                        // looked at afresh: the view this connection has may be as late as the signal
                        s.select("INBOX").map_err(err)?;
                        s.take_all_unsolicited().for_each(drop);
                        take_new(conn, acc, s, fid, &mut since, false, tell)?;
                        // one that a filter on the server took away at once isn't asked for again
                        since = since.max(now.2);
                        stood = count(s);
                        last_count(acc, stood.unwrap_or(UNKNOWN));
                    } else if stood.is_some_and(|w| w != (now.0, now.1)) {
                        stood = Some((now.0, now.1));
                        last_count(acc, (now.0, now.1));
                        tell(News::Else);
                    }
                    continue;
                }
                // a sleeping phone has only a moment: hold on to it until the email is announced
                #[cfg(target_os = "android")]
                crate::android::stay_awake(if outcome == WaitOutcome::MailboxChanged { 45_000 } else { 15_000 });
                if outcome == WaitOutcome::TimedOut {
                    // the server's "new mail" line can come just as a turn ends, and is lost then
                    // (Gmail is also sometimes late with it)
                    s.noop().map_err(err)?;
                }
                s.take_all_unsolicited().for_each(|r| hear(&r));
                break;
            }
            (pushed, other) = (new.get(), old.get());
        } else {
            // no push on this server: a short question twice a minute
            for _ in 0..30 {
                std::thread::sleep(Duration::from_secs(1));
                if over() {
                    return Ok(());
                }
            }
            s.noop().map_err(err)?;
        }
        if over() {
            if other {
                tell(News::Else); // heard, so it is told, also when the line is given up now
            }
            return Ok(());
        }
        // Gmail mentions what was read or deleted elsewhere only minutes later: the numbers know
        if pushed {
            stood = None;
            last_count(acc, UNKNOWN);
        } else {
            let now = count(s);
            other |= stood.is_some() && now.is_some() && now != stood;
            stood = now;
        }
        if let Some(now) = stood {
            last_count(acc, now);
        }
        if other {
            tell(News::Else);
        }
    }
}

/// New mail came in and nobody counted since: whatever a new line finds, it looks.
const UNKNOWN: (u32, Option<u32>) = (u32::MAX, None);

/// Remembers how many emails, and how many unread, an Inbox had; gives what it was before.
fn last_count(acc: &Account, now: (u32, Option<u32>)) -> Option<(u32, Option<u32>)> {
    type Counts = std::collections::HashMap<(i64, String), (u32, Option<u32>)>;
    static LAST: std::sync::Mutex<Option<Counts>> = std::sync::Mutex::new(None);
    LAST.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert((acc.id, acc.email.clone()), now)
}

/// Saves and announces what came into the Inbox from number `since` on. `pushed`: the server
/// has just said that there is something, so it is fetched without asking first.
fn take_new(conn: &Connection, acc: &Account, s: &mut ImapSession, fid: i64, since: &mut u32, pushed: bool, tell: &mut dyn FnMut(News)) -> R<()> {
    let mut set = format!("{since}:*");
    if !pushed {
        // "n:*" always matches the newest message, so look for numbers that are really new
        let mut uids: Vec<u32> = s.uid_search(format!("UID {set}")).map_err(err)?.into_iter().filter(|u| u >= since).collect();
        if uids.is_empty() {
            // one whose text or filters failed before gets another chance
            tell(News::Mail(vec![]));
            return Ok(());
        }
        uids.sort_unstable();
        if uids.len() > 300 {
            // back after a long time: the round through the folders does it in pieces
            *since = uids[uids.len() - 1] + 1;
            tell(News::Else);
            return Ok(());
        }
        set = uid_ranges(&uids.iter().map(|u| *u as i64).collect::<Vec<_>>());
    }
    let fetched = s.uid_fetch(&set, HEADERS).map_err(err)?;
    let from = *since;
    let Some(last) = fetched.iter().filter_map(|f| f.uid).filter(|u| *u >= from).max() else { return Ok(()) };
    let ids = store_headers(conn, acc, fid, &fetched, from)?;
    *since = last + 1;
    drop(fetched);
    if ids.is_empty() {
        tell(News::Redraw);
        return Ok(());
    }
    // from here on nothing may keep the notification from coming
    let rows: Vec<(i64, i64, i64)> = ids
        .iter()
        .filter_map(|id| conn.query_row("SELECT id, remote_uid, size FROM messages WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).ok())
        .collect();
    let small: Vec<(i64, i64)> = rows.iter().filter(|r| r.2 <= WITH_TEXT).map(|r| (r.0, r.1)).collect();
    let mut broken = None;
    if !small.is_empty() {
        broken = fill_bodies(conn, acc, s, &small).err();
    }
    if is_gmail(acc) && broken.is_none() {
        broken = gmail_tabs_of(conn, s, &rows.iter().map(|r| (r.0, r.1)).collect::<Vec<_>>()).err();
    }
    if acc.focused {
        if let Err(e) = crate::focused::sync(conn, acc, fid) {
            eprintln!("focused inbox: {e}");
        }
    }
    tell(News::Mail(ids));
    if let Some(e) = broken {
        return Err(e);
    }
    if is_gmail(acc) && gmail_threads(conn, s, fid)? > 0 && db::apply_gmail_threads(conn, acc.id).unwrap_or(0) > 0 {
        tell(News::Redraw);
    }
    Ok(())
}

/// The tab Gmail put these new emails in: usually Primary, which one question settles.
fn gmail_tabs_of(conn: &Connection, s: &mut ImapSession, list: &[(i64, i64)]) -> R<()> {
    let set = uid_ranges(&list.iter().map(|r| r.1).collect::<Vec<_>>());
    let mut left: Vec<(i64, i64)> = list.to_vec();
    for cat in ["primary", "updates", "promotions", "social", "forums"] {
        if left.is_empty() {
            break;
        }
        let there = s.uid_search(format!("UID {set} X-GM-RAW \"category:{cat}\"")).map_err(err)?;
        for (id, _) in left.iter().filter(|(_, u)| there.contains(&(*u as u32))) {
            conn.execute("UPDATE messages SET category=?2 WHERE id=?1", params![id, cat]).map_err(err)?;
        }
        left.retain(|(_, u)| !there.contains(&(*u as u32)));
    }
    Ok(())
}

/// Waits on the Inbox for new mail (IMAP IDLE) up to `max`.
/// Returns true when the server reported a change, false on timeout.
#[cfg(test)]
pub fn imap_idle_inbox(conn: &Connection, acc: &Account, max: Duration, stop: &dyn Fn() -> bool) -> R<bool> {
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::wait(conn, acc, max, stop);
    }
    // where the Inbox stood at its last check
    let seen: i64 = conn
        .query_row("SELECT uid_next FROM folders WHERE account_id=?1 AND upper(remote_path)='INBOX'", [acc.id], |r| r.get(0))
        .unwrap_or(0);
    imap_idle(conn, acc, "INBOX", seen as u32, max, stop)
}

/// The same for any folder. `seen` is its UIDNEXT at the last check (0: not known): what came in
/// between that check and now is news too, and the server would never mention it again.
pub fn imap_idle(conn: &Connection, acc: &Account, path: &str, seen: u32, max: Duration, stop: &dyn Fn() -> bool) -> R<bool> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let slot = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let generation = wake_generation();
    let (mut s, handle) = imap_connect_kept(conn, acc)?;
    if let (Some(h), Ok(mut w)) = (handle, waiting().lock()) {
        w.insert(slot, h);
    }
    let r = idle_on(&mut s, path, seen, max, &|| stop() || wake_generation() != generation);
    if let Ok(mut w) = waiting().lock() {
        w.remove(&slot);
    }
    if r.is_err() && wake_generation() != generation {
        // cut on purpose (the computer woke up): not a failure, check again now
        return Ok(true);
    }
    r
}

fn idle_on(s: &mut ImapSession, path: &str, seen: u32, max: Duration, stop: &dyn Fn() -> bool) -> R<bool> {
    let caps = s.capabilities().map_err(err)?;
    if !caps.has_str("IDLE") {
        drop(caps);
        let _ = s.logout();
        // no push on this server: just wait for the next check
        let end = std::time::Instant::now() + max;
        while std::time::Instant::now() < end && !stop() {
            std::thread::sleep(Duration::from_secs(2));
        }
        return Ok(false);
    }
    drop(caps);
    let next = s.select(path).map_err(err)?.uid_next.unwrap_or(0);
    if seen > 0 && next > seen && s.uid_search(format!("UID {seen}:*")).map_err(err)?.iter().any(|&u| u >= seen) {
        let _ = s.logout();
        return Ok(true);
    }
    let started = std::time::Instant::now();
    let mut changed = false;
    // short IDLE turns so a stop request or the time limit is noticed, and a connection
    // that died quietly is found within about two minutes
    while !changed && !stop() && started.elapsed() < max {
        let turn = (max - started.elapsed()).min(Duration::from_secs(60));
        let outcome = s
            .idle()
            .timeout(turn)
            .keepalive(false)
            .wait_while(|r| {
                use imap::types::UnsolicitedResponse as U;
                !matches!(r, U::Exists(_) | U::Expunge(_) | U::Fetch { .. } | U::Vanished { .. })
            })
            .map_err(err)?;
        if matches!(outcome, imap::extensions::idle::WaitOutcome::MailboxChanged) {
            changed = true;
        } else {
            // the server's "new mail" line can come just as a turn ends, and is lost then
            // (Gmail is also sometimes late with it): ask whether anything newer came in
            changed = inbox_grew(s, next)?;
        }
    }
    let _ = s.logout();
    Ok(changed)
}

/// True when the selected mailbox got mail since `next` (its UIDNEXT then), or the server
/// mentioned new or removed mail on the way.
fn inbox_grew(s: &mut ImapSession, next: u32) -> R<bool> {
    use imap::types::UnsolicitedResponse as U;
    s.noop().map_err(err)?;
    let told = s.take_all_unsolicited().any(|r| matches!(r, U::Exists(_) | U::Expunge(_) | U::Vanished { .. }));
    if told || next == 0 {
        return Ok(told);
    }
    // "n:*" always matches the newest message, so look for a UID that is really new
    Ok(s.uid_search(format!("UID {next}:*")).map_err(err)?.iter().any(|&u| u >= next))
}

#[cfg(test)]
pub fn inbox_grew_for_test(s: &mut ImapSession, next: u32) -> R<bool> {
    inbox_grew(s, next)
}

pub fn is_gmail(acc: &Account) -> bool {
    let h = acc.in_host.to_ascii_lowercase();
    h == "imap.gmail.com" || h == "imap.googlemail.com"
}

/// Uses the tabs Gmail itself picked (Promotions, Social, ...) for the Inbox.
/// Gmail answers its own search words over IMAP through X-GM-RAW.
fn gmail_categories(conn: &Connection, s: &mut ImapSession, fid: i64) -> R<()> {
    let mut found: Vec<(&str, std::collections::HashSet<u32>)> = vec![];
    for cat in ["promotions", "social", "updates", "forums"] {
        let uids = s.uid_search(format!("X-GM-RAW \"category:{cat}\"")).map_err(err)?;
        found.push((cat, uids));
    }
    let rows: Vec<(i64, i64)> = {
        let mut st = conn.prepare("SELECT id, remote_uid FROM messages WHERE folder_id=?1 AND remote_uid>0").map_err(err)?;
        let it = st.query_map([fid], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        it.filter_map(Result::ok).collect()
    };
    let tx = conn.unchecked_transaction().map_err(err)?;
    for (id, uid) in rows {
        let cat = found.iter().find(|(_, set)| set.contains(&(uid as u32))).map(|(c, _)| *c).unwrap_or("primary");
        tx.execute("UPDATE messages SET category=?2 WHERE id=?1 AND category<>?2", params![id, cat]).map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(())
}

fn uid_set(uids: &[i64]) -> String {
    uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",")
}

/// Removes messages marked deleted: only ours when the server can (UIDPLUS),
/// so other apps' pending deletions are left alone.
fn expunge_uids(s: &mut ImapSession, set: &str, uidplus: bool) -> R<()> {
    if uidplus {
        s.uid_expunge(set).map_err(err)?;
    } else {
        s.expunge().map_err(err)?;
    }
    Ok(())
}

/// Pushes a flag change or deletion for messages to the IMAP server (best effort).
pub fn imap_push(conn: &Connection, acc: &Account, items: &[(String, i64)], op: &str) -> R<()> {
    if items.is_empty() {
        return Ok(());
    }
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::push(conn, acc, items, op);
    }
    let mut s = imap_connect(conn, acc)?;
    let uidplus = s.capabilities().map(|c| c.has_str("UIDPLUS")).unwrap_or(false);
    let mut by_folder: std::collections::BTreeMap<String, Vec<i64>> = Default::default();
    for (p, u) in items {
        if !p.is_empty() && *u != 0 {
            by_folder.entry(p.clone()).or_default().push(*u);
        }
    }
    for (path, uids) in by_folder {
        s.select(&path).map_err(err)?;
        let uids = resolve_uids(conn, &mut s, &uids);
        if uids.is_empty() {
            continue;
        }
        let set = uid_set(&uids);
        let q = match op {
            "read" => "+FLAGS.SILENT (\\Seen)",
            "unread" => "-FLAGS.SILENT (\\Seen)",
            "star" => "+FLAGS.SILENT (\\Flagged)",
            "unstar" => "-FLAGS.SILENT (\\Flagged)",
            "delete" => "+FLAGS.SILENT (\\Deleted)",
            _ => continue,
        };
        s.uid_store(&set, q).map_err(err)?;
        if op == "delete" {
            expunge_uids(&mut s, &set, uidplus)?;
        }
    }
    let _ = s.logout();
    Ok(())
}

/// Turns "not known yet" numbers (minus the local id) into server numbers, by Message-ID,
/// in the folder that is selected. Emails the server doesn't have are left out.
fn resolve_uids(conn: &Connection, s: &mut ImapSession, uids: &[i64]) -> Vec<i64> {
    let mut out = vec![];
    for &u in uids {
        if u > 0 {
            out.push(u);
            continue;
        }
        let Ok(mid) = conn.query_row("SELECT message_id FROM messages WHERE id=?1", [-u], |r| r.get::<_, String>(0)) else { continue };
        let mid = mid.replace('"', "");
        if mid.is_empty() {
            continue;
        }
        if let Ok(found) = s.uid_search(format!("HEADER Message-ID \"{mid}\"")) {
            out.extend(found.into_iter().map(i64::from));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Moves messages to another folder on the IMAP server.
/// Uses MOVE when the server has it, else COPY then delete from the source.
pub fn imap_move(conn: &Connection, acc: &Account, items: &[(String, i64)], dest: &str) -> R<()> {
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::move_to(conn, acc, items, dest);
    }
    if items.is_empty() || dest.is_empty() {
        return Ok(());
    }
    let mut s = imap_connect(conn, acc)?;
    let (has_move, uidplus) = s
        .capabilities()
        .map(|c| (c.has_str("MOVE"), c.has_str("UIDPLUS")))
        .unwrap_or((false, false));
    let mut by_folder: std::collections::BTreeMap<String, Vec<i64>> = Default::default();
    for (p, u) in items {
        if !p.is_empty() && *u != 0 && p != dest {
            by_folder.entry(p.clone()).or_default().push(*u);
        }
    }
    for (path, uids) in by_folder {
        s.select(&path).map_err(err)?;
        let uids = resolve_uids(conn, &mut s, &uids);
        if uids.is_empty() {
            continue;
        }
        let set = uid_set(&uids);
        if has_move {
            s.uid_mv(&set, dest).map_err(err)?;
        } else {
            s.uid_copy(&set, dest).map_err(err)?;
            s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)").map_err(err)?;
            expunge_uids(&mut s, &set, uidplus)?;
        }
    }
    let _ = s.logout();
    Ok(())
}

/// Copies messages to another folder of the same account on the server.
pub fn imap_copy(conn: &Connection, acc: &Account, items: &[(String, i64)], dest: &str) -> R<()> {
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::copy_to(conn, acc, items, dest);
    }
    if items.is_empty() || dest.is_empty() {
        return Ok(());
    }
    let mut s = imap_connect(conn, acc)?;
    let mut by_folder: std::collections::BTreeMap<String, Vec<i64>> = Default::default();
    for (p, u) in items {
        if !p.is_empty() && *u != 0 && p != dest {
            by_folder.entry(p.clone()).or_default().push(*u);
        }
    }
    for (path, uids) in by_folder {
        s.select(&path).map_err(err)?;
        s.uid_copy(uid_set(&uids), dest).map_err(err)?;
    }
    let _ = s.logout();
    Ok(())
}

pub fn imap_append(conn: &Connection, acc: &Account, path: &str, raw: &[u8]) -> R<()> {
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::append(conn, acc, path, raw);
    }
    let mut s = imap_connect(conn, acc)?;
    s.append(path, raw).flag(imap::types::Flag::Seen).finish().map_err(err)?;
    let _ = s.logout();
    Ok(())
}

/// Encodes a folder name as IMAP's "modified UTF-7" (the reverse of mutf7_decode).
pub fn mutf7_encode(s: &str) -> String {
    use base64::Engine;
    let mut out = String::new();
    let mut pending: Vec<u16> = vec![];
    let flush = |pending: &mut Vec<u16>, out: &mut String| {
        if pending.is_empty() {
            return;
        }
        let bytes: Vec<u8> = pending.iter().flat_map(|u| u.to_be_bytes()).collect();
        out.push('&');
        out.push_str(&base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes).replace('/', ","));
        out.push('-');
        pending.clear();
    };
    for ch in s.chars() {
        if (' '..='~').contains(&ch) {
            flush(&mut pending, &mut out);
            if ch == '&' {
                out.push_str("&-");
            } else {
                out.push(ch);
            }
        } else {
            let mut buf = [0u16; 2];
            pending.extend_from_slice(ch.encode_utf16(&mut buf));
        }
    }
    flush(&mut pending, &mut out);
    out
}

/// The server's folder separator ("/" on most servers, "." on some).
fn delimiter_of(s: &mut ImapSession) -> String {
    s.list(Some(""), Some(""))
        .ok()
        .and_then(|l| l.iter().next().and_then(|n| n.delimiter().map(|d| d.to_string())))
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/".into())
}

/// Makes a folder on the server; returns its path there.
pub fn imap_create_folder(conn: &Connection, acc: &Account, parent_path: &str, name: &str) -> R<String> {
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::create_folder(conn, acc, parent_path, name);
    }
    let mut s = imap_connect(conn, acc)?;
    let d = delimiter_of(&mut s);
    if name.contains(d.as_str()) {
        let _ = s.logout();
        return Err(format!("A folder name can't contain \"{d}\" on this server."));
    }
    let leaf = mutf7_encode(name);
    let path = if parent_path.is_empty() { leaf } else { format!("{parent_path}{d}{leaf}") };
    s.create(&path).map_err(|e| format!("The server refused to make the folder: {e}"))?;
    let _ = s.subscribe(&path);
    let _ = s.logout();
    Ok(path)
}

/// Renames or moves a folder on the server. Returns the new path and the separator.
pub fn imap_rename_folder(conn: &Connection, acc: &Account, old_path: &str, new_parent: Option<&str>, new_name: &str) -> R<(String, String)> {
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::change_folder(conn, acc, old_path, new_parent, new_name).map(|_| (old_path.to_string(), "/".into()));
    }
    let mut s = imap_connect(conn, acc)?;
    let d = delimiter_of(&mut s);
    if new_name.contains(d.as_str()) {
        let _ = s.logout();
        return Err(format!("A folder name can't contain \"{d}\" on this server."));
    }
    let parent = match new_parent {
        Some(p) => p.to_string(),
        None => old_path.rfind(d.as_str()).map(|i| old_path[..i].to_string()).unwrap_or_default(),
    };
    let leaf = mutf7_encode(new_name);
    let new_path = if parent.is_empty() { leaf } else { format!("{parent}{d}{leaf}") };
    if new_path != old_path {
        s.rename(old_path, &new_path).map_err(|e| format!("The server refused to rename the folder: {e}"))?;
        let _ = s.unsubscribe(old_path);
        let _ = s.subscribe(&new_path);
    }
    let _ = s.logout();
    Ok((new_path, d))
}

/// Deletes folders on the server (deepest first); their emails go to Trash first, as in Tamurt.
pub fn imap_delete_folders(conn: &Connection, acc: &Account, paths: &[String], trash_path: &str) -> R<()> {
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::delete_folders(conn, acc, paths, trash_path);
    }
    let mut s = imap_connect(conn, acc)?;
    let caps = s.capabilities().map_err(err)?;
    let (can_move, uidplus) = (caps.has_str("MOVE"), caps.has_str("UIDPLUS"));
    for path in paths {
        if let Ok(mb) = s.select(path) {
            if mb.exists > 0 && !trash_path.is_empty() && trash_path != path {
                if can_move {
                    s.uid_mv("1:*", trash_path).map_err(err)?;
                } else {
                    s.uid_copy("1:*", trash_path).map_err(err)?;
                    s.uid_store("1:*", "+FLAGS.SILENT (\\Deleted)").map_err(err)?;
                    expunge_uids(&mut s, "1:*", uidplus)?;
                }
            }
            let _ = s.close();
        }
        let _ = s.unsubscribe(path);
        s.delete(path).map_err(|e| format!("The server refused to delete the folder: {e}"))?;
    }
    let _ = s.logout();
    Ok(())
}

/// Puts a draft on the server (replacing the previous version, found by its Message-ID).
/// Returns the server's number for the new copy, when the server tells it (UIDPLUS).
pub fn imap_put_draft(conn: &Connection, acc: &Account, drafts_path: &str, old_message_id: Option<&str>, raw: &[u8]) -> R<Option<u32>> {
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::put_draft(conn, acc, drafts_path, old_message_id, raw);
    }
    let mut s = imap_connect(conn, acc)?;
    if let Some(mid) = old_message_id.filter(|m| !m.is_empty()) {
        remove_by_message_id(&mut s, drafts_path, mid)?;
    }
    let appended = s
        .append(drafts_path, raw)
        .flag(imap::types::Flag::Draft)
        .flag(imap::types::Flag::Seen)
        .finish()
        .map_err(err)?;
    let _ = s.logout();
    Ok(appended.uids.and_then(|u| u.into_iter().next()).map(|m| match m {
        imap_proto::UidSetMember::Uid(u) => u,
        imap_proto::UidSetMember::UidRange(r) => *r.start(),
    }))
}

/// Removes a draft from the server once it was sent or discarded.
pub fn imap_drop_draft(conn: &Connection, acc: &Account, drafts_path: &str, message_id: &str) -> R<()> {
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::drop_draft(conn, acc, drafts_path, message_id);
    }
    let mut s = imap_connect(conn, acc)?;
    remove_by_message_id(&mut s, drafts_path, message_id)?;
    let _ = s.logout();
    Ok(())
}

fn remove_by_message_id(s: &mut ImapSession, path: &str, message_id: &str) -> R<()> {
    s.select(path).map_err(err)?;
    let mid = message_id.replace('"', "");
    let found = s.uid_search(format!("HEADER Message-ID \"{mid}\"")).map_err(err)?;
    if !found.is_empty() {
        let set = found.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
        let uidplus = s.capabilities().map(|c| c.has_str("UIDPLUS")).unwrap_or(false);
        s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)").map_err(err)?;
        expunge_uids(s, &set, uidplus)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- POP3

struct Pop {
    r: BufReader<AnyStream>,
}
impl Pop {
    fn line(&mut self) -> R<String> {
        let mut l = String::new();
        self.r.read_line(&mut l).map_err(err)?;
        Ok(l.trim_end().to_string())
    }
    fn cmd(&mut self, c: &str) -> R<String> {
        self.r.get_mut().write_all(format!("{c}\r\n").as_bytes()).map_err(err)?;
        let l = self.line()?;
        if l.starts_with("+OK") { Ok(l) } else { Err(format!("Server said: {l}")) }
    }
    fn multi(&mut self) -> R<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let mut l = Vec::new();
            self.r.read_until(b'\n', &mut l).map_err(err)?;
            if l.is_empty() || l == b".\r\n" || l == b".\n" {
                break;
            }
            let l = if l.starts_with(b"..") { l[1..].to_vec() } else { l };
            out.extend_from_slice(&l);
        }
        Ok(out)
    }
}

fn pop_connect(conn: &Connection, acc: &Account) -> R<Pop> {
    let stream = tcp(&acc.in_host, acc.in_port)?;
    let mut pop = match acc.in_security.as_str() {
        "ssl" => Pop { r: BufReader::new(AnyStream::tls(secure(conn, &acc.in_host, acc.in_port, stream)?)) },
        _ => Pop { r: BufReader::new(AnyStream::plain(stream)) },
    };
    let greet = pop.line()?;
    if !greet.starts_with("+OK") {
        return Err(format!("Server said: {greet}"));
    }
    if acc.in_security == "starttls" {
        pop.cmd("STLS")?;
        let Wire::Plain(s) = pop.r.into_inner().wire else { return Err("STLS failed".into()) };
        pop = Pop { r: BufReader::new(AnyStream::tls(secure(conn, &acc.in_host, acc.in_port, s)?)) };
    }
    let user = if acc.username.is_empty() { acc.email.clone() } else { acc.username.clone() };
    if acc.auth == "oauth2" {
        let token = access_token(conn, acc)?;
        let blob = base64::engine::general_purpose::STANDARD.encode(format!("user={user}\x01auth=Bearer {token}\x01\x01"));
        pop.cmd(&format!("AUTH XOAUTH2 {blob}"))?;
    } else {
        pop.cmd(&format!("USER {user}"))?;
        pop.cmd(&format!("PASS {}", acc.password)).map_err(|_| "Login failed: wrong user name or password".to_string())?;
    }
    Ok(pop)
}

pub fn pop_sync(conn: &Connection, acc: &Account) -> R<Incoming> {
    let mut pop = pop_connect(conn, acc)?;
    pop.cmd("UIDL")?;
    let list = String::from_utf8_lossy(&pop.multi()?).to_string();
    let inbox = db::ensure_role_folder(conn, acc.id, "inbox")?;
    let mut out = Incoming { ids: vec![], errors: vec![], changed: vec![], more: false };
    for l in list.lines() {
        let mut it = l.split_whitespace();
        let (Some(n), Some(uidl)) = (it.next(), it.next()) else { continue };
        let seen: bool = conn
            .query_row("SELECT 1 FROM pop_seen WHERE account_id=?1 AND uidl=?2", params![acc.id, uidl], |_| Ok(true))
            .unwrap_or(false);
        if seen {
            continue;
        }
        pop.cmd(&format!("RETR {n}"))?;
        let raw = pop.multi()?;
        if let Some(nm) = parse_raw(&raw, inbox, acc.id) {
            out.ids.push(db::insert_message(conn, &nm)?);
        }
        conn.execute("INSERT OR IGNORE INTO pop_seen(account_id,uidl) VALUES(?1,?2)", params![acc.id, uidl]).map_err(err)?;
        if !acc.leave_on_server {
            let _ = pop.cmd(&format!("DELE {n}"));
        }
    }
    let _ = pop.cmd("QUIT");
    Ok(out)
}

// ---------------------------------------------------------------- SMTP

pub fn smtp_send(conn: &Connection, acc: &Account, email: &lettre::Message) -> R<()> {
    if crate::graphmail::is_graph(acc) {
        return crate::graphmail::send(conn, acc, email);
    }
    use lettre::transport::smtp::authentication::{Credentials, Mechanism};
    use lettre::{SmtpTransport, Transport};
    let user = if !acc.out_username.is_empty() { acc.out_username.clone() } else if !acc.username.is_empty() { acc.username.clone() } else { acc.email.clone() };
    let (secret, mechs) = if acc.auth == "oauth2" {
        (access_token(conn, acc)?, vec![Mechanism::Xoauth2])
    } else {
        (acc.password.clone(), vec![Mechanism::Plain, Mechanism::Login])
    };
    check_local_smtp(conn, acc)?;
    let tls = smtp_tls(acc)?;
    let mut b = SmtpTransport::builder_dangerous(&acc.out_host).port(acc.out_port as u16).tls(tls).timeout(Some(Duration::from_secs(30)));
    if !secret.is_empty() {
        b = b.credentials(Credentials::new(user, secret)).authentication(mechs);
    }
    b.build().send(email).map_err(|e| format!("Sending failed: {e}"))?;
    Ok(())
}

/// Tries logging in to the incoming and outgoing servers.
pub fn test_account(conn: &Connection, acc: &Account) -> R<Vec<String>> {
    if crate::graphmail::is_graph(acc) {
        let n = crate::graphmail::check(conn, acc)?;
        return Ok(vec![format!("Microsoft 365: signed in, {n} folders found.")]);
    }
    forget_pins(conn, acc);
    let mut log = vec![];
    match acc.kind.as_str() {
        "imap" => {
            let mut s = imap_connect(conn, acc)?;
            let n = s.list(None, Some("*")).map(|l| l.len()).unwrap_or(0);
            let _ = s.logout();
            log.push(format!("Incoming (IMAP): signed in, {n} folders found."));
        }
        "pop3" => {
            let mut p = pop_connect(conn, acc)?;
            let st = p.cmd("STAT").unwrap_or_default();
            let _ = p.cmd("QUIT");
            log.push(format!("Incoming (POP3): signed in ({st})."));
        }
        _ => {}
    }
    if !acc.out_host.is_empty() {
        check_local_smtp(conn, acc)?;
        let tls = smtp_tls(acc)?;
        let t = lettre::SmtpTransport::builder_dangerous(&acc.out_host).port(acc.out_port as u16).tls(tls).timeout(Some(Duration::from_secs(15))).build();
        match t.test_connection() {
            Ok(true) => log.push("Outgoing (SMTP): server answers.".into()),
            Ok(false) => return Err("Outgoing (SMTP) server did not answer.".into()),
            Err(e) => return Err(format!("Outgoing (SMTP): {e}")),
        }
    }
    Ok(log)
}

#[cfg(test)]
mod sign_in_tests {
    #[test]
    fn gmail_conversation_numbers_are_read() {
        let raw = b"* 1 FETCH (X-GM-THRID 1278455344230334865 UID 4)\r\n* 2 FETCH (UID 9 X-GM-THRID 1266894439832287888)\r\n* 3 FETCH (FLAGS (\\Seen))\r\nA1 OK done\r\n";
        assert_eq!(parse_gm_thrids(raw), vec![(4, 1278455344230334865), (9, 1266894439832287888)]);
        assert_eq!(uid_ranges(&[7, 1, 2, 3, 8, 12]), "1:3,7:8,12");
    }

    #[test]
    fn clutter_folders_are_hidden() {
        use super::hidden_folder as h;
        for p in ["[Gmail]", "[Gmail]/Important", "[Gmail]/Starred", "[Google Mail]/Starred"] {
            assert!(h("gmail", p), "{p}");
        }
        for p in ["INBOX", "[Gmail]/Sent Mail", "[Gmail]/All Mail", "[Gmail]/Spam", "[Gmail]/Trash", "[Gmail]/Drafts", "Receipts"] {
            assert!(!h("gmail", p), "{p}");
        }
        for p in ["Notes", "Outbox", "Sync Issues", "Sync Issues/Conflicts", "Sync Issues/Local Failures", "Sync Issues/Server Failures"] {
            assert!(h("outlook", p), "{p}");
        }
        for p in ["INBOX", "Sent", "Archive", "Junk", "Deleted", "Drafts", "Notes from class"] {
            assert!(!h("outlook", p), "{p}");
        }
        // other providers: a folder called Notes is the user's own
        assert!(!h("", "Notes") && !h("", "Outbox"));
    }

    #[test]
    fn folder_names_decode() {
        assert_eq!(super::mutf7_decode("&BkUGLAZEBi8-"), "\u{0645}\u{062C}\u{0644}\u{062F}");
        assert_eq!(super::mutf7_decode("&ANw-ber"), "\u{00DC}ber");
        assert_eq!(super::mutf7_decode("Tom &- Jerry"), "Tom & Jerry");
        assert_eq!(super::mutf7_decode("Plain"), "Plain");
        assert_eq!(super::mutf7_decode("&broken"), "&broken");
    }

    use super::*;

    #[test]
    fn decodes_redirect_values() {
        assert_eq!(urldec("4%2F0AbC-d_e.f"), "4/0AbC-d_e.f");
        assert_eq!(urldec("a+b%3D%3D"), "a b==");
        assert_eq!(urldec("100%"), "100%");
    }

    #[test]
    fn mail_hosts_are_read_from_mx_records() {
        let ws = r#"{"Status":0,"Answer":[{"name":"uni.example.","type":15,"TTL":300,"data":"5 alt1.aspmx.l.google.com."},{"name":"uni.example.","type":15,"TTL":300,"data":"1 aspmx.l.google.com."},{"type":5,"data":"cname.example."}]}"#;
        let mx = parse_mx(ws);
        assert_eq!(mx, vec!["aspmx.l.google.com", "alt1.aspmx.l.google.com"]);
        assert!(matches!(hosted_by(&mx), Some(Host::Known("Google Workspace", "gmail.com"))));
        let m365 = parse_mx(r#"{"Answer":[{"type":15,"data":"0 company-com.mail.protection.outlook.com."}]}"#);
        assert!(matches!(hosted_by(&m365), Some(Host::Known("Microsoft 365", "outlook.com"))));
        let new_google = parse_mx(r#"{"Answer":[{"type":15,"data":"1 smtp.google.com."}]}"#);
        assert!(matches!(hosted_by(&new_google), Some(Host::Known("Google Workspace", _))));
        assert!(matches!(hosted_by(&["mail.protonmail.ch".to_string()]), Some(Host::Proton)));
        assert!(hosted_by(&["mx1.mail.hostpoint.ch".to_string()]).is_none());
        assert!(parse_mx("{}").is_empty() && parse_mx("nonsense").is_empty());
    }

    #[test]
    fn base_domains_of_mail_hosts() {
        assert_eq!(base_domain("mx1.mail.hostpoint.ch"), "hostpoint.ch");
        assert_eq!(base_domain("mx00.ionos.co.uk."), "ionos.co.uk");
        assert_eq!(base_domain("mta-gw.infomaniak.ch"), "infomaniak.ch");
        assert_eq!(base_domain("example.com"), "example.com");
    }

    #[test]
    fn microsoft_365_addresses_are_recognised() {
        let uni = r#"{"State":4,"UserState":1,"Login":"a.b@students.unibe.ch","NameSpaceType":"Federated","DomainName":"unibe.ch","FederationBrandName":"Universitaet Bern"}"#;
        assert_eq!(microsoft_365_org(uni).as_deref(), Some("Universitaet Bern"));
        assert_eq!(microsoft_365_org(r#"{"NameSpaceType":"Managed","FederationBrandName":""}"#).as_deref(), Some(""));
        assert_eq!(microsoft_365_org(r#"{"State":4,"NameSpaceType":"Unknown"}"#), None);
        assert_eq!(microsoft_365_org("not json"), None);
    }

    #[test]
    fn reads_email_from_id_token() {
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(br#"{"email":"me@gmail.com","sub":"1"}"#);
        assert_eq!(id_token_email(&format!("h.{payload}.s")), "me@gmail.com");
        let ms = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(br#"{"preferred_username":"me@outlook.com"}"#);
        assert_eq!(id_token_email(&format!("h.{ms}.s")), "me@outlook.com");
        assert_eq!(id_token_email("garbage"), "");
    }
}

#[cfg(test)]
mod agent_tests {
    /// Every web request must go through `agent()`: ureq has no TLS backend of its own here,
    /// so ureq::get / ureq::post / ureq::request fail on every https address
    /// (one-click unsubscribe did, up to 0.8.1).
    #[test]
    fn every_web_request_uses_the_tls_agent() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut bad = vec![];
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            let text = std::fs::read_to_string(f.path()).unwrap_or_default();
            for (n, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                if code.contains("\"ureq::") {
                    continue; // this test's own list
                }
                if ["ureq::get(", "ureq::post(", "ureq::put(", "ureq::delete(", "ureq::request("].iter().any(|c| code.contains(c)) {
                    bad.push(format!("{}:{}", f.file_name().to_string_lossy(), n + 1));
                }
            }
        }
        assert!(bad.is_empty(), "use crate::net::agent() instead of ureq's default agent at {bad:?}");
    }
}

#[cfg(test)]
mod timeout_tests {
    use super::*;
    use imap::extensions::idle::SetReadTimeout;

    /// A server that stops answering must not hang a read forever, even after the imap
    /// crate asks for "no timeout" at the end of an IDLE wait.
    #[test]
    fn no_timeout_means_the_usual_one() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp = TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let mut s = AnyStream::plain(tcp);
        s.set_read_timeout(None).unwrap();
        assert_eq!(s.tcp().read_timeout().unwrap(), Some(READ_TIMEOUT));
        s.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let _held = server.accept().unwrap();
        let started = std::time::Instant::now();
        let mut buf = [0u8; 8];
        assert!(s.read(&mut buf).is_err(), "a silent server gives a timeout, not data");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    /// "Still here" lines don't make a wait longer.
    #[test]
    fn a_talkative_server_does_not_stretch_the_wait() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut s = AnyStream::plain(TcpStream::connect(server.local_addr().unwrap()).unwrap());
        let (mut other, _) = server.accept().unwrap();
        std::thread::spawn(move || while other.write_all(b"* OK Still here\r\n").is_ok() { std::thread::sleep(Duration::from_millis(50)) });
        s.set_read_timeout(Some(Duration::from_millis(600))).unwrap();
        let started = std::time::Instant::now();
        let mut buf = [0u8; 64];
        while s.read(&mut buf).is_ok() {
            assert!(started.elapsed() < Duration::from_secs(5), "the wait never ended");
        }
        assert!(started.elapsed() >= Duration::from_millis(500));
    }
}
