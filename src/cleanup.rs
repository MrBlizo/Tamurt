//! Emails that are there twice, and folders saved as files that every mail program can read.

use crate::db::{self, err, R};
use crate::{net, saves, AppState};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, State};

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Copies {
    /// the one that stays
    pub keep: i64,
    pub extra: Vec<i64>,
    pub folder_id: i64,
    pub from: String,
    pub subject: String,
    pub date: i64,
    pub size: i64,
}

/// The same email more than once in the same folder. (Gmail shows one email in several folders:
/// that is one email, not two.)
pub fn duplicates(c: &Connection) -> R<Vec<Copies>> {
    let mut st = c
        .prepare(
            "SELECT m.id, m.folder_id, m.message_id, m.from_addr, CASE WHEN m.from_name<>'' THEN m.from_name ELSE m.from_addr END, m.subject, m.date, m.size
             FROM messages m JOIN folders f ON f.id=m.folder_id
             WHERE f.role NOT IN ('trash','junk','outbox','drafts') AND m.snooze_until<?1 AND (m.message_id<>'' OR m.size>0)
             ORDER BY m.folder_id, m.date DESC, (m.pinned<>0) DESC, m.starred DESC, (m.tags<>'') DESC, (m.replied OR m.forwarded) DESC, m.body_state DESC, m.is_read DESC, m.id",
        )
        .map_err(err)?;
    type Key = (i64, String, String, String, i64, i64);
    let mut groups: std::collections::HashMap<Key, usize> = Default::default();
    let mut out: Vec<Copies> = vec![];
    let rows = st
        .query_map([crate::setsync::HIDDEN], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, i64>(6)?, r.get::<_, i64>(7)?)))
        .map_err(err)?;
    for (id, folder, mid, addr, from, subject, date, size) in rows.flatten() {
        // Tamurt gives an email without a number one of its own, a different one each time
        let mid = if mid.ends_with("@tamurt.local>") { String::new() } else { mid };
        // without a number of its own, an email must also have the same length
        let key = (folder, mid.clone(), addr.to_lowercase(), subject.clone(), date, if mid.is_empty() { size } else { 0 });
        match groups.get(&key) {
            Some(i) => {
                out[*i].extra.push(id);
                out[*i].size += size;
            }
            None => {
                groups.insert(key, out.len());
                out.push(Copies { keep: id, extra: vec![], folder_id: folder, from, subject, date, size: 0 });
            }
        }
    }
    out.retain(|c| !c.extra.is_empty());
    out.sort_by_key(|c| -c.date);
    Ok(out)
}

// ---------------------------------------------------------------- folders as files

static STOP: AtomicBool = AtomicBool::new(false);

/// One email in an mbox file: a line that starts it, the email with its own "From " lines marked, an empty line.
fn to_mbox(w: &mut dyn Write, from: &str, date: i64, raw: &[u8]) -> std::io::Result<()> {
    let at = chrono::DateTime::from_timestamp_millis(date).unwrap_or_default();
    let who: String = from.chars().filter(|c| !c.is_whitespace()).collect();
    writeln!(w, "From {} {}", if who.is_empty() { "MAILER-DAEMON" } else { &who }, at.format("%a %b %e %H:%M:%S %Y"))?;
    for l in raw.split_inclusive(|b| *b == b'\n') {
        let l = l.strip_suffix(b"\n").unwrap_or(l);
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        let arrows = l.iter().take_while(|b| **b == b'>').count();
        if l[arrows..].starts_with(b"From ") {
            w.write_all(b">")?;
        }
        w.write_all(l)?;
        w.write_all(b"\n")?;
    }
    w.write_all(b"\n")
}

fn plain_name(s: &str, n: usize) -> String {
    let t: String = s.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).take(n).collect();
    t.trim().trim_end_matches('.').to_string()
}

struct Mail {
    id: i64,
    uid: i64,
    size: i64,
    from: String,
    subject: String,
    date: i64,
    here: bool,
}

/// Hands over every email of a folder, oldest first. What isn't on this device is read from the
/// server without keeping it.
fn each(c: &Connection, folder: i64, told: &mut dyn FnMut(), f: &mut dyn FnMut(&Mail, &[u8]) -> R<()>) -> R<()> {
    let (acc, path): (i64, String) = c.query_row("SELECT account_id, remote_path FROM folders WHERE id=?1", [folder], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
    let list: Vec<Mail> = {
        let mut st = c.prepare("SELECT id, remote_uid, size, from_addr, subject, date, body_state<>0 FROM messages WHERE folder_id=?1 AND snooze_until<?2 ORDER BY date, id").map_err(err)?;
        let v = st.query_map(params![folder, crate::setsync::HIDDEN], |r| Ok(Mail { id: r.get(0)?, uid: r.get(1)?, size: r.get(2)?, from: r.get(3)?, subject: r.get(4)?, date: r.get(5)?, here: r.get(6)? })).map_err(err)?.flatten().collect();
        v
    };
    let mut session = None;
    let mut i = 0;
    while i < list.len() {
        if STOP.load(Ordering::Relaxed) {
            return Err("stopped".into());
        }
        if list[i].here || list[i].uid <= 0 {
            f(&list[i], &crate::commands::raw_of(c, list[i].id)?)?;
            told();
            i += 1;
            continue;
        }
        // a handful at a time, but not more than the memory likes
        let (mut n, mut bytes) = (0, 0);
        while i + n < list.len() && n < 25 && !list[i + n].here && list[i + n].uid > 0 && (n == 0 || bytes + list[i + n].size < 20_000_000) {
            bytes += list[i + n].size;
            n += 1;
        }
        let part = &list[i..i + n];
        if session.is_none() {
            let a = db::account(c, acc)?;
            if crate::graphmail::is_graph(&a) {
                for m in part {
                    if let Some(b) = crate::graphmail::raw(c, &a, m.uid)? {
                        f(m, &b)?;
                    }
                    told();
                }
                i += n;
                continue;
            }
            let mut s = net::imap_connect(c, &a)?;
            s.select(&path).map_err(err)?;
            session = Some(s);
        }
        let set = part.iter().map(|m| m.uid.to_string()).collect::<Vec<_>>().join(",");
        let got = session.as_mut().ok_or("No connection.")?.uid_fetch(&set, "(UID BODY.PEEK[])").map_err(err)?;
        for m in part {
            // gone from the server in the meantime: it is not in the file then
            if let Some(b) = got.iter().find(|g| g.uid.map(|u| u as i64) == Some(m.uid)).and_then(|g| g.body()) {
                f(m, b)?;
            }
            told();
        }
        i += n;
    }
    if let Some(mut s) = session {
        let _ = s.logout();
    }
    Ok(())
}

/// Writes the folders into one file: an .mbox for one folder, a .zip with an .mbox or the .eml files
/// of each for several. Returns how many emails it holds.
pub fn export(c: &Connection, folders: &[(i64, String)], single: bool, out: &std::path::Path, told: &mut dyn FnMut()) -> R<usize> {
    let mut n = 0;
    let mut w = BufWriter::with_capacity(1 << 20, std::fs::File::create(out).map_err(err)?);
    if folders.len() == 1 && !single {
        each(c, folders[0].0, told, &mut |m, raw| {
            n += 1;
            to_mbox(&mut w, &m.from, m.date, raw).map_err(err)
        })?;
        w.flush().map_err(err)?;
        return Ok(n);
    }
    let mut z = zip::ZipWriter::new(w);
    let how = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    for (id, name) in folders {
        if single {
            let mut seen = 0;
            each(c, *id, told, &mut |m, raw| {
                n += 1;
                seen += 1;
                let day = chrono::DateTime::from_timestamp_millis(m.date).unwrap_or_default().format("%Y-%m-%d");
                z.start_file(format!("{name}/{day} {} ({seen}).eml", { let s = plain_name(&m.subject, 80); if s.is_empty() { "no subject".into() } else { s } }), how).map_err(err)?;
                z.write_all(raw).map_err(err)
            })?;
        } else {
            z.start_file(format!("{name}.mbox"), how).map_err(err)?;
            each(c, *id, told, &mut |m, raw| {
                n += 1;
                to_mbox(&mut z, &m.from, m.date, raw).map_err(err)
            })?;
        }
    }
    z.finish().map_err(err)?.flush().map_err(err)?;
    Ok(n)
}

/// A folder's name with the ones it lies in, as it reads in a list of files.
fn long_name(c: &Connection, id: i64) -> String {
    let (mut at, mut out) = (Some(id), vec![]);
    while let Some(i) = at.filter(|_| out.len() < 8) {
        let Ok((n, p)) = c.query_row("SELECT name, parent_id FROM folders WHERE id=?1", [i], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?))) else { break };
        out.push(plain_name(&n, 60));
        at = p;
    }
    out.reverse();
    out.join(" - ")
}

#[tauri::command(async)]
pub fn find_duplicates(state: State<AppState>) -> R<Vec<Copies>> {
    duplicates(&db::open(&state.db_path)?)
}

#[tauri::command]
pub fn export_stop() {
    STOP.store(true, Ordering::Relaxed);
}

/// `single`: every email as a file of its own.
#[tauri::command]
pub async fn export_folders(app: AppHandle, state: State<'_, AppState>, ids: Vec<i64>, single: bool) -> R<(String, usize)> {
    let path = state.db_path.clone();
    crate::send::blocking(move || {
        STOP.store(false, Ordering::Relaxed);
        let c = db::open(&path)?;
        let mut names = std::collections::HashSet::new();
        let folders: Vec<(i64, String)> = ids
            .iter()
            .map(|id| {
                let n = long_name(&c, *id);
                let mut one = n.clone();
                let mut k = 2;
                while !names.insert(one.to_lowercase()) {
                    one = format!("{n} ({k})");
                    k += 1;
                }
                (*id, one)
            })
            .collect();
        let first = folders.first().ok_or("Choose a folder.")?.1.clone();
        let all: i64 = c.query_row(&format!("SELECT COUNT(*) FROM messages WHERE folder_id IN ({})", ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")), [], |r| r.get(0)).map_err(err)?;
        let (name, mime) = if folders.len() == 1 && !single { (format!("{first}.mbox"), "application/mbox") } else { (format!("{}.zip", if folders.len() == 1 { first } else { "Tamurt folders".into() }), "application/zip") };
        let mut done = 0;
        saves::save_written(&name, mime, &mut |p| {
            export(&c, &folders, single, p, &mut || {
                done += 1;
                if done % 10 == 0 || done == all {
                    let _ = app.emit("export-progress", serde_json::json!({ "done": done, "all": all }));
                }
            })
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::NewMessage;

    fn store() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,email,kind) VALUES (1,'A','a@x.org','imap')", []).unwrap();
        for (id, n, role) in [(1, "Inbox", "inbox"), (2, "Work", ""), (3, "Trash", "trash")] {
            c.execute("INSERT INTO folders(id,account_id,name,role,remote_path) VALUES (?1,1,?2,?3,'')", params![id, n, role]).unwrap();
        }
        c
    }

    fn put(c: &Connection, folder: i64, mid: &str, subject: &str, date: i64, raw: Option<&str>) -> i64 {
        db::insert_message(c, &NewMessage { folder_id: folder, account_id: 1, message_id: mid.into(), from_addr: "s@x.org".into(), subject: subject.into(), date, body_text: "hello".into(), raw: raw.map(|r| r.as_bytes().to_vec()), ..Default::default() }).unwrap()
    }

    #[test]
    fn copies_are_found_and_the_best_one_stays() {
        let c = store();
        let a = put(&c, 1, "<1>", "One", 1000, None);
        let b = put(&c, 1, "<1>", "One", 1000, None);
        let d = put(&c, 1, "<1>", "One", 1000, None);
        c.execute("UPDATE messages SET starred=1 WHERE id=?1", [b]).unwrap();
        put(&c, 2, "<1>", "One", 1000, None); // in another folder: on purpose
        put(&c, 3, "<2>", "Two", 1, None);
        put(&c, 3, "<2>", "Two", 1, None); // the Trash doesn't matter
        put(&c, 1, "<3>", "Three", 5, None);
        put(&c, 1, "<3>", "Other words", 5, None); // a careless program used the number twice
        let (e, f) = (put(&c, 1, "", "No number", 7, None), put(&c, 1, "", "No number", 7, None));
        let g = put(&c, 1, "", "No number", 7, None);
        c.execute("UPDATE messages SET size=999 WHERE id=?1", [g]).unwrap();
        let v = duplicates(&c).unwrap();
        assert_eq!(v.iter().map(|x| (x.keep, x.extra.clone())).collect::<Vec<_>>(), vec![(b, vec![a, d]), (e, vec![f])]);
    }

    #[test]
    fn a_folder_becomes_a_file_others_can_read() {
        let c = store();
        put(&c, 1, "<1>", "One: a/b", 1_798_000_000_000, Some("From: s@x.org\r\nSubject: One\r\n\r\nHi\r\nFrom here on\r\n>From there\r\nend"));
        put(&c, 1, "<2>", "Two", 1_798_000_100_000, Some("Subject: Two\n\nx\n"));
        put(&c, 2, "<3>", "", 1, None);
        let dir = std::env::temp_dir().join(format!("tamurt-export-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut told = 0;
        assert_eq!(export(&c, &[(1, "Inbox".into())], false, &dir.join("a.mbox"), &mut || told += 1).unwrap(), 2);
        assert_eq!(told, 2);
        let t = std::fs::read_to_string(dir.join("a.mbox")).unwrap();
        assert!(t.starts_with("From s@x.org Wed Dec 23 04:26:40 2026\nFrom: s@x.org\nSubject: One\n\nHi\n>From here on\n>>From there\nend\n\nFrom s@x.org "), "{t}");
        let both = [(1, "Inbox".to_string()), (2, "Work".to_string())];
        assert_eq!(export(&c, &both, true, &dir.join("b.zip"), &mut || {}).unwrap(), 3);
        let mut z = zip::ZipArchive::new(std::fs::File::open(dir.join("b.zip")).unwrap()).unwrap();
        let mut names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
        names.sort();
        assert_eq!(names, ["Inbox/2026-12-23 One_ a_b (1).eml", "Inbox/2026-12-23 Two (2).eml", "Work/1970-01-01 no subject (1).eml"]);
        assert_eq!(export(&c, &both, false, &dir.join("c.zip"), &mut || {}).unwrap(), 3);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The emails that aren't on this device come from the server, and don't stay here.
    #[test]
    fn older_mail_comes_from_the_server() {
        let Ok(v) = std::env::var("TAMURT_TEST_IMAP") else { return };
        let (host, port) = v.rsplit_once(':').unwrap();
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,email,kind,in_host,in_port,in_security,username,password,auth) VALUES(5,'S',?1,'imap',?2,?3,'none',?1,'secret','password')", params![format!("export-{}@test.example", rand::random::<u32>()), host, port.parse::<i64>().unwrap()]).unwrap();
        let acc = db::account(&c, 5).unwrap();
        db::ensure_role_folder(&c, 5, "inbox").unwrap();
        let mut s = net::imap_connect(&c, &acc).unwrap();
        for i in 0..60 {
            s.append("INBOX", format!("From: a@x.org\r\nSubject: Old {i}\r\nMessage-ID: <e{i}@x>\r\nDate: Mon, 5 Jan 2026 10:00:{:02} +0000\r\n\r\nText {i}\r\n", i % 60).as_bytes()).finish().unwrap();
        }
        net::imap_sync(&c, &acc).unwrap();
        let inbox: i64 = c.query_row("SELECT id FROM folders WHERE role='inbox'", [], |r| r.get(0)).unwrap();
        c.execute("UPDATE messages SET body_state=0, raw=NULL WHERE id%3<>0", []).unwrap();
        let before: i64 = c.query_row("SELECT COUNT(*) FROM messages WHERE raw IS NULL", [], |r| r.get(0)).unwrap();
        let f = std::env::temp_dir().join(format!("tamurt-export-{}.mbox", rand::random::<u32>()));
        assert_eq!(export(&c, &[(inbox, "Inbox".into())], false, &f, &mut || {}).unwrap(), 60);
        let t = std::fs::read_to_string(&f).unwrap();
        let order: Vec<usize> = (0..60).map(|i| t.find(&format!("\nText {i}\n")).unwrap()).collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "oldest first");
        assert_eq!(c.query_row("SELECT COUNT(*) FROM messages WHERE raw IS NULL", [], |r| r.get::<_, i64>(0)).unwrap(), before);
        std::fs::remove_file(f).unwrap();
    }
}
