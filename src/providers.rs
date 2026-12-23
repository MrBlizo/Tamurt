//! Mail providers Tamurt knows by name: their servers, and what a person must do at the
//! provider before a mail app can sign in. The settings come from the providers' own help pages
//! and Thunderbird's provider database.
use crate::net::{cfg, DetectResult};
use serde::{Deserialize, Serialize};

/// Shown in Account Setup, above the password.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SetupHelp {
    pub title: String,
    pub steps: Vec<String>,
    pub link: String,
    pub link_label: String,
    /// what the password field asks for
    pub password_label: String,
}

fn help(title: &str, steps: &[&str], link: &str, link_label: &str, password_label: &str) -> Option<SetupHelp> {
    Some(SetupHelp {
        title: title.into(),
        steps: steps.iter().map(|s| s.to_string()).collect(),
        link: link.into(),
        link_label: link_label.into(),
        password_label: password_label.into(),
    })
}

/// What to do at the provider first, for the provider whose mail servers are at `imap_host`.
pub fn help_for(imap_host: &str) -> Option<SetupHelp> {
    match imap_host {
        "imap.mail.yahoo.com" => help(
            "Yahoo needs an app password",
            &["Open Yahoo's Account Security page.", "Under External connections, click Create app password.", "Name it Tamurt, then paste the password here."],
            "https://login.yahoo.com/account/security", "Open Yahoo Account Security", "App password",
        ),
        "imap.aol.com" => help(
            "AOL needs an app password",
            &["Open AOL's Account Security page.", "Create an app password and name it Tamurt.", "Paste the password here."],
            "https://login.aol.com/account/security", "Open AOL Account Security", "App password",
        ),
        "imap.mail.me.com" => help(
            "iCloud needs an app-specific password",
            &["Sign in at account.apple.com. Two-factor authentication must be on.", "Under Sign-In and Security, choose App-Specific Passwords.", "Generate one named Tamurt and paste it here."],
            "https://account.apple.com", "Open Apple Account", "App-specific password",
        ),
        "imap.fastmail.com" => help(
            "Fastmail needs an app password",
            &["In Fastmail, open Settings > Privacy & Security and add an app password for Tamurt.", "Paste it here. Fastmail's Basic plan does not allow other mail apps."],
            "https://www.fastmail.help/hc/en-us/articles/360058752854", "How app passwords work", "App password",
        ),
        "imap.zoho.com" => help(
            "Turn on IMAP in Zoho Mail first",
            &["In Zoho Mail, open Settings > Mail Accounts, choose your address and tick IMAP Access.", "If you use two-factor authentication, create an application-specific password and use it here."],
            "https://www.zoho.com/mail/help/imap-access.html", "Open Zoho's instructions", "Password",
        ),
        "imap.gmx.net" | "imap.gmx.com" => help(
            "Allow mail apps in GMX first",
            &["In GMX on the web, open the email settings (E-Mail-Einstellungen).", "Under POP3/IMAP, allow POP3 and IMAP access.", "If you use two-factor authentication, create an app-specific password and use it here."],
            "https://hilfe.gmx.net/pop-imap/einschalten.html", "Open GMX's instructions", "Password",
        ),
        "imap.web.de" => help(
            "Allow mail apps in WEB.DE first",
            &["In WEB.DE on the web, click your initials and open E-Mail-Einstellungen.", "Under POP3/IMAP, allow POP3 and IMAP access.", "If you use two-factor authentication, create an app-specific password and use it here."],
            "https://hilfe.web.de/pop-imap/einschalten.html", "Open WEB.DE's instructions", "Password",
        ),
        "secureimap.t-online.de" => help(
            "Telekom uses a separate password for mail apps",
            &["In your Telekom account, set a password for e-mail programs (Passwort für E-Mail-Programme).", "Use that password here. The normal Telekom password is refused."],
            "https://www.telekom.de/hilfe/apps-dienste/e-mail/programme/einrichten", "Open Telekom's instructions", "Password for e-mail programs",
        ),
        "imaps.bluewin.ch" => help(
            "Use your Bluewin e-mail password",
            &["It is not the same as your Swisscom Login password.", "Forgot it? Set a new one in My Swisscom."],
            "https://www.swisscom.ch/en/residential/help/e-mail/setup.html", "Open Swisscom's instructions", "Bluewin e-mail password",
        ),
        "mail.infomaniak.com" => help(
            "Use the password of this email address",
            &["It is the one created for the address itself, not your Infomaniak account password.", "You can create a new one in the Infomaniak Manager, under Mail Service."],
            "https://www.infomaniak.com/en/support/faq/2427", "Open Infomaniak's instructions", "Password of this address",
        ),
        "imap.mailbox.org" => help(
            "Using two-factor authentication at mailbox.org?",
            &["Then open All settings > Security > Mail app passwords and create one that allows IMAP and SMTP.", "Without two-factor authentication, your normal password works."],
            "https://kb.mailbox.org/en/private/e-mail/e-mail-configuration/", "Open mailbox.org's instructions", "Password",
        ),
        "imap.laposte.net" => help(
            "If La Poste refuses the password",
            &["Sign in at laposte.net and check in the settings that access through IMAP and POP is on.", "Setting a new password there can also open the access again."],
            "https://www.laposte.net", "Open laposte.net", "Password",
        ),
        _ => None,
    }
}

type Imap = (&'static str, i64, &'static str);

/// Settings of a provider on Tamurt's list, for an address at `domain`.
pub fn known(domain: &str, email: &str) -> Option<DetectResult> {
    let d = domain.to_lowercase();
    // some providers take only the part before the @ as the user name
    let mut user = email.to_string();
    let mut local_part = || user = email.split('@').next().unwrap_or(email).to_string();
    let (imap, pop, smtp, oauth): (Imap, Option<(&str, i64)>, Imap, &str) = match d.as_str() {
        "gmail.com" | "googlemail.com" => (("imap.gmail.com", 993, "ssl"), Some(("pop.gmail.com", 995)), ("smtp.gmail.com", 465, "ssl"), "google"),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" | "outlook.fr" | "hotmail.co.uk" | "hotmail.fr" | "live.fr" | "outlook.de" | "hotmail.de" => {
            (("outlook.office365.com", 993, "ssl"), Some(("outlook.office365.com", 995)), ("smtp.office365.com", 587, "starttls"), "microsoft")
        }
        "yahoo.com" | "ymail.com" | "yahoo.fr" | "yahoo.co.uk" | "yahoo.de" | "yahoo.it" | "yahoo.es" | "rocketmail.com" => {
            (("imap.mail.yahoo.com", 993, "ssl"), Some(("pop.mail.yahoo.com", 995)), ("smtp.mail.yahoo.com", 465, "ssl"), "")
        }
        "icloud.com" | "me.com" | "mac.com" => (("imap.mail.me.com", 993, "ssl"), None, ("smtp.mail.me.com", 587, "starttls"), ""),
        "aol.com" => (("imap.aol.com", 993, "ssl"), Some(("pop.aol.com", 995)), ("smtp.aol.com", 465, "ssl"), ""),
        "gmx.com" => (("imap.gmx.com", 993, "ssl"), Some(("pop.gmx.com", 995)), ("mail.gmx.com", 587, "starttls"), ""),
        "gmx.net" | "gmx.de" | "gmx.at" | "gmx.ch" | "gmx.eu" => (("imap.gmx.net", 993, "ssl"), Some(("pop.gmx.net", 995)), ("mail.gmx.net", 465, "ssl"), ""),
        "web.de" => {
            local_part();
            (("imap.web.de", 993, "ssl"), Some(("pop3.web.de", 995)), ("smtp.web.de", 465, "ssl"), "")
        }
        "t-online.de" | "magenta.de" => (("secureimap.t-online.de", 993, "ssl"), Some(("securepop.t-online.de", 995)), ("securesmtp.t-online.de", 465, "ssl"), ""),
        "posteo.de" | "posteo.net" | "posteo.ch" | "posteo.at" | "posteo.org" | "posteo.com" | "posteo.eu" => (("posteo.de", 993, "ssl"), Some(("posteo.de", 995)), ("posteo.de", 465, "ssl"), ""),
        "mailbox.org" => (("imap.mailbox.org", 993, "ssl"), Some(("pop3.mailbox.org", 995)), ("smtp.mailbox.org", 465, "ssl"), ""),
        "bluewin.ch" | "bluemail.ch" => (("imaps.bluewin.ch", 993, "ssl"), Some(("pop3s.bluewin.ch", 995)), ("smtpauths.bluewin.ch", 465, "ssl"), ""),
        "ik.me" | "ikmail.com" | "etik.com" | "infomaniak.com" => (("mail.infomaniak.com", 993, "ssl"), Some(("mail.infomaniak.com", 995)), ("mail.infomaniak.com", 465, "ssl"), ""),
        "orange.fr" | "wanadoo.fr" => (("imap.orange.fr", 993, "ssl"), Some(("pop.orange.fr", 995)), ("smtp.orange.fr", 465, "ssl"), ""),
        "free.fr" => {
            local_part();
            (("imap.free.fr", 993, "ssl"), Some(("pop.free.fr", 995)), ("smtp.free.fr", 465, "ssl"), "")
        }
        "sfr.fr" | "neuf.fr" | "club-internet.fr" => (("imap.sfr.fr", 993, "ssl"), Some(("pop.sfr.fr", 995)), ("smtp.sfr.fr", 465, "ssl"), ""),
        "laposte.net" => {
            local_part();
            (("imap.laposte.net", 993, "ssl"), Some(("pop.laposte.net", 995)), ("smtp.laposte.net", 465, "ssl"), "")
        }
        "libero.it" | "iol.it" | "blu.it" | "inwind.it" | "giallo.it" => (("imapmail.libero.it", 993, "ssl"), Some(("popmail.libero.it", 995)), ("smtp.libero.it", 465, "ssl"), ""),
        "seznam.cz" | "email.cz" | "post.cz" => (("imap.seznam.cz", 993, "ssl"), Some(("pop3.seznam.cz", 995)), ("smtp.seznam.cz", 465, "ssl"), ""),
        "zoho.com" | "zohomail.com" => (("imap.zoho.com", 993, "ssl"), Some(("pop.zoho.com", 995)), ("smtp.zoho.com", 465, "ssl"), ""),
        "fastmail.com" | "fastmail.fm" => (("imap.fastmail.com", 993, "ssl"), Some(("pop.fastmail.com", 995)), ("smtp.fastmail.com", 465, "ssl"), ""),
        "yandex.com" | "yandex.ru" => (("imap.yandex.com", 993, "ssl"), Some(("pop.yandex.com", 995)), ("smtp.yandex.com", 465, "ssl"), ""),
        "mail.com" => (("imap.mail.com", 993, "ssl"), Some(("pop.mail.com", 995)), ("smtp.mail.com", 587, "starttls"), ""),
        _ => return None,
    };
    let auth = if oauth.is_empty() { "password" } else { "oauth2" };
    let mut incoming = vec![cfg("imap", imap.0, imap.1, imap.2, &user, auth)];
    if let Some((h, p)) = pop {
        incoming.push(cfg("pop3", h, p, "ssl", &user, auth));
    }
    Some(DetectResult {
        source: "provider".into(),
        incoming,
        outgoing: Some(cfg("smtp", smtp.0, smtp.1, smtp.2, &user, auth)),
        oauth_provider: oauth.into(),
        log: vec![format!("Found settings for {d} in Tamurt's built-in provider list.")],
        help: None,
    })
}

// ---------------------------------------------------------------- Proton Mail Bridge

pub fn is_proton(domain: &str) -> bool {
    matches!(domain, "proton.me" | "protonmail.com" | "protonmail.ch" | "pm.me")
}

pub const BRIDGE_IMAP: u16 = 1143;
pub const BRIDGE_SMTP: u16 = 1025;

/// How a mail server on this computer starts: it speaks first (STARTTLS), it waits for a
/// secure connection (SSL), or nothing is there.
fn security_at(port: u16) -> Option<&'static str> {
    use std::io::Read;
    let wait = std::time::Duration::from_millis(1200);
    let mut s = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), wait).ok()?;
    s.set_read_timeout(Some(wait)).ok()?;
    let mut b = [0u8; 1];
    Some(if matches!(s.read(&mut b), Ok(1)) { "starttls" } else { "ssl" })
}

/// Proton keeps mail encrypted, so mail apps reach it only through Proton Mail Bridge, an app
/// for computers that Proton includes in its paid plans.
pub fn proton(email: &str, mut log: Vec<String>, imap: u16, smtp: u16) -> DetectResult {
    if cfg!(any(target_os = "android", target_os = "ios")) {
        log.push("Proton Mail Bridge only runs on computers.".into());
        return DetectResult { source: "bridgeComputer".into(), log, ..Default::default() };
    }
    let found = security_at(imap);
    let on = found.is_some();
    log.push(if on { format!("Proton Mail Bridge answers on this computer (port {imap}).") } else { format!("Proton Mail Bridge doesn't answer on this computer (port {imap}).") });
    DetectResult {
        source: if on { "bridge" } else { "bridgeOff" }.into(),
        incoming: vec![cfg("imap", "127.0.0.1", imap as i64, found.unwrap_or("starttls"), email, "password")],
        outgoing: Some(cfg("smtp", "127.0.0.1", smtp as i64, security_at(smtp).unwrap_or("starttls"), email, "password")),
        help: if on {
            help(
                "Copy the password from Proton Mail Bridge",
                &["Open Proton Mail Bridge and choose your account.", "Under Mailbox details, copy the password and paste it here. Your Proton password won't work."],
                "https://proton.me/support/protonmail-bridge-clients-windows-thunderbird", "Where to find it", "Bridge password",
            )
        } else {
            help(
                "Start Proton Mail Bridge",
                &["Check that your Proton plan is a paid one: Proton only gives those Bridge. With a free plan, use Proton's own app or website.", "Install Proton Mail Bridge on this computer, sign in to it and leave it running.", "Then check again here."],
                "https://proton.me/mail/bridge", "Get Proton Mail Bridge", "Bridge password",
            )
        },
        log,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_provider_is_complete_and_secure() {
        for d in ["gmail.com", "outlook.com", "yahoo.fr", "icloud.com", "aol.com", "gmx.com", "gmx.ch", "web.de", "t-online.de", "posteo.de", "mailbox.org", "bluewin.ch", "ik.me",
            "orange.fr", "wanadoo.fr", "free.fr", "sfr.fr", "laposte.net", "libero.it", "seznam.cz", "zoho.com", "fastmail.com", "yandex.com", "mail.com"] {
            let r = known(d, &format!("sara@{d}")).unwrap_or_else(|| panic!("{d}"));
            assert!(r.incoming.iter().all(|c| c.security == "ssl" && !c.host.is_empty()), "{d}");
            let o = r.outgoing.unwrap();
            assert!(matches!((o.port, o.security.as_str()), (465, "ssl") | (587, "starttls")), "{d}");
            if let Some(h) = help_for(&r.incoming[0].host) {
                assert!(h.link.starts_with("https://") && !h.steps.is_empty() && !h.password_label.is_empty(), "{d}");
            }
        }
        assert!(known("example.com", "a@example.com").is_none());
    }

    #[test]
    fn user_names_follow_the_provider() {
        let user = |d: &str| known(d, &format!("sara@{d}")).unwrap().incoming[0].username.clone();
        assert_eq!(user("free.fr"), "sara");
        assert_eq!(user("laposte.net"), "sara");
        assert_eq!(user("web.de"), "sara");
        assert_eq!(user("bluewin.ch"), "sara@bluewin.ch");
    }

    #[test]
    fn a_running_bridge_is_found_with_its_kind_of_security() {
        use std::io::Write;
        let talks = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (p1, p2) = (talks.local_addr().unwrap().port(), silent.local_addr().unwrap().port());
        std::thread::spawn(move || while let Ok((mut s, _)) = talks.accept() { let _ = s.write_all(b"* OK [CAPABILITY IMAP4rev1 STARTTLS] ready\r\n"); });
        let r = proton("sara@proton.me", vec![], p1, p2);
        assert_eq!((r.source.as_str(), r.incoming[0].security.as_str(), r.incoming[0].host.as_str()), ("bridge", "starttls", "127.0.0.1"));
        assert_eq!(r.outgoing.unwrap().security, "ssl", "Bridge set to SSL waits for the secure connection");
        assert_eq!(r.help.unwrap().password_label, "Bridge password");
        drop(silent);
        let off = proton("sara@proton.me", vec![], p2, p2);
        assert_eq!(off.source, "bridgeOff");
    }
}
