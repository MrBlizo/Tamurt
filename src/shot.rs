//! `--screenshot <file.png>`: saves a picture of the window's content and exits.

use std::path::PathBuf;
use tauri::{AppHandle, WebviewWindow};

#[cfg(windows)]
pub fn capture(window: &WebviewWindow, out: PathBuf, handle: AppHandle) {
    let h2 = handle.clone();
    let res = window.with_webview(move |wv| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
        use windows::Win32::System::Com::STREAM_SEEK_SET;
        use windows::Win32::UI::Shell::SHCreateMemStream;
        let fail = |msg: String| {
            eprintln!("screenshot failed: {msg}");
            h2.exit(1);
        };
        let core = match wv.controller().CoreWebView2() {
            Ok(c) => c,
            Err(e) => return fail(e.to_string()),
        };
        let Some(stream) = SHCreateMemStream(None) else { return fail("no memory stream".into()) };
        let s2 = stream.clone();
        let out2 = out.clone();
        let h3 = h2.clone();
        let handler = webview2_com::CapturePreviewCompletedHandler::create(Box::new(move |result| {
            if let Err(e) = result {
                eprintln!("screenshot failed: {e}");
                h3.exit(1);
                return Ok(());
            }
            let _ = s2.Seek(0, STREAM_SEEK_SET, None);
            let mut data = Vec::new();
            let mut buf = vec![0u8; 1 << 16];
            loop {
                let mut read = 0u32;
                let hr = s2.Read(buf.as_mut_ptr() as *mut _, buf.len() as u32, Some(&mut read));
                if hr.is_err() || read == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..read as usize]);
            }
            if let Some(parent) = out2.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let written = (|| -> std::io::Result<()> {
                use std::io::Write;
                let mut f = std::fs::File::create(&out2)?;
                f.write_all(&data)?;
                f.sync_all()
            })();
            match written {
                Ok(_) => {
                    println!("screenshot saved to {}", out2.display());
                    h3.exit(0);
                }
                Err(e) => {
                    eprintln!("screenshot failed: {e}");
                    h3.exit(1);
                }
            }
            Ok(())
        }));
        if let Err(e) = core.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, &stream, &handler) {
            fail(e.to_string());
        }
    });
    if let Err(e) = res {
        eprintln!("screenshot failed: {e}");
        handle.exit(1);
    }
}

#[cfg(not(windows))]
pub fn capture(_window: &WebviewWindow, out: PathBuf, handle: AppHandle) {
    eprintln!("screenshot to {} is only supported on Windows in this build", out.display());
    handle.exit(1);
}
