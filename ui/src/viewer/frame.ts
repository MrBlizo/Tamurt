/**
 * What every file viewer shares. This code runs inside a sealed frame: no network (its page
 * forbids it), no access to Tamurt's window, mail or commands. It gets the file's bytes from
 * Tamurt in a message and answers with messages.
 */

// Android puts its native bridge into every frame; nothing in here may reach it
for (const k of ["ipc", "__TAURI_INTERNALS__", "__TAURI__", "__TAURI_EVENT_PLUGIN_INTERNALS__", "chrome"]) {
  try { delete (window as any)[k]; } catch { /* fixed property */ }
  try { Object.defineProperty(window, k, { value: undefined, configurable: false }); } catch { /* already fixed */ }
}

export interface Opened { info?: string; tabs?: string[] }
export interface Handler {
  open(data: ArrayBuffer, extra: any): Promise<Opened>;
  /** 1 = 100 % */
  zoom?(z: number): void;
  tab?(i: number): void;
  /** Makes sure everything that can be searched is on the page. */
  find?(text: string, back: boolean): Promise<{ n: number; of: number }>;
  resize?(): void;
}

export const root = () => document.getElementById("root")!;
export const post = (m: any) => parent.postMessage({ viewer: true, ...m }, "*");

let zoomNow = 1;
export const currentZoom = () => zoomNow;

/** Marks every match and walks through them, using the browser's own highlight painting. */
export class Finder {
  private hits: Range[] = []; private at = -1; private key = "";
  constructor(private scope: () => HTMLElement[]) {}
  reset() { this.key = ""; }
  run(text: string, back: boolean) {
    const H = (window as any).Highlight, reg = (CSS as any).highlights;
    if (!text) { reg?.clear(); this.hits = []; this.key = ""; return { n: 0, of: 0 }; }
    if (text !== this.key) { this.hits = this.scope().flatMap((el) => rangesIn(el, text)); this.key = text; this.at = back ? this.hits.length : -1; }
    if (!this.hits.length) { reg?.clear(); return { n: 0, of: 0 }; }
    this.at = (this.at + (back ? -1 : 1) + this.hits.length) % this.hits.length;
    if (H && reg) { reg.set("found", new H(...this.hits)); reg.set("found-now", new H(this.hits[this.at])); }
    this.hits[this.at].startContainer.parentElement?.scrollIntoView({ block: "center", inline: "nearest" });
    return { n: this.at + 1, of: this.hits.length };
  }
}

/** Ranges of `text` in an element, also where a word is split over several pieces of text. */
export function rangesIn(el: HTMLElement, text: string): Range[] {
  const nodes: Text[] = [], starts: number[] = []; let all = "";
  const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
  while (walk.nextNode()) {
    const n = walk.currentNode as Text;
    if (!n.data || n.parentElement?.closest("style,script")) continue;
    starts.push(all.length); nodes.push(n); all += n.data;
  }
  const low = all.toLowerCase(), want = text.toLowerCase(), out: Range[] = [];
  if (low.length !== all.length) return out;
  const place = (p: number): [Text, number] => { let a = 0, b = starts.length - 1; while (a < b) { const m = (a + b + 1) >> 1; if (starts[m] <= p) a = m; else b = m - 1; } return [nodes[a], p - starts[a]]; };
  for (let i = low.indexOf(want); i >= 0 && out.length < 2000; i = low.indexOf(want, i + want.length)) {
    const r = document.createRange(), [a, ao] = place(i), [b, bo] = place(i + want.length - 1);
    r.setStart(a, ao); r.setEnd(b, bo + 1); out.push(r);
  }
  return out;
}

export function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = ""): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag); if (cls) e.className = cls; if (text) e.textContent = text; return e;
}

export function run(h: Handler) {
  const setZoom = (z: number, tell = false) => { zoomNow = Math.min(4, Math.max(0.25, z)); h.zoom ? h.zoom(zoomNow) : (root().style as any).zoom = String(zoomNow); if (tell) post({ type: "zoom", value: zoomNow }); };
  window.addEventListener("message", async (e) => {
    if (e.source !== parent) return;
    const m = e.data;
    try {
      if (m.type === "open") {
        document.documentElement.classList.toggle("dark", !!m.dark);
        const r = await h.open(m.data, m.extra || {});
        post({ type: "loaded", ...r });
      } else if (m.type === "zoom") setZoom(m.value);
      else if (m.type === "tab") h.tab?.(m.value);
      else if (m.type === "find") post({ type: "found", ...(await (h.find?.(m.text, m.back) ?? { n: 0, of: 0 })) });
      else if (m.type === "print") window.print();
      else if (m.type === "dark") document.documentElement.classList.toggle("dark", !!m.value);
    } catch (err: any) {
      post({ type: "error", message: String(err?.message || err) });
    }
  });
  window.addEventListener("keydown", (e) => {
    const ctrl = e.ctrlKey || e.metaKey;
    if (e.key === "Escape" || (ctrl && "fp+-=0".includes(e.key.toLowerCase())) || (!ctrl && (e.key === "ArrowLeft" || e.key === "ArrowRight") && !(e.target as HTMLElement).closest("[data-keys]"))) {
      e.preventDefault(); post({ type: "key", key: e.key, ctrl });
    }
  });
  // links leave through Tamurt, which opens the browser
  document.addEventListener("click", (e) => {
    const a = (e.target as HTMLElement).closest("a") as HTMLAnchorElement | null;
    if (!a) return;
    const to = a.getAttribute("href") || "";
    if (to.startsWith("#")) return;
    e.preventDefault();
    if (/^(https?:|mailto:)/i.test(to)) post({ type: "link", url: to });
  }, true);
  window.addEventListener("wheel", (e) => { if (!e.ctrlKey) return; e.preventDefault(); setZoom(zoomNow * Math.exp(-e.deltaY / 400), true); }, { passive: false });
  // two fingers
  let d0 = 0, z0 = 1;
  const dist = (t: TouchList) => Math.hypot(t[0].clientX - t[1].clientX, t[0].clientY - t[1].clientY);
  window.addEventListener("touchstart", (e) => { if (e.touches.length === 2) { d0 = dist(e.touches); z0 = zoomNow; } }, { passive: true });
  window.addEventListener("touchmove", (e) => { if (e.touches.length === 2 && d0) { e.preventDefault(); setZoom(z0 * dist(e.touches) / d0, true); } }, { passive: false });
  window.addEventListener("touchend", () => { d0 = 0; });
  let t: any = 0;
  window.addEventListener("resize", () => { clearTimeout(t); t = setTimeout(() => h.resize?.(), 120); });
  post({ type: "ready" });
}
