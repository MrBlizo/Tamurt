//! 100,000 emails have to stay quick. Run it optimised:
//! cargo test --release --lib -- --ignored --nocapture a_hundred_thousand

use crate::db::{self, NewMessage};
use rusqlite::params;
use std::time::Instant;

const WORDS: &str = "meeting report invoice travel project budget sample electrode catalyst alloy potential current scan paper review group monday room ticket order delivery hotel train booking photo family friend music course exam grade thesis chapter figure table result question answer thanks regards hello please attached";

#[test]
#[ignore]
fn a_hundred_thousand() {
    let dir = std::env::temp_dir().join(format!("tamurt-speed-{}", rand::random::<u32>()));
    std::fs::create_dir_all(&dir).unwrap();
    let c = db::open(&dir.join("m.sqlite")).unwrap();
    db::migrate(&c).unwrap();
    db::ensure_defaults(&c).unwrap();
    c.execute("INSERT INTO accounts(id,name,email,kind) VALUES (1,'A','me@x.org','imap')", []).unwrap();
    for (id, n, role) in [(1, "Inbox", "inbox"), (2, "Sent", "sent"), (3, "Archive", "archive")] {
        c.execute("INSERT INTO folders(id,account_id,name,role,remote_path) VALUES (?1,1,?2,?3,?2)", params![id, n, role]).unwrap();
    }
    let words: Vec<&str> = WORDS.split(' ').collect();
    let text = |seed: usize| (0..180).map(|k| words[(seed * 31 + k * k * 7 + k) % words.len()]).collect::<Vec<_>>().join(" ");
    let t = Instant::now();
    c.execute_batch("BEGIN").unwrap();
    for i in 0..100_000usize {
        let sent = i % 5 == 0;
        // every third email belongs to a conversation
        let reply = if i % 3 == 0 && i > 9 { format!("<m{}@x>", i - 9) } else { String::new() };
        let body = text(i) + if i == 77_777 { " zanzibar" } else { "" };
        db::insert_message(&c, &NewMessage {
            folder_id: if sent { 2 } else if i % 5 == 1 { 3 } else { 1 },
            account_id: 1,
            message_id: format!("<m{}@x>", if i % 1000 == 999 { i - 5 } else { i }),
            in_reply_to: reply,
            from_addr: if sent { "me@x.org".into() } else { format!("p{}@shop{}.org", i % 700, i % 90) },
            from_name: format!("Person {}", i % 700),
            to: "me@x.org".into(),
            subject: format!("{} {} {}", words[i % words.len()], words[(i / 7) % words.len()], i % 4000),
            date: 1_600_000_000_000 + i as i64 * 1_900_000,
            body_html: format!("<p>{body}</p>"),
            body_text: body,
            read: i % 9 != 0,
            attachments: if i % 12 == 0 { vec![(format!("file{i}.pdf"), "application/pdf".into(), vec![0; 900])] } else { vec![] },
            ..Default::default()
        })
        .unwrap();
        if i % 5000 == 4999 {
            c.execute_batch("COMMIT; BEGIN").unwrap();
        }
    }
    c.execute_batch("COMMIT").unwrap();
    println!("made 100,000 emails in {:.0?}", t.elapsed());
    let t = Instant::now();
    while !crate::search::catch_up(&c, std::time::Duration::from_secs(30)).unwrap() {}
    println!("search index in {:.0?}", t.elapsed());

    let mut slow = vec![];
    let mut time = |what: &str, most: u128, f: &mut dyn FnMut() -> usize| {
        // the second time counts: the first one reads the file from the disk
        f();
        let t = Instant::now();
        let n = f();
        let ms = t.elapsed().as_millis();
        println!("{what:44} {ms:6} ms  ({n})");
        if ms > most {
            slow.push(format!("{what}: {ms} ms, not more than {most}"));
        }
    };
    let run = |q: &str| crate::search::run(&c, &crate::search::SearchQuery { text: q.into(), ..Default::default() }).unwrap().len();
    time("open the Inbox (60,000), with conversations", 900, &mut || crate::commands::conversations(&c, &[1]).unwrap().len());
    time("open all folders at once", 1500, &mut || crate::commands::conversations(&c, &[1, 2, 3]).unwrap().len());
    time("folders with their numbers", 150, &mut || db::folders(&c).unwrap().len());
    time("search: a word in one email", 60, &mut || run("zanzibar"));
    time("search: a word in most emails", 600, &mut || run("meeting"));
    time("search: two words and a person", 600, &mut || run("from:p5 invoice travel"));
    time("search: unread with a file", 600, &mut || run("is:unread has:attachment"));
    time("open one email", 20, &mut || db::full_message(&c, 77_778).unwrap().body_text.len().min(1));
    time("find copies", 1200, &mut || crate::cleanup::duplicates(&c).unwrap().len());
    time("collect the settings to sync", 60, &mut || crate::setsync::exchange(&c, &Default::default(), false, 1).unwrap().0.len());
    let rule = serde_json::json!({"matchAll": true, "conditions": [{"field": "from", "op": "contains", "value": "shop1"}, {"matchAll": false, "conditions": [{"field": "body", "op": "contains", "value": "alloy"}, {"field": "subject", "op": "contains", "value": "exam"}]}]});
    time("a rule on 1,000 emails", 300, &mut || (1..=1000).filter(|i| crate::filters::matches(&c, &rule, *i).unwrap()).count());
    std::fs::remove_dir_all(&dir).ok();
    assert!(slow.is_empty(), "too slow: {slow:#?}");
}
