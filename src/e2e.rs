//! Remote control for the end-to-end test (ui-tests/e2e.py).
//!
//! Built only with `cargo build --features e2e`, never in releases. When the
//! environment variable TAMURT_E2E_PORT is set, Tamurt listens on 127.0.0.1 at that
//! port; every line sent there is a piece of JavaScript that runs inside the real
//! window, and the answer (JSON) comes back as one line. The test drives the real
//! interface, the real Rust code, the real database and real mail servers this way.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex, OnceLock};

type Results = (Mutex<HashMap<u64, (bool, String)>>, Condvar);

fn results() -> &'static Results {
    static R: OnceLock<Results> = OnceLock::new();
    R.get_or_init(|| (Mutex::new(HashMap::new()), Condvar::new()))
}

/// The window reports the outcome of a test step (does nothing outside the e2e build).
#[tauri::command]
pub fn e2e_result(id: u64, ok: bool, value: String) {
    if !cfg!(feature = "e2e") {
        return;
    }
    let (m, cv) = results();
    if let Ok(mut map) = m.lock() {
        map.insert(id, (ok, value));
        cv.notify_all();
    }
}

#[cfg(feature = "e2e")]
pub fn start(app: tauri::AppHandle) {
    use serde_json::{json, Value};
    use std::io::{BufRead, BufReader, Write};
    use std::time::Duration;
    use tauri::Manager;

    let Some(port) = std::env::var("TAMURT_E2E_PORT").ok().and_then(|p| p.parse::<u16>().ok()) else { return };
    std::thread::spawn(move || {
        let listener = match std::net::TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => l,
            Err(e) => return eprintln!("e2e: cannot listen on {port}: {e}"),
        };
        eprintln!("e2e: listening on 127.0.0.1:{port}");
        let next = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1));
        for stream in listener.incoming().flatten() {
            let app = app.clone();
            let next = next.clone();
            // one thread per connection, so a client that went away never blocks the next one
            std::thread::spawn(move || {
                let mut out = match stream.try_clone() {
                    Ok(s) => s,
                    Err(_) => return,
                };
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let req: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                    let js = req["js"].as_str().unwrap_or("").to_string();
                    let timeout = Duration::from_millis(req["timeoutMs"].as_u64().unwrap_or(30_000));
                    let id = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let wrapped = format!(
                        "(async () => {{ const report = (ok, value) => window.__TAURI_INTERNALS__.invoke('e2e_result', {{ id: {id}, ok, value }});
                           try {{ const r = await (async () => {{ {js} }})(); report(true, JSON.stringify(r === undefined ? null : r)); }}
                           catch (e) {{ report(false, e && e.message ? e.message + '\\n' + (e.stack || '') : String(e)); }} }})();"
                    );
                    let reply = match app.get_webview_window(req["window"].as_str().unwrap_or("main")) {
                        None => json!({ "ok": false, "value": "no such window yet" }),
                        Some(w) => match w.eval(&wrapped) {
                            Err(e) => json!({ "ok": false, "value": format!("eval failed: {e}") }),
                            Ok(()) => {
                                let (m, cv) = results();
                                let guard = m.lock().unwrap();
                                let (mut guard, _) = cv.wait_timeout_while(guard, timeout, |map| !map.contains_key(&id)).unwrap();
                                match guard.remove(&id) {
                                    Some((ok, value)) => json!({ "ok": ok, "value": value }),
                                    None => json!({ "ok": false, "value": "timed out" }),
                                }
                            }
                        },
                    };
                    if writeln!(out, "{reply}").is_err() {
                        break;
                    }
                }
            });
        }
    });
}
