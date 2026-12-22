import { renderAsync } from "docx-preview";
import { currentZoom, el, Finder, root, run } from "./frame";

const finder = new Finder(() => [root()]);
/** Word pages have a fixed width: on a narrow screen they shrink to fit. */
function fit() {
  const page = root().querySelector("section.docx") as HTMLElement | null;
  if (!page) return;
  const w = document.documentElement.clientWidth;
  (root().style as any).zoom = String(Math.min(1, (w - (w < 700 ? 12 : 48)) / parseFloat(getComputedStyle(page).width)) * currentZoom());
}
run({
  async open(data) {
    root().className = "word";
    const body = el("div"), style = el("div");
    root().append(style, body);
    await renderAsync(new Uint8Array(data), body, style, { inWrapper: false, useBase64URL: true, renderAltChunks: false, experimental: true, ignoreLastRenderedPageBreak: false } as any);
    // bullets come from Word's Symbol and Wingdings fonts, which phones don't have
    const dots: Record<string, string> = { "\uf0b7": "•", "\uf0a7": "▪", "\uf0d8": "➢", "\uf0fc": "✓", "\uf0a8": "◻", "\uf076": "❖" };
    for (const s of Array.from(style.querySelectorAll("style"))) {
      const css = s.textContent!, fixed = css.replace(/content:([^;}]*[\uf000-\uf0ff][^;}]*)([;}])/g, (_, v: string, end: string) => `content:${v.replace(/[\uf000-\uf0ff]/g, (c) => dots[c] || "•")};font-family:inherit !important${end}`);
      if (fixed !== css) s.textContent = fixed;
    }
    const n = body.querySelectorAll("section.docx").length;
    if (!n) throw new Error("This Word document has no pages that Tamurt can show.");
    fit();
    return { info: `${n} page${n > 1 ? "s" : ""}` };
  },
  zoom: fit, resize: fit,
  async find(t, b) { return finder.run(t, b); },
});
