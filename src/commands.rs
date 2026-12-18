//! Tauri commands called by the Postwell interface: mail actions.

use crate::db::{self, err, Account, FullMessage, MsgHeader, Record, R};
use crate::{junk, net};
use base64::Engine;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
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
}

#[tauri::command]
pub fn bootstrap(state: State<AppState>) -> R<Boot> {
    let c = conn!(state);
    let mut settings = serde_json::Map::new();
    {
        let mut st = c.prepare("SELECT key,value FROM settings").map_err(err)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
        for r in rows.flatten() {
            if r.0.starts_with("oauth.") && r.0.ends_with("Secret") {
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
        data_dir: state.db_path.parent().map(|p| p.display().to_string()).unwrap_or_default(),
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
    db::headers_where(&c, &format!("folder_id IN ({}) ORDER BY date DESC", id_list(&folder_ids)), &[])
}

#[tauri::command]
pub fn get_message(state: State<AppState>, id: i64) -> R<FullMessage> {
    db::full_message(&*conn!(state), id)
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
pub fn save_attachment(state: State<AppState>, id: i64, open: bool) -> R<String> {
    let c = conn!(state);
    let (name, data): (String, Vec<u8>) = c
        .query_row("SELECT filename,data FROM attachments WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?;
    let dir = downloads_dir();
    std::fs::create_dir_all(&dir).ok();
    let safe: String = name.chars().map(|ch| if "\\/:*?\"<>|".contains(ch) { '_' } else { ch }).collect();
    let p = std::path::Path::new(&safe);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    let mut path = dir.join(&safe);
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    std::fs::write(&path, data).map_err(err)?;
    if open {
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("rundll32").arg("url.dll,FileProtocolHandler").arg(&path).spawn();
        }
    }
    Ok(path.display().to_string())
}

#[tauri::command]
pub fn get_raw(state: State<AppState>, id: i64) -> R<String> {
    let c = conn!(state);
    let raw: Option<Vec<u8>> = c.query_row("SELECT raw FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
    if let Some(r) = raw {
        return Ok(String::from_utf8_lossy(&r).to_string());
    }
    let o = crate::send::outgoing_from_db(&c, id)?;
    let m = crate::send::build_lettre(&o)?;
    Ok(String::from_utf8_lossy(&m.formatted()).to_string())
}

// ---------------------------------------------------------------- flags, tags, moves

fn remote_items(c: &Connection, ids: &[i64]) -> Vec<(i64, String, i64)> {
    let mut out = vec![];
    for id in ids {
        if let Ok(r) = c.query_row(
            "SELECT m.account_id, f.remote_path, m.remote_uid FROM messages m JOIN folders f ON f.id=m.folder_id JOIN accounts a ON a.id=m.account_id WHERE m.id=?1 AND a.kind='imap' AND m.remote_uid>0",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ) {
            out.push(r);
        }
    }
    out
}

fn push_remote(state: &AppState, items: Vec<(i64, String, i64)>, op: &'static str) {
    if items.is_empty() {
        return;
    }
    let path = state.db_path.clone();
    std::thread::spawn(move || {
        let Ok(c) = db::open(&path) else { return };
        let mut by_acc: std::collections::BTreeMap<i64, Vec<(String, i64)>> = Default::default();
        for (a, p, u) in items {
            by_acc.entry(a).or_default().push((p, u));
        }
        for (a, list) in by_acc {
            if let Ok(acc) = db::account(&c, a) {
                let _ = net::imap_push(&c, &acc, &list, op);
            }
        }
    });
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
        c.execute("UPDATE messages SET tags=?2 WHERE id=?1", params![id, list.join(",")]).map_err(err)?;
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
    let target_acc: i64 = c.query_row("SELECT account_id FROM folders WHERE id=?1", [folder_id], |r| r.get(0)).map_err(err)?;
    let mut out = vec![];
    for id in &ids {
        if copy {
            out.push(copy_message_to(&c, *id, folder_id)?);
        } else {
            c.execute("UPDATE messages SET folder_id=?2, account_id=?3, remote_uid=0 WHERE id=?1", params![id, folder_id, target_acc]).map_err(err)?;
            out.push(*id);
        }
    }
    Ok(out)
}

#[tauri::command]
pub fn delete_messages(state: State<AppState>, ids: Vec<i64>, permanent: bool) -> R<()> {
    let c = conn!(state);
    let remote = remote_items(&c, &ids);
    for id in &ids {
        let (acc, role): (i64, String) = c
            .query_row("SELECT m.account_id, f.role FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?;
        if permanent || role == "trash" {
            c.execute("DELETE FROM messages WHERE id=?1", [id]).map_err(err)?;
        } else {
            let trash = db::ensure_role_folder(&c, acc, "trash")?;
            c.execute("UPDATE messages SET folder_id=?2, remote_uid=0 WHERE id=?1", params![id, trash]).map_err(err)?;
        }
    }
    push_remote(&state, remote, "delete");
    Ok(())
}

#[tauri::command]
pub fn archive_messages(state: State<AppState>, ids: Vec<i64>) -> R<()> {
    let c = conn!(state);
    for id in &ids {
        let acc: i64 = c.query_row("SELECT account_id FROM messages WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
        let arch = db::ensure_role_folder(&c, acc, "archive")?;
        c.execute("UPDATE messages SET folder_id=?2, is_read=1 WHERE id=?1", params![id, arch]).map_err(err)?;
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
                c.execute("UPDATE messages SET folder_id=?2 WHERE id=?1", params![id, j]).map_err(err)?;
            }
        } else if move_it && role == "junk" {
            let inbox = db::ensure_role_folder(&c, acc, "inbox")?;
            c.execute("UPDATE messages SET folder_id=?2 WHERE id=?1", params![id, inbox]).map_err(err)?;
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

#[tauri::command]
pub fn create_folder(state: State<AppState>, account_id: i64, parent_id: Option<i64>, name: String) -> R<i64> {
    let c = conn!(state);
    if name.trim().is_empty() {
        return Err("Please enter a folder name".into());
    }
    db::create_folder(&c, account_id, parent_id, name.trim(), "", "")
}

#[tauri::command]
pub fn rename_folder(state: State<AppState>, id: i64, name: String) -> R<()> {
    conn!(state).execute("UPDATE folders SET name=?2 WHERE id=?1", params![id, name.trim()]).map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn move_folder(state: State<AppState>, id: i64, parent_id: Option<i64>) -> R<()> {
    let c = conn!(state);
    let mut p = parent_id;
    while let Some(pid) = p {
        if pid == id {
            return Err("A folder can't be moved into itself".into());
        }
        p = c.query_row("SELECT parent_id FROM folders WHERE id=?1", [pid], |r| r.get(0)).unwrap_or(None);
    }
    c.execute("UPDATE folders SET parent_id=?2 WHERE id=?1", params![id, parent_id]).map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn delete_folder(state: State<AppState>, id: i64) -> R<()> {
    let c = conn!(state);
    let (acc, role): (i64, String) = c.query_row("SELECT account_id, role FROM folders WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    if !role.is_empty() {
        return Err("Special folders can't be deleted".into());
    }
    let trash = db::ensure_role_folder(&c, acc, "trash")?;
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
    collect(&c, id, &mut all);
    c.execute(&format!("UPDATE messages SET folder_id=?1 WHERE folder_id IN ({})", id_list(&all)), [trash]).map_err(err)?;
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
    Ok(hits)
}

// ---------------------------------------------------------------- search

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchQuery {
    text: String,
    fields: Vec<String>,
    folder_ids: Vec<i64>,
    limit: i64,
}

#[tauri::command]
pub fn search_messages(state: State<AppState>, q: SearchQuery) -> R<Vec<MsgHeader>> {
    let c = conn!(state);
    let words: Vec<String> = q.text.split_whitespace().map(|w| format!("%{}%", w.replace(['%', '_'], ""))).collect();
    let fields = if q.fields.is_empty() { vec!["subject".to_string(), "from".into(), "to".into(), "body".into()] } else { q.fields.clone() };
    let cols: Vec<&str> = fields
        .iter()
        .flat_map(|f| match f.as_str() {
            "subject" => vec!["subject"],
            "from" => vec!["from_name", "from_addr"],
            "to" => vec!["to_addrs", "cc_addrs"],
            "body" => vec!["body_text"],
            _ => vec![],
        })
        .collect();
    let mut clauses = vec![];
    let mut p: Vec<String> = vec![];
    for w in &words {
        let mut ors = vec![];
        for col in &cols {
            p.push(w.clone());
            ors.push(format!("{col} LIKE ?{}", p.len()));
        }
        clauses.push(format!("({})", ors.join(" OR ")));
    }
    let mut clause = if clauses.is_empty() { "1=1".to_string() } else { clauses.join(" AND ") };
    if !q.folder_ids.is_empty() {
        clause = format!("{clause} AND folder_id IN ({})", id_list(&q.folder_ids));
    }
    let limit = if q.limit <= 0 { 500 } else { q.limit };
    let refs: Vec<&dyn rusqlite::ToSql> = p.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
    db::headers_where(&c, &format!("{clause} ORDER BY date DESC LIMIT {limit}"), &refs)
}

// ---------------------------------------------------------------- records & settings

#[tauri::command]
pub fn list_records(state: State<AppState>, kind: String) -> R<Vec<Record>> {
    db::records(&*conn!(state), &kind)
}

#[tauri::command]
pub fn save_record(state: State<AppState>, rec: Record) -> R<i64> {
    db::save_record(&*conn!(state), &rec)
}

#[tauri::command]
pub fn delete_record(state: State<AppState>, id: i64) -> R<()> {
    let c = conn!(state);
    let kind: String = c.query_row("SELECT kind FROM records WHERE id=?1", [id], |r| r.get(0)).map_err(err)?;
    c.execute("DELETE FROM records WHERE id=?1", [id]).map_err(err)?;
    match kind.as_str() {
        "book" => {
            c.execute("DELETE FROM records WHERE kind IN ('contact','list') AND parent_id=?1", [id]).map_err(err)?;
        }
        "calendar" => {
            c.execute("DELETE FROM records WHERE kind IN ('event','task') AND parent_id=?1", [id]).map_err(err)?;
        }
        _ => {}
    }
    Ok(())
}

#[tauri::command]
pub fn set_setting(state: State<AppState>, key: String, value: Value) -> R<()> {
    db::set_setting(&*conn!(state), &key, &value)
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
    let dir = downloads_dir();
    std::fs::create_dir_all(&dir).ok();
    let safe: String = name.chars().map(|ch| if "\\/:*?\"<>|".contains(ch) { '_' } else { ch }).collect();
    let path = dir.join(safe);
    std::fs::write(&path, content).map_err(err)?;
    Ok(path.display().to_string())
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
    Ok(())
}
