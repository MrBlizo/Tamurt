import { escapeHtml } from "./util";

/** How an email is laid out in its sealed frame, on screen and on paper. */

function plainToHtml(text: string) {
  return escapeHtml(text)
    .split("\n")
    .map((l) => (/^(&gt;\s?)+/.test(l) ? `<span class="pwq">${l}</span>` : l))
    .join("\n")
    .replace(ADDRESS_RE, asLink);
}

// a web address in text; what follows it in a sentence (a full stop, a bracket) isn't part of it
const ADDRESS_RE = /\b(?:https?:\/\/|www\.)(?:(?!&(?:gt|lt|quot|nbsp|#39|#160);)[^\s<>"'\u00a0])+/gi;
function asLink(url: string) {
  if (url.length > 3000) return url;
  let end = url.replace(/(?:[.,;:!?*]|&amp;)+$/, "");
  while (/[)\]]$/.test(end) && (end.match(/[)\]]/g) || []).length > (end.match(/[([]/g) || []).length) end = end.slice(0, -1).replace(/[.,;:!?]+$/, "");
  if (!/^(?:https?:\/\/|www\.)[^/?#]*\.[a-z]{2}/i.test(end) && !/^https?:\/\/(?:localhost|\d)/i.test(end)) return url;
  return `<a href="${/^www\./i.test(end) ? "https://" : ""}${end}">${end}</a>${url.slice(end.length)}`;
}

/** Web addresses that the sender's program left as plain text can be clicked too. */
export function linkAddresses(html: string) {
  if (!/https?:\/\/|www\./i.test(html)) return html;
  // read once from start to end: an email made to be slow to read must not be able to
  const n = html.length, low = html.toLowerCase();
  let out = "", i = 0, links = 0;
  while (i < n) {
    if (html[i] !== "<") {
      const next = html.indexOf("<", i), end = next < 0 ? n : next, text = html.slice(i, end);
      out += links ? text : text.replace(ADDRESS_RE, asLink);
      i = end;
      continue;
    }
    let end = -1;
    if (html.startsWith("<!--", i)) end = html.indexOf("-->", i + 4) + 3;
    else {
      const name = /^<\/?([a-z][a-z0-9:-]{0,30})/.exec(low.slice(i, i + 34))?.[1];
      if (!name) { out += "<"; i++; continue; }
      let at = i + 1;
      while (at < n && html[at] !== ">") {
        const q = html[at];
        if ((q === '"' || q === "'") && html[at - 1] === "=") { at = html.indexOf(q, at + 1); if (at < 0) break; }
        at++;
      }
      if (at < 0 || at >= n) break;
      end = at + 1;
      if (name === "a") links = html[i + 1] === "/" ? Math.max(0, links - 1) : links + 1;
      else if (/^(?:style|script|title|textarea)$/.test(name) && html[i + 1] !== "/") { const shut = low.indexOf(`</${name}`, end); if (shut < 0) break; end = shut; }
    }
    if (end < 3) break; // never closed: a browser shows nothing after it
    out += html.slice(i, end);
    i = end;
  }
  return out + html.slice(i);
}

/** An email in Arabic, Hebrew, Persian or Urdu whose program didn't say that it runs from right to left. */
export function runsRight(html: string) {
  if (/\sdir\s*=|direction\s*:/i.test(html)) return false;
  const text = html.replace(/<blockquote[\s\S]*$/i, "").replace(/<(style|script)[\s\S]*?<\/\1>|<[^>]*>|&\w+;/gi, " ");
  const right = (text.match(/[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc]/g) || []).length, left = (text.match(/[A-Za-z\u00c0-\u024f]/g) || []).length;
  return right > left;
}

function simpleHtml(html: string) {
  return html.replace(/<style[\s\S]*?<\/style>/gi, "").replace(/\sstyle\s*=\s*"[^"]*"/gi, "").replace(/\sstyle\s*=\s*'[^']*'/gi, "").replace(/<\/?(font|center)[^>]*>/gi, "");
}

const BLANK = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
const isRemote = (v: string) => /^\s*(https?:)?\/\//i.test(v);

/** Pictures the email shows inside its text ("cid:...") point to its attached copies. */
export function fillInlineImages(html: string, cids: Record<string, string>) {
  if (!Object.keys(cids).length) return html;
  return html.replace(/cid:([^"'()\s>]+)/gi, (all, id: string) => {
    let key = id;
    try { key = decodeURIComponent(id); } catch { /* keep as is */ }
    return cids[key.replace(/^<|>$/g, "").toLowerCase()] || all;
  });
}

/** Blocked remote pictures become quiet empty space of their size, not broken-image boxes. */
export function blockRemoteImages(html: string) {
  return html
    .replace(/<img\b[^>]*>/gi, (tag) => {
      const src = /\ssrc\s*=\s*("([^"]*)"|'([^']*)'|([^\s>]+))/i.exec(tag);
      const v = src ? (src[2] ?? src[3] ?? src[4] ?? "") : "";
      if (!src || !isRemote(v)) return tag;
      const num = (n: string) => { const m = new RegExp(`\\s${n}\\s*=\\s*["']?(\\d+)`, "i").exec(tag); return m ? Number(m[1]) : 0; };
      const w = num("width"), h = num("height");
      const size = w && h ? `width:${w}px;height:${h}px;` : "width:0;height:0;";
      let t = tag.replace(src[0], ` src="${BLANK}" data-pw-blocked="1"`).replace(/\ssrcset\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, "").replace(/\salt\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, ' alt=""');
      t = /\sstyle\s*=\s*"/i.test(t) ? t.replace(/(\sstyle\s*=\s*")/i, `$1${size}`) : t.replace(/^<img/i, `<img style="${size}"`);
      return t;
    })
    .replace(/\sbackground\s*=\s*("\s*(https?:)?\/\/[^"]*"|'\s*(https?:)?\/\/[^']*')/gi, "");
}

/** colour set by the email itself: a CSS colour or background, or an old-style colour attribute */
const OWN_COLOURS_RE = /(^|[\s;"'{])(color|background(-color)?)\s*:|\s(bgcolor|color|text)\s*=/i;

/** "As high as the window" has no meaning on a page that is as tall as its text: such heights count as a usual window. */
function steadyHeights(html: string) {
  const px = (css: string) => css.replace(/(\d*\.?\d+)[dsl]?vh\b/gi, (_, n) => `${Math.round(Number(n) * 7)}px`);
  return html.replace(/<style[\s\S]*?<\/style>|\sstyle\s*=\s*("[^"]*"|'[^']*')/gi, px);
}

/** Newsletters and other designed mail keep their own width; plain letters get lines that are easy to read. */
const DESIGNED_RE = /<table\b|<center\b|\bwidth\s*[:=]\s*["']?\s*[4-9]\d\d/i;
export const isDesigned = (m: { bodyHtml: string }, bodyAs: string) => bodyAs !== "plain" && !!m.bodyHtml && DESIGNED_RE.test(m.bodyHtml.replace(/<blockquote[\s\S]*$/i, ""));

export function buildDoc(m: { bodyHtml: string; bodyText: string }, opts: { remote: boolean; bodyAs: string; dark: boolean; zoom: number; cids?: Record<string, string>; page?: string; mono?: boolean; accent?: string }) {
  let inner: string;
  if (opts.bodyAs === "plain" || !m.bodyHtml) inner = `<div class="pw-plain">${plainToHtml(m.bodyText || "")}</div>`;
  else {
    inner = opts.bodyAs === "simple" ? simpleHtml(m.bodyHtml) : m.bodyHtml;
    inner = fillInlineImages(steadyHeights(inner), opts.cids || {});
    if (!opts.remote) inner = blockRemoteImages(inner);
    inner = linkAddresses(inner);
  }
  const dir = opts.bodyAs !== "plain" && m.bodyHtml && runsRight(m.bodyHtml) ? ' dir="rtl"' : "";
  const csp = opts.remote
    ? "default-src 'none'; img-src * data: blob:; style-src 'unsafe-inline' *; font-src * data:; media-src *"
    : "default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; font-src data:";
  // an email that sets its own colours (most designed mail, and Outlook's black text) would
  // be unreadable on a dark page: in dark mode it keeps a light page, as Thunderbird does
  const ownColours = opts.bodyAs !== "plain" && !!m.bodyHtml && OWN_COLOURS_RE.test(inner);
  const dark = opts.dark && !ownColours;
  const fg = dark ? "#e3e6ec" : "#263041";
  const bg = dark ? opts.page || "#1c2028" : opts.dark || ownColours || isDesigned(m, opts.bodyAs) ? "#ffffff" : opts.page || "#ffffff";
  // a page of another colour than what is around it needs an edge of its own
  const edge = bg === "#ffffff" && (opts.dark || !!opts.page) ? "16px 18px" : "2px 1px";
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${csp}">
<style>
html{background:${bg}}
body{font:16px/1.6 "Segoe UI",Roboto,system-ui,sans-serif;color:${fg};margin:0;padding:${edge};overflow-wrap:break-word;zoom:${opts.zoom}%}
body>p:first-child{margin-top:0}
blockquote{border-left:3px solid ${opts.accent || "#0e9f9a"};margin:8px 0;padding:2px 0 2px 12px;color:${dark ? "#aab2c0" : "#4b5566"}}
.pw-quote-header{color:${dark ? "#aab2c0" : "#4b5566"};margin-top:12px}
.pw-plain{white-space:pre-wrap;unicode-bidi:plaintext;text-align:start;${opts.mono ? 'font-family:"Cascadia Mono",Consolas,monospace;font-size:13.5px' : ""}}
.pwq{color:${dark ? "#7fc4c0" : "#0e7c86"}}
img{max-width:100%;height:auto}
img[data-pw-blocked]{background:${dark ? "#262b34" : "#f1f3f6"};border-radius:3px}
a{color:${dark ? "#6cc7f0" : "#1660c6"}}
table.pw-fwd th{text-align:right;padding-right:6px;color:#667}
.pw-signature{color:${dark ? "#98a1b0" : "#5d6777"}}
::selection{background:#bde4e2}
</style></head><body${dir}>${inner}</body></html>`;
}
