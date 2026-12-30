//! Tauri commands called by the Tamurt interface: mail actions.

use crate::db::{self, err, Account, FullMessage, MsgHeader, Record, R};
use crate::{junk, net};
use base64::Engine;
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::State;

pub struct AppState {
    pub db: Mutex<Connection>,
    pub db_path: PathBuf,
    pub screenshot: Option<PathBuf>,
    pub open_on_start: Option<String>,
    pub ready: Mutex<bool>,
}

pub fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

#[macro_export]
macro_rules! conn {
    ($s:expr) => {
        $s.db.lock().map_err(|_| "database is busy".to_string())?
    };
}

pub fn id_list(ids: &[i64]) -> String {
    let v: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
    if v.is_empty() { "0".into() } else { v.join(",") }
}

pub fn downloads_dir() -> PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(|h| PathBuf::from(h).join("Downloads"))
        .unwrap_or_else(|_| std::env::temp_dir())
}

// ---------------------------------------------------------------- bootstrap

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Boot {
    accounts: Vec<Account>,
    folders: Vec<db::Folder>,
    tags: Vec<Record>,
    identities: Vec<Record>,
    settings: serde_json::Map<String, Value>,
    screenshot: bool,
    open_on_start: Option<String>,
    version: String,
    data_dir: String,
    oauth_built_in: serde_json::Value,
    /// built for the Microsoft Store (TAMURT_STORE set at build time): the Store updates it
    store: bool,
    /// whether this computer or phone writes the time as 14:30; None: as the language does
    clock24: Option<bool>,
    /// Android: what keeps notifications from coming on time
    phone: Value,
}

/// How Windows is set to write the time ("HH:mm" or "h:mm tt").
fn clock24() -> Option<bool> {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SSHORTTIME};
        let mut buf = [0u16; 80];
        // no name: the settings of the person who is signed in
        let n = unsafe { GetLocaleInfoEx(windows::core::PCWSTR::null(), LOCALE_SSHORTTIME, Some(&mut buf)) };
        return (n > 1).then(|| buf[..n as usize - 1].contains(&(b'H' as u16)));
    }
    #[cfg(target_os = "android")]
    return crate::android::phone().and_then(|p| p["clock24"].as_bool());
    #[cfg(not(any(windows, target_os = "android")))]
    None
}

/// Android: {"free": may always run in the background, "xiaomi": a phone that needs one switch more}.
#[tauri::command]
pub fn phone_state() -> Value {
    #[cfg(target_os = "android")]
    return crate::android::phone().unwrap_or(Value::Null);
    #[cfg(not(target_os = "android"))]
    Value::Null
}

#[tauri::command]
pub fn bootstrap(state: State<AppState>) -> R<Boot> {
    let c = conn!(state);
    let mut settings = serde_json::Map::new();
    {
        let mut st = c.prepare("SELECT key,value FROM settings").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
        for r in rows.flatten() {
            if (r.0.starts_with("oauth.") && r.0.ends_with("Secret")) || r.0 == "sync.own" || r.0 == "sync.join" {
                continue;
            }
            settings.insert(r.0, serde_json::from_str(&r.1).unwrap_or(Value::Null));
        }
    }
    Ok(Boot {
        accounts: db::accounts(&c)?,
        folders: db::folders(&c)?,
        tags: db::records(&c, "tag")?,
        identities: db::records(&c, "identity")?,
        settings,
        screenshot: state.screenshot.is_some(),
        open_on_start: state.open_on_start.clone(),
        version: env!("CARGO_PKG_VERSION").into(),
        data_dir: state.db_path.parent().map(shown_folder).unwrap_or_default(),
        oauth_built_in: serde_json::json!({
            "google": net::built_in_keys("google").is_some(),
            "microsoft": net::built_in_keys("microsoft").is_some(),
        }),
        store: crate::STORE_BUILD,
        clock24: clock24(),
        phone: phone_state(),
    })
}

#[tauri::command]
pub fn list_folders(state: State<AppState>) -> R<Vec<db::Folder>> {
    db::folders(&*conn!(state))
}

#[tauri::command]
pub fn list_accounts(state: State<AppState>) -> R<Vec<Account>> {
    db::accounts(&*conn!(state))
}

#[tauri::command]
pub fn list_messages(state: State<AppState>, folder_ids: Vec<i64>) -> R<Vec<MsgHeader>> {
    let c = conn!(state);
    // snoozed mail stays out of its folder until it comes back; it then sorts as if it arrived then
    db::headers_where(&c, &format!("folder_id IN ({}) AND snooze_until=0 ORDER BY max(date, resurfaced) DESC", id_list(&folder_ids)), &[])
}

/// A folder's emails plus, like Gmail's conversations, your own sent replies that belong
/// to the same conversations (they stay in Sent; the list only shows them in the thread).
#[tauri::command]
pub fn list_conversations(state: State<AppState>, folder_ids: Vec<i64>) -> R<Vec<MsgHeader>> {
    conversations(&*conn!(state), &folder_ids)
}

pub fn conversations(c: &Connection, folder_ids: &[i64]) -> R<Vec<MsgHeader>> {
    let ids = id_list(folder_ids);
    let mut out = db::headers_where(c, &format!("folder_id IN ({ids}) AND snooze_until=0 ORDER BY max(date, resurfaced) DESC"), &[])?;
    // your sent replies and archived emails of the same conversations (Gmail keeps copies of
    // both in All Mail too: each email is shown once)
    let others = format!(
        "SELECT id FROM folders WHERE role IN ('sent','archive') AND id NOT IN ({ids})
           AND account_id IN (SELECT account_id FROM folders WHERE id IN ({ids}))"
    );
    let extra = db::headers_where(
        c,
        &format!(
            "folder_id IN ({others})
             AND thread_id IN (SELECT thread_id FROM messages WHERE folder_id IN ({ids}) AND snooze_until=0)
             AND message_id NOT IN (SELECT message_id FROM messages WHERE folder_id IN ({ids}))
             AND id IN (SELECT MIN(id) FROM messages WHERE folder_id IN ({others}) GROUP BY message_id)"
        ),
        &[],
    )?;
    out.extend(extra);
    Ok(out)
}

/// Opens a message. If only its headers are stored so far, the full message
/// is downloaded first (the background download had not reached it yet).
fn told(app: &tauri::AppHandle, id: i64, done: i64, all: i64) {
    use tauri::Emitter;
    let _ = app.emit("mail-download", serde_json::json!({ "id": id, "done": done, "all": all }));
}

/// What Tamurt has of an email right now: at least who, when and about what, while its text
/// and files are still being downloaded.
#[tauri::command(async)]
pub fn peek_message(state: State<AppState>, id: i64) -> R<FullMessage> {
    db::full_message(&db::open(&state.db_path)?, id)
}

/// Emails with files that haven't been downloaded yet, newest first: their files can't be listed.
#[tauri::command(async)]
pub fn files_not_here(state: State<AppState>) -> R<Vec<(i64, i64, i64)>> {
    let c = db::open(&state.db_path)?;
    let mut st = c
        .prepare("SELECT m.id, m.account_id, m.size FROM messages m JOIN folders f ON f.id=m.folder_id JOIN accounts a ON a.id=m.account_id
             WHERE m.body_state=0 AND m.has_attachments<>0 AND m.remote_uid>0 AND a.kind='imap' AND f.role NOT IN ('trash','junk','outbox') ORDER BY m.date DESC")
        .map_err(err)?;
    let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?.flatten().collect();
    Ok(v)
}

/// Downloads a few emails (the Files page asks for the rest a few at a time).
#[tauri::command]
pub async fn download_emails(state: State<'_, AppState>, ids: Vec<i64>) -> R<()> {
    let path = state.db_path.clone();
    crate::send::blocking(move || net::download_bodies(&db::open(&path)?, &ids)).await
}

#[tauri::command]
pub async fn get_message(app: tauri::AppHandle, state: State<'_, AppState>, id: i64) -> R<FullMessage> {
    let path = state.db_path.clone();
    crate::send::blocking(move || {
        let c = db::open(&path)?;
        let (body_state, acc_id): (i64, i64) =
            c.query_row("SELECT body_state, account_id FROM messages WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        if body_state == 0 {
            if let Ok(acc) = db::account(&c, acc_id) {
                if acc.kind == "imap" {
                    if let Err(e) = net::fetch_body_now(&c, &acc, id, std::rc::Rc::new(move |done, all| told(&app, id, done, all))) {
                        let mut m = db::full_message(&c, id)?;
                        if m.body_html.is_empty() && m.body_text.is_empty() {
                            m.body_text = format!("This message hasn't been downloaded yet, and Tamurt couldn't reach the mail server just now.\n\n{e}");
                        }
                        return Ok(m);
                    }
                }
            }
        }
        db::full_message(&c, id)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentData {
    filename: String,
    mime: String,
    data_b64: String,
}

#[tauri::command]
pub fn get_attachment(state: State<AppState>, id: i64) -> R<AttachmentData> {
    let c = conn!(state);
    c.query_row("SELECT filename,mime,data FROM attachments WHERE id=?1", [id], |r| {
        let data: Vec<u8> = r.get(2)?;
        Ok(AttachmentData { filename: r.get(0)?, mime: r.get(1)?, data_b64: b64().encode(data) })
    })
    .map_err(err)
}

/// Writes an attachment into the person's Downloads folder (and optionally opens it).
#[tauri::command]
pub async fn save_attachment(state: State<'_, AppState>, id: i64, open: bool) -> R<String> {
    let path = state.db_path.clone();
    crate::send::blocking(move || {
        let (name, mime, data): (String, String, Vec<u8>) = db::open(&path)?
            .query_row("SELECT filename, mime, data FROM attachments WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(err)?;
        crate::saves::save(&name, &mime, &data, true, open)
    })
    .await
}

#[tauri::command]
pub fn get_raw(state: State<AppState>, id: i64) -> R<String> {
    Ok(String::from_utf8_lossy(&raw_of(&*conn!(state), id)?).to_string())
}

/// An email as it came, or, when only its parts are kept (a draft, an old import), put together again.
pub(crate) fn raw_of(c: &Connection, id: i64) -> R<Vec<u8>> {
    let raw: Option<Vec<u8>> = c.query_row("SELECT raw FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
    if let Some(r) = raw {
        return Ok(r);
    }
    if let Ok(m) = crate::send::outgoing_from_db(c, id).and_then(|o| crate::send::build_lettre(&o)) {
        return Ok(m.formatted());
    }
    // without a usable address no mail program would build it: the words still count
    let line = |s: String| s.replace(['\r', '\n'], " ");
    c.query_row("SELECT from_addr, to_addrs, subject, date, message_id, body_text FROM messages WHERE id=?1", [id], |r| {
        let date = chrono::DateTime::from_timestamp_millis(r.get(3)?).unwrap_or_default().to_rfc2822();
        Ok(format!(
            "From: {}\r\nTo: {}\r\nSubject: {}\r\nDate: {date}\r\nMessage-ID: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{}",
            line(r.get(0)?), line(r.get(1)?), line(r.get(2)?), line(r.get(4)?), r.get::<_, String>(5)?
        )
        .into_bytes())
    })
    .map_err(err)
}

// ---------------------------------------------------------------- flags, tags, moves

pub(crate) fn remote_items(c: &Connection, ids: &[i64]) -> Vec<(i64, String, i64)> {
    let mut out = vec![];
    for id in ids {
        if let Ok(r) = c.query_row(
            // a negative number means "not known yet" (just moved): the server job finds it by its Message-ID
            "SELECT m.account_id, f.remote_path, CASE WHEN m.remote_uid>0 THEN m.remote_uid ELSE -m.id END FROM messages m JOIN folders f ON f.id=m.folder_id JOIN accounts a ON a.id=m.account_id \
             WHERE m.id=?1 AND a.kind='imap' AND (m.remote_uid>0 OR m.message_id<>'')",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ) {
            out.push(r);
        }
    }
    out
}

/// Where an email is now, by its Message-ID: (folder, id). Copies in the Trash or Junk come last.
#[tauri::command]
pub fn find_message(state: State<AppState>, message_id: String) -> R<Option<(i64, i64)>> {
    let c = conn!(state);
    where_is(&c, &message_id)
}

pub fn where_is(c: &Connection, message_id: &str) -> R<Option<(i64, i64)>> {
    use rusqlite::OptionalExtension;
    c.query_row(
        "SELECT m.folder_id, m.id FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.message_id=?1
         ORDER BY CASE f.role WHEN 'inbox' THEN 0 WHEN 'trash' THEN 3 WHEN 'junk' THEN 3 ELSE 1 END, m.id LIMIT 1",
        [message_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(err)
}

/// Marks messages unread on their mail servers (used when snoozed mail comes back).
pub fn push_unread(c: &Connection, ids: &[i64]) {
    let items = remote_items(c, ids);
    if let Some(p) = c.path().filter(|p| !p.is_empty()) {
        push_items(std::path::PathBuf::from(p), items, "unread");
    }
}

fn push_remote(state: &AppState, items: Vec<(i64, String, i64)>, op: &'static str) {
    push_items(state.db_path.clone(), items, op);
}

/// Changes for the mail servers run one after another, in the order they were made:
/// opening an email, then starring it, then marking it unread must reach the server
/// in that order (separate connections in parallel could finish in any order).
pub(crate) fn server_queue(job: Box<dyn FnOnce() + Send>) {
    use std::sync::mpsc::{channel, Sender};
    static QUEUE: std::sync::OnceLock<std::sync::Mutex<Sender<Box<dyn FnOnce() + Send>>>> = std::sync::OnceLock::new();
    let q = QUEUE.get_or_init(|| {
        let (tx, rx) = channel::<Box<dyn FnOnce() + Send>>();
        std::thread::spawn(move || {
            for job in rx {
                // one failing change never stops the ones after it
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
        });
        std::sync::Mutex::new(tx)
    });
    if let Ok(tx) = q.lock() {
        let _ = tx.send(job);
    }
}

/// Waits until every change sent to the servers so far has been made (tests). Tests run
/// side by side and share the one queue, so on a slow machine this can take a while; a
/// test that checks the server too early would fail for the wrong reason.
#[cfg(test)]
pub fn server_queue_flush() {
    assert!(server_queue_wait(std::time::Duration::from_secs(300)), "the server changes queued by the tests didn't finish within 5 minutes");
}

/// Waits until every change queued so far has reached the servers; false when it took too long.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn server_queue_wait(longest: std::time::Duration) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    server_queue(Box::new(move || {
        let _ = tx.send(());
    }));
    rx.recv_timeout(longest).is_ok()
}

pub(crate) fn push_items(path: std::path::PathBuf, items: Vec<(i64, String, i64)>, op: &'static str) {
    if items.is_empty() {
        return;
    }
    server_queue(Box::new(move || {
        let Ok(c) = db::open(&path) else { return };
        let mut by_acc: std::collections::BTreeMap<i64, Vec<(String, i64)>> = Default::default();
        for (a, p, u) in items {
            by_acc.entry(a).or_default().push((p, u));
        }
        for (a, list) in by_acc {
            if let Ok(acc) = db::account(&c, a) {
                if let Err(e) = net::imap_push(&c, &acc, &list, op) {
                    eprintln!("{op} on server: {e}");
                }
            }
        }
    }));
}

/// Moves messages on the server to the folder `dest` (best effort, in the background).
/// Only messages of the folder's own account move; others stay as they are on their server.
fn push_move(state: &AppState, items: Vec<(i64, String, i64)>, dest: i64) {
    push_move_at(state.db_path.clone(), items, dest);
}

fn push_move_at(path: std::path::PathBuf, items: Vec<(i64, String, i64)>, dest: i64) {
    if items.is_empty() {
        return;
    }
    server_queue(Box::new(move || {
        let Ok(c) = db::open(&path) else { return };
        let Ok((dest_acc, dest_path)) =
            c.query_row("SELECT account_id, remote_path FROM folders WHERE id=?1", [dest], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        else {
            return;
        };
        if dest_path.is_empty() {
            return;
        }
        let list: Vec<(String, i64)> = items.into_iter().filter(|(a, _, _)| *a == dest_acc).map(|(_, p, u)| (p, u)).collect();
        if let Ok(acc) = db::account(&c, dest_acc) {
            if let Err(e) = net::imap_move(&c, &acc, &list, &dest_path) {
                eprintln!("move on server: {e}");
            }
        }
    }));
}

fn db_file(c: &Connection) -> Option<std::path::PathBuf> {
    c.path().filter(|p| !p.is_empty()).map(std::path::PathBuf::from)
}

thread_local! {
    /// While filters run over a whole folder, server moves are collected and sent together.
    static MOVE_BATCH: std::cell::RefCell<Option<std::collections::BTreeMap<i64, Vec<(i64, String, i64)>>>> = const { std::cell::RefCell::new(None) };
}

/// Moves emails here and on their server (filters and the junk filter use this).
pub(crate) fn move_everywhere(c: &Connection, ids: &[i64], dest: i64) -> R<()> {
    let remote = remote_items(c, ids);
    for id in ids {
        local_move(c, *id, dest)?;
    }
    let batched = MOVE_BATCH.with(|b| {
        if let Some(map) = b.borrow_mut().as_mut() {
            map.entry(dest).or_default().extend(remote.iter().cloned());
            true
        } else {
            false
        }
    });
    if !batched {
        if let Some(p) = db_file(c) {
            push_move_at(p, remote, dest);
        }
    }
    Ok(())
}

/// Runs `f` with server moves collected, then sends one move per destination folder.
pub(crate) fn batch_moves<T>(c: &Connection, f: impl FnOnce() -> R<T>) -> R<T> {
    MOVE_BATCH.with(|b| *b.borrow_mut() = Some(Default::default()));
    let r = f();
    let collected = MOVE_BATCH.with(|b| b.borrow_mut().take()).unwrap_or_default();
    if let Some(p) = db_file(c) {
        for (dest, items) in collected {
            push_move_at(p.clone(), items, dest);
        }
    }
    r
}

/// Copies an email here and on its server.
pub(crate) fn copy_everywhere(c: &Connection, id: i64, dest: i64) -> R<i64> {
    let remote = remote_items(c, &[id]);
    let n = copy_message_to(c, id, dest)?;
    if let Some(p) = db_file(c) {
        push_copy_at(p, remote, dest, vec![n]);
    }
    Ok(n)
}

/// Sends a flag change (read, unread, star, unstar) to the server.
pub(crate) fn flag_everywhere(c: &Connection, ids: &[i64], op: &'static str) {
    if let Some(p) = db_file(c) {
        push_items(p, remote_items(c, ids), op);
    }
}

/// Where Tamurt's data really is. Windows keeps the files of an app from the Store in a folder of
/// the package's own while the app itself sees the usual one.
fn shown_folder(dir: &std::path::Path) -> String {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        // SAFETY: the buffer and its length are ours and stay alive for the call
        let r = unsafe { GetCurrentPackageFamilyName(&mut len, Some(windows::core::PWSTR(buf.as_mut_ptr()))) };
        if let (true, Some(local), Some(name)) = (r.0 == 0 && len > 1, std::env::var_os("LOCALAPPDATA"), dir.file_name()) {
            let own = std::path::Path::new(&local).join("Packages").join(String::from_utf16_lossy(&buf[..len as usize - 1])).join("LocalCache").join("Roaming").join(name);
            if own.is_dir() {
                return own.display().to_string();
            }
        }
    }
    dir.display().to_string()
}

/// Moves one message to a local folder and keeps its id, so Undo still finds it. When that
/// folder already has a copy (Gmail's All Mail holds every message), the moved row takes the
/// copy's place: its number on the server, and the tags, pin and note either of them had.
pub(crate) fn local_move(c: &Connection, id: i64, folder: i64) -> R<()> {
    let from: i64 = c.query_row("SELECT folder_id FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
    if from == folder {
        return Ok(());
    }
    type Twin = (i64, i64, String, i64, i64);
    let twin: Option<Twin> = c
        .query_row(
            "SELECT t.id, t.remote_uid, t.tags, t.pinned, t.muted FROM messages m JOIN messages t ON t.message_id=m.message_id AND t.account_id=m.account_id AND t.id<>m.id \
             WHERE m.id=?1 AND m.message_id<>'' AND t.folder_id=?2 LIMIT 1",
            params![id, folder],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .ok();
    let (uid, tags, pinned, muted) = match &twin {
        Some((t, uid, tags, pinned, muted)) => {
            c.execute("DELETE FROM messages WHERE id=?1", [t]).map_err(err)?;
            (*uid, tags.clone(), *pinned, *muted)
        }
        None => (0, String::new(), 0, 0),
    };
    let own: String = c.query_row("SELECT tags FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
    let mut all = db::split_tags(&own);
    all.extend(db::split_tags(&tags));
    let mut seen = std::collections::HashSet::new();
    all.retain(|t| seen.insert(t.clone()));
    c.execute(
        "UPDATE messages SET folder_id=?2, remote_uid=?3, tags=?4, pinned=MAX(pinned, ?5), muted=MAX(muted, ?6) WHERE id=?1",
        params![id, folder, uid, all.join(","), pinned, muted],
    )
    .map_err(err)?;
    // Gmail takes an email out of All Mail when it goes to the Trash or to Spam
    let role: String = c.query_row("SELECT role FROM folders WHERE id=?1", [folder], |r| r.get(0)).unwrap_or_default();
    if matches!(role.as_str(), "trash" | "junk") {
        c.execute(
            "DELETE FROM messages WHERE id<>?1 AND message_id<>'' AND message_id=(SELECT message_id FROM messages WHERE id=?1) \
             AND account_id=(SELECT a.id FROM messages m JOIN accounts a ON a.id=m.account_id WHERE m.id=?1 AND lower(a.in_host) IN ('imap.gmail.com','imap.googlemail.com')) \
             AND folder_id IN (SELECT id FROM folders WHERE role='archive')",
            [id],
        )
        .map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
pub fn set_flag(state: State<AppState>, ids: Vec<i64>, flag: String, value: bool) -> R<()> {
    let c = conn!(state);
    let col = match flag.as_str() {
        "read" => "is_read",
        "starred" => "starred",
        _ => return Err("unknown flag".into()),
    };
    c.execute(&format!("UPDATE messages SET {col}=?1 WHERE id IN ({})", id_list(&ids)), [value as i64]).map_err(err)?;
    // the same message in other folders (Gmail's Inbox / All Mail copies) changes too
    c.execute(
        &format!(
            "UPDATE messages SET {col}=?1 WHERE message_id<>'' AND EXISTS (SELECT 1 FROM messages o WHERE o.id IN ({}) \
             AND o.account_id=messages.account_id AND o.message_id=messages.message_id)",
            id_list(&ids)
        ),
        [value as i64],
    )
    .map_err(err)?;
    let op = match (flag.as_str(), value) {
        ("read", true) => "read",
        ("read", false) => "unread",
        ("starred", true) => "star",
        _ => "unstar",
    };
    push_remote(&state, remote_items(&c, &ids), op);
    Ok(())
}

#[tauri::command]
pub fn set_priority(state: State<AppState>, ids: Vec<i64>, priority: i64) -> R<()> {
    let c = conn!(state);
    c.execute(&format!("UPDATE messages SET priority=?1 WHERE id IN ({})", id_list(&ids)), [priority]).map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn mark_folder_read(state: State<AppState>, folder_ids: Vec<i64>) -> R<()> {
    let c = conn!(state);
    let ids: Vec<i64> = {
        let mut st = c.prepare(&format!("SELECT id FROM messages WHERE is_read=0 AND folder_id IN ({})", id_list(&folder_ids))).map_err(err)?;
        let v = st.query_map([], |r| r.get(0)).map_err(err)?.flatten().collect();
        v
    };
    c.execute(&format!("UPDATE messages SET is_read=1 WHERE folder_id IN ({})", id_list(&folder_ids)), []).map_err(err)?;
    if !ids.is_empty() {
        c.execute(
            &format!(
                "UPDATE messages SET is_read=1 WHERE message_id<>'' AND EXISTS (SELECT 1 FROM messages o WHERE o.id IN ({}) \
                 AND o.account_id=messages.account_id AND o.message_id=messages.message_id)",
                id_list(&ids)
            ),
            [],
        )
        .map_err(err)?;
    }
    push_remote(&state, remote_items(&c, &ids), "read");
    Ok(())
}

#[tauri::command]
pub fn set_tags(state: State<AppState>, ids: Vec<i64>, tag: Option<String>, mode: String) -> R<()> {
    let c = conn!(state);
    for id in &ids {
        let cur: String = c.query_row("SELECT tags FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
        let mut list = db::split_tags(&cur);
        match (mode.as_str(), &tag) {
            ("clear", _) => list.clear(),
            ("add", Some(t)) => {
                if !list.contains(t) {
                    list.push(t.clone())
                }
            }
            ("remove", Some(t)) => list.retain(|x| x != t),
            ("toggle", Some(t)) => {
                if list.contains(t) {
                    list.retain(|x| x != t)
                } else {
                    list.push(t.clone())
                }
            }
            _ => {}
        }
        // the same email in other folders (Gmail's Inbox and All Mail) has the same tags
        c.execute(
            "UPDATE messages SET tags=?2 WHERE id=?1 OR (message_id<>'' AND message_id=(SELECT message_id FROM messages WHERE id=?1) AND account_id=(SELECT account_id FROM messages WHERE id=?1))",
            params![id, list.join(",")],
        )
        .map_err(err)?;
    }
    Ok(())
}

pub fn copy_message_to(c: &Connection, id: i64, folder: i64) -> R<i64> {
    c.execute(
        "INSERT INTO messages(folder_id,account_id,message_id,in_reply_to,refs,thread_id,from_name,from_addr,to_addrs,cc_addrs,bcc_addrs,reply_to,subject,date,received,body_html,body_text,snippet,is_read,starred,replied,forwarded,junk,junk_score,junk_trained,has_attachments,size,priority,tags,remote_uid,raw,compose_meta)
         SELECT ?2,(SELECT account_id FROM folders WHERE id=?2),message_id,in_reply_to,refs,thread_id,from_name,from_addr,to_addrs,cc_addrs,bcc_addrs,reply_to,subject,date,received,body_html,body_text,snippet,is_read,starred,replied,forwarded,junk,junk_score,0,has_attachments,size,priority,tags,0,raw,compose_meta FROM messages WHERE id=?1",
        params![id, folder],
    )
    .map_err(err)?;
    let nid = c.last_insert_rowid();
    c.execute("INSERT INTO attachments(message_id,filename,mime,size,data) SELECT ?2,filename,mime,size,data FROM attachments WHERE message_id=?1", params![id, nid]).map_err(err)?;
    Ok(nid)
}

/// Moves (or copies) messages; returns the ids now in the target folder.
#[tauri::command]
pub fn move_messages(state: State<AppState>, ids: Vec<i64>, folder_id: i64, copy: bool) -> R<Vec<i64>> {
    let c = conn!(state);
    let remote = remote_items(&c, &ids);
    let target_acc: i64 = c.query_row("SELECT account_id FROM folders WHERE id=?1", [folder_id], |r| r.get(0)).map_err(err)?;
    let mut out = vec![];
    for id in &ids {
        if copy {
            out.push(copy_message_to(&c, *id, folder_id)?);
        } else {
            let src_acc: i64 = c.query_row("SELECT account_id FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
            if src_acc == target_acc {
                local_move(&c, *id, folder_id)?;
            } else {
                c.execute("UPDATE messages SET folder_id=?2, account_id=?3, remote_uid=0 WHERE id=?1", params![id, folder_id, target_acc]).map_err(err)?;
            }
            out.push(*id);
        }
    }
    if copy {
        push_copy(&state, remote, folder_id, out.clone());
    } else {
        // to another account: upload there and remove from the old server
        let cross: Vec<(i64, String, i64)> = remote.iter().filter(|(a, _, _)| *a != target_acc).cloned().collect();
        if !cross.is_empty() {
            push_upload(&state, ids.clone(), folder_id);
            push_remote(&state, cross, "delete");
        }
        push_move(&state, remote, folder_id);
    }
    Ok(out)
}

/// Copies on the server: within an account the server copies; to another account
/// the email is uploaded there. The next sync matches the copy here by its Message-ID.
pub(crate) fn push_copy(state: &AppState, items: Vec<(i64, String, i64)>, dest: i64, new_ids: Vec<i64>) {
    push_copy_at(state.db_path.clone(), items, dest, new_ids);
}

fn push_copy_at(path: std::path::PathBuf, items: Vec<(i64, String, i64)>, dest: i64, new_ids: Vec<i64>) {
    let Ok(c) = db::open(&path) else { return };
    let Ok(dest_acc) = c.query_row("SELECT account_id FROM folders WHERE id=?1", [dest], |r| r.get::<_, i64>(0)) else { return };
    // emails already on the same account's server are copied by the server;
    // the others (another account, or a folder on this computer) are uploaded
    let same: Vec<(i64, String, i64)> = items.into_iter().filter(|(a, _, _)| *a == dest_acc).collect();
    let on_server: std::collections::HashSet<String> = same
        .iter()
        .filter_map(|(_, p, u)| {
            if *u < 0 {
                // just moved: on the server, number not known yet
                return c.query_row("SELECT message_id FROM messages WHERE id=?1", [-u], |r| r.get(0)).ok();
            }
            c.query_row("SELECT message_id FROM messages WHERE remote_uid=?2 AND folder_id IN (SELECT id FROM folders WHERE account_id=?1 AND remote_path=?3)", params![dest_acc, u, p], |r| r.get(0)).ok()
        })
        .collect();
    let upload: Vec<i64> = new_ids
        .into_iter()
        .filter(|id| {
            let mid: String = c.query_row("SELECT message_id FROM messages WHERE id=?1", [id], |r| r.get(0)).unwrap_or_default();
            mid.is_empty() || !on_server.contains(&mid)
        })
        .collect();
    push_upload_at(path.clone(), upload, dest);
    if same.is_empty() {
        return;
    }
    server_queue(Box::new(move || {
        let Ok(c) = db::open(&path) else { return };
        let Ok(dest_path) = c.query_row("SELECT remote_path FROM folders WHERE id=?1", [dest], |r| r.get::<_, String>(0)) else { return };
        let list: Vec<(String, i64)> = same.into_iter().map(|(_, p, u)| (p, u)).collect();
        if let Ok(acc) = db::account(&c, dest_acc) {
            if let Err(e) = net::imap_copy(&c, &acc, &list, &dest_path) {
                eprintln!("copy on server: {e}");
            }
        }
    }));
}

/// Uploads emails (by their id here) into a folder on its account's server.
fn push_upload(state: &AppState, ids: Vec<i64>, dest: i64) {
    push_upload_at(state.db_path.clone(), ids, dest);
}

fn push_upload_at(path: std::path::PathBuf, ids: Vec<i64>, dest: i64) {
    if ids.is_empty() {
        return;
    }
    server_queue(Box::new(move || {
        let Ok(c) = db::open(&path) else { return };
        let Ok((dest_acc, dest_path)) =
            c.query_row("SELECT account_id, remote_path FROM folders WHERE id=?1", [dest], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        else {
            return;
        };
        let Ok(acc) = db::account(&c, dest_acc) else { return };
        if acc.kind != "imap" || dest_path.is_empty() {
            return;
        }
        for id in ids {
            let raw: Option<Vec<u8>> = c.query_row("SELECT raw FROM messages WHERE id=?1", [id], |r| r.get(0)).ok().flatten();
            match raw {
                Some(raw) if !raw.is_empty() => {
                    if let Err(e) = net::imap_append(&c, &acc, &dest_path, &raw) {
                        eprintln!("upload to {dest_path}: {e}");
                    }
                }
                _ => eprintln!("upload: email {id} is not downloaded, so it can't be copied to the server"),
            }
        }
    }));
}

#[tauri::command]
pub fn delete_messages(state: State<AppState>, ids: Vec<i64>, permanent: bool) -> R<()> {
    let c = conn!(state);
    // gone for good: permanent deletes, and deletes inside the Trash
    let mut erase: Vec<i64> = vec![];
    // to the Trash: grouped by the Trash folder they go to
    let mut to_trash: std::collections::BTreeMap<i64, Vec<i64>> = Default::default();
    for id in &ids {
        let (acc, role): (i64, String) = c
            .query_row("SELECT m.account_id, f.role FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        if permanent || role == "trash" {
            erase.push(*id);
        } else {
            to_trash.entry(db::ensure_role_folder(&c, acc, "trash")?).or_default().push(*id);
        }
    }
    let remote_erase = remote_items(&c, &erase);
    for id in &erase {
        c.execute("DELETE FROM messages WHERE id=?1", [id]).map_err(err)?;
    }
    push_remote(&state, remote_erase, "delete");
    for (trash, list) in to_trash {
        let remote = remote_items(&c, &list);
        for id in &list {
            local_move(&c, *id, trash)?;
        }
        push_move(&state, remote, trash);
    }
    Ok(())
}

#[tauri::command]
pub fn archive_messages(state: State<AppState>, ids: Vec<i64>) -> R<()> {
    let c = conn!(state);
    let mut by_dest: std::collections::BTreeMap<i64, Vec<i64>> = Default::default();
    for id in &ids {
        let acc: i64 = c.query_row("SELECT account_id FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
        by_dest.entry(db::ensure_role_folder(&c, acc, "archive")?).or_default().push(*id);
    }
    for (arch, list) in by_dest {
        let remote = remote_items(&c, &list);
        for id in &list {
            c.execute("UPDATE messages SET is_read=1 WHERE id=?1", [id]).map_err(err)?;
            local_move(&c, *id, arch)?;
        }
        push_move(&state, remote, arch);
    }
    Ok(())
}

#[tauri::command]
pub fn mark_junk(state: State<AppState>, ids: Vec<i64>, junk: bool, move_it: bool) -> R<()> {
    let c = conn!(state);
    for id in &ids {
        junk::classify_message(&c, *id, junk)?;
        let (acc, role): (i64, String) = c
            .query_row("SELECT m.account_id, f.role FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        let a = db::account(&c, acc)?;
        if junk {
            if a.junk_mark_read {
                c.execute("UPDATE messages SET is_read=1 WHERE id=?1", [id]).map_err(err)?;
            }
            if move_it && a.junk_move && role != "junk" {
                let j = db::ensure_role_folder(&c, acc, "junk")?;
                let remote = remote_items(&c, &[*id]);
                local_move(&c, *id, j)?;
                push_move(&state, remote, j);
            }
        } else if move_it && role == "junk" {
            let inbox = db::ensure_role_folder(&c, acc, "inbox")?;
            let remote = remote_items(&c, &[*id]);
            local_move(&c, *id, inbox)?;
            push_move(&state, remote, inbox);
        }
    }
    Ok(())
}

/// Runs the junk classifier over a folder and marks what it thinks is junk.
#[tauri::command]
pub fn run_junk_controls(state: State<AppState>, folder_id: i64) -> R<i64> {
    let c = conn!(state);
    let rows: Vec<(i64, String, String, String)> = {
        let mut st = c
            .prepare("SELECT id, subject, from_name||' '||from_addr, body_text FROM messages WHERE folder_id=?1 AND junk_trained=0")
            .map_err(err)?;
        let v = st.query_map([folder_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?.flatten().collect();
        v
    };
    let mut n = 0;
    for (id, s, f, b) in rows {
        let score = junk::score(&c, &s, &f, &b);
        let is_junk = score >= junk::JUNK_THRESHOLD;
        c.execute("UPDATE messages SET junk_score=?2, junk=?3 WHERE id=?1", params![id, score, is_junk as i64]).map_err(err)?;
        if is_junk {
            n += 1;
            let acc: i64 = c.query_row("SELECT account_id FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
            if db::account(&c, acc)?.junk_move {
                let j = db::ensure_role_folder(&c, acc, "junk")?;
                c.execute("UPDATE messages SET folder_id=?2 WHERE id=?1", params![id, j]).map_err(err)?;
            }
        }
    }
    Ok(n)
}

#[tauri::command]
pub fn reset_junk_training(state: State<AppState>) -> R<()> {
    junk::reset(&*conn!(state))
}

#[tauri::command]
pub fn empty_folder(state: State<AppState>, folder_id: i64) -> R<()> {
    let c = conn!(state);
    let ids: Vec<i64> = {
        let mut st = c.prepare("SELECT id FROM messages WHERE folder_id=?1").map_err(err)?;
        let v = st.query_map([folder_id], |r| r.get(0)).map_err(err)?.flatten().collect();
        v
    };
    let remote = remote_items(&c, &ids);
    c.execute("DELETE FROM messages WHERE folder_id=?1", [folder_id]).map_err(err)?;
    push_remote(&state, remote, "delete");
    Ok(())
}

#[tauri::command]
pub fn compact_folders(state: State<AppState>) -> R<()> {
    conn!(state).execute_batch("VACUUM").map_err(err)
}

// ---------------------------------------------------------------- folders

/// Where a folder is on its mail server, and the account (None for local folders).
fn remote_of(c: &Connection, folder_id: i64) -> R<(db::Account, String, String)> {
    let (acc_id, path, role): (i64, String, String) = c
        .query_row("SELECT account_id, remote_path, role FROM folders WHERE id=?1", [folder_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(err)?;
    Ok((db::account(c, acc_id)?, path, role))
}

const SPECIAL_ROLES: &[&str] = &["inbox", "sent", "drafts", "trash", "junk", "archive", "outbox", "templates"];

/// Makes a folder; for a mail account, on the server first.
#[tauri::command]
pub async fn create_folder(state: State<'_, AppState>, account_id: i64, parent_id: Option<i64>, name: String) -> R<i64> {
    let path = state.db_path.clone();
    crate::send::blocking(move || create_folder_in(&db::open(&path)?, account_id, parent_id, name)).await
}

pub(crate) fn create_folder_in(c: &Connection, account_id: i64, parent_id: Option<i64>, name: String) -> R<i64> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Please enter a folder name".into());
    }
    let acc = db::account(c, account_id)?;
    let mut remote = String::new();
    if acc.kind == "imap" {
        let parent_path = match parent_id {
            Some(p) => remote_of(c, p)?.1,
            None => String::new(),
        };
        remote = net::imap_create_folder(c, &acc, &parent_path, &name)?;
    }
    db::create_folder(c, account_id, parent_id, &name, "", &remote)
}

/// Renames a folder (and, on the server, everything inside it moves along).
#[tauri::command]
pub async fn rename_folder(state: State<'_, AppState>, id: i64, name: String) -> R<()> {
    let path = state.db_path.clone();
    crate::send::blocking(move || rename_folder_in(&db::open(&path)?, id, name)).await
}

pub(crate) fn rename_folder_in(c: &Connection, id: i64, name: String) -> R<()> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Please enter a folder name".into());
    }
    let (acc, old, role) = remote_of(c, id)?;
    if SPECIAL_ROLES.contains(&role.as_str()) {
        return Err("Special folders like the Inbox, Sent and Trash can't be renamed.".into());
    }
    if acc.kind == "imap" && !old.is_empty() {
        let (new_path, d) = net::imap_rename_folder(c, &acc, &old, None, &name)?;
        repath(c, acc.id, &old, &new_path, &d)?;
    }
    c.execute("UPDATE folders SET name=?2 WHERE id=?1", params![id, name]).map_err(err)?;
    Ok(())
}

/// Points a folder and the folders inside it at their new place on the server.
fn repath(c: &Connection, account_id: i64, old: &str, new: &str, delim: &str) -> R<()> {
    c.execute(
        "UPDATE folders SET remote_path = ?3 || substr(remote_path, length(?2) + 1)
         WHERE account_id=?1 AND (remote_path=?2 OR substr(remote_path, 1, length(?2) + length(?4)) = ?2 || ?4)",
        params![account_id, old, new, delim],
    )
    .map_err(err)?;
    Ok(())
}

#[tauri::command]
pub async fn move_folder(state: State<'_, AppState>, id: i64, parent_id: Option<i64>) -> R<()> {
    let path = state.db_path.clone();
    crate::send::blocking(move || move_folder_in(&db::open(&path)?, id, parent_id)).await
}

pub(crate) fn move_folder_in(c: &Connection, id: i64, parent_id: Option<i64>) -> R<()> {
    let mut p = parent_id;
    while let Some(pid) = p {
        if pid == id {
            return Err("A folder can't be moved into itself".into());
        }
        p = c.query_row("SELECT parent_id FROM folders WHERE id=?1", [pid], |r| r.get(0)).unwrap_or(None);
    }
    let (acc, old, role) = remote_of(c, id)?;
    if SPECIAL_ROLES.contains(&role.as_str()) {
        return Err("Special folders like the Inbox, Sent and Trash can't be moved.".into());
    }
    if acc.kind == "imap" && !old.is_empty() {
        let (parent_acc, parent_path) = match parent_id {
            Some(pid) => {
                let (a, pp, _) = remote_of(c, pid)?;
                (a.id, pp)
            }
            None => (acc.id, String::new()),
        };
        if parent_acc != acc.id {
            return Err("A folder can only be moved within its own account.".into());
        }
        let name: String = c.query_row("SELECT name FROM folders WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
        let (new_path, d) = net::imap_rename_folder(c, &acc, &old, Some(&parent_path), &name)?;
        repath(c, acc.id, &old, &new_path, &d)?;
    }
    c.execute("UPDATE folders SET parent_id=?2 WHERE id=?1", params![id, parent_id]).map_err(err)?;
    Ok(())
}

#[tauri::command]
pub async fn delete_folder(state: State<'_, AppState>, id: i64) -> R<()> {
    let path = state.db_path.clone();
    crate::send::blocking(move || delete_folder_in(&db::open(&path)?, id)).await
}

pub(crate) fn delete_folder_in(c: &Connection, id: i64) -> R<()> {
    let (acc, role): (i64, String) = c.query_row("SELECT account_id, role FROM folders WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    if !role.is_empty() {
        return Err("Special folders can't be deleted".into());
    }
    let trash = db::ensure_role_folder(c, acc, "trash")?;
    fn collect(c: &Connection, id: i64, out: &mut Vec<i64>) {
        out.push(id);
        let kids: Vec<i64> = c
            .prepare("SELECT id FROM folders WHERE parent_id=?1")
            .and_then(|mut s| s.query_map([id], |r| r.get(0)).map(|r| r.flatten().collect()))
            .unwrap_or_default();
        for k in kids {
            collect(c, k, out);
        }
    }
    let mut all = vec![];
    collect(c, id, &mut all);
    let account = db::account(c, acc)?;
    if account.kind == "imap" {
        // on the server first (deepest folders first); emails go to Trash like here
        let mut paths: Vec<String> = all.iter().rev().filter_map(|f| remote_of(c, *f).ok().map(|r| r.1)).filter(|p| !p.is_empty()).collect();
        paths.dedup();
        if !paths.is_empty() {
            let trash_path: String = c.query_row("SELECT remote_path FROM folders WHERE id=?1", [trash], |r| r.get(0)).unwrap_or_default();
            net::imap_delete_folders(c, &account, &paths, &trash_path)?;
        }
    }
    // the moved emails get new numbers in Trash: the next sync finds them by Message-ID
    c.execute(&format!("UPDATE messages SET folder_id=?1, remote_uid=0 WHERE folder_id IN ({})", id_list(&all)), [trash]).map_err(err)?;
    c.execute(&format!("DELETE FROM folders WHERE id IN ({})", id_list(&all)), []).map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn set_folder_favorite(state: State<AppState>, id: i64, favorite: bool) -> R<()> {
    conn!(state).execute("UPDATE folders SET favorite=?2 WHERE id=?1", params![id, favorite as i64]).map_err(err)?;
    Ok(())
}

// ---------------------------------------------------------------- filters

#[tauri::command]
pub fn run_filters(state: State<AppState>, folder_id: i64, filter_id: Option<i64>) -> R<i64> {
    let c = conn!(state);
    let acc: i64 = c.query_row("SELECT account_id FROM folders WHERE id=?1", [folder_id], |r| r.get(0)).map_err(err)?;
    let ids: Vec<i64> = {
        let mut st = c.prepare("SELECT id FROM messages WHERE folder_id=?1").map_err(err)?;
        let v = st.query_map([folder_id], |r| r.get(0)).map_err(err)?.flatten().collect();
        v
    };
    let list: Vec<Value> = crate::filters::account_filters(&c, acc)?
        .into_iter()
        .filter(|f| match filter_id {
            Some(x) => f["id"].as_i64() == Some(x),
            None => f["enabled"].as_bool().unwrap_or(true) && f["manual"].as_bool().unwrap_or(true),
        })
        .collect();
    let mut hits = 0;
    // one server move per destination, not one per email
    batch_moves(&c, || {
        for id in ids {
            for f in &list {
                if crate::filters::matches(&c, f, id)? {
                    hits += 1;
                    if !crate::filters::apply_actions(&c, f, id)? {
                        break;
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(hits)
}

// ---------------------------------------------------------------- search

#[tauri::command(async)]
pub fn search_messages(state: State<AppState>, q: crate::search::SearchQuery) -> R<Vec<crate::search::Hit>> {
    let c = db::open(&state.db_path)?;
    // mail that came in a moment ago is found too
    let _ = crate::search::catch_up(&c, std::time::Duration::from_millis(120));
    crate::search::run(&c, &q)
}

/// How much of the mail is not in the search index yet: (emails, files).
#[tauri::command(async)]
pub fn search_waiting(state: State<AppState>) -> R<(i64, i64)> {
    let c = db::open(&state.db_path)?;
    let n = |t: &str| c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0)).map_err(err);
    Ok((n("search_todo")?, n("search_files_todo")?))
}

/// Older emails whose text only the mail server has.
#[tauri::command]
pub async fn search_server(state: State<'_, AppState>, q: crate::search::SearchQuery, account_id: i64) -> R<Vec<crate::search::Hit>> {
    let path = state.db_path.clone();
    crate::send::blocking(move || {
        let c = db::open(&path)?;
        let acc = db::account(&c, account_id)?;
        if acc.kind != "imap" {
            return Ok(vec![]);
        }
        crate::search::on_server(&c, &acc, &q)
    })
    .await
}

// ---------------------------------------------------------------- records & settings

#[tauri::command]
pub fn list_records(state: State<AppState>, kind: String) -> R<Vec<Record>> {
    let mut l = db::records(&*conn!(state), &kind)?;
    // the server's own file of an event or contact is for syncing, not for the screen
    for r in &mut l {
        r.data.as_object_mut().map(|o| o.remove("file"));
    }
    Ok(l)
}

/// After an event in a synced calendar changes in Tamurt, the account's calendar syncs
/// in the background and the calendar screen is told when it's done.
pub(crate) fn sync_calendar_soon(app: &tauri::AppHandle, path: std::path::PathBuf, account_id: i64) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Ok(c) = db::open(&path) else { return };
        let Ok(acc) = db::account(&c, account_id) else { return };
        if !acc.calendar_sync {
            return;
        }
        // a sync that is already running may have passed this change by
        for _ in 0..60 {
            if !crate::calsync::busy(account_id) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        if let Err(e) = crate::calsync::sync_account(&c, &acc) {
            eprintln!("calendar sync: {e}");
        }
        let _ = tauri::Emitter::emit(&app, "calendar-changed", account_id);
    });
}

#[tauri::command]
pub fn save_record(app: tauri::AppHandle, state: State<AppState>, rec: Record) -> R<i64> {
    let c = conn!(state);
    let mut rec = rec;
    // an event, task or contact moved to another calendar or address book leaves the old
    // one's server and starts fresh in the new one
    let synced_kind = matches!(rec.kind.as_str(), "event" | "task" | "contact");
    if synced_kind && rec.id > 0 {
        let old_parent: i64 = c.query_row("SELECT parent_id FROM records WHERE id=?1", [rec.id], |r| r.get(0)).unwrap_or(rec.parent_id);
        if old_parent != rec.parent_id {
            if let Some(account) = crate::calsync::note_deleting(&c, rec.id) {
                sync_calendar_soon(&app, state.db_path.clone(), account);
            }
            if let Some(o) = rec.data.as_object_mut() {
                for k in ["remoteId", "newId", "etag", "file", "uid", "series", "remoteList"] {
                    o.remove(k);
                }
            }
            // the changed days of a repeating event move with it
            c.execute("UPDATE records SET parent_id=?2 WHERE kind='event' AND json_extract(data,'$.partOf')=?1", params![rec.id, rec.parent_id]).map_err(err)?;
        }
    }
    let (id, account) = save_noted(&c, rec.clone(), synced_kind)?;
    crate::setsync::record_changed(&rec.kind);
    if let Some(account) = account {
        sync_calendar_soon(&app, state.db_path.clone(), account);
    }
    Ok(id)
}

/// Saves a record and marks it to be sent, in one step: a sync that ends between reading what
/// the server said and writing it back would be undone, and send the same event twice.
pub(crate) fn save_noted(c: &Connection, mut rec: Record, synced_kind: bool) -> R<(i64, Option<i64>)> {
    c.execute_batch("BEGIN IMMEDIATE").map_err(err)?;
    let r = (|| {
        if synced_kind && rec.id > 0 {
            let home: i64 = c.query_row("SELECT parent_id FROM records WHERE id=?1", [rec.id], |r| r.get(0)).unwrap_or(rec.parent_id);
            if home == rec.parent_id {
                keep_server_fields(c, &mut rec);
            }
        }
        let id = db::save_record(c, &rec)?;
        Ok((id, if synced_kind { crate::calsync::note_saved(c, id) } else { None }))
    })();
    c.execute_batch(if r.is_ok() { "COMMIT" } else { "ROLLBACK" }).map_err(err)?;
    r
}

/// What only syncing sets stays as it is in the database: the window may hold an older copy.
pub(crate) fn keep_server_fields(c: &Connection, rec: &mut Record) {
    let old: String = c.query_row("SELECT data FROM records WHERE id=?1", [rec.id], |r| r.get(0)).unwrap_or_default();
    let old: Value = serde_json::from_str(&old).unwrap_or(Value::Null);
    if let Some(o) = rec.data.as_object_mut() {
        for k in ["remoteId", "newId", "etag", "file", "uid", "series", "remoteList", "partOf", "origStart", "onlyDay"] {
            if let Some(v) = old.get(k) {
                o.insert(k.into(), v.clone());
            }
        }
    }
    if rec.data["guests"].is_array() {
        crate::meet::keep_answers(&old, &mut rec.data);
    }
}

/// One day, this and later days, or all days of a repeating event (series.rs). `data` null deletes.
#[tauri::command]
pub async fn change_series(app: tauri::AppHandle, state: State<'_, AppState>, id: i64, day: i64, scope: String, data: Option<Value>) -> R<()> {
    let path = state.db_path.clone();
    let p2 = path.clone();
    let account = crate::send::blocking(move || crate::series::change(&db::open(&p2)?, id, day, &scope, data.as_ref(), None)).await?;
    if let Some(a) = account {
        sync_calendar_soon(&app, path, a);
    }
    Ok(())
}

/// How the repeating event behind one of its days (Google, Outlook) repeats.
#[tauri::command]
pub async fn series_master(state: State<'_, AppState>, id: i64) -> R<Value> {
    let path = state.db_path.clone();
    crate::send::blocking(move || crate::series::master_of(&db::open(&path)?, id)).await
}

/// Adds the events of an .ics file to a calendar; an event that is already there is updated.
#[tauri::command]
pub fn import_calendar(app: tauri::AppHandle, state: State<AppState>, calendar_id: i64, text: String) -> R<usize> {
    let c = conn!(state);
    let (n, account) = import_ics(&c, calendar_id, &text)?;
    if let Some(a) = account {
        sync_calendar_soon(&app, state.db_path.clone(), a);
    }
    Ok(n)
}

pub(crate) fn import_ics(c: &Connection, calendar_id: i64, text: &str) -> R<(usize, Option<i64>)> {
    let entries = crate::ical::entries(text);
    if entries.is_empty() {
        return Err("There are no events or tasks in this file. Choose an .ics calendar file.".into());
    }
    let tx = c.unchecked_transaction().map_err(err)?;
    let done = add_entries(c, calendar_id, &entries)?;
    tx.commit().map_err(err)?;
    Ok(done)
}

/// Puts events and tasks into a calendar; those that are there already are updated.
pub(crate) fn add_entries(c: &Connection, calendar_id: i64, entries: &[crate::ical::Entry]) -> R<(usize, Option<i64>)> {
    let mut here: std::collections::HashMap<(String, i64), i64> = Default::default();
    for kind in ["event", "task"] {
        for r in db::records(c, kind)?.into_iter().filter(|r| r.parent_id == calendar_id) {
            if let Some(u) = r.data["uid"].as_str().filter(|u| !u.is_empty()) {
                here.insert((u.to_string(), r.data["origStart"].as_i64().unwrap_or(0)), r.id);
            }
        }
    }
    let mut masters: std::collections::HashMap<String, i64> = Default::default();
    let (mut n, mut account) = (0, None);
    for days in [false, true] {
        for e in entries.iter().filter(|e| e.orig.is_some() == days) {
            let mut d = e.data.clone();
            d["uid"] = Value::from(e.uid.clone());
            if let Some(at) = e.orig {
                let Some(m) = masters.get(&e.uid) else { continue };
                d["partOf"] = Value::from(*m);
                d["origStart"] = Value::from(at);
            }
            let mut rec = Record { id: here.get(&(e.uid.clone(), e.orig.unwrap_or(0))).copied().filter(|_| !e.uid.is_empty()).unwrap_or(0), kind: if e.task { "task" } else { "event" }.into(), parent_id: calendar_id, data: d };
            if rec.id > 0 {
                keep_server_fields(c, &mut rec);
            }
            let id = db::save_record(c, &rec)?;
            if !days {
                masters.insert(e.uid.clone(), id);
            }
            account = crate::calsync::note_saved(c, id).or(account);
            n += 1;
        }
    }
    Ok((n, account))
}

/// A calendar as one .ics file in Downloads; returns where it is.
#[tauri::command]
pub fn export_calendar(state: State<AppState>, calendar_id: i64) -> R<String> {
    let (name, text) = {
        let c = conn!(state);
        let name: String = c.query_row("SELECT json_extract(data,'$.name') FROM records WHERE id=?1", [calendar_id], |r| r.get(0)).map_err(err)?;
        (name, export_ics(&c, calendar_id)?)
    };
    write_text_file(format!("{name}.ics"), text)
}

pub(crate) fn export_ics(c: &Connection, calendar_id: i64) -> R<String> {
    let mut list = vec![];
    for kind in ["event", "task"] {
        let all: Vec<Record> = db::records(c, kind)?.into_iter().filter(|r| r.parent_id == calendar_id).collect();
        let uid = |r: &Record| r.data["uid"].as_str().filter(|u| !u.is_empty()).map(String::from).unwrap_or_else(|| format!("{}@tamurt", r.id));
        for r in &all {
            let master = r.data["partOf"].as_i64().and_then(|m| all.iter().find(|x| x.id == m));
            list.push(crate::ical::Entry { uid: master.map(uid).unwrap_or_else(|| uid(r)), orig: master.and(r.data["origStart"].as_i64()), task: kind == "task", data: r.data.clone() });
        }
    }
    Ok(crate::ical::export(&list))
}

#[tauri::command]
pub fn delete_record(app: tauri::AppHandle, state: State<AppState>, id: i64) -> R<()> {
    let c = conn!(state);
    if let Some(account) = crate::calsync::note_deleting(&c, id) {
        sync_calendar_soon(&app, state.db_path.clone(), account);
    }
    let kind: String = c.query_row("SELECT kind FROM records WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
    c.execute("DELETE FROM records WHERE id=?1", [id]).map_err(err)?;
    crate::setsync::record_changed(&kind);
    match kind.as_str() {
        "book" => {
            c.execute("DELETE FROM records WHERE kind IN ('contact','list') AND parent_id=?1", [id]).map_err(err)?;
        }
        "calendar" => {
            c.execute("DELETE FROM records WHERE kind IN ('event','task') AND parent_id=?1", [id]).map_err(err)?;
        }
        "event" => {
            c.execute("DELETE FROM records WHERE kind='event' AND json_extract(data,'$.partOf')=?1", [id]).map_err(err)?;
        }
        _ => {}
    }
    Ok(())
}

#[tauri::command]
pub fn set_setting(state: State<AppState>, key: String, value: Value) -> R<()> {
    db::set_setting(&*conn!(state), &key, &value)?;
    crate::setsync::setting_changed(&key);
    Ok(())
}

// ---------------------------------------------------------------- import / export / links

#[tauri::command]
pub fn import_eml(state: State<AppState>, folder_id: i64, data_b64: String) -> R<i64> {
    let c = conn!(state);
    let acc: i64 = c.query_row("SELECT account_id FROM folders WHERE id=?1", [folder_id], |r| r.get(0)).map_err(err)?;
    let raw = b64().decode(data_b64).map_err(err)?;
    let mut nm = net::parse_raw(&raw, folder_id, acc).ok_or("This file isn't an email message")?;
    nm.read = true;
    db::insert_message(&c, &nm)
}

#[tauri::command]
pub fn write_text_file(name: String, content: String) -> R<String> {
    let mime = match name.rsplit('.').next() {
        Some("eml") => "message/rfc822",
        Some("vcf") => "text/vcard",
        Some("ics") => "text/calendar",
        _ => "text/plain",
    };
    crate::saves::save(&name, mime, content.as_bytes(), false, false)
}

/// Opens Tamurt's page in the Microsoft Store where it can be rated (only its own Store build asks).
#[tauri::command]
pub fn rate_tamurt() -> R<()> {
    #[cfg(windows)]
    return crate::mailto::open_settings_page("ms-windows-store://review/?ProductId=9PMQDTLJNLTZ").map_err(|_| "The Microsoft Store did not open. Open it yourself and search for Tamurt.".into());
    #[cfg(not(windows))]
    Err("Tamurt can only be rated in the Microsoft Store on Windows.".into())
}

#[tauri::command]
pub fn open_external(url: String) -> R<()> {
    if !(url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:")) {
        return Err("Only web links can be opened".into());
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", &url]).spawn();
    }
    #[cfg(target_os = "android")]
    {
        crate::android::open_url(&url)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- Import from Thunderbird

#[tauri::command]
pub async fn thunderbird_scan(state: State<'_, AppState>, profile: Option<String>) -> R<crate::tbimport::TbScan> {
    let path = state.db_path.clone();
    crate::send::blocking(move || {
        let c = db::open(&path)?;
        crate::tbimport::scan(&c, profile.as_deref().map(std::path::Path::new))
    })
    .await
}

#[tauri::command]
pub async fn thunderbird_import(
    state: State<'_, AppState>,
    profile: String,
    accounts: bool,
    contacts: bool,
    calendar: bool,
    local_folders: bool,
) -> R<crate::tbimport::TbImported> {
    let path = state.db_path.clone();
    crate::send::blocking(move || {
        let c = db::open(&path)?;
        let parts = crate::tbimport::Parts { accounts, contacts, calendar, local_folders };
        crate::tbimport::import(&c, std::path::Path::new(&profile), &parts)
    })
    .await
}

// ---------------------------------------------------------------- S/MIME and OpenPGP

#[tauri::command]
pub fn smime_list(state: State<AppState>) -> R<Vec<crate::smime::CertInfo>> {
    crate::smime::list(&*conn!(state))
}

/// The person's own certificate file (.p12, .pfx) and the password it was saved with.
#[tauri::command]
pub fn smime_import(state: State<AppState>, data_b64: String, password: String) -> R<crate::smime::CertInfo> {
    crate::smime::import(&*conn!(state), &b64().decode(data_b64).map_err(err)?, &password)
}

#[tauri::command]
pub fn smime_delete(state: State<AppState>, id: i64) -> R<()> {
    crate::smime::delete(&*conn!(state), id)
}

#[tauri::command]
pub fn pgp_list(state: State<AppState>) -> R<Vec<crate::openpgp::KeyInfo>> {
    crate::openpgp::list(&*conn!(state))
}

#[tauri::command]
pub async fn pgp_generate(state: State<'_, AppState>, account_id: i64) -> R<crate::openpgp::KeyInfo> {
    let path = state.db_path.clone();
    crate::send::blocking(move || {
        let c = db::open(&path)?;
        let a = db::account(&c, account_id)?;
        crate::openpgp::generate_for(&c, &a.full_name, &a.email)
    })
    .await
}

#[tauri::command]
pub fn pgp_import(state: State<AppState>, text: String) -> R<usize> {
    crate::openpgp::import(&*conn!(state), &text)
}

#[tauri::command]
pub fn pgp_export(state: State<AppState>, id: i64) -> R<String> {
    crate::openpgp::export_public(&*conn!(state), id)
}

#[tauri::command]
pub fn pgp_delete(state: State<AppState>, id: i64) -> R<()> {
    crate::openpgp::delete(&*conn!(state), id)
}

/// For the compose window: does the sender have a key, and which recipients have one.
#[tauri::command]
pub fn pgp_status(from: String, recipients: Vec<String>) -> serde_json::Value {
    let addrs: Vec<String> = recipients.iter().map(|a| crate::util_addr(a)).collect();
    let me = crate::util_addr(&from);
    // the way it would go if it were encrypted now
    let smime = crate::smime::takes(&me, &addrs, true);
    let have = if smime { crate::smime::has_certs(&addrs) } else { crate::openpgp::has_keys(&addrs) };
    serde_json::json!({ "ownKey": smime || crate::openpgp::own_key_for(&me), "haveKeys": have, "smime": smime })
}

// ---------------------------------------------------------------- 0.6: snooze, unsubscribe, files, app lock

/// Hides messages until `until` (ms); 0 brings them back now.
#[tauri::command]
pub fn snooze(state: State<AppState>, ids: Vec<i64>, until: i64) -> R<()> {
    let c = conn!(state);
    c.execute(&format!("UPDATE messages SET snooze_until=?1 WHERE id IN ({})", id_list(&ids)), [until.max(0)]).map_err(err)?;
    crate::setsync::changed();
    Ok(())
}

#[tauri::command]
pub fn list_snoozed(state: State<AppState>) -> R<Vec<db::MsgHeader>> {
    db::headers_where(&*conn!(state), &format!("snooze_until>0 AND snooze_until<{} ORDER BY snooze_until", crate::setsync::HIDDEN), &[])
}

#[tauri::command]
pub async fn unsubscribe(state: State<'_, AppState>, id: i64) -> R<crate::unsub::Outcome> {
    let path = state.db_path.clone();
    crate::send::blocking(move || crate::unsub::unsubscribe(&db::open(&path)?, id)).await
}

#[tauri::command]
pub fn mark_unsubscribed(state: State<AppState>, sender: String) -> R<()> {
    crate::unsub::mark(&*conn!(state), &sender)
}

#[tauri::command]
pub fn list_subscriptions(state: State<AppState>, account_id: Option<i64>) -> R<Vec<crate::unsub::Subscription>> {
    crate::unsub::list(&*conn!(state), account_id)
}

#[tauri::command]
pub fn messages_from(state: State<AppState>, sender: String, account_id: Option<i64>) -> R<Vec<db::MsgHeader>> {
    let c = conn!(state);
    let ids = crate::unsub::ids_from(&c, &sender)?;
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let hs = db::headers_where(&c, &format!("id IN ({})", id_list(&ids)), &[])?;
    Ok(hs.into_iter().filter(|h| account_id.map_or(true, |a| h.account_id == a)).collect())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRow {
    id: i64,
    filename: String,
    mime: String,
    size: i64,
    message_id: i64,
    subject: String,
    from: String,
    date: i64,
    account_id: i64,
}

/// Every attachment Tamurt has, newest first; `text` filters by file name, sender or subject.
#[tauri::command]
pub fn list_attachments(state: State<AppState>, text: String, limit: i64) -> R<Vec<FileRow>> {
    let c = conn!(state);
    let like = format!("%{}%", text.trim().to_lowercase());
    let mut st = c
        .prepare(
            "SELECT a.id, a.filename, a.mime, a.size, m.id, m.subject, CASE WHEN m.from_name<>'' THEN m.from_name ELSE m.from_addr END, m.date, m.account_id
             FROM attachments a JOIN messages m ON m.id=a.message_id JOIN folders f ON f.id=m.folder_id
             WHERE f.role NOT IN ('trash','outbox') AND a.mime<>'application/pgp-signature' AND a.mime<>'application/pgp-keys'
               AND (?1='%%' OR lower(a.filename) LIKE ?1 OR lower(m.subject) LIKE ?1 OR lower(m.from_name) LIKE ?1 OR lower(m.from_addr) LIKE ?1)
             ORDER BY m.date DESC LIMIT ?2",
        )
        .map_err(err)?;
    let rows = st
        .query_map(params![like, (limit.clamp(1, 5000)) * 4], |r| {
            Ok(FileRow {
                id: r.get(0)?,
                filename: r.get(1)?,
                mime: r.get(2)?,
                size: r.get(3)?,
                message_id: r.get(4)?,
                subject: r.get(5)?,
                from: r.get(6)?,
                date: r.get(7)?,
                account_id: r.get(8)?,
            })
        })
        .map_err(err)?
        .flatten();
    // each file once (replies carry the same files again), and no small signature pictures
    let mut seen = std::collections::HashSet::new();
    let v: Vec<FileRow> = rows
        .filter(|f: &FileRow| !is_signature_picture(&f.filename, &f.mime, f.size))
        .filter(|f| seen.insert((f.filename.to_lowercase(), f.size)))
        .take(limit.clamp(1, 5000) as usize)
        .collect();
    Ok(v)
}

/// Logos in email signatures: small pictures with names mail programs make up (image001.png, Outlook-abc.jpg).
pub(crate) fn is_signature_picture(name: &str, mime: &str, size: i64) -> bool {
    if !mime.starts_with("image/") || size > 30_000 {
        return false;
    }
    let n = name.to_lowercase();
    let stem = n.rsplit_once('.').map(|(a, _)| a).unwrap_or(&n);
    stem.starts_with("image0") || stem.starts_with("outlook-") || stem.starts_with("~wrd") || stem == "attachment" || stem.starts_with("logo") || size < 3_000
}

fn pin_hash(salt: &str, pin: &str) -> String {
    use sha2::{Digest, Sha256};
    // many rounds, so a copied settings file can't be guessed through quickly
    let mut h = Sha256::digest(format!("{salt}:{pin}").as_bytes()).to_vec();
    for _ in 0..200_000 {
        h = Sha256::digest(&h).to_vec();
    }
    hex::encode(h)
}

/// Sets (or with an empty pin, removes) the PIN that locks Tamurt's window.
#[tauri::command]
pub fn set_app_pin(state: State<AppState>, pin: String, current: String) -> R<()> {
    let c = conn!(state);
    if let (Some(h), Some(salt)) = (db::get_setting(&c, "lock.pinHash"), db::get_setting(&c, "lock.salt")) {
        if pin_hash(salt.as_str().unwrap_or(""), &current) != h.as_str().unwrap_or("") {
            return Err("The current PIN is not right.".into());
        }
    }
    if pin.is_empty() {
        c.execute("DELETE FROM settings WHERE key IN ('lock.pinHash','lock.salt')", []).map_err(err)?;
        db::set_setting(&c, "lock.enabled", &serde_json::json!(false))?;
        return Ok(());
    }
    if pin.len() < 4 || pin.len() > 12 || !pin.chars().all(|ch| ch.is_ascii_digit()) {
        return Err("Use 4 to 12 digits for the PIN.".into());
    }
    let salt = hex::encode(rand::random::<[u8; 16]>());
    db::set_setting(&c, "lock.salt", &serde_json::json!(salt))?;
    db::set_setting(&c, "lock.pinHash", &serde_json::json!(pin_hash(&salt, &pin)))?;
    db::set_setting(&c, "lock.enabled", &serde_json::json!(true))?;
    Ok(())
}

#[tauri::command]
pub async fn check_app_pin(state: State<'_, AppState>, pin: String) -> R<bool> {
    let path = state.db_path.clone();
    crate::send::blocking(move || {
        let c = db::open(&path)?;
        let (Some(h), Some(salt)) = (db::get_setting(&c, "lock.pinHash"), db::get_setting(&c, "lock.salt")) else { return Ok(true) };
        // a short wait on every try makes guessing slow
        std::thread::sleep(std::time::Duration::from_millis(400));
        Ok(pin_hash(salt.as_str().unwrap_or(""), &pin) == h.as_str().unwrap_or(""))
    })
    .await
}

#[cfg(test)]
mod tests {
    #[test]
    fn conversations_include_my_sent_replies_once() {
        use crate::db;
        let c = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,kind) VALUES(1,'a','imap')", []).unwrap();
        c.execute("INSERT INTO folders(id,account_id,name,role) VALUES(1,1,'Inbox','inbox'),(2,1,'Sent','sent'),(3,1,'All Mail','archive')", []).unwrap();
        let add = |folder: i64, mid: &str, irt: &str, from: &str| {
            db::insert_message(&c, &db::NewMessage { folder_id: folder, account_id: 1, message_id: mid.into(), in_reply_to: irt.into(), subject: "Room".into(), from_addr: from.into(), date: 1, ..Default::default() }).unwrap()
        };
        let a = add(1, "<a@x>", "", "lodge@x");
        let mine = add(2, "<b@me>", "<a@x>", "me@x");
        add(3, "<b@me>", "<a@x>", "me@x"); // Gmail's All Mail copy is not shown twice
        let both = add(2, "<c@me>", "<a@x>", "me@x");
        add(1, "<c@me>", "<a@x>", "me@x"); // a copy that is in the Inbox already counts once
        add(2, "<z@me>", "", "me@x"); // an unrelated sent email stays out
        let archived = add(3, "<d@x>", "<b@me>", "lodge@x"); // archived, only in All Mail: still part of it
        let ids: Vec<i64> = super::conversations(&c, &[1]).unwrap().iter().map(|h| h.id).collect();
        assert!(ids.contains(&a) && ids.contains(&mine));
        assert!(!ids.contains(&both), "the Inbox copy of that one is listed instead");
        assert!(ids.contains(&archived));
        assert_eq!(ids.len(), 4, "{ids:?}");
    }

    #[test]
    fn archiving_in_gmail_keeps_the_id_and_the_tags() {
        use crate::db;
        let c = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,kind,in_host) VALUES(1,'a','imap','imap.gmail.com')", []).unwrap();
        c.execute("INSERT INTO folders(id,account_id,name,role) VALUES(1,1,'Inbox','inbox'),(3,1,'All Mail','archive'),(4,1,'Trash','trash')", []).unwrap();
        let add = |folder: i64, uid: i64| {
            db::insert_message(&c, &db::NewMessage { folder_id: folder, account_id: 1, message_id: "<a@x>".into(), remote_uid: uid, subject: "Room".into(), date: 1, ..Default::default() }).unwrap()
        };
        let row = |id: i64| c.query_row("SELECT folder_id, remote_uid, tags FROM messages WHERE id=?1", [id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)));
        let (inbox, all) = (add(1, 7), add(3, 900));
        c.execute("UPDATE messages SET tags='work' WHERE id=?1", [inbox]).unwrap();
        c.execute("UPDATE messages SET tags='work,later' WHERE id=?1", [all]).unwrap();
        super::local_move(&c, inbox, 3).unwrap();
        assert_eq!(row(inbox).unwrap(), (3, 900, "work,later".into()), "the same email, now the one in All Mail");
        assert!(row(all).is_err(), "not listed twice");
        // Undo: the id the interface remembers still works
        super::local_move(&c, inbox, 1).unwrap();
        assert_eq!(row(inbox).unwrap(), (1, 0, "work,later".into()));
        // to the Trash: gone from All Mail at once, as Gmail does
        let all = add(3, 900);
        super::local_move(&c, inbox, 4).unwrap();
        assert!(row(all).is_err());
        assert_eq!(row(inbox).unwrap().0, 4);
    }

    #[test]
    fn signature_pictures_are_left_out_of_files() {
        use super::is_signature_picture as sig;
        assert!(sig("image001.png", "image/png", 5_600));
        assert!(sig("Outlook-x1y2.jpg", "image/jpeg", 12_000));
        assert!(!sig("photo.jpg", "image/jpeg", 1_200_000), "real photos stay");
        assert!(!sig("image001.png", "image/png", 400_000), "a big picture named image001 stays");
        assert!(!sig("contract.pdf", "application/pdf", 2_000), "documents always stay");
    }
}

/// A file shared to Tamurt from another app, ready to attach.
#[derive(serde::Serialize, Debug)]
pub struct SharedFile {
    pub filename: String,
    pub mime: String,
    pub data_b64: String,
    pub size: usize,
}

/// What another app handed to Tamurt, to start a new email with: Android's Share, or an email link.
#[derive(serde::Serialize, Default, Debug)]
pub struct Shared {
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub text: String,
    pub files: Vec<SharedFile>,
    /// files left out (too big or unreadable)
    pub skipped: Vec<String>,
    /// a notification was tapped: show this email instead of starting one
    #[serde(rename = "openMessage")]
    pub open_message: i64,
    /// ... and start an answer to it
    pub reply: bool,
    /// an event reminder was tapped: show the calendar
    #[serde(rename = "openCalendar")]
    pub open_calendar: bool,
    /// a note's reminder was tapped: show that note
    #[serde(rename = "openNote")]
    pub open_note: String,
    /// shared to "Note in Tamurt": it becomes a note, not an email
    pub note: bool,
    /// a widget's button or a shortcut of the icon: "write", "search", "event", "note", "inbox"
    pub go: String,
}

/// Android's Share > Tamurt, and mailto: links on Android and Windows: what came in since the last call, once.
#[tauri::command]
pub fn take_shared() -> R<Option<Shared>> {
    #[cfg(target_os = "android")]
    {
        let Some(json) = crate::android::take_shared()? else { return Ok(None) };
        return Ok(Some(read_shared(&json)));
    }
    #[cfg(not(target_os = "android"))]
    Ok(crate::mailto::take())
}

#[allow(dead_code)]
fn read_shared(json: &str) -> Shared {
    use base64::Engine;
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let strs = |k: &str| v[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).filter(|s| !s.is_empty()).collect::<Vec<_>>();
    let mut out = Shared { go: v["go"].as_str().unwrap_or("").into(), open_note: v["openNote"].as_str().unwrap_or("").into(), note: v["note"].as_bool().unwrap_or(false), to: strs("to"), subject: v["subject"].as_str().unwrap_or("").into(), text: v["text"].as_str().unwrap_or("").into(), open_message: v["openMessage"].as_i64().unwrap_or(0), reply: v["reply"].as_bool().unwrap_or(false), open_calendar: v["openCalendar"].as_bool().unwrap_or(false), ..Default::default() };
    for f in v["files"].as_array().into_iter().flatten() {
        let (path, name) = (f["path"].as_str().unwrap_or(""), f["name"].as_str().unwrap_or("file").to_string());
        match std::fs::read(path) {
            Ok(bytes) if bytes.len() <= 25 * 1024 * 1024 => out.files.push(SharedFile {
                filename: name,
                mime: f["mime"].as_str().filter(|m| !m.is_empty()).unwrap_or("application/octet-stream").into(),
                data_b64: base64::engine::general_purpose::STANDARD.encode(&bytes),
                size: bytes.len(),
            }),
            _ => out.skipped.push(name),
        }
        // the copy was Tamurt's own (in its cache): not needed any more
        let _ = std::fs::remove_file(path);
    }
    out
}

#[cfg(test)]
mod shared_tests {
    #[test]
    fn shared_files_are_read_once() {
        let dir = std::env::temp_dir().join(format!("tamurt-share-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("photo.jpg");
        std::fs::write(&f, b"JPEGDATA").unwrap();
        let json = serde_json::json!({ "to": ["a@b.c", ""], "subject": "Hi", "text": "see this", "files": [
            { "path": f.to_string_lossy(), "name": "photo.jpg", "mime": "image/jpeg" },
            { "path": dir.join("missing.pdf").to_string_lossy(), "name": "missing.pdf", "mime": "" } ] });
        let s = super::read_shared(&json.to_string());
        assert_eq!(s.to, vec!["a@b.c"]);
        assert_eq!((s.files.len(), s.files[0].size, s.files[0].data_b64.as_str()), (1, 8, "SlBFR0RBVEE="));
        assert_eq!(s.skipped, vec!["missing.pdf"]);
        assert!(!f.exists(), "Tamurt's own copy is removed after reading");
    }
}
