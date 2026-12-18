#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Postwell - mail, contacts, calendar and tasks. By MrBlizo.

mod commands;
mod db;
mod filters;
mod junk;
mod net;
mod secrets;
mod seed;
mod send;
mod shot;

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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let screenshot: Option<PathBuf> = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1))
        .map(|p| {
            let p = PathBuf::from(p);
            if p.is_absolute() { p } else { std::env::current_dir().unwrap_or_default().join(p) }
        });

    // Sample accounts and mail live in their own database, so trying the demo
    // (or taking a check screenshot) never touches real mail.
    let demo = screenshot.is_some() || args.iter().any(|a| a == "--demo");

    let open_on_start: Option<String> = args.iter().position(|a| a == "--open").and_then(|i| args.get(i + 1)).cloned();

    tauri::Builder::default()
        .plugin(tauri_plugin_process::init())
        .setup(move |app| {
            app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let db_path = dir.join(if demo { "postwell-demo.sqlite" } else { "postwell.sqlite" });
            let conn = db::open(&db_path)?;
            db::migrate(&conn)?;
            if let Err(e) = secrets::migrate_plaintext(&conn) {
                eprintln!("Postwell: could not encrypt saved passwords yet: {e}");
            }
            if demo {
                seed::seed(&conn)?;
            }
            db::local_account_id(&conn)?;
            app.manage(AppState { db: Mutex::new(conn), db_path, screenshot: screenshot.clone(), open_on_start: open_on_start.clone(), ready: Mutex::new(false) });

            let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Postwell")
                .inner_size(1360.0, 860.0)
                .min_inner_size(900.0, 600.0)
                .additional_browser_args(
                    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-timer-throttling",
                );
            if screenshot.is_some() {
                builder = builder.focused(false);
                #[cfg(windows)]
                {
                    builder = builder.always_on_bottom(true);
                }
            }
            let window = builder.build()?;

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
            commands::bootstrap,
            commands::list_folders,
            commands::list_accounts,
            commands::list_messages,
            commands::get_message,
            commands::get_attachment,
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
            commands::list_records,
            commands::save_record,
            commands::delete_record,
            commands::set_setting,
            commands::import_eml,
            commands::write_text_file,
            commands::open_external,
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
        .expect("error while running Postwell");
}
