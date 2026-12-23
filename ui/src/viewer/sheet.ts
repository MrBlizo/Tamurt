import { unzipSync } from "fflate";
import { format, isDateFormat } from "numfmt";
import { currentZoom, el, post, root, run } from "./frame";

interface Style { px: number; css: string; fmt: string; align: string }
interface Cell { t: string; num?: boolean; s?: Style }
interface Sheet { name: string; load: () => Grid; grid?: Grid }
interface Grid { rows: Map<number, Map<number, Cell>>; nRows: number; nCols: number; widths: number[]; heights: Map<number, number>; merges: { r: number; c: number; r2: number; c2: number }[]; frozen: number; cut?: boolean; lines: boolean }

// a sheet's cells are read piece by piece, so size matters less than it did: this guards the memory
const MAX_XML = 420_000_000, MAX_CELLS = 1_500_000;
const ROW = 21, NUMS = 46;
let sheets: Sheet[] = [], at = 0;

// ------------------------------------------------------------------ reading .xlsx

const colNo = (ref: string) => { let n = 0; for (const ch of ref) { const c = ch.charCodeAt(0); if (c < 65 || c > 90) break; n = n * 26 + c - 64; } return n - 1; };
const colName = (i: number) => { let s = ""; for (i++; i > 0; i = Math.floor((i - 1) / 26)) s = String.fromCharCode(65 + ((i - 1) % 26)) + s; return s; };
const kids = (e: Element | null | undefined, name: string) => (e ? Array.from(e.children).filter((c) => c.localName === name) : []);
const kid = (e: Element | null | undefined, name: string) => kids(e, name)[0] as Element | undefined;

const INDEXED = ("000000 FFFFFF FF0000 00FF00 0000FF FFFF00 FF00FF 00FFFF 000000 FFFFFF FF0000 00FF00 0000FF FFFF00 FF00FF 00FFFF 800000 008000 000080 808000 800080 008080 C0C0C0 808080 9999FF 993366 FFFFCC CCFFFF 660066 FF8080 0066CC CCCCFF "
  + "000080 FF00FF FFFF00 00FFFF 800080 800000 008080 0000FF 00CCFF CCFFFF CCFFCC FFFF99 99CCFF FF99CC CC99FF FFCC99 3366FF 33CCCC 99CC00 FFCC00 FF9900 FF6600 666699 969696 003366 339966 003300 333300 993300 993366 333399 333333").split(" ");

const attr = (tag: string, name: string) => { const m = tag.match(ATTR[name] ??= new RegExp(`(?:^|\\s)${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`)); return m ? m[1] ?? m[2] : ""; };
const ATTR: Record<string, RegExp> = {};
const NAMED: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };
/** Text between tags, with its escapes turned back ("&amp;", "&#233;", Excel's own "_x000D_"). */
const letters = (t: string) => {
  if (t.includes("<![CDATA[")) t = t.replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, (_, x: string) => x.replace(/&/g, "&amp;"));
  if (t.includes("&")) t = t.replace(/&(?:#x([0-9a-f]+)|#(\d+)|(\w+));/gi, (all, h, d, n) => { const k = h ? parseInt(h, 16) : d ? Number(d) : 0; return n ? NAMED[n] ?? all : k > 0 && k < 0x110000 ? String.fromCodePoint(k) : all; });
  return t.includes("_x00") ? t.replace(/_x00([0-9a-f]{2})_/gi, (_, h) => String.fromCharCode(parseInt(h, 16))) : t;
};
/** The words of a rich text, without the reading aids (rPh) that Japanese files carry. */
const textIn = (x: string) => {
  if (x.includes("rPh")) x = x.replace(/<(?:\w+:)?rPh\b[\s\S]*?<\/(?:\w+:)?rPh>/g, "");
  let out = ""; for (const m of x.matchAll(/<(?:\w+:)?t(?:\s[^>]*)?>([\s\S]*?)<\/(?:\w+:)?t>/g)) out += letters(m[1]);
  return out;
};
const sharedOf = (x: string) => { const out: string[] = []; for (const m of x.matchAll(/<(?:\w+:)?si\b[^>]*?(?:\/>|>([\s\S]*?)<\/(?:\w+:)?si>)/g)) out.push(textIn(m[1] || "")); return out; };

/** What really is inside, whatever the name says: many programs save a table or an old workbook as ".xlsx". */
function kindOf(b: Uint8Array): "zip" | "old" | "locked" | "html" | "text" {
  if (b[0] === 0x50 && b[1] === 0x4b) return "zip";
  if (b[0] === 0xd0 && b[1] === 0xcf) {
    // a workbook with a password is wrapped in an old-style container
    const mark = "EncryptedPackage", lim = Math.min(b.length, 4_000_000);
    for (let i = 512; i < lim - 32; i += 64) if (b[i] === 69 && mark.split("").every((ch, k) => b[i + 2 * k] === ch.charCodeAt(0))) return "locked";
    return "old";
  }
  return /^\s*(<\?xml|<!doctype|<html|<table|<head|<meta)/i.test(new TextDecoder().decode(b.subarray(0, 400)).replace(/^\ufeff/, "")) ? "html" : "text";
}

/** Tables on a web page saved as a workbook. */
function htmlSheets(t: string): Sheet[] {
  const doc = new DOMParser().parseFromString(t, "text/html");
  return Array.from(doc.querySelectorAll("table")).filter((x) => !x.querySelector("table")).slice(0, 40).map((x, i) => plain(`Table ${i + 1}`, Array.from(x.rows).map((r) => Array.from(r.cells).map((c) => { const v = (c.textContent || "").trim(); return /^-?\d{1,15}(\.\d+)?$/.test(v) && !/^-?0\d/.test(v) ? Number(v) : v; }))));
}

function readXlsx(data: ArrayBuffer): Sheet[] {
  let total = 0;
  const zip = unzipSync(new Uint8Array(data), {
    filter: (f) => {
      // some programs name the workbook differently, or write folders with a backslash
      if (!/^\/?(_rels\/\.rels|xl\/(workbook[^/]*\.xml|styles[^/]*\.xml|sharedStrings[^/]*\.xml|theme\/theme1\.xml|worksheets\/[^/]+\.xml|_rels\/workbook[^/]*\.rels))$/i.test(f.name.replace(/\\/g, "/"))) return false;
      total += f.originalSize;
      if (total > MAX_XML) throw new Error("This workbook is too large to show here. Open it in Excel or another spreadsheet app.");
      return true;
    },
  });
  const names = Object.keys(zip), tidy = (n: string) => n.replace(/\\/g, "/").replace(/^\//, "").toLowerCase();
  const find = (path: string) => names.find((n) => tidy(n) === tidy(path));
  const words = (path: string) => { const k = find(path); if (!k) return ""; const b = zip[k]; return new TextDecoder(b[0] === 0xff && b[1] === 0xfe ? "utf-16le" : b[0] === 0xfe && b[1] === 0xff ? "utf-16be" : "utf-8").decode(b); };
  const parse = (t: string) => (t ? new DOMParser().parseFromString(t.replace(/^(<\?xml[^>]*?)\s+encoding=["'][^"']*["']/, "$1"), "application/xml").documentElement : null);
  const xml = (path: string) => parse(words(path));
  const main = kids(xml("_rels/.rels"), "Relationship").find((r) => /\/officeDocument$/i.test(r.getAttribute("Type") || ""))?.getAttribute("Target") || "";
  const book = find(main) ? main : find("xl/workbook.xml") ? "xl/workbook.xml" : names.find((n) => /^xl\/workbook[^/]*\.xml$/.test(tidy(n))) || "";
  const wb = xml(book);
  if (!wb) throw new Error("This file is not a spreadsheet Tamurt can read.");
  const d1904 = /^(1|true)$/.test(kid(wb, "workbookPr")?.getAttribute("date1904") || "");
  const rels = new Map(kids(xml(tidy(book).replace(/([^/]+)$/, "_rels/$1.rels")), "Relationship").map((r) => [r.getAttribute("Id"), r.getAttribute("Target") || ""]));
  const shared = sharedOf(words(names.find((n) => /^xl\/sharedstrings[^/]*\.xml$/.test(tidy(n))) || ""));

  // colours: fixed, from the old palette, or from the theme with a tint
  const scheme = kid(kid(xml("xl/theme/theme1.xml"), "themeElements"), "clrScheme");
  const themed = scheme ? Array.from(scheme.children).map((c) => { const v = c.firstElementChild; return v?.getAttribute("val")?.length === 6 ? v.getAttribute("val")! : v?.getAttribute("lastClr") || "000000"; }) : [];
  [themed[0], themed[1], themed[2], themed[3]] = [themed[1], themed[0], themed[3], themed[2]];
  const colour = (e: Element | undefined): string => {
    if (!e) return "";
    let hex = e.getAttribute("rgb")?.slice(-6) || "";
    if (!hex && e.hasAttribute("theme")) hex = themed[Number(e.getAttribute("theme"))] || "";
    if (!hex && e.hasAttribute("indexed")) hex = INDEXED[Number(e.getAttribute("indexed"))] || "";
    if (!/^[0-9a-f]{6}$/i.test(hex)) return "";
    const tint = Number(e.getAttribute("tint") || 0);
    return "#" + [0, 2, 4].map((i) => { const v = parseInt(hex.slice(i, i + 2), 16); return Math.round(tint < 0 ? v * (1 + tint) : v + (255 - v) * tint).toString(16).padStart(2, "0"); }).join("");
  };
  const st = xml(names.find((n) => /^xl\/styles[^/]*\.xml$/.test(tidy(n))) || "");
  const fmts = new Map(kids(kid(st, "numFmts"), "numFmt").map((f) => [Number(f.getAttribute("numFmtId")), f.getAttribute("formatCode") || "General"]));
  const BUILT: Record<number, string> = { 0: "General", 1: "0", 2: "0.00", 3: "#,##0", 4: "#,##0.00", 9: "0%", 10: "0.00%", 11: "0.00E+00", 12: "# ?/?", 13: "# ??/??", 14: "yyyy-mm-dd", 15: "d-mmm-yy", 16: "d-mmm", 17: "mmm-yy", 18: "h:mm AM/PM", 19: "h:mm:ss AM/PM", 20: "h:mm", 21: "h:mm:ss", 22: "yyyy-mm-dd h:mm", 37: "#,##0;(#,##0)", 38: "#,##0;[Red](#,##0)", 39: "#,##0.00;(#,##0.00)", 40: "#,##0.00;[Red](#,##0.00)", 45: "mm:ss", 46: "[h]:mm:ss", 47: "mm:ss.0", 48: "##0.0E+0", 49: "@" };
  const on = (e: Element | undefined) => !!e && !/^(0|false)$/.test(e.getAttribute("val") || "1");
  const fonts = kids(kid(st, "fonts"), "font").map((f) => {
    const c = colour(kid(f, "color")), size = Number(kid(f, "sz")?.getAttribute("val") || 11);
    return (on(kid(f, "b")) ? "font-weight:700;" : "") + (on(kid(f, "i")) ? "font-style:italic;" : "") + (kid(f, "u") || on(kid(f, "strike")) ? `text-decoration:${kid(f, "u") ? "underline " : ""}${on(kid(f, "strike")) ? "line-through" : ""};` : "")
      + (size !== 11 ? `font-size:${(size * 12.6 / 11).toFixed(1)}px;` : "") + (c && c !== "#000000" ? `color:${c};` : "");
  });
  const fills = kids(kid(st, "fills"), "fill").map((f) => { const p = kid(f, "patternFill"); const c = p?.getAttribute("patternType") === "solid" ? colour(kid(p, "fgColor")) : ""; return c ? `background:${c};` : ""; });
  const borders = kids(kid(st, "borders"), "border").map((b) => ["left", "right", "top", "bottom"].map((side) => { const s = kid(b, side), k = s?.getAttribute("style"); return k ? `border-${side}:${/medium|thick/.test(k) ? 2 : 1}px ${/dash/i.test(k) ? "dashed" : /dot|hair/i.test(k) ? "dotted" : k === "double" ? "double" : "solid"} ${colour(kid(s, "color")) || "#444"};` : ""; }).join(""));
  const styles: Style[] = kids(kid(st, "cellXfs"), "xf").map((x) => {
    const n = (a: string) => Number(x.getAttribute(a) || 0), al = kid(x, "alignment");
    const h = al?.getAttribute("horizontal") || "", v = al?.getAttribute("vertical") || "bottom", fill = fills[n("fillId")] || "", font = fonts[n("fontId")] || "";
    return {
      px: Number(/font-size:([\d.]+)/.exec(font)?.[1] || 0),
      css: font + fill + (fill && !/(^|;)color:/.test(font) ? "color:#1d2330;" : "") + (borders[n("borderId")] || "") + `align-items:${v === "top" ? "flex-start" : v === "center" ? "center" : "flex-end"};` + (al?.getAttribute("wrapText") === "1" ? "white-space:pre-wrap;" : "") + (al?.getAttribute("indent") ? `padding-left:${4 + Number(al.getAttribute("indent")) * 9}px;` : ""),
      fmt: fmts.get(n("numFmtId")) || BUILT[n("numFmtId")] || "General", align: /center/.test(h) ? "center" : h === "right" ? "flex-end" : h === "left" ? "flex-start" : "",
    };
  });
  const show = (v: number, s?: Style): string => {
    if (!s || s.fmt === "General") return String(Number(v.toPrecision(11)));
    try { return format(s.fmt, d1904 && isDateFormat(s.fmt) ? v + 1462 : v); } catch { return String(v); }
  };

  return kids(kid(wb, "sheets"), "sheet").filter((s) => !/hidden/i.test(s.getAttribute("state") || "")).map((s) => ({
    name: s.getAttribute("name") || "Sheet",
    load: () => {
      const id = s.getAttributeNS("http://schemas.openxmlformats.org/officeDocument/2006/relationships", "id") || s.getAttribute("r:id");
      const target = (rels.get(id) || rels.get(s.getAttribute("r:id")) || "").replace(/\\/g, "/").replace(/^\/?(xl\/)?/, "");
      const whole = words("xl/" + target);
      // the cells are most of the file: they are read as text, and the rest as a document
      const a = whole.search(/<(?:\w+:)?sheetData\b[^>]*>/), z = Math.max(whole.lastIndexOf("sheetData>"), 0);
      const cellsAt = a >= 0 && z > a ? whole.indexOf(">", a) + 1 : -1, end = z ? whole.lastIndexOf("<", z) : -1;
      const doc = parse(cellsAt > 0 ? whole.slice(0, cellsAt) + whole.slice(end) : whole);
      const g: Grid = { rows: new Map(), nRows: 0, nCols: 0, widths: [], heights: new Map(), merges: [], frozen: 0, lines: true };
      if (!doc) return g;
      const view = kid(kid(doc, "sheetViews"), "sheetView");
      g.lines = view?.getAttribute("showGridLines") !== "0";
      const pane = kid(view, "pane");
      if (pane && /frozen/i.test(pane.getAttribute("state") || "")) g.frozen = Math.min(12, Number(pane.getAttribute("ySplit") || 0));
      const dw = Number(kid(doc, "sheetFormatPr")?.getAttribute("defaultColWidth") || 9);
      for (const c of kids(kid(doc, "cols"), "col")) for (let i = Number(c.getAttribute("min")) - 1; i < Math.min(Number(c.getAttribute("max")), 1000); i++) g.widths[i] = /^(1|true)$/.test(c.getAttribute("hidden") || "") ? 0 : Math.round(Number(c.getAttribute("width") || dw) * 7 + 5);
      let r = -1, seen = 0, at = cellsAt > 0 ? cellsAt : end;
      const rowOpen = /<(?:\w+:)?row\b([^>]*)>/g, cellRe = /<(?:\w+:)?c\b([^>]*?)(?:\/>|>([\s\S]*?)<\/(?:\w+:)?c>)/g;
      while (at < end) {
        rowOpen.lastIndex = at;
        const o = rowOpen.exec(whole);
        if (!o || o.index >= end) break;
        if (seen > MAX_CELLS) { g.cut = true; break; }
        const attrs = o[1], shut = attrs.endsWith("/");
        let stop = rowOpen.lastIndex;
        if (!shut) { const m = /<\/(?:\w+:)?row>/g; m.lastIndex = stop; const e = m.exec(whole); stop = e ? e.index : end; }
        r = attr(attrs, "r") ? Number(attr(attrs, "r")) - 1 : r + 1;
        if (/^(1|true)$/.test(attr(attrs, "hidden"))) g.heights.set(r, 0);
        else if (attr(attrs, "ht")) g.heights.set(r, Math.round(Number(attr(attrs, "ht")) * 4 / 3));
        const cells = new Map<number, Cell>(); let c = -1;
        if (!shut) for (const x of whole.slice(rowOpen.lastIndex, stop).matchAll(cellRe)) {
          seen++;
          const ref = attr(x[1], "r");
          c = ref ? colNo(ref) : c + 1;
          const style = styles[Number(attr(x[1], "s") || 0)], type = attr(x[1], "t") || "n", inside = x[2] || "", raw = letters(/<(?:\w+:)?v\b[^>]*>([\s\S]*?)<\/(?:\w+:)?v>/.exec(inside)?.[1] || "");
          let t = "", num = false;
          if (type === "s") t = shared[Number(raw)] ?? "";
          else if (type === "inlineStr") t = textIn(inside);
          else if (type === "b") t = raw === "1" ? "TRUE" : "FALSE";
          else if (type === "n") { if (raw !== "") { t = show(Number(raw), style); num = true; } }
          else t = raw;
          if (t || (style && /background|border/.test(style.css))) { cells.set(c, { t, num, s: style }); g.nCols = Math.max(g.nCols, c + 1); }
        }
        at = stop;
        if (cells.size) { g.rows.set(r, cells); g.nRows = r + 1; }
        // a row without a height of its own is as tall as its largest text
        if (!g.heights.has(r)) { let px = 0; for (const v of cells.values()) if (v.t && v.s) px = Math.max(px, v.s.px); if (px > 15) g.heights.set(r, Math.round(px * 1.55)); }
      }
      for (const m of kids(kid(doc, "mergeCells"), "mergeCell")) {
        const [a, b] = (m.getAttribute("ref") || "").split(":"); if (!b) continue;
        const p = { r: Number(a.replace(/\D/g, "")) - 1, c: colNo(a), r2: Number(b.replace(/\D/g, "")) - 1, c2: colNo(b) };
        g.merges.push(p); g.nCols = Math.max(g.nCols, Math.min(p.c2 + 1, g.nCols + 20));
      }
      for (let i = 0; i < g.nCols; i++) g.widths[i] ??= Math.round(dw * 7 + 5);
      return g;
    },
  }));
}

/** Rows of plain values (.csv here, .xls and .ods read by Tamurt itself): columns as wide as their text. */
function plain(name: string, rows: (string | number | boolean | null)[][]): Sheet {
  return { name, load: () => {
    const g: Grid = { rows: new Map(), nRows: rows.length, nCols: 0, widths: [], heights: new Map(), merges: [], frozen: 0, lines: true };
    rows.forEach((row, r) => { const m = new Map<number, Cell>(); row.forEach((v, c) => { if (v === null || v === "") return; const num = typeof v === "number"; const t = num ? String(Number((v as number).toPrecision(11))) : String(v); m.set(c, { t, num }); g.nCols = Math.max(g.nCols, c + 1); if (r < 400) g.widths[c] = Math.max(g.widths[c] || 64, Math.min(340, t.length * 7.2 + 16)); }); g.rows.set(r, m); });
    for (let i = 0; i < g.nCols; i++) g.widths[i] ??= 64;
    return g;
  } };
}

export function parseCsv(text: string): string[][] {
  const first = text.slice(0, text.indexOf("\n") < 0 ? undefined : text.indexOf("\n"));
  const sep = [",", ";", "\t", "|"].map((s) => [s, first.split(s).length] as const).sort((a, b) => b[1] - a[1])[0][0];
  const out: string[][] = []; let row: string[] = [], cur = "", q = false;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (q) { if (ch === '"') { if (text[i + 1] === '"') { cur += '"'; i++; } else q = false; } else cur += ch; }
    else if (ch === '"' && cur === "") q = true;
    else if (ch === sep) { row.push(cur); cur = ""; }
    else if (ch === "\n" || ch === "\r") { if (ch === "\r" && text[i + 1] === "\n") i++; row.push(cur); out.push(row); row = []; cur = ""; }
    else cur += ch;
  }
  if (cur || row.length) { row.push(cur); out.push(row); }
  return out;
}

// ------------------------------------------------------------------ drawing: only what is on screen

let host: HTMLElement, canvas: HTMLElement, head: HTMLElement, nums: HTMLElement, corner: HTMLElement, frozen: HTMLElement;
let tops: number[] = [], lefts: number[] = [];
let hits: [number, number][] = [], hitAt = -1, hitKey = "";
const grid = () => (sheets[at].grid ||= sheets[at].load());

function measure() {
  const g = grid(), z = currentZoom();
  const extraR = Math.max(g.nRows + 12, 40), extraC = Math.max(g.nCols + 3, 14);
  tops = [0]; for (let r = 0; r < extraR; r++) tops.push(tops[r] + (g.heights.get(r) ?? ROW) * z);
  lefts = [0]; for (let c = 0; c < extraC; c++) lefts.push(lefts[c] + (g.widths[c] ?? 68) * z);
}
const firstAt = (a: number[], v: number) => { let lo = 0, hi = a.length - 2; while (lo < hi) { const m = (lo + hi + 1) >> 1; if (a[m] <= v) lo = m; else hi = m - 1; } return lo; };

function cellBox(g: Grid, r: number, c: number, cell: Cell, span?: { r2: number; c2: number }) {
  const z = currentZoom(), d = el("div", "c" + (g.lines ? " l" : ""));
  let c2 = span ? span.c2 : c;
  // long text runs over empty neighbours, as in Excel
  if (!span && !cell.num && !cell.s?.css.includes("pre-wrap") && (!cell.s?.align || cell.s.align === "flex-start")) { const row = g.rows.get(r)!; const need = cell.t.length * 7 * z; while (c2 + 2 < lefts.length && lefts[c2 + 1] - lefts[c] < need && !row.get(c2 + 1)?.t && !(cell.s && /background|border/.test(cell.s.css))) c2++; }
  d.style.cssText = (cell.s?.css || "") + `left:${lefts[c]}px;top:${tops[r]}px;width:${lefts[Math.min(c2, lefts.length - 2) + 1] - lefts[c] + 1}px;height:${tops[Math.min(span?.r2 ?? r, tops.length - 2) + 1] - tops[r] + 1}px;justify-content:${cell.s?.align || (cell.num ? "flex-end" : "flex-start")};`;
  if (c2 > c && !span) d.classList.add("over");
  const s = el("span", "", cell.t); s.dir = "auto"; d.append(s);
  if (hitKey) { const i = hits.findIndex(([a, b]) => a === r && b === c); if (i >= 0) d.classList.add(i === hitAt ? "now" : "hit"); }
  return d;
}

function draw() {
  const g = grid(), z = currentZoom();
  const x0 = host.scrollLeft, y0 = host.scrollTop, fh = tops[g.frozen];
  const r0 = Math.max(g.frozen, firstAt(tops, y0 - 200)), r1 = Math.min(tops.length - 2, firstAt(tops, y0 + host.clientHeight + 200));
  const c0 = Math.max(0, firstAt(lefts, x0) - 6), c1 = Math.min(lefts.length - 2, firstAt(lefts, x0 + host.clientWidth) + 1);
  const covered = (r: number, c: number) => g.merges.find((m) => r >= m.r && r <= m.r2 && c >= m.c && c <= m.c2);
  const rows = (from: number, to: number) => {
    const f = document.createDocumentFragment(), done = new Set<object>();
    for (let r = from; r <= to; r++) {
      if (g.lines) for (let c = c0; c <= c1; c++) { const b = el("div", "g"); b.style.cssText = `left:${lefts[c]}px;top:${tops[r]}px;width:${lefts[c + 1] - lefts[c] + 1}px;height:${tops[r + 1] - tops[r] + 1}px`; f.append(b); }
    }
    for (let r = from; r <= to; r++) for (const [c, cell] of g.rows.get(r) || []) {
      const m = covered(r, c);
      if (m) { if (done.has(m)) continue; done.add(m); const lead = g.rows.get(m.r)?.get(m.c); if (lead) f.append(cellBox(g, m.r, m.c, lead, m)); continue; }
      if (c >= c0 && c <= c1) f.append(cellBox(g, r, c, cell));
    }
    return f;
  };
  canvas.style.width = `${lefts[lefts.length - 1]}px`; canvas.style.height = `${tops[tops.length - 1]}px`;
  canvas.replaceChildren(rows(r0, r1));
  frozen.style.height = `${fh}px`; frozen.style.display = g.frozen ? "" : "none";
  if (g.frozen) frozen.replaceChildren(rows(0, g.frozen - 1));
  const hf = document.createDocumentFragment();
  for (let c = c0; c <= c1; c++) if (lefts[c + 1] > lefts[c]) { const b = el("div", "", colName(c)); b.style.cssText = `left:${lefts[c]}px;width:${lefts[c + 1] - lefts[c]}px`; hf.append(b); }
  head.replaceChildren(hf);
  const nf = document.createDocumentFragment();
  const num = (r: number, cls = "") => { if (tops[r + 1] <= tops[r]) return; const b = el("div", cls, String(r + 1)); b.style.cssText = `top:${tops[r]}px;height:${tops[r + 1] - tops[r]}px;` + (cls ? `transform:translateY(${y0}px)` : ""); nf.append(b); };
  for (let r = r0; r <= r1; r++) num(r);
  for (let r = 0; r < g.frozen; r++) num(r, "f");
  nums.replaceChildren(nf);
  host.style.setProperty("--fs", `${12.6 * z}px`);
}

const rowsText = (g: Grid) => (g.cut ? `the first ${g.nRows.toLocaleString()} rows` : `${g.nRows.toLocaleString()} rows`);

function open(i: number, fade = true) {
  at = i; measure(); host.scrollTo(0, 0); hitKey = ""; draw();
  if (fade) canvas.animate([{ opacity: 0, transform: "translateY(8px)" }, { opacity: 1, transform: "none" }], { duration: 200, easing: "cubic-bezier(.2,0,0,1)" });
  const g = grid();
  post({ type: "info", info: rowsText(g) });
}

run({
  async open(data, x) {
    if (x.rows) sheets = x.rows.map((s: any) => plain(s.name, s.rows));
    else if (x.show === "csv") {
      const b = new Uint8Array(data); let t: string;
      try { t = new TextDecoder("utf-8", { fatal: true }).decode(b); } catch { t = new TextDecoder("windows-1252").decode(b); }
      sheets = [plain("CSV", parseCsv(t).map((r) => r.map((v) => (/^-?\d{1,15}([.,]\d+)?$/.test(v) && !/^-?0\d/.test(v) ? (v.includes(",") ? v : Number(v)) : v))))];
    } else {
      const b = new Uint8Array(data), kind = kindOf(b);
      if (kind === "locked") throw new Error("This workbook is protected with a password. Open it in Excel or another spreadsheet app.");
      const t = () => { try { return new TextDecoder(b[0] === 0xff && b[1] === 0xfe ? "utf-16le" : "utf-8", { fatal: true }).decode(b); } catch { return new TextDecoder("windows-1252").decode(b); } };
      if (kind === "zip") sheets = readXlsx(data);
      else if (kind === "html") sheets = htmlSheets(t());
      else if (kind === "text" && !b.subarray(0, 2000).includes(0)) sheets = [plain("Sheet", parseCsv(t()))];
      else throw new Error("This file is damaged, or it is not a spreadsheet.");
    }
    if (!sheets.length) throw new Error("This workbook has no visible sheets.");
    root().className = "sheet";
    host = el("div", "scroll"); corner = el("div", "corner"); head = el("div", "head"); nums = el("div", "nums"); canvas = el("div", "cells"); frozen = el("div", "frozen");
    host.dataset.keys = "1"; host.tabIndex = 0;
    host.append(corner, head, nums, frozen, canvas); root().append(host);
    host.addEventListener("scroll", () => requestAnimationFrame(draw), { passive: true });
    open(0, false); host.focus();
    return { info: rowsText(grid()), tabs: sheets.length > 1 ? sheets.map((s) => s.name) : undefined };
  },
  zoom() {
    // the cell in the top left corner stays there
    const r = firstAt(tops, host.scrollTop), c = firstAt(lefts, host.scrollLeft);
    measure(); draw(); host.scrollTo(lefts[c], tops[r]); draw();
  },
  tab: open,
  resize: () => draw(),
  async find(text, back) {
    const want = text.toLowerCase(), g = grid();
    if (!want) { hitKey = ""; hits = []; draw(); return { n: 0, of: 0 }; }
    if (hitKey !== want) { hits = []; for (const [r, row] of g.rows) for (const [c, v] of row) if (v.t.toLowerCase().includes(want)) hits.push([r, c]); hitKey = want; hitAt = back ? hits.length : -1; }
    if (!hits.length) { draw(); return { n: 0, of: 0 }; }
    hitAt = (hitAt + (back ? -1 : 1) + hits.length) % hits.length;
    const [r, c] = hits[hitAt];
    if (r >= g.frozen) host.scrollTop = Math.max(0, tops[r] - host.clientHeight / 2);
    if (lefts[c] < host.scrollLeft || lefts[c + 1] > host.scrollLeft + host.clientWidth - NUMS) host.scrollLeft = Math.max(0, lefts[c] - 80);
    draw();
    return { n: hitAt + 1, of: hits.length };
  },
});
