import DOMPurify from "dompurify";

/**
 * Makes an email's HTML safe to put into Tamurt's own page (the editor, when you reply, forward
 * or open a draft). An open email is shown in a sealed frame; the editor has no such frame, so
 * scripts, event handlers, forms, and styles that would reach outside the text must go first.
 *
 * The email's style sheets become inline styles, so quoted mail keeps its look. Pictures from
 * the internet are held back unless they are allowed: loading them would tell the sender that
 * you are answering. `restoreRemote` puts them back into what is sent.
 */
const BLANK = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
const REMOTE = /^\s*(https?:)?\/\//i;
const REMOTE_CSS = /url\(\s*["']?\s*(https?:)?\/\//i;

const purify = DOMPurify(window);
let holdRemote = true;

purify.addHook("afterSanitizeAttributes", (n) => {
  const el = n as HTMLElement;
  // names and classes could take on Tamurt's own styles or be mistaken for its buttons
  const own = (el.getAttribute("class") || "").split(/\s+/).filter((c) => c.startsWith("pw-"));
  if (own.length) el.setAttribute("class", own.join(" ")); else el.removeAttribute("class");
  el.removeAttribute("id");
  if (el.style) {
    // nothing may be laid over Tamurt's buttons
    for (const p of ["position", "z-index", "inset", "top", "left", "right", "bottom", "pointer-events"]) el.style.removeProperty(p);
    if (!el.getAttribute("style")) el.removeAttribute("style");
  }
  if (!holdRemote) return;
  const style = el.getAttribute("style") || "";
  if (REMOTE_CSS.test(style)) {
    el.setAttribute("data-pw-style", style);
    el.setAttribute("style", style.replace(/url\([^)]*\)/gi, "none"));
  }
  const bg = el.getAttribute("background");
  if (bg && REMOTE.test(bg)) { el.setAttribute("data-pw-background", bg); el.removeAttribute("background"); }
  el.removeAttribute("srcset");
  const src = el.getAttribute("src");
  if (src && REMOTE.test(src)) { el.setAttribute("data-pw-src", src); el.setAttribute("src", BLANK); }
  if (el.hasAttribute("poster")) el.removeAttribute("poster");
});

/** Style sheets in the email, as inline styles on what they apply to. */
function inlineStyles(doc: Document) {
  const rules: { sel: string; style: CSSStyleDeclaration; rank: number }[] = [];
  for (const tag of Array.from(doc.querySelectorAll("style"))) {
    try {
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(tag.textContent || "");
      for (const r of Array.from(sheet.cssRules)) {
        if (!(r instanceof CSSStyleRule) || rules.length > 1500) continue;
        for (const sel of r.selectorText.split(",").map((s) => s.trim())) {
          if (!sel || /^(html|body|\*|:root)$/i.test(sel) || sel.includes(":")) continue;
          rules.push({ sel, style: r.style, rank: (sel.match(/#/g)?.length || 0) * 100 + (sel.match(/[.[]/g)?.length || 0) * 10 + (sel.match(/(^|[\s>+~])[a-z]/gi)?.length || 0) });
        }
      }
    } catch { /* a broken style sheet changes nothing */ }
    tag.remove();
  }
  // the most exact rule is written first; a property that is already there stays
  rules.map((r, i) => ({ ...r, i })).sort((a, b) => b.rank - a.rank || b.i - a.i).forEach(({ sel, style }) => {
    let hit: Element[] = [];
    try { hit = Array.from(doc.body.querySelectorAll(sel)).slice(0, 2000); } catch { return; }
    for (const el of hit as HTMLElement[]) {
      if (!el.style) continue;
      for (const p of Array.from(style)) if (!el.style.getPropertyValue(p)) el.style.setProperty(p, style.getPropertyValue(p));
    }
  });
}

export function cleanHtml(html: string, opts: { remote?: boolean } = {}): string {
  if (!html) return html;
  // a document made this way is inert: nothing in it runs or loads
  const doc = new DOMParser().parseFromString(html, "text/html");
  if (doc.querySelector("style")) inlineStyles(doc);
  holdRemote = !opts.remote;
  return purify.sanitize(doc.body.innerHTML, {
    USE_PROFILES: { html: true },
    FORBID_TAGS: ["style", "form", "input", "button", "textarea", "select", "option", "dialog", "audio", "video", "source", "picture", "template", "slot"],
    FORBID_ATTR: ["autofocus", "contenteditable", "tabindex", "popover", "popovertarget", "draggable", "accesskey"],
    ADD_ATTR: ["bgcolor", "background", "target"],
    ALLOW_ARIA_ATTR: false,
  }) as unknown as string;
}

/** What is sent or saved has its pictures from the internet again. */
export function restoreRemote(html: string): string {
  if (!html.includes("data-pw-")) return html;
  const doc = new DOMParser().parseFromString(html, "text/html");
  for (const [from, to] of [["data-pw-src", "src"], ["data-pw-background", "background"], ["data-pw-style", "style"]]) {
    for (const el of Array.from(doc.body.querySelectorAll(`[${from}]`))) {
      const v = el.getAttribute(from) || "";
      if (to === "style" ? REMOTE_CSS.test(v) : REMOTE.test(v)) el.setAttribute(to, v);
      el.removeAttribute(from);
    }
  }
  return doc.body.innerHTML;
}
