//! Phones have no notification-area icon: these stand in for tray.rs.

use crate::commands::AppState;
use crate::db;
use crate::send::NewMailItem;
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

pub fn show(_app: &AppHandle) {}

pub fn close_to_tray(_app: &AppHandle) -> bool {
    false
}

pub fn build(_app: &AppHandle) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub fn set_tray_unread(_unread: i64) {}

/// A phone notification for new mail (Primary/Focused only when that's chosen).
pub fn notify_new_mail(app: &AppHandle, items: &[NewMailItem]) {
    let settings = app
        .try_state::<AppState>()
        .and_then(|s| s.db.lock().ok().map(|c| (db::setting_bool(&c, "notify.alert", true), db::setting_bool(&c, "notify.primaryOnly", true))))
        .unwrap_or((true, true));
    if let Some((title, body)) = message(items, settings) {
        #[cfg(target_os = "android")]
        {
            // posted by Tamurt's own Kotlin code, so it works with the window closed too
            if crate::android::notify(&title, &body).is_ok() {
                return;
            }
        }
        let _ = app.notification().builder().title(title).body(body).show();
    }
}

/// The notification for new mail: one email shows who and what; several, a short list.
/// None when notifications are off or nothing qualifies (junk, other tabs).
pub fn message(items: &[NewMailItem], (alert, primary_only): (bool, bool)) -> Option<(String, String)> {
    if !alert {
        return None;
    }
    let shown: Vec<&NewMailItem> = items
        .iter()
        .filter(|m| !m.junk && !m.muted && (!primary_only || m.category.is_empty() || m.category == "primary" || m.category == "focused"))
        .collect();
    Some(match shown.as_slice() {
        [] => return None,
        [m] => (m.from.clone(), m.subject.clone()),
        many => (format!("{} new emails", many.len()), many.iter().take(4).map(|m| format!("{}: {}", m.from, m.subject)).collect::<Vec<_>>().join("\n")),
    })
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
