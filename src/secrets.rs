//! Keeps account passwords and sign-in tokens out of the database as plain text.
//!
//! On Windows every secret is encrypted with DPAPI for the signed-in Windows user
//! (the same protection Edge and Chrome use for saved passwords) and stored as
//! `dpapi:<base64>`. Windows Credential Manager is not used because its entries
//! hold at most 2,560 bytes, and Microsoft sign-in tokens can be larger.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rusqlite::{params, Connection};

const PREFIX: &str = "dpapi:";

/// Encrypts a secret for storage. Empty strings stay empty so "no password" is still visible.
pub fn seal(plain: &str) -> Result<String, String> {
    if plain.is_empty() || plain.starts_with(PREFIX) || plain.starts_with(akey::PREFIX) {
        return Ok(plain.to_string());
    }
    #[cfg(windows)]
    {
        let ct = dpapi::protect(plain.as_bytes())?;
        Ok(format!("{PREFIX}{}", B64.encode(ct)))
    }
    #[cfg(target_os = "android")]
    {
        match crate::android::data_key() {
            Some(k) => akey::seal(k, plain),
            None => Ok(plain.to_string()),
        }
    }
    #[cfg(not(any(windows, target_os = "android")))]
    {
        Ok(plain.to_string())
    }
}

/// Decrypts a stored secret. Returns an empty string when it cannot be read, for
/// example after the database was copied to another Windows user; the account then
/// asks for its password again instead of failing.
pub fn open(stored: &str) -> String {
    if stored.starts_with(akey::PREFIX) {
        #[cfg(target_os = "android")]
        return crate::android::data_key().and_then(|k| akey::open(k, stored)).unwrap_or_default();
        #[cfg(not(target_os = "android"))]
        return String::new();
    }
    let Some(b64) = stored.strip_prefix(PREFIX) else {
        return stored.to_string();
    };
    let Ok(ct) = B64.decode(b64) else {
        return String::new();
    };
    #[cfg(windows)]
    {
        dpapi::unprotect(&ct).ok().and_then(|p| String::from_utf8(p).ok()).unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        let _ = ct;
        String::new()
    }
}

/// One-time upgrade: encrypts any secret that an earlier build saved as plain text.
/// A row is only rewritten after its secret was encrypted, so nothing is lost if
/// encryption is unavailable.
pub fn migrate_plaintext(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare("SELECT id, password, oauth_access, oauth_refresh FROM accounts")
        .map_err(|e| e.to_string())?;
    let rows: Vec<(i64, String, String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    for (id, pw, access, refresh) in rows {
        let (spw, sacc, sref) = (seal(&pw)?, seal(&access)?, seal(&refresh)?);
        if spw != pw || sacc != access || sref != refresh {
            conn.execute(
                "UPDATE accounts SET password=?2, oauth_access=?3, oauth_refresh=?4 WHERE id=?1",
                params![id, spw, sacc, sref],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Android: AES-256-GCM with the data key that the Android Keystore protects
/// (see android.rs). Stored as `akey:<base64 of nonce + ciphertext>`.
#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
mod akey {
    use super::B64;
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Nonce};
    use base64::Engine;

    pub const PREFIX: &str = "akey:";

    pub fn seal(key: &[u8; 32], plain: &str) -> Result<String, String> {
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
        let nonce: [u8; 12] = rand::random();
        let ct = cipher.encrypt(Nonce::from_slice(&nonce), plain.as_bytes()).map_err(|_| "Could not encrypt the secret.".to_string())?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&ct);
        Ok(format!("{PREFIX}{}", B64.encode(out)))
    }

    pub fn open(key: &[u8; 32], stored: &str) -> Option<String> {
        let raw = B64.decode(stored.strip_prefix(PREFIX)?).ok()?;
        if raw.len() < 12 + 16 {
            return None;
        }
        let cipher = Aes256Gcm::new_from_slice(key).ok()?;
        let plain = cipher.decrypt(Nonce::from_slice(&raw[..12]), &raw[12..]).ok()?;
        String::from_utf8(plain).ok()
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn sealed_secrets_open_only_with_their_key() {
            let k = [7u8; 32];
            let s = super::seal(&k, "app password 123").unwrap();
            assert!(s.starts_with(super::PREFIX) && !s.contains("app password"));
            assert_eq!(super::open(&k, &s).as_deref(), Some("app password 123"));
            assert_eq!(super::open(&[8u8; 32], &s), None);
            assert_ne!(super::seal(&k, "x").unwrap(), super::seal(&k, "x").unwrap(), "a fresh nonce every time");
        }
    }
}

#[cfg(windows)]
mod dpapi {
    use core::ffi::c_void;

    #[repr(C)]
    struct Blob {
        len: u32,
        data: *mut u8,
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(input: *const Blob, descr: *const u16, entropy: *const Blob, reserved: *const c_void, prompt: *const c_void, flags: u32, out: *mut Blob) -> i32;
        fn CryptUnprotectData(input: *const Blob, descr: *mut *mut u16, entropy: *const Blob, reserved: *const c_void, prompt: *const c_void, flags: u32, out: *mut Blob) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(mem: *mut c_void) -> *mut c_void;
    }

    /// Extra input mixed into the encryption so other programs can't decrypt Tamurt's
    /// secrets with a plain DPAPI call. It keeps the app's first name (Postwell) so
    /// passwords saved before the rename still open.
    const ENTROPY: &[u8] = b"Postwell account secret v1";

    fn blob(data: &[u8]) -> Blob {
        Blob { len: data.len() as u32, data: data.as_ptr() as *mut u8 }
    }

    fn take(out: Blob) -> Vec<u8> {
        // SAFETY: on success Windows allocated `len` bytes at `data` with LocalAlloc;
        // they are copied out and freed exactly once.
        unsafe {
            let bytes = std::slice::from_raw_parts(out.data, out.len as usize).to_vec();
            LocalFree(out.data as *mut c_void);
            bytes
        }
    }

    pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
        let (input, entropy) = (blob(plain), blob(ENTROPY));
        let mut out = Blob { len: 0, data: std::ptr::null_mut() };
        // SAFETY: input and entropy point at live slices for the length of the call.
        let ok = unsafe {
            CryptProtectData(&input, std::ptr::null(), &entropy, std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 {
            return Err(format!(
                "Windows could not encrypt the password ({}). Try again; if it keeps failing, sign out of Windows and back in.",
                std::io::Error::last_os_error()
            ));
        }
        Ok(take(out))
    }

    pub fn unprotect(cipher: &[u8]) -> Result<Vec<u8>, String> {
        let (input, entropy) = (blob(cipher), blob(ENTROPY));
        let mut out = Blob { len: 0, data: std::ptr::null_mut() };
        // SAFETY: as in `protect`.
        let ok = unsafe {
            CryptUnprotectData(&input, std::ptr::null_mut(), &entropy, std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(take(out))
    }
}
