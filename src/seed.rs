//! First-run sample data so every feature can be tried right away.

use crate::db::{self, err, NewMessage, Record, R};
use rusqlite::{params, Connection};
use serde_json::json;

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;

fn p(paras: &[&str]) -> String {
    paras.iter().map(|s| format!("<p>{s}</p>")).collect::<Vec<_>>().join("\n")
}

pub fn sample_png() -> Vec<u8> {
    let (w, h) = (240u32, 150u32);
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let t = x as f32 / w as f32;
            let s = y as f32 / h as f32;
            let wave = ((x as f32 / 18.0).sin() * 8.0 + 95.0) as u32;
            if y > wave {
                data.extend_from_slice(&[(20.0 + 30.0 * t) as u8, (90.0 + 60.0 * s) as u8, (140.0 + 60.0 * (1.0 - t)) as u8]);
            } else {
                data.extend_from_slice(&[(250.0 - 40.0 * s) as u8, (214.0 - 40.0 * s) as u8, (150.0 + 60.0 * t) as u8]);
            }
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().unwrap();
        wr.write_image_data(&data).unwrap();
    }
    out
}

fn ics(title: &str, start: chrono::DateTime<chrono::Utc>, mins: i64, location: &str) -> Vec<u8> {
    let end = start + chrono::Duration::minutes(mins);
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//MrBlizo//Postwell//EN\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:{}@postwell.example\r\nDTSTART:{}\r\nDTEND:{}\r\nSUMMARY:{}\r\nLOCATION:{}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        start.timestamp(),
        start.format("%Y%m%dT%H%M%SZ"),
        end.format("%Y%m%dT%H%M%SZ"),
        title,
        location
    )
    .into_bytes()
}

struct S {
    acc: usize,
    folder: &'static str,
    from: (&'static str, &'static str),
    to: &'static str,
    subject: &'static str,
    ago: i64,
    body: String,
    read: bool,
    star: bool,
    tags: &'static str,
    reply_of: Option<usize>,
    atts: Vec<(String, String, Vec<u8>)>,
    priority: i64,
}

fn s(acc: usize, folder: &'static str, from: (&'static str, &'static str), subject: &'static str, ago: i64, body: String) -> S {
    S { acc, folder, from, to: "", subject, ago, body, read: true, star: false, tags: "", reply_of: None, atts: vec![], priority: 3 }
}

pub fn seed(conn: &Connection) -> R<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0)).map_err(err)?;
    if count > 0 {
        return Ok(());
    }
    let now = db::now_ms();
    // accounts
    let accs = [
        ("Sam Carter (personal)", "sam.carter@postwell.example", "Sam Carter"),
        ("Northwind Studio", "sam@northwind-studio.example", "Sam Carter"),
    ];
    let mut acc_ids = vec![];
    for (i, (name, email, full)) in accs.iter().enumerate() {
        conn.execute(
            "INSERT INTO accounts(name,email,full_name,kind,in_host,in_port,out_host,out_port,username,check_on_start,sort_order,created)
             VALUES(?1,?2,?3,'demo','demo.postwell.example',993,'demo.postwell.example',465,?2,0,?4,?5)",
            params![name, email, full, i as i64, now],
        )
        .map_err(err)?;
        let id = conn.last_insert_rowid();
        acc_ids.push(id);
        for role in ["inbox", "drafts", "templates", "sent", "archive", "junk", "trash"] {
            db::ensure_role_folder(conn, id, role)?;
        }
        db::save_record(
            conn,
            &Record {
                id: 0,
                kind: "identity".into(),
                parent_id: id,
                data: json!({
                    "name": full, "email": email, "replyTo": "", "organization": if i == 1 { "Northwind Studio" } else { "" },
                    "signature": if i == 1 { "Sam Carter\nLead Designer, Northwind Studio\n+1 555 0142" } else { "Sam" },
                    "signatureHtml": false, "isDefault": true, "composeHtml": true
                }),
            },
        )?;
    }
    db::local_account_id(conn)?;
    let inbox0 = db::folder_by_role(conn, acc_ids[0], "inbox")?.unwrap();
    let inbox1 = db::folder_by_role(conn, acc_ids[1], "inbox")?.unwrap();
    let projects = db::create_folder(conn, acc_ids[1], Some(inbox1), "Projects", "", "")?;
    let harbor = db::create_folder(conn, acc_ids[1], Some(projects), "Harbor Redesign", "", "")?;
    let reading = db::create_folder(conn, acc_ids[0], None, "Reading", "", "")?;
    let receipts = db::create_folder(conn, acc_ids[0], None, "Receipts", "", "")?;
    conn.execute("UPDATE folders SET favorite=1 WHERE id IN (?1,?2)", params![inbox1, harbor]).map_err(err)?;
    let _ = inbox0;

    // tags
    for (i, (key, name, color)) in [
        ("urgent", "Urgent", "#d93838"),
        ("work", "Work", "#e07b00"),
        ("personal", "Personal", "#2e9e4f"),
        ("followup", "Follow up", "#2f6fd6"),
        ("someday", "Someday", "#8a4fd1"),
    ]
    .iter()
    .enumerate()
    {
        db::save_record(conn, &Record { id: 0, kind: "tag".into(), parent_id: 0, data: json!({"key": key, "name": name, "color": color, "order": i}) })?;
    }

    let today = chrono::Utc::now();
    let tomorrow_10 = (today + chrono::Duration::days(1)).date_naive().and_hms_opt(15, 0, 0).unwrap().and_utc();

    let mut list: Vec<S> = vec![];
    // ---- Northwind (work) account: thread about the harbor redesign
    let mut m = s(1, "inbox", ("Priya Natarajan", "priya@northwind-studio.example"), "Harbor redesign: first sketches", 3 * DAY + 2 * HOUR,
        p(&["Hi Sam,", "I've attached the first sketches for the harbor front. The colour story leans on the water: deep teal below, warm sand above.", "Can we go through them before Thursday? I'd like your eye on the wayfinding signs especially.", "Thanks,<br>Priya"]));
    m.tags = "work"; m.atts = vec![("harbor-sketch.png".into(), "image/png".into(), sample_png())];
    list.push(m);
    let mut m = s(1, "sent", ("Sam Carter", "sam@northwind-studio.example"), "Re: Harbor redesign: first sketches", 3 * DAY, p(&["Love the palette. The sign on the pier could be bigger - visitors read it from the boats.", "Thursday works.", "Sam"]));
    m.to = "Priya Natarajan <priya@northwind-studio.example>"; m.reply_of = Some(0);
    list.push(m);
    let mut m = s(1, "inbox", ("Priya Natarajan", "priya@northwind-studio.example"), "Re: Harbor redesign: first sketches", 2 * DAY + 5 * HOUR, p(&["Good call. I made the pier sign 40% larger and moved it to the left post.", "Updated file is in the shared folder."]));
    m.reply_of = Some(1); m.tags = "work";
    list.push(m);
    let mut m = s(1, "inbox", ("Jonas Weber", "jonas.weber@northwind-studio.example"), "Re: Harbor redesign: first sketches", 2 * DAY + 1 * HOUR, p(&["Jumping in - the client asked whether the night version of the signs can glow. Is that in budget?"]));
    m.reply_of = Some(2); m.read = false;
    list.push(m);
    let mut m = s(1, "inbox", ("Mei Lin", "mei.lin@northwind-studio.example"), "Design review moved to tomorrow", 5 * HOUR, p(&["Hi all,", "The design review is moving to tomorrow at 3 pm in the Lighthouse room. Invitation attached.", "Mei"]));
    m.read = false; m.star = true; m.tags = "urgent,work"; m.priority = 2;
    m.atts = vec![("invite.ics".into(), "text/calendar".into(), ics("Design review", tomorrow_10, 60, "Lighthouse room"))];
    list.push(m);
    let mut m = s(1, "inbox", ("Ravi Patel", "ravi@harbor-council.example"), "Budget numbers for Q3", 26 * HOUR, p(&["Sam,", "Here are the numbers we discussed. The signage line is the one that moved.", "Best regards,<br>Ravi Patel<br>Harbor Council"]));
    m.read = false; m.tags = "followup";
    m.atts = vec![("budget-q3.csv".into(), "text/csv".into(), b"Item,Planned,Actual\nSignage,12000,13850\nLighting,8000,7650\nPrinting,2500,2410\n".to_vec())];
    list.push(m);
    let mut m = s(1, "inbox", ("Lena Fischer", "lena@typefoundry.example"), "Licence for the wayfinding typeface", 4 * DAY, p(&["Hello Sam,", "Your studio licence for the typeface is ready. It covers print, signage and web for up to five designers.", "Kind regards,<br>Lena"]));
    list.push(m);
    let mut m = s(1, "inbox", ("Tomas Alvarez", "tomas@northwind-studio.example"), "Agenda for Monday stand-up", 6 * DAY, p(&["Quick agenda attached. Shout if I missed anything."]));
    m.atts = vec![("agenda.txt".into(), "text/plain".into(), b"Monday stand-up\n1. Harbor redesign status\n2. Printer quotes\n3. Holiday rota\n".to_vec())];
    list.push(m);
    let mut m = s(1, "drafts", ("Sam Carter", "sam@northwind-studio.example"), "Night version of the signs", 20 * HOUR, p(&["Hi Jonas,", "Glowing signs are possible with a photoluminescent paint, roughly"]));
    m.to = "Jonas Weber <jonas.weber@northwind-studio.example>";
    list.push(m);
    let mut m = s(1, "archive", ("Priya Natarajan", "priya@northwind-studio.example"), "Moodboard from the coast trip", 40 * DAY, p(&["Photos from the trip - a lot of rust, teal and rope textures."]));
    list.push(m);
    // folder Harbor Redesign
    let mut m = s(1, "harbor", ("Harbor Council", "office@harbor-council.example"), "Signed brief - Harbor front", 12 * DAY, p(&["Please find the signed brief for the Harbor front project.", "We look forward to working with you."]));
    m.tags = "work";
    list.push(m);

    // ---- personal account
    let mut m = s(0, "inbox", ("Jordan Carter", "jordan.carter@postwell.example"), "Dinner on Saturday?", 2 * HOUR, p(&["Hey!", "Are we still on for Saturday? I found a small place by the river that does great dumplings.", "J."]));
    m.read = false; m.tags = "personal";
    list.push(m);
    let mut m = s(0, "inbox", ("Corner Bike Shop", "service@cornerbikes.example"), "Your bike is ready for pickup", 9 * HOUR, p(&["Hi Sam, your bike service is done: new chain, brake pads and a wheel true.", "Total: $86.40. We're open until 6 pm."]));
    m.read = false;
    list.push(m);
    let mut m = s(0, "inbox", ("Elena Rossi", "elena.rossi@postwell.example"), "Photos from the hike", 30 * HOUR, p(&["Here are a few photos from Sunday. The one at the ridge is my favourite!"]));
    m.star = true; m.atts = vec![("ridge.png".into(), "image/png".into(), sample_png())];
    list.push(m);
    let mut m = s(0, "inbox", ("Library Notices", "notices@citylibrary.example"), "Reminder: 2 items due soon", 3 * DAY, p(&["The following items are due in 3 days:", "<ul><li>The Quiet Lighthouse</li><li>Patterns of Water</li></ul>", "You can renew them online."]));
    list.push(m);
    let mut m = s(0, "inbox", ("Jordan Carter", "jordan.carter@postwell.example"), "Re: Mum's birthday", 5 * DAY, p(&["I'll get the flowers if you book the table."]));
    m.tags = "personal";
    list.push(m);
    let mut m = s(0, "reading", ("The Weekly Pixel", "digest@weeklypixel.example"), "The Weekly Pixel: colour, type and tiny tools", 2 * DAY,
        format!("<div style=\"font-family:Georgia,serif;max-width:560px\"><h2 style=\"color:#0e7c86\">The Weekly Pixel</h2><p>This week: why warm greys beat pure greys, three typefaces for small screens and a tiny tool for checking contrast.</p><img src=\"https://images.weeklypixel.example/banner.png\" width=\"520\" height=\"120\" alt=\"banner\"><p>Read on the web or reply to tell us what you think.</p></div>"));
    list.push(m);
    let mut m = s(0, "receipts", ("Riverside Grocers", "receipts@riverside.example"), "Your receipt #20931", 8 * DAY, p(&["Thanks for shopping with us. Total: $42.18"]));
    list.push(m);
    let mut m = s(0, "sent", ("Sam Carter", "sam.carter@postwell.example"), "Mum's birthday", 6 * DAY, p(&["Shall we book somewhere for Mum's birthday? I'm thinking the Italian place."]));
    m.to = "Jordan Carter <jordan.carter@postwell.example>";
    list.push(m);
    let mut m = s(0, "junk", ("Prize Centre", "winner@prize-centre.example"), "CONGRATULATIONS!!! You have WON a $1000 gift card", 20 * HOUR, p(&["Claim your FREE prize now! Click here to verify your account and receive cash bonus. Limited offer, act now!!!"]));
    m.read = false;
    list.push(m);
    let mut m = s(0, "templates", ("Sam Carter", "sam.carter@postwell.example"), "Out of office reply", 30 * DAY, p(&["Hi,", "I'm away until {date} with limited access to mail. I'll reply when I'm back.", "Sam"]));
    list.push(m);

    let mut mids: Vec<String> = vec![];
    let mut ids: Vec<i64> = vec![];
    for (i, sm) in list.iter().enumerate() {
        let acc = acc_ids[sm.acc];
        let folder = match sm.folder {
            "harbor" => harbor,
            "reading" => reading,
            "receipts" => receipts,
            role => db::ensure_role_folder(conn, acc, role)?,
        };
        let to = if sm.to.is_empty() { format!("Sam Carter <{}>", accs[sm.acc].1) } else { sm.to.to_string() };
        let mid = format!("<seed{}.{}@postwell.example>", i, now);
        let (irt, refs) = match sm.reply_of {
            Some(j) => (mids[j].clone(), mids[..=j].join(" ")),
            None => (String::new(), String::new()),
        };
        let nm = NewMessage {
            folder_id: folder,
            account_id: acc,
            message_id: mid.clone(),
            in_reply_to: irt,
            refs,
            from_name: sm.from.0.into(),
            from_addr: sm.from.1.into(),
            to,
            cc: String::new(),
            bcc: String::new(),
            reply_to: String::new(),
            subject: sm.subject.into(),
            date: now - sm.ago,
            body_html: sm.body.clone(),
            body_text: String::new(),
            read: sm.read,
            starred: sm.star,
            priority: sm.priority,
            tags: db::split_tags(sm.tags),
            remote_uid: 0,
            raw: None,
            attachments: sm.atts.clone(),
            compose_meta: String::new(),
        };
        let id = db::insert_message(conn, &nm)?;
        mids.push(mid);
        ids.push(id);
    }
    // mark replied
    conn.execute("UPDATE messages SET replied=1 WHERE id=?1", [ids[0]]).map_err(err)?;
    if let Some(junk_id) = list.iter().position(|m| m.folder == "junk") {
        conn.execute("UPDATE messages SET junk=1, junk_score=100 WHERE id=?1", [ids[junk_id]]).map_err(err)?;
    }

    seed_junk_training(conn)?;

    // filter: newsletters to Reading
    db::save_record(conn, &Record { id: 0, kind: "filter".into(), parent_id: acc_ids[0], data: json!({
        "name": "Newsletters to Reading", "enabled": true, "matchAll": false, "onNewMail": true, "manual": true, "afterSend": false,
        "conditions": [{"field": "from", "op": "contains", "value": "digest@"}, {"field": "subject", "op": "contains", "value": "newsletter"}],
        "actions": [{"kind": "moveTo", "value": reading}], "order": 1
    })})?;
    db::save_record(conn, &Record { id: 0, kind: "filter".into(), parent_id: acc_ids[1], data: json!({
        "name": "Harbor Council mail", "enabled": true, "matchAll": true, "onNewMail": true, "manual": true, "afterSend": false,
        "conditions": [{"field": "from", "op": "contains", "value": "harbor-council.example"}],
        "actions": [{"kind": "addTag", "value": "work"}, {"kind": "star", "value": true}], "order": 1
    })})?;

    // address books & contacts
    let personal = db::save_record(conn, &Record { id: 0, kind: "book".into(), parent_id: 0, data: json!({"name": "Personal Contacts", "kind": "personal"}) })?;
    let collected = db::save_record(conn, &Record { id: 0, kind: "book".into(), parent_id: 0, data: json!({"name": "Collected Addresses", "kind": "collected"}) })?;
    let people = [
        ("Priya", "Natarajan", "priya@northwind-studio.example", "Northwind Studio", "Senior Designer", "+1 555 0101", true),
        ("Jonas", "Weber", "jonas.weber@northwind-studio.example", "Northwind Studio", "Project Manager", "+1 555 0102", false),
        ("Mei", "Lin", "mei.lin@northwind-studio.example", "Northwind Studio", "Studio Coordinator", "+1 555 0103", false),
        ("Tomas", "Alvarez", "tomas@northwind-studio.example", "Northwind Studio", "Developer", "+1 555 0104", false),
        ("Ravi", "Patel", "ravi@harbor-council.example", "Harbor Council", "Finance Officer", "+1 555 0177", false),
        ("Lena", "Fischer", "lena@typefoundry.example", "Type Foundry", "Licensing", "", false),
        ("Jordan", "Carter", "jordan.carter@postwell.example", "", "", "+1 555 0190", true),
        ("Elena", "Rossi", "elena.rossi@postwell.example", "", "", "+1 555 0191", true),
        ("Noah", "Kim", "noah.kim@postwell.example", "Riverside Climbing Club", "Coach", "+1 555 0192", false),
        ("Aisha", "Bello", "aisha.bello@postwell.example", "", "", "+1 555 0193", false),
        ("Marco", "Silva", "marco.silva@postwell.example", "Silva Architects", "Partner", "+1 555 0194", false),
        ("Hannah", "Moore", "hannah.moore@postwell.example", "", "", "", false),
    ];
    let mut team = vec![];
    for (i, (first, last, email, org, title, phone, fav)) in people.iter().enumerate() {
        let id = db::save_record(conn, &Record { id: 0, kind: "contact".into(), parent_id: personal, data: json!({
            "firstName": first, "lastName": last, "displayName": format!("{first} {last}"), "nickname": "",
            "email": email, "email2": "", "phoneWork": if org.is_empty() { "" } else { phone }, "phoneMobile": if org.is_empty() { phone } else { &"" }, "phoneHome": "",
            "org": org, "jobTitle": title, "department": "", "website": "", "address": "", "city": "", "region": "", "postal": "", "country": "",
            "birthday": if i == 6 { "1992-04-17" } else { "" }, "notes": "", "favorite": fav
        })})?;
        if org == &"Northwind Studio" {
            team.push(id);
        }
    }
    db::save_record(conn, &Record { id: 0, kind: "contact".into(), parent_id: collected, data: json!({
        "firstName": "", "lastName": "", "displayName": "Corner Bike Shop", "email": "service@cornerbikes.example", "favorite": false
    })})?;
    db::save_record(conn, &Record { id: 0, kind: "list".into(), parent_id: personal, data: json!({
        "name": "Northwind team", "nickname": "team", "description": "Everyone at the studio", "members": team
    })})?;

    // calendars, events, tasks
    let home = db::save_record(conn, &Record { id: 0, kind: "calendar".into(), parent_id: 0, data: json!({"name": "Home", "color": "#0e9f9a", "visible": true, "readOnly": false}) })?;
    let work = db::save_record(conn, &Record { id: 0, kind: "calendar".into(), parent_id: 0, data: json!({"name": "Work", "color": "#e07b00", "visible": true, "readOnly": false}) })?;
    let local_midnight = chrono::Local::now().date_naive();
    let at = |days: i64, h: u32, mi: u32| -> i64 {
        (local_midnight + chrono::Duration::days(days))
            .and_hms_opt(h, mi, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .single()
            .map(|d| d.timestamp_millis())
            .unwrap_or(0)
    };
    let events = vec![
        (work, "Team stand-up", "Studio", at(-7, 9, 30), at(-7, 9, 45), false, "weekdays", 10, ""),
        (work, "Design review", "Lighthouse room", at(1, 15, 0), at(1, 16, 0), false, "none", 15, "Harbor redesign sketches"),
        (work, "Sprint planning", "Online", at(3, 10, 0), at(3, 11, 30), false, "none", 15, ""),
        (work, "Client call - Harbor Council", "Phone", at(0, 14, 0), at(0, 14, 30), false, "none", 5, "Ravi will join"),
        (home, "Dentist", "Smile Clinic", at(2, 8, 30), at(2, 9, 15), false, "none", 60, ""),
        (home, "Dinner with Jordan", "Riverside dumplings", at(4, 19, 0), at(4, 21, 0), false, "none", 60, ""),
        (home, "Climbing", "Riverside Climbing Club", at(-2, 18, 0), at(-2, 20, 0), false, "weekly", 0, ""),
        (home, "Mum's birthday", "", at(9, 0, 0), at(10, 0, 0), true, "yearly", 1440, ""),
        (home, "Weekend trip", "Coast", at(12, 0, 0), at(14, 0, 0), true, "none", 0, "Pack the camera"),
    ];
    for (cal, title, loc, start, end, all_day, repeat, reminder, desc) in events {
        db::save_record(conn, &Record { id: 0, kind: "event".into(), parent_id: cal, data: json!({
            "title": title, "location": loc, "start": start, "end": end, "allDay": all_day, "repeat": repeat,
            "reminder": reminder, "description": desc, "status": "confirmed", "category": ""
        })})?;
    }
    let tasks = vec![
        (work, "Send updated budget to Ravi", at(0, 17, 0), 1, 0, ""),
        (work, "Book printer for wayfinding signs", at(2, 12, 0), 5, 30, "Ask for matte finish"),
        (work, "Review typeface licence", at(-1, 12, 0), 5, 0, ""),
        (home, "Pick up bike", at(0, 18, 0), 5, 0, ""),
        (home, "Buy flowers for Mum", at(8, 12, 0), 9, 0, ""),
        (home, "Renew library books", at(-3, 12, 0), 5, 100, ""),
    ];
    for (cal, title, due, prio, pct, notes) in tasks {
        db::save_record(conn, &Record { id: 0, kind: "task".into(), parent_id: cal, data: json!({
            "title": title, "due": due, "start": null, "priority": prio, "percent": pct, "completed": pct == 100,
            "completedAt": if pct == 100 { Some(now) } else { None }, "description": notes, "category": ""
        })})?;
    }
    Ok(())
}

fn seed_junk_training(conn: &Connection) -> R<()> {
    let junk = [
        "Congratulations you have won a free prize claim now",
        "Act now limited offer cash bonus click here verify account",
        "Cheap meds online pharmacy discount no prescription",
        "You are selected winner lottery claim your reward money",
        "Urgent verify your bank account password immediately click link",
        "Earn $$$ from home guaranteed income free trial",
        "Exclusive deal 90% off luxury watches buy now",
        "Your account will be suspended confirm details now winner",
    ];
    let good = [
        "Meeting notes from yesterday attached please review",
        "Are we still on for dinner on Saturday",
        "Here are the photos from the hike on Sunday",
        "The design review is moving to tomorrow",
        "Budget numbers for the quarter as discussed",
        "Your library items are due soon you can renew",
        "Thanks for the update see you on Thursday",
        "Agenda for the team stand-up on Monday",
        "Receipt for your order thank you for shopping",
        "Your bike service is ready for pickup",
    ];
    for j in junk {
        crate::junk::train(conn, j, "", j, true, 1)?;
    }
    for g in good {
        crate::junk::train(conn, g, "", g, false, 1)?;
    }
    db::set_setting(conn, "junk.baseGood", &json!(good.len()))?;
    db::set_setting(conn, "junk.baseBad", &json!(junk.len()))?;
    // learn from the seeded junk message as well
    let ids: Vec<i64> = {
        let mut st = conn.prepare("SELECT id FROM messages WHERE junk=1").map_err(err)?;
        let v = st.query_map([], |r| r.get(0)).map_err(err)?.collect::<rusqlite::Result<Vec<i64>>>().map_err(err)?;
        v
    };
    for id in ids {
        crate::junk::classify_message(conn, id, true)?;
    }
    Ok(())
}

/// Mail that "arrives" in the sample accounts each time Get Messages runs.
pub struct DemoMail {
    pub acc_index: usize,
    pub from: (&'static str, &'static str),
    pub subject: &'static str,
    pub body: String,
    pub attachments: Vec<(String, String, Vec<u8>)>,
}

pub fn demo_pool() -> Vec<DemoMail> {
    vec![
        DemoMail { acc_index: 1, from: ("Priya Natarajan", "priya@northwind-studio.example"), subject: "Night signs: two options", body: p(&["Hi Sam,", "I priced two options for the glowing signs: paint and small LEDs. Paint is cheaper and needs no power.", "Priya"]), attachments: vec![] },
        DemoMail { acc_index: 0, from: ("Prize Desk", "claims@prize-desk.example"), subject: "You are our lucky WINNER - claim your free cash now", body: p(&["Congratulations! Click here now to claim your free cash bonus. Verify your account, limited offer!!!"]), attachments: vec![] },
        DemoMail { acc_index: 0, from: ("The Weekly Pixel", "digest@weeklypixel.example"), subject: "The Weekly Pixel: grids that breathe", body: p(&["This week: layout grids with generous gutters, and a reader question about icon sizes."]), attachments: vec![] },
        DemoMail { acc_index: 1, from: ("Ravi Patel", "ravi@harbor-council.example"), subject: "Approved: signage budget", body: p(&["Sam,", "The council approved the revised signage line. Please go ahead with the printer booking.", "Ravi"]), attachments: vec![] },
        DemoMail { acc_index: 0, from: ("Noah Kim", "noah.kim@postwell.example"), subject: "Climbing this week?", body: p(&["New routes went up on the east wall. Thursday evening?"]), attachments: vec![] },
        DemoMail { acc_index: 0, from: ("Elena Rossi", "elena.rossi@postwell.example"), subject: "Recipe you asked for", body: p(&["Here it is - the lemon cake. Don't skip the zest!"]), attachments: vec![("lemon-cake.txt".into(), "text/plain".into(), b"Lemon cake\n- 200 g flour\n- 180 g sugar\n- 3 eggs\n- zest of 2 lemons\nBake 40 min at 175 C.\n".to_vec())] },
    ]
}
