//! Inbox categories like Gmail's tabs: primary, promotions, social, updates, forums.
//!
//! Gmail accounts get the category Gmail itself chose (see `net::gmail_categories`).
//! Every other account is sorted here from the message's own headers.

use rusqlite::{params, Connection};


const SOCIAL_DOMAINS: &[&str] = &[
    "facebookmail.com", "facebook.com", "linkedin.com", "x.com", "twitter.com", "instagram.com", "tiktok.com",
    "pinterest.com", "redditmail.com", "reddit.com", "snapchat.com", "discord.com", "quora.com", "youtube.com",
    "whatsapp.com", "threads.net", "tumblr.com", "mastodon.social", "meetup.com", "strava.com", "telegram.org",
];

const UPDATE_WORDS: &[&str] = &[
    "receipt", "invoice", "order", "your account", "security", "sign-in", "sign in", "login", "verify", "verification",
    "password", "confirm", "confirmation", "statement", "payment", "shipped", "delivery", "booking", "reservation",
    "ticket", "alert", "notification", "submission", "case ", "subscription", "renewal", "code", "billing",
];

const PROMO_WORDS: &[&str] = &[
    "% off", "sale", "deal", "offer", "discount", "coupon", "free shipping", "newsletter", "save ", "limited time",
    "black friday", "cyber monday", "new arrivals", "don't miss", "last chance", "promo",
];

fn domain_of(addr: &str) -> String {
    addr.rsplit('@').next().unwrap_or("").trim_end_matches('>').to_ascii_lowercase()
}

fn has_any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

/// Picks a category from the raw message headers.
pub fn classify(raw: &[u8]) -> &'static str {
    let Some(msg) = mail_parser::MessageParser::default().parse_headers(raw) else { return "primary" };
    let from = msg.from().and_then(|a| a.first()).and_then(|a| a.address()).unwrap_or("").to_ascii_lowercase();
    let domain = domain_of(&from);
    let subject = msg.subject().unwrap_or("").to_lowercase();
    let h = |name: &str| msg.header_raw(name).map(|v| v.trim().to_ascii_lowercase());

    if SOCIAL_DOMAINS.iter().any(|d| domain == *d || domain.ends_with(&format!(".{d}"))) {
        return "social";
    }
    // mailing lists and groups people talk in
    if h("List-Id").is_some() && h("List-Post").is_some() {
        return "forums";
    }
    let bulk = h("Precedence").is_some_and(|p| p == "bulk" || p == "list");
    let unsubscribe = h("List-Unsubscribe").is_some();
    let marketing = ["X-Campaign", "X-Campaign-Id", "X-Mailchimp-Id", "X-MC-User", "X-SG-EID", "X-Marketing", "Feedback-ID"]
        .iter()
        .any(|n| h(n).is_some());
    let robot = from.starts_with("no-reply") || from.starts_with("noreply") || from.starts_with("donotreply")
        || from.starts_with("do-not-reply") || from.starts_with("notification") || from.starts_with("alerts")
        || from.starts_with("support") || from.starts_with("account") || from.starts_with("billing")
        || h("Auto-Submitted").is_some_and(|v| v != "no");

    if has_any(&subject, PROMO_WORDS) && (unsubscribe || bulk || marketing) {
        return "promotions";
    }
    if robot && has_any(&subject, UPDATE_WORDS) {
        return "updates";
    }
    if unsubscribe && (marketing || bulk || from.contains("news") || from.contains("marketing") || from.contains("offers") || from.contains("hello@")) {
        return "promotions";
    }
    if robot || unsubscribe || bulk {
        return "updates";
    }
    "primary"
}

/// Gives a category to older messages that have none yet (one pass, at start).
pub fn backfill(conn: &Connection) -> Result<usize, String> {
    let rows: Vec<(i64, Vec<u8>)> = {
        let mut st = conn
            .prepare("SELECT id, raw FROM messages WHERE category='' AND raw IS NOT NULL")
            .map_err(|e| e.to_string())?;
        let it = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        it.filter_map(Result::ok).collect()
    };
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    for (id, raw) in &rows {
        tx.execute("UPDATE messages SET category=?2 WHERE id=?1", params![id, classify(raw)]).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(rows.len())
}

#[cfg(test)]
mod tests {
    use super::classify;

    fn mail(headers: &str, subject: &str) -> Vec<u8> {
        format!("{headers}Subject: {subject}\r\nTo: me@example.org\r\n\r\nHello\r\n").into_bytes()
    }

    #[test]
    fn sorts_common_senders() {
        assert_eq!(classify(&mail("From: Ana <ana@example.org>\r\n", "Lunch tomorrow?")), "primary");
        assert_eq!(classify(&mail("From: LinkedIn <messages-noreply@linkedin.com>\r\n", "You appeared in 5 searches")), "social");
        assert_eq!(
            classify(&mail("From: Shop <news@shop.example>\r\nList-Unsubscribe: <mailto:u@shop.example>\r\n", "50% off this weekend")),
            "promotions"
        );
        assert_eq!(classify(&mail("From: Bank <no-reply@bank.example>\r\n", "Your statement is ready")), "updates");
        assert_eq!(
            classify(&mail("From: Bob <bob@example.org>\r\nList-Id: <rust.lists.example>\r\nList-Post: <mailto:rust@lists.example>\r\n", "Re: borrow checker")),
            "forums"
        );
    }
}
