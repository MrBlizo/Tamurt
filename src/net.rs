//! Real mail networking: server auto-detection, IMAP and POP3 receiving,
//! SMTP sending and OAuth 2 sign-in (with the person's own app key).

use crate::db::{self, err, Account, NewMessage, R};
use base64::Engine;
use mail_parser::MimeHeaders;
use rusqlite::{params, Connection};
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
}

fn cfg(protocol: &str, host: &str, port: i64, security: &str, user: &str, auth: &str) -> ServerCfg {
    ServerCfg { protocol: protocol.into(), host: host.into(), port, security: security.into(), username: user.into(), auth: auth.into() }
}

fn known_provider(domain: &str, email: &str) -> Option<DetectResult> {
    let d = domain.to_lowercase();
    let (imap, pop, smtp, oauth): ((&str, i64, &str), Option<(&str, i64)>, (&str, i64, &str), &str) = match d.as_str() {
        "gmail.com" | "googlemail.com" => (("imap.gmail.com", 993, "ssl"), Some(("pop.gmail.com", 995)), ("smtp.gmail.com", 465, "ssl"), "google"),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" | "outlook.fr" | "hotmail.co.uk" | "hotmail.fr" => {
            (("outlook.office365.com", 993, "ssl"), Some(("outlook.office365.com", 995)), ("smtp.office365.com", 587, "starttls"), "microsoft")
        }
        "yahoo.com" | "ymail.com" | "yahoo.fr" | "yahoo.co.uk" => (("imap.mail.yahoo.com", 993, "ssl"), Some(("pop.mail.yahoo.com", 995)), ("smtp.mail.yahoo.com", 465, "ssl"), ""),
        "icloud.com" | "me.com" | "mac.com" => (("imap.mail.me.com", 993, "ssl"), None, ("smtp.mail.me.com", 587, "starttls"), ""),
        "aol.com" => (("imap.aol.com", 993, "ssl"), Some(("pop.aol.com", 995)), ("smtp.aol.com", 465, "ssl"), ""),
        "gmx.com" | "gmx.net" | "gmx.de" => (("imap.gmx.com", 993, "ssl"), Some(("pop.gmx.com", 995)), ("mail.gmx.com", 587, "starttls"), ""),
        "zoho.com" | "zohomail.com" => (("imap.zoho.com", 993, "ssl"), Some(("pop.zoho.com", 995)), ("smtp.zoho.com", 465, "ssl"), ""),
        "fastmail.com" | "fastmail.fm" => (("imap.fastmail.com", 993, "ssl"), Some(("pop.fastmail.com", 995)), ("smtp.fastmail.com", 465, "ssl"), ""),
        "yandex.com" | "yandex.ru" => (("imap.yandex.com", 993, "ssl"), Some(("pop.yandex.com", 995)), ("smtp.yandex.com", 465, "ssl"), ""),
        "mail.com" => (("imap.mail.com", 993, "ssl"), Some(("pop.mail.com", 995)), ("smtp.mail.com", 587, "starttls"), ""),
        "orange.fr" => (("imap.orange.fr", 993, "ssl"), Some(("pop.orange.fr", 995)), ("smtp.orange.fr", 465, "ssl"), ""),
        _ => return None,
    };
    let auth = if oauth.is_empty() { "password" } else { "oauth2" };
    let mut incoming = vec![cfg("imap", imap.0, imap.1, imap.2, email, auth)];
    if let Some((h, p)) = pop {
        incoming.push(cfg("pop3", h, p, "ssl", email, auth));
    }
    Some(DetectResult {
        source: "provider".into(),
        incoming,
        outgoing: Some(cfg("smtp", smtp.0, smtp.1, smtp.2, email, auth)),
        oauth_provider: oauth.into(),
        log: vec![format!("Found settings for {d} in Tamurt's built-in provider list.")],
    })
}

fn agent() -> R<ureq::Agent> {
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
    let domain = email.split('@').nth(1).ok_or("Please enter a full email address")?.trim().to_lowercase();
    if let Some(r) = known_provider(&domain, email) {
        return Ok(r);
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
    #[cfg(all(unix, not(target_os = "macos")))]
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
            "Sign-in with {} needs an app key. Add your own OAuth client ID in Settings > Privacy & Security > Sign-in app keys, or use a password / app password instead.",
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
    let mail_scope = if provider == "google" { "https://mail.google.com/" } else { "IMAP.AccessAsUser.All" };
    if !granted.is_empty() && !granted.contains(mail_scope) {
        return Err(format!(
            "Tamurt wasn't given access to your mail. Sign in again and make sure the box for {} is ticked before you click Continue.",
            if provider == "google" { "\"Read, compose, send and permanently delete all your email from Gmail\"" } else { "reading and sending your mail" }
        ));
    }
    // The account picked in the browser must be the one being added.
    let chosen = id_token_email(resp["id_token"].as_str().unwrap_or(""));
    if !chosen.is_empty() && !login_hint.trim().is_empty() && !chosen.eq_ignore_ascii_case(login_hint.trim()) {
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
        return Err("This account needs you to sign in again (Account Settings > Sign in).".into());
    }
    let p = oauth_provider(&acc.oauth_provider).ok_or("Unknown sign-in provider")?;
    let (client_id, secret) = client_keys(conn, &acc.oauth_provider)?;
    let mut form = vec![("grant_type", "refresh_token".to_string()), ("refresh_token", refresh.clone()), ("client_id", client_id)];
    if !secret.is_empty() {
        form.push(("client_secret", secret));
    }
    let pairs: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let resp: serde_json::Value = agent()?.post(p.token_url).send_form(&pairs).map_err(err)?.into_json().map_err(err)?;
    let access = resp["access_token"].as_str().unwrap_or("").to_string();
    if access.is_empty() {
        return Err("Could not refresh the sign-in. Please sign in again.".into());
    }
    let exp = db::now_ms() + resp["expires_in"].as_i64().unwrap_or(3600) * 1000;
    conn.execute("UPDATE accounts SET oauth_access=?2, oauth_expiry=?3 WHERE id=?1", params![acc.id, crate::secrets::seal(&access)?, exp]).map_err(err)?;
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
    let mut attachments = vec![];
    for att in msg.attachments() {
        let name = att.attachment_name().unwrap_or("attachment").to_string();
        let mime = att
            .content_type()
            .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")))
            .unwrap_or_else(|| "application/octet-stream".into());
        attachments.push((name, mime, att.contents().to_vec()));
    }
    let html = msg.body_html(0).map(|s| s.to_string()).unwrap_or_default();
    let text = msg.body_text(0).map(|s| s.to_string()).unwrap_or_default();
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
    Some(NewMessage {
        folder_id,
        account_id,
        message_id: msg.message_id().map(|s| format!("<{s}>")).unwrap_or_default(),
        in_reply_to: msg.in_reply_to().as_text().map(|s| format!("<{s}>")).unwrap_or_default(),
        refs,
        from_name: from.and_then(|f| f.name()).unwrap_or("").to_string(),
        from_addr: from.and_then(|f| f.address()).unwrap_or("").to_string(),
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
    })
}

// ---------------------------------------------------------------- IMAP

pub enum AnyStream {
    Plain(TcpStream),
    Tls(native_tls::TlsStream<TcpStream>),
}
impl Read for AnyStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            AnyStream::Plain(s) => s.read(buf),
            AnyStream::Tls(s) => s.read(buf),
        }
    }
}
impl Write for AnyStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            AnyStream::Plain(s) => s.write(buf),
            AnyStream::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            AnyStream::Plain(s) => s.flush(),
            AnyStream::Tls(s) => s.flush(),
        }
    }
}

fn tcp(host: &str, port: i64) -> R<TcpStream> {
    let addr = (host, port as u16).to_socket_addrs().map_err(|e| format!("Can't find server {host}: {e}"))?.next().ok_or("No address")?;
    let s = TcpStream::connect_timeout(&addr, Duration::from_secs(15)).map_err(|e| format!("Can't connect to {host}:{port}: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(60))).ok();
    Ok(s)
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
    let tls = native_tls::TlsConnector::new().map_err(err)?;
    let stream = tcp(&acc.in_host, acc.in_port)?;
    let client = match acc.in_security.as_str() {
        "ssl" => {
            let s = tls.connect(&acc.in_host, stream).map_err(|e| format!("Secure connection failed: {e}"))?;
            let mut c = imap::Client::new(AnyStream::Tls(s));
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
            let s = tls.connect(&acc.in_host, r.into_inner()).map_err(|e| format!("Secure connection failed: {e}"))?;
            imap::Client::new(AnyStream::Tls(s))
        }
        _ => {
            let mut c = imap::Client::new(AnyStream::Plain(stream));
            c.read_greeting().map_err(err)?;
            c
        }
    };
    let user = if acc.username.is_empty() { acc.email.clone() } else { acc.username.clone() };
    if acc.auth == "oauth2" {
        let token = access_token(conn, acc)?;
        client.authenticate("XOAUTH2", &XOAuth2 { user, token }).map_err(|e| {
            format!("The server refused the sign-in ({}). Open Account Settings for this account and click \"Sign in...\" to sign in again.", e.0)
        })
    } else {
        client.login(user, &acc.password).map_err(|e| format!("Login failed: {}", e.0))
    }
}

fn role_for(name: &str, attrs: &[imap::types::NameAttribute]) -> &'static str {
    for a in attrs {
        if let imap::types::NameAttribute::Custom(c) = a {
            match c.to_ascii_lowercase().as_str() {
                "\\sent" => return "sent",
                "\\drafts" => return "drafts",
                "\\trash" => return "trash",
                "\\junk" => return "junk",
                "\\archive" | "\\all" => return "archive",
                _ => {}
            }
        }
    }
    let leaf = name.rsplit(['/', '.']).next().unwrap_or(name).to_lowercase();
    match leaf.as_str() {
        "inbox" => "inbox",
        "sent" | "sent items" | "sent mail" | "sent messages" => "sent",
        "drafts" | "draft" => "drafts",
        "trash" | "deleted items" | "deleted messages" | "bin" => "trash",
        "junk" | "spam" | "junk e-mail" | "junk email" => "junk",
        "archive" | "archives" => "archive",
        "templates" => "templates",
        _ => "",
    }
}

pub struct Incoming {
    pub ids: Vec<i64>,
    pub errors: Vec<String>,
}

/// Fetches folders and new messages from an IMAP account.
pub fn imap_sync(conn: &Connection, acc: &Account) -> R<Incoming> {
    let mut s = imap_connect(conn, acc)?;
    let names = s.list(None, Some("*")).map_err(err)?;
    let mut out = Incoming { ids: vec![], errors: vec![] };
    let mut entries: Vec<(String, String, &'static str, bool)> = vec![];
    for n in names.iter() {
        let noselect = n.attributes().iter().any(|a| matches!(a, imap::types::NameAttribute::NoSelect));
        let delim = n.delimiter().unwrap_or("/").to_string();
        entries.push((n.name().to_string(), delim, role_for(n.name(), n.attributes()), noselect));
    }
    entries.sort_by_key(|e| e.0.matches(e.1.as_str()).count());
    for (path, delim, role, noselect) in entries {
        // find or create local folder
        let existing: Option<i64> = conn
            .query_row("SELECT id FROM folders WHERE account_id=?1 AND remote_path=?2", params![acc.id, path], |r| r.get(0))
            .ok();
        let fid = match existing {
            Some(id) => id,
            None => {
                let (parent_path, leaf) = match path.rfind(delim.as_str()) {
                    Some(i) if !delim.is_empty() => (Some(path[..i].to_string()), path[i + delim.len()..].to_string()),
                    _ => (None, path.clone()),
                };
                let parent = parent_path.and_then(|pp| {
                    conn.query_row("SELECT id FROM folders WHERE account_id=?1 AND remote_path=?2", params![acc.id, pp], |r| r.get(0)).ok()
                });
                // adopt an empty local role folder of the same role
                let adopt: Option<i64> = if !role.is_empty() {
                    conn.query_row("SELECT id FROM folders WHERE account_id=?1 AND role=?2 AND remote_path=''", params![acc.id, role], |r| r.get(0)).ok()
                } else {
                    None
                };
                if let Some(a) = adopt {
                    conn.execute("UPDATE folders SET remote_path=?2 WHERE id=?1", params![a, path]).map_err(err)?;
                    a
                } else {
                    let display = if role == "inbox" { "Inbox".to_string() } else { leaf };
                    db::create_folder(conn, acc.id, parent, &display, role, &path)?
                }
            }
        };
        if noselect {
            continue;
        }
        if let Err(e) = imap_fetch_folder(conn, acc, &mut s, fid, &path, &mut out.ids) {
            out.errors.push(format!("{path}: {e}"));
        }
    }
    let _ = s.logout();
    Ok(out)
}

fn imap_fetch_folder(conn: &Connection, acc: &Account, s: &mut ImapSession, fid: i64, path: &str, ids: &mut Vec<i64>) -> R<()> {
    let mbox = s.select(path).map_err(err)?;
    let validity = mbox.uid_validity.unwrap_or(0) as i64;
    let (old_validity, last_uid): (i64, i64) = conn
        .query_row("SELECT uid_validity, last_uid FROM folders WHERE id=?1", [fid], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?;
    let last_uid = if old_validity != validity { 0 } else { last_uid };
    if mbox.exists == 0 {
        conn.execute("UPDATE folders SET uid_validity=?2 WHERE id=?1", params![fid, validity]).map_err(err)?;
        return Ok(());
    }
    let mut uids: Vec<u32> = s.uid_search(format!("UID {}:*", last_uid + 1)).map_err(err)?.into_iter().filter(|u| *u as i64 > last_uid).collect();
    uids.sort();
    if last_uid == 0 && uids.len() > 200 {
        uids = uids.split_off(uids.len() - 200); // first sync: the most recent 200
    }
    let mut max_uid = last_uid;
    for chunk in uids.chunks(25) {
        let set = chunk.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
        let fetched = s.uid_fetch(&set, "(UID FLAGS BODY.PEEK[])").map_err(err)?;
        for f in fetched.iter() {
            let uid = f.uid.unwrap_or(0) as i64;
            max_uid = max_uid.max(uid);
            let Some(body) = f.body() else { continue };
            let Some(mut nm) = parse_raw(body, fid, acc.id) else { continue };
            nm.remote_uid = uid;
            for fl in f.flags() {
                match fl {
                    imap::types::Flag::Seen => nm.read = true,
                    imap::types::Flag::Flagged => nm.starred = true,
                    _ => {}
                }
            }
            // already known in this folder (e.g. moved by us)? just remember the uid
            if !nm.message_id.is_empty() {
                let dup: Option<i64> = conn
                    .query_row("SELECT id FROM messages WHERE folder_id=?1 AND message_id=?2", params![fid, nm.message_id], |r| r.get(0))
                    .ok();
                if let Some(d) = dup {
                    conn.execute("UPDATE messages SET remote_uid=?2 WHERE id=?1", params![d, uid]).map_err(err)?;
                    continue;
                }
            }
            let unread = !nm.read;
            let id = db::insert_message(conn, &nm)?;
            if unread {
                ids.push(id);
            }
        }
    }
    conn.execute("UPDATE folders SET uid_validity=?2, last_uid=?3 WHERE id=?1", params![fid, validity, max_uid]).map_err(err)?;
    if path.eq_ignore_ascii_case("INBOX") && is_gmail(acc) {
        if let Err(e) = gmail_categories(conn, s, fid) {
            eprintln!("gmail categories: {e}");
        }
    }
    Ok(())
}

fn is_gmail(acc: &Account) -> bool {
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

/// Pushes a flag change or deletion for messages to the IMAP server (best effort).
pub fn imap_push(conn: &Connection, acc: &Account, items: &[(String, i64)], op: &str) -> R<()> {
    if items.is_empty() {
        return Ok(());
    }
    let mut s = imap_connect(conn, acc)?;
    let mut by_folder: std::collections::BTreeMap<String, Vec<i64>> = Default::default();
    for (p, u) in items {
        if !p.is_empty() && *u > 0 {
            by_folder.entry(p.clone()).or_default().push(*u);
        }
    }
    for (path, uids) in by_folder {
        s.select(&path).map_err(err)?;
        let set = uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
        let q = match op {
            "read" => "+FLAGS (\\Seen)",
            "unread" => "-FLAGS (\\Seen)",
            "star" => "+FLAGS (\\Flagged)",
            "unstar" => "-FLAGS (\\Flagged)",
            "delete" => "+FLAGS (\\Deleted)",
            _ => continue,
        };
        s.uid_store(&set, q).map_err(err)?;
        if op == "delete" {
            s.expunge().map_err(err)?;
        }
    }
    let _ = s.logout();
    Ok(())
}

/// Moves messages to another folder on the IMAP server.
/// Uses MOVE when the server has it, else COPY then delete from the source.
pub fn imap_move(conn: &Connection, acc: &Account, items: &[(String, i64)], dest: &str) -> R<()> {
    if items.is_empty() || dest.is_empty() {
        return Ok(());
    }
    let mut s = imap_connect(conn, acc)?;
    let has_move = s.capabilities().map(|c| c.has_str("MOVE")).unwrap_or(false);
    let mut by_folder: std::collections::BTreeMap<String, Vec<i64>> = Default::default();
    for (p, u) in items {
        if !p.is_empty() && *u > 0 && p != dest {
            by_folder.entry(p.clone()).or_default().push(*u);
        }
    }
    for (path, uids) in by_folder {
        s.select(&path).map_err(err)?;
        let set = uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
        if has_move {
            s.uid_mv(&set, dest).map_err(err)?;
        } else {
            s.uid_copy(&set, dest).map_err(err)?;
            s.uid_store(&set, "+FLAGS (\\Deleted)").map_err(err)?;
            s.expunge().map_err(err)?;
        }
    }
    let _ = s.logout();
    Ok(())
}

pub fn imap_append(conn: &Connection, acc: &Account, path: &str, raw: &[u8]) -> R<()> {
    let mut s = imap_connect(conn, acc)?;
    s.append_with_flags(path, raw, &[imap::types::Flag::Seen]).map_err(err)?;
    let _ = s.logout();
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
    let tls = native_tls::TlsConnector::new().map_err(err)?;
    let stream = tcp(&acc.in_host, acc.in_port)?;
    let mut pop = match acc.in_security.as_str() {
        "ssl" => Pop { r: BufReader::new(AnyStream::Tls(tls.connect(&acc.in_host, stream).map_err(err)?)) },
        _ => Pop { r: BufReader::new(AnyStream::Plain(stream)) },
    };
    let greet = pop.line()?;
    if !greet.starts_with("+OK") {
        return Err(format!("Server said: {greet}"));
    }
    if acc.in_security == "starttls" {
        pop.cmd("STLS")?;
        let AnyStream::Plain(s) = pop.r.into_inner() else { return Err("STLS failed".into()) };
        pop = Pop { r: BufReader::new(AnyStream::Tls(tls.connect(&acc.in_host, s).map_err(err)?)) };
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
    let mut out = Incoming { ids: vec![], errors: vec![] };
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
    use lettre::transport::smtp::authentication::{Credentials, Mechanism};
    use lettre::transport::smtp::client::{Tls, TlsParameters};
    use lettre::{SmtpTransport, Transport};
    let user = if !acc.out_username.is_empty() { acc.out_username.clone() } else if !acc.username.is_empty() { acc.username.clone() } else { acc.email.clone() };
    let (secret, mechs) = if acc.auth == "oauth2" {
        (access_token(conn, acc)?, vec![Mechanism::Xoauth2])
    } else {
        (acc.password.clone(), vec![Mechanism::Plain, Mechanism::Login])
    };
    let params = TlsParameters::new(acc.out_host.clone()).map_err(err)?;
    let tls = match acc.out_security.as_str() {
        "ssl" => Tls::Wrapper(params),
        "starttls" => Tls::Required(params),
        _ => Tls::None,
    };
    let mut b = SmtpTransport::builder_dangerous(&acc.out_host).port(acc.out_port as u16).tls(tls).timeout(Some(Duration::from_secs(30)));
    if !secret.is_empty() {
        b = b.credentials(Credentials::new(user, secret)).authentication(mechs);
    }
    b.build().send(email).map_err(|e| format!("Sending failed: {e}"))?;
    Ok(())
}

/// Tries logging in to the incoming and outgoing servers.
pub fn test_account(conn: &Connection, acc: &Account) -> R<Vec<String>> {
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
        use lettre::transport::smtp::client::{Tls, TlsParameters};
        let params = TlsParameters::new(acc.out_host.clone()).map_err(err)?;
        let tls = match acc.out_security.as_str() {
            "ssl" => Tls::Wrapper(params),
            "starttls" => Tls::Required(params),
            _ => Tls::None,
        };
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
    use super::*;

    #[test]
    fn decodes_redirect_values() {
        assert_eq!(urldec("4%2F0AbC-d_e.f"), "4/0AbC-d_e.f");
        assert_eq!(urldec("a+b%3D%3D"), "a b==");
        assert_eq!(urldec("100%"), "100%");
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
