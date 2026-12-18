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
    if plain.is_empty() || plain.starts_with(PREFIX) {
        return Ok(plain.to_string());
    }
    #[cfg(windows)]
    {
        let ct = dpapi::protect(plain.as_bytes())?;
        Ok(format!("{PREFIX}{}", B64.encode(ct)))
    }
    #[cfg(not(windows))]
    {
        Ok(plain.to_string())
    }
}

/// Decrypts a stored secret. Returns an empty string when it cannot be read, for
/// example after the database was copied to another Windows user; the account then
/// asks for its password again instead of failing.
pub fn open(stored: &str) -> String {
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
