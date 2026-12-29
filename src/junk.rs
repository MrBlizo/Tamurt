//! Adaptive junk filter: a small Bayesian word classifier that learns from
//! "Junk" / "Not Junk" marks.

use crate::db::{err, R};
use rusqlite::{params, Connection};
use std::collections::HashSet;

pub const JUNK_THRESHOLD: i64 = 90;

pub fn tokens(subject: &str, from: &str, body: &str) -> Vec<String> {
    let mut set = HashSet::new();
    let mut push = |prefix: &str, text: &str| {
        for w in text
            .split(|c: char| !(c.is_alphanumeric() || c == '$' || c == '!' || c == '\''))
            .filter(|w| w.len() >= 3 && w.len() <= 24)
        {
            set.insert(format!("{prefix}{}", w.to_lowercase()));
        }
    };
    push("s:", subject);
    push("f:", from);
    push("", body);
    set.into_iter().collect()
}

fn counts(conn: &Connection) -> (f64, f64) {
    let good: i64 = conn
        .query_row("SELECT COUNT(*) FROM messages WHERE junk_trained=1", [], |r| r.get(0))
        .unwrap_or(0);
    let bad: i64 = conn
        .query_row("SELECT COUNT(*) FROM messages WHERE junk_trained=2", [], |r| r.get(0))
        .unwrap_or(0);
    let base_good: i64 = crate::db::get_setting(conn, "junk.baseGood").and_then(|v| v.as_i64()).unwrap_or(0);
    let base_bad: i64 = crate::db::get_setting(conn, "junk.baseBad").and_then(|v| v.as_i64()).unwrap_or(0);
    (((good + base_good).max(1)) as f64, ((bad + base_bad).max(1)) as f64)
}

/// Score 0..100: how likely the message is junk.
pub fn score(conn: &Connection, subject: &str, from: &str, body: &str) -> i64 {
    if !trained_enough(conn) {
        return 0;
    }
    let (ngood, nbad) = counts(conn);
    let mut probs: Vec<f64> = Vec::new();
    for t in tokens(subject, from, body) {
        let row: Option<(i64, i64)> = conn
            .query_row("SELECT good,bad FROM junk_tokens WHERE token=?1", [&t], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok();
        if let Some((g, b)) = row {
            let g = (g * 2) as f64;
            let b = b as f64;
            if g + b < 1.0 {
                continue;
            }
            let p = ((b / nbad).min(1.0) / ((g / ngood).min(1.0) + (b / nbad).min(1.0))).clamp(0.01, 0.99);
            // Robinson adjustment towards neutral for rare words
            let n = g / 2.0 + b;
            let p = (0.45 * 1.0 + n * p) / (1.0 + n);
            if p.is_finite() {
                probs.push(p);
            }
        }
    }
    if probs.is_empty() {
        return 0;
    }
    probs.sort_by(|a, b| (b - 0.5).abs().total_cmp(&(a - 0.5).abs()));
    probs.truncate(15);
    let (mut a, mut b) = (0f64, 0f64);
    for p in &probs {
        a += p.ln();
        b += (1.0 - p).ln();
    }
    let prob = 1.0 / (1.0 + (b - a).exp());
    (prob * 100.0).round() as i64
}

/// The filter only judges mail once you have marked enough messages yourself.
/// Until then Gmail's and Outlook's own spam filters do the job.
pub const MIN_EXAMPLES: i64 = 10;

pub fn trained_enough(conn: &Connection) -> bool {
    let n = |v: i64| -> i64 {
        conn.query_row("SELECT COUNT(*) FROM messages WHERE junk_trained=?1", [v], |r| r.get(0)).unwrap_or(0)
    };
    n(2) >= MIN_EXAMPLES && n(1) >= MIN_EXAMPLES
}

/// One time (0.3.3): forget words learned from the old sample mail, learn again
/// from messages the user marked, and put mail the filter moved on its own back in the Inbox.
pub fn reset_and_restore(conn: &Connection) -> R<usize> {
    let tx = conn.unchecked_transaction().map_err(err)?;
    tx.execute("DELETE FROM junk_tokens", []).map_err(err)?;
    tx.execute("DELETE FROM settings WHERE key IN ('junk.baseGood','junk.baseBad')", []).map_err(err)?;
    let marked: Vec<(String, String, String, i64)> = {
        let mut st = tx
            .prepare("SELECT subject, from_name || ' ' || from_addr, body_text, junk_trained FROM messages WHERE junk_trained IN (1,2)")
            .map_err(err)?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?.flatten().collect();
        v
    };
    for (s, f, b, t) in &marked {
        train(&tx, s, f, b, *t == 2, 1)?;
    }
    let moved = tx
        .execute(
            "UPDATE messages SET junk=0, junk_score=0, folder_id=(SELECT i.id FROM folders i WHERE i.account_id=messages.account_id AND i.role='inbox' LIMIT 1) \
             WHERE junk=1 AND junk_trained=0 AND junk_score>=90 AND folder_id IN (SELECT id FROM folders WHERE role='junk') \
             AND EXISTS (SELECT 1 FROM folders i WHERE i.account_id=messages.account_id AND i.role='inbox')",
            [],
        )
        .map_err(err)?;
    tx.execute("UPDATE messages SET junk=0, junk_score=0 WHERE junk=1 AND junk_trained=0 AND folder_id NOT IN (SELECT id FROM folders WHERE role='junk')", [])
        .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(moved)
}

/// Adds (or removes) a message's words to the good or bad side.
pub fn train(conn: &Connection, subject: &str, from: &str, body: &str, junk: bool, delta: i64) -> R<()> {
    for t in tokens(subject, from, body) {
        if junk {
            conn.execute(
                "INSERT INTO junk_tokens(token,good,bad) VALUES(?1,0,MAX(?2,0)) ON CONFLICT(token) DO UPDATE SET bad=MAX(bad+?2,0)",
                params![t, delta],
            )
            .map_err(err)?;
        } else {
            conn.execute(
                "INSERT INTO junk_tokens(token,good,bad) VALUES(?1,MAX(?2,0),0) ON CONFLICT(token) DO UPDATE SET good=MAX(good+?2,0)",
                params![t, delta],
            )
            .map_err(err)?;
        }
    }
    Ok(())
}

/// Marks a stored message as junk / not junk and teaches the filter.
pub fn classify_message(conn: &Connection, id: i64, junk: bool) -> R<()> {
    let (subject, from, body, trained): (String, String, String, i64) = conn
        .query_row(
            "SELECT subject, from_name || ' ' || from_addr, body_text, junk_trained FROM messages WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(err)?;
    let want = if junk { 2 } else { 1 };
    if trained != want {
        if trained == 1 {
            train(conn, &subject, &from, &body, false, -1)?;
        } else if trained == 2 {
            train(conn, &subject, &from, &body, true, -1)?;
        }
        train(conn, &subject, &from, &body, junk, 1)?;
    }
    conn.execute(
        "UPDATE messages SET junk=?2, junk_trained=?3, junk_score=?4 WHERE id=?1",
        params![id, junk as i64, want, if junk { 100 } else { 0 }],
    )
    .map_err(err)?;
    Ok(())
}

pub fn reset(conn: &Connection) -> R<()> {
    conn.execute("DELETE FROM junk_tokens", []).map_err(err)?;
    conn.execute("UPDATE messages SET junk_trained=0", []).map_err(err)?;
    crate::db::set_setting(conn, "junk.baseGood", &serde_json::json!(0))?;
    crate::db::set_setting(conn, "junk.baseBad", &serde_json::json!(0))?;
    Ok(())
}
