//! OpenPGP for Tamurt: keys, encrypted and signed email (PGP/MIME, RFC 3156),
//! and Autocrypt so contacts' keys are learned from their mail.
//!
//! Secret keys are stored locked with Windows (DPAPI, like passwords) in records of
//! kind "pgp.key"; contacts' public keys in records of kind "pgp.pub".
//! A copy of all keys is kept in memory (the keyring) so any mail parser can
//! decrypt without a database handle.

use crate::db::{self, Record};
use pgp::composed::{
    ArmorOptions, Deserializable, DetachedSignature, EncryptionCaps, KeyType, Message, MessageBuilder,
    SecretKeyParamsBuilder, SignedPublicKey, SignedSecretKey, SubkeyParamsBuilder,
};
use pgp::crypto::ecc_curve::ECCCurve;
use pgp::crypto::hash::HashAlgorithm;
use pgp::crypto::sym::SymmetricKeyAlgorithm;
use pgp::ser::Serialize as _;
use pgp::types::{KeyDetails, Password};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::json;
use std::sync::RwLock;

type R<T> = Result<T, String>;
fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

pub struct OwnKey {
    pub secret: SignedSecretKey,
    pub public: SignedPublicKey,
}

#[derive(Default)]
pub struct Keyring {
    pub own: Vec<OwnKey>,
    pub others: Vec<(String, SignedPublicKey)>,
}

static KEYRING: RwLock<Option<Keyring>> = RwLock::new(None);

fn with_ring<T>(f: impl FnOnce(&Keyring) -> T) -> T {
    let g = KEYRING.read().unwrap_or_else(|e| e.into_inner());
    match g.as_ref() {
        Some(k) => f(k),
        None => f(&Keyring::default()),
    }
}

pub fn emails_of(key: &SignedPublicKey) -> Vec<String> {
    key.details
        .users
        .iter()
        .filter_map(|u| {
            let s = String::from_utf8_lossy(u.id.id()).to_string();
            let e = match (s.rfind('<'), s.rfind('>')) {
                (Some(a), Some(b)) if b > a => s[a + 1..b].to_string(),
                _ => s.clone(),
            };
            e.contains('@').then(|| e.trim().to_lowercase())
        })
        .collect()
}

pub fn user_ids(key: &SignedPublicKey) -> Vec<String> {
    key.details.users.iter().map(|u| String::from_utf8_lossy(u.id.id()).to_string()).collect()
}

pub fn fingerprint(key: &SignedPublicKey) -> String {
    hex::encode_upper(key.fingerprint().as_bytes())
}

/// (Re)loads all keys from the database into memory.
pub fn load(conn: &Connection) -> R<()> {
    let mut ring = Keyring::default();
    for r in db::records(conn, "pgp.key")? {
        let sealed = r.data["secret"].as_str().unwrap_or("");
        let armored = crate::secrets::open(sealed);
        if armored.is_empty() {
            continue;
        }
        if let Ok((secret, _)) = SignedSecretKey::from_string(&armored) {
            let public = SignedPublicKey::from(secret.clone());
            ring.own.push(OwnKey { secret, public });
        }
    }
    for r in db::records(conn, "pgp.pub")? {
        let armored = r.data["public"].as_str().unwrap_or("");
        if let Ok((k, _)) = SignedPublicKey::from_string(armored) {
            let email = r.data["email"].as_str().unwrap_or("").to_lowercase();
            ring.others.push((email, k));
        }
    }
    *KEYRING.write().unwrap_or_else(|e| e.into_inner()) = Some(ring);
    Ok(())
}

/// Makes a new key pair (Ed25519 for signing, Curve25519 for encryption: what
/// GnuPG, Thunderbird and Proton use by default).
pub fn generate(name: &str, email: &str) -> R<SignedSecretKey> {
    let uid = if name.trim().is_empty() { format!("<{email}>") } else { format!("{} <{email}>", name.trim()) };
    let mut enc = SubkeyParamsBuilder::default();
    enc.key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy))
        .can_sign(false)
        .can_encrypt(EncryptionCaps::All)
        .can_authenticate(false);
    let mut params = SecretKeyParamsBuilder::default();
    params
        .key_type(KeyType::Ed25519Legacy)
        .can_certify(true)
        .can_sign(true)
        .can_encrypt(EncryptionCaps::None)
        .primary_user_id(uid)
        // say which methods this key accepts, as GnuPG's keys do; without this,
        // other apps fall back to SHA-1 when they sign mail to you
        .preferred_hash_algorithms(smallvec::smallvec![HashAlgorithm::Sha512, HashAlgorithm::Sha384, HashAlgorithm::Sha256, HashAlgorithm::Sha224])
        .preferred_symmetric_algorithms(smallvec::smallvec![SymmetricKeyAlgorithm::AES256, SymmetricKeyAlgorithm::AES192, SymmetricKeyAlgorithm::AES128])
        .preferred_compression_algorithms(smallvec::smallvec![
            pgp::types::CompressionAlgorithm::ZLIB,
            pgp::types::CompressionAlgorithm::ZIP,
            pgp::types::CompressionAlgorithm::Uncompressed
        ])
        .subkeys(vec![enc.build().map_err(err)?]);
    let key = params.build().map_err(err)?.generate(rand::thread_rng()).map_err(err)?;
    Ok(key)
}

pub fn armor_secret(k: &SignedSecretKey) -> R<String> {
    k.to_armored_string(ArmorOptions::default()).map_err(err)
}

pub fn armor_public(k: &SignedPublicKey) -> R<String> {
    k.to_armored_string(ArmorOptions::default()).map_err(err)
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct KeyInfo {
    pub id: i64,
    pub own: bool,
    pub fingerprint: String,
    pub user_ids: Vec<String>,
    pub email: String,
    pub created: i64,
    pub source: String,
}

fn save_own(conn: &Connection, k: &SignedSecretKey) -> R<i64> {
    let public = SignedPublicKey::from(k.clone());
    let fp = fingerprint(&public);
    if let Some(r) = db::records(conn, "pgp.key")?.into_iter().find(|r| r.data["fingerprint"] == fp) {
        return Ok(r.id);
    }
    let id = db::save_record(
        conn,
        &Record {
            id: 0,
            kind: "pgp.key".into(),
            parent_id: 0,
            data: json!({
                "fingerprint": fp,
                "userIds": user_ids(&public),
                "email": emails_of(&public).first().cloned().unwrap_or_default(),
                "public": armor_public(&public)?,
                "secret": crate::secrets::seal(&armor_secret(k)?)?,
                "created": db::now_ms(),
            }),
        },
    )?;
    Ok(id)
}

fn save_public(conn: &Connection, k: &SignedPublicKey, source: &str) -> R<Option<i64>> {
    let fp = fingerprint(k);
    let email = emails_of(k).first().cloned().unwrap_or_default();
    if email.is_empty() {
        return Ok(None);
    }
    // one key per address: a newer key from the same person replaces the old one
    let existing = db::records(conn, "pgp.pub")?;
    if existing.iter().any(|r| r.data["fingerprint"] == fp) {
        return Ok(None);
    }
    if let Some(old) = existing.iter().find(|r| r.data["email"] == email) {
        conn.execute("DELETE FROM records WHERE id=?1", [old.id]).map_err(err)?;
    }
    let id = db::save_record(
        conn,
        &Record {
            id: 0,
            kind: "pgp.pub".into(),
            parent_id: 0,
            data: json!({ "fingerprint": fp, "userIds": user_ids(k), "email": email, "public": armor_public(k)?, "source": source, "created": db::now_ms() }),
        },
    )?;
    Ok(Some(id))
}

pub fn generate_for(conn: &Connection, name: &str, email: &str) -> R<KeyInfo> {
    let k = generate(name, email)?;
    let id = save_own(conn, &k)?;
    load(conn)?;
    list(conn)?.into_iter().find(|i| i.id == id).ok_or_else(|| "The new key could not be read back.".into())
}

/// Imports armored keys (public or secret, one or many).
pub fn import(conn: &Connection, text: &str) -> R<usize> {
    let mut n = 0;
    if text.contains("PRIVATE KEY BLOCK") {
        let (keys, _) = SignedSecretKey::from_armor_many(text.as_bytes())
            .map_err(|e| format!("This doesn't look like a valid OpenPGP key: {e}"))?;
        for k in keys {
            let k = k.map_err(|e| format!("A key in this file could not be read: {e}"))?;
            if k.primary_key.secret_params().is_encrypted() || k.secret_subkeys.iter().any(|s| s.key.secret_params().is_encrypted()) {
                return Err("This secret key is protected with a passphrase. Export it from your other program without a passphrase (or remove it there first), then import it again. Tamurt protects it with your Windows account instead.".into());
            }
            save_own(conn, &k)?;
            n += 1;
        }
    } else {
        let (keys, _) = SignedPublicKey::from_armor_many(text.as_bytes())
            .map_err(|e| format!("This doesn't look like a valid OpenPGP key: {e}"))?;
        for k in keys {
            let k = k.map_err(|e| format!("A key in this file could not be read: {e}"))?;
            if save_public(conn, &k, "imported")?.is_some() {
                n += 1;
            }
        }
    }
    load(conn)?;
    Ok(n)
}

pub fn list(conn: &Connection) -> R<Vec<KeyInfo>> {
    let mut out = vec![];
    for (kind, own) in [("pgp.key", true), ("pgp.pub", false)] {
        for r in db::records(conn, kind)? {
            out.push(KeyInfo {
                id: r.id,
                own,
                fingerprint: r.data["fingerprint"].as_str().unwrap_or("").into(),
                user_ids: r.data["userIds"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default(),
                email: r.data["email"].as_str().unwrap_or("").into(),
                created: r.data["created"].as_i64().unwrap_or(0),
                source: r.data["source"].as_str().unwrap_or(if own { "own" } else { "" }).into(),
            });
        }
    }
    Ok(out)
}

pub fn export_public(conn: &Connection, id: i64) -> R<String> {
    let data: String = conn.query_row("SELECT data FROM records WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
    let v: serde_json::Value = serde_json::from_str(&data).map_err(err)?;
    v["public"].as_str().map(String::from).ok_or_else(|| "This key has no public part.".into())
}

pub fn delete(conn: &Connection, id: i64) -> R<()> {
    conn.execute("DELETE FROM records WHERE id=?1 AND kind IN ('pgp.key','pgp.pub')", [id]).map_err(err)?;
    load(conn)
}

// ---------------------------------------------------------------- sending

/// What a message needs to be encrypted and/or signed.
pub struct Plan {
    pub sign: Option<SignedSecretKey>,
    pub encrypt_to: Vec<SignedPublicKey>,
    /// the Autocrypt header value advertising the sender's key
    pub autocrypt: Option<String>,
}

/// Works out the keys for a message, or says which recipients have no key.
pub fn plan(from: &str, recipients: &[String], sign: bool, encrypt: bool) -> R<Plan> {
    let from = from.to_lowercase();
    with_ring(|ring| {
        let own = ring.own.iter().find(|k| emails_of(&k.public).contains(&from));
        let autocrypt = own.and_then(|k| autocrypt_value(&from, &k.public).ok());
        let mut p = Plan { sign: None, encrypt_to: vec![], autocrypt };
        if sign || encrypt {
            let Some(own) = own else {
                return Err(format!("You have no OpenPGP key for {from}. Make or import one in Settings > Privacy and security > Encryption."));
            };
            if sign {
                p.sign = Some(own.secret.clone());
            }
            if encrypt {
                let mut missing = vec![];
                for r in recipients {
                    let r = r.to_lowercase();
                    let found = ring
                        .others
                        .iter()
                        .find(|(e, _)| *e == r)
                        .map(|(_, k)| k.clone())
                        .or_else(|| ring.own.iter().find(|k| emails_of(&k.public).contains(&r)).map(|k| k.public.clone()));
                    match found {
                        Some(k) => p.encrypt_to.push(k),
                        None => missing.push(r),
                    }
                }
                if !missing.is_empty() {
                    return Err(format!(
                        "Tamurt has no OpenPGP key for {}. Ask them to send you their public key (or an email from an app with OpenPGP), or send this message without encryption.",
                        missing.join(", ")
                    ));
                }
                // you can always read your own sent mail
                p.encrypt_to.push(own.public.clone());
            }
        }
        Ok(p)
    })
}

/// Which recipients Tamurt has keys for (for the compose window).
pub fn has_keys(addrs: &[String]) -> Vec<bool> {
    with_ring(|ring| {
        addrs
            .iter()
            .map(|a| {
                let a = a.to_lowercase();
                ring.others.iter().any(|(e, _)| *e == a) || ring.own.iter().any(|k| emails_of(&k.public).contains(&a))
            })
            .collect()
    })
}

pub fn own_key_for(addr: &str) -> bool {
    let a = addr.to_lowercase();
    with_ring(|ring| ring.own.iter().any(|k| emails_of(&k.public).contains(&a)))
}

pub fn autocrypt_value(addr: &str, key: &SignedPublicKey) -> R<String> {
    let mut bin = vec![];
    key.to_writer(&mut bin).map_err(err)?;
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(bin);
    Ok(format!("addr={addr}; prefer-encrypt=mutual; keydata={b64}"))
}

/// The key that signs: a signing subkey if there is one, else the primary key.
fn signing_key(k: &SignedSecretKey) -> &dyn pgp::types::SigningKey {
    for sub in &k.secret_subkeys {
        if sub.signatures.iter().any(|s| s.key_flags().sign()) {
            return &sub.key;
        }
    }
    &k.primary_key
}

fn encryption_key(k: &SignedPublicKey) -> Option<&pgp::composed::SignedPublicSubKey> {
    k.public_subkeys.iter().find(|s| s.algorithm().can_encrypt())
}

/// Encrypts a MIME part (optionally signed inside) into an armored OpenPGP message.
pub fn encrypt(data: &[u8], to: &[SignedPublicKey], sign: Option<&SignedSecretKey>) -> R<String> {
    let mut rng = rand::thread_rng();
    let mut b = MessageBuilder::from_bytes("", data.to_vec()).seipd_v1(&mut rng, SymmetricKeyAlgorithm::AES256);
    for k in to {
        let sub = encryption_key(k).ok_or_else(|| format!("The key {} cannot be used for encryption.", fingerprint(k)))?;
        b.encrypt_to_key(&mut rng, sub).map_err(err)?;
    }
    if let Some(s) = sign {
        b.sign(signing_key(s), Password::empty(), HashAlgorithm::Sha256);
    }
    b.to_armored_string(&mut rng, ArmorOptions::default()).map_err(err)
}

/// A detached signature over exactly these bytes (the signed MIME part).
pub fn sign_detached(data: &[u8], key: &SignedSecretKey) -> R<String> {
    let sig = DetachedSignature::sign_binary_data(rand::thread_rng(), &Box::new(signing_key(key)), &Password::empty(), HashAlgorithm::Sha256, data).map_err(err)?;
    sig.to_armored_string(ArmorOptions::default()).map_err(err)
}

// ---------------------------------------------------------------- receiving

#[derive(Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Security {
    pub encrypted: bool,
    /// "", "good", "bad" or "unknown" (signed, but Tamurt has no key for the signer). S/MIME also has
    /// "untrusted" (nobody this device trusts vouches for it), "expired" and "other" (signed by
    /// somebody else than the address it shows)
    pub signature: String,
    pub signer: String,
    /// why the message could not be opened
    pub error: String,
    /// "smime", or empty for OpenPGP
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// who vouches for the certificate
    #[serde(skip_serializing_if = "String::is_empty")]
    pub issuer: String,
}

impl Security {
    pub fn to_json(&self) -> String {
        if *self == Security::default() {
            String::new()
        } else {
            serde_json::to_string(self).unwrap_or_default()
        }
    }
}

pub(crate) fn header_value(raw: &[u8], name: &str) -> Option<String> {
    // unfold the header section and find `name:`
    let end = find(raw, b"\r\n\r\n").or_else(|| find(raw, b"\n\n")).unwrap_or(raw.len());
    let head = String::from_utf8_lossy(&raw[..end]).replace("\r\n", "\n").replace("\n ", " ").replace("\n\t", " ");
    let lname = name.to_ascii_lowercase();
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim().to_ascii_lowercase() == lname).then(|| v.trim().to_string())
    })
}

pub(crate) fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

pub(crate) fn param(ct: &str, name: &str) -> Option<String> {
    ct.split(';').skip(1).find_map(|p| {
        let (k, v) = p.split_once('=')?;
        (k.trim().eq_ignore_ascii_case(name)).then(|| v.trim().trim_matches('"').to_string())
    })
}

/// The parts of a multipart body, exactly as they are in the raw bytes
/// (each without the line break that comes before the next boundary).
pub(crate) fn raw_parts<'a>(raw: &'a [u8], boundary: &str) -> Vec<&'a [u8]> {
    let delim = format!("--{boundary}");
    let d = delim.as_bytes();
    let mut out = vec![];
    let mut starts = vec![];
    let mut i = 0;
    while let Some(p) = find(&raw[i..], d) {
        let at = i + p;
        let line_start = at == 0 || raw[at - 1] == b'\n';
        if line_start {
            starts.push(at);
        }
        i = at + d.len();
    }
    for w in starts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut s = a + d.len();
        // skip the rest of the boundary line
        while s < b && raw[s] != b'\n' {
            s += 1;
        }
        s += 1;
        let mut e = b;
        if e >= 2 && raw[e - 2..e] == *b"\r\n" {
            e -= 2;
        } else if e >= 1 && raw[e - 1] == b'\n' {
            e -= 1;
        }
        if s <= e {
            out.push(&raw[s..e]);
        }
    }
    out
}

pub(crate) fn body_of(part: &[u8]) -> &[u8] {
    match find(part, b"\r\n\r\n") {
        Some(p) => &part[p + 4..],
        None => match find(part, b"\n\n") {
            Some(p) => &part[p + 2..],
            None => part,
        },
    }
}

fn signer_key(from: &str) -> Option<SignedPublicKey> {
    let from = from.to_lowercase();
    with_ring(|ring| {
        ring.others
            .iter()
            .find(|(e, _)| *e == from)
            .map(|(_, k)| k.clone())
            .or_else(|| ring.own.iter().find(|k| emails_of(&k.public).contains(&from)).map(|k| k.public.clone()))
    })
}

/// Decrypts an armored OpenPGP message with any of your keys; checks a signature inside.
fn decrypt_armored(armored: &str, from: &str, sec: &mut Security) -> Option<Vec<u8>> {
    Message::from_string(armored).ok()?;
    let keys: Vec<SignedSecretKey> = with_ring(|r| r.own.iter().map(|k| k.secret.clone()).collect());
    sec.encrypted = true;
    if keys.is_empty() {
        sec.error = "This message is encrypted, and you have no OpenPGP key in Tamurt yet. Import your secret key in Settings > Privacy and security > Encryption.".into();
        return None;
    }
    for k in &keys {
        let Ok((m, _)) = Message::from_string(armored) else { break };
        let Ok(mut d) = m.decrypt(&Password::empty(), k) else { continue };
        if d.is_compressed() {
            match d.decompress() {
                Ok(x) => d = x,
                Err(_) => continue,
            }
        }
        let Ok(data) = d.as_data_vec() else { continue };
        if d.is_signed() {
            match signer_key(from) {
                Some(pk) => {
                    sec.signature = if d.verify(&pk).is_ok() { "good" } else { "bad" }.into();
                    sec.signer = from.to_string();
                }
                None => {
                    sec.signature = "unknown".into();
                    sec.signer = from.to_string();
                }
            }
        }
        return Some(data);
    }
    sec.error = "This message is encrypted to a key you don't have in Tamurt.".into();
    None
}

/// Opens an encrypted or signed message. Returns the inner MIME part to show
/// (for encrypted mail) and what Tamurt could check about it.
pub fn open(raw: &[u8], from: &str) -> Option<(Option<Vec<u8>>, Security)> {
    let ct = header_value(raw, "content-type").unwrap_or_default();
    let lct = ct.to_ascii_lowercase();
    let mut sec = Security::default();
    if lct.starts_with("multipart/encrypted") && lct.contains("pgp-encrypted") {
        let boundary = param(&ct, "boundary")?;
        let parts = raw_parts(raw, &boundary);
        let armored = parts.iter().map(|p| String::from_utf8_lossy(body_of(p)).to_string()).find(|b| b.contains("-----BEGIN PGP MESSAGE-----"))?;
        let inner = decrypt_armored(&armored, from, &mut sec);
        // the inner part may itself be signed (sign, then encrypt, as some apps do)
        if let Some(i) = &inner {
            if let Some((_, s2)) = open(i, from) {
                if !s2.signature.is_empty() && sec.signature.is_empty() {
                    sec.signature = s2.signature;
                    sec.signer = s2.signer;
                }
            }
        }
        return Some((inner, sec));
    }
    if lct.starts_with("multipart/signed") && lct.contains("pgp-signature") {
        let boundary = param(&ct, "boundary")?;
        let parts = raw_parts(raw, &boundary);
        let (signed, sigpart) = (parts.first()?, parts.get(1)?);
        let sig_text = String::from_utf8_lossy(body_of(sigpart)).to_string();
        sec.signer = from.to_string();
        sec.signature = match (DetachedSignature::from_string(&sig_text), signer_key(from)) {
            (Ok((sig, _)), Some(pk)) => {
                // RFC 3156: the signed part with CRLF line ends
                let canon = to_crlf(signed);
                if sig.verify(&pk, &canon).is_ok() { "good" } else { "bad" }.into()
            }
            (Ok(_), None) => "unknown".into(),
            (Err(_), _) => "bad".into(),
        };
        return Some((None, sec));
    }
    // inline OpenPGP in a plain text body
    let text = String::from_utf8_lossy(body_of(raw));
    if let (Some(a), Some(b)) = (text.find("-----BEGIN PGP MESSAGE-----"), text.find("-----END PGP MESSAGE-----")) {
        let armored = text[a..b + "-----END PGP MESSAGE-----".len()].to_string();
        let plain = decrypt_armored(&armored, from, &mut sec);
        let inner = plain.map(|p| {
            let mut m = b"Content-Type: text/plain; charset=utf-8\r\n\r\n".to_vec();
            m.extend_from_slice(&p);
            m
        });
        return Some((inner, sec));
    }
    None
}

pub(crate) fn to_crlf(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len() + 64);
    for (i, &c) in b.iter().enumerate() {
        if c == b'\n' && (i == 0 || b[i - 1] != b'\r') {
            out.push(b'\r');
        }
        out.push(c);
    }
    out
}

/// Learns the sender's key from an Autocrypt header (only for the sender's own address).
pub fn learn_autocrypt(conn: &Connection, raw: &[u8], from: &str) -> R<bool> {
    let Some(v) = header_value(raw, "autocrypt") else { return Ok(false) };
    let mut addr = String::new();
    let mut data = String::new();
    for kv in v.split(';') {
        let (k, val) = kv.split_once('=').unwrap_or((kv, ""));
        match k.trim() {
            "addr" => addr = val.trim().to_lowercase(),
            "keydata" => data = val.split_whitespace().collect(),
            _ => {}
        }
    }
    if addr.is_empty() || addr != from.to_lowercase() || data.is_empty() {
        return Ok(false);
    }
    use base64::Engine;
    let Ok(bin) = base64::engine::general_purpose::STANDARD.decode(data.as_bytes()) else { return Ok(false) };
    let Ok(key) = SignedPublicKey::from_bytes(&bin[..]) else { return Ok(false) };
    if !emails_of(&key).contains(&addr) {
        return Ok(false);
    }
    // never replace a key the user imported or has as their own
    let own = with_ring(|r| r.own.iter().any(|k| emails_of(&k.public).contains(&addr)));
    if own {
        return Ok(false);
    }
    let imported = db::records(conn, "pgp.pub")?.iter().any(|r| r.data["email"] == addr && r.data["source"] == "imported");
    if imported {
        return Ok(false);
    }
    let added = save_public(conn, &key, "autocrypt")?.is_some();
    if added {
        load(conn)?;
    }
    Ok(added)
}

#[cfg(test)]
pub fn reset_for_tests() {
    *KEYRING.write().unwrap_or_else(|e| e.into_inner()) = Some(Keyring::default());
}

#[cfg(test)]
mod tests {
    //! Tamurt against GnuPG: what Tamurt encrypts and signs, GnuPG opens and checks,
    //! and the other way round. Skipped when gpg is not installed (CI has it).
    use super::*;
    use crate::send::{build_lettre, Outgoing};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::Mutex;

    // the keyring is shared by the whole app, so these tests take turns
    static TURN: Mutex<()> = Mutex::new(());

    fn have_gpg() -> bool {
        Command::new("gpg").arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
    }

    struct Gpg(PathBuf);
    impl Gpg {
        fn new() -> Self {
            let d = std::env::temp_dir().join(format!("tamurt-gpg-{}", rand::random::<u32>()));
            std::fs::create_dir_all(&d).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
            }
            Gpg(d)
        }
        fn run(&self, args: &[&str], input: &[u8]) -> (bool, Vec<u8>, String) {
            use std::io::Write;
            let mut c = Command::new("gpg")
                .env("GNUPGHOME", &self.0)
                .args(["--batch", "--yes", "--pinentry-mode", "loopback", "--passphrase", ""])
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            c.stdin.take().unwrap().write_all(input).unwrap();
            let o = c.wait_with_output().unwrap();
            (o.status.success(), o.stdout, String::from_utf8_lossy(&o.stderr).to_string())
        }
        fn new_key(&self, uid: &str) {
            let (ok, _, e) = self.run(&["--quick-gen-key", uid, "default", "default", "never"], b"");
            assert!(ok, "gpg key: {e}");
        }
        fn public(&self, who: &str) -> String {
            String::from_utf8(self.run(&["--armor", "--export", who], b"").1).unwrap()
        }
        fn import(&self, armored: &str) {
            let (ok, _, e) = self.run(&["--import"], armored.as_bytes());
            assert!(ok, "gpg import: {e}");
        }
    }

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        reset_for_tests();
        c
    }

    fn mail(from: &str, to: &str, text: &str, sign: bool, encrypt: bool) -> Vec<u8> {
        let o = Outgoing {
            from: from.into(),
            to: vec![to.into()],
            subject: "Secret plans".into(),
            text: text.into(),
            message_id: format!("{}@example.org", rand::random::<u32>()),
            date: db::now_ms(),
            pgp_sign: sign,
            pgp_encrypt: encrypt,
            ..Default::default()
        };
        build_lettre(&o).unwrap().formatted()
    }

    fn part_after(raw: &[u8], marker: &str) -> String {
        let s = String::from_utf8_lossy(raw);
        let i = s.find(marker).unwrap();
        let end_marker = if marker.contains("MESSAGE") { "-----END PGP MESSAGE-----" } else { "-----END PGP SIGNATURE-----" };
        let j = s[i..].find(end_marker).unwrap() + i + end_marker.len();
        s[i..j].to_string()
    }

    #[test]
    fn tamurt_encrypts_and_gnupg_reads_it() {
        if !have_gpg() {
            return eprintln!("skipped: gpg not installed");
        }
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let c = db();
        let g = Gpg::new();
        g.new_key("Bob <bob@example.org>");
        import(&c, &g.public("bob@example.org")).unwrap();
        generate_for(&c, "Alice", "alice@example.org").unwrap();
        let alice_pub = export_public(&c, list(&c).unwrap().iter().find(|k| k.own).unwrap().id).unwrap();
        g.import(&alice_pub);

        let raw = mail("Alice <alice@example.org>", "bob@example.org", "Meet at the lab at 9.", true, true);
        let text = String::from_utf8_lossy(&raw);
        assert!(text.contains("multipart/encrypted"), "PGP/MIME");
        assert!(!text.contains("Meet at the lab"), "nothing readable on the wire");
        assert!(text.contains("Autocrypt: addr=alice@example.org"), "key travels with the mail");

        let (ok, plain, e) = g.run(&["--decrypt"], part_after(&raw, "-----BEGIN PGP MESSAGE-----").as_bytes());
        assert!(ok, "GnuPG decrypts Tamurt's mail: {e}");
        assert!(String::from_utf8_lossy(&plain).contains("Meet at the lab at 9."));
        assert!(e.contains("Good signature from \"Alice"), "GnuPG checks Tamurt's signature: {e}");

        // and Tamurt reads its own sent copy (it is encrypted to the sender too)
        let nm = crate::net::parse_raw(&raw, 1, 1).unwrap();
        assert!(nm.body_text.contains("Meet at the lab at 9."));
        let sec: Security = serde_json::from_str(&nm.security).unwrap();
        assert!(sec.encrypted);
        assert_eq!(sec.signature, "good");
    }

    #[test]
    fn gnupg_encrypts_and_tamurt_reads_it() {
        if !have_gpg() {
            return eprintln!("skipped: gpg not installed");
        }
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let c = db();
        let g = Gpg::new();
        g.new_key("Bob <bob@example.org>");
        import(&c, &g.public("bob@example.org")).unwrap();
        generate_for(&c, "Alice", "alice@example.org").unwrap();
        g.import(&export_public(&c, list(&c).unwrap().iter().find(|k| k.own).unwrap().id).unwrap());

        // PGP/MIME, signed and encrypted by GnuPG, with an attachment inside
        let inner = "Content-Type: multipart/mixed; boundary=\"in\"\r\n\r\n--in\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello from GnuPG \u{0645}\u{0631}\u{062D}\u{0628}\u{0627}\r\n--in\r\nContent-Type: application/pdf; name=\"plan.pdf\"\r\nContent-Disposition: attachment; filename=\"plan.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK\r\n--in--\r\n";
        let (ok, armored, e) = g.run(&["--armor", "--encrypt", "--sign", "-u", "bob@example.org", "-r", "alice@example.org", "--trust-model", "always"], inner.as_bytes());
        assert!(ok, "{e}");
        let raw = format!(
            "From: Bob <bob@example.org>\r\nTo: alice@example.org\r\nSubject: ...\r\nMIME-Version: 1.0\r\nContent-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=\"out\"\r\n\r\n--out\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n--out\r\nContent-Type: application/octet-stream\r\n\r\n{}\r\n--out--\r\n",
            String::from_utf8_lossy(&armored)
        );
        let nm = crate::net::parse_raw(raw.as_bytes(), 1, 1).unwrap();
        assert!(nm.body_text.contains("Hello from GnuPG \u{0645}\u{0631}\u{062D}\u{0628}\u{0627}"), "{:?}", nm.body_text);
        assert_eq!(nm.attachments.len(), 1, "the attachment inside comes out");
        assert_eq!(nm.attachments[0].0, "plan.pdf");
        let sec: Security = serde_json::from_str(&nm.security).unwrap();
        assert!(sec.encrypted && sec.signature == "good", "{sec:?}");

        // inline OpenPGP (older apps put the armored text in the body)
        let (_, inline, _) = g.run(&["--armor", "--encrypt", "-r", "alice@example.org", "--trust-model", "always"], b"Inline secret");
        let raw2 = format!("From: bob@example.org\r\nSubject: x\r\nContent-Type: text/plain\r\n\r\n{}", String::from_utf8_lossy(&inline));
        let nm2 = crate::net::parse_raw(raw2.as_bytes(), 1, 1).unwrap();
        assert_eq!(nm2.body_text.trim(), "Inline secret");
    }

    #[test]
    fn signatures_check_both_ways() {
        if !have_gpg() {
            return eprintln!("skipped: gpg not installed");
        }
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let c = db();
        let g = Gpg::new();
        g.new_key("Bob <bob@example.org>");
        import(&c, &g.public("bob@example.org")).unwrap();
        generate_for(&c, "Alice", "alice@example.org").unwrap();
        g.import(&export_public(&c, list(&c).unwrap().iter().find(|k| k.own).unwrap().id).unwrap());

        // Tamurt signs: GnuPG checks the exact signed part, as Thunderbird would
        let raw = mail("Alice <alice@example.org>", "bob@example.org", "Signed but readable, with a line ending in spaces   \nand more.", true, false);
        let ct = header_value(&raw, "content-type").unwrap();
        let parts = raw_parts(&raw, &param(&ct, "boundary").unwrap());
        let dir = std::env::temp_dir().join(format!("sig-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let (data, sig) = (dir.join("data"), dir.join("data.asc"));
        std::fs::write(&data, to_crlf(parts[0])).unwrap();
        std::fs::write(&sig, body_of(parts[1])).unwrap();
        let (ok, _, e) = g.run(&["--verify", sig.to_str().unwrap(), data.to_str().unwrap()], b"");
        assert!(ok && e.contains("Good signature"), "GnuPG checks Tamurt's PGP/MIME signature: {e}");
        let nm = crate::net::parse_raw(&raw, 1, 1).unwrap();
        assert!(nm.body_text.contains("Signed but readable"));
        assert_eq!(serde_json::from_str::<Security>(&nm.security).unwrap().signature, "good");
        assert!(nm.attachments.is_empty(), "the signature file is not shown as an attachment");

        // someone changes the text on the way: the check fails
        let tampered = String::from_utf8_lossy(&raw).replace("Signed but readable", "Signed but changed!");
        let bad = crate::net::parse_raw(tampered.as_bytes(), 1, 1).unwrap();
        assert_eq!(serde_json::from_str::<Security>(&bad.security).unwrap().signature, "bad");

        // GnuPG signs a PGP/MIME message: Tamurt checks it
        let part = "Content-Type: text/plain; charset=us-ascii\r\n\r\nFrom Bob, signed.\r\n";
        // RFC 3156: the line break before the boundary is not part of the signed content
        let (ok, gsig, e) = g.run(&["--armor", "--detach-sign", "-u", "bob@example.org"], part.trim_end_matches("\r\n").as_bytes());
        assert!(ok, "{e}");
        let signed = format!(
            "From: Bob <bob@example.org>\r\nSubject: s\r\nMIME-Version: 1.0\r\nContent-Type: multipart/signed; micalg=pgp-sha256; protocol=\"application/pgp-signature\"; boundary=\"sb\"\r\n\r\n--sb\r\n{}\r\n--sb\r\nContent-Type: application/pgp-signature\r\n\r\n{}\r\n--sb--\r\n",
            part.trim_end_matches("\r\n"),
            String::from_utf8_lossy(&gsig)
        );
        let nm = crate::net::parse_raw(signed.as_bytes(), 1, 1).unwrap();
        let sec: Security = serde_json::from_str(&nm.security).unwrap();
        assert_eq!(sec.signature, "good", "Tamurt checks GnuPG's signature");

        // signed by someone Tamurt has no key for
        let unknown = signed.replace("bob@example.org", "stranger@example.org");
        let nm = crate::net::parse_raw(unknown.as_bytes(), 1, 1).unwrap();
        assert_eq!(serde_json::from_str::<Security>(&nm.security).unwrap().signature, "unknown");
    }

    #[test]
    fn keys_travel_with_mail_autocrypt() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let c = db();
        generate_for(&c, "Alice", "alice@example.org").unwrap();
        let raw = mail("Alice <alice@example.org>", "carol@example.org", "Hi Carol", false, false);
        // Carol's Tamurt: a fresh database and keyring
        let carol = db();
        let mut nm = crate::net::parse_raw(&raw, 0, 0).unwrap();
        carol.execute("INSERT INTO accounts(id,name,kind) VALUES(1,'c','imap')", []).unwrap();
        carol.execute("INSERT INTO folders(id,account_id,name) VALUES(1,1,'Inbox')", []).unwrap();
        nm.folder_id = 1;
        nm.account_id = 1;
        db::insert_message(&carol, &nm).unwrap();
        let keys = list(&carol).unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!((keys[0].email.as_str(), keys[0].source.as_str()), ("alice@example.org", "autocrypt"));
        // now Carol can write to Alice encrypted
        assert!(plan("carol@example.org", &["alice@example.org".into()], false, true).is_err(), "Carol has no key of her own yet");
        generate_for(&carol, "Carol", "carol@example.org").unwrap();
        assert_eq!(plan("carol@example.org", &["alice@example.org".into()], true, true).unwrap().encrypt_to.len(), 2);
        // a header claiming another address is ignored
        let forged = String::from_utf8_lossy(&raw).replace("From: Alice <alice@example.org>", "From: Mallory <mallory@example.org>");
        let mut nm = crate::net::parse_raw(forged.as_bytes(), 1, 1).unwrap();
        nm.message_id = "<forged@x>".into();
        db::insert_message(&carol, &nm).unwrap();
        assert!(!list(&carol).unwrap().iter().any(|k| k.email == "mallory@example.org"));
    }

    #[test]
    fn missing_keys_are_explained_and_passphrase_keys_refused() {
        let _t = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let c = db();
        generate_for(&c, "Alice", "alice@example.org").unwrap();
        let e = plan("alice@example.org", &["nokey@example.org".into()], false, true).err().unwrap();
        assert!(e.contains("nokey@example.org"), "{e}");
        let e = plan("other@example.org", &[], true, false).err().unwrap();
        assert!(e.contains("Settings"), "{e}");
        if have_gpg() {
            let g = Gpg::new();
            let (ok, _, err) = g.run(&["--passphrase", "hunter2", "--quick-gen-key", "Pass <pass@example.org>", "default", "default", "never"], b"");
            assert!(ok, "{err}");
            let (_, sk, _) = g.run(&["--passphrase", "hunter2", "--armor", "--export-secret-keys", "pass@example.org"], b"");
            let e = import(&c, &String::from_utf8_lossy(&sk)).err().unwrap();
            assert!(e.contains("passphrase"), "{e}");
        }
        let _ = Path::new(".");
    }
}
