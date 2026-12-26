//! Tamurt in the notification area (system tray): it keeps running when the window
//! is closed, starts there with Windows, and says when new mail arrives.

use crate::commands::AppState;
use crate::db;
use crate::send::NewMailItem;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Tamurt", true, None::<&str>)?;
    let write = MenuItem::with_id(app, "write", "Write a new email", true, None::<&str>)?;
    let note = MenuItem::with_id(app, "note", "Quick note", true, None::<&str>)?;
    let check = MenuItem::with_id(app, "check", "Check for new mail", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Tamurt", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &write, &note, &check, &sep, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Tamurt")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "open" => show(app),
            "write" => {
                show(app);
                let _ = app.emit("tray-write", ());
            }
            "note" => {
                // a small window of its own: the main one stays where it is
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = crate::own_windows::open_own_window(app, "Quick note".into(), serde_json::json!({ "kind": "note" })).await {
                        eprintln!("quick note: {e}");
                    }
                });
            }
            "check" => {
                crate::net::wake_all();
                let _ = app.emit("tray-check", ());
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Brings the window back from the tray (or from the taskbar).
pub fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Whether closing the window keeps Tamurt running in the tray (on unless turned off).
pub fn close_to_tray(app: &AppHandle) -> bool {
    // without a tray icon, hiding the window would leave no way back
    if app.tray_by_id("main").is_none() {
        return false;
    }
    app.try_state::<AppState>()
        .and_then(|s| s.db.lock().ok().map(|c| db::setting_bool(&c, "app.closeToTray", true)))
        .unwrap_or(true)
}

/// The tray's tooltip shows how many emails are unread in the Inboxes.
#[tauri::command]
pub fn set_tray_unread(app: AppHandle, unread: i64) {
    if let Some(t) = app.tray_by_id("main") {
        let tip = match unread {
            0 => "Tamurt".to_string(),
            1 => "Tamurt: 1 unread email".to_string(),
            n => format!("Tamurt: {n} unread emails"),
        };
        let _ = t.set_tooltip(Some(tip));
    }
}

/// Reminders as notifications of the system with a sound, whether the window is open or not.
pub fn remind(app: &AppHandle, list: &[crate::remind::Due], now: i64, sound: bool) {
    for d in list {
        let text = crate::remind::line(d, now);
        #[cfg(windows)]
        if crate::notify::windows_reminder(app, d, &text, sound).is_ok() {
            continue;
        }
        let mut n = app.notification().builder().title(&d.title).body(text);
        if sound {
            n = n.sound("Default");
        }
        let _ = n.show();
    }
}

/// Whether the system hides Tamurt's notifications (switched off in Windows' settings).
pub fn blocked(app: &AppHandle) -> bool {
    #[cfg(windows)]
    return crate::notify::windows_blocked(app);
    #[cfg(not(windows))]
    {
        let _ = app;
        false
    }
}

/// New mail, always as the system's own notification, whether the window is open or not.
pub fn notify_new_mail(app: &AppHandle, items: &[NewMailItem]) {
    let Some(ch) = app.try_state::<AppState>().and_then(|s| s.db.lock().ok().map(|c| crate::notify::choice(&c))) else { return };
    let shown = crate::notify::chosen(items, &ch);
    if shown.is_empty() {
        return;
    }
    // a few emails: one notification each, with buttons
    #[cfg(windows)]
    if shown.len() <= 3 && shown.iter().all(|m| crate::notify::windows_toast(app, m, &ch).is_ok()) {
        return;
    }
    let (title, body) = match shown.as_slice() {
        [m] => crate::notify::text_of(m, &ch),
        many if ch.preview => (
            format!("{} new emails", many.len()),
            many.iter().take(4).map(|m| format!("{}: {}", m.from, m.subject)).collect::<Vec<_>>().join("\n"),
        ),
        many => (format!("{} new emails", many.len()), "Open Tamurt to read them".into()),
    };
    #[cfg(windows)]
    if crate::notify::windows_summary(app, &title, &body, ch.sound).is_ok() {
        return;
    }
    let mut n = app.notification().builder().title(title).body(body);
    if ch.sound {
        n = n.sound("Default");
    }
    let _ = n.show();
}

/// A new version was downloaded and waits for a restart.
pub fn notify_update(app: &AppHandle, version: &str, _url: &str) -> Result<(), String> {
    #[cfg(windows)]
    return crate::notify::windows_update(app, version);
    #[cfg(not(windows))]
    app.notification().builder().title(format!("Tamurt {version} is ready")).body("Restart Tamurt to use it.").show().map_err(|e| e.to_string())
}

/// Phones only (a background service on Android); desktops keep running in the tray.
#[tauri::command]
pub fn set_background_checks(on: bool) -> Result<(), String> {
    let _ = on;
    Ok(())
}

/// Android only (see tray_mobile.rs); nothing to do on Windows.
#[tauri::command]
pub fn set_instant_mail(on: bool) -> Result<(), String> {
    let _ = on;
    Ok(())
}

/// Android only (see tray_mobile.rs); nothing to do on Windows.
#[tauri::command]
pub fn open_android_settings(which: String) -> Result<(), String> {
    let _ = which;
    Ok(())
}
