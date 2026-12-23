/** Right-to-left writing: which way a paragraph runs, from its first letter or by the person's choice. */
const RTL = /[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc]/;
const LETTER = /\p{L}/u;

export function wayOf(text: string): "rtl" | "ltr" | "" {
  for (const c of text) if (LETTER.test(c)) return RTL.test(c) ? "rtl" : "ltr";
  return "";
}

const BLOCK = /^(P|DIV|LI|H[1-6]|BLOCKQUOTE|PRE|TD|TH|UL|OL)$/;
const chosen = new WeakSet<Element>();

/** The paragraph a place in the editor belongs to; null for text that is in none. */
function blockOf(n: Node | null, root: HTMLElement): HTMLElement | null {
  while (n && n !== root) {
    if (n.nodeType === 1 && BLOCK.test((n as Element).tagName)) return n as HTMLElement;
    n = n.parentNode;
  }
  return null;
}

/** While writing: Arabic, Hebrew and similar paragraphs turn by themselves. */
export function turnWhileWriting(root: HTMLElement) {
  const b = blockOf(window.getSelection()?.anchorNode ?? null, root);
  // quoted mail and paragraphs that hold others keep their own direction
  if (!b || b.closest("blockquote[type=cite]") || Array.from(b.children).some((c) => BLOCK.test(c.tagName))) return;
  const text = b.textContent || "", before = b.previousElementSibling;
  // a new paragraph after one whose direction was picked goes the same way
  if (text.length <= 1 && before && chosen.has(before) && before.getAttribute("dir") === b.getAttribute("dir")) chosen.add(b);
  if (chosen.has(b)) return;
  const way = wayOf(text);
  if (way === "rtl") { if (b.getAttribute("dir") !== "rtl") b.setAttribute("dir", "rtl"); }
  else if (way === "ltr" && b.getAttribute("dir") === "rtl") b.removeAttribute("dir");
}

/** The two buttons: every paragraph in the selection gets the direction. */
export function turnSelection(root: HTMLElement, dir: "rtl" | "ltr") {
  const s = window.getSelection();
  if (!s?.rangeCount || !root.contains(s.anchorNode)) { root.focus(); return; }
  if (!blockOf(s.anchorNode, root)) document.execCommand("formatBlock", false, "p");
  const r = s.getRangeAt(0);
  const all = Array.from(root.querySelectorAll<HTMLElement>("p,div,li,h1,h2,h3,h4,h5,h6,blockquote,pre,td,th")).filter((e) => r.intersectsNode(e));
  const own = blockOf(s.anchorNode, root);
  const set = all.filter((e) => !all.some((x) => x !== e && e.contains(x)));
  for (const e of set.length ? set : own ? [own] : []) {
    e.setAttribute("dir", dir);
    // an alignment picked for the other direction would hold it back
    if (/^(left|right)$/.test(e.style.textAlign)) e.style.textAlign = "";
    chosen.add(e);
    const list = e.tagName === "LI" ? e.parentElement : null;
    if (list && root.contains(list)) list.setAttribute("dir", dir);
  }
}
