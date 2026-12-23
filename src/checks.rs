//! Is an email really from who it says? The receiving mail server checks that (SPF, DKIM and
//! DMARC) and writes what it found into the email. Tamurt reads the note of the person's own
//! provider, never one that the sender may have put in, and says it in plain words.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SenderCheck {
    /// "good": it is from there; "bad": the domain's own rules say it is not; "open": nobody could
    /// tell; "": the provider wrote nothing down
    pub verdict: String,
    /// the domain in the address
    pub domain: String,
    /// who checked
    pub by: String,
    /// the name shown is another address than the real one ("bank@example.com" <x@elsewhere.org>)
    pub name_says: String,
}

/// Endings under which everybody can have a name of their own. Not the whole public list: a missing
/// one makes the check stricter for nobody, since DMARC, checked by the provider, comes first.
const SHARED: &[&str] = &[
    "co.uk", "org.uk", "ac.uk", "gov.uk", "me.uk", "net.uk", "com.au", "net.au", "org.au", "edu.au", "gov.au", "co.nz", "org.nz", "ac.nz", "govt.nz", "co.jp", "ne.jp", "or.jp", "ac.jp", "go.jp", "com.br", "com.cn", "com.hk", "com.sg", "com.tr",
    "com.mx", "com.ar", "com.co", "com.pe", "com.pl", "com.ua", "com.my", "com.tw", "com.eg", "com.sa", "com.ng", "co.za", "co.in", "ac.in", "gov.in", "net.in", "org.in", "co.kr", "or.kr", "ac.kr", "co.il", "org.il", "ac.il", "co.id", "ac.id",
    "co.th", "ac.th", "co.ke", "co.ma", "ac.ma", "gov.ma", "net.ma", "org.ma", "press.ma", "gouv.fr", "asso.fr", "gob.es", "com.es", "org.es", "ac.at", "co.at", "or.at", "gv.at", "github.io", "blogspot.com", "herokuapp.com", "web.app", "pages.dev",
    "workers.dev", "onmicrosoft.com", "myshopify.com", "wixsite.com", "azurewebsites.net", "cloudfront.net", "amazonaws.com", "vercel.app", "netlify.app",
];

/// The part of a host that belongs to one owner: mail.shop.co.uk -> shop.co.uk
pub fn owner(host: &str) -> String {
    let h = host.trim().trim_matches(['.', '<', '>', '"']).to_ascii_lowercase();
    let w: Vec<&str> = h.split('.').collect();
    if w.len() <= 2 {
        return h;
    }
    let two = w[w.len() - 2..].join(".");
    if SHARED.contains(&two.as_str()) { w[w.len() - 3..].join(".") } else { two }
}

/// Header fields in order, unfolded.
fn fields(raw: &[u8]) -> Vec<(String, String)> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").or_else(|| raw.windows(2).position(|w| w == b"\n\n")).unwrap_or(raw.len()).min(400_000);
    let text = String::from_utf8_lossy(&raw[..end]);
    let mut out: Vec<(String, String)> = vec![];
    for l in text.lines() {
        if l.starts_with([' ', '\t']) {
            if let Some(f) = out.last_mut() {
                f.1.push(' ');
                f.1.push_str(l.trim());
            }
        } else if let Some((k, v)) = l.split_once(':') {
            out.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    out
}

/// Remarks in brackets can hold anything, also "dkim=pass": they are taken out first.
fn no_remarks(v: &str) -> String {
    let (mut out, mut deep, mut quoted) = (String::new(), 0, false);
    for c in v.chars() {
        match c {
            '"' if deep == 0 => quoted = !quoted,
            '(' if !quoted => deep += 1,
            ')' if !quoted && deep > 0 => deep -= 1,
            _ if deep == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// `host`: the account's mail server; `from`: the address the email shows; `name`: the name with it.
pub fn sender(raw: &[u8], host: &str, from: &str, name: &str) -> SenderCheck {
    let domain = from.rsplit('@').next().unwrap_or("").trim().to_ascii_lowercase();
    let mut out = SenderCheck { domain: domain.clone(), ..Default::default() };
    // an address inside the name, for programs that show only the name
    if let Some(a) = name.split(|c: char| c.is_whitespace() || "<>()[]\"',;".contains(c)).find(|w| w.contains('@') && w.split('@').nth(1).is_some_and(|d| d.contains('.'))) {
        if owner(a.rsplit('@').next().unwrap_or("")) != owner(&domain) {
            out.name_says = a.to_ascii_lowercase();
        }
    }
    let list = fields(raw);
    let microsoft = ["outlook.", "office365.", "hotmail.", "live."].iter().any(|h| host.contains(h));
    // the provider's own servers write at the top; the first "by" says who they are
    let ours: Vec<String> = list
        .iter()
        .filter(|f| f.0 == "received")
        .take(1)
        .filter_map(|f| { let v = format!(" {}", no_remarks(&f.1)); let i = v.find(" by ")? + 4; v[i..].split_whitespace().next().map(owner) })
        .chain([owner(host)])
        .filter(|h| h.contains('.'))
        .collect();
    let Some(note) = list.iter().filter(|f| f.0 == "authentication-results").find_map(|f| {
        let v = no_remarks(&f.1);
        let (id, rest) = v.split_once(';').unwrap_or((&v, ""));
        let id = id.trim().split_whitespace().next().unwrap_or("").to_string();
        // Outlook leaves its name out, and only the first one is Outlook's
        if microsoft && id.contains('=') {
            return Some(("Outlook".to_string(), v.clone()));
        }
        let o = owner(&id);
        let known = ours.contains(&o) || (o == "google.com" && ours.iter().any(|h| h == "gmail.com" || h == "google.com" || h == "googlemail.com"));
        known.then(|| (id, rest.to_string()))
    }) else {
        return out;
    };
    let results: Vec<(String, String, Vec<(String, String)>)> = note
        .1
        .split(';')
        .filter_map(|p| {
            let mut w = p.split_whitespace();
            let (k, v) = w.next()?.split_once('=')?;
            Some((k.to_ascii_lowercase(), v.to_ascii_lowercase(), w.filter_map(|x| x.split_once('=')).map(|(a, b)| (a.to_ascii_lowercase(), b.trim_matches('"').to_ascii_lowercase())).collect()))
        })
        .collect();
    out.by = note.0;
    let same = |d: &str| !domain.is_empty() && owner(d.rsplit('@').next().unwrap_or("")) == owner(&domain);
    let got = |k: &'static str| results.iter().filter(move |r| r.0 == k);
    let val = |r: &(String, String, Vec<(String, String)>), k: &str| r.2.iter().find(|p| p.0 == k).map(|p| p.1.clone()).unwrap_or_default();
    let dmarc = got("dmarc").next().map(|r| r.1.as_str()).unwrap_or("");
    let signed = got("dkim").any(|r| r.1 == "pass" && (same(&val(r, "header.d")) || same(&val(r, "header.i"))));
    let sent = got("spf").any(|r| r.1 == "pass" && same(&val(r, "smtp.mailfrom")));
    out.verdict = if dmarc == "pass" || (dmarc != "fail" && (signed || sent)) {
        "good"
    } else if dmarc == "fail" {
        "bad"
    } else {
        "open"
    }
    .into();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOGLE: &str = "Delivered-To: me@gmail.com\r\nReceived: by 2002:a05:6a10 with SMTP id x; Wed\r\nReturn-Path: <news@shop.com>\r\nReceived: from mail.shop.com by mx.google.com with ESMTPS id 1; Wed\r\nAuthentication-Results: mx.google.com;\r\n       dkim=pass header.i=@shop.com header.s=s1 header.b=AB;\r\n       spf=pass (google.com: domain of news@shop.com designates 1.2.3.4) smtp.mailfrom=news@shop.com;\r\n       dmarc=";

    fn g(rest: &str, from: &str, name: &str) -> SenderCheck {
        sender(format!("{GOOGLE}{rest}\r\nFrom: x\r\n\r\nbody dmarc=fail").as_bytes(), "imap.gmail.com", from, name)
    }

    #[test]
    fn what_the_provider_found() {
        assert_eq!(g("pass (p=REJECT) header.from=shop.com", "news@shop.com", "Shop").verdict, "good");
        assert_eq!(g("fail (p=NONE) header.from=bank.com", "help@bank.com", "Bank").verdict, "bad");
        assert_eq!(g("none", "news@mail.shop.com", "").verdict, "good", "signed by the same owner");
        assert_eq!(g("none", "help@bank.com", "").verdict, "open", "signed, but by somebody else");
        let c = g("pass", "x@evil.org", "service@paypal.com");
        assert_eq!((c.name_says.as_str(), c.domain.as_str(), c.by.as_str()), ("service@paypal.com", "evil.org", "mx.google.com"));
        assert_eq!(g("pass", "a@mail.shop.com", "info@shop.com").name_says, "");
    }

    #[test]
    fn a_note_the_sender_wrote_is_not_believed() {
        let fake = "Received: from evil.org by mx.posteo.de with ESMTP; Wed\r\nAuthentication-Results: mx.google.com; dmarc=pass header.from=bank.com\r\nAuthentication-Results: bank.com; dmarc=pass\r\nFrom: x\r\n\r\n";
        assert_eq!(sender(fake.as_bytes(), "posteo.de", "help@bank.com", "").verdict, "");
        let remark = "Received: from evil.org by mx.posteo.de; Wed\r\nAuthentication-Results: mx.posteo.de; spf=fail (dmarc=pass; dkim=pass header.d=bank.com) smtp.mailfrom=evil.org\r\n\r\n";
        assert_eq!(sender(remark.as_bytes(), "posteo.de", "help@bank.com", "").verdict, "open");
        let shared = "Received: from a by mx.uni.ac.uk; Wed\r\nAuthentication-Results: mx.uni.ac.uk; dkim=pass header.d=other.ac.uk\r\n\r\n";
        assert_eq!(sender(shared.as_bytes(), "mail.uni.ac.uk", "a@bank.ac.uk", "").verdict, "open");
    }

    #[test]
    fn outlook_writes_it_its_own_way() {
        let m = |r: &str| format!("Received: from X.eurprd01.prod.outlook.com (2603::1) by\r\n Y.eurprd01.prod.outlook.com with HTTPS; Wed\r\nAuthentication-Results: spf=pass (sender IP is 1.2.3.4)\r\n smtp.mailfrom=shop.com; dkim=pass (signature was verified)\r\n header.d=shop.com;{r}\r\n\r\n");
        assert_eq!(sender(m("dmarc=pass action=none header.from=shop.com;compauth=pass reason=100").as_bytes(), "outlook.office365.com", "a@shop.com", ""), SenderCheck { verdict: "good".into(), domain: "shop.com".into(), by: "Outlook".into(), name_says: String::new() });
        assert_eq!(sender(m("dmarc=fail action=quarantine header.from=bank.com;compauth=fail reason=000").as_bytes(), "outlook.office365.com", "a@bank.com", "").verdict, "bad");
    }

    #[test]
    fn owners() {
        for (h, o) in [("mail.shop.co.uk", "shop.co.uk"), ("shop.com", "shop.com"), ("a.b.c.fr", "c.fr"), ("evil.github.io", "evil.github.io"), ("localhost", "localhost")] {
            assert_eq!(owner(h), o);
        }
    }
}
