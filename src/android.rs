//! What only Android does for Tamurt, through its Kotlin code
//! (android/overlay/.../Native.kt and Notifier.kt, copied into the Android
//! project at build time):
//!
//! - the data key: Kotlin keeps it sealed by the Android Keystore and hands it
//!   to Rust when the app starts, so passwords and tokens are encrypted on disk;
//! - notifications for new mail, posted with the app's own context so they
//!   still go out while Tamurt's window is closed;
//! - the "keep checking mail" background service, switched on and off from Settings.

use jni::objects::{GlobalRef, JByteArray, JClass, JString, JValue};
use jni::sys::jint;
use jni::{JNIEnv, JavaVM};
use std::sync::OnceLock;

static KEY: OnceLock<[u8; 32]> = OnceLock::new();
static VM: OnceLock<JavaVM> = OnceLock::new();
// Found on a Java thread: threads that Rust starts can't look up the app's classes.
static NOTIFIER: OnceLock<GlobalRef> = OnceLock::new();

/// Called by MainActivity before Tamurt starts.
#[no_mangle]
pub extern "system" fn Java_com_mrblizo_tamurt_Native_setKey(mut env: JNIEnv, _c: JClass, key: JByteArray) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Ok(bytes) = env.convert_byte_array(&key) {
            if bytes.len() == 32 {
                let mut k = [0u8; 32];
                k.copy_from_slice(&bytes);
                let _ = KEY.set(k);
            }
        }
        if let Ok(vm) = env.get_java_vm() {
            let _ = VM.set(vm);
        }
        if let Ok(cls) = env.find_class("com/mrblizo/tamurt/Notifier") {
            if let Ok(g) = env.new_global_ref(cls) {
                let _ = NOTIFIER.set(g);
            }
        }
    }));
}

/// The data key from the Android Keystore, once MainActivity has passed it.
pub fn data_key() -> Option<&'static [u8; 32]> {
    KEY.get()
}

/// Runs `f` on this thread attached to Java, with the Notifier class.
fn with_notifier<T>(f: impl FnOnce(&mut JNIEnv, &JClass) -> jni::errors::Result<T>) -> Result<T, String> {
    let vm = VM.get().ok_or("Android isn't ready yet.")?;
    let cls = NOTIFIER.get().ok_or("Android isn't ready yet.")?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let class: &JClass = cls.as_obj().into();
    let r = f(&mut env, class).map_err(|e| e.to_string());
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
        return Err("Android refused the request.".into());
    }
    r
}

/// A new-mail notification with its buttons (works with the window closed).
pub fn notify(m: &crate::send::NewMailItem, title: &str, body: &str, buttons: bool) -> Result<(), String> {
    with_notifier(|env, class| {
        let (email, t, b, s) = (env.new_string(&m.account)?, env.new_string(title)?, env.new_string(body)?, env.new_string(&m.sound)?);
        env.call_static_method(
            class,
            "show",
            "(IILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V",
            &[
                JValue::Int(m.id as jint),
                JValue::Int(m.account_id as jint),
                JValue::Object(&email),
                JValue::Object(&t),
                JValue::Object(&b),
                JValue::Object(&s),
                JValue::Bool(buttons as u8),
            ],
        )?;
        Ok(())
    })
}

/// A button of a notification (MailActions.kt), often with Tamurt closed.
#[no_mangle]
pub extern "system" fn Java_com_mrblizo_tamurt_Native_mailAction<'a>(mut env: JNIEnv<'a>, _c: JClass<'a>, path: JString<'a>, id: jint, what: JString<'a>, text: JString<'a>, token: JString<'a>) -> JString<'a> {
    let mut s = |j: &JString| -> String { env.get_string(j).map(|s| s.into()).unwrap_or_default() };
    let (path, what, text, token) = (s(&path), s(&what), s(&text), s(&token));
    let r = std::panic::catch_unwind(|| crate::notify::act_and_wait(std::path::Path::new(&path), id as i64, &what, &text, &token))
        .unwrap_or_else(|_| Err("Something went wrong. Open Tamurt to do it there.".into()));
    env.new_string(r.err().unwrap_or_default()).unwrap_or_default()
}

/// Android's scheduled background work (MailWorker.kt), every 15 minutes or so with
/// Tamurt closed: checks each Inbox once and posts notifications. No lasting notification.
#[no_mangle]
pub extern "system" fn Java_com_mrblizo_tamurt_Native_checkMail(mut env: JNIEnv, _c: JClass, path: JString) -> jint {
    let p: String = match env.get_string(&path) {
        Ok(s) => s.into(),
        Err(_) => return -1,
    };
    let _ = std::panic::catch_unwind(|| {
        if let Err(e) = crate::apk_update::look_once_a_day(std::path::Path::new(&p)) {
            eprintln!("update: {e}");
        }
    });
    std::panic::catch_unwind(|| crate::engine::check_once(std::path::Path::new(&p)))
        .ok()
        .and_then(|r| r.map_err(|e| eprintln!("background check: {e}")).ok())
        .map(|n| n as jint)
        .unwrap_or(-1)
}

/// The background service (MailService.kt): listens to every Inbox, with or without the window.
#[no_mangle]
pub extern "system" fn Java_com_mrblizo_tamurt_Native_listen<'a>(mut env: JNIEnv<'a>, _c: JClass<'a>, path: JString<'a>) {
    let p: String = env.get_string(&path).map(|s| s.into()).unwrap_or_default();
    let _ = std::panic::catch_unwind(|| crate::watch::start(std::path::Path::new(&p)));
}

/// The alarm that wakes a sleeping phone for a moment (MailAlarm).
#[no_mangle]
pub extern "system" fn Java_com_mrblizo_tamurt_Native_nudge(_env: JNIEnv, _c: JClass) {
    crate::net::nudge();
}

/// Keeps a sleeping phone awake while new mail is fetched and announced.
pub fn stay_awake(ms: i64) {
    let _ = with_notifier(|env, class| env.call_static_method(class, "awake", "(J)V", &[JValue::Long(ms)]).map(|_| ()));
}

/// Whether somebody is using the phone now (its screen is on, and it isn't saving its battery).
pub fn in_use() -> bool {
    with_notifier(|env, class| env.call_static_method(class, "inUse", "()Z", &[])?.z()).unwrap_or(false)
}

/// {"free": may run in the background, "xiaomi", "clock24"}
pub fn phone() -> Option<serde_json::Value> {
    let s: String = with_notifier(|env, class| {
        let o = env.call_static_method(class, "phone", "()Ljava/lang/String;", &[])?.l()?;
        Ok(env.get_string(&JString::from(o))?.into())
    })
    .ok()?;
    serde_json::from_str(&s).ok()
}

/// A reminder with its buttons (remind.rs `buttons`) and its sound.
pub fn remind(d: &crate::remind::Due, text: &str, sound: bool) -> Result<(), String> {
    with_notifier(|env, class| {
        let list: Vec<[&str; 2]> = crate::remind::buttons(d).into_iter().map(|(_, short, what)| [short, what]).collect();
        let (key, title, text, join) = (env.new_string(&d.key)?, env.new_string(&d.title)?, env.new_string(text)?, env.new_string(&d.join)?);
        let buttons = env.new_string(serde_json::json!(list).to_string())?;
        env.call_static_method(
            class,
            "remind",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;IZZ)V",
            &[JValue::Object(&key), JValue::Object(&title), JValue::Object(&text), JValue::Object(&join), JValue::Object(&buttons), JValue::Int(d.mail as i32), JValue::Bool((d.kind == "mail") as u8), JValue::Bool(sound as u8)],
        )?;
        Ok(())
    })
}

/// A new version is out: a notification whose button fetches the APK in the browser.
pub fn update_notice(version: &str, url: &str) -> Result<(), String> {
    with_notifier(|env, class| {
        let (v, u) = (env.new_string(version)?, env.new_string(url)?);
        env.call_static_method(class, "updateOut", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&v), JValue::Object(&u)])?;
        Ok(())
    })
}

/// Whether the phone shows Tamurt's notifications at all.
pub fn notifications_on() -> bool {
    with_notifier(|env, class| env.call_static_method(class, "notificationsOn", "()Z", &[])?.z()).unwrap_or(true)
}

/// Takes a reminder's notification away (it was answered inside Tamurt).
pub fn remind_done(key: &str) -> Result<(), String> {
    with_notifier(|env, class| {
        let k = env.new_string(key)?;
        env.call_static_method(class, "remindDone", "(Ljava/lang/String;)V", &[JValue::Object(&k)])?;
        Ok(())
    })
}

/// Asks Android to wake Tamurt when the next reminder is due (0: none).
pub fn alarm_at(ms: i64) -> Result<(), String> {
    static LAST: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(-1);
    if LAST.swap(ms, std::sync::atomic::Ordering::SeqCst) == ms {
        return Ok(());
    }
    with_notifier(|env, class| {
        env.call_static_method(class, "alarmAt", "(J)V", &[JValue::Long(ms)])?;
        Ok(())
    })
}

/// The alarm rang (MailActions.kt ReminderReceiver), or a reminder's button was pressed.
#[no_mangle]
pub extern "system" fn Java_com_mrblizo_tamurt_Native_reminders<'a>(mut env: JNIEnv<'a>, _c: JClass<'a>, path: JString<'a>, key: JString<'a>, what: JString<'a>) {
    let mut s = |j: &JString| -> String { env.get_string(j).map(|s| s.into()).unwrap_or_default() };
    let (path, key, what) = (s(&path), s(&key), s(&what));
    let r = std::panic::catch_unwind(|| {
        let p = std::path::Path::new(&path);
        if !key.is_empty() {
            crate::remind::act(&crate::db::open(p)?, crate::app_handle(), &key, &what)?;
        }
        crate::remind::once(p)
    });
    if let Ok(Err(e)) = r {
        eprintln!("reminders: {e}");
    }
}

/// Whether one of Tamurt's widgets stands on the home screen.
pub fn has_widgets() -> bool {
    with_notifier(|env, class| env.call_static_method(class, "hasWidgets", "()Z", &[])?.z()).unwrap_or(false)
}

/// Asks Android to put a widget on the home screen ("next", "mail", "unread", "note").
pub fn add_widget(kind: &str) -> Result<bool, String> {
    with_notifier(|env, class| {
        let k = env.new_string(kind)?;
        env.call_static_method(class, "addWidget", "(Ljava/lang/String;)Z", &[JValue::Object(&k)])?.z()
    })
}

/// Draws the widgets with this content (widgets.rs).
pub fn draw_widgets(content: &str) -> Result<(), String> {
    with_notifier(|env, class| {
        let s = env.new_string(content)?;
        env.call_static_method(class, "drawWidgets", "(Ljava/lang/String;)V", &[JValue::Object(&s)])?;
        Ok(())
    })
}

/// What the widgets show, asked by Android with Tamurt closed (Widgets.kt); "" when it can't be read.
#[no_mangle]
pub extern "system" fn Java_com_mrblizo_tamurt_Native_widgets<'a>(mut env: JNIEnv<'a>, _c: JClass<'a>, path: JString<'a>) -> JString<'a> {
    let p: String = env.get_string(&path).map(|s| s.into()).unwrap_or_default();
    let r = std::panic::catch_unwind(|| crate::widgets::text(std::path::Path::new(&p))).unwrap_or_else(|_| Err("stopped".into()));
    env.new_string(r.unwrap_or_else(|e| { eprintln!("widgets: {e}"); String::new() })).unwrap_or_default()
}

/// A circle in the tasks widget was tapped (Widgets.kt).
#[no_mangle]
pub extern "system" fn Java_com_mrblizo_tamurt_Native_taskDone<'a>(mut env: JNIEnv<'a>, _c: JClass<'a>, path: JString<'a>, id: jni::sys::jint) {
    let p: String = env.get_string(&path).map(|s| s.into()).unwrap_or_default();
    let r = std::panic::catch_unwind(|| crate::widgets::tick_task(&crate::db::open(std::path::Path::new(&p))?, id as i64));
    match r {
        Ok(Ok(true)) => {
            if let Some(app) = crate::app_handle() {
                let _ = tauri::Emitter::emit(app, "calendar-changed", 0);
            }
        }
        Ok(Err(e)) => eprintln!("task: {e}"),
        _ => {}
    }
}

/// After a tick: the account's own task list hears of it too.
#[no_mangle]
pub extern "system" fn Java_com_mrblizo_tamurt_Native_syncTasks<'a>(mut env: JNIEnv<'a>, _c: JClass<'a>, path: JString<'a>) {
    let p: String = env.get_string(&path).map(|s| s.into()).unwrap_or_default();
    let _ = std::panic::catch_unwind(|| {
        if let Ok(c) = crate::db::open(std::path::Path::new(&p)) {
            if !crate::db::setting_bool(&c, "app.offline", false) {
                crate::calsync::sync_all(&c, crate::dav::WEB_AGE).1.iter().for_each(|e| eprintln!("calendar sync: {e}"));
            }
        }
    });
}

/// Tells the Kotlin side where Tamurt's database is, for the background check.
pub fn remember_db_path(path: &std::path::Path) -> Result<(), String> {
    with_notifier(|env, class| {
        let s = env.new_string(path.to_string_lossy())?;
        env.call_static_method(class, "setDbPath", "(Ljava/lang/String;)V", &[JValue::Object(&s)])?;
        Ok(())
    })
}

/// Turns the scheduled background check on or off.
pub fn set_background(on: bool) -> Result<(), String> {
    with_notifier(|env, class| {
        env.call_static_method(class, "setBackground", "(Z)V", &[JValue::Bool(on as u8)])?;
        Ok(())
    })
}

/// Opens a web page (or a mailto: link) in the phone's browser; used for sign-in.
pub fn open_url(url: &str) -> Result<(), String> {
    with_notifier(|env, class| {
        let u = env.new_string(url)?;
        env.call_static_method(class, "openUrl", "(Ljava/lang/String;)V", &[JValue::Object(&u)])?;
        Ok(())
    })
}

/// Whether the phone can confirm it's you (fingerprint, face or screen lock).
pub fn bio_available() -> bool {
    with_notifier(|env, class| env.call_static_method(class, "bioAvailable", "()Z", &[])?.z()).unwrap_or(false)
}

/// Shows Android's fingerprint / face prompt and waits for the answer.
pub fn bio_verify(title: &str) -> Result<bool, String> {
    let r = with_notifier(|env, class| {
        let t = env.new_string(title)?;
        env.call_static_method(class, "bioVerify", "(Ljava/lang/String;)I", &[JValue::Object(&t)])?.i()
    })?;
    match r {
        1 => Ok(true),
        0 => Ok(false),
        _ => Err("The fingerprint prompt couldn't open. Unlock with your PIN.".into()),
    }
}

/// What another app shared to Tamurt (Share > Tamurt, or a mailto: link), as JSON:
/// {"to":[...],"subject":"","text":"","files":[{"path","name","mime"}]}. Taken once.
pub fn take_shared() -> Result<Option<String>, String> {
    with_notifier(|env, class| {
        let o = env.call_static_method(class, "takeShared", "()Ljava/lang/String;", &[])?.l()?;
        if o.is_null() {
            return Ok(None);
        }
        let js = JString::from(o);
        let s: String = env.get_string(&js)?.into();
        Ok(Some(s))
    })
}

/// Instant new mail: a foreground service keeps Tamurt's connection to the mail servers
/// open (Android doesn't freeze an app that has one), with a silent notice.
pub fn set_instant(on: bool) -> Result<(), String> {
    with_notifier(|env, class| {
        env.call_static_method(class, "setInstant", "(Z)V", &[JValue::Bool(on as u8)])?;
        Ok(())
    })
}

/// Opens one of Android's settings pages for Tamurt: "notice" (the connection notice's
/// channel, to hide it) or "battery" (battery optimisation, to let Tamurt run in the background).
pub fn open_settings(which: &str) -> Result<(), String> {
    with_notifier(|env, class| {
        let w = env.new_string(which)?;
        env.call_static_method(class, "openSettings", "(Ljava/lang/String;)V", &[JValue::Object(&w)])?;
        Ok(())
    })
}

/// Puts a file into the phone's Downloads (and opens it in another app, if asked).
pub fn save_to_downloads(file: &std::path::Path, name: &str, mime: &str, open: bool) -> Result<String, String> {
    let r = with_notifier(|env, class| {
        let (f, n, m) = (env.new_string(file.to_string_lossy())?, env.new_string(name)?, env.new_string(mime)?);
        let o = env
            .call_static_method(
                class,
                "saveToDownloads",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)Ljava/lang/String;",
                &[JValue::Object(&f), JValue::Object(&n), JValue::Object(&m), JValue::Bool(open as u8)],
            )?
            .l()?;
        if o.is_null() {
            return Ok(None);
        }
        let js = JString::from(o);
        let s: String = env.get_string(&js)?.into();
        Ok(Some(s))
    })?;
    match r.as_deref() {
        None => Err(format!("“{name}” could not be saved. Check that the phone has free space.")),
        Some("?") => Err(format!("“{name}” is in your Downloads, but no app on this phone opens this kind of file.")),
        Some(s) => Ok(s.to_string()),
    }
}

/// Android's print page for an email; its first choice is "Save as PDF".
pub fn print_html(title: &str, html: &str) -> Result<(), String> {
    let ok = with_notifier(|env, class| {
        let (t, h) = (env.new_string(title)?, env.new_string(html)?);
        env.call_static_method(class, "printHtml", "(Ljava/lang/String;Ljava/lang/String;)Z", &[JValue::Object(&t), JValue::Object(&h)])?.z()
    })?;
    if ok { Ok(()) } else { Err("Android's print page could not open. Open Tamurt and try again.".into()) }
}

/// Lets the person choose a file (a backup); a copy of it is handed over. None: cancelled.
pub fn pick_file() -> Result<Option<String>, String> {
    let r = with_notifier(|env, class| {
        let o = env.call_static_method(class, "pickFile", "()Ljava/lang/String;", &[])?.l()?;
        if o.is_null() {
            return Ok(None);
        }
        let js = JString::from(o);
        let s: String = env.get_string(&js)?.into();
        Ok(Some(s))
    })?;
    match r.as_deref() {
        Some("!") => Err("The file could not be opened. Choose it again.".into()),
        _ => Ok(r),
    }
}

/// Starts Tamurt again from the beginning.
pub fn restart() -> Result<(), String> {
    with_notifier(|env, class| {
        env.call_static_method(class, "restart", "()V", &[])?;
        Ok(())
    })
}
