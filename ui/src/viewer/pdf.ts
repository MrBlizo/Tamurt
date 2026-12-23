import * as pdfjs from "pdfjs-dist/legacy/build/pdf.mjs";
import { el, post, rangesIn, root, run } from "./frame";

interface Page { box: HTMLElement; n: number; w: number; h: number; drawn: number; busy: any; text: HTMLElement | null }
let doc: any = null, pages: Page[] = [], zoom = 1, fit = 1, texts: string[] | null = null;
let look: { key: string; list: [number, number][]; at: number } = { key: "", list: [], at: -1 };

/** The frame can load nothing itself: Tamurt hands it the part of PDF.js that a file needs. */
const asked = new Map<string, Promise<Uint8Array>>();
class Parts {
  fetch({ filename }: { kind: string; filename: string }) {
    if (!asked.has(filename)) asked.set(filename, new Promise((yes, no) => {
      const on = (e: MessageEvent) => {
        if (e.source !== parent || e.data?.type !== "part" || e.data.name !== filename) return;
        window.removeEventListener("message", on);
        e.data.data ? yes(new Uint8Array(e.data.data)) : no(new Error(`${filename} is missing`));
      };
      window.addEventListener("message", on);
      post({ type: "part", name: filename });
    }));
    // each reader takes its copy with it
    return asked.get(filename)!.then((b) => b.slice());
  }
}

const scale = () => fit * zoom;
function layout() {
  const w = document.documentElement.clientWidth;
  fit = Math.min(1.6, (w - (w < 700 ? 16 : 64)) / Math.max(...pages.map((p) => p.w)));
  for (const p of pages) { p.box.style.width = `${p.w * scale()}px`; p.box.style.height = `${p.h * scale()}px`; p.box.style.setProperty("--total-scale-factor", String(scale())); p.box.style.setProperty("--scale-factor", String(scale())); }
  paint();
}

/** Draws the pages near the screen and frees the ones far away. */
function paint() {
  const H = innerHeight;
  let now = 1, best = Infinity;
  for (const p of pages) {
    const r = p.box.getBoundingClientRect();
    const d = Math.abs(r.top + Math.min(r.height, H) / 2 - H / 2);
    if (d < best) { best = d; now = p.n; }
    if (r.bottom > -H && r.top < H * 2) draw(p);
    else if (p.drawn && (r.bottom < -H * 4 || r.top > H * 5)) { p.box.replaceChildren(); p.drawn = 0; p.text = null; }
  }
  post({ type: "page", n: now, of: pages.length });
}

async function draw(p: Page) {
  const s = scale();
  if (p.drawn === s || p.busy === s) return;
  p.busy = s;
  const page = await doc.getPage(p.n);
  if (p.busy !== s) return;
  const px = Math.min(window.devicePixelRatio || 1, Math.sqrt(16e6 / (p.w * p.h * s * s)));
  const vp = page.getViewport({ scale: s * px });
  const cv = el("canvas"); cv.width = Math.floor(vp.width); cv.height = Math.floor(vp.height);
  await page.render({ canvas: cv, viewport: vp }).promise;
  if (p.busy !== s) return;
  const t = el("div", "textLayer");
  const first = !p.drawn;
  p.box.replaceChildren(cv, t); p.drawn = s; p.busy = 0; p.text = t;
  if (first) cv.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 180 });
  await new (pdfjs as any).TextLayer({ textContentSource: await page.getTextContent(), container: t, viewport: page.getViewport({ scale: s }) }).render();
  mark();
}

function mark() {
  const reg = (CSS as any).highlights, H = (window as any).Highlight;
  if (!reg || !H) return;
  if (!look.key) { reg.clear(); return; }
  const all: Range[] = []; let cur: Range | null = null;
  const [cp, ci] = look.list[look.at] || [0, 0];
  for (const p of pages) if (p.text) rangesIn(p.text, look.key).forEach((r, i) => { all.push(r); if (p.n === cp && i === ci) cur = r; });
  reg.set("found", new H(...all));
  cur ? reg.set("found-now", new H(cur)) : reg.delete("found-now");
  return cur as Range | null;
}

run({
  async open(data, extra) {
    const url = URL.createObjectURL(new Blob([extra.worker], { type: "text/javascript" }));
    pdfjs.GlobalWorkerOptions.workerPort = new Worker(url);
    const task = pdfjs.getDocument({ data: new Uint8Array(data), enableXfa: false, isEvalSupported: false, BinaryDataFactory: Parts, useWorkerFetch: false, cMapPacked: true, cMapUrl: "part/", standardFontDataUrl: "part/", wasmUrl: "part/" } as any);
    task.onPassword = (_: any, why: number) => { post({ type: "password", wrong: why === 2 }); const on = (e: MessageEvent) => { if (e.source === parent && e.data.type === "password") { window.removeEventListener("message", on); _(e.data.value); } }; window.addEventListener("message", on); };
    doc = await task.promise;
    root().className = "pdf";
    // the first page gives every page its size; the others correct theirs as they are read
    const one = (await doc.getPage(1)).getViewport({ scale: 1 });
    for (let n = 1; n <= doc.numPages; n++) { const box = el("div", "page"); root().append(box); pages.push({ box, n, w: one.width, h: one.height, drawn: 0, busy: 0, text: null }); }
    layout();
    window.addEventListener("scroll", () => requestAnimationFrame(paint), { passive: true });
    (async () => { let odd = false; for (const p of pages) { const v = (await doc.getPage(p.n)).getViewport({ scale: 1 }); if (v.width !== p.w || v.height !== p.h) { p.w = v.width; p.h = v.height; odd = true; } } if (odd) layout(); })();
    return { info: `${doc.numPages} page${doc.numPages > 1 ? "s" : ""}` };
  },
  zoom(z) {
    const y = (scrollY + innerHeight / 2) / Math.max(1, document.documentElement.scrollHeight);
    zoom = z; layout();
    scrollTo(scrollX, y * document.documentElement.scrollHeight - innerHeight / 2);
  },
  async find(text, back) {
    if (!text) { look = { key: "", list: [], at: -1 }; mark(); return { n: 0, of: 0 }; }
    texts ||= await Promise.all(pages.map(async (p) => (await (await doc.getPage(p.n)).getTextContent()).items.map((i: any) => i.str ?? "").join("").toLowerCase()));
    if (look.key !== text) {
      const want = text.toLowerCase(), list: [number, number][] = [];
      texts.forEach((t, i) => { let k = 0; for (let a = t.indexOf(want); a >= 0; a = t.indexOf(want, a + want.length)) list.push([i + 1, k++]); });
      look = { key: text, list, at: back ? list.length : -1 };
    }
    if (!look.list.length) { mark(); return { n: 0, of: 0 }; }
    look.at = (look.at + (back ? -1 : 1) + look.list.length) % look.list.length;
    const p = pages[look.list[look.at][0] - 1];
    if (!p.text) { p.box.scrollIntoView({ block: "start" }); await draw(p); for (let i = 0; i < 40 && !p.text; i++) await new Promise((r) => setTimeout(r, 25)); }
    (mark() as Range | null)?.startContainer.parentElement?.scrollIntoView({ block: "center" });
    return { n: look.at + 1, of: look.list.length };
  },
  resize: layout,
});
