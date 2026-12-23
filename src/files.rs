//! Attachments shown inside Tamurt. Most files are read by the sealed viewer frame in the
//! interface; the two kinds read here are the old and open spreadsheet formats, and emails
//! saved as files.
use crate::{commands::AppState, net};
use calamine::{open_workbook_auto_from_rs, Data, Reader};
use serde::Serialize;
use tauri::State;

type R<T> = Result<T, String>;
/// More cells than anyone reads in a mail app; keeps a hostile file from filling the memory.
const MAX_CELLS: usize = 2_000_000;

#[derive(Serialize)]
pub struct SheetData {
    pub name: String,
    pub rows: Vec<Vec<serde_json::Value>>,
}

#[derive(Serialize, Debug)]
pub struct EmailFile {
    pub subject: String,
    pub from: String,
    pub to: String,
    pub date: i64,
    pub html: String,
    pub text: String,
}

fn cell(d: &Data) -> serde_json::Value {
    match d {
        Data::Empty => serde_json::Value::Null,
        Data::Float(f) => serde_json::json!(f),
        Data::Int(i) => serde_json::json!(i),
        Data::DateTime(t) if t.is_datetime() => t
            .as_datetime()
            .map(|t| {
                let s = t.format("%Y-%m-%d %H:%M").to_string();
                serde_json::json!(s.strip_suffix(" 00:00").unwrap_or(&s))
            })
            .unwrap_or(serde_json::Value::Null),
        other => serde_json::json!(other.to_string()),
    }
}

pub fn sheets(data: &[u8]) -> R<Vec<SheetData>> {
    // the file comes from a stranger: a parser that gives up must not take Tamurt with it
    let read = std::panic::catch_unwind(|| -> R<Vec<SheetData>> {
        let mut book = open_workbook_auto_from_rs(std::io::Cursor::new(data))
            .map_err(|e| format!("Tamurt could not read this spreadsheet ({e}). It may be damaged or protected; open it in another app."))?;
        let mut left = MAX_CELLS;
        let mut out = vec![];
        for (name, range) in book.worksheets() {
            let (top, side) = range.start().unwrap_or((0, 0));
            let mut rows: Vec<Vec<serde_json::Value>> = vec![vec![]; top as usize];
            for r in range.rows() {
                if r.len() > left {
                    return Err("This spreadsheet is too large to show here. Open it in Excel or another spreadsheet app.".into());
                }
                left -= r.len();
                let mut row = vec![serde_json::Value::Null; side as usize];
                row.extend(r.iter().map(cell));
                rows.push(row);
            }
            out.push(SheetData { name, rows });
        }
        Ok(out)
    });
    read.unwrap_or_else(|_| Err("Tamurt could not read this spreadsheet: it seems damaged. Open it in another app.".into()))
}

pub fn email(data: &[u8]) -> R<EmailFile> {
    let m = net::parse_raw(data, 0, 0).ok_or("This file is not an email that Tamurt can read.")?;
    Ok(EmailFile {
        subject: m.subject,
        from: if m.from_name.is_empty() { m.from_addr } else { format!("{} <{}>", m.from_name, m.from_addr) },
        to: m.to,
        date: m.date,
        html: m.body_html,
        text: m.body_text,
    })
}

fn bytes(state: &State<AppState>, id: i64) -> R<Vec<u8>> {
    let c = crate::db::open(&state.db_path)?;
    c.query_row("SELECT data FROM attachments WHERE id=?1", [id], |r| r.get(0))
        .map_err(|e| format!("The attachment could not be read ({e}). Open the email again so Tamurt downloads it."))
}

#[tauri::command(async)]
pub fn read_sheet(state: State<AppState>, id: i64) -> R<Vec<SheetData>> {
    sheets(&bytes(&state, id)?)
}

/// A list of people picked from this computer (Excel, OpenDocument), for personal emails.
#[tauri::command(async)]
pub fn table_file(data_b64: String) -> R<Vec<SheetData>> {
    use base64::Engine;
    sheets(&base64::engine::general_purpose::STANDARD.decode(data_b64).map_err(|e| e.to_string())?)
}

#[tauri::command(async)]
pub fn read_email_file(state: State<AppState>, id: i64) -> R<EmailFile> {
    email(&bytes(&state, id)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_old_and_open_spreadsheets() {
        for f in ["budget.xls", "budget.ods"] {
            let data = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files").join(f)).unwrap();
            let s = sheets(&data).unwrap();
            assert_eq!(s[0].name, "Budget", "{f}");
            assert_eq!(s[0].rows[0][0], "Household budget 2026", "{f}");
            assert_eq!(s[0].rows[3][0], "2026-01-01", "{f}");
            assert_eq!(s[0].rows[3][1].as_f64(), Some(780.0), "{f}");
        }
    }

    #[test]
    fn a_damaged_spreadsheet_is_an_error_not_a_crash() {
        assert!(sheets(b"not a spreadsheet").is_err());
        let mut data = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/budget.xls")).unwrap();
        for i in (600..data.len()).step_by(97) {
            data[i] ^= 0x5a;
        }
        let _ = sheets(&data);
    }

    #[test]
    fn reads_a_saved_email() {
        let m = email(b"From: Nadia <nadia@example.com>\r\nTo: sara@example.com\r\nSubject: Table\r\nContent-Type: text/html\r\n\r\n<p>8 pm</p>").unwrap();
        assert_eq!((m.subject.as_str(), m.from.as_str()), ("Table", "Nadia <nadia@example.com>"));
        assert!(m.html.contains("8 pm"));
    }
}
