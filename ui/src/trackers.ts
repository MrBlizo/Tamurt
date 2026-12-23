/**
 * Trackers in emails: tiny pictures that tell the sender when, where and on what you read, and
 * extra words at the end of links that say who you are. Both are taken out before an email is
 * shown, also when its pictures are allowed.
 */

/** Hosts and paths whose pictures only count openings. */
const COUNTERS = new RegExp([
  "list-manage\\.com/track", "mandrillapp\\.com/track", "sendgrid\\.net/wf/open", "/wf/open\\b", "mailgun\\.(org|net)/o/", "/o/[a-z0-9_=-]{20,}$", "hubspot[a-z]*\\.com/__ptq", "/__ptq\\.gif", "hubapi\\.com/.*open", "track\\.customer\\.io",
  "createsend\\d*\\.com/t/.*/o\\.gif", "cmail\\d*\\.com/t/.*/o\\.gif", "exct\\.net/open", "exacttarget\\.com/open", "/open\\.aspx\\?", "mktotrack|mkt\\d+\\.com/.*trk", "/trk\\?t=1", "marketo\\.(com|net)/trk", "pardot\\.com/r/", "constantcontact\\.com/on\\.jsp", "rs6\\.net/on\\.jsp",
  "google-analytics\\.com", "doubleclick\\.net", "facebook\\.com/tr", "pixel\\.(watch|app)", "superhuman\\.com", "mailtrack\\.io", "yesware\\.com", "bananatag\\.com", "getnotify\\.com", "mixmax\\.com/api/track", "streak\\.com", "outreach\\.io/", "salesloft\\.com/t", "litmus\\.com|emltrk\\.com",
  "braze\\.(com|eu)/.*open", "klaviyo(mail)?\\.com/.*(open|track)", "iterable\\.com/.*open", "sparkpostmail\\.com/q", "awstrack\\.me", "/open\\?(id|e|m|u|token|uid)=", "/(open|pixel|track|beacon|tracking|openrate)(\\.|/)(gif|png|php|jpg)?(\\?|$)", "/tracking/(open|pixel)", "/e?o(pen)?\\.gif", "/spacer\\.gif\\?.+", "convertkit-mail\\d*\\.com/o/", "substack\\.com/o/", "beehiiv\\.com/.*open", "mailerlite|mlsend\\.com/o",
].join("|"), "i");

/** Words that only say who clicked or which email it was. */
const LABELS = /^(utm_[a-z_]+|mc_(cid|eid)|fbclid|gclid|gclsrc|dclid|gbraid|wbraid|msclkid|yclid|twclid|ttclid|igshid|igsh|mibextid|_hs(enc|mi)|__hs(tc|sc|fp)|hsCtaTracking|mkt_tok|vero_(id|conv)|oly_(anon|enc)_id|ck_subscriber_id|_ke|_kx|trk_(contact|msg|module|sid)|elq(TrackId|aid|at|Campaign.*)?|s_cid|sc_(campaign|channel|content|country|geo|medium|outcome|publisher)|_openstat|wickedid|rb_clickid|ml_subscriber(_hash)?|cm(mmc|_mmc)|bsft_[a-z]+|sfmc_(id|sub|activityid)|et_(rid|cid)|guccounter|guce_referrer(_sig)?|nr_email_referer|spm|dm_i|pk_(campaign|kwd|source|medium|content)|mtm_[a-z]+|piwik_[a-z]+)$/i;

const attr = (tag: string, name: string) => { const m = new RegExp(`\\s${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)'|([^\\s>]+))`, "i").exec(tag); return m ? m[1] ?? m[2] ?? m[3] ?? "" : ""; };
const plainUrl = (u: string) => u.replace(/&amp;/gi, "&").trim();

/** One link without its labels; the same text when there is nothing to take out. */
export function cleanLink(url: string): string {
  const u = plainUrl(url);
  if (!/^https?:\/\//i.test(u)) return url;
  // a detour that only counts the click, with the real address written in it
  const via = /^https?:\/\/(?:www\.google\.[a-z.]+\/url\?|l\.facebook\.com\/l\.php\?|l\.instagram\.com\/\?|lnkd\.in\/redir\?|out\.reddit\.com\/[^?]*\?|www\.youtube\.com\/redirect\?)(.*)$/i.exec(u);
  if (via) {
    const to = new URLSearchParams(via[1].split("#")[0]);
    const real = to.get("q") || to.get("url") || to.get("u") || "";
    if (/^https?:\/\//i.test(real)) return cleanLink(real);
  }
  const at = u.indexOf("?");
  if (at < 0) return url;
  const hash = u.indexOf("#", at), end = hash < 0 ? u.length : hash;
  const all = u.slice(at + 1, end).split("&"), kept = all.filter((p) => { let k = p.split("=")[0]; try { k = decodeURIComponent(k); } catch { /* as it is */ } return !LABELS.test(k); });
  if (kept.length === all.length) return url;
  return u.slice(0, at) + (kept.length ? `?${kept.join("&")}` : "") + (hash < 0 ? "" : u.slice(hash));
}

function counts(tag: string): boolean {
  const src = plainUrl(attr(tag, "src"));
  if (!/^\s*(https?:)?\/\//i.test(src)) return false;
  const css = attr(tag, "style");
  const side = (n: string) => { const c = new RegExp(`(?:^|[;\\s])${n}\\s*:\\s*([\\d.]+)(?:px)?\\b`, "i").exec(css); const a = attr(tag, n); return c ? Number(c[1]) : /^\s*[\d.]+(px)?\s*$/i.test(a) ? parseFloat(a) : null; };
  const w = side("width"), h = side("height");
  // one dot, or drawn so that nobody sees it
  if (w !== null && h !== null && w <= 2 && h <= 2) return true;
  if (/display\s*:\s*none|visibility\s*:\s*hidden|opacity\s*:\s*0(?![.\d])/i.test(css) && !/\sclass\s*=/i.test(tag)) return true;
  // a picture with a size of its own is there to be seen
  return !((w !== null && w > 2) || (h !== null && h > 2)) && COUNTERS.test(src);
}

export interface Cleaned { html: string; pictures: number; links: number }

/** The email without trackers, and how many there were. */
export function withoutTrackers(html: string): Cleaned {
  let pictures = 0, links = 0;
  const out = html
    .replace(/<img\b[^>]*>/gi, (tag) => { if (!counts(tag)) return tag; pictures++; return ""; })
    .replace(/(<a\b[^>]*?\shref\s*=\s*)("([^"]*)"|'([^']*)')/gi, (all, before: string, _q: string, a?: string, b?: string) => {
      const was = a ?? b ?? "", now = cleanLink(was);
      if (now === was) return all;
      links++;
      return `${before}"${now.replace(/&/g, "&amp;").replace(/"/g, "&quot;")}"`;
    });
  return { html: out, pictures, links };
}
