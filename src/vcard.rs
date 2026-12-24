//! Contact files (vCard, RFC 2426 and 6350), read into Tamurt's contacts and written back.
//! What Tamurt has no field for (photos, a second address, other programs' notes) stays.

use crate::ical::esc;
use crate::invite::{fold, plain, prop, unfold, Prop};
use serde_json::{json, Value};

/// "item1.EMAIL" is the same as "EMAIL": Apple groups lines that way to name them.
fn base_name(p: &Prop) -> String {
    p.name.rsplit('.').next().unwrap_or("").to_string()
}

/// The types of a line in both ways they are written: TYPE=work,home and ;WORK.
fn types(line: &str, p: &Prop) -> String {
    let head = line.split(':').next().unwrap_or("").to_ascii_lowercase();
    p.params.iter().filter(|(k, _)| k == "TYPE").map(|(_, v)| v.to_ascii_lowercase()).chain(std::iter::once(head)).collect::<Vec<_>>().join(";")
}

fn parts(v: &str) -> Vec<String> {
    let (mut out, mut cur, mut skip) = (vec![], String::new(), false);
    for c in v.chars() {
        if skip {
            cur.push(c);
            skip = false;
        } else if c == '\\' {
            cur.push(c);
            skip = true;
        } else if c == ';' {
            out.push(plain(&cur));
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    out.push(plain(&cur));
    out
}

fn date(v: &str) -> String {
    let d: String = v.trim().chars().filter(|c| c.is_ascii_digit()).take(8).collect();
    if v.trim().starts_with("--") {
        // a birthday without its year
        return if d.len() >= 4 { format!("1904-{}-{}", &d[..2], &d[2..4]) } else { String::new() };
    }
    if d.len() == 8 { format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..8]) } else { String::new() }
}

fn phone_kind(t: &str) -> &'static str {
    if t.contains("cell") || t.contains("mobile") || t.contains("iphone") {
        "phoneMobile"
    } else if t.contains("work") {
        "phoneWork"
    } else {
        "phoneHome"
    }
}

/// One contact; None for a group of contacts or something that isn't a contact.
pub fn read(text: &str) -> Option<(String, Value)> {
    let lines: Vec<String> = unfold(text);
    let mut d = json!({
        "firstName": "", "lastName": "", "displayName": "", "nickname": "", "email": "", "email2": "", "phoneWork": "", "phoneHome": "", "phoneMobile": "",
        "org": "", "jobTitle": "", "department": "", "website": "", "address": "", "city": "", "region": "", "postal": "", "country": "", "birthday": "", "notes": "",
    });
    let mut uid = String::new();
    let mut card = false;
    for l in &lines {
        let Some(p) = prop(l) else { continue };
        let v = p.value;
        let set = |d: &mut Value, k: &str, v: String| {
            if d[k] == "" {
                d[k] = json!(v);
            }
        };
        match base_name(&p).as_str() {
            "BEGIN" => card |= v.trim().eq_ignore_ascii_case("VCARD"),
            "UID" => uid = v.trim().into(),
            "KIND" | "X-ADDRESSBOOKSERVER-KIND" if v.trim().eq_ignore_ascii_case("group") => return None,
            "FN" => set(&mut d, "displayName", plain(v)),
            "N" => {
                let n = parts(v);
                set(&mut d, "lastName", n.first().cloned().unwrap_or_default());
                set(&mut d, "firstName", n.get(1).cloned().unwrap_or_default());
            }
            "NICKNAME" => set(&mut d, "nickname", plain(v)),
            "EMAIL" => {
                let k = if d["email"] == "" { "email" } else { "email2" };
                set(&mut d, k, plain(v));
            }
            "TEL" => set(&mut d, phone_kind(&types(l, &p)), plain(v.trim_start_matches("tel:"))),
            "ORG" => {
                let o = parts(v);
                set(&mut d, "org", o.first().cloned().unwrap_or_default());
                set(&mut d, "department", o.get(1).cloned().unwrap_or_default());
            }
            "TITLE" => set(&mut d, "jobTitle", plain(v)),
            "URL" => set(&mut d, "website", plain(v)),
            "ADR" if d["address"] == "" && d["city"] == "" => {
                let a = parts(v);
                for (i, k) in [(2, "address"), (3, "city"), (4, "region"), (5, "postal"), (6, "country")] {
                    d[k] = json!(a.get(i).cloned().unwrap_or_default());
                }
            }
            "BDAY" => set(&mut d, "birthday", date(v)),
            "NOTE" => set(&mut d, "notes", plain(v)),
            _ => {}
        }
    }
    if d["displayName"] == "" {
        let n = format!("{} {}", d["firstName"].as_str().unwrap_or(""), d["lastName"].as_str().unwrap_or("")).trim().to_string();
        d["displayName"] = json!(if n.is_empty() { d["email"].as_str().unwrap_or("").to_string() } else { n });
    }
    card.then_some((uid, d))
}

/// Every contact of a file that holds several.
#[cfg(test)]
pub fn read_all(text: &str) -> Vec<(String, Value)> {
    let mut out = vec![];
    let mut cur = String::new();
    for l in text.lines() {
        if l.trim().eq_ignore_ascii_case("BEGIN:VCARD") {
            cur.clear();
        }
        cur.push_str(l);
        cur.push('\n');
        if l.trim().eq_ignore_ascii_case("END:VCARD") {
            out.extend(read(&cur));
            cur.clear();
        }
    }
    out
}

/// The contact's file for the server: `base` as it was, with Tamurt's fields put in where they differ.
pub fn build(uid: &str, d: &Value, base: &str) -> String {
    let old = read(base).map(|(_, d)| d).unwrap_or(Value::Null);
    let t = |k: &str| d[k].as_str().unwrap_or("").trim().to_string();
    let differs = |ks: &[&str]| old.is_null() || ks.iter().any(|k| old[*k].as_str().unwrap_or("") != t(k));
    let mut lines: Vec<String> = if old.is_null() {
        vec!["BEGIN:VCARD".into(), "VERSION:3.0".into(), "PRODID:-//MrBlizo//Tamurt//EN".into(), format!("UID:{uid}"), "END:VCARD".into()]
    } else {
        unfold(base).into_iter().map(|l| l.trim_end().to_string()).filter(|l| !l.is_empty()).collect()
    };
    let name_of = |l: &str| prop(l).map(|p| base_name(&p)).unwrap_or_default();
    // replaces the first line that `hit` finds, keeping its place and its type; or adds one
    let mut put = |hit: &dyn Fn(&str) -> bool, line: Option<String>| {
        let at = lines.iter().position(|l| hit(l));
        if let Some(i) = at {
            lines.remove(i);
        }
        if let Some(l) = line {
            let i = at.unwrap_or(lines.len() - 1);
            lines.insert(i, l);
        }
    };
    let filled = |ks: &[&str]| ks.iter().any(|k| !t(k).is_empty());
    if differs(&["displayName"]) || old.is_null() {
        put(&|l| name_of(l) == "FN", Some(format!("FN:{}", esc(&t("displayName")))));
    }
    if differs(&["firstName", "lastName"]) {
        // middle names, titles and suffixes stay
        let rest = unfold(base).iter().filter_map(|l| prop(l).filter(|p| base_name(p) == "N").map(|p| parts(p.value))).next().unwrap_or_default();
        let more = (2..5).map(|i| esc(rest.get(i).map(String::as_str).unwrap_or(""))).collect::<Vec<_>>().join(";");
        put(&|l| name_of(l) == "N", Some(format!("N:{};{};{more}", esc(&t("lastName")), esc(&t("firstName")))));
    }
    for (k, name) in [("nickname", "NICKNAME"), ("jobTitle", "TITLE"), ("website", "URL"), ("notes", "NOTE")] {
        if differs(&[k]) {
            put(&|l| name_of(l) == name, filled(&[k]).then(|| format!("{name}:{}", esc(&t(k)))));
        }
    }
    if differs(&["org", "department"]) {
        let v = if t("department").is_empty() { esc(&t("org")) } else { format!("{};{}", esc(&t("org")), esc(&t("department"))) };
        put(&|l| name_of(l) == "ORG", filled(&["org", "department"]).then(|| format!("ORG:{v}")));
    }
    if differs(&["birthday"]) {
        put(&|l| name_of(l) == "BDAY", filled(&["birthday"]).then(|| format!("BDAY:{}", t("birthday"))));
    }
    if differs(&["address", "city", "region", "postal", "country"]) {
        let v = ["address", "city", "region", "postal", "country"].map(|k| esc(&t(k))).join(";");
        put(&|l| name_of(l) == "ADR", filled(&["address", "city", "region", "postal", "country"]).then(|| format!("ADR;TYPE=HOME:;;{v}")));
    }
    for k in ["email2", "email"] {
        let was = old[k].as_str().unwrap_or("").to_string();
        if differs(&[k]) {
            put(&|l| name_of(l) == "EMAIL" && !was.is_empty() && prop(l).is_some_and(|p| plain(p.value) == was), filled(&[k]).then(|| format!("EMAIL;TYPE=INTERNET:{}", esc(&t(k)))));
        }
    }
    for (k, ty) in [("phoneMobile", "CELL"), ("phoneWork", "WORK"), ("phoneHome", "HOME")] {
        if differs(&[k]) {
            put(&|l| prop(l).is_some_and(|p| base_name(&p) == "TEL" && phone_kind(&types(l, &p)) == k), filled(&[k]).then(|| format!("TEL;TYPE={ty}:{}", esc(&t(k)))));
        }
    }
    put(&|l| name_of(l) == "REV", Some(format!("REV:{}", chrono::Utc::now().format("%Y%m%dT%H%M%SZ"))));
    let mut out = String::new();
    lines.iter().for_each(|l| fold(l, &mut out));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANA: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:ana-1\r\nN:Lopes;Ana;Maria;Dr.;\r\nFN:Dr. Ana Lopes\r\nitem1.EMAIL;type=INTERNET;type=pref:ana@work.example\r\nitem1.X-ABLabel:Work\r\nEMAIL;TYPE=HOME:ana@home.example\r\nTEL;type=CELL;type=VOICE:+41 79 000 00 00\r\nTEL;WORK:+41 31 000 00 00\r\nORG:University;Chemistry\r\nADR;TYPE=WORK:;;Freiestrasse 3;Bern;BE;3012;Switzerland\r\nBDAY;VALUE=date:1990-05-17\r\nNOTE:Likes tea\\, not coffee\\nSecond line\r\nPHOTO;ENCODING=b;TYPE=JPEG:AAAA\r\nEND:VCARD\r\n";

    #[test]
    fn a_contact_is_read() {
        let (uid, d) = read(ANA).unwrap();
        assert_eq!(uid, "ana-1");
        for (k, v) in [("firstName", "Ana"), ("lastName", "Lopes"), ("displayName", "Dr. Ana Lopes"), ("email", "ana@work.example"), ("email2", "ana@home.example"),
            ("phoneMobile", "+41 79 000 00 00"), ("phoneWork", "+41 31 000 00 00"), ("org", "University"), ("department", "Chemistry"), ("address", "Freiestrasse 3"),
            ("city", "Bern"), ("postal", "3012"), ("birthday", "1990-05-17"), ("notes", "Likes tea, not coffee\nSecond line")] {
            assert_eq!(d[k], v, "{k}");
        }
        assert_eq!(date("19900517"), "1990-05-17");
        assert_eq!(date("--0517"), "1904-05-17");
        assert!(read("BEGIN:VCARD\nKIND:group\nFN:Team\nEND:VCARD").is_none(), "groups are not people");
        assert!(read("hello").is_none());
        assert_eq!(read_all(&format!("{ANA}{ANA}")).len(), 2);
    }

    #[test]
    fn a_change_keeps_the_photo_and_the_rest() {
        let (_, mut d) = read(ANA).unwrap();
        d["phoneWork"] = json!("+41 31 111 11 11");
        d["email"] = json!("ana.lopes@work.example");
        d["firstName"] = json!("Anna");
        d["notes"] = json!("");
        let out = build("ana-1", &d, ANA);
        assert!(out.contains("PHOTO;ENCODING=b;TYPE=JPEG:AAAA") && out.contains("N:Lopes;Anna;Maria;Dr.;"), "{out}");
        assert!(out.contains("TEL;type=CELL;type=VOICE:+41 79 000 00 00") && !out.contains("+41 31 000 00 00") && !out.contains("NOTE"));
        let (_, back) = read(&out).unwrap();
        for k in ["phoneWork", "email", "email2", "firstName", "notes", "address", "birthday", "department"] {
            assert_eq!(back[k], d[k], "{k}");
        }
    }

    #[test]
    fn a_new_contact() {
        let d = json!({ "displayName": "Bo Li; Jr", "firstName": "Bo", "lastName": "Li", "email": "bo@x.example", "phoneMobile": "123", "city": "Fez" });
        let out = build("n-1", &d, "");
        let (uid, back) = read(&out).unwrap();
        assert_eq!((uid.as_str(), back["displayName"].as_str(), back["city"].as_str(), back["phoneMobile"].as_str()), ("n-1", Some("Bo Li; Jr"), Some("Fez"), Some("123")));
        assert!(!out.contains("NOTE") && !out.contains("ORG"));
    }
}
