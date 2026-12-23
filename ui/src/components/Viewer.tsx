import React, { useCallback, useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Download, ExternalLink, FileSpreadsheet, FileText, Image as ImageIcon, Mail, Minus, Plus, Presentation, Printer, Search, X, File as FileIcon } from "lucide-react";
import { api, errText } from "../api";
import { useApp } from "../store";
import { fmtSize } from "../util";
import { calm, EASE, SNAP } from "../motion";

/** Files opened inside Tamurt, read-only: PDF, Word, Excel, PowerPoint, pictures, text, CSV and saved emails. */

export interface ViewFile { id: number; filename: string; mime: string; size: number }
type Kind = "pdf" | "word" | "slides" | "sheet" | "simple";
interface How { frame: Kind; show?: "image" | "text" | "email" | "csv"; native?: boolean }

const BY_EXT: Record<string, How> = {
  pdf: { frame: "pdf" }, docx: { frame: "word" }, docm: { frame: "word" }, dotx: { frame: "word" }, pptx: { frame: "slides" }, pptm: { frame: "slides" }, ppsx: { frame: "slides" }, potx: { frame: "slides" },
  xlsx: { frame: "sheet" }, xlsm: { frame: "sheet" }, xltx: { frame: "sheet" }, xls: { frame: "sheet", native: true }, xlsb: { frame: "sheet", native: true }, ods: { frame: "sheet", native: true },
  csv: { frame: "sheet", show: "csv" }, tsv: { frame: "sheet", show: "csv" }, eml: { frame: "simple", show: "email" },
};
for (const e of "png jpg jpeg jfif gif webp bmp svg avif ico".split(" ")) BY_EXT[e] = { frame: "simple", show: "image" };
for (const e of "txt md log json xml yml yaml ini conf toml py js ts css rs c h cpp java sh bat ps1 sql tex bib srt vcf ics".split(" ")) BY_EXT[e] = { frame: "simple", show: "text" };
const BY_MIME: [RegExp, How][] = [
  [/^application\/pdf/, BY_EXT.pdf], [/wordprocessingml/, BY_EXT.docx], [/presentationml/, BY_EXT.pptx], [/spreadsheetml/, BY_EXT.xlsx], [/ms-excel$/, BY_EXT.xls], [/opendocument\.spreadsheet/, BY_EXT.ods],
  [/^text\/csv/, BY_EXT.csv], [/^message\/rfc822/, BY_EXT.eml], [/^image\/(png|jpe?g|gif|webp|bmp|svg|avif)/, BY_EXT.png], [/^text\/plain/, BY_EXT.txt],
];
const ext = (n: string) => (/\.([a-z0-9]+)$/i.exec(n)?.[1] || "").toLowerCase();
export function viewable(f: { filename: string; mime: string }): How | null {
  return BY_EXT[ext(f.filename)] || BY_MIME.find(([r]) => r.test(f.mime))?.[1] || null;
}

export function FileGlyph({ file, size = 16 }: { file: { filename: string; mime: string }; size?: number }) {
  const h = viewable(file);
  const [I, c] = h?.frame === "pdf" ? [FileText, "#d0453c"] : h?.frame === "word" ? [FileText, "#3b78c9"] : h?.frame === "slides" ? [Presentation, "#e07a2a"] : h?.frame === "sheet" ? [FileSpreadsheet, "#2e8b57"]
    : h?.show === "image" ? [ImageIcon, "#8b62c9"] : h?.show === "email" ? [Mail, "var(--accent)"] : h ? [FileText, "var(--muted)"] : [FileIcon, "var(--muted)"];
  return <I size={size} style={{ color: c as string, flexShrink: 0 }} />;
}

interface Req { files: ViewFile[]; at: number; rect: DOMRect | null; n: number }
let listener: ((r: Req) => void) | null = null, seq = 0;
/** Opens files in the viewer; it grows out of `from`, the thing that was clicked. */
export function openFiles(files: ViewFile[], at: number, from?: Element | null) {
  listener?.({ files, at, rect: from?.getBoundingClientRect() ?? null, n: ++seq });
}

export function ViewerHost() {
  const [req, setReq] = useState<Req | null>(null);
  useEffect(() => { listener = setReq; return () => { listener = null; }; }, []);
  return <AnimatePresence>{req && <Viewer key={req.n} req={req} onClose={() => setReq(null)} />}</AnimatePresence>;
}

// each viewer's code is fetched once, the first time that kind of file is opened
const code = new Map<string, Promise<string>>();
const load = (n: string) => { if (!code.has(n)) code.set(n, fetch(`viewer/${n}`).then((r) => { if (!r.ok) throw new Error("The viewer is missing from this copy of Tamurt. Install Tamurt again."); return r.text(); }).catch((e) => { code.delete(n); throw e; })); return code.get(n)!; };

/** A decoder, character table or font of the PDF reader, by its plain file name. */
const part = async (name: unknown) => {
  if (typeof name !== "string" || !/^[\w-]+\.(wasm|bcmap|pfb|ttf)$/.test(name)) return null;
  const r = await fetch(`viewer/pdf/${name}`).catch(() => null);
  return r?.ok ? r.arrayBuffer() : null;
};

function toBuffer(b64: string) {
  const s = atob(b64), out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out.buffer;
}

interface Status { state: "loading" | "ready" | "error" | "password"; error?: string; wrong?: boolean; info?: string; tabs?: string[]; page?: { n: number; of: number } }

/** One file in its sealed frame: scripts of Tamurt only, no network, no storage, no access to the app. */
const Frame = React.forwardRef<HTMLIFrameElement, { file: ViewFile; dark: boolean; onMsg: (m: any) => void }>(function Frame({ file, dark, onMsg }, ref) {
  const own = useRef<HTMLIFrameElement | null>(null);
  const [html, setHtml] = useState("");
  const pack = useRef<{ data: ArrayBuffer; extra: any } | null>(null);
  const say = useRef(onMsg); say.current = onMsg;
  useEffect(() => {
    let alive = true;
    const how = viewable(file)!;
    (async () => {
      const extra: any = { show: how.show, mime: ext(file.filename) === "svg" ? "image/svg+xml" : file.mime };
      const [js, css, worker, bytes] = await Promise.all([
        load(`${how.frame}.js`), load("frame.css"), how.frame === "pdf" ? load("pdf.worker.js") : "",
        how.native || how.show === "email" ? null : api.attachment(file.id),
      ]);
      if (how.native) extra.rows = await api.readSheet(file.id);
      // an old workbook with a new name (.xlsx): read like the old ones
      else if (how.frame === "sheet" && !how.show && bytes?.dataB64.startsWith("0M8R4KGxGuE")) { try { extra.rows = await api.readSheet(file.id); } catch { /* the sheet reader says what is wrong with it */ } }
      if (how.show === "email") { const m = await api.readEmailFile(file.id); extra.email = { ...m, date: m.date ? new Date(m.date).toLocaleString() : "" }; }
      if (worker) extra.worker = worker;
      if (!alive) return;
      pack.current = { data: bytes ? toBuffer(bytes.dataB64) : new ArrayBuffer(0), extra };
      const nonce = Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");
      const csp = `default-src 'none'; script-src 'nonce-${nonce}'${how.frame === "pdf" ? " 'wasm-unsafe-eval'" : ""}; worker-src blob:; style-src 'unsafe-inline'; img-src blob: data:; font-src blob: data:; media-src blob: data:; form-action 'none'; base-uri 'none'`;
      setHtml(`<!doctype html><html class="${dark ? "dark" : ""}"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${csp}"><meta name="viewport" content="width=device-width,initial-scale=1"><style>${css}</style></head><body><div id="root"></div><script nonce="${nonce}">${js}</script></body></html>`);
    })().catch((e) => alive && say.current({ type: "error", message: errText(e) }));
    return () => { alive = false; };
  }, [file.id]);
  useEffect(() => {
    const on = (e: MessageEvent) => {
      const w = own.current?.contentWindow;
      if (!w || e.source !== w || !e.data?.viewer) return;
      if (e.data.type === "ready" && pack.current) { const p = pack.current; pack.current = null; w.postMessage({ type: "open", dark, ...p }, "*", [p.data]); return; }
      if (e.data.type === "part") { const name = e.data.name; part(name).then((data) => own.current?.contentWindow?.postMessage({ type: "part", name, data }, "*", data ? [data] : [])); return; }
      say.current(e.data);
    };
    window.addEventListener("message", on);
    return () => window.removeEventListener("message", on);
  }, [dark]);
  useEffect(() => { own.current?.contentWindow?.postMessage({ type: "dark", value: dark }, "*"); }, [dark]);
  return html ? <iframe ref={(n) => { own.current = n; if (typeof ref === "function") ref(n); else if (ref) ref.current = n; }} className="vw-frame" title={file.filename} sandbox="allow-scripts allow-modals" srcDoc={html} /> : null;
});

function Viewer({ req, onClose }: { req: Req; onClose: () => void }) {
  const app = useApp();
  const [at, setAt] = useState(req.at);
  const [dir, setDir] = useState(0);
  const [st, setSt] = useState<Status>({ state: "loading" });
  const [zoom, setZoom] = useState(1);
  const [tab, setTab] = useState(0);
  const [find, setFind] = useState<string | null>(null);
  const [found, setFound] = useState<{ n: number; of: number } | null>(null);
  const [pass, setPass] = useState("");
  const frame = useRef<HTMLIFrameElement>(null);
  const card = useRef<HTMLDivElement>(null);
  const findBox = useRef<HTMLInputElement>(null);
  const file = req.files[at];
  const how = viewable(file);
  const phone = window.matchMedia("(max-width: 700px)").matches;
  const dark = !!document.querySelector(".app.theme-dark");
  const tell = (m: any) => frame.current?.contentWindow?.postMessage(m, "*");
  const go = useCallback((d: number) => setAt((a) => { const n = a + d; if (n < 0 || n >= req.files.length) return a; setDir(d); return n; }), [req]);
  useEffect(() => { setSt(how ? { state: "loading" } : { state: "error", error: "Tamurt can't show this kind of file. You can open it in another app or save it." }); setZoom(1); setTab(0); setFind(null); setFound(null); setPass(""); }, [file.id]);
  const zoomTo = (z: number) => { const v = Math.min(4, Math.max(0.25, Math.round(z * 100) / 100)); setZoom(v); tell({ type: "zoom", value: v }); };
  const key = useCallback((k: string, ctrl: boolean) => {
    const l = k.toLowerCase();
    if (k === "Escape") { if (find !== null) { setFind(null); tell({ type: "find", text: "" }); } else onClose(); }
    else if (ctrl && l === "f") { setFind((f) => f ?? ""); setTimeout(() => findBox.current?.select()); }
    else if (ctrl && l === "p") tell({ type: "print" });
    else if (ctrl && (k === "+" || k === "=")) zoomTo(zoom * 1.2);
    else if (ctrl && k === "-") zoomTo(zoom / 1.2);
    else if (ctrl && k === "0") zoomTo(1);
    else if (!ctrl && k === "ArrowLeft") go(-1);
    else if (!ctrl && k === "ArrowRight") go(1);
    else return false;
    return true;
  }, [find, zoom, go, onClose]);
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      const typing = (e.target as HTMLElement).tagName === "INPUT";
      if (typing && e.key.startsWith("Arrow")) return;
      if (key(e.key, e.ctrlKey || e.metaKey)) { e.preventDefault(); e.stopPropagation(); }
      else if (!typing) e.stopPropagation(); // the mail list below keeps out of it
    };
    window.addEventListener("keydown", on, true);
    return () => window.removeEventListener("keydown", on, true);
  }, [key]);
  // Android's Back closes the viewer
  useEffect(() => {
    if (!phone) return;
    window.history.pushState({ viewer: true }, "");
    let popped = false;
    const pop = () => { popped = true; onClose(); };
    window.addEventListener("popstate", pop, { capture: true });
    return () => { window.removeEventListener("popstate", pop, { capture: true }); if (!popped) window.history.back(); };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const onMsg = (m: any) => {
    if (m.type === "loaded") setSt((s) => ({ ...s, state: "ready", info: m.info, tabs: m.tabs }));
    else if (m.type === "error") setSt({ state: "error", error: m.message });
    else if (m.type === "password") setSt({ state: "password", wrong: m.wrong });
    else if (m.type === "info") setSt((s) => ({ ...s, info: m.info }));
    else if (m.type === "page") setSt((s) => (s.page?.n === m.n && s.page?.of === m.of ? s : { ...s, page: { n: m.n, of: m.of } }));
    else if (m.type === "zoom") setZoom(m.value);
    else if (m.type === "found") setFound({ n: m.n, of: m.of });
    else if (m.type === "key") key(m.key, m.ctrl);
    else if (m.type === "link") app.openDialog("confirm", { title: "Open this link?", text: m.url, okLabel: "Open", onOk: () => api.openExternal(m.url).catch((e) => app.toast(errText(e), "error")) });
  };
  const outside = () => api.saveAttachment(file.id, true).then((p) => app.toast(`Opened ${p}`)).catch((e) => app.toast(errText(e), "error"));
  const save = () => api.saveAttachment(file.id, false).then((p) => app.toast(`Saved to ${p}`, "ok")).catch((e) => app.toast(errText(e), "error"));

  // the window opens out of the file that was clicked and goes back into it
  const pad = phone ? 0 : Math.max(18, Math.round(window.innerHeight * 0.035)), side = phone ? 0 : Math.max(24, Math.round(window.innerWidth * 0.05));
  const r = calm() ? null : req.rect;
  const W = window.innerWidth, H = window.innerHeight;
  const shut = r ? `inset(${Math.max(0, r.top - pad)}px ${Math.max(0, W - side - r.right)}px ${Math.max(0, H - pad - r.bottom)}px ${Math.max(0, r.left - side)}px round 9px)` : "";
  const round = phone ? "round 0px" : "round 14px";
  const pc = `${Math.round(zoom * 100)}%`;
  return (
    <motion.div className="vw" initial={{ opacity: 1 }} exit={{ opacity: 1, transition: { duration: 0.26 } }}>
      <motion.div className="vw-dim" onClick={onClose} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.22 }} />
      <motion.div ref={card} className="vw-card" role="dialog" aria-modal aria-label={file.filename} style={{ inset: `${pad}px ${side}px` }}
        initial={r ? { clipPath: shut, opacity: 0.6 } : { opacity: 0, scale: 0.97 }} animate={r ? { clipPath: `inset(0px 0px 0px 0px ${round})`, opacity: 1 } : { opacity: 1, scale: 1 }}
        exit={r ? { clipPath: shut, opacity: [1, 1, 0] } : { opacity: 0, scale: 0.98 }} transition={{ duration: 0.34, ease: EASE }}>
        <motion.header className="vw-bar" initial={{ y: -14, opacity: 0 }} animate={{ y: 0, opacity: 1 }} transition={{ delay: calm() ? 0 : 0.12, duration: 0.24, ease: EASE }}>
          {phone && <button className="m3-icon" title="Back" onClick={onClose}><ArrowLeft size={22} /></button>}
          <FileGlyph file={file} size={18} />
          <div className="vw-name"><b className="ellipsis">{file.filename}</b><span className="muted small ellipsis">{[fmtSize(file.size), st.info].filter(Boolean).join(" · ")}</span></div>
          <span className="grow" />
          {req.files.length > 1 && !phone && (
            <span className="vw-group"><button className="icon-btn" title="Previous file (Left arrow)" disabled={at === 0} onClick={() => go(-1)}><ArrowLeft size={16} /></button><span className="small muted">{at + 1} of {req.files.length}</span>
              <button className="icon-btn" title="Next file (Right arrow)" disabled={at === req.files.length - 1} onClick={() => go(1)}><ArrowRight size={16} /></button></span>
          )}
          {st.state === "ready" && how?.show !== "image" && <button className="icon-btn" title="Find (Ctrl+F)" onClick={() => key("f", true)}><Search size={17} /></button>}
          {st.state === "ready" && !phone && how?.frame !== "sheet" && <button className="icon-btn" title="Print (Ctrl+P)" onClick={() => tell({ type: "print" })}><Printer size={17} /></button>}
          <button className="icon-btn" title="Save to Downloads" onClick={save}><Download size={17} /></button>
          <button className="icon-btn" title="Open in another app" onClick={outside}><ExternalLink size={17} /></button>
          {!phone && <button className="icon-btn" title="Close (Esc)" onClick={onClose}><X size={18} /></button>}
        </motion.header>
        <AnimatePresence initial={false}>
          {find !== null && (
            <motion.div className="vw-find" initial={{ y: -12, opacity: 0 }} animate={{ y: 0, opacity: 1 }} exit={{ y: -12, opacity: 0 }} transition={SNAP}>
              <Search size={14} /><input ref={findBox} autoFocus value={find} placeholder="Find in this file" onChange={(e) => { setFind(e.target.value); tell({ type: "find", text: e.target.value }); if (!e.target.value) setFound(null); }}
                onKeyDown={(e) => { if (e.key === "Enter") tell({ type: "find", text: find, back: e.shiftKey }); }} />
              <span className="small muted vw-count">{found && find ? (found.of ? `${found.n} of ${found.of}` : "None") : ""}</span>
              <button className="icon-btn tiny" title="Previous" onClick={() => tell({ type: "find", text: find, back: true })}><ArrowUp size={14} /></button>
              <button className="icon-btn tiny" title="Next" onClick={() => tell({ type: "find", text: find })}><ArrowDown size={14} /></button>
              <button className="icon-btn tiny" title="Close" onClick={() => key("Escape", false)}><X size={14} /></button>
            </motion.div>
          )}
        </AnimatePresence>
        <div className="vw-stage">
          <AnimatePresence initial={false} custom={dir}>
            <motion.div key={file.id} className="vw-slide" custom={dir} variants={{ in: (d: number) => ({ x: d * 90, opacity: 0 }), on: { x: 0, opacity: 1 }, out: (d: number) => ({ x: d * -90, opacity: 0 }) }} initial="in" animate="on" exit="out" transition={{ duration: 0.26, ease: EASE }}>
              {how && st.state !== "error" && <motion.div className="vw-fill" initial={false} animate={{ opacity: st.state === "ready" ? 1 : 0 }} transition={{ duration: 0.2 }}><Frame ref={frame} file={file} dark={dark} onMsg={onMsg} /></motion.div>}
              {st.state === "loading" && <div className={"vw-wait " + (how?.frame || "")} aria-label="Opening"><i /><i /><i /><i /><i /></div>}
              {st.state === "password" && (
                <form className="vw-msg" onSubmit={(e) => { e.preventDefault(); tell({ type: "password", value: pass }); }}>
                  <FileGlyph file={file} size={38} /><b>This PDF is protected with a password</b>{st.wrong && <span className="danger-text">That password didn't open it. Try again.</span>}
                  <input type="password" autoFocus value={pass} onChange={(e) => setPass(e.target.value)} placeholder="PDF password" /><button className="btn primary" disabled={!pass}>Open</button>
                </form>
              )}
              {st.state === "error" && <div className="vw-msg"><FileGlyph file={file} size={38} /><b>{file.filename} can't be shown here</b><span className="muted">{st.error}</span><div className="row gap"><button className="btn primary" onClick={save}><Download size={15} /> Save</button>{!phone && <button className="btn" onClick={outside}><ExternalLink size={15} /> Open in another app</button>}</div></div>}
            </motion.div>
          </AnimatePresence>
          {st.state === "ready" && (
            <motion.div className="vw-pill" initial={{ y: 24, opacity: 0 }} animate={{ y: 0, opacity: 1 }} transition={{ ...SNAP, delay: calm() ? 0 : 0.08 }}>
              {st.page && st.page.of > 1 && <span className="vw-page">{st.page.n} / {st.page.of}</span>}
              <button className="icon-btn" title="Zoom out" onClick={() => zoomTo(zoom / 1.2)}><Minus size={15} /></button>
              <button className="vw-pc" title="Back to 100%" onClick={() => zoomTo(1)}>{pc}</button>
              <button className="icon-btn" title="Zoom in" onClick={() => zoomTo(zoom * 1.2)}><Plus size={15} /></button>
            </motion.div>
          )}
        </div>
        {st.tabs && (
          <div className="vw-tabs" role="tablist">
            {st.tabs.map((t, i) => <button key={i} role="tab" aria-selected={i === tab} className={i === tab ? "on" : ""} onClick={() => { setTab(i); setFound(null); tell({ type: "tab", value: i }); }}>{i === tab && <motion.span layoutId="vw-tab" className="vw-tab-ind" transition={SNAP} />}<span>{t}</span></button>)}
          </div>
        )}
        {phone && req.files.length > 1 && <div className="vw-foot"><button className="btn" disabled={at === 0} onClick={() => go(-1)}><ArrowLeft size={16} /> Previous</button><span className="muted small">{at + 1} of {req.files.length}</span><button className="btn" disabled={at === req.files.length - 1} onClick={() => go(1)}>Next <ArrowRight size={16} /></button></div>}
      </motion.div>
    </motion.div>
  );
}
