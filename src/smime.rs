//! S/MIME: signed and encrypted email with certificates, as Outlook, Apple Mail and most companies
//! and universities use it. The person's own certificate comes as a .p12 or .pfx file. Other
//! people's certificates arrive with their signed emails.
//!
//! A signature says two things, and Tamurt keeps them apart: that the email is unchanged, and that a
//! certificate authority this device trusts vouches for the address.

use crate::db::{self, Record};
use crate::openpgp::{body_of, find, header_value, param, raw_parts, to_crlf, Security};
use openssl::asn1::Asn1Time;
use openssl::cms::{CMSOptions, CmsContentInfo};
use openssl::nid::Nid;
use openssl::pkcs12::Pkcs12;
use openssl::pkcs7::{Pkcs7, Pkcs7Flags};
use openssl::pkey::{PKey, Private};
use openssl::stack::Stack;
use openssl::symm::Cipher;
use openssl::x509::store::{X509Store, X509StoreBuilder};
use openssl::x509::{X509Ref, X509StoreContext, X509};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::json;
use std::sync::{OnceLock, RwLock};

type R<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[derive(Clone)]
pub struct Own {
    pub emails: Vec<String>,
    pub cert: X509,
    pub key: PKey<Private>,
    pub chain: Vec<X509>,
}

#[derive(Default)]
struct Ring {
    own: Vec<Own>,
    others: Vec<(String, X509)>,
}

static RING: RwLock<Option<Ring>> = RwLock::new(None);

fn ring<T>(f: impl FnOnce(&Ring) -> T) -> T {
    f(RING.read().unwrap_or_else(|e| e.into_inner()).as_ref().unwrap_or(&Ring::default()))
}

/// The addresses a certificate stands for.
fn emails_of(c: &X509Ref) -> Vec<String> {
    let mut v: Vec<String> = c.subject_alt_names().map(|s| s.iter().filter_map(|n| n.email().map(|e| e.to_lowercase())).collect()).unwrap_or_default();
    v.extend(c.subject_name().entries_by_nid(Nid::PKCS9_EMAILADDRESS).filter_map(|e| e.data().to_string().ok()).map(|e| e.to_lowercase()));
    // "boss@uni.ch\0.evil.org" must never pass for boss@uni.ch
    v.retain(|e| !e.chars().any(char::is_control));
    v.sort();
    v.dedup();
    v
}

fn name_part(n: &openssl::x509::X509NameRef, order: &[Nid]) -> String {
    order.iter().find_map(|nid| n.entries_by_nid(*nid).next().and_then(|e| e.data().to_string().ok())).unwrap_or_default().replace(char::is_control, "")
}

fn issuer_of(c: &X509Ref) -> String {
    name_part(c.issuer_name(), &[Nid::ORGANIZATIONNAME, Nid::COMMONNAME])
}

fn until(c: &X509Ref) -> i64 {
    Asn1Time::from_unix(0).ok().and_then(|z| z.diff(c.not_after()).ok()).map(|d| (d.days as i64 * 86_400 + d.secs as i64) * 1000).unwrap_or(0)
}

fn print_of(c: &X509Ref) -> String {
    c.digest(openssl::hash::MessageDigest::sha256()).map(hex::encode_upper).unwrap_or_default()
}

/// Old Windows certificates use ciphers that OpenSSL keeps in a separate drawer.
fn ready() {
    static ONCE: OnceLock<Vec<openssl::provider::Provider>> = OnceLock::new();
    ONCE.get_or_init(|| ["default", "legacy"].iter().filter_map(|n| openssl::provider::Provider::load(None, n).ok()).collect());
}

pub fn load(c: &Connection) -> R<()> {
    ready();
    let mut r = Ring::default();
    for rec in db::records(c, "smime.own")? {
        let pem = crate::secrets::open(rec.data["key"].as_str().unwrap_or(""));
        let (Ok(key), Ok(mut certs)) = (PKey::private_key_from_pem(pem.as_bytes()), X509::stack_from_pem(rec.data["certs"].as_str().unwrap_or("").as_bytes())) else { continue };
        if certs.is_empty() {
            continue;
        }
        let cert = certs.remove(0);
        r.own.push(Own { emails: emails_of(&cert), cert, key, chain: certs });
    }
    for rec in db::records(c, "smime.pub")? {
        if let Ok(x) = X509::from_pem(rec.data["cert"].as_str().unwrap_or("").as_bytes()) {
            r.others.push((rec.data["email"].as_str().unwrap_or("").to_lowercase(), x));
        }
    }
    *RING.write().unwrap_or_else(|e| e.into_inner()) = Some(r);
    Ok(())
}

// ---------------------------------------------------------------- certificates

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CertInfo {
    pub id: i64,
    pub own: bool,
    pub email: String,
    pub name: String,
    pub issuer: String,
    /// the last day it is valid
    pub until: i64,
    pub fingerprint: String,
}

fn info(id: i64, own: bool, email: &str, c: &X509) -> CertInfo {
    CertInfo { id, own, email: email.into(), name: name_part(c.subject_name(), &[Nid::COMMONNAME, Nid::ORGANIZATIONNAME]), issuer: issuer_of(c), until: until(c), fingerprint: print_of(c) }
}

/// The person's own certificate from a .p12 / .pfx file.
pub fn import(c: &Connection, file: &[u8], password: &str) -> R<CertInfo> {
    ready();
    let p = Pkcs12::from_der(file).map_err(|_| "This is not a certificate file (.p12 or .pfx).".to_string())?;
    let p = p.parse2(password).map_err(|_| "The password doesn't open this certificate file.".to_string())?;
    let (Some(cert), Some(key)) = (p.cert, p.pkey) else {
        return Err("This file has no private key in it. Export the certificate again together with its private key.".into());
    };
    let emails = emails_of(&cert);
    let Some(email) = emails.first().cloned() else {
        return Err("This certificate isn't for an email address, so it can't sign or encrypt email.".into());
    };
    let mut pem = cert.to_pem().map_err(err)?;
    for x in p.ca.iter().flatten() {
        if x.to_der().ok() != cert.to_der().ok() {
            pem.extend(x.to_pem().map_err(err)?);
        }
    }
    let secret = String::from_utf8(key.private_key_to_pem_pkcs8().map_err(err)?).map_err(err)?;
    let fp = print_of(&cert);
    let old = db::records(c, "smime.own")?.into_iter().find(|r| r.data["fingerprint"] == fp.as_str()).map(|r| r.id).unwrap_or(0);
    let id = db::save_record(c, &Record {
        id: old,
        kind: "smime.own".into(),
        parent_id: 0,
        data: json!({"email": email, "fingerprint": fp, "certs": String::from_utf8_lossy(&pem), "key": crate::secrets::seal(&secret)?}),
    })?;
    load(c)?;
    Ok(info(id, true, &email, &cert))
}

pub fn list(c: &Connection) -> R<Vec<CertInfo>> {
    let mut out = vec![];
    for (kind, field) in [("smime.own", "certs"), ("smime.pub", "cert")] {
        for r in db::records(c, kind)? {
            if let Some(x) = X509::stack_from_pem(r.data[field].as_str().unwrap_or("").as_bytes()).ok().and_then(|v| v.into_iter().next()) {
                out.push(info(r.id, kind == "smime.own", r.data["email"].as_str().unwrap_or(""), &x));
            }
        }
    }
    Ok(out)
}

pub fn delete(c: &Connection, id: i64) -> R<()> {
    c.execute("DELETE FROM records WHERE id=?1 AND kind IN ('smime.own','smime.pub')", [id]).map_err(err)?;
    load(c)
}

/// The certificate that came with a signed email, for writing back encrypted. Only when the
/// signature is right and the certificate is for the very address that wrote.
pub fn learn(c: &Connection, raw: &[u8], from: &str) -> R<bool> {
    let Some((sec, Some(cert))) = check_signed(raw, from) else { return Ok(false) };
    // one that nobody vouches for is not taken over a vouched one in silence
    if sec.signature != "good" && sec.signature != "untrusted" {
        return Ok(false);
    }
    let from = from.to_lowercase();
    let fp = print_of(&cert);
    let mut id = 0;
    for r in db::records(c, "smime.pub")?.into_iter().filter(|r| r.data["email"] == from.as_str()) {
        let newer = r.data["until"].as_i64().unwrap_or(0) < until(&cert);
        if r.data["fingerprint"] == fp.as_str() || !newer || (r.data["trusted"] == true && sec.signature != "good") {
            return Ok(false);
        }
        id = r.id;
    }
    let pem = String::from_utf8(cert.to_pem().map_err(err)?).map_err(err)?;
    db::save_record(c, &Record { id, kind: "smime.pub".into(), parent_id: 0, data: json!({"email": from, "fingerprint": fp, "until": until(&cert), "trusted": sec.signature == "good", "cert": pem}) })?;
    load(c)?;
    Ok(true)
}

fn usable(c: &X509Ref) -> bool {
    until(c) > db::now_ms()
}

pub fn own_for(addr: &str) -> Option<Own> {
    let a = addr.to_lowercase();
    ring(|r| r.own.iter().filter(|o| o.emails.contains(&a)).max_by_key(|o| until(&o.cert)).cloned())
}

fn cert_for(addr: &str) -> Option<X509> {
    let a = addr.to_lowercase();
    ring(|r| r.others.iter().filter(|(e, x)| *e == a && usable(x)).max_by_key(|(_, x)| until(x)).map(|(_, x)| x.clone())).or_else(|| own_for(&a).map(|o| o.cert))
}

pub fn has_certs(addrs: &[String]) -> Vec<bool> {
    addrs.iter().map(|a| cert_for(a).is_some()).collect()
}

/// Whether this email goes with S/MIME rather than OpenPGP: when only S/MIME can do it, or both can.
pub fn takes(from: &str, recipients: &[String], encrypt: bool) -> bool {
    if own_for(from).is_none_or(|o| !usable(&o.cert)) {
        return false;
    }
    let pgp = crate::openpgp::own_key_for(from);
    if !encrypt || !pgp {
        return true;
    }
    has_certs(recipients).iter().all(|x| *x) || !crate::openpgp::has_keys(recipients).iter().all(|x| *x)
}

// ---------------------------------------------------------------- sending

/// A signature to go beside the text (application/pkcs7-signature).
pub fn sign(data: &[u8], own: &Own) -> R<Vec<u8>> {
    let mut chain = Stack::new().map_err(err)?;
    for c in &own.chain {
        chain.push(c.clone()).map_err(err)?;
    }
    CmsContentInfo::sign(Some(&own.cert), Some(&own.key), Some(&chain), Some(data), CMSOptions::DETACHED | CMSOptions::BINARY).and_then(|c| c.to_der()).map_err(|e| format!("Your certificate could not sign this email: {e}"))
}

/// The whole email for these recipients and the sender (application/pkcs7-mime).
pub fn encrypt(data: &[u8], own: &Own, recipients: &[String]) -> R<Vec<u8>> {
    let mut certs = Stack::new().map_err(err)?;
    let mut missing = vec![];
    for r in recipients {
        match cert_for(r) {
            Some(c) => certs.push(c).map_err(err)?,
            None => missing.push(r.clone()),
        }
    }
    if !missing.is_empty() {
        return Err(format!("Tamurt has no certificate for {}. Ask them to send you a signed email first, or send this one without encryption.", missing.join(", ")));
    }
    // the copy in Sent has to be readable too
    certs.push(own.cert.clone()).map_err(err)?;
    CmsContentInfo::encrypt(&certs, data, Cipher::aes_256_cbc(), CMSOptions::BINARY).and_then(|c| c.to_der()).map_err(|e| format!("This email could not be encrypted: {e}"))
}

// ---------------------------------------------------------------- receiving

/// The certificate authorities this device trusts.
fn roots() -> &'static X509Store {
    static ROOTS: OnceLock<X509Store> = OnceLock::new();
    ROOTS.get_or_init(|| {
        let mut b = X509StoreBuilder::new().expect("a certificate store");
        #[cfg(target_os = "android")]
        for dir in ["/apex/com.android.conscrypt/cacerts", "/system/etc/security/cacerts"] {
            let before = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| X509::from_pem(&std::fs::read(f.path()).ok()?).ok()).filter(|c| b.add_cert(c.clone()).is_ok()).count();
            if before > 0 {
                break;
            }
        }
        #[cfg(not(target_os = "android"))]
        for c in rustls_native_certs::load_native_certs().certs {
            if let Ok(x) = X509::from_der(&c) {
                let _ = b.add_cert(x);
            }
        }
        b.build()
    })
}

fn vouched(cert: &X509, with: &[X509], store: &X509Store) -> bool {
    let Ok(mut chain) = Stack::new() else { return false };
    for c in with {
        let _ = chain.push(c.clone());
    }
    X509StoreContext::new().and_then(|mut x| x.init(store, cert, &chain, |x| x.verify_cert())).unwrap_or(false)
}

/// Certificates inside a signature, and the bytes it covers when they are inside too.
struct Checked {
    signer: Option<X509>,
    all: Vec<X509>,
    inner: Option<Vec<u8>>,
}

fn verify(der: &[u8], detached: Option<&[u8]>) -> Option<Checked> {
    let p = Pkcs7::from_der(der).ok()?;
    let empty = Stack::new().ok()?;
    let store = X509StoreBuilder::new().ok()?.build();
    let mut out = vec![];
    // here only whether the bytes are the ones that were signed; who vouches is asked separately
    p.verify(&empty, &store, detached, Some(&mut out), Pkcs7Flags::NOVERIFY | Pkcs7Flags::BINARY).ok()?;
    let signer = p.signers(&empty, Pkcs7Flags::empty()).ok().and_then(|s| s.iter().next().map(|c| c.to_owned()));
    let all = p.signed().and_then(|s| s.certificates()).map(|s| s.iter().map(|c| c.to_owned()).collect()).unwrap_or_default();
    Some(Checked { signer, all, inner: detached.is_none().then_some(out) })
}

fn verdict(c: &Checked, from: &str, store: &X509Store) -> Security {
    let mut sec = Security { kind: "smime".into(), signer: from.to_string(), ..Default::default() };
    let Some(cert) = &c.signer else {
        sec.signature = "unknown".into();
        return sec;
    };
    sec.issuer = issuer_of(cert);
    let emails = emails_of(cert);
    if !emails.contains(&from.to_lowercase()) {
        // unchanged, but signed by somebody else than the address it shows
        sec.signature = "other".into();
        sec.signer = emails.first().cloned().unwrap_or_else(|| name_part(cert.subject_name(), &[Nid::COMMONNAME]));
        return sec;
    }
    sec.signature = if vouched(cert, &c.all, store) { "good" } else if !usable(cert) { "expired" } else { "untrusted" }.into();
    sec
}

fn unpacked(part: &[u8]) -> Vec<u8> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let body = body_of(part);
    match header_value(part, "content-transfer-encoding").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "" | "binary" | "8bit" | "7bit" if body.first() == Some(&0x30) => body.to_vec(),
        _ => STANDARD.decode(body.iter().copied().filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')).collect::<Vec<u8>>()).unwrap_or_default(),
    }
}

/// multipart/signed: what the signature says, and whose certificate it was.
fn check_signed(raw: &[u8], from: &str) -> Option<(Security, Option<X509>)> {
    let ct = header_value(raw, "content-type")?;
    let l = ct.to_ascii_lowercase();
    if l.starts_with("multipart/signed") && (l.contains("pkcs7-signature")) {
        let parts = raw_parts(raw, &param(&ct, "boundary")?);
        let (signed, sig) = (parts.first()?, unpacked(parts.get(1)?));
        let c = verify(&sig, Some(&to_crlf(signed))).or_else(|| verify(&sig, Some(signed)));
        return Some(match c {
            Some(c) => (verdict(&c, from, roots()), c.signer),
            None => (Security { kind: "smime".into(), signature: "bad".into(), signer: from.into(), ..Default::default() }, None),
        });
    }
    if is_wrapped(&l) {
        let c = verify(&unpacked(raw), None)?;
        return Some((verdict(&c, from, roots()), c.signer));
    }
    None
}

fn is_wrapped(ct: &str) -> bool {
    ct.starts_with("application/pkcs7-mime") || ct.starts_with("application/x-pkcs7-mime")
}

/// Opens an encrypted or signed email, like `openpgp::open`.
pub fn open(raw: &[u8], from: &str) -> Option<(Option<Vec<u8>>, Security)> {
    open_deep(raw, from, 0)
}

fn open_deep(raw: &[u8], from: &str, depth: u8) -> Option<(Option<Vec<u8>>, Security)> {
    let ct = header_value(raw, "content-type")?.to_ascii_lowercase();
    if !(is_wrapped(&ct) || (ct.starts_with("multipart/signed") && ct.contains("pkcs7-signature"))) || depth > 4 {
        return None;
    }
    ready();
    if !is_wrapped(&ct) {
        return check_signed(raw, from).map(|(sec, _)| (None, sec));
    }
    let der = unpacked(raw);
    // signed and packed in one piece
    if let Some(c) = verify(&der, None) {
        let sec = verdict(&c, from, roots());
        return Some((c.inner, sec));
    }
    if ct.contains("signed-data") {
        return Some((None, Security { kind: "smime".into(), signature: "bad".into(), signer: from.into(), ..Default::default() }));
    }
    let mut sec = Security { kind: "smime".into(), encrypted: true, ..Default::default() };
    let own: Vec<Own> = ring(|r| r.own.clone());
    if own.is_empty() {
        sec.error = "This email is encrypted with S/MIME. Add your certificate in Settings > Privacy and security to read it.".into();
        return Some((None, sec));
    }
    let Ok(cms) = CmsContentInfo::from_der(&der) else {
        sec.error = "This encrypted email is damaged or uses a kind of encryption that Tamurt doesn't have.".into();
        return Some((None, sec));
    };
    let Some(plain) = own.iter().find_map(|o| cms.decrypt(&o.key, &o.cert).ok().filter(|p| !p.is_empty())) else {
        sec.error = "This email is encrypted to a certificate that isn't in Tamurt. If you had another certificate before, add that one too.".into();
        return Some((None, sec));
    };
    // signed first, then encrypted: the signature is inside
    if let Some((inner, s)) = open_deep(&plain, from, depth + 1) {
        let s = Security { encrypted: true, ..s };
        return Some((Some(inner.unwrap_or(plain)), s));
    }
    Some((Some(plain), sec))
}

/// Whether an email is worth a look for a certificate.
pub fn looks_signed(raw: &[u8]) -> bool {
    let end = find(raw, b"\r\n\r\n").or_else(|| find(raw, b"\n\n")).unwrap_or(0).min(200_000);
    let h = raw[..end].to_ascii_lowercase();
    find(&h, b"pkcs7-signature").is_some() || find(&h, b"pkcs7-mime").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use openssl::bn::BigNum;
    use openssl::hash::MessageDigest;
    use openssl::rsa::Rsa;
    use openssl::x509::extension::{BasicConstraints, SubjectAlternativeName};
    use openssl::x509::X509NameBuilder;

    fn make(name: &str, email: Option<&str>, by: Option<(&X509, &PKey<Private>)>, days: u32) -> (X509, PKey<Private>) {
        let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut n = X509NameBuilder::new().unwrap();
        n.append_entry_by_text("CN", name).unwrap();
        let n = n.build();
        let mut b = X509::builder().unwrap();
        b.set_version(2).unwrap();
        b.set_serial_number(&BigNum::from_u32(rand::random::<u32>() >> 1).unwrap().to_asn1_integer().unwrap()).unwrap();
        b.set_subject_name(&n).unwrap();
        b.set_issuer_name(by.map(|(c, _)| c.subject_name()).unwrap_or(&n)).unwrap();
        b.set_pubkey(&key).unwrap();
        b.set_not_before(&Asn1Time::from_unix(1_700_000_000).unwrap()).unwrap();
        b.set_not_after(&Asn1Time::days_from_now(days).unwrap()).unwrap();
        if let Some(e) = email {
            let san = SubjectAlternativeName::new().email(e).build(&b.x509v3_context(by.map(|(c, _)| &**c), None)).unwrap();
            b.append_extension(san).unwrap();
        } else {
            b.append_extension(BasicConstraints::new().critical().ca().build().unwrap()).unwrap();
        }
        b.sign(by.map(|(_, k)| k).unwrap_or(&key), MessageDigest::sha256()).unwrap();
        (b.build(), key)
    }

    fn p12(cert: &X509, key: &PKey<Private>, ca: &X509, old: bool) -> Vec<u8> {
        ready();
        let mut chain = Stack::new().unwrap();
        chain.push(ca.clone()).unwrap();
        let mut b = Pkcs12::builder();
        b.cert(cert).pkey(key).ca(chain);
        if old {
            // what Windows wrote for twenty years
            b.key_algorithm(Nid::PBE_WITHSHA1AND3_KEY_TRIPLEDES_CBC).cert_algorithm(Nid::PBE_WITHSHA1AND40BITRC2_CBC).mac_md(MessageDigest::sha1());
        }
        b.build2("pass").unwrap().to_der().unwrap()
    }

    fn b64(d: &[u8]) -> String {
        use base64::{engine::general_purpose::STANDARD, Engine};
        STANDARD.encode(d).as_bytes().chunks(76).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join("\r\n")
    }

    fn signed(own: &Own, text: &str, from: &str) -> String {
        let part = format!("Content-Type: text/plain; charset=utf-8\r\n\r\n{text}");
        format!("From: <{from}>\r\nSubject: S\r\nMIME-Version: 1.0\r\nContent-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; micalg=sha-256; boundary=\"B\"\r\n\r\n--B\r\n{part}\r\n--B\r\nContent-Type: application/pkcs7-signature; name=\"smime.p7s\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n--B--\r\n", b64(&sign(part.as_bytes(), own).unwrap()))
    }

    #[test]
    fn a_hidden_zero_in_an_address_fools_nobody() {
        let mut n = openssl::x509::X509NameBuilder::new().unwrap();
        n.append_entry_by_nid_with_type(Nid::PKCS9_EMAILADDRESS, "boss@uni.ch\0.evil.org", openssl::asn1::Asn1Type::IA5STRING).unwrap();
        n.append_entry_by_nid_with_type(Nid::PKCS9_EMAILADDRESS, "real@evil.org", openssl::asn1::Asn1Type::IA5STRING).unwrap();
        let mut c = openssl::x509::X509::builder().unwrap();
        c.set_subject_name(&n.build()).unwrap();
        assert_eq!(emails_of(&c.build()), ["real@evil.org"]);
    }

    #[test]
    fn certificates_signatures_and_encryption() {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        load(&c).unwrap();
        let (ca, cak) = make("Test Authority", None, None, 900);
        let (ac, ak) = make("Aya", Some("Aya@smime.test"), Some((&ca, &cak)), 300);
        let (bc, bk) = make("Bo", Some("bo@smime.test"), Some((&ca, &cak)), 300);
        // files of both kinds, a wrong password, something else
        assert!(import(&c, &p12(&ac, &ak, &ca, false), "nope").unwrap_err().contains("password"));
        assert!(import(&c, b"hello", "").unwrap_err().contains("not a certificate file"));
        assert!(import(&c, &p12(&ca, &cak, &ca, false), "pass").unwrap_err().contains("email address"));
        let i = import(&c, &p12(&ac, &ak, &ca, true), "pass").unwrap();
        assert_eq!((i.email.as_str(), i.name.as_str(), i.issuer.as_str(), i.own), ("aya@smime.test", "Aya", "Test Authority", true));
        assert!(i.until > db::now_ms() + 299 * 86_400_000);
        import(&c, &p12(&ac, &ak, &ca, false), "pass").unwrap();
        assert_eq!(list(&c).unwrap().len(), 1, "the same one again is still one");
        assert!(!c.query_row("SELECT data FROM records WHERE kind='smime.own'", [], |r| r.get::<_, String>(0)).unwrap().contains("PRIVATE KEY") || cfg!(not(windows)));

        // signed by Bo
        let bo = Own { emails: vec!["bo@smime.test".into()], cert: bc.clone(), key: bk.clone(), chain: vec![ca.clone()] };
        let mail = signed(&bo, "Grüezi, 50 CHF\r\nzweite Zeile", "bo@smime.test");
        let sec = open(mail.as_bytes(), "bo@smime.test").unwrap().1;
        assert_eq!((sec.signature.as_str(), sec.issuer.as_str(), sec.kind.as_str()), ("untrusted", "Test Authority", "smime"), "this computer doesn't know the test authority");
        assert_eq!(open(mail.replace("50 CHF", "90 CHF").as_bytes(), "bo@smime.test").unwrap().1.signature, "bad");
        assert_eq!(open(mail.as_bytes(), "boss@smime.test").unwrap().1, Security { kind: "smime".into(), signature: "other".into(), signer: "bo@smime.test".into(), issuer: "Test Authority".into(), ..Default::default() });
        // line ends that a server changed on the way
        assert_eq!(open(mail.replace("\r\n", "\n").as_bytes(), "bo@smime.test").unwrap().1.signature, "untrusted");
        // with the authority known, it is good
        let mut st = X509StoreBuilder::new().unwrap();
        st.add_cert(ca.clone()).unwrap();
        let st = st.build();
        assert!(vouched(&bc, &[], &st) && !vouched(&make("Bo", Some("bo@smime.test"), None, 9).0, &[], &st));

        // Bo's certificate is learnt from the email; one with another address is not
        assert!(cert_for("bo@smime.test").is_none());
        assert!(!learn(&c, mail.as_bytes(), "boss@smime.test").unwrap());
        assert!(learn(&c, mail.as_bytes(), "bo@smime.test").unwrap());
        assert!(!learn(&c, mail.as_bytes(), "bo@smime.test").unwrap());
        assert_eq!(has_certs(&["bo@smime.test".into(), "x@y.z".into()]), [true, false]);

        // Aya writes to Bo, signed and encrypted, through the real sending code
        let o = crate::send::Outgoing { from: "Aya <aya@smime.test>".into(), to: vec!["bo@smime.test".into()], subject: "Secret".into(), text: "The code is 4711.".into(), pgp_sign: true, pgp_encrypt: true, attachments: vec![("plan.txt".into(), "text/plain".into(), b"room 5".to_vec())], ..Default::default() };
        let raw = crate::send::build_lettre(&o).unwrap().formatted();
        let text = String::from_utf8_lossy(&raw).to_string();
        assert!(text.contains("application/pkcs7-mime; smime-type=enveloped-data") && !text.contains("4711") && !text.contains("plan.txt"));
        let m = crate::net::parse_raw(&raw, 1, 1).unwrap();
        let s: Security = serde_json::from_str(&m.security).unwrap();
        assert!(s.encrypted && s.signature == "untrusted", "{s:?}");
        assert!(m.body_text.contains("4711"));
        assert_eq!(m.attachments.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), ["plan.txt"]);
        // and the openssl program reads it with Bo's key
        if let Ok(ok) = std::process::Command::new("openssl").arg("version").output() {
            assert!(ok.status.success());
            let d = std::env::temp_dir().join(format!("tamurt-smime-{}", rand::random::<u32>()));
            std::fs::create_dir_all(&d).unwrap();
            for (n, b) in [("m.eml", raw.clone()), ("k.pem", bk.private_key_to_pem_pkcs8().unwrap()), ("c.pem", bc.to_pem().unwrap()), ("ca.pem", ca.to_pem().unwrap())] {
                std::fs::write(d.join(n), b).unwrap();
            }
            let run = |a: &[&str]| std::process::Command::new("openssl").current_dir(&d).args(a).output().unwrap();
            let r = run(&["cms", "-decrypt", "-in", "m.eml", "-recip", "c.pem", "-inkey", "k.pem", "-out", "in.eml"]);
            assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
            let r = run(&["cms", "-verify", "-in", "in.eml", "-CAfile", "ca.pem"]);
            assert!(r.status.success() && String::from_utf8_lossy(&r.stdout).contains("4711"), "{}", String::from_utf8_lossy(&r.stderr));
            // the other way round: an email that program made, signed in one piece
            std::fs::write(d.join("t.txt"), "Content-Type: text/plain\r\n\r\nFrom the other program").unwrap();
            let r = run(&["cms", "-sign", "-in", "t.txt", "-signer", "c.pem", "-inkey", "k.pem", "-nodetach", "-binary", "-out", "o.eml"]);
            assert!(r.status.success());
            let m = crate::net::parse_raw(&[b"From: bo@smime.test\r\n".to_vec(), std::fs::read(d.join("o.eml")).unwrap()].concat(), 1, 1).unwrap();
            assert!(m.body_text.contains("From the other program") && m.security.contains("untrusted"), "{} {}", m.body_text, m.security);
            std::fs::remove_dir_all(d).unwrap();
        }
        // signed only
        let o = crate::send::Outgoing { pgp_encrypt: false, ..o };
        let m = crate::net::parse_raw(&crate::send::build_lettre(&o).unwrap().formatted(), 1, 1).unwrap();
        assert!(m.security.contains("untrusted") && m.attachments.len() == 1, "the signature is not listed as a file: {}", m.security);
        // nobody's certificate
        let o = crate::send::Outgoing { pgp_encrypt: true, to: vec!["nobody@smime.test".into()], ..o };
        assert!(crate::send::build_lettre(&o).unwrap_err().contains("no certificate for nobody@smime.test"));
        // without the certificate it can't be read, and says why
        delete(&c, i.id).unwrap();
        let m = crate::net::parse_raw(&raw, 1, 1).unwrap();
        assert!(m.body_text.contains("encrypted with S/MIME") && m.attachments.is_empty());
    }
}
