//! Message filters ("rules"): conditions matched against a message and the
//! actions applied when they match. Stored as JSON records of kind "filter".

use crate::db::{self, err, R};
use rusqlite::{params, Connection};
use serde_json::Value;

struct MsgFacts {
    subject: String,
    from: String,
    to: String,
    cc: String,
    body: String,
    date: i64,
    priority: i64,
    tags: Vec<String>,
    has_att: bool,
    size: i64,
    junk: bool,
    read: bool,
    starred: bool,
}

fn facts(conn: &Connection, id: i64) -> R<MsgFacts> {
    conn.query_row(
        "SELECT subject, from_name||' <'||from_addr||'>', to_addrs, cc_addrs, body_text, date, priority, tags, has_attachments, size, junk, is_read, starred FROM messages WHERE id=?1",
        [id],
        |r| {
            Ok(MsgFacts {
                subject: r.get(0)?,
                from: r.get(1)?,
                to: r.get(2)?,
                cc: r.get(3)?,
                body: r.get(4)?,
                date: r.get(5)?,
                priority: r.get(6)?,
                tags: db::split_tags(&r.get::<_, String>(7)?),
                has_att: r.get::<_, i64>(8)? != 0,
                size: r.get(9)?,
                junk: r.get::<_, i64>(10)? != 0,
                read: r.get::<_, i64>(11)? != 0,
                starred: r.get::<_, i64>(12)? != 0,
            })
        },
    )
    .map_err(err)
}

fn text_op(op: &str, hay: &str, needle: &str) -> bool {
    let h = hay.to_lowercase();
    let n = needle.to_lowercase();
    match op {
        "contains" => h.contains(&n),
        "notContains" => !h.contains(&n),
        "is" => h.trim() == n.trim(),
        "isNot" => h.trim() != n.trim(),
        "beginsWith" => h.trim_start().starts_with(&n),
        "endsWith" => h.trim_end().ends_with(&n),
        "isEmpty" => h.trim().is_empty(),
        _ => false,
    }
}

fn cond_matches(f: &MsgFacts, c: &Value) -> bool {
    let field = c["field"].as_str().unwrap_or("");
    let op = c["op"].as_str().unwrap_or("contains");
    let value = c["value"].as_str().unwrap_or("");
    match field {
        "subject" => text_op(op, &f.subject, value),
        "from" => text_op(op, &f.from, value),
        "to" => text_op(op, &f.to, value),
        "cc" => text_op(op, &f.cc, value),
        "toOrCc" => {
            if op.starts_with("not") || op == "isNot" {
                text_op(op, &f.to, value) && text_op(op, &f.cc, value)
            } else {
                text_op(op, &f.to, value) || text_op(op, &f.cc, value)
            }
        }
        "anyAddress" => {
            let all = format!("{} {} {}", f.from, f.to, f.cc);
            text_op(op, &all, value)
        }
        "body" => text_op(op, &f.body, value),
        "date" => {
            let d = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .ok()
                .and_then(|d| d.and_hms_opt(0, 0, 0))
                .map(|d| d.and_utc().timestamp_millis())
                .unwrap_or(0);
            match op {
                "isBefore" => f.date < d,
                "isAfter" => f.date >= d + 86_400_000,
                "is" => f.date >= d && f.date < d + 86_400_000,
                _ => false,
            }
        }
        "ageDays" => {
            let days: i64 = value.parse().unwrap_or(0);
            let age = (db::now_ms() - f.date) / 86_400_000;
            match op {
                "isGreaterThan" => age > days,
                "isLessThan" => age < days,
                _ => age == days,
            }
        }
        "priority" => {
            let p: i64 = value.parse().unwrap_or(3);
            match op {
                "is" => f.priority == p,
                "isNot" => f.priority != p,
                "isHigherThan" => f.priority < p,
                "isLowerThan" => f.priority > p,
                _ => false,
            }
        }
        "tag" => {
            let has = f.tags.iter().any(|t| t == value);
            match op {
                "isNot" | "notContains" => !has,
                _ => has,
            }
        }
        "hasAttachment" => {
            let want = value != "no";
            (op == "isNot") ^ (f.has_att == want)
        }
        "status" => {
            let v = match value {
                "read" => f.read,
                "unread" => !f.read,
                "starred" => f.starred,
                "junk" => f.junk,
                _ => false,
            };
            if op == "isNot" { !v } else { v }
        }
        "size" => {
            let kb: i64 = value.parse().unwrap_or(0);
            match op {
                "isGreaterThan" => f.size > kb * 1024,
                "isLessThan" => f.size < kb * 1024,
                _ => false,
            }
        }
        "all" => true,
        _ => false,
    }
}

pub fn matches(conn: &Connection, filter: &Value, msg_id: i64) -> R<bool> {
    let f = facts(conn, msg_id)?;
    let conds = filter["conditions"].as_array().cloned().unwrap_or_default();
    if conds.is_empty() {
        return Ok(false);
    }
    Ok(group_matches(&f, filter, 0))
}

/// Conditions joined by AND or OR; one of them can be a group of its own with the other word.
fn group_matches(f: &MsgFacts, g: &Value, depth: u8) -> bool {
    let conds = g["conditions"].as_array().map(|v| v.as_slice()).unwrap_or(&[]);
    // an empty group asks for nothing: it neither lets an email through nor holds it back
    let mut results = conds.iter().filter_map(|c| match c["conditions"].as_array() {
        Some(inner) if inner.is_empty() || depth > 6 => None,
        Some(_) => Some(group_matches(f, c, depth + 1) != c["not"].as_bool().unwrap_or(false)),
        None => Some(cond_matches(f, c)),
    });
    if g["matchAll"].as_bool().unwrap_or(true) {
        let mut any = false;
        results.all(|r| { any = true; r }) && any
    } else {
        results.any(|r| r)
    }
}

/// Applies a filter's actions. Returns false when the message was moved or
/// deleted (so later filters stop), or when the filter says stop.
pub fn apply_actions(conn: &Connection, filter: &Value, msg_id: i64) -> R<bool> {
    let mut keep_going = true;
    for a in filter["actions"].as_array().cloned().unwrap_or_default() {
        let kind = a["kind"].as_str().unwrap_or("");
        let value = &a["value"];
        match kind {
            "moveTo" => {
                if let Some(fid) = value.as_i64().or_else(|| value.as_str().and_then(|s| s.parse().ok())) {
                    crate::commands::move_everywhere(conn, &[msg_id], fid)?;
                    keep_going = false;
                }
            }
            "copyTo" => {
                if let Some(fid) = value.as_i64().or_else(|| value.as_str().and_then(|s| s.parse().ok())) {
                    crate::commands::copy_everywhere(conn, msg_id, fid)?;
                }
            }
            "addTag" => {
                let tag = value.as_str().unwrap_or("");
                if !tag.is_empty() {
                    let tags: String = conn
                        .query_row("SELECT tags FROM messages WHERE id=?1", [msg_id], |r| r.get(0))
                        .map_err(err)?;
                    let mut list = db::split_tags(&tags);
                    if !list.iter().any(|t| t == tag) {
                        list.push(tag.to_string());
                    }
                    conn.execute("UPDATE messages SET tags=?2 WHERE id=?1", params![msg_id, list.join(",")]).map_err(err)?;
                }
            }
            "markRead" => {
                conn.execute("UPDATE messages SET is_read=1 WHERE id=?1", [msg_id]).map_err(err)?;
                crate::commands::flag_everywhere(conn, &[msg_id], "read");
            }
            "markUnread" => {
                conn.execute("UPDATE messages SET is_read=0 WHERE id=?1", [msg_id]).map_err(err)?;
                crate::commands::flag_everywhere(conn, &[msg_id], "unread");
            }
            "star" => {
                conn.execute("UPDATE messages SET starred=1 WHERE id=?1", [msg_id]).map_err(err)?;
                crate::commands::flag_everywhere(conn, &[msg_id], "star");
            }
            "setPriority" => {
                let p: i64 = value.as_i64().or_else(|| value.as_str().and_then(|s| s.parse().ok())).unwrap_or(3);
                conn.execute("UPDATE messages SET priority=?2 WHERE id=?1", params![msg_id, p]).map_err(err)?;
            }
            "markJunk" => {
                crate::junk::classify_message(conn, msg_id, true)?;
            }
            "markNotJunk" => {
                crate::junk::classify_message(conn, msg_id, false)?;
            }
            "delete" => {
                let acc: i64 = conn
                    .query_row("SELECT account_id FROM messages WHERE id=?1", [msg_id], |r| r.get(0))
                    .map_err(err)?;
                let trash = db::ensure_role_folder(conn, acc, "trash")?;
                crate::commands::move_everywhere(conn, &[msg_id], trash)?;
                keep_going = false;
            }
            "stop" => keep_going = false,
            _ => {}
        }
        if !keep_going && kind != "stop" {
            // moved/deleted: remaining actions still make sense only for tags/flags already done
        }
    }
    Ok(keep_going)
}

pub fn account_filters(conn: &Connection, account_id: i64) -> R<Vec<Value>> {
    let mut list: Vec<(i64, Value)> = db::records(conn, "filter")?
        .into_iter()
        .filter(|r| r.parent_id == account_id)
        .map(|r| {
            let mut v = r.data.clone();
            v["id"] = Value::from(r.id);
            (v["order"].as_i64().unwrap_or(r.id), v)
        })
        .collect();
    list.sort_by_key(|(o, _)| *o);
    Ok(list.into_iter().map(|(_, v)| v).collect())
}

/// Runs the enabled filters of an account that fire on a given trigger
/// ("newMail" / "afterSend" / "manual") against one message.
pub fn run_for_message(conn: &Connection, account_id: i64, msg_id: i64, trigger: &str) -> R<usize> {
    let mut hits = 0;
    for f in account_filters(conn, account_id)? {
        if !f["enabled"].as_bool().unwrap_or(true) {
            continue;
        }
        let fires = match trigger {
            "newMail" => f["onNewMail"].as_bool().unwrap_or(true),
            "afterSend" => f["afterSend"].as_bool().unwrap_or(false),
            _ => true,
        };
        if !fires {
            continue;
        }
        if matches(conn, &f, msg_id)? {
            hits += 1;
            if !apply_actions(conn, &f, msg_id)? {
                break;
            }
        }
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn groups_of_and_and_or() {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        c.execute("INSERT INTO accounts(id,name,email,kind) VALUES (1,'A','a@x.org','imap')", []).unwrap();
        c.execute("INSERT INTO folders(id,account_id,name,role,remote_path) VALUES (1,1,'Inbox','inbox','')", []).unwrap();
        let put = |from: &str, subject: &str| db::insert_message(&c, &db::NewMessage { folder_id: 1, account_id: 1, from_addr: from.into(), subject: subject.into(), date: 1, ..Default::default() }).unwrap();
        let (bill, news, other) = (put("shop@x.org", "Invoice 5"), put("shop@x.org", "Our news"), put("friend@y.org", "Invoice for you"));
        let has = |f: &str, v: &str| json!({"field": f, "op": "contains", "value": v});
        let hits = |f: Value| [bill, news, other].map(|id| matches(&c, &f, id).unwrap());
        // from the shop AND (invoice OR receipt)
        let either = json!({"matchAll": false, "conditions": [has("subject", "invoice"), has("subject", "receipt")]});
        assert_eq!(hits(json!({"matchAll": true, "conditions": [has("from", "shop@"), either]})), [true, false, false]);
        // a friend OR (shop AND news)
        let both = json!({"matchAll": true, "conditions": [has("from", "shop"), has("subject", "news")]});
        assert_eq!(hits(json!({"matchAll": false, "conditions": [has("from", "friend"), both.clone()]})), [false, true, true]);
        let mut not = both;
        not["not"] = json!(true);
        assert_eq!(hits(json!({"matchAll": true, "conditions": [has("from", "shop"), not]})), [true, false, false]);
        // an empty group changes nothing, and alone it matches nothing
        let empty = json!({"matchAll": true, "conditions": []});
        assert_eq!(hits(json!({"matchAll": true, "conditions": [has("from", "shop"), empty]})), [true, true, false]);
        assert_eq!(hits(json!({"matchAll": true, "conditions": [empty]})), [false; 3]);
        assert_eq!(hits(json!({"matchAll": false, "conditions": [empty, has("from", "friend")]})), [false, false, true]);
        // plain lists as before
        assert_eq!(hits(json!({"conditions": [has("from", "shop"), has("subject", "invoice")]})), [true, false, false]);
        assert_eq!(hits(json!({"conditions": []})), [false; 3]);
    }
}
