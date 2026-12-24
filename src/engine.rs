//! The background mail engine: one worker per IMAP account.
//!
//! Each worker syncs its account, keeps downloading older mail and full messages
//! until the account is complete, then waits on the Inbox with IMAP IDLE so new
//! mail shows up within seconds. A full check of every folder runs on the
//! account's "check every" interval. The interface is told through events:
//! `mail-changed` (reload lists) and `mail-new` (show a notification).

use crate::db;
use crate::net;
use crate::send;
use serde::Serialize;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Changed {
    account_id: i64,
    folder_ids: Vec<i64>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct SyncState {
    account_id: i64,
    /// "syncing", "idle", "error", "offline"
    state: String,
    detail: String,
}

/// Starts the engine. Workers appear for new IMAP accounts and stop for removed ones.
/// Set while the app runs its own mail watch (Android's background check then has nothing to do).
pub static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn start(app: AppHandle, db_path: PathBuf) {
    RUNNING.store(true, Ordering::SeqCst);
    crate::setsync::start(app.clone(), db_path.clone());
    let (app_s, path_s) = (app.clone(), db_path.clone());
    std::thread::spawn(move || match db::open(&path_s).and_then(|c| db::read_smime_again(&c)) {
        Ok(n) if n > 0 => {
            let _ = app_s.emit("mail-changed", serde_json::json!({ "accountId": 0, "folderIds": [] }));
        }
        Ok(_) => {}
        Err(e) => eprintln!("signed emails: {e}"),
    });
    // the computer slept when the clock jumps ahead while this thread waited a few
    // seconds: the connections are dead then, so every account checks again at once
    let app_w = app.clone();
    // and the same when the network changes (another Wi-Fi, back online, mobile data):
    // connections on the old network may be dead without a sign
    std::thread::spawn(move || {
        let mut route = net::local_route();
        loop {
            let before = std::time::SystemTime::now();
            std::thread::sleep(Duration::from_secs(5));
            let gap = std::time::SystemTime::now().duration_since(before).unwrap_or_default();
            let now = net::local_route();
            if gap > Duration::from_secs(25) {
                eprintln!("woke up after {} s: checking mail again", gap.as_secs());
                net::wake_all();
                let _ = app_w.emit("system-woke", gap.as_secs());
            } else if now != route && now.is_some() {
                eprintln!("network changed: checking mail again");
                net::wake_all();
            }
            route = now;
        }
    });
    // synced calendars (Google Calendar, Outlook): every 10 minutes, and soon after waking
    let (app_c, path_c) = (app.clone(), db_path.clone());
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(12));
        if let Ok(c) = db::open(&path_c) {
            let (n, errors) = crate::calsync::sync_all(&c, crate::dav::WEB_AGE);
            errors.iter().for_each(|e| eprintln!("calendar sync: {e}"));
            if n > 0 {
                let _ = app_c.emit("calendar-changed", 0);
            }
        }
        pause(Duration::from_secs(600));
    });
    let running: Arc<Mutex<HashSet<i64>>> = Default::default();
    std::thread::spawn(move || loop {
        if let Ok(c) = db::open(&db_path) {
            if let Ok(accounts) = db::accounts(&c) {
                for a in accounts.into_iter().filter(|a| a.kind == "imap" && !crate::notify::paused(&c, a.id)) {
                    let mut r = running.lock().unwrap_or_else(|e| e.into_inner());
                    if r.insert(a.id) {
                        let (app, path, running) = (app.clone(), db_path.clone(), running.clone());
                        std::thread::spawn(move || {
                            worker(&app, &path, a.id);
                            running.lock().unwrap_or_else(|e| e.into_inner()).remove(&a.id);
                        });
                    }
                }
            }
        }
        // soon after an account was resumed too
        pause(Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(500));
    });
}

fn status(app: &AppHandle, account_id: i64, state: &str, detail: &str) {
    let _ = app.emit("mail-sync", SyncState { account_id, state: state.into(), detail: detail.into() });
}

/// Waits, but stops early when the computer wakes up or mail is asked for.
fn pause(d: Duration) -> bool {
    let generation = net::wake_generation();
    let end = Instant::now() + d;
    while Instant::now() < end {
        if net::wake_generation() != generation {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    false
}

fn worker(app: &AppHandle, db_path: &PathBuf, account_id: i64) {
    let mut failures: u32 = 0;
    let mut last_full;
    // after waking up the network may need a few seconds: retry quickly for a while
    let mut woke: Option<Instant> = None;
    let mut seen_wake = net::wake_generation();
    loop {
        let Ok(c) = db::open(db_path) else { return };
        let Ok(acc) = db::account(&c, account_id) else { return }; // account removed
        if acc.kind != "imap" {
            return;
        }
        if crate::notify::paused(&c, account_id) {
            status(app, account_id, "paused", "");
            return; // the engine starts a new worker when the account is resumed
        }
        if net::wake_generation() != seen_wake {
            seen_wake = net::wake_generation();
            woke = Some(Instant::now());
            failures = 0;
        }
        if db::setting_bool(&c, "app.offline", false) {
            status(app, account_id, "offline", "");
            pause(Duration::from_secs(15));
            continue;
        }
        let every = Duration::from_secs((acc.check_every.max(1) as u64) * 60);
        status(app, account_id, "syncing", "");
        let app2 = app.clone();
        let mut on_folder = |fid: i64| {
            let _ = app2.emit("mail-changed", Changed { account_id, folder_ids: vec![fid] });
        };
        match net::imap_sync_with(&c, &acc, &mut on_folder) {
            Ok(inc) => {
                failures = 0;
                last_full = Instant::now();
                announce(app, &c, &acc, inc.ids);
                if !inc.changed.is_empty() {
                    let _ = app.emit("mail-changed", Changed { account_id, folder_ids: inc.changed });
                }
                if let Some(e) = inc.errors.first() {
                    status(app, account_id, "error", e);
                }
                if inc.more {
                    // older mail still to fetch: keep going, gently
                    pause(Duration::from_secs(1));
                    continue;
                }
            }
            Err(e) => {
                failures += 1;
                status(app, account_id, "error", &e);
                // just woke up: the network is probably still coming back, try again soon;
                // otherwise back off: 1 min, 2 min ... up to 15 min
                let wait = if woke.is_some_and(|w| w.elapsed() < Duration::from_secs(180)) {
                    Duration::from_secs(5)
                } else {
                    Duration::from_secs((30u64 << failures.min(5)).min(900))
                };
                pause(wait);
                continue;
            }
        }
        status(app, account_id, "idle", "");
        // wait for push on the Inbox until the next full check is due
        let left = every.saturating_sub(last_full.elapsed()).max(Duration::from_secs(30));
        let path = db_path.clone();
        let stop = move || {
            db::open(&path)
                .ok()
                .map(|c| db::setting_bool(&c, "app.offline", false) || crate::notify::paused(&c, account_id) || db::account(&c, account_id).is_err())
                .unwrap_or(false)
        };
        match net::imap_idle_inbox(&c, &acc, left, &stop) {
            Ok(true) => {
                // the Inbox changed: show it first, the full round follows
                match net::imap_sync_inbox(&c, &acc) {
                    Ok(inc) => {
                        announce(app, &c, &acc, inc.ids);
                        if !inc.changed.is_empty() {
                            let _ = app.emit("mail-changed", Changed { account_id, folder_ids: inc.changed });
                        }
                    }
                    // still counts as new at the next wait: not again and again without a pause
                    Err(_) => {
                        pause(Duration::from_secs(30));
                    }
                }
            }
            Ok(false) => {}
            Err(e) => {
                // usually a connection that died: connect again soon
                eprintln!("idle {}: {e}", acc.name);
                pause(Duration::from_secs(5));
            }
        }
    }
}

/// Android's periodic background check, with Tamurt closed: each account's Inbox once,
/// filters and junk run, a notification for what's new, and synced calendars brought up
/// to date. Returns how many new emails came in.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn check_once(db_path: &std::path::Path) -> Result<usize, String> {
    if RUNNING.load(Ordering::SeqCst) {
        // Tamurt's engine is in this process but Android had frozen it: the scheduled job has
        // just thawed it, so its connections are stale. Make every account check now and give
        // it time to finish (it posts the notifications itself).
        net::wake_all();
        std::thread::sleep(std::time::Duration::from_secs(25));
        return Ok(0);
    }
    let c = db::open(db_path)?;
    if db::setting_bool(&c, "app.offline", false) {
        return Ok(0);
    }
    let mut fresh = vec![];
    for acc in db::accounts(&c)?.into_iter().filter(|a| a.kind == "imap" && !crate::notify::paused(&c, a.id)) {
        match net::imap_sync_inbox(&c, &acc) {
            Ok(inc) => fresh.extend(incoming(&c, &acc, inc.ids)),
            Err(e) => eprintln!("background check {}: {e}", acc.name),
        }
    }
    crate::tray::announce(&fresh, &crate::notify::choice(&c));
    let _ = crate::calsync::sync_all(&c, crate::dav::WEB_AGE);
    if let Err(e) = crate::setsync::round(&c) {
        eprintln!("settings: {e}");
    }
    Ok(fresh.len())
}

/// Filters and junk checks for new Inbox mail; what's left to tell the person about.
#[cfg(any(target_os = "android", target_os = "ios"))]
fn incoming(c: &rusqlite::Connection, acc: &db::Account, ids: Vec<i64>) -> Vec<send::NewMailItem> {
    let mut fresh = vec![];
    for id in ids {
        let role: String = c
            .query_row("SELECT f.role FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.id=?1", [id], |r| r.get(0))
            .unwrap_or_default();
        if role == "inbox" {
            if let Ok(item) = send::process_incoming(c, acc, id) {
                fresh.push(item);
            }
        }
    }
    fresh
}

/// Runs filters and junk checks on new Inbox mail, then tells the interface (notification).
fn announce(app: &AppHandle, c: &rusqlite::Connection, acc: &db::Account, ids: Vec<i64>) {
    let mut fresh = vec![];
    for id in ids {
        let role: String = c
            .query_row("SELECT f.role FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.id=?1", [id], |r| r.get(0))
            .unwrap_or_default();
        if role == "inbox" {
            if let Ok(item) = send::process_incoming(c, acc, id) {
                fresh.push(item);
            }
        }
    }
    if !fresh.is_empty() {
        // a Windows notification when Tamurt is in the tray or in the background
        crate::tray::notify_new_mail(app, &fresh);
        let _ = app.emit("mail-new", fresh);
    }
}
