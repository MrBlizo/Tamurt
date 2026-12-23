//! Files that leave Tamurt: into the Downloads folder, never over a file that is already there.
#[cfg(target_os = "android")]
use crate::db::err;
use crate::db::R;
use std::path::{Path, PathBuf};

fn safe_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let s = s.trim().trim_end_matches(['.', ' ']);
    // names Windows keeps for devices
    let stem = s.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    match s {
        "" => "file".into(),
        s if device => format!("_{s}"),
        s if s.len() > 180 => {
            // long names: the ending says what the file is, so it stays
            let ext = Path::new(s).extension().map(|e| format!(".{}", e.to_string_lossy())).filter(|e| e.len() < 12).unwrap_or_default();
            let mut n = 160;
            while !s.is_char_boundary(n) {
                n -= 1;
            }
            format!("{}{ext}", s[..n].trim_end())
        }
        s => s.into(),
    }
}

/// `name` in `dir`, or "name (1)", "name (2)"... when it is taken.
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let safe = safe_name(name);
    let p = Path::new(&safe);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    let mut path = dir.join(&safe);
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    path
}

#[cfg(not(target_os = "android"))]
pub fn new_download(name: &str) -> R<PathBuf> {
    let dir = crate::commands::downloads_dir();
    std::fs::create_dir_all(&dir).ok();
    Ok(free_path(&dir, name))
}

/// Saves to Downloads and says where. `from_mail`: it came with an email, so Windows is told
/// that it is from the internet (Office then opens it in its protected view).
#[cfg(not(target_os = "android"))]
pub fn save(name: &str, _mime: &str, data: &[u8], from_mail: bool, open: bool) -> R<String> {
    let path = new_download(name)?;
    std::fs::write(&path, data).map_err(|e| format!("“{name}” could not be saved to {} ({e}). Check that the folder exists and has free space.", path.parent().unwrap_or(&path).display()))?;
    #[cfg(windows)]
    {
        if from_mail {
            let mut mark = path.clone().into_os_string();
            mark.push(":Zone.Identifier");
            let _ = std::fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n");
        }
        if open {
            let _ = std::process::Command::new("rundll32").arg("url.dll,FileProtocolHandler").arg(&path).spawn();
        }
    }
    #[cfg(not(windows))]
    let _ = (from_mail, open);
    Ok(path.display().to_string())
}

/// On a phone apps can't write to Downloads themselves: Android's own list of downloads takes the file.
#[cfg(target_os = "android")]
pub fn save(name: &str, mime: &str, data: &[u8], _from_mail: bool, open: bool) -> R<String> {
    let dir = std::env::temp_dir().join("out");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let tmp = free_path(&dir, name);
    std::fs::write(&tmp, data).map_err(err)?;
    let r = crate::android::save_to_downloads(&tmp, &safe_name(name), mime, open);
    let _ = std::fs::remove_file(&tmp);
    r
}

/// The same for something large: it is written straight into the file, not kept in memory first.
/// Nothing stays behind when it could not be finished.
#[cfg(not(target_os = "android"))]
pub fn save_written<T>(name: &str, _mime: &str, write: &mut dyn FnMut(&Path) -> R<T>) -> R<(String, T)> {
    let path = new_download(name)?;
    match write(&path) {
        Ok(t) => Ok((path.display().to_string(), t)),
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            Err(e)
        }
    }
}

#[cfg(target_os = "android")]
pub fn save_written<T>(name: &str, mime: &str, write: &mut dyn FnMut(&Path) -> R<T>) -> R<(String, T)> {
    let dir = std::env::temp_dir().join("out");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let tmp = free_path(&dir, name);
    let r = write(&tmp).and_then(|t| crate::android::save_to_downloads(&tmp, &safe_name(name), mime, false).map(|p| (p, t)));
    let _ = std::fs::remove_file(&tmp);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_made_safe_and_nothing_is_overwritten() {
        assert_eq!(safe_name("a/b\\c:d?.pdf"), "a_b_c_d_.pdf");
        assert_eq!(safe_name("  .. "), "file");
        assert_eq!(safe_name("nul.txt"), "_nul.txt");
        assert_eq!(safe_name("com1"), "_com1");
        assert_eq!(safe_name("communication.txt"), "communication.txt");
        let long = safe_name(&format!("{}.pdf", "é".repeat(200)));
        assert!(long.len() < 190 && long.ends_with(".pdf"));
        let dir = std::env::temp_dir().join(format!("tamurt-saves-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        for want in ["a.txt", "a (1).txt", "a (2).txt"] {
            let p = free_path(&dir, "a.txt");
            assert_eq!(p.file_name().unwrap().to_str().unwrap(), want);
            std::fs::write(p, "x").unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
