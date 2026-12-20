//! What only Android does for Tamurt, through its Kotlin code
//! (android/overlay/.../Native.kt and Notifier.kt, copied into the Android
//! project at build time):
//!
//! - the data key: Kotlin keeps it sealed by the Android Keystore and hands it
//!   to Rust when the app starts, so passwords and tokens are encrypted on disk;
//! - notifications for new mail, posted with the app's own context so they
//!   still go out while Tamurt's window is closed;
//! - the "keep checking mail" background service, switched on and off from Settings.

use jni::objects::{GlobalRef, JByteArray, JClass, JValue};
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
fn with_notifier(f: impl FnOnce(&mut JNIEnv, &JClass) -> jni::errors::Result<()>) -> Result<(), String> {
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

/// A new-mail notification (works with the window closed).
pub fn notify(title: &str, body: &str) -> Result<(), String> {
    with_notifier(|env, class| {
        let t = env.new_string(title)?;
        let b = env.new_string(body)?;
        env.call_static_method(class, "show", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&t), JValue::Object(&b)])?;
        Ok(())
    })
}

/// Starts or stops the background service that keeps mail checks going.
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

/// Opens Android's installer for a downloaded Tamurt update (the person confirms it).
pub fn install_apk(path: &str) -> Result<(), String> {
    with_notifier(|env, class| {
        let p = env.new_string(path)?;
        env.call_static_method(class, "installApk", "(Ljava/lang/String;)V", &[JValue::Object(&p)])?;
        Ok(())
    })
}
