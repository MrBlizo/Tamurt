//! Updates for the Android app. Tauri's updater is desktop-only, so Tamurt asks
//! GitHub for its latest release, downloads the APK attached to it and hands it to
//! Android's installer, which asks the person to confirm. Android only accepts it
//! when it is signed with the same key as the installed app.

use serde::Serialize;
use tauri::AppHandle;

type R<T> = Result<T, String>;

const LATEST: &str = "https://api.github.com/repos/MrBlizo/Tamurt/releases/latest";

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ApkUpdate {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub notes: String,
}

/// "0.7.10" > "0.7.9"; a leading "v" is ignored.
pub fn newer(candidate: &str, current: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> { v.trim().trim_start_matches('v').split(['.', '-', '+']).map(|p| p.parse().unwrap_or(0)).take(3).collect() };
    let (a, b) = (parts(candidate), parts(current));
    for i in 0..3 {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

/// The APK of a GitHub release answer, if the release is newer than `current`.
pub fn from_release(json: &serde_json::Value, current: &str) -> Option<ApkUpdate> {
    if json["draft"].as_bool() == Some(true) || json["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let version = json["tag_name"].as_str()?.trim_start_matches('v').to_string();
    if !newer(&version, current) {
        return None;
    }
    let asset = json["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with("-android.apk")))?;
    let url = asset["browser_download_url"].as_str()?.to_string();
    if !url.starts_with("https://github.com/MrBlizo/Tamurt/releases/download/") {
        return None;
    }
    Some(ApkUpdate { version, url, size: asset["size"].as_u64().unwrap_or(0), notes: json["body"].as_str().unwrap_or("").to_string() })
}

/// Is there a newer Tamurt for Android? None on desktops (they use Tauri's updater).
#[tauri::command]
pub async fn apk_update_check(app: AppHandle) -> R<Option<ApkUpdate>> {
    if !cfg!(target_os = "android") {
        return Ok(None);
    }
    let current = app.package_info().version.to_string();
    tauri::async_runtime::spawn_blocking(move || latest(&current)).await.map_err(|e| e.to_string())?
}

fn latest(current: &str) -> R<Option<ApkUpdate>> {
    let resp = crate::net::agent()?
        .get(LATEST)
        .set("User-Agent", "Tamurt")
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Couldn't reach GitHub to look for updates: {e}"))?;
    let json: serde_json::Value = resp.into_json().map_err(|e| e.to_string())?;
    Ok(from_release(&json, current))
}

/// Whether to tell about this version now: once, and again each day until it is installed.
pub fn worth_telling(c: &rusqlite::Connection, version: &str, now: i64) -> R<bool> {
    const TOLD: &str = "update.told";
    let told = crate::db::get_setting(c, TOLD).unwrap_or_default();
    if told["version"].as_str() == Some(version) && now - told["at"].as_i64().unwrap_or(0) < 23 * 3_600_000 {
        return Ok(false);
    }
    crate::db::set_setting(c, TOLD, &serde_json::json!({ "version": version, "at": now }))?;
    Ok(true)
}

/// A new version is ready (Windows: downloaded; Android: `url` is its APK): the system's own
/// notification says so.
#[tauri::command]
pub fn update_notice(app: AppHandle, state: tauri::State<crate::commands::AppState>, version: String, url: String) -> R<()> {
    if crate::tray::blocked(&app) {
        return Err("blocked".into());
    }
    if worth_telling(&*state.db.lock().map_err(|e| e.to_string())?, &version, crate::db::now_ms())? {
        crate::tray::notify_update(&app, &version, &url)?;
    }
    Ok(())
}

/// Android's background work, with Tamurt closed: looks for a new version once a day.
#[cfg(target_os = "android")]
pub fn look_once_a_day(path: &std::path::Path) -> R<()> {
    const LOOKED: &str = "update.looked";
    let (c, now) = (crate::db::open(path)?, crate::db::now_ms());
    let last = crate::db::get_setting(&c, LOOKED).and_then(|v| v.as_i64()).unwrap_or(0);
    if now - last < 24 * 3_600_000 || !crate::db::setting_bool(&c, "app.autoUpdate", true) || crate::db::setting_bool(&c, "app.offline", false) {
        return Ok(());
    }
    crate::db::set_setting(&c, LOOKED, &serde_json::json!(now))?;
    if let Some(u) = latest(env!("CARGO_PKG_VERSION"))? {
        if worth_telling(&c, &u.version, now)? {
            crate::android::update_notice(&u.version, &u.url)?;
        }
    }
    Ok(())
}

/// Downloads the new APK (progress as "apk-update-progress" events, 0 to 100),
/// then opens Android's installer for it.
#[tauri::command]
pub async fn apk_update_install(app: AppHandle, url: String) -> R<()> {
    // The browser downloads the APK and Android installs it from there. Tamurt itself
    // doesn't ask for the "install other apps" permission: Play Protect treats unknown
    // apps that hold it as risky and blocks them.
    if !url.starts_with("https://github.com/MrBlizo/Tamurt/releases/download/") || !url.ends_with(".apk") {
        return Err("That isn't a Tamurt download.".into());
    }
    let _ = &app;
    #[cfg(target_os = "android")]
    return crate::android::open_url(&url);
    #[cfg(not(target_os = "android"))]
    Err("Only the Android app installs APK updates.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_version_is_told_once_a_day() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&c).unwrap();
        let h = 3_600_000;
        assert!(worth_telling(&c, "2.0.1", 100 * h).unwrap());
        assert!(!worth_telling(&c, "2.0.1", 106 * h).unwrap(), "the next check stays quiet");
        assert!(worth_telling(&c, "2.0.2", 107 * h).unwrap(), "a newer one is news");
        assert!(worth_telling(&c, "2.0.2", 131 * h).unwrap(), "still not installed a day later");
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("0.7.10", "0.7.9"));
        assert!(newer("v0.8.0", "0.7.9"));
        assert!(!newer("0.7.1", "0.7.1"));
        assert!(!newer("0.6.9", "0.7.0"));
    }

    #[test]
    fn the_apk_of_a_newer_release_is_found() {
        let rel = serde_json::json!({
            "tag_name": "v0.7.2", "draft": false, "prerelease": false, "body": "Notes",
            "assets": [
                {"name": "Tamurt_0.7.2_x64-setup.exe", "browser_download_url": "https://github.com/MrBlizo/Tamurt/releases/download/v0.7.2/Tamurt_0.7.2_x64-setup.exe", "size": 9},
                {"name": "Tamurt-0.7.2-android.apk", "browser_download_url": "https://github.com/MrBlizo/Tamurt/releases/download/v0.7.2/Tamurt-0.7.2-android.apk", "size": 31}
            ]
        });
        let u = from_release(&rel, "0.7.1").unwrap();
        assert_eq!((u.version.as_str(), u.size), ("0.7.2", 31));
        assert!(u.url.ends_with("Tamurt-0.7.2-android.apk"));
        assert!(from_release(&rel, "0.7.2").is_none(), "not newer");
        let mut no_apk = rel.clone();
        no_apk["assets"] = serde_json::json!([]);
        assert!(from_release(&no_apk, "0.7.1").is_none(), "no APK yet");
        let mut elsewhere = rel.clone();
        elsewhere["assets"][1]["browser_download_url"] = serde_json::json!("https://example.com/Tamurt-0.7.2-android.apk");
        assert!(from_release(&elsewhere, "0.7.1").is_none(), "only GitHub downloads of Tamurt");
    }
}
