import { PptxViewer, RECOMMENDED_ZIP_LIMITS } from "@aiden0z/pptx-renderer";
import { currentZoom, el, Finder, post, root, run } from "./frame";

const finder = new Finder(() => [root()]);
let box: HTMLElement;
const fit = () => { const w = document.documentElement.clientWidth; box.style.width = `${Math.min(1100, w - (w < 700 ? 16 : 72)) * currentZoom()}px`; };
run({
  async open(data) {
    root().className = "slides";
    box = el("div", "deck"); root().append(box); fit();
    const v: any = await PptxViewer.open(data, box, { zipLimits: RECOMMENDED_ZIP_LIMITS, pdfjs: false } as any);
    const n = v.slideCount ?? v.slides?.length ?? 0;
    window.addEventListener("scroll", () => { const h = document.documentElement.scrollHeight / Math.max(1, n); post({ type: "page", n: Math.min(n, Math.floor((scrollY + innerHeight / 2) / h) + 1), of: n }); }, { passive: true });
    if (n) post({ type: "page", n: 1, of: n });
    return { info: n ? `${n} slide${n > 1 ? "s" : ""}` : "" };
  },
  zoom: () => fit(), resize: () => fit(),
  async find(t, b) { return finder.run(t, b); },
});
