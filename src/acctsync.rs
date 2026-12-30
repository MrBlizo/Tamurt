//! Contacts and tasks of a Google or Outlook account, synced like its calendar
//! (see calsync.rs, which runs this after the events and shares its sign-in).
//!
//! - Contacts: Google People API / Outlook contacts, into an address book of their own
//!   ("you@gmail.com").
//! - Tasks: Google Tasks' default list / Microsoft To Do's "Tasks" list, into the
//!   account's synced calendar (Tamurt keeps tasks in calendars).
//!
//! Both are small, so every sync looks at all of them: what the server has is brought
//! in, except copies changed in Tamurt that still wait to be sent (`dirty`).

use crate::calsync::{call, enc, local_date, local_midnight};
use crate::db::{self, Account, Record};
use chrono::{Local, NaiveDate, TimeZone};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

type R<T> = Result<T, String>;

const PEOPLE: &str = "https://people.googleapis.com/v1";
const PERSON_FIELDS: &str = "names,nicknames,emailAddresses,phoneNumbers,organizations,urls,addresses,birthdays,biographies";
const GTASKS: &str = "https://tasks.googleapis.com/tasks/v1/lists/@default/tasks";
/// A sub-task is a "step" of its task in Microsoft To Do; both ids make up its id here.
const STEP: &str = "/step/";
const GRAPH: &str = "https://graph.microsoft.com/v1.0/me";

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// The account's own address book in Tamurt, if it has one.
pub fn book_of(conn: &Connection, account_id: i64) -> R<Option<Record>> {
    Ok(db::records(conn, "book")?.into_iter().find(|r| r.data["sync"]["accountId"].as_i64() == Some(account_id)))
}

/// The account an address book is synced with.
pub fn synced_book(conn: &Connection, book_id: i64) -> Option<i64> {
    let data: String = conn.query_row("SELECT data FROM records WHERE id=?1 AND kind='book'", [book_id], |r| r.get(0)).ok()?;
    serde_json::from_str::<Value>(&data).ok()?["sync"]["accountId"].as_i64()
}

fn ensure_book(conn: &Connection, acc: &Account) -> R<Record> {
    if let Some(b) = book_of(conn, acc.id)? {
        return Ok(b);
    }
    let rec = Record { id: 0, kind: "book".into(), parent_id: 0, data: json!({ "name": acc.email, "kind": "personal", "sync": { "accountId": acc.id } }) };
    let id = db::save_record(conn, &rec)?;
    Ok(Record { id, ..rec })
}

pub fn contact_url(provider: &str, id: &str) -> String {
    if provider == "google-calendar" { format!("{PEOPLE}/{id}:deleteContact") } else { format!("{GRAPH}/contacts/{}", enc(id)) }
}

pub fn task_url(provider: &str, list: &str, id: &str) -> String {
    if provider == "google-calendar" {
        return format!("{GTASKS}/{}", enc(id));
    }
    match id.split_once(STEP) {
        Some((task, step)) => format!("{GRAPH}/todo/lists/{}/tasks/{}/checklistItems/{}", enc(list), enc(task), enc(step)),
        None => format!("{GRAPH}/todo/lists/{}/tasks/{}", enc(list), enc(id)),
    }
}

/// Something from the server, already in Tamurt's terms.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub data: Value,
}

fn display_name(first: &str, last: &str, email: &str) -> String {
    let n = format!("{first} {last}").trim().to_string();
    if n.is_empty() { email.to_string() } else { n }
}

// ---------------------------------------------------------------- contacts: Google

pub fn google_contact(v: &Value) -> Option<Item> {
    let id = v["resourceName"].as_str()?.to_string();
    let s = |path: &[&str]| -> String {
        let mut x = v;
        for p in path {
            x = match p.parse::<usize>() { Ok(i) => &x[i], Err(_) => &x[*p] };
        }
        x.as_str().unwrap_or("").to_string()
    };
    let phone = |kind: &str| v["phoneNumbers"].as_array().and_then(|a| a.iter().find(|p| p["type"].as_str() == Some(kind))).and_then(|p| p["value"].as_str()).unwrap_or("").to_string();
    let any_phone = s(&["phoneNumbers", "0", "value"]);
    let (first, last, email) = (s(&["names", "0", "givenName"]), s(&["names", "0", "familyName"]), s(&["emailAddresses", "0", "value"]));
    let display = { let d = s(&["names", "0", "displayName"]); if d.is_empty() { display_name(&first, &last, &email) } else { d } };
    let mobile = phone("mobile");
    let birthday = v["birthdays"][0]["date"].as_object().map(|d| {
        format!("{:04}-{:02}-{:02}", d.get("year").and_then(|y| y.as_i64()).unwrap_or(1904), d.get("month").and_then(|y| y.as_i64()).unwrap_or(1), d.get("day").and_then(|y| y.as_i64()).unwrap_or(1))
    });
    Some(Item {
        id,
        data: json!({
            "firstName": first, "lastName": last, "displayName": display, "nickname": s(&["nicknames", "0", "value"]),
            "email": email, "email2": s(&["emailAddresses", "1", "value"]),
            "phoneWork": phone("work"), "phoneHome": phone("home"),
            "phoneMobile": if mobile.is_empty() && phone("work").is_empty() && phone("home").is_empty() { any_phone } else { mobile },
            "org": s(&["organizations", "0", "name"]), "jobTitle": s(&["organizations", "0", "title"]), "department": s(&["organizations", "0", "department"]),
            "website": s(&["urls", "0", "value"]),
            "address": s(&["addresses", "0", "streetAddress"]), "city": s(&["addresses", "0", "city"]), "region": s(&["addresses", "0", "region"]),
            "postal": s(&["addresses", "0", "postalCode"]), "country": s(&["addresses", "0", "country"]),
            "birthday": birthday.unwrap_or_default(), "notes": s(&["biographies", "0", "value"]),
            "etag": v["etag"].as_str().unwrap_or(""),
        }),
    })
}

pub fn google_contact_body(d: &Value) -> Value {
    let t = |k: &str| d[k].as_str().unwrap_or("").to_string();
    let some = |v: Vec<Value>| Value::Array(v.into_iter().filter(|x| x.as_object().is_some_and(|o| o.values().any(|v| v.as_str().is_some_and(|s| !s.is_empty()) || v.is_object()))).collect());
    let mut b = json!({
        "names": [{ "givenName": t("firstName"), "familyName": t("lastName") }],
        "nicknames": some(vec![json!({ "value": t("nickname") })]),
        "emailAddresses": some(vec![json!({ "value": t("email") }), json!({ "value": t("email2") })]),
        "phoneNumbers": some(vec![json!({ "value": t("phoneMobile"), "type": "mobile" }), json!({ "value": t("phoneWork"), "type": "work" }), json!({ "value": t("phoneHome"), "type": "home" })]
            .into_iter().filter(|p| !p["value"].as_str().unwrap_or("").is_empty()).collect()),
        "organizations": some(vec![json!({ "name": t("org"), "title": t("jobTitle"), "department": t("department") })]),
        "urls": some(vec![json!({ "value": t("website") })]),
        "addresses": some(vec![json!({ "streetAddress": t("address"), "city": t("city"), "region": t("region"), "postalCode": t("postal"), "country": t("country") })]),
        "biographies": some(vec![json!({ "value": t("notes"), "contentType": "TEXT_PLAIN" })]),
    });
    if let Ok(date) = NaiveDate::parse_from_str(&t("birthday"), "%Y-%m-%d") {
        use chrono::Datelike;
        b["birthdays"] = json!([{ "date": { "year": date.year(), "month": date.month(), "day": date.day() } }]);
    } else {
        b["birthdays"] = json!([]);
    }
    if !t("etag").is_empty() {
        b["etag"] = json!(t("etag"));
    }
    b
}

// ---------------------------------------------------------------- contacts: Outlook

pub fn graph_contact(v: &Value) -> Option<Item> {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let (first, last) = (s("givenName"), s("surname"));
    let email = v["emailAddresses"][0]["address"].as_str().unwrap_or("").to_string();
    let display = { let d = s("displayName"); if d.is_empty() { display_name(&first, &last, &email) } else { d } };
    let a = &v["homeAddress"];
    Some(Item {
        id: v["id"].as_str()?.to_string(),
        data: json!({
            "firstName": first, "lastName": last, "displayName": display, "nickname": s("nickName"),
            "email": email, "email2": v["emailAddresses"][1]["address"].as_str().unwrap_or(""),
            "phoneWork": v["businessPhones"][0].as_str().unwrap_or(""), "phoneHome": v["homePhones"][0].as_str().unwrap_or(""), "phoneMobile": s("mobilePhone"),
            "org": s("companyName"), "jobTitle": s("jobTitle"), "department": s("department"), "website": s("businessHomePage"),
            "address": a["street"].as_str().unwrap_or(""), "city": a["city"].as_str().unwrap_or(""), "region": a["state"].as_str().unwrap_or(""),
            "postal": a["postalCode"].as_str().unwrap_or(""), "country": a["countryOrRegion"].as_str().unwrap_or(""),
            "birthday": v["birthday"].as_str().map(|b| b.chars().take(10).collect::<String>()).unwrap_or_default(),
            "notes": s("personalNotes"),
        }),
    })
}

pub fn graph_contact_body(d: &Value) -> Value {
    let t = |k: &str| d[k].as_str().unwrap_or("").to_string();
    let one = |k: &str| if t(k).is_empty() { json!([]) } else { json!([t(k)]) };
    let emails: Vec<Value> = ["email", "email2"].iter().filter(|k| !t(k).is_empty()).map(|k| json!({ "address": t(k), "name": t("displayName") })).collect();
    json!({
        "givenName": t("firstName"), "surname": t("lastName"), "displayName": t("displayName"), "nickName": t("nickname"),
        "emailAddresses": emails, "businessPhones": one("phoneWork"), "homePhones": one("phoneHome"), "mobilePhone": t("phoneMobile"),
        "companyName": t("org"), "jobTitle": t("jobTitle"), "department": t("department"), "businessHomePage": t("website"),
        "homeAddress": { "street": t("address"), "city": t("city"), "state": t("region"), "postalCode": t("postal"), "countryOrRegion": t("country") },
        "birthday": if t("birthday").len() == 10 { json!(format!("{}T00:00:00Z", t("birthday"))) } else { Value::Null },
        "personalNotes": t("notes"),
    })
}

// ---------------------------------------------------------------- tasks

/// Neither service keeps the time of a task, only its day: the time it has in Tamurt stays.
fn with_time(ours: &Value, theirs: &Value) -> Value {
    let (Some(a), Some(b)) = (ours.as_i64(), theirs.as_i64()) else { return theirs.clone() };
    let at = |ms: i64| Local.timestamp_millis_opt(ms).earliest();
    let kept = at(a).zip(at(b)).and_then(|(a, b)| b.date_naive().and_time(a.time()).and_local_timezone(Local).earliest());
    kept.map_or_else(|| theirs.clone(), |t| json!(t.timestamp_millis()))
}

fn due_from_date(s: &str) -> Option<i64> {
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok().map(local_midnight)
}

pub fn google_task(v: &Value) -> Option<Item> {
    if v["deleted"].as_bool() == Some(true) || v["title"].as_str().unwrap_or("").is_empty() && v["notes"].is_null() {
        return None;
    }
    let done = v["status"].as_str() == Some("completed");
    Some(Item {
        id: v["id"].as_str()?.to_string(),
        data: json!({
            "title": v["title"].as_str().unwrap_or(""), "description": v["notes"].as_str().unwrap_or(""),
            "due": v["due"].as_str().and_then(due_from_date), "completed": done, "percent": if done { 100 } else { 0 },
            "uid": v["id"].as_str().unwrap_or(""), "parentUid": v["parent"].as_str().unwrap_or(""),
            "completedAt": v["completed"].as_str().and_then(|c| chrono::DateTime::parse_from_rfc3339(c).ok()).map(|t| t.timestamp_millis()),
        }),
    })
}

pub fn google_task_body(d: &Value) -> Value {
    let done = d["completed"].as_bool().unwrap_or(false);
    json!({
        "title": d["title"].as_str().unwrap_or(""),
        "notes": d["description"].as_str().unwrap_or(""),
        "status": if done { "completed" } else { "needsAction" },
        "due": d["due"].as_i64().map(|ms| format!("{}T00:00:00.000Z", local_date(ms).format("%Y-%m-%d"))),
    })
}

pub fn graph_task(v: &Value, list: &str) -> Option<Item> {
    let done = v["status"].as_str() == Some("completed");
    let priority = match v["importance"].as_str() { Some("high") => 1, Some("low") => 9, _ => 5 };
    Some(Item {
        id: v["id"].as_str()?.to_string(),
        data: json!({
            "title": v["title"].as_str().unwrap_or(""), "description": v["body"]["content"].as_str().unwrap_or("").trim(),
            "due": v["dueDateTime"]["dateTime"].as_str().and_then(due_from_date), "completed": done,
            "percent": if done { 100 } else if v["status"].as_str() == Some("inProgress") { 50 } else { 0 },
            "priority": priority, "remoteList": list, "uid": v["id"].as_str().unwrap_or(""), "parentUid": "",
        }),
    })
}

/// The steps of a To Do task, as sub-tasks.
pub fn graph_steps(v: &Value, list: &str) -> Vec<Item> {
    let task = v["id"].as_str().unwrap_or("");
    v["checklistItems"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let id = format!("{task}{STEP}{}", i["id"].as_str()?);
            let done = i["isChecked"].as_bool().unwrap_or(false);
            Some(Item { data: json!({ "title": i["displayName"].as_str().unwrap_or(""), "completed": done, "percent": if done { 100 } else { 0 }, "remoteList": list, "uid": id, "parentUid": task }), id })
        })
        .collect()
}

pub fn graph_task_body(d: &Value) -> Value {
    let done = d["completed"].as_bool().unwrap_or(false);
    let p = d["priority"].as_i64().unwrap_or(5);
    json!({
        "title": d["title"].as_str().unwrap_or(""),
        "body": { "content": d["description"].as_str().unwrap_or(""), "contentType": "text" },
        "status": if done { "completed" } else if d["percent"].as_i64().unwrap_or(0) > 0 { "inProgress" } else { "notStarted" },
        "importance": if p <= 3 { "high" } else if p >= 7 { "low" } else { "normal" },
        "dueDateTime": d["due"].as_i64().map(|ms| json!({ "dateTime": format!("{}T00:00:00", local_date(ms).format("%Y-%m-%d")), "timeZone": "UTC" })),
    })
}

// ---------------------------------------------------------------- merging and syncing

/// Brings the server's whole list into `parent` (records of `kind`): new ones added, changed
/// ones updated, ones gone from the server removed; copies changed in Tamurt and not yet sent
/// stay as they are. Fields Tamurt has and the server doesn't (favorite, …) are kept.
pub fn merge_all(conn: &Connection, kind: &str, parent: i64, remote: &[Item]) -> R<(usize, usize, usize)> {
    let local: Vec<Record> = db::records(conn, kind)?.into_iter().filter(|r| r.parent_id == parent).collect();
    let by_remote: HashMap<String, &Record> = local.iter().filter_map(|r| Some((r.data["remoteId"].as_str().filter(|s| !s.is_empty())?.to_string(), r))).collect();
    let (mut added, mut changed, mut removed) = (0, 0, 0);
    let mut seen = HashSet::new();
    for it in remote {
        seen.insert(it.id.clone());
        match by_remote.get(&it.id) {
            Some(rec) if rec.data["dirty"].as_bool() == Some(true) => {}
            Some(rec) => {
                let mut d = rec.data.clone();
                let mut diff = false;
                for (k, v) in it.data.as_object().into_iter().flatten() {
                    let v = &if k == "due" { with_time(&d[k], v) } else { v.clone() };
                    if d[k] != *v {
                        d[k] = v.clone();
                        diff = true;
                    }
                }
                if diff {
                    db::save_record(conn, &Record { data: d, ..(*rec).clone() })?;
                    changed += 1;
                }
            }
            None => {
                let mut d = it.data.clone();
                d["remoteId"] = json!(it.id);
                db::save_record(conn, &Record { id: 0, kind: kind.into(), parent_id: parent, data: d })?;
                added += 1;
            }
        }
    }
    for rec in &local {
        if let Some(id) = rec.data["remoteId"].as_str().filter(|s| !s.is_empty()) {
            if !seen.contains(id) && !crate::calsync::just_sent(id) && rec.data["dirty"].as_bool() != Some(true) {
                conn.execute("DELETE FROM records WHERE id=?1", [rec.id]).map_err(err)?;
                removed += 1;
            }
        }
    }
    Ok((added, changed, removed))
}

fn sent(conn: &Connection, rec: Record, id: &str, extra: &[(&str, Value)]) -> R<()> {
    let mut set = vec![("remoteId", json!(id))];
    set.extend(extra.iter().cloned());
    crate::calsync::settle(conn, &rec, &rec.data, &set)
}

pub fn sync_contacts(conn: &Connection, acc: &Account, provider: &str, token: &str) -> R<()> {
    let book = ensure_book(conn, acc)?;
    let google = provider == "google-calendar";
    for rec in db::records(conn, "contact")?.into_iter().filter(|r| r.parent_id == book.id && r.data["dirty"].as_bool() == Some(true)) {
        let id = rec.data["remoteId"].as_str().unwrap_or("").to_string();
        if google {
            let mut d = rec.data.clone();
            let v = if id.is_empty() {
                call(provider, "POST", &format!("{PEOPLE}/people:createContact?personFields={PERSON_FIELDS}"), token, Some(&google_contact_body(&d)))?
            } else {
                // Google wants the latest etag with every change
                let now = call(provider, "GET", &format!("{PEOPLE}/{id}?personFields=names"), token, None)?;
                d["etag"] = now["etag"].clone();
                call(provider, "PATCH", &format!("{PEOPLE}/{id}:updateContact?updatePersonFields={PERSON_FIELDS}&personFields={PERSON_FIELDS}"), token, Some(&google_contact_body(&d)))?
            };
            let new_id = v["resourceName"].as_str().unwrap_or(&id).to_string();
            sent(conn, rec, &new_id, &[("etag", v["etag"].clone())])?;
        } else {
            let body = graph_contact_body(&rec.data);
            let v = if id.is_empty() {
                call(provider, "POST", &format!("{GRAPH}/contacts"), token, Some(&body))?
            } else {
                call(provider, "PATCH", &format!("{GRAPH}/contacts/{}", enc(&id)), token, Some(&body))?
            };
            let new_id = v["id"].as_str().unwrap_or(&id).to_string();
            sent(conn, rec, &new_id, &[])?;
        }
    }
    let mut remote = vec![];
    if google {
        let mut page = String::new();
        for _ in 0..50 {
            let url = format!(
                "{PEOPLE}/people/me/connections?personFields={PERSON_FIELDS}&pageSize=1000{}",
                if page.is_empty() { String::new() } else { format!("&pageToken={}", enc(&page)) }
            );
            let v = call(provider, "GET", &url, token, None)?;
            remote.extend(v["connections"].as_array().into_iter().flatten().filter_map(google_contact));
            match v["nextPageToken"].as_str() {
                Some(p) if !p.is_empty() => page = p.to_string(),
                _ => break,
            }
        }
    } else {
        let mut url = format!("{GRAPH}/contacts?$top=500");
        for _ in 0..50 {
            let v = call(provider, "GET", &url, token, None)?;
            remote.extend(v["value"].as_array().into_iter().flatten().filter_map(graph_contact));
            match v["@odata.nextLink"].as_str() {
                Some(n) => url = n.to_string(),
                None => break,
            }
        }
    }
    merge_all(conn, "contact", book.id, &remote)?;
    Ok(())
}

fn todo_list(provider: &str, token: &str) -> R<String> {
    let v = call(provider, "GET", &format!("{GRAPH}/todo/lists"), token, None)?;
    let lists = v["value"].as_array().cloned().unwrap_or_default();
    lists
        .iter()
        .find(|l| l["wellknownListName"].as_str() == Some("defaultList"))
        .or(lists.first())
        .and_then(|l| l["id"].as_str())
        .map(String::from)
        .ok_or_else(|| "Microsoft To Do has no task list.".to_string())
}

/// A task got its id from the server: its sub-tasks point to that id from now on.
fn task_sent(conn: &Connection, rec: Record, id: &str, list: &str) -> R<()> {
    let old = rec.data["uid"].as_str().unwrap_or("").to_string();
    let parent = rec.parent_id;
    let mut extra = vec![("uid", json!(id))];
    if !list.is_empty() {
        extra.push(("remoteList", json!(list)));
    }
    sent(conn, rec, id, &extra)?;
    if !old.is_empty() && old != id {
        // and so does the place it has on the hours of a day
        conn.execute("UPDATE records SET data=json_set(data,'$.taskUid',?2) WHERE kind='event' AND json_extract(data,'$.taskUid')=?1", rusqlite::params![old, id]).map_err(err)?;
        conn.execute(
            "UPDATE records SET data=json_set(data,'$.parentUid',?3) WHERE kind='task' AND parent_id=?1 AND json_extract(data,'$.parentUid')=?2",
            rusqlite::params![parent, old, id],
        )
        .map_err(err)?;
    }
    Ok(())
}

fn send_task(conn: &Connection, provider: &str, token: &str, list: &str, rec: Record) -> R<()> {
    let id = rec.data["remoteId"].as_str().unwrap_or("").to_string();
    let parent_uid = rec.data["parentUid"].as_str().unwrap_or("").to_string();
    // the task it belongs to, as the server knows it
    let parent: String = if parent_uid.is_empty() {
        String::new()
    } else {
        conn.query_row(
            "SELECT COALESCE(json_extract(data,'$.remoteId'),'') FROM records WHERE kind='task' AND parent_id=?1 AND json_extract(data,'$.uid')=?2",
            rusqlite::params![rec.parent_id, parent_uid],
            |r| r.get(0),
        )
        .unwrap_or_default()
    };
    if provider == "google-calendar" {
        let body = google_task_body(&rec.data);
        let at = if parent.is_empty() { String::new() } else { format!("?parent={}", enc(&parent)) };
        let v = if id.is_empty() {
            call(provider, "POST", &format!("{GTASKS}{at}"), token, Some(&body))?
        } else {
            let v = call(provider, "PATCH", &task_url(provider, "", &id), token, Some(&body))?;
            if v["parent"].as_str().unwrap_or("") != parent {
                call(provider, "POST", &format!("{}/move{at}", task_url(provider, "", &id)), token, Some(&json!({})))?;
            }
            v
        };
        let new_id = v["id"].as_str().unwrap_or(&id).to_string();
        return task_sent(conn, rec, &new_id, "");
    }
    let step = !parent.is_empty() && !parent.contains(STEP);
    // a task that became a step, or the other way round, is made anew
    let fits = !id.is_empty() && if step { id.starts_with(&format!("{parent}{STEP}")) } else { !id.contains(STEP) };
    let body = if step {
        json!({ "displayName": rec.data["title"].as_str().unwrap_or(""), "isChecked": rec.data["completed"].as_bool().unwrap_or(false) })
    } else {
        graph_task_body(&rec.data)
    };
    let v = if fits {
        call(provider, "PATCH", &task_url(provider, list, &id), token, Some(&body))?
    } else {
        let all = format!("{GRAPH}/todo/lists/{}/tasks", enc(list));
        let url = if step { format!("{all}/{}/checklistItems", enc(&parent)) } else { all };
        call(provider, "POST", &url, token, Some(&body))?
    };
    if !fits && !id.is_empty() {
        call(provider, "DELETE", &task_url(provider, list, &id), token, None)?;
    }
    let got = v["id"].as_str().unwrap_or("").to_string();
    let new_id = if fits { id } else if step { format!("{parent}{STEP}{got}") } else { got };
    task_sent(conn, rec, &new_id, list)
}

pub fn sync_tasks(conn: &Connection, acc: &Account, provider: &str, token: &str, calendar: i64) -> R<()> {
    let _ = acc;
    let google = provider == "google-calendar";
    let list = if google { String::new() } else { todo_list(provider, token)? };
    // tasks before their sub-tasks, which need to know their id
    for sub in [false, true] {
        let waiting = db::records(conn, "task")?.into_iter().filter(|r| r.parent_id == calendar && r.data["dirty"].as_bool() == Some(true));
        for rec in waiting.filter(|r| !r.data["parentUid"].as_str().unwrap_or("").is_empty() == sub) {
            send_task(conn, provider, token, &list, rec)?;
        }
    }
    let mut remote = vec![];
    if google {
        let mut page = String::new();
        for _ in 0..50 {
            let url = format!("{GTASKS}?showCompleted=true&showHidden=true&maxResults=100{}", if page.is_empty() { String::new() } else { format!("&pageToken={}", enc(&page)) });
            let v = call(provider, "GET", &url, token, None)?;
            remote.extend(v["items"].as_array().into_iter().flatten().filter_map(google_task));
            match v["nextPageToken"].as_str() {
                Some(p) if !p.is_empty() => page = p.to_string(),
                _ => break,
            }
        }
    } else {
        let mut url = format!("{GRAPH}/todo/lists/{}/tasks?$top=100&$expand=checklistItems", enc(&list));
        for _ in 0..100 {
            let v = call(provider, "GET", &url, token, None)?;
            for t in v["value"].as_array().into_iter().flatten() {
                remote.extend(graph_task(t, &list));
                remote.extend(graph_steps(t, &list));
            }
            match v["@odata.nextLink"].as_str() {
                Some(n) => url = n.to_string(),
                None => break,
            }
        }
    }
    merge_all(conn, "task", calendar, &remote)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_contacts_go_both_ways() {
        let c = google_contact(&json!({
            "resourceName": "people/c42", "etag": "%E1",
            "names": [{ "givenName": "Ahmad", "familyName": "Tirmidzi", "displayName": "Ahmad Tirmidzi" }],
            "emailAddresses": [{ "value": "ahmad@unibe.ch" }],
            "phoneNumbers": [{ "value": "+41 31 000 00 00", "type": "work" }],
            "organizations": [{ "name": "Universität Bern", "title": "PhD student" }],
            "birthdays": [{ "date": { "year": 1997, "month": 3, "day": 9 } }]
        }))
        .unwrap();
        assert_eq!(c.id, "people/c42");
        assert_eq!(c.data["displayName"], "Ahmad Tirmidzi");
        assert_eq!(c.data["phoneWork"], "+41 31 000 00 00");
        assert_eq!(c.data["org"], "Universität Bern");
        assert_eq!(c.data["birthday"], "1997-03-09");
        let b = google_contact_body(&c.data);
        assert_eq!(b["names"][0]["givenName"], "Ahmad");
        assert_eq!(b["emailAddresses"].as_array().unwrap().len(), 1, "empty second address left out");
        assert_eq!(b["phoneNumbers"][0]["type"], "work");
        assert_eq!(b["birthdays"][0]["date"]["month"], 3);
        assert_eq!(b["etag"], "%E1");
        // a contact with a phone number only
        let p = google_contact(&json!({ "resourceName": "people/c7", "phoneNumbers": [{ "value": "079" }] })).unwrap();
        assert_eq!(p.data["phoneMobile"], "079");
    }

    #[test]
    fn outlook_contacts_go_both_ways() {
        let c = graph_contact(&json!({
            "id": "AAMkC", "givenName": "Fatima", "surname": "Zahra", "displayName": "",
            "emailAddresses": [{ "address": "fz@example.org" }], "mobilePhone": "+212 600", "birthday": "1999-05-01T00:00:00Z",
            "homeAddress": { "city": "Fez" }
        }))
        .unwrap();
        assert_eq!(c.data["displayName"], "Fatima Zahra");
        assert_eq!(c.data["birthday"], "1999-05-01");
        assert_eq!(c.data["city"], "Fez");
        let b = graph_contact_body(&c.data);
        assert_eq!(b["emailAddresses"][0]["address"], "fz@example.org");
        assert_eq!(b["birthday"], "1999-05-01T00:00:00Z");
        assert_eq!(b["homePhones"], json!([]));
    }

    #[test]
    fn tasks_go_both_ways() {
        let g = google_task(&json!({ "id": "t1", "title": "Write report", "notes": "draft", "status": "needsAction", "due": "2027-01-15T00:00:00.000Z" })).unwrap();
        assert_eq!(g.data["due"], local_midnight(NaiveDate::from_ymd_opt(2027, 1, 15).unwrap()));
        assert_eq!(g.data["completed"], false);
        let gb = google_task_body(&json!({ "title": "Write report", "completed": true, "due": g.data["due"] }));
        assert_eq!(gb["status"], "completed");
        assert_eq!(gb["due"], "2027-01-15T00:00:00.000Z");
        assert!(google_task(&json!({ "id": "x", "deleted": true, "title": "gone" })).is_none());
        let m = graph_task(&json!({ "id": "T", "title": "Order samples", "status": "inProgress", "importance": "high",
            "dueDateTime": { "dateTime": "2027-02-01T00:00:00.0000000", "timeZone": "UTC" }, "body": { "content": " Pt, Ir " } }), "L1").unwrap();
        assert_eq!((m.data["priority"].as_i64(), m.data["percent"].as_i64()), (Some(1), Some(50)));
        assert_eq!(m.data["description"], "Pt, Ir");
        assert_eq!(m.data["remoteList"], "L1");
        let mb = graph_task_body(&m.data);
        assert_eq!(mb["importance"], "high");
        assert_eq!(mb["status"], "inProgress");
        assert_eq!(mb["dueDateTime"]["dateTime"], "2027-02-01T00:00:00");
    }

    #[test]
    fn whole_lists_are_merged() {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        let book = db::save_record(&c, &Record { id: 0, kind: "book".into(), parent_id: 0, data: json!({ "name": "me@gmail.com", "sync": { "accountId": 3 } }) }).unwrap();
        let it = |id: &str, name: &str| Item { id: id.into(), data: json!({ "displayName": name, "email": format!("{id}@x.org") }) };
        assert_eq!(merge_all(&c, "contact", book, &[it("a", "Amina"), it("b", "Badr")]).unwrap(), (2, 0, 0));
        // favorite is Tamurt's own: kept when the server's copy changes
        let mut rec = db::records(&c, "contact").unwrap().into_iter().find(|r| r.data["remoteId"] == "a").unwrap();
        rec.data["favorite"] = json!(true);
        db::save_record(&c, &rec).unwrap();
        assert_eq!(merge_all(&c, "contact", book, &[it("a", "Amina H.")]).unwrap(), (0, 1, 1));
        let left = db::records(&c, "contact").unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].data["displayName"], "Amina H.");
        assert_eq!(left[0].data["favorite"], true);
        assert_eq!(synced_book(&c, book), Some(3));
        // a contact saved in Tamurt is queued, and its deletion too
        assert_eq!(crate::calsync::note_saved(&c, left[0].id), Some(3));
        assert_eq!(crate::calsync::note_deleting(&c, left[0].id), Some(3));
        let q = db::records(&c, "caldel").unwrap();
        assert_eq!((q[0].data["what"].as_str(), q[0].data["remoteId"].as_str()), (Some("contact"), Some("a")));
    }

    #[test]
    fn sub_tasks_follow_their_task() {
        let g = google_task(&json!({ "id": "c", "title": "Figures", "parent": "p", "status": "needsAction" })).unwrap();
        assert_eq!((g.data["uid"].as_str(), g.data["parentUid"].as_str()), (Some("c"), Some("p")));
        let steps = graph_steps(&json!({ "id": "T", "checklistItems": [{ "id": "1", "displayName": "Call", "isChecked": true }] }), "L");
        assert_eq!((steps[0].id.as_str(), steps[0].data["completed"].as_bool(), steps[0].data["parentUid"].as_str()), ("T/step/1", Some(true), Some("T")));
        assert_eq!(task_url("microsoft-calendar", "L", "T/step/1"), format!("{GRAPH}/todo/lists/L/tasks/T/checklistItems/1"));
        // a task made in Tamurt gets the server's id, and its sub-tasks follow
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        let t = |uid: &str, parent: &str| Record { id: 0, kind: "task".into(), parent_id: 3, data: json!({ "title": "x", "uid": uid, "parentUid": parent, "dirty": true }) };
        let p = t("local-1", "");
        let id = db::save_record(&c, &p).unwrap();
        db::save_record(&c, &t("local-2", "local-1")).unwrap();
        task_sent(&c, Record { id, ..p }, "server-9", "").unwrap();
        let all = db::records(&c, "task").unwrap();
        assert_eq!((all[0].data["uid"].as_str(), all[0].data["dirty"].is_null(), all[1].data["parentUid"].as_str()), (Some("server-9"), true, Some("server-9")));
    }

    /// Google and Microsoft give back only the day of a task: its time stays, also on a new day.
    #[test]
    fn the_time_of_a_task_survives_a_sync() {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        let at = |d: u32, h: u32, m: u32| Local.with_ymd_and_hms(2027, 1, d, h, m, 0).unwrap().timestamp_millis();
        db::save_record(&c, &Record { id: 0, kind: "task".into(), parent_id: 3, data: json!({ "title": "Call", "remoteId": "t", "uid": "t", "due": at(15, 14, 30) }) }).unwrap();
        let from = |due: &str| vec![google_task(&json!({ "id": "t", "title": "Call", "status": "needsAction", "due": due })).unwrap()];
        merge_all(&c, "task", 3, &from("2027-01-15T00:00:00.000Z")).unwrap();
        assert_eq!(db::records(&c, "task").unwrap()[0].data["due"], at(15, 14, 30));
        merge_all(&c, "task", 3, &from("2027-01-18T00:00:00.000Z")).unwrap();
        assert_eq!(db::records(&c, "task").unwrap()[0].data["due"], at(18, 14, 30), "moved to another day there");
    }

    /// The hours a task was given on a day know it by its new id too.
    #[test]
    fn a_planned_task_keeps_its_hours_when_it_gets_an_id() {
        let c = Connection::open_in_memory().unwrap();
        db::migrate(&c).unwrap();
        let t = Record { id: 0, kind: "task".into(), parent_id: 3, data: json!({ "title": "x", "uid": "mine", "dirty": true }) };
        let id = db::save_record(&c, &t).unwrap();
        db::save_record(&c, &Record { id: 0, kind: "event".into(), parent_id: 3, data: json!({ "title": "x", "taskUid": "mine" }) }).unwrap();
        task_sent(&c, Record { id, ..t }, "theirs", "").unwrap();
        assert_eq!(db::records(&c, "event").unwrap()[0].data["taskUid"], "theirs");
    }
}
