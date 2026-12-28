//! Compose, drafts, sending, the Outbox, getting new mail and account management.

use crate::commands::{b64, AppState};
use crate::conn;
use crate::db::{self, err, Account, NewMessage, Record, R};
use crate::{filters, junk, net};
use base64::Engine;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::State;

fn mailbox(s: &str) -> Option<lettre::message::Mailbox> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    s.parse().ok().or_else(|| {
        let addr = s.rsplit('<').next()?.trim_end_matches('>').trim();
        let name = s.split('<').next().map(|n| n.trim().trim_matches('"').to_string());
        Some(lettre::message::Mailbox::new(name.filter(|n| !n.is_empty() && !n.contains('@')), addr.parse().ok()?))
    })
}

pub fn split_addrs(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut q = false;
    for ch in s.chars() {
        match ch {
            '"' => {
                q = !q;
                cur.push(ch)
            }
            ',' | ';' if !q => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

pub fn addr_of(s: &str) -> String {
    match (s.rfind('<'), s.rfind('>')) {
        (Some(a), Some(b)) if b > a => s[a + 1..b].trim().to_lowercase(),
        _ => s.trim().to_lowercase(),
    }
}

#[derive(Default, Clone)]
pub struct Outgoing {
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub reply_to: String,
    pub subject: String,
    pub html: String,
    pub text: String,
    pub is_html: bool,
    pub message_id: String,
    pub in_reply_to: String,
    pub refs: String,
    pub priority: i64,
    pub receipt: bool,
    pub attachments: Vec<(String, String, Vec<u8>)>,
    pub date: i64,
    pub pgp_sign: bool,
    pub pgp_encrypt: bool,
    /// an invitation, its cancellation, or the answer to one (iCalendar, with its METHOD)
    pub calendar: String,
}

#[derive(Clone)]
struct XPriority(String);
impl lettre::message::header::Header for XPriority {
    fn name() -> lettre::message::header::HeaderName {
        lettre::message::header::HeaderName::new_from_ascii_str("X-Priority")
    }
    fn parse(s: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self(s.into()))
    }
    fn display(&self) -> lettre::message::header::HeaderValue {
        lettre::message::header::HeaderValue::new(Self::name(), self.0.clone())
    }
}

#[derive(Clone)]
struct ReceiptTo(String);
impl lettre::message::header::Header for ReceiptTo {
    fn name() -> lettre::message::header::HeaderName {
        lettre::message::header::HeaderName::new_from_ascii_str("Disposition-Notification-To")
    }
    fn parse(s: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self(s.into()))
    }
    fn display(&self) -> lettre::message::header::HeaderValue {
        lettre::message::header::HeaderValue::new(Self::name(), self.0.clone())
    }
}

struct Picture {
    id: String,
    name: String,
    mime: String,
    data: Vec<u8>,
}

/// Takes the pictures out of an email's text (`src="data:image/png;base64,..."`) and puts a
/// reference to each in their place. The same picture twice is sent once.
fn take_pictures(html: &str) -> (String, Vec<Picture>) {
    use base64::Engine;
    let mut out = String::with_capacity(html.len().min(200_000));
    let mut list: Vec<Picture> = vec![];
    let mut rest = html;
    while let Some(i) = rest.find("data:image/") {
        let (before, from) = rest.split_at(i);
        out.push_str(before);
        let quote = before.chars().last().filter(|c| *c == '"' || *c == '\'');
        let is_src = before.trim_end_matches(['"', '\'']).to_ascii_lowercase().ends_with("src=");
        let end = quote.and_then(|q| from.find(q)).unwrap_or(0);
        let parsed = (is_src && end > 0).then(|| from[..end].split_once(";base64,")).flatten().and_then(|(head, b64)| {
            let mime = head["data:".len()..].split(';').next()?.to_ascii_lowercase();
            // a drawing (SVG) can hold scripts, and mail programs don't show it anyway
            let ext = match mime.as_str() { "image/png" => "png", "image/jpeg" | "image/jpg" => "jpg", "image/gif" => "gif", "image/webp" => "webp", "image/bmp" => "bmp", _ => return None };
            let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
            Some((mime, ext, base64::engine::general_purpose::STANDARD.decode(clean).ok()?))
        });
        match parsed {
            Some((mime, ext, data)) => {
                let at = list.iter().position(|p| p.data == data).unwrap_or_else(|| {
                    let n = list.len() + 1;
                    list.push(Picture { id: format!("picture{n}.{:08x}@tamurt", rand::random::<u32>()), name: format!("picture{n}.{ext}"), mime, data });
                    n - 1
                });
                out.push_str(&format!("cid:{}", list[at].id));
                rest = &from[end..];
            }
            None => {
                out.push_str("data:image/");
                rest = &from["data:image/".len()..];
            }
        }
    }
    out.push_str(rest);
    (out, list)
}

pub fn build_lettre(o: &Outgoing) -> R<lettre::Message> {
    use lettre::message::{header, Attachment, MultiPart, SinglePart};
    let from = mailbox(&o.from).ok_or_else(|| format!("The sender address '{}' is not valid", o.from))?;
    let mut b = lettre::Message::builder().from(from.clone()).subject(o.subject.clone());
    let mut any = false;
    for t in &o.to {
        b = b.to(mailbox(t).ok_or_else(|| format!("'{t}' is not a valid address"))?);
        any = true;
    }
    for t in &o.cc {
        b = b.cc(mailbox(t).ok_or_else(|| format!("'{t}' is not a valid address"))?);
        any = true;
    }
    for t in &o.bcc {
        b = b.bcc(mailbox(t).ok_or_else(|| format!("'{t}' is not a valid address"))?);
        any = true;
    }
    if !any {
        b = b.to(from.clone());
    }
    if let Some(r) = mailbox(&o.reply_to) {
        b = b.reply_to(r);
    }
    if !o.message_id.is_empty() {
        b = b.message_id(Some(format!("<{}>", o.message_id.trim_matches(|c| c == '<' || c == '>'))));
    }
    if !o.in_reply_to.is_empty() {
        b = b.in_reply_to(o.in_reply_to.clone());
    }
    if !o.refs.is_empty() {
        b = b.references(o.refs.clone());
    }
    let date = chrono::DateTime::from_timestamp_millis(o.date).unwrap_or_else(chrono::Utc::now);
    b = b.date(std::time::SystemTime::from(date));
    b = b.user_agent("Tamurt/1.0".into());
    if o.priority != 3 && o.priority != 0 {
        b = b.header(XPriority(o.priority.to_string()));
    }
    if o.receipt {
        b = b.header(ReceiptTo(o.from.clone()));
    }
    let text = if o.text.is_empty() { db::html_to_text(&o.html) } else { o.text.clone() };
    // Gmail and Outlook don't show pictures written into the text (data:...): each one travels as
    // a part of its own that the text points to
    let (html, pictures) = take_pictures(&o.html);
    let html_doc = format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\"></head><body>{html}</body></html>");
    let alt = || {
        let page = SinglePart::builder().header(header::ContentType::TEXT_HTML).body(html_doc.clone());
        let b = MultiPart::alternative().singlepart(SinglePart::builder().header(header::ContentType::TEXT_PLAIN).body(text.clone()));
        if pictures.is_empty() {
            return b.singlepart(page);
        }
        let mut rel = MultiPart::related().singlepart(page);
        for p in &pictures {
            let ct = header::ContentType::parse(&p.mime).unwrap_or(header::ContentType::parse("image/png").unwrap());
            rel = rel.singlepart(Attachment::new_inline_with_name(p.id.clone(), p.name.clone()).body(p.data.clone(), ct));
        }
        b.multipart(rel)
    };
    enum Body {
        Single(SinglePart),
        Multi(MultiPart),
    }
    let body = if !o.calendar.is_empty() {
        // calendars look for it in a text/calendar part beside the text (RFC 6047)
        let method = o.calendar.lines().find_map(|l| l.trim_end().strip_prefix("METHOD:")).unwrap_or("REPLY");
        let ct = header::ContentType::parse(&format!("text/calendar; charset=utf-8; method={method}")).map_err(err)?;
        let both = MultiPart::alternative()
            .singlepart(SinglePart::builder().header(header::ContentType::TEXT_PLAIN).body(text.clone()))
            .singlepart(SinglePart::builder().header(ct).body(o.calendar.clone()));
        // mail programs that don't know invitations can still open the file
        let ics = header::ContentType::parse("application/ics").map_err(err)?;
        Body::Multi(if method == "REPLY" { both } else { MultiPart::mixed().multipart(both).singlepart(Attachment::new("invite.ics".into()).body(o.calendar.clone(), ics)) })
    } else if o.attachments.is_empty() {
        if o.is_html {
            Body::Multi(alt())
        } else {
            Body::Single(SinglePart::builder().header(header::ContentType::TEXT_PLAIN).body(text.clone()))
        }
    } else {
        let mut mixed = if o.is_html {
            MultiPart::mixed().multipart(alt())
        } else {
            MultiPart::mixed().singlepart(SinglePart::builder().header(header::ContentType::TEXT_PLAIN).body(text.clone()))
        };
        for (name, mime, data) in &o.attachments {
            let ct = header::ContentType::parse(mime).unwrap_or_else(|_| header::ContentType::parse("application/octet-stream").unwrap());
            mixed = mixed.singlepart(Attachment::new(name.clone()).body(data.clone(), ct));
        }
        Body::Multi(mixed)
    };

    // OpenPGP (PGP/MIME, RFC 3156) and Autocrypt
    let from_addr = from.email.to_string();
    let recipients: Vec<String> = o.to.iter().chain(&o.cc).chain(&o.bcc).filter_map(|a| mailbox(a).map(|m| m.email.to_string())).collect();
    // with certificates instead (S/MIME), when the sender has one and it fits the recipients
    if let Some(own) = (o.pgp_sign || o.pgp_encrypt).then(|| crate::smime::takes(&from_addr, &recipients, o.pgp_encrypt)).filter(|t| *t).and_then(|_| crate::smime::own_for(&from_addr)) {
        let mut inner = match &body {
            Body::Single(p) => p.formatted(),
            Body::Multi(p) => p.formatted(),
        };
        let p7 = |kind: &str| header::ContentType::parse(kind).map_err(err);
        let file = |name: &str, kind: &str, data: Vec<u8>| -> R<SinglePart> {
            Ok(SinglePart::builder().header(p7(kind)?).header(header::ContentTransferEncoding::Base64).header(header::ContentDisposition::attachment(name)).body(data))
        };
        let mut outer = None;
        if o.pgp_sign {
            if inner.ends_with(b"\r\n") {
                inner.truncate(inner.len() - 2);
            }
            let sig = crate::smime::sign(&inner, &own)?;
            let m = MultiPart::signed("application/pkcs7-signature".into(), "sha-256".into());
            let m = match body {
                Body::Single(p) => m.singlepart(p),
                Body::Multi(p) => m.multipart(p),
            };
            let m = m.singlepart(file("smime.p7s", "application/pkcs7-signature; name=\"smime.p7s\"", sig)?);
            inner = m.formatted();
            outer = Some(m);
        }
        if o.pgp_encrypt {
            let sealed = crate::smime::encrypt(&inner, &own, &recipients)?;
            return b.singlepart(file("smime.p7m", "application/pkcs7-mime; smime-type=enveloped-data; name=\"smime.p7m\"", sealed)?).map_err(err);
        }
        return b.multipart(outer.ok_or("Nothing to sign.")?).map_err(err);
    }
    let plan = crate::openpgp::plan(&from_addr, &recipients, o.pgp_sign, o.pgp_encrypt)?;
    if let Some(ac) = &plan.autocrypt {
        // a long key: folded by hand so no line goes over the mail limit
        let (head, data) = ac.split_once("keydata=").unwrap_or((ac.as_str(), ""));
        let folded: Vec<String> = data.as_bytes().chunks(72).map(|c| String::from_utf8_lossy(c).to_string()).collect();
        let value = format!("{head}keydata=\r\n {}", folded.join("\r\n "));
        b = b.raw_header(header::HeaderValue::dangerous_new_pre_encoded(
            header::HeaderName::new_from_ascii_str("Autocrypt"),
            ac.clone(),
            value,
        ));
    }
    let inner_bytes = |b: &Body| match b {
        Body::Single(p) => p.formatted(),
        Body::Multi(p) => p.formatted(),
    };
    if o.pgp_encrypt {
        let armored = crate::openpgp::encrypt(&inner_bytes(&body), &plan.encrypt_to, plan.sign.as_ref())?;
        let outer = MultiPart::encrypted("application/pgp-encrypted".into())
            .singlepart(
                SinglePart::builder()
                    .header(header::ContentType::parse("application/pgp-encrypted").map_err(err)?)
                    .body("Version: 1".to_string()),
            )
            .singlepart(
                SinglePart::builder()
                    .header(header::ContentType::parse("application/octet-stream; name=\"encrypted.asc\"").map_err(err)?)
                    .header(header::ContentDisposition::inline_with_name("encrypted.asc"))
                    .body(armored),
            );
        return b.multipart(outer).map_err(err);
    }
    if o.pgp_sign {
        let key = plan.sign.as_ref().ok_or("No key to sign with.")?;
        // RFC 3156: the signature covers the part exactly as sent, without the line break before the boundary
        let mut data = inner_bytes(&body);
        if data.ends_with(b"\r\n") {
            data.truncate(data.len() - 2);
        }
        let sig = crate::openpgp::sign_detached(&data, key)?;
        let outer = MultiPart::signed("application/pgp-signature".into(), "pgp-sha256".into());
        let outer = match body {
            Body::Single(p) => outer.singlepart(p),
            Body::Multi(p) => outer.multipart(p),
        };
        let outer = outer.singlepart(
            SinglePart::builder()
                .header(header::ContentType::parse("application/pgp-signature; name=\"signature.asc\"").map_err(err)?)
                .header(header::ContentDisposition::attachment("signature.asc"))
                .body(sig),
        );
        return b.multipart(outer).map_err(err);
    }
    match body {
        Body::Single(p) => b.singlepart(p),
        Body::Multi(p) => b.multipart(p),
    }
    .map_err(err)
}

pub fn outgoing_from_db(c: &Connection, id: i64) -> R<Outgoing> {
    let m = db::full_message(c, id)?;
    let atts: Vec<(String, String, Vec<u8>)> = {
        let mut st = c.prepare("SELECT filename,mime,data FROM attachments WHERE message_id=?1").map_err(err)?;
        let v = st
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(err)?
            .flatten()
            .collect();
        v
    };
    let from = if m.header.from_name.is_empty() { m.header.from_addr.clone() } else { format!("{} <{}>", m.header.from_name, m.header.from_addr) };
    Ok(Outgoing {
        from,
        to: split_addrs(&m.header.to),
        cc: split_addrs(&m.header.cc),
        bcc: split_addrs(&m.bcc),
        reply_to: m.reply_to.clone(),
        subject: m.header.subject.clone(),
        html: m.body_html.clone(),
        text: m.body_text.clone(),
        is_html: !m.body_html.is_empty(),
        message_id: m.header.message_id.clone(),
        in_reply_to: m.header.in_reply_to.clone(),
        refs: m.refs.clone(),
        priority: m.header.priority,
        receipt: false,
        attachments: atts,
        date: m.header.date,
        pgp_sign: false,
        pgp_encrypt: false,
        calendar: String::new(),
    })
}

// ---------------------------------------------------------------- compose model

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ComposeAttachment {
    pub existing_id: Option<i64>,
    pub filename: String,
    pub mime: String,
    pub data_b64: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Compose {
    pub draft_id: Option<i64>,
    pub account_id: i64,
    pub from_name: String,
    pub from_addr: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub reply_to: String,
    pub subject: String,
    pub body_html: String,
    pub body_text: String,
    pub is_html: bool,
    pub attachments: Vec<ComposeAttachment>,
    pub in_reply_to: String,
    pub references: String,
    pub priority: i64,
    pub receipt: bool,
    pub reply_of_id: Option<i64>,
    pub forward_of_id: Option<i64>,
    /// OpenPGP: sign with your key / encrypt to every recipient's key
    pub pgp_sign: bool,
    pub pgp_encrypt: bool,
    /// send at this time (ms) instead of now
    pub send_at: Option<i64>,
    /// an invitation, its cancellation, or the answer to one: the part that calendars read
    pub calendar: String,
    /// remind me if nobody replies within this many days (0 = no reminder)
    pub follow_up_days: i64,
    /// remind me if nobody has replied by then (ms)
    pub follow_up_at: Option<i64>,
    /// one of many personal emails that were sent together
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
}

fn load_attachments(c: &Connection, atts: &[ComposeAttachment]) -> R<Vec<(String, String, Vec<u8>)>> {
    let mut out = vec![];
    for a in atts {
        if let Some(d) = &a.data_b64 {
            out.push((a.filename.clone(), a.mime.clone(), b64().decode(d).map_err(err)?));
        } else if let Some(id) = a.existing_id {
            let data: Vec<u8> = c.query_row("SELECT data FROM attachments WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
            out.push((a.filename.clone(), a.mime.clone(), data));
        }
    }
    Ok(out)
}

fn compose_to_new(c: &Connection, m: &Compose, folder_id: i64, account_id: i64) -> R<NewMessage> {
    let text = if m.is_html { db::html_to_text(&m.body_html) } else { m.body_text.clone() };
    let mut meta = serde_json::to_value(m).map_err(err)?;
    if let Some(arr) = meta["attachments"].as_array_mut() {
        for a in arr.iter_mut() {
            a["dataB64"] = Value::Null;
        }
    }
    Ok(NewMessage {
        folder_id,
        account_id,
        in_reply_to: m.in_reply_to.clone(),
        refs: m.references.clone(),
        from_name: m.from_name.clone(),
        from_addr: m.from_addr.clone(),
        to: m.to.join(", "),
        cc: m.cc.join(", "),
        bcc: m.bcc.join(", "),
        reply_to: m.reply_to.clone(),
        subject: m.subject.clone(),
        date: db::now_ms(),
        body_html: if m.is_html { m.body_html.clone() } else { String::new() },
        body_text: text,
        read: true,
        priority: if m.priority == 0 { 3 } else { m.priority },
        attachments: load_attachments(c, &m.attachments)?,
        compose_meta: meta.to_string(),
        ..Default::default()
    })
}

#[tauri::command]
pub fn save_draft(state: State<AppState>, m: Compose) -> R<i64> {
    let c = conn!(state);
    let drafts = db::ensure_role_folder(&c, m.account_id, "drafts")?;
    let mut nm = compose_to_new(&c, &m, drafts, m.account_id)?;
    // a Message-ID of its own, so the copy on the server is recognised as this draft
    nm.message_id = format!("<{}.{}@{}>", db::now_ms(), rand::random::<u32>(), m.from_addr.split('@').nth(1).unwrap_or("tamurt.local"));
    let acc = db::account(&c, m.account_id)?;
    let remote: String = c.query_row("SELECT remote_path FROM folders WHERE id=?1", [drafts], |r| r.get(0)).unwrap_or_default();
    let upload = acc.kind == "imap" && !remote.is_empty() && !db::setting_bool(&c, "app.offline", false);
    let mut raw = vec![];
    if upload {
        let mut plain = m.clone();
        plain.pgp_encrypt = false;
        plain.pgp_sign = false;
        raw = build_lettre(&outgoing_of(&plain, &nm))?.formatted();
        nm.raw = Some(raw.clone());
    }
    let old_mid: Option<String> = m
        .draft_id
        .and_then(|d| c.query_row("SELECT message_id FROM messages WHERE id=?1", [d], |r| r.get(0)).ok());
    let id = db::insert_message(&c, &nm)?;
    if let Some(old) = m.draft_id {
        c.execute("DELETE FROM messages WHERE id=?1 AND id<>?2", params![old, id]).map_err(err)?;
    }
    if upload {
        // on the server too (in the background), replacing the version saved before
        let path = state.db_path.clone();
        crate::commands::server_queue(Box::new(move || {
            let Ok(c) = db::open(&path) else { return };
            match net::imap_put_draft(&c, &acc, &remote, old_mid.as_deref(), &raw) {
                Ok(Some(uid)) => {
                    let _ = c.execute("UPDATE messages SET remote_uid=?2 WHERE id=?1 AND remote_uid=0", params![id, uid as i64]);
                }
                Ok(None) => {}
                Err(e) => eprintln!("draft upload: {e}"),
            }
        }));
    }
    Ok(id)
}

/// Removes a draft that was sent (or queued to be sent), here and on the server.
fn drop_draft(c: &Connection, draft_id: i64) -> R<()> {
    let row: Option<(i64, String, String)> = c
        .query_row(
            "SELECT m.account_id, f.remote_path, m.message_id FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.id=?1",
            [draft_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();
    c.execute("DELETE FROM messages WHERE id=?1", [draft_id]).map_err(err)?;
    if let (Some((acc_id, remote, mid)), Some(path)) = (row, c.path().map(std::path::PathBuf::from)) {
        if !remote.is_empty() && !mid.is_empty() {
            if let Ok(acc) = db::account(c, acc_id) {
                if acc.kind == "imap" {
                    crate::commands::server_queue(Box::new(move || {
                        if let Ok(c) = db::open(&path) {
                            if let Err(e) = net::imap_drop_draft(&c, &acc, &remote, &mid) {
                                eprintln!("draft removal: {e}");
                            }
                        }
                    }));
                }
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub fn save_template(state: State<AppState>, m: Compose) -> R<i64> {
    let c = conn!(state);
    let f = db::ensure_role_folder(&c, m.account_id, "templates")?;
    let nm = compose_to_new(&c, &m, f, m.account_id)?;
    db::insert_message(&c, &nm)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    sent_id: i64,
    queued: bool,
    delivered_locally: i64,
    note: String,
    /// when the message will go out (undo send or scheduled), 0 = sent already
    send_at: i64,
    /// it can still be taken back (undo send)
    undo: bool,
}

fn collect_addresses(c: &Connection, m: &Compose) -> R<()> {
    if !db::setting_bool(c, "compose.collectAddresses", true) {
        return Ok(());
    }
    let books = db::records(c, "book")?;
    let Some(collected) = books.iter().find(|b| b.data["kind"] == "collected") else { return Ok(()) };
    let contacts = db::records(c, "contact")?;
    for a in m.to.iter().chain(m.cc.iter()).chain(m.bcc.iter()) {
        let addr = addr_of(a);
        if addr.is_empty() || contacts.iter().any(|ct| ct.data["email"].as_str().map(|e| e.to_lowercase()) == Some(addr.clone())) {
            continue;
        }
        let name = a.split('<').next().unwrap_or("").trim().trim_matches('"').to_string();
        db::save_record(c, &Record { id: 0, kind: "contact".into(), parent_id: collected.id, data: json!({
            "firstName": "", "lastName": "", "displayName": if name.is_empty() || name.contains('@') { addr.clone() } else { name }, "email": addr, "favorite": false
        })})?;
    }
    Ok(())
}

/// Delivers a composed message: SMTP for real accounts, local delivery for sample ones.
/// The email to build from what the editor holds (also used for drafts on the server).
fn outgoing_of(m: &Compose, nm: &NewMessage) -> Outgoing {
    let from = if m.from_name.is_empty() { m.from_addr.clone() } else { format!("{} <{}>", m.from_name, m.from_addr) };
    Outgoing {
        from,
        to: m.to.clone(),
        cc: m.cc.clone(),
        bcc: m.bcc.clone(),
        reply_to: m.reply_to.clone(),
        subject: m.subject.clone(),
        html: m.body_html.clone(),
        text: nm.body_text.clone(),
        is_html: m.is_html,
        message_id: nm.message_id.clone(),
        in_reply_to: m.in_reply_to.clone(),
        refs: m.references.clone(),
        priority: nm.priority,
        receipt: m.receipt,
        attachments: nm.attachments.clone(),
        date: nm.date,
        pgp_sign: m.pgp_sign,
        pgp_encrypt: m.pgp_encrypt,
        calendar: m.calendar.clone(),
    }
}

fn deliver(c: &Connection, m: &Compose) -> R<SendResult> {
    let acc = db::account(c, m.account_id)?;
    let sent = db::ensure_role_folder(c, acc.id, "sent")?;
    let mut nm = compose_to_new(c, m, sent, acc.id)?;
    nm.message_id = format!("<{}.{}@{}>", db::now_ms(), rand::random::<u32>(), m.from_addr.split('@').nth(1).unwrap_or("tamurt.local"));
    let out = outgoing_of(m, &nm);
    let email = build_lettre(&out)?;
    let raw = email.formatted();
    let delivered_locally = 0;
    let note = match acc.kind.as_str() {
        "imap" | "pop3" => {
            net::smtp_send(c, &acc, &email)?;
            "Message sent.".to_string()
        }
        _ => "This account has no mail server, so the message was only saved in Sent.".to_string(),
    };
    nm.raw = Some(raw.clone());
    if m.pgp_encrypt || m.pgp_sign {
        nm.security = crate::openpgp::Security {
            encrypted: m.pgp_encrypt,
            signature: if m.pgp_sign { "good".into() } else { String::new() },
            signer: m.from_addr.clone(),
            ..Default::default()
        }
        .to_json();
    }
    let sent_id = db::insert_message(c, &nm)?;
    if let Some(r) = m.reply_of_id {
        c.execute("UPDATE messages SET replied=1 WHERE id=?1", [r]).map_err(err)?;
    }
    if let Some(f) = m.forward_of_id {
        c.execute("UPDATE messages SET forwarded=1 WHERE id=?1", [f]).map_err(err)?;
    }
    collect_addresses(c, m)?;
    let now = db::now_ms();
    let by = m.follow_up_at.filter(|t| *t > 0).or((m.follow_up_days > 0).then_some(now + m.follow_up_days * 86_400_000));
    if let Some(due) = by {
        // an email that was scheduled for after that day waits one day
        crate::waiting::start(c, acc.id, &nm.message_id, &m.subject, &m.to.join(", "), now, if due > now { due } else { now + 86_400_000 })?;
    }
    filters::run_for_message(c, acc.id, sent_id, "afterSend")?;
    if acc.kind == "imap" {
        let sent_path: String = c.query_row("SELECT remote_path FROM folders WHERE id=?1", [sent], |r| r.get(0)).unwrap_or_default();
        // Gmail, Proton and Microsoft 365 store sent mail themselves
        if !sent_path.is_empty() && !acc.in_host.contains("gmail") && !net::is_bridge(&acc) && !crate::graphmail::is_graph(&acc) {
            let _ = net::imap_append(c, &acc, &sent_path, &raw);
        }
    }
    Ok(SendResult { sent_id, queued: false, delivered_locally, note, send_at: 0, undo: false })
}

pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(err)?
}

#[tauri::command]
pub async fn send_message(state: State<'_, AppState>, m: Compose, later: bool) -> R<SendResult> {
    if m.to.is_empty() && m.cc.is_empty() && m.bcc.is_empty() {
        return Err("Please add at least one recipient.".into());
    }
    for a in m.to.iter().chain(m.cc.iter()).chain(m.bcc.iter()) {
        if !addr_of(a).contains('@') {
            return Err(format!("'{a}' is not a valid email address."));
        }
    }
    let path = state.db_path.clone();
    blocking(move || {
        let c = db::open(&path)?;
        let offline = db::setting_bool(&c, "app.offline", false);
        if later || offline {
            let local = db::local_account_id(&c)?;
            let outbox = db::ensure_role_folder(&c, local, "outbox")?;
            let nm = compose_to_new(&c, &m, outbox, local)?;
            let id = db::insert_message(&c, &nm)?;
            if let Some(d) = m.draft_id {
                drop_draft(&c, d)?;
            }
            return Ok(SendResult { sent_id: id, queued: true, delivered_locally: 0, note: "Saved to the Outbox. It will be sent when you choose Send Unsent Messages.".into(), send_at: 0, undo: false });
        }
        // undo send and scheduled send: the message waits in the Outbox until its time,
        // and the scheduler sends it (also after a restart, if Tamurt was closed meanwhile)
        // an answer to an invitation goes at once: it can be changed by answering again
        let undo_secs = if m.calendar.is_empty() { db::get_setting(&c, "compose.undoSeconds").and_then(|v| v.as_i64()).unwrap_or(10) } else { 0 };
        let scheduled = m.send_at.filter(|t| *t > db::now_ms() + 1000);
        if scheduled.is_some() || undo_secs > 0 {
            let send_at = scheduled.unwrap_or_else(|| db::now_ms() + undo_secs * 1000);
            let id = queue(&c, &m, send_at, scheduled.is_none())?;
            if let Some(d) = m.draft_id {
                drop_draft(&c, d)?;
            }
            let note = if scheduled.is_some() { "Scheduled. It will be sent at the chosen time.".to_string() } else { "Sending...".to_string() };
            return Ok(SendResult { sent_id: id, queued: true, delivered_locally: 0, note, send_at, undo: scheduled.is_none() });
        }
        let r = deliver(&c, &m)?;
        if let Some(d) = m.draft_id {
            drop_draft(&c, d)?;
        }
        Ok(r)
    })
    .await
}

/// One person's copy of an email that goes to many, each with their own words.
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Personal {
    pub to: String,
    pub subject: String,
    pub body_html: String,
    pub body_text: String,
}

/// Puts one email per person in the Outbox, `gap` seconds apart, so the provider doesn't take
/// them for spam. Returns the group's name, to take back the ones that haven't gone.
#[tauri::command]
pub async fn send_personal(state: State<'_, AppState>, m: Compose, people: Vec<Personal>, gap: i64, start: Option<i64>) -> R<(String, i64)> {
    let path = state.db_path.clone();
    blocking(move || queue_personal(&db::open(&path)?, &m, &people, gap, start)).await
}

pub fn queue_personal(c: &Connection, m: &Compose, people: &[Personal], gap: i64, start: Option<i64>) -> R<(String, i64)> {
    if people.is_empty() {
        return Err("There is nobody to send to.".into());
    }
    if let Some(p) = people.iter().find(|p| !addr_of(&p.to).contains('@')) {
        return Err(format!("'{}' is not a valid email address, so nothing was sent.", p.to));
    }
    let group = format!("{:x}{:08x}", db::now_ms(), rand::random::<u32>());
    let undo = db::get_setting(c, "compose.undoSeconds").and_then(|v| v.as_i64()).unwrap_or(10).max(5) * 1000;
    let first = start.filter(|t| *t > db::now_ms()).unwrap_or_else(|| db::now_ms() + undo);
    // all or none: a problem with the last one must not leave half of them waiting
    let tx = c.unchecked_transaction().map_err(err)?;
    for (i, p) in people.iter().enumerate() {
        let one = Compose {
            to: vec![p.to.clone()], cc: vec![], bcc: vec![], subject: p.subject.clone(), body_html: p.body_html.clone(), body_text: p.body_text.clone(),
            draft_id: None, group: group.clone(), ..m.clone()
        };
        queue(c, &one, first + i as i64 * gap.clamp(0, 3600) * 1000, false)?;
    }
    if let Some(d) = m.draft_id {
        drop_draft(c, d)?;
    }
    tx.commit().map_err(err)?;
    Ok((group, first))
}

/// Takes back every email of a group that hasn't gone yet; returns how many.
#[tauri::command]
pub fn cancel_personal(state: State<AppState>, group: String) -> R<usize> {
    let c = conn!(state);
    c.execute("DELETE FROM messages WHERE compose_meta<>'' AND json_valid(compose_meta) AND json_extract(compose_meta,'$.group')=?1 AND json_extract(compose_meta,'$.sending') IS NULL AND folder_id IN (SELECT id FROM folders WHERE role='outbox')", [group])
        .map_err(err)
}

/// Puts a message in the Outbox to go out at `send_at`.
pub fn queue(c: &Connection, m: &Compose, send_at: i64, undo: bool) -> R<i64> {
    let local = db::local_account_id(c)?;
    let outbox = db::ensure_role_folder(c, local, "outbox")?;
    let mut m2 = m.clone();
    m2.send_at = Some(send_at);
    let mut nm = compose_to_new(c, &m2, outbox, local)?;
    let mut meta: Value = serde_json::from_str(&nm.compose_meta).map_err(err)?;
    meta["undo"] = json!(undo);
    nm.compose_meta = meta.to_string();
    db::insert_message(c, &nm)
}

/// Takes back a message that is waiting to be sent; returns it to reopen in the editor.
#[tauri::command]
pub fn cancel_send(state: State<AppState>, id: i64) -> R<Compose> {
    let c = conn!(state);
    let meta: String = c
        .query_row("SELECT compose_meta FROM messages WHERE id=?1", [id], |r| r.get(0))
        .map_err(|_| "Too late: the message was already sent.".to_string())?;
    let mut m: Compose = serde_json::from_str(&meta).map_err(err)?;
    let atts: Vec<(String, String, Vec<u8>)> = {
        let mut st = c.prepare("SELECT filename, mime, data FROM attachments WHERE message_id=?1").map_err(err)?;
        let v = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.flatten().collect();
        v
    };
    // only if the scheduler has not picked it up yet
    let n = c
        .execute("DELETE FROM messages WHERE id=?1 AND json_extract(compose_meta,'$.sending') IS NULL", [id])
        .map_err(err)?;
    if n == 0 {
        return Err("Too late: the message is being sent.".into());
    }
    use base64::Engine;
    m.attachments = atts
        .into_iter()
        .map(|(f, mi, d)| ComposeAttachment { existing_id: None, filename: f, mime: mi, data_b64: Some(base64::engine::general_purpose::STANDARD.encode(d)) })
        .collect();
    m.send_at = None;
    m.draft_id = None;
    Ok(m)
}

/// Sends every Outbox message whose time has come. Returns (subject, result) for each.
pub fn send_due(c: &Connection) -> R<Vec<(i64, String, R<()>)>> {
    let local = db::local_account_id(c)?;
    let outbox = db::ensure_role_folder(c, local, "outbox")?;
    let now = db::now_ms();
    let rows: Vec<i64> = {
        let mut st = c
            .prepare(
                "SELECT id FROM messages WHERE folder_id=?1 AND json_extract(compose_meta,'$.sendAt') > 0
                 AND json_extract(compose_meta,'$.sendAt') <= ?2 AND json_extract(compose_meta,'$.sending') IS NULL ORDER BY id",
            )
            .map_err(err)?;
        let v = st.query_map(params![outbox, now], |r| r.get(0)).map_err(err)?.flatten().collect();
        v
    };
    let mut out = vec![];
    for id in rows {
        // claim it, so Undo can no longer take it back
        let claimed = c
            .execute(
                "UPDATE messages SET compose_meta=json_set(compose_meta,'$.sending',1) WHERE id=?1 AND json_extract(compose_meta,'$.sending') IS NULL",
                [id],
            )
            .map_err(err)?;
        if claimed == 0 {
            continue;
        }
        let meta: String = c.query_row("SELECT compose_meta FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
        let Ok(mut m) = serde_json::from_str::<Compose>(&meta) else { continue };
        let atts: Vec<(i64, String, String)> = {
            let mut st = c.prepare("SELECT id, filename, mime FROM attachments WHERE message_id=?1").map_err(err)?;
            let v = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.flatten().collect();
            v
        };
        m.attachments = atts.into_iter().map(|(aid, f, mi)| ComposeAttachment { existing_id: Some(aid), filename: f, mime: mi, data_b64: None }).collect();
        m.draft_id = None;
        m.send_at = None;
        match deliver(c, &m) {
            Ok(_) => {
                c.execute("DELETE FROM messages WHERE id=?1", [id]).map_err(err)?;
                out.push((id, m.subject.clone(), Ok(())));
            }
            Err(e) => {
                // try again in 5 minutes, and show why it failed
                c.execute(
                    "UPDATE messages SET compose_meta=json_set(json_remove(compose_meta,'$.sending'),'$.sendAt',?2,'$.sendError',?3) WHERE id=?1",
                    params![id, db::now_ms() + 300_000, e],
                )
                .map_err(err)?;
                out.push((id, m.subject.clone(), Err(e)));
            }
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn send_outbox(state: State<'_, AppState>) -> R<Value> {
    let path = state.db_path.clone();
    blocking(move || {
        let c = db::open(&path)?;
        let local = db::local_account_id(&c)?;
        let outbox = db::ensure_role_folder(&c, local, "outbox")?;
        let rows: Vec<(i64, String)> = {
            // messages scheduled for later wait for their time
            let mut st = c
                .prepare("SELECT id, compose_meta FROM messages WHERE folder_id=?1 AND COALESCE(json_extract(compose_meta,'$.sendAt'),0) <= ?2 AND json_extract(compose_meta,'$.sending') IS NULL ORDER BY id")
                .map_err(err)?;
            let v = st.query_map(params![outbox, db::now_ms()], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.flatten().collect();
            v
        };
        let mut sent = 0;
        let mut errors = vec![];
        for (id, meta) in rows {
            let Ok(mut m) = serde_json::from_str::<Compose>(&meta) else { continue };
            let atts: Vec<(i64, String, String)> = {
                let mut st = c.prepare("SELECT id, filename, mime FROM attachments WHERE message_id=?1").map_err(err)?;
                let v = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.flatten().collect();
                v
            };
            m.attachments = atts.into_iter().map(|(aid, f, mi)| ComposeAttachment { existing_id: Some(aid), filename: f, mime: mi, data_b64: None }).collect();
            m.draft_id = None;
            match deliver(&c, &m) {
                Ok(_) => {
                    c.execute("DELETE FROM messages WHERE id=?1", [id]).map_err(err)?;
                    sent += 1;
                }
                Err(e) => errors.push(format!("{}: {e}", m.subject)),
            }
        }
        Ok(json!({"sent": sent, "errors": errors}))
    })
    .await
}

// ---------------------------------------------------------------- receive

#[derive(Serialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NewMailItem {
    pub id: i64,
    pub account_id: i64,
    /// the account's address
    pub account: String,
    pub folder_id: i64,
    pub from: String,
    pub subject: String,
    pub snippet: String,
    pub junk: bool,
    /// in a muted conversation: no notification
    pub muted: bool,
    /// primary, promotions, social, updates, forums ("" = not sorted)
    pub category: String,
    /// arrives without an alert or a sound (quiet hours, or its account's choice)
    pub silent: bool,
    /// the account's sound: default, soft, chime, bell, drop, none
    pub sound: String,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GetMailResult {
    new_mail: Vec<NewMailItem>,
    errors: Vec<String>,
    checked: Vec<i64>,
}

pub fn process_incoming(c: &Connection, acc: &Account, id: i64) -> R<NewMailItem> {
    let (subject, from_addr, from_name, body): (String, String, String, String) = c
        .query_row("SELECT subject, from_addr, from_name, body_text FROM messages WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(err)?;
    let from = format!("{from_name} {from_addr}");
    let (silent, sound) = crate::notify::how(c, acc.id, &from_addr, chrono::Local::now().naive_local());
    let muted = crate::everyday::inherit(c, id)?;
    let mut is_junk = crate::everyday::is_blocked(c, &from_addr);
    if is_junk {
        c.execute("UPDATE messages SET junk=1 WHERE id=?1", [id]).map_err(err)?;
        let j = db::ensure_role_folder(c, acc.id, "junk")?;
        crate::commands::move_everywhere(c, &[id], j)?;
    }
    let trusted = db::setting_bool(c, "junk.trustContacts", true)
        && db::records(c, "contact")?.iter().any(|r| r.data["email"].as_str().map(|e| e.eq_ignore_ascii_case(&from_addr)).unwrap_or(false));
    if !is_junk && acc.junk_enabled && !trusted {
        let score = junk::score(c, &subject, &from, &body);
        is_junk = score >= junk::JUNK_THRESHOLD;
        c.execute("UPDATE messages SET junk_score=?2, junk=?3 WHERE id=?1", params![id, score, is_junk as i64]).map_err(err)?;
        if is_junk {
            if acc.junk_mark_read {
                c.execute("UPDATE messages SET is_read=1 WHERE id=?1", [id]).map_err(err)?;
                crate::commands::flag_everywhere(c, &[id], "read");
            }
            if acc.junk_move {
                let j = db::ensure_role_folder(c, acc.id, "junk")?;
                // on the server too, or the next sync would bring it back to the Inbox
                crate::commands::move_everywhere(c, &[id], j)?;
            }
        }
    }
    if !is_junk {
        // a guest's answer shows on the event
        if let Err(e) = crate::meet::take_answers(c, id, &from_addr) {
            eprintln!("an answer to an invitation: {e}");
        }
        filters::run_for_message(c, acc.id, id, "newMail")?;
    }
    let (folder_id, snippet, category): (i64, String, String) = c
        .query_row("SELECT folder_id, snippet, category FROM messages WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(err)?;
    Ok(NewMailItem {
        id,
        account_id: acc.id,
        account: acc.email.clone(),
        folder_id,
        from: if from_name.is_empty() { from_addr } else { from_name },
        subject,
        snippet,
        junk: is_junk,
        muted,
        category,
        silent,
        sound,
    })
}

#[tauri::command]
pub async fn get_new_mail(app: tauri::AppHandle, state: State<'_, AppState>, account_id: Option<i64>) -> R<GetMailResult> {
    // the background connections reconnect too (they may be dead after sleep)
    net::wake_all();
    let path = state.db_path.clone();
    blocking(move || {
        let c = db::open(&path)?;
        let mut res = GetMailResult::default();
        if db::setting_bool(&c, "app.offline", false) {
            res.errors.push("Tamurt is working offline. Go online to get messages.".into());
            return Ok(res);
        }
        let all = db::accounts(&c)?;
        for acc in all.into_iter().filter(|a| account_id.map(|x| x == a.id).unwrap_or(true)) {
            if crate::notify::paused(&c, acc.id) {
                if account_id.is_some() {
                    res.errors.push(format!("{} is paused. Resume it in Settings > Accounts to check for mail.", acc.name));
                }
                continue;
            }
            res.checked.push(acc.id);
            let ids: Vec<i64> = match acc.kind.as_str() {
                "imap" => match net::imap_sync(&c, &acc) {
                    Ok(inc) => {
                        res.errors.extend(inc.errors.into_iter().map(|e| format!("{}: {e}", acc.name)));
                        inc.ids
                    }
                    Err(e) => {
                        res.errors.push(format!("{}: {e}", acc.name));
                        vec![]
                    }
                },
                "pop3" => match net::pop_sync(&c, &acc) {
                    Ok(inc) => inc.ids,
                    Err(e) => {
                        res.errors.push(format!("{}: {e}", acc.name));
                        vec![]
                    }
                },
                _ => vec![],
            };
            for id in ids {
                let role: String = c
                    .query_row("SELECT f.role FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.id=?1", [id], |r| r.get(0))
                    .unwrap_or_default();
                if role == "inbox" {
                    res.new_mail.push(process_incoming(&c, &acc, id)?);
                }
            }
        }
        crate::tray::notify_new_mail(&app, &res.new_mail);
        Ok(res)
    })
    .await
}

// ---------------------------------------------------------------- accounts

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountInput {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub full_name: String,
    pub kind: String,
    pub in_host: String,
    pub in_port: i64,
    pub in_security: String,
    pub out_host: String,
    pub out_port: i64,
    pub out_security: String,
    pub username: String,
    pub out_username: String,
    pub password: Option<String>,
    pub auth: String,
    pub oauth_provider: String,
    pub check_on_start: bool,
    pub check_every: i64,
    pub leave_on_server: bool,
    pub junk_enabled: bool,
    pub junk_move: bool,
    pub junk_mark_read: bool,
}

fn input_to_account(a: &AccountInput, password: String) -> Account {
    Account {
        id: a.id,
        name: a.name.clone(),
        email: a.email.clone(),
        full_name: a.full_name.clone(),
        kind: a.kind.clone(),
        in_host: a.in_host.trim().into(),
        in_port: a.in_port,
        in_security: a.in_security.clone(),
        out_host: a.out_host.trim().into(),
        out_port: a.out_port,
        out_security: a.out_security.clone(),
        username: a.username.trim().into(),
        out_username: a.out_username.trim().into(),
        has_password: !password.is_empty(),
        password,
        auth: if a.auth.is_empty() { "password".into() } else { a.auth.clone() },
        oauth_provider: a.oauth_provider.clone(),
        ..Default::default()
    }
}

#[tauri::command]
pub fn save_account(state: State<AppState>, a: AccountInput) -> R<i64> {
    let c = conn!(state);
    save_account_in(&c, &a)
}

pub fn save_account_in(c: &Connection, a: &AccountInput) -> R<i64> {
    let auth = if a.auth.is_empty() { "password".to_string() } else { a.auth.clone() };
    if a.id > 0 {
        c.execute(
            "UPDATE accounts SET name=?2,email=?3,full_name=?4,in_host=?5,in_port=?6,in_security=?7,out_host=?8,out_port=?9,out_security=?10,username=?11,out_username=?12,auth=?13,oauth_provider=?14,check_on_start=?15,check_every=?16,leave_on_server=?17,junk_enabled=?18,junk_move=?19,junk_mark_read=?20 WHERE id=?1",
            params![a.id, a.name, a.email, a.full_name, a.in_host.trim(), a.in_port, a.in_security, a.out_host.trim(), a.out_port, a.out_security, a.username.trim(), a.out_username.trim(), auth, a.oauth_provider, a.check_on_start as i64, a.check_every, a.leave_on_server as i64, a.junk_enabled as i64, a.junk_move as i64, a.junk_mark_read as i64],
        )
        .map_err(err)?;
        if let Some(p) = &a.password {
            c.execute("UPDATE accounts SET password=?2 WHERE id=?1", params![a.id, crate::secrets::seal(p)?]).map_err(err)?;
        }
        return Ok(a.id);
    }
    let order: i64 = c.query_row("SELECT COALESCE(MAX(sort_order),0)+1 FROM accounts WHERE kind<>'local'", [], |r| r.get(0)).map_err(err)?;
    c.execute(
        "INSERT INTO accounts(name,email,full_name,kind,in_host,in_port,in_security,out_host,out_port,out_security,username,out_username,password,auth,oauth_provider,check_on_start,check_every,leave_on_server,junk_enabled,junk_move,junk_mark_read,sort_order,created)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,1,10,1,1,1,0,?16,?17)",
        params![
            if a.name.is_empty() { a.email.clone() } else { a.name.clone() }, a.email, a.full_name, a.kind, a.in_host.trim(), a.in_port, a.in_security, a.out_host.trim(), a.out_port, a.out_security,
            a.username.trim(), a.out_username.trim(), crate::secrets::seal(a.password.as_deref().unwrap_or_default())?, auth, a.oauth_provider, order, db::now_ms()
        ],
    )
    .map_err(err)?;
    let id = c.last_insert_rowid();
    for role in ["inbox", "drafts", "sent", "archive", "junk", "trash"] {
        db::ensure_role_folder(c, id, role)?;
    }
    if a.kind == "pop3" {
        db::ensure_role_folder(c, id, "templates")?;
    }
    db::save_record(c, &Record { id: 0, kind: "identity".into(), parent_id: id, data: json!({
        "name": a.full_name, "email": a.email, "replyTo": "", "organization": "", "signature": "", "signatureHtml": false, "isDefault": true, "composeHtml": true
    })})?;
    Ok(id)
}

#[tauri::command]
pub fn delete_account(state: State<AppState>, id: i64) -> R<()> {
    let c = conn!(state);
    remove_account(&c, id)
}

/// Removes an account with everything Tamurt keeps of it on this device: mail, files, the
/// synced calendar, contacts and tasks, and the sign-in. The provider keeps its own copy.
pub fn remove_account(c: &Connection, id: i64) -> R<()> {
    let kind: String = c.query_row("SELECT kind FROM accounts WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
    if kind == "local" {
        return Err("The local folders can't be removed.".into());
    }
    crate::calsync::turn_off(c, id)?;
    crate::graphmail::forget(c, id)?;
    c.execute("DELETE FROM messages WHERE account_id=?1", [id]).map_err(err)?;
    c.execute("DELETE FROM folders WHERE account_id=?1", [id]).map_err(err)?;
    c.execute("DELETE FROM records WHERE kind IN ('identity','filter') AND parent_id=?1", [id]).map_err(err)?;
    c.execute("DELETE FROM pop_seen WHERE account_id=?1", [id]).map_err(err)?;
    c.execute("DELETE FROM accounts WHERE id=?1", [id]).map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn reorder_accounts(state: State<AppState>, ids: Vec<i64>) -> R<()> {
    let c = conn!(state);
    for (i, id) in ids.iter().enumerate() {
        c.execute("UPDATE accounts SET sort_order=?2 WHERE id=?1 AND kind<>'local'", params![id, i as i64]).map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn autodetect(email: String) -> R<net::DetectResult> {
    blocking(move || net::autodetect(email.trim())).await
}

#[tauri::command]
pub async fn test_account(state: State<'_, AppState>, a: AccountInput) -> R<Vec<String>> {
    let path = state.db_path.clone();
    blocking(move || {
        let c = db::open(&path)?;
        let mut pw = a.password.clone().unwrap_or_default();
        if pw.is_empty() && a.id > 0 {
            pw = db::account(&c, a.id)?.password;
        }
        let acc = input_to_account(&a, pw);
        if acc.auth == "oauth2" && a.id == 0 {
            return Ok(vec!["Sign-in accounts are checked after you sign in.".into()]);
        }
        net::test_account(&c, &acc)
    })
    .await
}

/// Turns on Outlook's Focused / Other: one more Microsoft sign-in that only
/// lets Tamurt read how Microsoft sorted the Inbox, then a first sort.
#[tauri::command]
pub async fn focused_on(state: State<'_, AppState>, account_id: i64) -> R<String> {
    let path = state.db_path.clone();
    blocking(move || {
        let c = db::open(&path)?;
        let acc = db::account(&c, account_id)?;
        if acc.oauth_provider != "microsoft" {
            return Err("Focused Inbox is for Outlook, Hotmail and Microsoft 365 accounts signed in with Microsoft.".into());
        }
        let refresh = if crate::graphmail::is_graph(&acc) {
            "own".into() // the account's own sign-in reads it
        } else {
            net::oauth_sign_in(&c, "microsoft-graph", &acc.email)?.refresh
        };
        if refresh.is_empty() {
            return Err("Microsoft didn't give Tamurt a lasting sign-in. Try again.".into());
        }
        crate::focused::save_refresh(&c, account_id, &refresh)?;
        let acc = db::account(&c, account_id)?;
        let inbox = db::folder_by_role(&c, account_id, "inbox")?.ok_or("This account has no Inbox yet; check mail once first.")?;
        let n = crate::focused::sync(&c, &acc, inbox)?;
        Ok(format!("Focused Inbox is on ({n} emails sorted)."))
    })
    .await
}

/// Turns on two-way sync of the account's own calendar (Google Calendar or Outlook).
#[tauri::command]
pub async fn calendar_sync_on(app: tauri::AppHandle, state: State<'_, AppState>, account_id: i64) -> R<String> {
    let path = state.db_path.clone();
    let msg = blocking(move || {
        let c = db::open(&path)?;
        let acc = db::account(&c, account_id)?;
        let provider = crate::calsync::provider_for(&acc)
            .ok_or("Calendar sync works for Gmail and Outlook accounts that sign in with Google or Microsoft.")?;
        let t = net::oauth_sign_in(&c, provider, &acc.email)?;
        if t.refresh.is_empty() {
            return Err("The calendar sign-in didn't last. Try again.".into());
        }
        crate::calsync::save_refresh(&c, account_id, &t.refresh)?;
        let acc = db::account(&c, account_id)?;
        let o = crate::calsync::sync_account(&c, &acc)?;
        let mut msg = format!("Calendar, contacts and tasks are synced ({} events).", o.added + o.changed);
        for n in &o.notes {
            msg.push(' ');
            msg.push_str(n);
        }
        Ok(msg)
    })
    .await?;
    let _ = tauri::Emitter::emit(&app, "calendar-changed", account_id);
    Ok(msg)
}

/// Adds a CalDAV / CardDAV account (iCloud, Nextcloud, Fastmail...) and syncs it once.
#[tauri::command]
pub async fn dav_add(app: tauri::AppHandle, state: State<'_, AppState>, name: String, calendars: String, contacts: String, username: String, password: String) -> R<String> {
    let path = state.db_path.clone();
    let (id, msg) = blocking(move || crate::dav::add(&db::open(&path)?, &name, &calendars, &contacts, &username, &password)).await?;
    let _ = tauri::Emitter::emit(&app, "calendar-changed", id);
    Ok(msg)
}

/// A new name or password for a CalDAV account.
#[tauri::command]
pub async fn dav_change(state: State<'_, AppState>, id: i64, name: String, password: String) -> R<()> {
    let path = state.db_path.clone();
    blocking(move || {
        let c = db::open(&path)?;
        if !password.is_empty() {
            let mut acc = db::account(&c, id)?;
            acc.password = password.clone();
            crate::dav::check(&acc)?;
            c.execute("UPDATE accounts SET password=?2 WHERE id=?1 AND kind='dav'", params![id, crate::secrets::seal(&password)?]).map_err(err)?;
        }
        c.execute("UPDATE accounts SET name=?2 WHERE id=?1 AND kind='dav'", params![id, name.trim()]).map_err(err)?;
        Ok(())
    })
    .await
}

/// Subscribes to a calendar on the web; returns how many events it has.
#[tauri::command]
pub async fn web_calendar_add(app: tauri::AppHandle, state: State<'_, AppState>, url: String, name: String) -> R<usize> {
    let path = state.db_path.clone();
    let (_, n) = blocking(move || crate::dav::subscribe(&db::open(&path)?, &url, &name)).await?;
    let _ = tauri::Emitter::emit(&app, "calendar-changed", 0);
    Ok(n)
}

/// Stops syncing the account's calendar; its copy in Tamurt is removed (the server keeps it).
#[tauri::command]
pub async fn calendar_sync_off(state: State<'_, AppState>, account_id: i64) -> R<()> {
    let path = state.db_path.clone();
    blocking(move || {
        let c = db::open(&path)?;
        if db::account(&c, account_id)?.kind == "dav" { crate::dav::remove(&c, account_id) } else { crate::calsync::turn_off(&c, account_id) }
    })
    .await
}

/// Syncs every synced calendar now; returns the problems, if any.
#[tauri::command]
pub async fn calendar_sync_now(app: tauri::AppHandle, state: State<'_, AppState>) -> R<Vec<String>> {
    let path = state.db_path.clone();
    let errors = blocking(move || Ok(crate::calsync::sync_all(&db::open(&path)?, 60_000).1)).await?;
    let _ = tauri::Emitter::emit(&app, "calendar-changed", 0);
    Ok(errors)
}

/// Turns Outlook's Focused / Other off and forgets that sign-in.
#[tauri::command]
pub async fn focused_off(state: State<'_, AppState>, account_id: i64) -> R<()> {
    let path = state.db_path.clone();
    blocking(move || {
        let c = db::open(&path)?;
        crate::focused::turn_off(&c, account_id)
    })
    .await
}

#[tauri::command]
pub async fn oauth_sign_in(state: State<'_, AppState>, account_id: i64, provider: String, email: String) -> R<String> {
    let path = state.db_path.clone();
    blocking(move || {
        let c = db::open(&path)?;
        let t = net::oauth_sign_in(&c, &provider, &email)?;
        if account_id > 0 {
            net::save_tokens(&c, account_id, &t)?;
            // Prove the sign-in works for this mailbox before calling it done.
            let acc = db::account(&c, account_id)?;
            if acc.kind == "imap" {
                let works = if crate::graphmail::is_graph(&acc) { crate::graphmail::check(&c, &acc).map(|_| ()) } else { net::imap_connect(&c, &acc).map(|mut s| { let _ = s.logout(); }) };
                match works {
                    Ok(()) => {}
                    Err(e) => {
                        c.execute("UPDATE accounts SET oauth_access='', oauth_refresh='', oauth_expiry=0 WHERE id=?1", [account_id]).map_err(err)?;
                        let who = if provider == "google" { "Gmail" } else { "Outlook" };
                        return Err(format!(
                            "{who} didn't accept the sign-in for {email}. Try again: choose {email} in the account list and allow Tamurt to read and send your mail. ({e})"
                        ));
                    }
                }
            }
        }
        Ok(if t.refresh.is_empty() { "Signed in (no long-term token was granted).".into() } else { "Signed in.".into() })
    })
    .await
}

/// Adds a mailbox that others share with a work account (support@, info@). Microsoft asks the
/// person once more, for the mail that is shared with them.
#[tauri::command]
pub async fn add_shared_mailbox(state: State<'_, AppState>, account_id: i64, email: String, name: String) -> R<i64> {
    let path = state.db_path.clone();
    blocking(move || {
        let c = db::open(&path)?;
        let acc = db::account(&c, account_id)?;
        let email = email.trim().to_string();
        if acc.oauth_provider != "microsoft" {
            return Err("Shared mailboxes work with Microsoft 365 accounts.".into());
        }
        if !email.contains('@') {
            return Err("Type the address of the shared mailbox, like info@company.com.".into());
        }
        if db::accounts(&c)?.iter().any(|a| a.email.eq_ignore_ascii_case(&email)) {
            return Err(format!("{email} is in Tamurt already."));
        }
        let t = net::oauth_sign_in(&c, "microsoft-mail-shared", &acc.email)?;
        let input = AccountInput {
            name: if name.trim().is_empty() { email.clone() } else { name.trim().into() }, email: email.clone(), full_name: if name.trim().is_empty() { acc.full_name.clone() } else { name.trim().into() },
            kind: "imap".into(), in_host: crate::graphmail::HOST.into(), in_port: 443, in_security: "shared".into(), out_host: crate::graphmail::HOST.into(), out_port: 443, out_security: "ssl".into(),
            username: acc.email.clone(), out_username: acc.email.clone(), auth: "oauth2".into(), oauth_provider: "microsoft".into(),
            check_on_start: true, check_every: 10, leave_on_server: true, junk_enabled: false, ..Default::default()
        };
        let id = save_account_in(&c, &input)?;
        let works = net::save_tokens(&c, id, &t).and_then(|_| crate::graphmail::check(&c, &db::account(&c, id)?));
        if let Err(e) = works {
            remove_account(&c, id)?;
            return Err(format!("Tamurt can't open {email}. Check the address, and that it is shared with {}. ({e})", acc.email));
        }
        Ok(id)
    })
    .await
}

#[derive(Serialize)]
pub struct Colleague {
    name: String,
    email: String,
    what: String,
}

/// People of the person's organisation, while they type an address.
#[tauri::command]
pub async fn company_people(state: State<'_, AppState>, text: String) -> R<Vec<Colleague>> {
    let path = state.db_path.clone();
    blocking(move || {
        let c = db::open(&path)?;
        let mut out: Vec<Colleague> = vec![];
        for acc in db::accounts(&c)?.iter().filter(|a| crate::graphmail::is_graph(a) && !crate::graphmail::is_shared(a)) {
            for (name, email, what) in crate::graphmail::directory(&c, acc, &text).unwrap_or_else(|e| { eprintln!("company address book: {e}"); vec![] }) {
                if !out.iter().any(|p| p.email.eq_ignore_ascii_case(&email)) {
                    out.push(Colleague { name, email, what });
                }
            }
        }
        Ok(out)
    })
    .await
}

/// Asks every account to check again now (used when the window comes back after a while).
#[tauri::command]
pub fn wake_mail() {
    net::wake_all();
}

#[cfg(test)]
mod personal_tests {
    use super::*;

    const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    #[test]
    fn pictures_travel_as_parts() {
        let html = format!("<p>Hi</p><img src=\"data:image/png;base64,{DOT}\" width=20><img src='data:image/png;base64,{DOT}'><img src=\"data:image/svg+xml;base64,AAAA\"><p>data:image/png in the text</p>");
        let (out, pics) = take_pictures(&html);
        assert_eq!(pics.len(), 1, "the same picture goes once");
        assert_eq!(out.matches("cid:picture1.").count(), 2);
        assert!(out.contains("data:image/svg+xml") && out.ends_with("<p>data:image/png in the text</p>"));
        assert_eq!(take_pictures("<img src=\"data:image/png;base64,").1.len(), 0, "cut off");
        let o = Outgoing { from: "Me <me@x.example>".into(), to: vec!["you@x.example".into()], subject: "Logo".into(), html, is_html: true, attachments: vec![("a.txt".into(), "text/plain".into(), b"x".to_vec())], ..Default::default() };
        let raw = String::from_utf8(build_lettre(&o).unwrap().formatted()).unwrap();
        let (m, a, r) = (raw.find("multipart/mixed").unwrap(), raw.find("multipart/alternative").unwrap(), raw.find("multipart/related").unwrap());
        assert!(m < a && a < r && raw.contains("Content-ID: <picture1.") && raw.contains("Content-Disposition: inline; filename=\"picture1.png\""), "{raw}");
    }

    #[test]
    fn everyone_gets_their_own() {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,email,kind) VALUES(2,'Work','me@x.example','imap')", []).unwrap();
        let m = Compose { account_id: 2, from_addr: "me@x.example".into(), to: vec!["all@x.example".into()], bcc: vec!["b@x.example".into()], is_html: true, ..Default::default() };
        let people: Vec<Personal> = (1..=50).map(|i| Personal { to: format!("Person {i} <p{i}@x.example>"), subject: format!("Hello {i}"), body_html: format!("<p>Dear {i}</p>"), body_text: String::new() }).collect();
        let (group, first) = queue_personal(&c, &m, &people, 3, None).unwrap();
        let rows: Vec<(String, String, String, String, i64)> = c
            .prepare("SELECT to_addrs, bcc_addrs, subject, body_html, json_extract(compose_meta,'$.sendAt') FROM messages ORDER BY id").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).unwrap().flatten().collect();
        assert_eq!(rows.len(), 50);
        for (i, (to, bcc, subject, html, at)) in rows.iter().enumerate() {
            let n = i + 1;
            assert_eq!((to.clone(), bcc.as_str(), subject.clone(), html.clone()), (format!("Person {n} <p{n}@x.example>"), "", format!("Hello {n}"), format!("<p>Dear {n}</p>")));
            assert_eq!(*at, first + i as i64 * 3000);
        }
        let bad = [people[0].clone(), Personal { to: "nobody".into(), ..people[1].clone() }];
        assert!(queue_personal(&c, &m, &bad, 3, None).unwrap_err().contains("nothing was sent"));
        assert_eq!(c.query_row("SELECT COUNT(*) FROM messages WHERE json_extract(compose_meta,'$.group')=?1", [&group], |r| r.get::<_, i64>(0)).unwrap(), 50);
    }
}
