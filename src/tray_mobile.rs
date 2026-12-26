//! Phones have no notification-area icon: these stand in for tray.rs.

use crate::commands::AppState;
use crate::send::NewMailItem;
use tauri::{AppHandle, Manager};

pub fn show(_app: &AppHandle) {}

pub fn close_to_tray(_app: &AppHandle) -> bool {
    false
}

pub fn build(_app: &AppHandle) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub fn set_tray_unread(_unread: i64) {}

/// Phone notifications for new mail (Primary/Focused only when that's chosen).
pub fn notify_new_mail(app: &AppHandle, items: &[NewMailItem]) {
    if let Some(ch) = app.try_state::<AppState>().and_then(|s| s.db.lock().ok().map(|c| crate::notify::choice(&c))) {
        announce(items, &ch);
    }
}

/// One notification per email, posted by Tamurt's own Kotlin code, so it works with the
/// window closed too. Android stacks them, and each has Reply, Archive and Mark as read.
pub fn announce(items: &[NewMailItem], ch: &crate::notify::Choice) {
    let shown = crate::notify::chosen(items, ch);
    #[cfg(target_os = "android")]
    for m in shown.iter().rev().take(8).rev() {
        let (title, body) = crate::notify::text_of(m, ch);
        if let Err(e) = crate::android::notify(m, &title, &body, ch.preview) {
            eprintln!("notification: {e}");
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = shown;
}

/// Event reminders, each with a notification of its own and a sound, also while Tamurt is open.
pub fn remind(_app: &AppHandle, list: &[crate::remind::Due], now: i64, sound: bool) {
    #[cfg(target_os = "android")]
    for d in list {
        if let Err(e) = crate::android::remind(d, &crate::remind::line(d, now), sound) {
            eprintln!("reminder: {e}");
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = (list, now, sound);
}

/// A new version is out; its button fetches it.
pub fn notify_update(_app: &AppHandle, version: &str, url: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return crate::android::update_notice(version, url);
    #[cfg(not(target_os = "android"))]
    {
        let _ = (version, url);
        Ok(())
    }
}

/// Whether the phone hides Tamurt's notifications.
pub fn blocked(_app: &AppHandle) -> bool {
    #[cfg(target_os = "android")]
    return !crate::android::notifications_on();
    #[cfg(not(target_os = "android"))]
    false
}

/// Settings > "Keep checking for new mail when Tamurt is closed".
#[tauri::command]
pub fn set_background_checks(on: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return crate::android::set_background(on);
    #[cfg(not(target_os = "android"))]
    {
        let _ = on;
        Ok(())
    }
}

/// Settings > "Instant new mail": keep the connection open with Tamurt closed (Android).
#[tauri::command]
pub fn set_instant_mail(on: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return crate::android::set_instant(on);
    #[cfg(not(target_os = "android"))]
    {
        let _ = on;
        Ok(())
    }
}

/// Opens Android's settings for Tamurt's connection notice ("notice") or battery use ("battery").
#[tauri::command]
pub fn open_android_settings(which: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return crate::android::open_settings(&which);
    #[cfg(not(target_os = "android"))]
    {
        let _ = which;
        Ok(())
    }
}
