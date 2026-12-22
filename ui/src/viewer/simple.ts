import { currentZoom, el, Finder, root, run } from "./frame";

const finder = new Finder(() => [root()]);
let img: HTMLImageElement | null = null;
const fit = () => {
  if (!img) { (root().style as any).zoom = String(currentZoom()); return; }
  const k = Math.min(1, (innerWidth - 24) / img.naturalWidth, (innerHeight - 24) / img.naturalHeight) * currentZoom();
  img.style.width = `${img.naturalWidth * k}px`;
};
function text(data: ArrayBuffer) {
  const b = new Uint8Array(data);
  const enc = b[0] === 0xff && b[1] === 0xfe ? "utf-16le" : b[0] === 0xfe && b[1] === 0xff ? "utf-16be" : "utf-8";
  try { return new TextDecoder(enc, { fatal: true }).decode(b); } catch { return new TextDecoder("windows-1252").decode(b); }
}
run({
  async open(data, x) {
    if (x.show === "image") {
      root().className = "image";
      img = new Image();
      img.src = URL.createObjectURL(new Blob([data], { type: x.mime }));
      await img.decode().catch(() => { throw new Error("This picture is damaged or in a format Tamurt can't show."); });
      root().append(img); fit();
      return { info: `${img.naturalWidth} × ${img.naturalHeight}` };
    }
    if (x.show === "email") {
      root().className = "email";
      const m = x.email, head = el("header");
      head.append(el("h1", "", m.subject || "(no subject)"));
      for (const [k, v] of [["From", m.from], ["To", m.to], ["Date", m.date]]) if (v) { const r = el("p"); r.append(el("b", "", k + " "), v); head.append(r); }
      const body = el("article");
      if (m.html) {
        const d = new DOMParser().parseFromString(m.html, "text/html");
        d.querySelectorAll("script,iframe,object,embed,form,meta,link,base").forEach((n) => n.remove());
        // pictures from the web would tell the sender that you looked: they are left out
        d.querySelectorAll("img").forEach((n) => { if (!/^data:/i.test(n.getAttribute("src") || "")) n.remove(); });
        body.append(...Array.from(d.head.querySelectorAll("style")), ...Array.from(d.body.childNodes));
      } else body.append(el("pre", "", m.text || ""));
      root().append(head, body);
      return {};
    }
    root().className = "text";
    const t = text(data), cut = t.length > 2_000_000;
    root().append(el("pre", "", cut ? t.slice(0, 2_000_000) : t));
    return { info: cut ? "Start of a long file" : `${t.split("\n").length.toLocaleString()} lines` };
  },
  zoom: fit, resize: fit,
  async find(t, b) { return finder.run(t, b); },
});
