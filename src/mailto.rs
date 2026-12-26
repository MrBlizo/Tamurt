//! Tamurt as the default mail app: email links (mailto:) that Windows hands over on the command
//! line, and the way to Windows' own Default apps page. Windows lets nobody but the person at
//! the computer change a default app, so Tamurt can only open that page.
use crate::commands::Shared;
use std::sync::Mutex;

static WAITING: Mutex<Vec<Shared>> = Mutex::new(Vec::new());
/// Longer than any real link; browsers stop at a few thousand characters.
const MAX_LINK: usize = 60_000;

/// Keeps the email link among the arguments for the interface; true if there was one.
pub fn receive(args: &[String]) -> bool {
    let Some(m) = args.iter().skip(1).find_map(|a| parse(a)) else { return false };
    if let Ok(mut w) = WAITING.lock() {
        w.push(m);
    }
    true
}

/// The oldest email link still waiting.
pub fn take() -> Option<Shared> {
    WAITING.lock().ok().and_then(|mut w| if w.is_empty() { None } else { Some(w.remove(0)) })
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Reads a mailto: link (RFC 6068): addresses, subject and text. Everything else is left out on
/// purpose, attachments above all: a web page must not be able to attach files from this computer.
pub fn parse(link: &str) -> Option<Shared> {
    if link.len() > MAX_LINK || !link.get(..7)?.eq_ignore_ascii_case("mailto:") {
        return None;
    }
    // one line each: a line break here would be a way to add headers
    let line = |s: &str| decode(s).chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string();
    let addrs = |s: &str| s.split(',').map(line).filter(|a| !a.is_empty()).collect::<Vec<_>>();
    let rest = &link[7..];
    let (to, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut m = Shared { to: addrs(to), ..Default::default() };
    for part in query.replace("&amp;", "&").split('&') {
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        match k.to_ascii_lowercase().as_str() {
            "to" => m.to.extend(addrs(v)),
            "cc" => m.cc.extend(addrs(v)),
            "bcc" => m.bcc.extend(addrs(v)),
            "subject" => m.subject = line(v),
            "body" => m.text = decode(v).replace("\r\n", "\n"),
            _ => {}
        }
    }
    Some(m)
}

/// Windows' app id of Tamurt from the Microsoft Store: "<publisher>.Tamurt_<publisher hash>!Tamurt".
#[cfg(any(windows, test))]
fn is_store_tamurt(app_id: &str) -> bool {
    app_id.contains(".Tamurt_") && app_id.ends_with("!Tamurt")
}

/// The package family name Windows gave Tamurt, or None when it came from the setup file.
#[cfg(windows)]
fn store_family() -> Option<String> {
    use windows::{core::PWSTR, Win32::Foundation::ERROR_SUCCESS, Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName};
    let mut buf = [0u16; 128];
    let mut n = buf.len() as u32;
    let r = unsafe { GetCurrentPackageFamilyName(&mut n, Some(PWSTR(buf.as_mut_ptr()))) };
    (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1).min(buf.len())]))
}

/// "yes", "no", or "" where the question makes no sense (Android, Linux).
#[tauri::command(async)]
pub fn default_mail_app() -> String {
    #[cfg(windows)]
    {
        use windows::core::{w, PCWSTR, PWSTR};
        use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_NONE, ASSOCSTR, ASSOCSTR_APPID, ASSOCSTR_PROGID};
        let ask = |what: ASSOCSTR| -> String {
            let mut buf = [0u16; 512];
            let mut n = buf.len() as u32;
            let r = unsafe { AssocQueryStringW(ASSOCF_NONE, what, w!("mailto"), PCWSTR::null(), Some(PWSTR(buf.as_mut_ptr())), &mut n) };
            if r.is_ok() { String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1).min(buf.len())]) } else { String::new() }
        };
        let is = ask(ASSOCSTR_PROGID).eq_ignore_ascii_case("Tamurt.mailto") || is_store_tamurt(&ask(ASSOCSTR_APPID));
        return if is { "yes".into() } else { "no".into() };
    }
    #[cfg(not(windows))]
    String::new()
}

/// Opens Windows Settings > Default apps on Tamurt's own page.
#[tauri::command]
pub fn open_default_apps() -> Result<(), String> {
    #[cfg(windows)]
    {
        let page = match store_family() {
            Some(family) => format!("ms-settings:defaultapps?registeredAUMID={family}%21Tamurt"),
            None => "ms-settings:defaultapps?registeredAppUser=Tamurt".into(),
        };
        open_settings_page(&page).map_err(|_| "Windows Settings did not open. Open it yourself: Apps > Default apps > Tamurt.".to_string())?;
    }
    Ok(())
}

/// Opens one page of Windows Settings.
#[cfg(windows)]
pub fn open_settings_page(page: &str) -> Result<(), ()> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(page), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    // by its contract, anything above 32 means it worked
    if r.0 as isize > 32 { Ok(()) } else { Err(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_store_version_by_its_app_id() {
        assert!(is_store_tamurt("SomePublisher.Tamurt_abc123def456g!Tamurt"));
        assert!(!is_store_tamurt("Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookforWindows"));
        assert!(!is_store_tamurt("Tamurt.mailto"));
        assert!(!is_store_tamurt(""));
    }

    #[test]
    fn email_links_are_read() {
        let m = parse("mailto:sara@example.com,%20tom@example.com?cc=nadia@example.com&subject=Dinner%20%26%20talk&body=Hi%0D%0A8%20pm%2B?").unwrap();
        assert_eq!(m.to, ["sara@example.com", "tom@example.com"]);
        assert_eq!(m.cc, ["nadia@example.com"]);
        assert_eq!((m.subject.as_str(), m.text.as_str()), ("Dinner & talk", "Hi\n8 pm+?"));
        assert_eq!(parse("MAILTO:a+b@example.com").unwrap().to, ["a+b@example.com"], "a plus sign is part of the address");
        assert_eq!(parse("mailto:?subject=%D9%85%D8%B1%D8%AD%D8%A8%D8%A7").unwrap().subject, "مرحبا");
        assert_eq!(parse("mailto:a@b.c?subject=100%&body=%zz%4").unwrap().text, "%zz%4", "broken codes stay as they are");
    }

    #[test]
    fn a_link_can_not_attach_files_or_add_headers() {
        let m = parse("mailto:a@b.c?attach=C:%5CUsers%5Cme%5Csecret.txt&attachment=/etc/passwd&subject=Hi%0D%0ABcc:%20x@y.z&reply-to=x@y.z").unwrap();
        assert!(m.files.is_empty() && m.bcc.is_empty());
        assert!(!m.subject.contains('\n') && !m.subject.contains('\r'));
        assert!(parse("https://example.com").is_none());
        assert!(parse("--minimized").is_none());
        assert!(parse("é").is_none());
    }

    #[test]
    fn a_link_waits_until_the_interface_takes_it_once() {
        let args = |a: &str| vec!["tamurt.exe".to_string(), a.to_string()];
        assert!(!receive(&args("--minimized")));
        assert!(receive(&args("mailto:once@example.com")));
        assert_eq!(take().unwrap().to, ["once@example.com"]);
        assert!(take().is_none());
    }
}
