//! `--self-test <folder>`: tries what only works on Windows (a PDF, the key that Windows keeps)
//! and writes the outcome to result.txt there. The build runs it after installing Tamurt.
use std::path::{Path, PathBuf};
use tauri::AppHandle;

fn mail(dir: &Path) -> Result<(), String> {
    let db = dir.join("tamurt.sqlite");
    let count = || crate::db::open(&db)?.query_row("SELECT COUNT(*) FROM records WHERE kind='note'", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string());
    {
        let c = crate::db::open(&db)?;
        crate::db::migrate(&c)?;
        for i in 0..50 {
            c.execute("INSERT INTO records(kind,parent_id,data) VALUES ('note',0,?1)", [format!("{{\"text\":\"note {i}\"}}")]).map_err(|e| e.to_string())?;
        }
    }
    for (what, plain) in [("encrypt", false), ("decrypt", true), ("encrypt", false)] {
        crate::vault::plan(&db, what)?;
        crate::vault::prepare(&db);
        if crate::vault::is_plain(&db) != Some(plain) || count()? != 50 {
            return Err(format!("{what} did not work: {:?}", crate::vault::vault_news()));
        }
    }
    let key = std::fs::read_to_string(dir.join("tamurt.key")).map_err(|e| e.to_string())?;
    if cfg!(windows) && !key.starts_with("dpapi:") {
        return Err("the key is not sealed by Windows".into());
    }
    let file = dir.join("backup.tamurt");
    crate::vault::make_backup(&crate::db::open(&db)?, &file, "correct horse", true)?;
    crate::vault::plan_restore(&db, &file, "correct horse")?;
    crate::vault::prepare(&db);
    if count()? != 50 {
        return Err("the restored backup is not complete".into());
    }
    Ok(())
}

pub fn run(app: AppHandle, dir: PathBuf) {
    tauri::async_runtime::spawn(async move {
        let _ = std::fs::create_dir_all(&dir);
        let mut said = vec![];
        let d = dir.clone();
        let m = crate::send::blocking(move || mail(&d)).await;
        said.push(format!("mail: {}", m.as_ref().map(|_| "ok".to_string()).unwrap_or_else(|e| e.clone())));
        #[cfg(windows)]
        {
            let pdf = dir.join("mail.pdf");
            let html = format!("<!doctype html><meta charset=utf-8><h1>Zürich, 東京</h1><script>document.body.innerHTML='script ran'</script>{}", "<p>A line of the email.</p>".repeat(120));
            let p = crate::own_windows::print_to(&app, html, &pdf).await.and_then(|_| {
                let b = std::fs::read(&pdf).map_err(|e| e.to_string())?;
                if b.starts_with(b"%PDF") && b.len() > 4000 { Ok(b.len()) } else { Err(format!("not a PDF ({} bytes)", b.len())) }
            });
            said.push(format!("pdf: {}", p.map(|n| format!("ok, {n} bytes")).unwrap_or_else(|e| e)));
        }
        let _ = std::fs::write(dir.join("result.txt"), said.join("\n"));
        app.exit(if said.iter().all(|s| s.contains(": ok")) { 0 } else { 1 });
    });
}
