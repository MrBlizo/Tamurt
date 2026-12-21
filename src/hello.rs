//! Windows Hello for the app lock: face, fingerprint or the Windows PIN.
//!
//! Like Tamurt's own PIN, this is a screen in front of Tamurt, not encryption:
//! Windows' UserConsentVerifier confirms that the person at the computer is the
//! signed-in Windows user. The PIN stays as the way in when Hello isn't there.

#[cfg(windows)]
mod imp {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability};

    pub fn available() -> bool {
        UserConsentVerifier::CheckAvailabilityAsync()
            .and_then(|op| op.join())
            .map(|a| a == UserConsentVerifierAvailability::Available)
            .unwrap_or(false)
    }

    /// Windows Hello's prompt opens behind a desktop app's window; bring it forward.
    fn raise_prompt_soon() {
        std::thread::spawn(|| {
            use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow};
            for _ in 0..40 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                unsafe {
                    if let Ok(h) = FindWindowW(w!("Credential Dialog Xaml Host"), PCWSTR::null()) {
                        if !h.is_invalid() {
                            let _ = SetForegroundWindow(h);
                            return;
                        }
                    }
                }
            }
        });
    }

    pub fn verify(message: &str) -> Result<bool, String> {
        let e = |e: windows::core::Error| format!("Windows Hello failed: {}", e.message());
        raise_prompt_soon();
        let r = UserConsentVerifier::RequestVerificationAsync(&HSTRING::from(message)).map_err(e)?.join().map_err(e)?;
        match r {
            UserConsentVerificationResult::Verified => Ok(true),
            UserConsentVerificationResult::Canceled => Ok(false),
            UserConsentVerificationResult::RetriesExhausted => Err("Windows Hello is locked after too many tries. Use your Tamurt PIN.".into()),
            UserConsentVerificationResult::DeviceNotPresent | UserConsentVerificationResult::NotConfiguredForUser | UserConsentVerificationResult::DisabledByPolicy => {
                Err("Windows Hello isn't set up on this computer. Use your Tamurt PIN.".into())
            }
            _ => Ok(false),
        }
    }
}

/// Android: the phone's own prompt (fingerprint, face or screen lock), Notifier.bioVerify in Kotlin.
#[cfg(target_os = "android")]
mod imp {
    pub fn available() -> bool {
        crate::android::bio_available()
    }
    pub fn verify(message: &str) -> Result<bool, String> {
        crate::android::bio_verify(message)
    }
}

#[cfg(not(any(windows, target_os = "android")))]
mod imp {
    pub fn available() -> bool {
        false
    }
    pub fn verify(_message: &str) -> Result<bool, String> {
        Err("Windows Hello is only available on Windows.".into())
    }
}

/// Whether Windows Hello (face, fingerprint or Windows PIN) is set up on this computer.
#[tauri::command]
pub async fn hello_available() -> bool {
    tauri::async_runtime::spawn_blocking(imp::available).await.unwrap_or(false)
}

/// Shows the Windows Hello prompt; true when the person confirmed it's them.
#[tauri::command]
pub async fn hello_verify() -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(|| imp::verify("Unlock Tamurt")).await.map_err(|e| e.to_string())?
}
