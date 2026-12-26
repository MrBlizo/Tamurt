//! The mail database's lock, backups, and moving accounts to a phone.
//!
//! - Encryption: SQLCipher with a random key. The key lies beside the database, sealed like the
//!   saved passwords (Windows account or Android Keystore), so nobody else on the computer and
//!   nobody with a copy of the files can read the mail.
//! - Changing the database file only happens while Tamurt starts, before anything has it open.
//!   A new file is written and checked first; the old one is only let go after that.
//! - A backup is one encrypted database, opened with the password chosen for it, so it also
//!   opens on another computer. Passwords and sign-ins travel inside it.
use crate::db::{self, err, R};
use crate::secrets;
use crate::AppState;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, State};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Keys already read, by database file: unsealing takes a moment and files are opened often.
static KEYS: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);
/// What the start had to say ("your mail is encrypted now", or why it isn't).
static NEWS: Mutex<Option<News>> = Mutex::new(None);

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct News {
    pub ok: bool,
    pub text: String,
}

fn news(ok: bool, text: impl Into<String>) {
    *NEWS.lock().unwrap_or_else(|e| e.into_inner()) = Some(News { ok, text: text.into() });
}

fn beside(db: &Path, name: &str) -> PathBuf {
    db.with_file_name(name)
}

fn key_file(db: &Path) -> PathBuf {
    beside(db, "tamurt.key")
}

/// Whether a database file can be read without a key; None when there is nothing in it yet.
pub fn is_plain(path: &Path) -> Option<bool> {
    let mut head = [0u8; 16];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    Some(&head == b"SQLite format 3\0")
}

fn stored_key(db: &Path) -> Option<String> {
    let mut keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
    let keys = keys.get_or_insert_with(HashMap::new);
    if let Some(k) = keys.get(db) {
        return Some(k.clone());
    }
    let k = secrets::open(std::fs::read_to_string(key_file(db)).ok()?.trim());
    if k.len() != 64 || !k.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    keys.insert(db.to_path_buf(), k.clone());
    Some(k)
}

/// The key as SQLCipher takes it: 32 bytes as they are, no slow password stretching on every open.
fn raw(key: &str) -> String {
    format!("x'{key}'")
}

/// The key for `db`, made on first use. It counts only once it was read back from the disk.
fn make_key(db: &Path) -> R<String> {
    if let Some(k) = stored_key(db) {
        return Ok(k);
    }
    let bytes: [u8; 32] = rand::random();
    let k: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let file = key_file(db);
    if file.exists() {
        // a key that can't be read here may still open another file somewhere: it is kept
        std::fs::rename(&file, beside(db, &format!("tamurt-{}.key", stamp()))).map_err(err)?;
    }
    write_safely(&file, secrets::seal(&k)?.as_bytes())?;
    match stored_key(db) {
        Some(back) if back == k => Ok(k),
        _ => Err("The key for your mail could not be kept safely, so nothing was changed.".into()),
    }
}

fn write_safely(path: &Path, data: &[u8]) -> R<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp).map_err(err)?;
    f.write_all(data).map_err(err)?;
    f.sync_all().map_err(err)?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(err)
}

/// Called by db::open on every connection: gives the key when the file needs one.
pub fn unlock(conn: &Connection, path: &Path) -> R<()> {
    if is_plain(path) != Some(false) {
        return Ok(());
    }
    let key = stored_key(path).ok_or("Your mail on this device is encrypted, and its key can't be read here.")?;
    conn.pragma_update(None, "key", raw(&key)).map_err(err)?;
    conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |_| Ok(())).map_err(|_| "Your mail on this device is encrypted, and its key doesn't fit.".to_string())
}

// ---------------------------------------------------------------- copying and checking

fn tables(c: &Connection) -> R<Vec<String>> {
    let mut st = c.prepare("SELECT name FROM sqlite_master WHERE type='table' AND sql NOT LIKE 'CREATE VIRTUAL%' AND name NOT LIKE 'sqlite_%' ORDER BY name").map_err(err)?;
    let v = st.query_map([], |r| r.get(0)).map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)?;
    Ok(v)
}

/// A complete copy of the open database into a new file. `key` "" writes it unencrypted.
fn copy_to(c: &Connection, dest: &Path, key: &str) -> R<()> {
    remove_db(dest);
    std::fs::File::create(dest).map_err(err)?;
    c.execute("ATTACH DATABASE ?1 AS copy KEY ?2", params![dest.to_string_lossy(), key]).map_err(err)?;
    let done = c.query_row("SELECT sqlcipher_export('copy')", [], |_| Ok(())).map_err(|e| match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DiskFull) => "There is not enough free space for the copy.".to_string(),
        _ => err(e),
    });
    let detached = c.execute_batch("DETACH DATABASE copy").map_err(err);
    done.and(detached)
}

fn open_with(path: &Path, key: &str) -> R<Connection> {
    // must exist: opening would make an empty file otherwise
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(err)?;
    if !key.is_empty() {
        c.pragma_update(None, "key", key).map_err(err)?;
    }
    c.query_row("SELECT COUNT(*) FROM sqlite_master", [], |_| Ok(())).map_err(err)?;
    Ok(c)
}

/// Every page is intact and every table has as many rows as in the original.
fn same(original: &Connection, copy: &Path, key: &str) -> R<()> {
    let c = open_with(copy, key)?;
    let whole: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0)).map_err(err)?;
    if whole != "ok" {
        return Err(format!("The new copy is damaged ({whole})."));
    }
    if !key.is_empty() {
        let mut st = c.prepare("PRAGMA cipher_integrity_check").map_err(err)?;
        if st.exists([]).map_err(err)? {
            return Err("The new copy is damaged.".into());
        }
    }
    let have = tables(&c)?;
    for t in tables(original)? {
        let n = |c: &Connection| c.query_row(&format!("SELECT COUNT(*) FROM \"{t}\""), [], |r| r.get::<_, i64>(0)).map_err(err);
        if !have.contains(&t) || n(original)? != n(&c)? {
            return Err(format!("The new copy is not complete ({t})."));
        }
    }
    Ok(())
}

fn remove_db(path: &Path) {
    for end in ["", "-wal", "-shm", "-journal"] {
        let mut p = path.as_os_str().to_owned();
        p.push(end);
        let _ = std::fs::remove_file(PathBuf::from(p));
    }
}

/// Windows refuses to rename a file that is still open: the Tamurt that is just closing, or a
/// virus scanner, needs a moment.
fn rename_patiently(from: &Path, to: &Path) -> R<()> {
    let mut last = String::new();
    for _ in 0..60 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => last = e.to_string(),
        }
        if !from.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Err(format!("The mail file is still in use ({last})."))
}

fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d-%H%M%S").to_string()
}

// ---------------------------------------------------------------- the change at start

#[derive(Serialize, Deserialize, Debug)]
struct Plan {
    /// encrypt, decrypt or restore
    what: String,
}

fn plan_file(db: &Path) -> PathBuf {
    beside(db, "tamurt.next.json")
}

const NEW: &str = "tamurt.new.sqlite";
const OLD: &str = "tamurt.old.sqlite";

/// The computer was switched off between the two renames of an earlier change: the old file goes back.
pub fn mend(db: &Path) {
    if !db.exists() && beside(db, OLD).exists() {
        let _ = std::fs::rename(beside(db, OLD), db);
    }
}

/// Runs before anything opens the database: finishes what Settings asked for, and steps around
/// a database that can't be unlocked (it is kept, never deleted).
pub fn prepare(db: &Path) {
    mend(db);
    if let Ok(text) = std::fs::read_to_string(plan_file(db)) {
        let plan: Option<Plan> = serde_json::from_str(&text).ok();
        // one try: a change that can't be made must not stop Tamurt from starting
        let _ = std::fs::remove_file(plan_file(db));
        if let Some(p) = plan {
            match carry_out(db, &p.what) {
                Ok(text) => news(true, text),
                Err(e) => news(false, format!("{e} Your mail is as it was before.")),
            }
        }
    }
    remove_db(&beside(db, NEW));
    if is_plain(db) == Some(false) && stored_key(db).is_none() {
        let kept = beside(db, &format!("tamurt-locked-{}.sqlite", stamp()));
        if std::fs::rename(db, &kept).is_ok() {
            for end in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(PathBuf::from(format!("{}{end}", db.display())));
            }
            news(false, "Your encrypted mail can't be opened with this device account: its key belongs to another one. Tamurt started empty and kept the locked file. Restore a backup, or add your accounts again.");
        }
    }
}

fn carry_out(db: &Path, what: &str) -> R<String> {
    let (new, old) = (beside(db, NEW), beside(db, OLD));
    let text = match what {
        "encrypt" | "decrypt" => {
            let on = what == "encrypt";
            if is_plain(db) != Some(on) {
                return Ok(if on { "Your mail is already encrypted." } else { "Your mail is not encrypted." }.into());
            }
            let key = if on { raw(&make_key(db)?) } else { String::new() };
            let c = db::open(db)?;
            // nobody else may write while the copy is made
            c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE; PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; COMMIT;")
                .map_err(|_| "Your mail is in use, so it could not be changed now.".to_string())?;
            copy_to(&c, &new, &key)?;
            same(&c, &new, &key)?;
            if on { "Your mail on this device is encrypted now." } else { "Your mail on this device is no longer encrypted." }
        }
        "restore" => {
            if !new.exists() {
                return Err("The restored copy is missing.".into());
            }
            "Your backup is restored."
        }
        _ => return Err("Unknown change.".into()),
    };
    remove_db(&old);
    let had = db.exists();
    if had {
        rename_patiently(db, &old)?;
        for end in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(PathBuf::from(format!("{}{end}", db.display())));
        }
    }
    let back = |e: String| {
        remove_db(db);
        if had {
            let _ = std::fs::rename(&old, db);
        }
        e
    };
    rename_patiently(&new, db).map_err(back)?;
    db::open(db).map_err(back)?;
    if what == "restore" {
        // the mail that was here stays until its owner removes it
        if had {
            let _ = std::fs::rename(&old, beside(db, &format!("tamurt-before-restore-{}.sqlite", stamp())));
        }
    } else {
        remove_db(&old);
    }
    Ok(text.into())
}

// ---------------------------------------------------------------- backups

/// Tables of one database into another that has them already, column by column by name.
fn copy_rows(c: &Connection, from: &str, to: &str, table: &str, cond: &str) -> R<()> {
    let cols = |s: &str| -> R<Vec<String>> {
        let mut st = c.prepare(&format!("SELECT name FROM pragma_table_info('{table}', '{s}')")).map_err(err)?;
        let v = st.query_map([], |r| r.get(0)).map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)?;
        Ok(v)
    };
    let theirs = cols(to)?;
    let both: Vec<String> = cols(from)?.into_iter().filter(|x| theirs.contains(x)).map(|x| format!("\"{x}\"")).collect();
    let list = both.join(",");
    c.execute_batch(&format!("INSERT OR REPLACE INTO {to}.{table}({list}) SELECT {list} FROM {from}.{table} {cond}")).map_err(err)
}

const SEALED: [&str; 6] = ["password", "oauth_access", "oauth_refresh", "cal_refresh", "graph_refresh", "auto_refresh"];

/// Passwords and sign-ins are sealed to one device: opened for the trip (`out`), sealed again on arrival.
fn reseal(c: &Connection, out: bool) -> R<()> {
    let turn = |v: &str| if out { Ok(secrets::open(v)) } else { secrets::seal(v) };
    for col in SEALED {
        let rows: Vec<(i64, String)> = {
            let mut st = c.prepare(&format!("SELECT id, {col} FROM accounts WHERE {col}<>''")).map_err(err)?;
            let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?.flatten().collect();
            v
        };
        for (id, v) in rows {
            c.execute(&format!("UPDATE accounts SET {col}=?2 WHERE id=?1"), params![id, turn(&v)?]).map_err(err)?;
        }
    }
    for r in db::records(c, "pgpkey")? {
        if let Some(s) = r.data["secret"].as_str().filter(|s| !s.is_empty()) {
            let mut d = r.data.clone();
            d["secret"] = json!(turn(s)?);
            c.execute("UPDATE records SET data=?2 WHERE id=?1", params![r.id, d.to_string()]).map_err(err)?;
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub made: i64,
    pub version: String,
    /// everything, or without the mail that the servers have
    pub whole: bool,
    pub accounts: Vec<String>,
    pub emails: i64,
    pub contacts: i64,
    pub events: i64,
}

/// Mail that only this device has: POP3 accounts, local folders, what is not on a server yet.
const ONLY_HERE: &str = "NOT (remote_uid>0 AND account_id IN (SELECT id FROM accounts WHERE kind='imap'))";

pub fn make_backup(c: &Connection, dest: &Path, password: &str, whole: bool) -> R<BackupInfo> {
    if password.chars().count() < 8 {
        return Err("Choose a password with at least 8 characters.".into());
    }
    if whole {
        copy_to(c, dest, password)?;
        same(c, dest, password)?;
    } else {
        remove_db(dest);
        c.execute("ATTACH DATABASE ?1 AS copy KEY ?2", params![dest.to_string_lossy(), password]).map_err(err)?;
        let done = (|| {
            // an empty file first, then the same tables Tamurt makes on a new device
            c.execute_batch("CREATE TABLE copy.backup_new(x); DROP TABLE copy.backup_new;").map_err(err)?;
            db::migrate(&open_with(dest, password)?)?;
            for t in ["accounts", "folders", "records", "note_pics", "settings", "junk_tokens", "pop_seen"] {
                copy_rows(c, "main", "copy", t, "")?;
            }
            copy_rows(c, "main", "copy", "messages", &format!("WHERE {ONLY_HERE}"))?;
            copy_rows(c, "main", "copy", "attachments", &format!("WHERE message_id IN (SELECT id FROM main.messages WHERE {ONLY_HERE})"))?;
            // the servers list their mail again from the start
            c.execute_batch("UPDATE copy.folders SET uid_validity=0, uid_next=0, modseq=0, complete=0, last_uid=0 WHERE account_id IN (SELECT id FROM copy.accounts WHERE kind='imap')").map_err(err)
        })();
        let detached = c.execute_batch("DETACH DATABASE copy").map_err(err);
        done.and(detached)?;
    }
    let b = open_with(dest, password)?;
    reseal(&b, true)?;
    let count = |sql: &str| b.query_row(sql, [], |r| r.get::<_, i64>(0)).map_err(err);
    let info = BackupInfo {
        made: db::now_ms(),
        version: VERSION.into(),
        whole,
        accounts: db::accounts(&b)?.into_iter().filter(|a| a.kind != "local").map(|a| a.email).collect(),
        emails: count("SELECT COUNT(*) FROM messages")?,
        contacts: count("SELECT COUNT(*) FROM records WHERE kind='contact'")?,
        events: count("SELECT COUNT(*) FROM records WHERE kind='event'")?,
    };
    b.execute_batch("CREATE TABLE IF NOT EXISTS tamurt_backup(info TEXT NOT NULL); DELETE FROM tamurt_backup;").map_err(err)?;
    b.execute("INSERT INTO tamurt_backup VALUES (?1)", [serde_json::to_string(&info).map_err(err)?]).map_err(err)?;
    // one file, nothing beside it
    b.execute_batch("PRAGMA journal_mode=DELETE;").map_err(err)?;
    drop(b);
    // the last word: it opens with the password and says what is in it
    read_backup(dest, password)
}

fn newer(theirs: &str) -> bool {
    let n = |v: &str| v.split(['.', '-']).take(3).map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    n(theirs) > n(VERSION)
}

pub fn read_backup(path: &Path, password: &str) -> R<BackupInfo> {
    match is_plain(path) {
        None => return Err("This file is empty or can't be read.".into()),
        Some(true) => return Err("This is not a Tamurt backup.".into()),
        Some(false) => {}
    }
    let c = open_with(path, password).map_err(|_| "The password doesn't open this file, or it is not a Tamurt backup.".to_string())?;
    let info: String = c.query_row("SELECT info FROM tamurt_backup", [], |r| r.get(0)).map_err(|_| "This is not a Tamurt backup.".to_string())?;
    let info: BackupInfo = serde_json::from_str(&info).map_err(err)?;
    if newer(&info.version) {
        return Err(format!("This backup was made by Tamurt {}, which is newer than this one ({VERSION}). Update Tamurt first.", info.version));
    }
    Ok(info)
}

/// Makes the restored database ready beside the current one; the next start puts it in place.
/// The backup file itself is only read.
pub fn plan_restore(db: &Path, backup: &Path, password: &str) -> R<BackupInfo> {
    let info = read_backup(backup, password)?;
    let new = beside(db, NEW);
    // encrypted here means encrypted after the restore too
    let key = if is_plain(db) == Some(false) { raw(&make_key(db)?) } else { String::new() };
    {
        let b = open_with(backup, password)?;
        let whole: String = b.query_row("PRAGMA quick_check(1)", [], |r| r.get(0)).map_err(err)?;
        if whole != "ok" {
            return Err("This backup is damaged and was not restored.".into());
        }
        copy_to(&b, &new, &key)?;
        same(&b, &new, &key)?;
    }
    let c = open_with(&new, &key)?;
    c.execute_batch("DROP TABLE tamurt_backup;").map_err(err)?;
    db::migrate(&c)?;
    reseal(&c, false)?;
    c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE;").map_err(err)?;
    drop(c);
    plan(db, "restore")?;
    Ok(info)
}

pub fn plan(db: &Path, what: &str) -> R<()> {
    write_safely(&plan_file(db), serde_json::to_string(&Plan { what: what.into() }).map_err(err)?.as_bytes())
}

// ---------------------------------------------------------------- accounts to a phone

/// Accounts with their sign-ins, and the small things that make Tamurt yours. No mail: the
/// phone gets that from the servers.
pub fn accounts_out(c: &Connection, ids: &[i64]) -> R<Value> {
    let cols: Vec<String> = {
        let mut st = c.prepare("SELECT name FROM pragma_table_info('accounts') WHERE name NOT IN ('id','sort_order','created','demo_cursor','oauth_access','oauth_expiry')").map_err(err)?;
        let v = st.query_map([], |r| r.get(0)).map_err(err)?.flatten().collect();
        v
    };
    let mut accounts = vec![];
    for a in db::accounts(c)?.into_iter().filter(|a| a.kind != "local" && ids.contains(&a.id)) {
        let mut row = serde_json::Map::new();
        for col in &cols {
            let v: rusqlite::types::Value = c.query_row(&format!("SELECT {col} FROM accounts WHERE id=?1"), [a.id], |r| r.get(0)).map_err(err)?;
            let v = match v {
                rusqlite::types::Value::Integer(n) => json!(n),
                rusqlite::types::Value::Text(t) if SEALED.contains(&col.as_str()) => json!(secrets::open(&t)),
                rusqlite::types::Value::Text(t) => json!(t),
                _ => continue,
            };
            // empty ones are left out: every byte is shown on the screen
            if v != json!("") {
                row.insert(col.clone(), v);
            }
        }
        let who: Vec<Value> = db::records(c, "identity")?
            .into_iter()
            .filter(|r| r.parent_id == a.id)
            .map(|r| {
                let mut d = r.data;
                // a signature with pictures is too long for this way
                if d["signature"].as_str().is_some_and(|s| s.len() > 1500) {
                    d["signature"] = json!("");
                }
                d
            })
            .collect();
        accounts.push(json!({"a": row, "i": who}));
    }
    if accounts.is_empty() {
        return Err("Choose at least one account.".into());
    }
    let some = |kind: &str| -> R<Vec<Value>> { Ok(db::records(c, kind)?.into_iter().map(|r| r.data).filter(|d| d.to_string().len() < 600).take(40).collect()) };
    Ok(json!({"v": 1, "accounts": accounts, "tag": some("tag")?, "search": some("search")?, "blocked": some("blocked")?, "sync": crate::setsync::for_move(c, ids)}))
}

/// Adds accounts that came from another device; one that is already here stays as it is.
/// Returns the added addresses and the ones that were there.
pub fn accounts_in(c: &Connection, v: &Value) -> R<(Vec<String>, Vec<String>)> {
    if v["v"] != 1 {
        return Err("This code was made by a newer Tamurt. Update Tamurt on this device first.".into());
    }
    let known: Vec<String> = {
        let mut st = c.prepare("SELECT name FROM pragma_table_info('accounts')").map_err(err)?;
        let v = st.query_map([], |r| r.get(0)).map_err(err)?.flatten().collect();
        v
    };
    let have = db::accounts(c)?;
    let tx = c.unchecked_transaction().map_err(err)?;
    let (mut added, mut there) = (vec![], vec![]);
    for x in v["accounts"].as_array().into_iter().flatten() {
        let row = x["a"].as_object().ok_or("This code is not complete.")?;
        let email = row.get("email").and_then(|e| e.as_str()).unwrap_or("").to_string();
        let kind = row.get("kind").and_then(|e| e.as_str()).unwrap_or("");
        if !matches!(kind, "imap" | "pop3") {
            continue;
        }
        if have.iter().any(|h| h.kind != "local" && h.email.eq_ignore_ascii_case(&email)) {
            there.push(email);
            continue;
        }
        let order: i64 = c.query_row("SELECT COALESCE(MAX(sort_order),0)+1 FROM accounts WHERE kind<>'local'", [], |r| r.get(0)).map_err(err)?;
        c.execute("INSERT INTO accounts(name,kind,sort_order,created) VALUES ('',?1,?2,?3)", params![kind, order, db::now_ms()]).map_err(err)?;
        let id = c.last_insert_rowid();
        for (k, val) in row.iter().filter(|(k, _)| known.contains(k) && k.as_str() != "id") {
            let val = match val {
                Value::Number(n) => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
                Value::String(s) if SEALED.contains(&k.as_str()) => rusqlite::types::Value::Text(secrets::seal(s)?),
                Value::String(s) => rusqlite::types::Value::Text(s.clone()),
                _ => continue,
            };
            c.execute(&format!("UPDATE accounts SET {k}=?2 WHERE id=?1"), params![id, val]).map_err(err)?;
        }
        for role in ["inbox", "drafts", "sent", "archive", "junk", "trash"] {
            db::ensure_role_folder(c, id, role)?;
        }
        if kind == "pop3" {
            db::ensure_role_folder(c, id, "templates")?;
        }
        for d in x["i"].as_array().into_iter().flatten() {
            db::save_record(c, &db::Record { id: 0, kind: "identity".into(), parent_id: id, data: d.clone() })?;
        }
        added.push(email);
    }
    for (kind, by) in [("tag", "key"), ("search", "text"), ("blocked", "address")] {
        let mine = db::records(c, kind)?;
        for d in v[kind].as_array().into_iter().flatten() {
            if !mine.iter().any(|m| m.data[by] == d[by]) {
                db::save_record(c, &db::Record { id: 0, kind: kind.into(), parent_id: 0, data: d.clone() })?;
            }
        }
    }
    crate::setsync::from_move(c, &v["sync"])?;
    tx.commit().map_err(err)?;
    Ok((added, there))
}

const PIECE: usize = 420;

/// The accounts as a row of short texts, one per QR picture: "TMRT1:id:n:of:data".
fn pieces(v: &Value) -> R<Vec<String>> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use std::io::Write;
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(v.to_string().as_bytes()).map_err(err)?;
    let text = URL_SAFE_NO_PAD.encode(z.finish().map_err(err)?);
    let id = format!("{:04x}", rand::random::<u16>());
    let parts: Vec<&str> = text.as_bytes().chunks(PIECE).map(|b| std::str::from_utf8(b).unwrap_or("")).collect();
    if parts.len() > 60 {
        return Err("That is too much for a code. Move fewer accounts at a time, or use a backup file.".into());
    }
    let n = parts.len();
    Ok(parts.into_iter().enumerate().map(|(i, p)| format!("TMRT1:{id}:{}:{n}:{p}", i + 1)).collect())
}

fn together(list: &[String]) -> R<Value> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let mut got: Vec<(String, usize, usize, String)> = vec![];
    for p in list {
        let f: Vec<&str> = p.splitn(5, ':').collect();
        if f.len() != 5 || f[0] != "TMRT1" {
            return Err("This is not a Tamurt code.".into());
        }
        got.push((f[1].into(), f[2].parse().unwrap_or(0), f[3].parse().unwrap_or(0), f[4].into()));
    }
    got.sort_by_key(|g| g.1);
    got.dedup_by_key(|g| g.1);
    let of = got.first().map(|g| g.2).unwrap_or(0);
    if of == 0 || got.len() != of || got.iter().enumerate().any(|(i, g)| g.1 != i + 1 || g.2 != of || g.0 != got[0].0) {
        return Err("The code was not read completely. Scan it again.".into());
    }
    let bytes = URL_SAFE_NO_PAD.decode(got.iter().map(|g| g.3.as_str()).collect::<String>()).map_err(|_| "The code was not read correctly. Scan it again.".to_string())?;
    let mut text = String::new();
    flate2::read::DeflateDecoder::new(&bytes[..]).take(4_000_000).read_to_string(&mut text).map_err(|_| "The code was not read correctly. Scan it again.".to_string())?;
    serde_json::from_str(&text).map_err(|_| "The code was not read correctly. Scan it again.".into())
}

// ---------------------------------------------------------------- for the interface

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultState {
    /// this system can keep the key safe
    can: bool,
    encrypted: bool,
    size: i64,
    /// databases kept from before a restore, or locked by another account: (name, bytes)
    kept: Vec<(String, i64)>,
    news: Option<News>,
}

fn kept(db: &Path) -> Vec<(String, i64)> {
    let Some(dir) = db.parent().and_then(|d| std::fs::read_dir(d).ok()) else { return vec![] };
    dir.flatten()
        .filter_map(|f| {
            let n = f.file_name().to_string_lossy().to_string();
            ((n.starts_with("tamurt-before-restore-") || n.starts_with("tamurt-locked-")) && n.ends_with(".sqlite")).then(|| (n, f.metadata().map(|m| m.len() as i64).unwrap_or(0)))
        })
        .collect()
}

#[tauri::command(async)]
pub fn vault_state(state: State<AppState>) -> VaultState {
    let db = &state.db_path;
    VaultState {
        can: cfg!(any(windows, target_os = "android")),
        encrypted: is_plain(db) == Some(false),
        size: std::fs::metadata(db).map(|m| m.len() as i64).unwrap_or(0),
        kept: kept(db),
        news: NEWS.lock().unwrap_or_else(|e| e.into_inner()).clone(),
    }
}

/// What the start had to say, once.
#[tauri::command]
pub fn vault_news() -> Option<News> {
    NEWS.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn free_space(near: &Path) -> Option<u64> {
    fs2::available_space(near.parent()?).ok()
}

fn enough_space(db: &Path, near: &Path) -> R<()> {
    let need = std::fs::metadata(db).map(|m| m.len()).unwrap_or(0) + 50_000_000;
    match free_space(near) {
        Some(have) if have < need => Err(format!("This needs about {} MB of free space, and there are {} MB. Free some space and try again.", need / 1_048_576, have / 1_048_576)),
        _ => Ok(()),
    }
}

/// Asks for the change; it is made while Tamurt starts again.
#[tauri::command(async)]
pub fn vault_set(state: State<AppState>, on: bool) -> R<()> {
    if on && !cfg!(any(windows, target_os = "android")) {
        return Err("This system has no safe place for the key yet.".into());
    }
    enough_space(&state.db_path, &state.db_path)?;
    plan(&state.db_path, if on { "encrypt" } else { "decrypt" })
}

/// The person changed their mind before the restart (a draft was still open).
#[tauri::command(async)]
pub fn vault_cancel(state: State<AppState>) {
    let _ = std::fs::remove_file(plan_file(&state.db_path));
    remove_db(&beside(&state.db_path, NEW));
}

#[tauri::command(async)]
pub fn vault_forget(state: State<AppState>, name: String) -> R<()> {
    // only the files this module kept
    if !kept(&state.db_path).iter().any(|(n, _)| *n == name) {
        return Err("This copy is not there any more.".into());
    }
    remove_db(&beside(&state.db_path, &name));
    Ok(())
}

#[tauri::command]
pub fn restart_app(app: AppHandle) -> R<()> {
    #[cfg(target_os = "android")]
    {
        let _ = app;
        crate::android::restart()
    }
    #[cfg(not(target_os = "android"))]
    app.restart()
}

/// Makes a backup and puts it where it was asked to go (on a phone: Downloads). Empty: cancelled.
#[tauri::command]
pub async fn backup_make(app: AppHandle, state: State<'_, AppState>, password: String, whole: bool) -> R<Option<(String, BackupInfo, i64)>> {
    let db = state.db_path.clone();
    crate::send::blocking(move || {
        let name = format!("Tamurt backup {}.tamurt", chrono::Local::now().format("%Y-%m-%d"));
        #[cfg(desktop)]
        let dest = {
            use tauri_plugin_dialog::DialogExt;
            let start = crate::commands::downloads_dir();
            let suggested = crate::saves::free_path(&start, &name).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(name);
            let Some(p) = app.dialog().file().set_title("Save the backup").set_directory(start).set_file_name(suggested).add_filter("Tamurt backup", &["tamurt"]).blocking_save_file() else { return Ok(None) };
            p.into_path().map_err(err)?
        };
        #[cfg(not(desktop))]
        let dest = {
            let _ = &app;
            let dir = std::env::temp_dir().join("backup");
            std::fs::create_dir_all(&dir).map_err(err)?;
            dir.join(&name)
        };
        if whole {
            enough_space(&db, &dest)?;
        }
        // written beside its place first: a backup that fails never replaces a good one
        let part = dest.with_extension("part");
        let done = db::open(&db).and_then(|c| make_backup(&c, &part, &password, whole));
        let info = match done {
            Ok(i) => i,
            Err(e) => {
                remove_db(&part);
                return Err(format!("The backup was not made: {e}"));
            }
        };
        std::fs::rename(&part, &dest).map_err(err)?;
        let size = std::fs::metadata(&dest).map(|m| m.len() as i64).unwrap_or(0);
        #[cfg(target_os = "android")]
        let place = {
            let r = crate::android::save_to_downloads(&dest, &name, "application/octet-stream", false);
            let _ = std::fs::remove_file(&dest);
            r?
        };
        #[cfg(not(target_os = "android"))]
        let place = dest.display().to_string();
        Ok(Some((place, info, size)))
    })
    .await
}

/// Lets the person choose a backup file. Empty: cancelled.
#[tauri::command]
pub async fn backup_pick(app: AppHandle) -> R<Option<String>> {
    crate::send::blocking(move || {
        #[cfg(desktop)]
        {
            use tauri_plugin_dialog::DialogExt;
            let p = app.dialog().file().set_title("Choose a Tamurt backup").set_directory(crate::commands::downloads_dir()).add_filter("Tamurt backup", &["tamurt"]).add_filter("All files", &["*"]).blocking_pick_file();
            p.map(|p| p.into_path().map(|p| p.display().to_string()).map_err(err)).transpose()
        }
        #[cfg(target_os = "android")]
        {
            let _ = app;
            crate::android::pick_file()
        }
        #[cfg(not(any(desktop, target_os = "android")))]
        {
            let _ = app;
            Ok(None)
        }
    })
    .await
}

#[tauri::command(async)]
pub fn backup_read(path: String, password: String) -> R<BackupInfo> {
    read_backup(Path::new(&path), &password)
}

/// Everything is ready for the restart that puts the backup in place.
#[tauri::command(async)]
pub fn backup_restore(state: State<AppState>, path: String, password: String) -> R<BackupInfo> {
    enough_space(Path::new(&path), &state.db_path)?;
    let done = plan_restore(&state.db_path, Path::new(&path), &password);
    if done.is_err() {
        remove_db(&beside(&state.db_path, NEW));
    }
    done
}

#[tauri::command(async)]
pub fn move_code(state: State<AppState>, ids: Vec<i64>) -> R<Vec<String>> {
    pieces(&accounts_out(&db::open(&state.db_path)?, &ids)?)
}

#[tauri::command(async)]
pub fn move_read(state: State<AppState>, pieces: Vec<String>) -> R<(Vec<String>, Vec<String>)> {
    let done = accounts_in(&db::open(&state.db_path)?, &together(&pieces)?)?;
    crate::net::wake_all();
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::NewMessage;

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("tamurt-vault-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn filled(path: &Path) -> Connection {
        let c = db::open(path).unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,email,kind,password,oauth_refresh,sort_order) VALUES (1,'Home','me@example.com','imap','hunter2','tok-123',1)", []).unwrap();
        c.execute("INSERT INTO accounts(id,name,email,kind) VALUES (2,'Local','','local')", []).unwrap();
        for (id, acc, name) in [(1, 1, "INBOX"), (2, 2, "Kept")] {
            c.execute("INSERT INTO folders(id,account_id,name,role,remote_path,uid_validity,uid_next,complete) VALUES (?1,?2,?3,?4,?5,7,99,1)", params![id, acc, name, if acc == 1 { "inbox" } else { "" }, if acc == 1 { name } else { "" }]).unwrap();
        }
        for i in 0..300 {
            let f = if i % 10 == 0 { 2 } else { 1 };
            db::insert_message(&c, &NewMessage { folder_id: f, account_id: f, from_addr: "sara@x.org".into(), subject: format!("Mail {i}"), body_text: format!("secretword number{i} für Zoë"), remote_uid: if f == 1 { i + 1 } else { 0 }, attachments: vec![(format!("f{i}.txt"), "text/plain".into(), vec![i as u8; 3000])], date: i * 1000, ..Default::default() }).unwrap();
        }
        db::save_record(&c, &db::Record { id: 0, kind: "contact".into(), parent_id: 0, data: json!({"email": "zoe@x.org"}) }).unwrap();
        db::save_record(&c, &db::Record { id: 0, kind: "identity".into(), parent_id: 1, data: json!({"email": "me@example.com", "signature": "Me", "isDefault": true}) }).unwrap();
        db::save_record(&c, &db::Record { id: 0, kind: "tag".into(), parent_id: 0, data: json!({"key": "$t", "name": "Todo"}) }).unwrap();
        crate::search::catch_up(&c, std::time::Duration::from_secs(9)).unwrap();
        c
    }

    fn found(c: &Connection, q: &str) -> usize {
        crate::search::run(c, &crate::search::SearchQuery { text: q.into(), ..Default::default() }).unwrap().len()
    }

    fn holds(dir: &Path, word: &str) -> bool {
        std::fs::read_dir(dir).unwrap().flatten().any(|f| std::fs::read(f.path()).unwrap().windows(word.len()).any(|w| w == word.as_bytes()))
    }

    #[test]
    fn encrypting_and_back_keeps_everything() {
        let d = dir();
        let p = d.join("tamurt.sqlite");
        drop(filled(&p));
        assert!(holds(&d, "secretword"));
        plan(&p, "encrypt").unwrap();
        prepare(&p);
        assert_eq!(is_plain(&p), Some(false));
        assert!(!holds(&d, "secretword") && !holds(&d, "SQLite format 3"), "no readable copy is left behind");
        let c = db::open(&p).unwrap();
        assert_eq!(found(&c, "number77"), 1, "search still works");
        assert_eq!(c.query_row("SELECT COUNT(*) FROM attachments", [], |r| r.get::<_, i64>(0)).unwrap(), 300);
        db::insert_message(&c, &NewMessage { folder_id: 1, account_id: 1, subject: "After".into(), body_text: "newword".into(), ..Default::default() }).unwrap();
        crate::search::catch_up(&c, std::time::Duration::from_secs(9)).unwrap();
        assert_eq!(found(&c, "newword"), 1);
        assert!(!holds(&d, "newword"), "nor in the files beside it");
        // a second connection, like the mail engine's
        assert_eq!(found(&db::open(&p).unwrap(), "newword"), 1);
        drop(c);
        plan(&p, "decrypt").unwrap();
        prepare(&p);
        assert_eq!(is_plain(&p), Some(true));
        assert_eq!(found(&db::open(&p).unwrap(), "secretword"), 300);
        std::fs::remove_dir_all(d).unwrap();
    }

    /// `cargo test --release vault::tests::speed -- --ignored --nocapture`: 50,000 emails, plain and encrypted.
    #[test]
    #[ignore]
    fn speed() {
        let d = dir();
        let p = d.join("tamurt.sqlite");
        let c = filled(&p);
        c.execute_batch("BEGIN").unwrap();
        for i in 0..50_000 {
            c.execute("INSERT INTO messages(folder_id,account_id,message_id,subject,from_name,date,body_text,body_html) VALUES (1,1,?1,?2,'Sara',?3,?4,?4)", params![format!("s{i}"), format!("report {i}"), i, "winter meeting rent travel invoice coffee thesis garden ".repeat(12)]).unwrap();
        }
        c.execute_batch("COMMIT").unwrap();
        while !crate::search::catch_up(&c, std::time::Duration::from_secs(60)).unwrap() {}
        let time = |c: &Connection, what: &str| {
            for q in ["report 4911", "meeting", "re", "winter coffee -thesis", "from:sara garden"] {
                let t = std::time::Instant::now();
                let n = found(c, q);
                println!("{what} {q:?}: {n} in {:?}", t.elapsed());
            }
        };
        time(&c, "plain");
        drop(c);
        plan(&p, "encrypt").unwrap();
        let t = std::time::Instant::now();
        prepare(&p);
        println!("encrypting {} MB: {:?}", std::fs::metadata(&p).unwrap().len() >> 20, t.elapsed());
        assert_eq!(is_plain(&p), Some(false));
        for _ in 0..2 {
            time(&db::open(&p).unwrap(), "encrypted");
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_change_that_fails_leaves_the_mail_alone() {
        let d = dir();
        let p = d.join("tamurt.sqlite");
        let other = filled(&p);
        // something else has it open and is writing
        other.execute_batch("BEGIN IMMEDIATE; UPDATE messages SET starred=1 WHERE id=1;").unwrap();
        plan(&p, "encrypt").unwrap();
        prepare(&p);
        assert_eq!(is_plain(&p), Some(true));
        other.execute_batch("COMMIT").unwrap();
        drop(other);
        assert_eq!(found(&db::open(&p).unwrap(), "secretword"), 300);
        assert!(!plan_file(&p).exists(), "it is not tried again and again");
        // the power went off between the two renames
        std::fs::rename(&p, d.join(OLD)).unwrap();
        prepare(&p);
        assert_eq!(found(&db::open(&p).unwrap(), "secretword"), 300);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_lost_key_never_deletes_the_mail() {
        let d = dir();
        let p = d.join("tamurt.sqlite");
        drop(filled(&p));
        plan(&p, "encrypt").unwrap();
        prepare(&p);
        std::fs::write(key_file(&p), "dpapi:AAAA").unwrap();
        KEYS.lock().unwrap().as_mut().unwrap().remove(&p);
        prepare(&p);
        assert!(!p.exists());
        assert_eq!(kept(&p).len(), 1);
        db::migrate(&db::open(&p).unwrap()).unwrap();
        // a new key doesn't overwrite the one that may fit the kept file
        plan(&p, "encrypt").unwrap();
        prepare(&p);
        assert_eq!(is_plain(&p), Some(false));
        assert_eq!(std::fs::read_dir(&d).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().ends_with(".key")).count(), 2);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_backup_restores_on_a_clean_computer_with_no_mail_lost() {
        let (a, b) = (dir(), dir());
        let (from, to, file) = (a.join("tamurt.sqlite"), b.join("tamurt.sqlite"), a.join("x.tamurt"));
        let c = filled(&from);
        let info = make_backup(&c, &file, "correct horse", true).unwrap();
        assert_eq!((info.emails, info.contacts, info.accounts.clone()), (300, 1, vec!["me@example.com".to_string()]));
        let bytes = std::fs::read(&file).unwrap();
        for w in ["secretword", "hunter2", "me@example.com"] {
            assert!(!bytes.windows(w.len()).any(|x| x == w.as_bytes()), "{w} can't be read in the file");
        }
        assert!(make_backup(&c, &a.join("y"), "short", true).is_err());
        assert!(read_backup(&file, "wrong password").unwrap_err().contains("password"));
        // the clean computer: Tamurt was just opened there
        db::migrate(&db::open(&to).unwrap()).unwrap();
        assert!(plan_restore(&to, &file, "wrong password").is_err());
        plan_restore(&to, &file, "correct horse").unwrap();
        prepare(&to);
        let r = db::open(&to).unwrap();
        for t in tables(&c).unwrap() {
            let n = |c: &Connection| c.query_row(&format!("SELECT COUNT(*) FROM \"{t}\""), [], |r| r.get::<_, i64>(0)).unwrap();
            assert_eq!(n(&c), n(&r), "{t}");
        }
        let sum = |c: &Connection| c.query_row("SELECT group_concat(id||subject||body_text||is_read, '|') || (SELECT group_concat(hex(data)) FROM attachments) FROM messages", [], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!(sum(&c), sum(&r), "every email and file is the same");
        assert_eq!(db::account(&r, 1).unwrap().password, "hunter2");
        assert_eq!(found(&r, "number42"), 1);
        assert_eq!(kept(&to).len(), 1, "what was there before is kept");
        assert_eq!(std::fs::read(&file).unwrap(), bytes, "the backup itself is only read");
        for d in [a, b] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn a_small_backup_has_what_the_servers_dont() {
        let (a, b) = (dir(), dir());
        let (from, to, file) = (a.join("tamurt.sqlite"), b.join("tamurt.sqlite"), a.join("s.tamurt"));
        let c = filled(&from);
        let info = make_backup(&c, &file, "correct horse", false).unwrap();
        assert_eq!((info.emails, info.whole), (30, false));
        db::migrate(&db::open(&to).unwrap()).unwrap();
        // restored into an encrypted Tamurt: stays encrypted
        plan(&to, "encrypt").unwrap();
        prepare(&to);
        plan_restore(&to, &file, "correct horse").unwrap();
        prepare(&to);
        assert_eq!(is_plain(&to), Some(false));
        let r = db::open(&to).unwrap();
        assert_eq!(r.query_row("SELECT uid_next+complete+uid_validity FROM folders WHERE id=1", [], |r| r.get::<_, i64>(0)).unwrap(), 0, "the server's mail is listed again from the start");
        crate::search::catch_up(&r, std::time::Duration::from_secs(9)).unwrap();
        assert_eq!(found(&r, "secretword"), 30);
        for d in [a, b] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn a_damaged_or_foreign_file_is_refused() {
        let d = dir();
        let p = d.join("tamurt.sqlite");
        let c = filled(&p);
        let file = d.join("b.tamurt");
        make_backup(&c, &file, "correct horse", true).unwrap();
        let mut bytes = std::fs::read(&file).unwrap();
        let n = bytes.len();
        bytes[n / 2] ^= 0xff;
        std::fs::write(d.join("bad.tamurt"), &bytes).unwrap();
        assert!(plan_restore(&p, &d.join("bad.tamurt"), "correct horse").is_err());
        std::fs::write(d.join("no.tamurt"), "hello").unwrap();
        std::fs::write(d.join("long.tamurt"), vec![5u8; 9000]).unwrap();
        for f in ["no.tamurt", "long.tamurt", "tamurt.sqlite", "missing.tamurt"] {
            assert!(read_backup(&d.join(f), "correct horse").is_err(), "{f}");
        }
        assert!(!plan_file(&p).exists());
        assert!(newer("99.0.0") && !newer(VERSION) && !newer("1.0"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn accounts_move_with_their_sign_in() {
        let (a, b) = (dir(), dir());
        let c = filled(&a.join("tamurt.sqlite"));
        let mut codes = pieces(&accounts_out(&c, &[1]).unwrap()).unwrap();
        assert!(codes.iter().all(|x| x.len() < PIECE + 30));
        println!("{} pictures", codes.len());
        // read in any order, some twice
        codes.reverse();
        codes.push(codes[0].clone());
        let t = db::open(&b.join("tamurt.sqlite")).unwrap();
        db::migrate(&t).unwrap();
        assert_eq!(accounts_in(&t, &together(&codes).unwrap()).unwrap(), (vec!["me@example.com".to_string()], vec![]));
        let acc = db::accounts(&t).unwrap().into_iter().find(|x| x.email == "me@example.com").unwrap();
        assert_eq!(acc.password, "hunter2");
        assert_eq!(secrets::open(&t.query_row("SELECT oauth_refresh FROM accounts WHERE id=?1", [acc.id], |r| r.get::<_, String>(0)).unwrap()), "tok-123");
        assert_eq!(db::records(&t, "identity").unwrap()[0].parent_id, acc.id);
        assert_eq!(accounts_in(&t, &together(&codes).unwrap()).unwrap().1.len(), 1, "a second scan adds nothing");
        assert_eq!(db::records(&t, "tag").unwrap().iter().filter(|r| r.data["key"] == "$t").count(), 1);
        assert!(accounts_out(&c, &[2]).is_err());
        let two = pieces(&json!({"v": 1, "x": (0..900).map(|i| (i * 7919 % 1000).to_string()).collect::<Vec<_>>()})).unwrap();
        assert!(two.len() > 1 && together(&two[1..]).is_err() && together(&["hello".into()]).is_err());
        drop((c, t));
        for d in [a, b] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }
}
