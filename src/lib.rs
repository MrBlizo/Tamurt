//! Tamurt - mail, contacts, calendar and tasks. By MrBlizo.
//!
//! The whole app; `main.rs` starts it on desktops and Tauri starts `run` on Android.

/// True in the Microsoft Store package (built with TAMURT_STORE set): no GitHub updates, and
/// Windows' own Startup apps setting instead of Tamurt's startup switch.
pub const STORE_BUILD: bool = option_env!("TAMURT_STORE").is_some();

mod category;
mod commands;
mod db;
mod e2e;
mod engine;
mod files;
#[cfg(desktop)]
mod tray;
#[cfg(mobile)]
#[path = "tray_mobile.rs"]
mod tray;
mod hello;
mod focused;
mod graphmail;
mod pst;
mod movein;
mod calsync;
mod acctsync;
mod apk_update;
#[cfg(target_os = "android")]
mod android;
mod filters;
mod junk;
mod net;
mod notes;
mod notify;
mod mailto;
mod providers;
mod invite;
mod meet;
mod ical;
mod vcard;
mod dav;
mod series;
mod autoreply;
mod setsync;
mod tnef;
mod checks;
#[cfg(test)]
mod speed;
mod cleanup;
mod search;
mod everyday;
mod remind;
mod own_windows;
mod saves;
mod vault;
mod waiting;
mod watch;
#[cfg(desktop)]
mod selftest;
mod zones;
mod secrets;
mod openpgp;
mod smime;
mod send;
mod tbimport;
mod unsub;
mod scheduler;
#[cfg(test)]
mod server_tests;
#[cfg(test)]
mod graph_tests;
mod shot;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod widgets;

use commands::AppState;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

#[tauri::command]
fn frontend_ready(state: tauri::State<AppState>) {
    if let Ok(mut r) = state.ready.lock() {
        *r = true;
    }
}

/// Tamurt was first released as Postwell (0.1.0). On the first start after the rename,
/// copy that database across so accounts and mail carry over. The old copy is left in place.
fn bring_over_postwell_data(dir: &std::path::Path, db_path: &std::path::Path) {
    if db_path.exists() {
        return;
    }
    let Some(old_dir) = dir.parent().map(|p| p.join("com.mrblizo.postwell")) else { return };
    let old = old_dir.join("postwell.sqlite");
    if !old.exists() {
        return;
    }
    for suffix in ["", "-wal", "-shm"] {
        let from = old_dir.join(format!("postwell.sqlite{suffix}"));
        if from.exists() {
            let to = dir.join(format!("tamurt.sqlite{suffix}"));
            if let Err(e) = std::fs::copy(&from, &to) {
                eprintln!("Tamurt: could not copy {} from Postwell: {e}", from.display());
            }
        }
    }
}

static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

/// The running app, for code that Android calls without one; None when only a background job runs.
pub(crate) fn app_handle() -> Option<&'static tauri::AppHandle> {
    APP.get()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut args: Vec<String> = std::env::args().collect();
    // an email link comes from a web page: whatever stands beside it is not a start option
    if mailto::receive(&args) {
        args.truncate(1);
    }
    let screenshot: Option<PathBuf> = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1))
        .map(|p| {
            let p = PathBuf::from(p);
            if p.is_absolute() { p } else { std::env::current_dir().unwrap_or_default().join(p) }
        });

    // started by Windows at sign-in: open minimised
    let minimized = args.iter().any(|a| a == "--minimized");

    #[cfg(desktop)]
    let self_test: Option<std::path::PathBuf> = args.iter().position(|a| a == "--self-test").and_then(|i| args.get(i + 1)).map(Into::into);

    let open_on_start: Option<String> = args.iter().position(|a| a == "--open").and_then(|i| args.get(i + 1)).cloned();

    #[allow(unused_mut)]
    let mut app_builder = tauri::Builder::default();
    // one Tamurt at a time: starting it again brings the running one forward (from the tray too)
    #[cfg(desktop)]
    if screenshot.is_none() && std::env::var("TAMURT_E2E_PORT").is_err() {
        app_builder = app_builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // an email link clicked in a browser arrives here when Tamurt already runs
            if mailto::receive(&args) {
                let _ = tauri::Emitter::emit(app, "mail-link", ());
            }
            if !args.iter().any(|a| a == "--minimized") {
                notify::second_start(app);
            }
        }));
    }
    #[cfg(desktop)]
    {
        app_builder = app_builder
            .plugin(tauri_plugin_process::init())
            .plugin(tauri_plugin_dialog::init())
            .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--minimized"])));
    }
    #[cfg(windows)]
    {
        app_builder = app_builder.register_uri_scheme_protocol("tamurt-print", |_, req| own_windows::page(&req));
    }
    app_builder
        .plugin(tauri_plugin_notification::init())
        // closing the window keeps Tamurt in the notification area (unless turned off)
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" && tray::close_to_tray(window.app_handle()) {
                    api.prevent_close();
                    let _ = window.hide();
                }
                #[cfg(desktop)]
                if window.label().starts_with("own-") && own_windows::ask_before_close(window) {
                    api.prevent_close();
                }
            }
            if let tauri::WindowEvent::Destroyed = event {
                own_windows::closed(window.label());
            }
        })
        .setup(move |app| {
            let _ = APP.set(app.handle().clone());
            // the Microsoft Store build is updated by the Store, never from GitHub
            #[cfg(desktop)]
            if !STORE_BUILD {
                app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            }
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let db_path = dir.join("tamurt.sqlite");
            vault::mend(&db_path);
            bring_over_postwell_data(&dir, &db_path);
            vault::prepare(&db_path);
            let conn = db::open(&db_path)?;
            #[cfg(target_os = "android")]
            if let Err(e) = android::remember_db_path(&db_path) {
                eprintln!("background check setup: {e}");
            }
            db::migrate(&conn)?;
            if let Err(e) = secrets::migrate_plaintext(&conn) {
                eprintln!("Tamurt: could not encrypt saved passwords yet: {e}");
            }
            if let Err(e) = db::remove_demo_data(&conn) {
                eprintln!("Tamurt: could not remove sample data: {e}");
            }
            db::ensure_defaults(&conn)?;
            // 0.6.2 regroups conversations once more, now also by subject (Gmail accounts then follow Gmail)
            if db::get_setting(&conn, "app.threadsRepaired2").is_none() {
                if let Err(e) = db::repair_threads(&conn) {
                    eprintln!("threads: {e}");
                }
                let _ = db::set_setting(&conn, "app.threadsRepaired2", &serde_json::json!(true));
            }
            if db::get_setting(&conn, "app.junkReset").is_none() {
                match junk::reset_and_restore(&conn) {
                    Ok(n) => eprintln!("junk filter reset, {n} messages back in the Inbox"),
                    Err(e) => eprintln!("junk reset: {e}"),
                }
                let _ = db::set_setting(&conn, "app.junkReset", &serde_json::json!(true));
            }
            if let Err(e) = smime::load(&conn) {
                eprintln!("certificates: {e}");
            }
            if let Err(e) = openpgp::load(&conn) {
                eprintln!("openpgp keys: {e}");
            }
            if db::get_setting(&conn, "app.unsubBackfill").is_none() {
                let _ = unsub::backfill(&conn);
                let _ = db::set_setting(&conn, "app.unsubBackfill", &serde_json::json!(true));
            }
            if let Err(e) = category::backfill(&conn) {
                eprintln!("categories: {e}");
            }
            if let Err(e) = notes::move_in(&conn).and_then(|_| notes::sweep(&conn, db::now_ms())) {
                eprintln!("notes: {e}");
            }
            db::local_account_id(&conn)?;
            if screenshot.is_none() {
                engine::start(app.handle().clone(), db_path.clone());
                scheduler::start(app.handle().clone(), db_path.clone());
                search::start(db_path.clone());
                #[cfg(feature = "e2e")]
                e2e::start(app.handle().clone());
            }
            app.manage(AppState { db: Mutex::new(conn), db_path, screenshot: screenshot.clone(), open_on_start: open_on_start.clone(), ready: Mutex::new(false) });

            #[allow(unused_mut)]
            let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()));
            #[cfg(desktop)]
            {
                builder = builder
                    .title("Tamurt")
                    .inner_size(1360.0, 860.0)
                    .min_inner_size(900.0, 600.0)
                    // Windows' own handling of dropped files would switch off every drag in the page
                    .disable_drag_drop_handler()
                    .additional_browser_args(own_windows::BROWSER_ARGS);
            }
            #[cfg(desktop)]
            if screenshot.is_some() {
                builder = builder.focused(false);
                #[cfg(windows)]
                {
                    builder = builder.always_on_bottom(true);
                }
            }
            // started with Windows: straight to the notification area (or minimised without it)
            let to_tray = minimized && screenshot.is_none() && db::open(&app.state::<AppState>().db_path).map(|c| db::setting_bool(&c, "app.closeToTray", true)).unwrap_or(true);
            #[cfg(desktop)]
            if to_tray {
                builder = builder.visible(false);
            }
            let window = builder.build()?;
            #[cfg(desktop)]
            if minimized && !to_tray {
                let _ = window.minimize();
            }
            #[cfg(mobile)]
            let _ = to_tray;
            if screenshot.is_none() {
                // never let a missing tray (some Linux desktops) stop Tamurt from opening
                let handle = app.handle().clone();
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tray::build(&handle))) {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => eprintln!("tray: {e}"),
                    Err(_) => eprintln!("tray: not available on this desktop"),
                }
            }

            #[cfg(desktop)]
            if let Some(dir) = self_test.clone() {
                selftest::run(app.handle().clone(), dir);
            }
            if let Some(out) = screenshot.clone() {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    let start = Instant::now();
                    // wait for the interface to say it has drawn (about 120 frames after data loaded)
                    loop {
                        let ready = handle.state::<AppState>().ready.lock().map(|r| *r).unwrap_or(false);
                        if ready || start.elapsed() > Duration::from_secs(40) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    std::thread::sleep(Duration::from_millis(600));
                    shot::capture(&window, out, handle.clone());
                    // safety net: never hang forever
                    std::thread::sleep(Duration::from_secs(30));
                    handle.exit(2);
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            frontend_ready,
            e2e::e2e_result,
            commands::bootstrap,
            commands::phone_state,
            commands::list_folders,
            commands::thunderbird_scan,
            commands::smime_list,
            commands::smime_import,
            commands::smime_delete,
            commands::pgp_list,
            commands::list_conversations,
            commands::snooze,
            commands::list_snoozed,
            commands::unsubscribe,
            commands::mark_unsubscribed,
            commands::list_subscriptions,
            commands::messages_from,
            commands::list_attachments,
            commands::set_app_pin,
            commands::check_app_pin,
            send::cancel_send,
            send::wake_mail,
            tray::set_tray_unread,
            tray::set_background_checks,
            tray::set_instant_mail,
            tray::open_android_settings,
            apk_update::apk_update_check,
            apk_update::update_notice,
            apk_update::apk_update_install,
            hello::hello_available,
            hello::hello_verify,
            send::focused_on,
            movein::movein_nearby,
            movein::movein_pick,
            movein::movein_look,
            movein::movein_run,
            movein::movein_stop,
            send::add_shared_mailbox,
            send::company_people,
            send::focused_off,
            send::calendar_sync_on,
            commands::take_shared,
            widgets::add_widget,
            notify::pause_account,
            commands::find_message,
            cleanup::find_duplicates,
            cleanup::export_folders,
            cleanup::export_stop,
            notes::notes_list,
            notes::note_save,
            notes::notes_erase,
            notes::note_pic_add,
            notes::note_pic,
            notes::note_mail,
            setsync::sync_state,
            setsync::sync_code,
            setsync::sync_begin,
            setsync::sync_end,
            setsync::sync_now,
            setsync::all_settings,
            autoreply::autoreply_read,
            autoreply::autoreply_write,
            autoreply::autoreply_running,
            send::send_personal,
            send::cancel_personal,
            commands::change_series,
            commands::series_master,
            commands::import_calendar,
            commands::export_calendar,
            send::dav_add,
            send::dav_change,
            send::web_calendar_add,
            mailto::default_mail_app,
            mailto::open_default_apps,
            send::calendar_sync_off,
            send::calendar_sync_now,
            commands::pgp_generate,
            commands::pgp_import,
            commands::pgp_export,
            commands::pgp_delete,
            commands::pgp_status,
            commands::thunderbird_import,
            commands::list_accounts,
            commands::list_messages,
            commands::get_message,
            commands::peek_message,
            commands::files_not_here,
            commands::download_emails,
            commands::get_attachment,
            files::read_sheet,
            files::table_file,
            files::read_email_file,
            invite::read_invite,
            invite::invite_answer,
            meet::save_meeting,
            meet::change_meeting,
            meet::guest_times,
            commands::save_attachment,
            commands::get_raw,
            commands::set_flag,
            commands::set_priority,
            commands::mark_folder_read,
            commands::set_tags,
            commands::move_messages,
            commands::delete_messages,
            commands::archive_messages,
            commands::mark_junk,
            commands::run_junk_controls,
            commands::reset_junk_training,
            commands::empty_folder,
            commands::compact_folders,
            commands::create_folder,
            commands::rename_folder,
            commands::move_folder,
            commands::delete_folder,
            commands::set_folder_favorite,
            commands::run_filters,
            commands::search_messages,
            commands::search_waiting,
            own_windows::open_own_window,
            own_windows::own_window_content,
            own_windows::close_own_window,
            own_windows::title_own_window,
            own_windows::show_main,
            own_windows::save_pdf,
            vault::vault_state,
            vault::vault_news,
            vault::vault_set,
            vault::vault_forget,
            vault::vault_cancel,
            own_windows::drafts_open,
            vault::restart_app,
            vault::backup_make,
            vault::backup_pick,
            vault::backup_read,
            vault::backup_restore,
            vault::move_code,
            vault::move_read,
            everyday::set_pinned,
            remind::reminders_due,
            waiting::waiting_list,
            waiting::waiting_set,
            remind::notification_test,
            remind::open_notification_settings,
            everyday::set_muted,
            everyday::block_sender,
            everyday::unblock_sender,
            everyday::person_card,
            everyday::space_report,
            everyday::sender_emails,
            everyday::free_space,
            commands::search_server,
            commands::list_records,
            commands::save_record,
            commands::delete_record,
            commands::set_setting,
            commands::import_eml,
            commands::write_text_file,
            commands::open_external,
            commands::rate_tamurt,
            send::save_draft,
            send::save_template,
            send::send_message,
            send::send_outbox,
            send::get_new_mail,
            send::save_account,
            send::delete_account,
            send::reorder_accounts,
            send::autodetect,
            send::test_account,
            send::oauth_sign_in,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tamurt");
}

/// "Name <a@b>" or "a@b" -> "a@b", lower case.
pub fn util_addr(s: &str) -> String {
    let s = s.trim();
    match (s.rfind('<'), s.rfind('>')) {
        (Some(a), Some(b)) if b > a => s[a + 1..b].trim().to_lowercase(),
        _ => s.to_lowercase(),
    }
}
