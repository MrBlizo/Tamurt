//! Which new mail is announced, how, and what its notification's buttons do.
//!
//! The rules (alerts on, real mail only, quiet hours, paused accounts, a sound per account) are
//! decided here once, when an email comes in, so the window's own alert, Windows' notification
//! and Android's all agree. The buttons (Archive, Mark as read, and on Android a typed reply)
//! work without opening Tamurt.

use crate::db::{self, err, R};
use crate::send::{self, NewMailItem};
use chrono::{Datelike, NaiveDateTime, Timelike};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

/// One of the account's own choices, kept in the setting "account.prefs": {"3": {"paused": true}}.
pub fn account_pref(c: &Connection, account_id: i64, key: &str) -> Value {
    db::get_setting(c, "account.prefs").map(|v| v[account_id.to_string()][key].clone()).unwrap_or(Value::Null)
}

/// Paused: Tamurt doesn't check the account or announce its mail. What it has stays readable.
pub fn paused(c: &Connection, account_id: i64) -> bool {
    account_pref(c, account_id, "paused").as_bool().unwrap_or(false)
}

fn minutes(v: &Value) -> Option<u32> {
    let (h, m) = v.as_str()?.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Whether `t` falls in the quiet hours {"on", "from": "22:00", "to": "07:00", "days": [0..6]}.
/// Days are the ones a quiet time starts on (0 = Sunday), so Friday 22:00 to 07:00 ends on
/// Saturday morning. The same time twice means the whole day.
pub fn quiet_at(q: &Value, t: NaiveDateTime) -> bool {
    if !q["on"].as_bool().unwrap_or(false) {
        return false;
    }
    let (from, to) = (minutes(&q["from"]).unwrap_or(22 * 60), minutes(&q["to"]).unwrap_or(7 * 60));
    let now = t.hour() * 60 + t.minute();
    let today = t.weekday().num_days_from_sunday() as i64;
    let on = |day: i64| q["days"].as_array().is_none_or(|a| a.iter().any(|d| d.as_i64() == Some(day)));
    let yesterday = (today + 6) % 7;
    if from == to {
        return on(today);
    }
    if from < to {
        return on(today) && now >= from && now < to;
    }
    (on(today) && now >= from) || (on(yesterday) && now < to)
}

fn is_favorite(c: &Connection, address: &str) -> bool {
    db::records(c, "contact")
        .unwrap_or_default()
        .iter()
        .any(|r| r.data["favorite"].as_bool() == Some(true) && r.data["email"].as_str().is_some_and(|e| e.eq_ignore_ascii_case(address)))
}

/// Whether an email from `address` arrives without a sound or an alert, and its account's sound.
pub fn how(c: &Connection, account_id: i64, address: &str, now: NaiveDateTime) -> (bool, String) {
    let sound = account_pref(c, account_id, "sound").as_str().unwrap_or("default").to_string();
    if paused(c, account_id) || account_pref(c, account_id, "alerts").as_bool() == Some(false) {
        return (true, sound);
    }
    let q = db::get_setting(c, "notify.quiet").unwrap_or(Value::Null);
    let quiet = quiet_at(&q, now) && !(q["favorites"].as_bool().unwrap_or(true) && is_favorite(c, address));
    (quiet, sound)
}

/// What the person chose for alerts, read once per batch of new mail.
pub struct Choice {
    pub alert: bool,
    pub primary_only: bool,
    pub preview: bool,
    pub sound: bool,
}

pub fn choice(c: &Connection) -> Choice {
    Choice {
        alert: db::setting_bool(c, "notify.alert", true),
        primary_only: db::setting_bool(c, "notify.primaryOnly", true),
        preview: db::setting_bool(c, "notify.showPreview", true),
        sound: db::setting_bool(c, "notify.sound", false),
    }
}

/// The new emails to announce.
pub fn chosen<'a>(items: &'a [NewMailItem], ch: &Choice) -> Vec<&'a NewMailItem> {
    if !ch.alert {
        return vec![];
    }
    items
        .iter()
        .filter(|m| !m.junk && !m.muted && !m.silent && (!ch.primary_only || matches!(m.category.as_str(), "" | "primary" | "focused" | "updates")))
        .collect()
}

/// Title and text for one email.
pub fn text_of(m: &NewMailItem, ch: &Choice) -> (String, String) {
    if ch.preview {
        let s: String = m.snippet.chars().take(120).collect();
        (m.from.clone(), if s.is_empty() { m.subject.clone() } else { format!("{}\n{s}", m.subject) })
    } else {
        ("New email".into(), "Open Tamurt to read it".into())
    }
}

/// A button of a notification: "read", "archive" or "reply" (with what was typed).
/// Returns the account it was for.
pub fn act(c: &Connection, id: i64, what: &str, text: &str) -> R<i64> {
    let account: Option<i64> = c.query_row("SELECT account_id FROM messages WHERE id=?1", [id], |r| r.get(0)).optional().map_err(err)?;
    let account = account.ok_or("That email isn't here any more: it was moved or deleted on another device.")?;
    match what {
        "read" => mark_read(c, id)?,
        "archive" => {
            mark_read(c, id)?;
            crate::commands::move_everywhere(c, &[id], db::ensure_role_folder(c, account, "archive")?)?;
        }
        "reply" => {
            let m = quick_reply(c, id, text)?;
            // the Outbox keeps it until the server has it, so no signal is no loss
            send::queue(c, &m, db::now_ms(), false)?;
            mark_read(c, id)?;
        }
        other => return Err(format!("Unknown notification button: {other}")),
    }
    Ok(account)
}

/// The same with Tamurt closed (Android): stays until the mail servers have the change.
/// Android may run a button twice (at once, and again from its own queue), so each press has a
/// token, and its work is done once.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn act_and_wait(path: &std::path::Path, id: i64, what: &str, text: &str, token: &str) -> R<()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let c = db::open(path)?;
    let account = {
        let _one = ONE.lock().map_err(err)?;
        if first_time(&c, token)? { act(&c, id, what, text)? } else { 0 }
    };
    if what == "reply" {
        for (_, _, r) in send::send_due(&c)? {
            r.map_err(|e| format!("Your reply waits in the Outbox and Tamurt will try again: {e}"))?;
        }
    }
    crate::commands::server_queue_wait(std::time::Duration::from_secs(90));
    // Tamurt may be open behind the notification shade
    if let Some(app) = crate::app_handle() {
        use tauri::Emitter;
        let _ = app.emit("mail-changed", serde_json::json!({ "accountId": account, "folderIds": [] }));
    }
    Ok(())
}

/// Remembers the last presses; false when this one was done already.
fn first_time(c: &Connection, token: &str) -> R<bool> {
    let mut done: Vec<String> = db::get_setting(c, "notify.pressed").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    if token.is_empty() {
        return Ok(true);
    }
    if done.iter().any(|t| t == token) {
        return Ok(false);
    }
    done.push(token.to_string());
    let from = done.len().saturating_sub(40);
    db::set_setting(c, "notify.pressed", &serde_json::json!(done[from..]))?;
    Ok(true)
}

fn mark_read(c: &Connection, id: i64) -> R<()> {
    c.execute("UPDATE messages SET is_read=1 WHERE id=?1", [id]).map_err(err)?;
    crate::commands::flag_everywhere(c, &[id], "read");
    Ok(())
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A short reply typed in a notification: to the sender, in the same conversation, with the
/// email it answers quoted below as plain text.
pub fn quick_reply(c: &Connection, id: i64, text: &str) -> R<send::Compose> {
    if text.trim().is_empty() {
        return Err("The reply was empty, so nothing was sent.".into());
    }
    let m = db::full_message(c, id)?;
    let acc = db::account(c, m.header.account_id)?;
    let ids = db::records(c, "identity")?;
    let mine: Vec<_> = ids.iter().filter(|r| r.parent_id == acc.id).collect();
    // answer from the address it was sent to, when that is one of yours
    let sent_to = format!("{} {}", m.header.to, m.header.cc).to_lowercase();
    let who = mine
        .iter()
        .find(|r| r.data["email"].as_str().is_some_and(|e| !e.is_empty() && sent_to.contains(&e.to_lowercase())))
        .or_else(|| mine.iter().find(|r| r.data["isDefault"].as_bool() == Some(true)))
        .or_else(|| mine.first());
    let (from_name, from_addr) = who
        .map(|r| (r.data["name"].as_str().unwrap_or("").to_string(), r.data["email"].as_str().unwrap_or("").to_string()))
        .filter(|(_, e)| !e.is_empty())
        .unwrap_or((acc.full_name.clone(), acc.email.clone()));
    let to = if m.reply_to.trim().is_empty() {
        if m.header.from_name.is_empty() { m.header.from_addr.clone() } else { format!("{} <{}>", m.header.from_name, m.header.from_addr) }
    } else {
        m.reply_to.clone()
    };
    let when = chrono::TimeZone::timestamp_millis_opt(&chrono::Local, m.header.date).single().map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
    let who_wrote = if m.header.from_name.is_empty() { &m.header.from_addr } else { &m.header.from_name };
    let quote = html_escape(m.body_text.trim()).replace('\n', "<br>");
    let body = html_escape(text.trim()).replace('\n', "<br>");
    let subject = if db::is_reply_subject(&m.header.subject) { m.header.subject.clone() } else { format!("Re: {}", m.header.subject) };
    Ok(send::Compose {
        account_id: acc.id,
        from_name,
        from_addr,
        to: send::split_addrs(&to),
        subject,
        is_html: true,
        body_html: format!("<p>{body}</p><div>On {when}, {} wrote:</div><blockquote type=\"cite\">{quote}</blockquote>", html_escape(who_wrote)),
        in_reply_to: m.header.message_id.clone(),
        references: format!("{} {}", m.refs, m.header.message_id).trim().to_string(),
        priority: 3,
        reply_of_id: Some(id),
        ..Default::default()
    })
}

/// Pauses an account or starts it again (Settings > Accounts, and the folder list's menu).
#[tauri::command]
pub fn pause_account(state: tauri::State<crate::commands::AppState>, id: i64, paused: bool) -> R<Value> {
    let c = state.db.lock().map_err(err)?;
    let v = set_pref(&c, id, "paused", Value::Bool(paused))?;
    drop(c);
    crate::net::wake_all();
    Ok(v)
}

pub fn set_pref(c: &Connection, id: i64, key: &str, value: Value) -> R<Value> {
    let mut all = db::get_setting(c, "account.prefs").filter(|v| v.is_object()).unwrap_or_else(|| serde_json::json!({}));
    let one = &mut all[id.to_string()];
    if !one.is_object() {
        *one = serde_json::json!({});
    }
    one[key] = value;
    db::set_setting(c, "account.prefs", &all)?;
    Ok(all)
}

// ---------------------------------------------------------------- Windows

/// Windows' own notification for one email, with Archive and Mark as read on it. Clicking it
/// opens the email; Reply opens Tamurt with the answer started.
#[cfg(windows)]
pub fn windows_toast(app: &tauri::AppHandle, m: &NewMailItem, ch: &Choice) -> Result<(), String> {
    use tauri::{Emitter, Manager};
    use tauri_winrt_notification::{Sound, Toast};
    let (title, body) = text_of(m, ch);
    let mut lines = body.splitn(2, '\n');
    let sound = match m.sound.as_str() {
        _ if !ch.sound => None,
        "none" => None,
        "chime" => Some(Sound::IM),
        "bell" => Some(Sound::Reminder),
        "drop" => Some(Sound::SMS),
        "soft" => Some(Sound::Mail),
        _ => Some(Sound::Default),
    };
    let (handle, id, folder) = (app.clone(), m.id, m.folder_id);
    let mut t = Toast::new(&app_id(app)).title(&title).text1(lines.next().unwrap_or("")).text2(lines.next().unwrap_or("")).sound(sound);
    toasts_shown();
    if ch.preview {
        t = t.add_button("Reply", "reply").add_button("Archive", "archive").add_button("Mark as read", "read");
    }
    t.on_activated(move |button| {
        let what = button.unwrap_or_default();
        match what.as_str() {
            "read" | "archive" => {
                stay_away();
                let h = handle.clone();
                std::thread::spawn(move || {
                    let Some(path) = h.try_state::<crate::commands::AppState>().map(|s| s.db_path.clone()) else { return };
                    match db::open(&path).and_then(|c| act(&c, id, &what, "")) {
                        Ok(account) => {
                            let _ = h.emit("mail-changed", serde_json::json!({ "accountId": account, "folderIds": [] }));
                        }
                        Err(e) => eprintln!("notification button: {e}"),
                    }
                });
            }
            _ => {
                crate::tray::show(&handle);
                let _ = handle.emit("notification-open", serde_json::json!({ "id": id, "folderId": folder, "reply": what == "reply" }));
            }
        }
        Ok(())
    })
    .show()
    .map_err(|e| e.to_string())
}

/// Many new emails at once: one notification that opens Tamurt.
#[cfg(windows)]
pub fn windows_summary(app: &tauri::AppHandle, title: &str, body: &str, sound: bool) -> Result<(), String> {
    use tauri_winrt_notification::{Sound, Toast};
    let handle = app.clone();
    toasts_shown();
    Toast::new(&app_id(app))
        .title(title)
        .text1(body)
        .sound(sound.then_some(Sound::Default))
        .on_activated(move |_| {
            crate::tray::show(&handle);
            Ok(())
        })
        .show()
        .map_err(|e| e.to_string())
}

/// A new version was downloaded: restart now, or later. The window does the work, because it
/// knows whether an email is being written.
#[cfg(windows)]
pub fn windows_update(app: &tauri::AppHandle, version: &str) -> Result<(), String> {
    use tauri::Emitter;
    use tauri_winrt_notification::Toast;
    let handle = app.clone();
    toasts_shown();
    Toast::new(&app_id(app))
        .title(&format!("Tamurt {version} is ready"))
        .text1("Restart Tamurt to use it. This takes a few seconds.")
        .sound(None)
        .add_button("Restart now", "restart")
        .add_button("Later", "later")
        .on_activated(move |button| {
            match button.as_deref() {
                Some("later") => stay_away(),
                what => {
                    crate::tray::show(&handle);
                    let _ = handle.emit(if what == Some("restart") { "update-install" } else { "open-updates" }, ());
                }
            }
            Ok(())
        })
        .show()
        .map_err(|e| e.to_string())
}

/// Whether Tamurt's notifications are switched off in Windows Settings.
#[cfg(windows)]
pub fn windows_blocked(app: &tauri::AppHandle) -> bool {
    use windows::core::HSTRING;
    use windows::UI::Notifications::{NotificationSetting, ToastNotificationManager};
    // an error means that Windows doesn't know Tamurt yet: it hasn't shown a notification
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id(app))).and_then(|n| n.Setting()).is_ok_and(|s| s != NotificationSetting::Enabled)
}

/// A reminder, with a sound: an event that is about to start, or a sent email that nobody has
/// answered. It stays on the screen until a button or its close button is pressed, as Windows
/// does for calendars.
#[cfg(windows)]
pub fn windows_reminder(app: &tauri::AppHandle, d: &crate::remind::Due, text: &str, sound: bool) -> Result<(), String> {
    use tauri::{Emitter, Manager};
    use windows::core::{IInspectable, Interface, HSTRING};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};
    let safe = |s: &str| html_escape(&s.chars().filter(|c| !c.is_control()).collect::<String>());
    let audio = if sound { "<audio src=\"ms-winsoundevent:Notification.Reminder\"/>" } else { "<audio silent=\"true\"/>" };
    let actions: String = crate::remind::buttons(d).iter().map(|(label, _, what)| format!("<action content=\"{label}\" arguments=\"{what}\"/>")).collect();
    let xml = format!(
        "<toast scenario=\"reminder\" launch=\"open\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual>{audio}<actions>{actions}</actions></toast>",
        safe(&d.title),
        safe(text)
    );
    let post = || -> windows::core::Result<()> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml.as_str()))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        toast.SetTag(&HSTRING::from(toast_tag(&d.key)))?;
        toast.SetGroup(&HSTRING::from(REMINDERS))?;
        let (handle, d) = (app.clone(), d.clone());
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
            let what = args.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok()).and_then(|a| a.Arguments().ok()).map(|s| s.to_string()).unwrap_or_default();
            if matches!(what.as_str(), "" | "open" | "reply") {
                crate::tray::show(&handle);
                let _ = match (d.kind, d.mail) {
                    ("note", _) => handle.emit("open-note", d.note.clone()),
                    ("morning", _) => handle.emit("open-today", ()),
                    ("mail", 0) => handle.emit("open-waiting", ()),
                    ("mail", id) => handle.emit("notification-open", serde_json::json!({ "id": id, "folderId": d.folder_id, "reply": what == "reply" })),
                    _ => handle.emit("open-calendar", ()),
                };
                return Ok(());
            }
            stay_away();
            let (h, d) = (handle.clone(), d.clone());
            std::thread::spawn(move || {
                if what == "join" {
                    if let Err(e) = crate::commands::open_external(d.join.clone()) {
                        eprintln!("join: {e}");
                    }
                }
                let Some(path) = h.try_state::<crate::commands::AppState>().map(|s| s.db_path.clone()) else { return };
                if let Err(e) = db::open(&path).and_then(|c| crate::remind::act(&c, Some(&h), &d.key, &what)) {
                    eprintln!("reminder button: {e}");
                }
            });
            Ok(())
        }))?;
        toasts_shown();
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id(app)))?.Show(&toast)
    };
    post().map_err(|e| e.to_string())
}

#[cfg(windows)]
const REMINDERS: &str = "reminders";

/// Windows allows 64 characters for the name of a notification.
#[cfg(windows)]
fn toast_tag(key: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(key.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// Takes a reminder's notification away: it was answered in Tamurt's window.
#[cfg(windows)]
pub fn windows_reminder_done(app: &tauri::AppHandle, key: &str) {
    use windows::core::HSTRING;
    use windows::UI::Notifications::ToastNotificationManager;
    let gone = || -> windows::core::Result<()> {
        ToastNotificationManager::History()?.RemoveGroupedTagWithId(&HSTRING::from(toast_tag(key)), &HSTRING::from(REMINDERS), &HSTRING::from(app_id(app)))
    };
    if let Err(e) = gone() {
        eprintln!("reminder: {e}");
    }
}

// Pressing a button of a notification also starts the packaged app a second time (Windows does
// that for every app from the Store). That start must not bring the window up, so buttons that
// do their work in the background leave a note for the single-instance handler (lib.rs).
#[cfg(windows)]
static AWAY_UNTIL: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
#[cfg(windows)]
static SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(windows)]
fn stay_away() {
    AWAY_UNTIL.store(db::now_ms() + 5000, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(windows)]
fn toasts_shown() {
    SHOWN.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Brings the window up for a second start of Tamurt, unless a notification's button caused it.
#[cfg(desktop)]
pub fn second_start(app: &tauri::AppHandle) {
    #[cfg(windows)]
    if SHOWN.load(std::sync::atomic::Ordering::SeqCst) {
        let app = app.clone();
        std::thread::spawn(move || {
            // the button's own message can come a moment after the second start
            std::thread::sleep(std::time::Duration::from_millis(400));
            if db::now_ms() > AWAY_UNTIL.load(std::sync::atomic::Ordering::SeqCst) {
                let h = app.clone();
                let _ = app.run_on_main_thread(move || crate::tray::show(&h));
            }
        });
        return;
    }
    crate::tray::show(app);
}

/// The name Windows knows Tamurt by: the Store package's own, or the installer's.
#[cfg(windows)]
fn app_id(app: &tauri::AppHandle) -> String {
    use windows::Win32::Storage::Packaging::Appx::GetCurrentApplicationUserModelId;
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    // SAFETY: the buffer and its length are ours and stay alive for the call
    let r = unsafe { GetCurrentApplicationUserModelId(&mut len, Some(windows::core::PWSTR(buf.as_mut_ptr()))) };
    if r.0 == 0 && len > 1 {
        return String::from_utf16_lossy(&buf[..len as usize - 1]);
    }
    app.config().identifier.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use serde_json::json;

    fn at(day: u32, h: u32, m: u32) -> NaiveDateTime {
        // 20 December 2026 is a Sunday
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap().and_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn quiet_hours_cross_midnight_and_keep_their_days() {
        let q = json!({ "on": true, "from": "22:00", "to": "07:00", "days": [1, 2, 3, 4, 5] });
        assert!(quiet_at(&q, at(21, 23, 0)), "Monday night");
        assert!(quiet_at(&q, at(22, 6, 59)), "Tuesday before seven");
        assert!(!quiet_at(&q, at(22, 7, 0)), "seven o'clock ends it");
        assert!(!quiet_at(&q, at(21, 6, 0)), "Monday morning belongs to Sunday night, which isn't chosen");
        assert!(quiet_at(&q, at(26, 6, 0)), "Saturday morning belongs to Friday night");
        assert!(!quiet_at(&q, at(26, 23, 0)), "Saturday night isn't chosen");
        let day = json!({ "on": true, "from": "12:00", "to": "14:00" });
        assert!(quiet_at(&day, at(20, 13, 0)) && !quiet_at(&day, at(20, 14, 0)));
        assert!(!quiet_at(&json!({ "on": false, "from": "00:00", "to": "00:00" }), at(20, 13, 0)), "switched off");
        assert!(quiet_at(&json!({ "on": true, "from": "00:00", "to": "00:00" }), at(20, 13, 0)), "all day");
        assert!(!quiet_at(&Value::Null, at(20, 23, 0)), "never set");
    }

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,email,full_name,kind) VALUES(2,'Work','me@work.example','Me','imap')", []).unwrap();
        c.execute("INSERT INTO folders(id,account_id,name,role) VALUES(10,2,'Inbox','inbox')", []).unwrap();
        c.execute(
            "INSERT INTO messages(id,folder_id,account_id,message_id,refs,subject,from_name,from_addr,to_addrs,body_text,date) VALUES(5,10,2,'<b@x>','<a@x>','Lunch?','Ana','ana@x.example','me@work.example','Noon at <the> café?',1000)",
            [],
        )
        .unwrap();
        c
    }

    #[test]
    fn quiet_paused_and_own_sound() {
        let c = db();
        let night = at(21, 23, 0);
        assert_eq!(how(&c, 2, "ana@x.example", night), (false, "default".into()));
        db::set_setting(&c, "notify.quiet", &json!({ "on": true, "from": "22:00", "to": "07:00" })).unwrap();
        set_pref(&c, 2, "sound", json!("bell")).unwrap();
        assert_eq!(how(&c, 2, "ana@x.example", night), (true, "bell".into()));
        db::save_record(&c, &db::Record { id: 0, kind: "contact".into(), parent_id: 0, data: json!({ "email": "Ana@x.example", "favorite": true }) }).unwrap();
        assert!(!how(&c, 2, "ana@x.example", night).0, "favorites get through");
        db::set_setting(&c, "notify.quiet", &json!({ "on": true, "from": "22:00", "to": "07:00", "favorites": false })).unwrap();
        assert!(how(&c, 2, "ana@x.example", night).0);
        assert!(!paused(&c, 2));
        set_pref(&c, 2, "paused", json!(true)).unwrap();
        assert!(paused(&c, 2) && !paused(&c, 3), "only that account");
        assert_eq!(account_pref(&c, 2, "sound"), json!("bell"), "the other choice stays");
        assert!(how(&c, 2, "ana@x.example", at(21, 12, 0)).0, "a paused account is silent at any time");
    }

    #[test]
    fn only_what_should_be_heard_is_announced() {
        let item = |cat: &str, silent: bool, junk: bool| NewMailItem { category: cat.into(), silent, junk, from: "Ana".into(), subject: "Hi".into(), snippet: "Text".into(), ..Default::default() };
        let items = [item("primary", false, false), item("promotions", false, false), item("", true, false), item("", false, true)];
        let mut ch = Choice { alert: true, primary_only: true, preview: true, sound: false };
        assert_eq!(chosen(&items, &ch).len(), 1);
        ch.primary_only = false;
        assert_eq!(chosen(&items, &ch).len(), 2);
        assert_eq!(text_of(&items[0], &ch), ("Ana".into(), "Hi\nText".into()));
        ch.preview = false;
        assert!(!format!("{:?}", text_of(&items[0], &ch)).contains("Hi"), "no preview: nothing of the email shows");
        ch.alert = false;
        assert!(chosen(&items, &ch).is_empty());
    }

    #[test]
    fn a_typed_reply_joins_the_conversation() {
        let c = db();
        assert_eq!(act(&c, 5, "reply", "Yes, <see> you\nthere").unwrap(), 2);
        let (meta, subject, to): (String, String, String) = c
            .query_row("SELECT compose_meta, subject, to_addrs FROM messages WHERE folder_id IN (SELECT id FROM folders WHERE role='outbox')", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!((subject.as_str(), to.as_str()), ("Re: Lunch?", "Ana <ana@x.example>"));
        let m: send::Compose = serde_json::from_str(&meta).unwrap();
        assert_eq!((m.in_reply_to.as_str(), m.references.as_str(), m.from_addr.as_str()), ("<b@x>", "<a@x> <b@x>", "me@work.example"));
        assert!(m.body_html.contains("Yes, &lt;see&gt; you<br>there") && m.body_html.contains("Noon at &lt;the&gt; café?"));
        let read: i64 = c.query_row("SELECT is_read FROM messages WHERE id=5", [], |r| r.get(0)).unwrap();
        assert_eq!(read, 1);
        assert!(act(&c, 5, "reply", "  ").is_err(), "an empty reply isn't sent");
        assert!(act(&c, 99, "read", "").is_err(), "an email that is gone says so");
    }

    #[test]
    fn archive_from_the_notification() {
        let c = db();
        act(&c, 5, "archive", "").unwrap();
        let (role, read): (String, i64) = c.query_row("SELECT f.role, m.is_read FROM messages m JOIN folders f ON f.id=m.folder_id WHERE m.id=5", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((role.as_str(), read), ("archive", 1));
    }
}
