//! Emails and drafts in windows of their own, and emails as PDF files.
use crate::db::{err, R};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::AppHandle;

/// Every webview of one program must be started with the same settings.
pub const BROWSER_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-timer-throttling";

/// What each window shows, handed over in memory: a draft never touches the disk on the way.
static SHOWN: Mutex<Option<HashMap<String, Value>>> = Mutex::new(None);

fn with_shown<T>(f: impl FnOnce(&mut HashMap<String, Value>) -> T) -> T {
    f(SHOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// Opens a window for `what`: {kind: "message", id}, {kind: "compose", init} or {kind: "note"}, a
/// small one for a quick note. An email that already has one comes to the front instead.
#[cfg(desktop)]
#[tauri::command]
pub async fn open_own_window(app: AppHandle, title: String, what: Value) -> R<()> {
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
    let small = what["kind"] == "note";
    let same = with_shown(|m| m.iter().find(|(_, v)| (what["kind"] == "message" && v["kind"] == "message" && v["id"] == what["id"]) || (small && v["kind"] == "note")).map(|(k, _)| k.clone()));
    if let Some(w) = same.and_then(|l| app.get_webview_window(&l)) {
        let _ = w.unminimize();
        let _ = w.show();
        return w.set_focus().map_err(err);
    }
    let n = with_shown(|m| (1..).find(|n| !m.contains_key(&format!("own-{n}"))).unwrap_or(1));
    let label = format!("own-{n}");
    with_shown(|m| m.insert(label.clone(), what));
    // no taller or wider than the room beside the taskbar, title bar included
    let room = app.get_webview_window("main").and_then(|w| w.current_monitor().ok().flatten()).map(|m| {
        let (f, a) = (m.scale_factor(), m.work_area());
        (a.position.to_logical::<f64>(f), a.size.to_logical::<f64>(f))
    });
    let (mut wide, mut tall) = if small { (420.0, 360.0) } else { (920.0, 760.0) };
    if let Some((_, s)) = &room {
        wide = f64::min(wide, s.width - 24.0);
        tall = f64::min(tall, s.height - 56.0);
    }
    let mut b = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(format!("index.html?own={label}").into()))
        .title(title)
        .inner_size(wide, tall)
        .disable_drag_drop_handler()
        .min_inner_size(if small { 320.0 } else { 520.0 }, if small { 260.0 } else { 420.0 })
        .additional_browser_args(BROWSER_ARGS);
    // beside the main window, each one a little further
    if small {
        b = b.center();
    } else if let Some(main) = app.get_webview_window("main") {
        if let (Ok(p), Ok(s)) = (main.outer_position(), main.scale_factor()) {
            if main.is_visible().unwrap_or(false) && !main.is_minimized().unwrap_or(false) {
                let p = p.to_logical::<f64>(s);
                let step = ((n - 1) % 8) as f64 * 32.0;
                let (mut x, mut y) = (p.x + 70.0 + step, p.y + 50.0 + step);
                if let Some((at, s)) = &room {
                    x = x.min(at.x + s.width - wide - 12.0).max(at.x);
                    y = y.min(at.y + s.height - tall - 44.0).max(at.y);
                }
                b = b.position(x, y);
            }
        }
    }
    if let Err(e) = b.build() {
        with_shown(|m| m.remove(&label));
        return Err(format!("The window could not be opened: {e}"));
    }
    Ok(())
}

/// What the calling window should show.
#[tauri::command]
pub fn own_window_content(webview: tauri::Webview) -> R<Value> {
    with_shown(|m| m.get(webview.label()).cloned()).ok_or_else(|| "This window has nothing to show any more. Close it and open the email again.".into())
}

#[tauri::command]
pub fn close_own_window(window: tauri::Window) {
    #[cfg(desktop)]
    if window.label().starts_with("own-") {
        let _ = window.destroy();
    }
    #[cfg(not(desktop))]
    let _ = window;
}

#[tauri::command]
pub fn title_own_window(window: tauri::Window, title: String) {
    #[cfg(desktop)]
    if window.label().starts_with("own-") {
        let _ = window.set_title(&title);
    }
    #[cfg(not(desktop))]
    let _ = (window, title);
}

/// Brings the main window to the front (from a window of its own).
#[tauri::command]
pub fn show_main(app: AppHandle) {
    #[cfg(desktop)]
    crate::tray::show(&app);
    #[cfg(not(desktop))]
    let _ = app;
}

/// True when the close button was pressed on a draft's window: the page asks what to do with it.
#[cfg(desktop)]
pub fn ask_before_close(window: &tauri::Window) -> bool {
    let draft = with_shown(|m| m.get(window.label()).is_some_and(|v| v["kind"] == "compose" || v["kind"] == "note"));
    draft && tauri::Emitter::emit_to(window, window.label(), "own-close", ()).is_ok()
}

/// Whether an email is being written in a window of its own.
#[tauri::command]
pub fn drafts_open() -> bool {
    with_shown(|m| m.values().any(|v| v["kind"] == "compose"))
}

pub fn closed(label: &str) {
    with_shown(|m| m.remove(label));
}

#[cfg(not(desktop))]
#[tauri::command]
pub async fn open_own_window(_app: AppHandle, _title: String, _what: Value) -> R<()> {
    Err("Phones show one thing at a time.".into())
}

// ---------------------------------------------------------------- an email as a PDF

/// The pages waiting to be printed, by number.
#[cfg(windows)]
static PAGES: Mutex<Option<HashMap<u32, String>>> = Mutex::new(None);

/// Answers "tamurt-print://": one email's page. Nothing in it can run or reach Tamurt.
#[cfg(windows)]
pub fn page(req: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let n: u32 = req.uri().path().trim_matches('/').parse().unwrap_or(0);
    let html = PAGES.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(&n));
    let status = if html.is_some() { 200 } else { 404 };
    tauri::http::Response::builder()
        .status(status)
        .header("Content-Type", "text/html; charset=utf-8")
        .header("Content-Security-Policy", "sandbox; script-src 'none'; object-src 'none'; frame-src 'none'; form-action 'none'")
        .body(html.unwrap_or_default().into_bytes())
        .unwrap_or_default()
}

/// Writes an email's page to a PDF in Downloads and says where it is. On a phone Android's own
/// print page opens, where "Save as PDF" is the first choice (the answer is then empty).
#[tauri::command]
pub async fn save_pdf(app: AppHandle, name: String, html: String) -> R<String> {
    #[cfg(windows)]
    {
        let path = crate::saves::new_download(&format!("{name}.pdf"))?;
        print_to(&app, html, &path).await?;
        Ok(path.display().to_string())
    }
    #[cfg(target_os = "android")]
    {
        let _ = app;
        crate::android::print_html(&name, &html)?;
        Ok(String::new())
    }
    #[cfg(not(any(windows, target_os = "android")))]
    {
        let _ = (app, name, html);
        Err("Use Print and choose “Save as PDF” on this system.".into())
    }
}

#[cfg(windows)]
pub async fn print_to(app: &AppHandle, html: String, path: &std::path::Path) -> R<()> {
    use std::sync::mpsc::channel;
    use std::time::Duration;
    use tauri::{WebviewUrl, WebviewWindowBuilder};
    let n = rand::random::<u32>().max(1);
    PAGES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(n, html);
    let (loaded, on_loaded) = channel::<()>();
    let url = format!("http://tamurt-print.localhost/{n}").parse().map_err(err)?;
    // a window nobody sees, without any of Tamurt's rights (its name is in no permission file)
    let w = WebviewWindowBuilder::new(app, format!("print-{n}"), WebviewUrl::External(url))
        .title("Tamurt")
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .inner_size(820.0, 1100.0)
        .additional_browser_args(BROWSER_ARGS)
        .on_navigation(move |u| u.host_str() == Some("tamurt-print.localhost"))
        .on_page_load(move |_, p| {
            if p.event() == tauri::webview::PageLoadEvent::Finished {
                let _ = loaded.send(());
            }
        })
        .build()
        .map_err(|e| format!("The PDF could not be made: {e}"))?;
    let path = path.to_path_buf();
    let w2 = w.clone();
    let done = crate::send::blocking(move || {
        on_loaded.recv_timeout(Duration::from_secs(40)).map_err(|_| "The PDF could not be made: the email took too long to lay out.".to_string())?;
        let (tx, rx) = channel::<Result<(), String>>();
        let target = path.clone();
        w2.with_webview(move |wv| unsafe {
            use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Environment6, ICoreWebView2PrintSettings, ICoreWebView2_7};
            use windows::core::{Interface, HSTRING};
            let answer = tx.clone();
            let go = || -> windows::core::Result<()> {
                let core: ICoreWebView2_7 = wv.controller().CoreWebView2()?.cast()?;
                let settings: Option<ICoreWebView2PrintSettings> = wv.environment().cast::<ICoreWebView2Environment6>().and_then(|e| e.CreatePrintSettings()).ok();
                if let Some(s) = &settings {
                    // A4 in inches, with room around the text
                    let _ = s.SetPageWidth(8.27);
                    let _ = s.SetPageHeight(11.69);
                    let _ = s.SetMarginTop(0.6);
                    let _ = s.SetMarginBottom(0.6);
                    let _ = s.SetMarginLeft(0.6);
                    let _ = s.SetMarginRight(0.6);
                    let _ = s.SetShouldPrintBackgrounds(true);
                    let _ = s.SetShouldPrintHeaderAndFooter(false);
                }
                let handler = webview2_com::PrintToPdfCompletedHandler::create(Box::new(move |result, ok| {
                    let _ = answer.send(match result {
                        Err(e) => Err(e.to_string()),
                        Ok(()) if !ok => Err("Windows could not write the file.".into()),
                        Ok(()) => Ok(()),
                    });
                    Ok(())
                }));
                core.PrintToPdf(&HSTRING::from(target.as_os_str()), settings.as_ref(), &handler)
            };
            if let Err(e) = go() {
                let _ = tx.send(Err(e.to_string()));
            }
        })
        .map_err(err)?;
        rx.recv_timeout(Duration::from_secs(60)).map_err(|_| "it took too long.".to_string())?.map_err(|e| format!("The PDF could not be made: {e}"))
    })
    .await;
    let _ = w.destroy();
    PAGES.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(|m| m.remove(&n));
    done
}
