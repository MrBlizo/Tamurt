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
    let check = MenuItem::with_id(app, "check", "Check for new mail", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Tamurt", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &write, &check, &sep, &quit])?;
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

/// New mail while the window is hidden or in the background: a Windows notification
/// (the window shows its own alert when it is in front).
pub fn notify_new_mail(app: &AppHandle, items: &[NewMailItem]) {
    let visible = app
        .get_webview_window("main")
        .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false) && w.is_focused().unwrap_or(false))
        .unwrap_or(false);
    if visible {
        return;
    }
    let (alert, primary_only) = app
        .try_state::<AppState>()
        .and_then(|s| s.db.lock().ok().map(|c| (db::setting_bool(&c, "notify.alert", true), db::setting_bool(&c, "notify.primaryOnly", true))))
        .unwrap_or((true, true));
    if !alert {
        return;
    }
    let shown: Vec<&NewMailItem> = items
        .iter()
        .filter(|m| !m.junk && !m.muted && (!primary_only || m.category.is_empty() || m.category == "primary" || m.category == "focused"))
        .collect();
    let (title, body) = match shown.as_slice() {
        [] => return,
        [m] => (m.from.clone(), format!("{}\n{}", m.subject, m.snippet.chars().take(120).collect::<String>())),
        many => (
            format!("{} new emails", many.len()),
            many.iter().take(4).map(|m| format!("{}: {}", m.from, m.subject)).collect::<Vec<_>>().join("\n"),
        ),
    };
    let _ = app.notification().builder().title(title).body(body).show();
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
