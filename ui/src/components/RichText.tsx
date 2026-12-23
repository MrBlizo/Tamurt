import { useEffect, useRef, useState } from "react";
import type React from "react";
import { createPortal } from "react-dom";
import { Bold, Image as ImageIcon, Italic, Link, List, Palette, PilcrowLeft, PilcrowRight, RemoveFormatting, Trash2, Underline } from "lucide-react";
import { cleanHtml } from "../cleanHtml";
import { turnSelection, turnWhileWriting } from "../direction";
import { fileToB64 } from "../util";

export const exec = (cmd: string, val?: string) => document.execCommand(cmd, false, val);

/** Dialogs opened from inside another window of the app are drawn above it. */
export function OnTop({ children }: { children: React.ReactNode }) {
  return createPortal(children, document.querySelector(".app") || document.body);
}

/** A picture for a signature: no wider than it can be shown, so every email stays small. */
export async function smallPicture(f: File, widest = 900): Promise<{ src: string; width: number }> {
  const src = `data:${f.type};base64,${await fileToB64(f)}`;
  const img = new Image();
  img.src = src;
  try { await img.decode(); } catch { throw new Error(`${f.name} is not a picture that Tamurt can read.`); }
  // drawings (SVG) don't show in most mail programs: they are sent as an ordinary picture
  if (img.naturalWidth <= widest && f.size < 150_000 && /^image\/(png|jpe?g|gif)$/.test(f.type)) return { src, width: img.naturalWidth };
  const k = Math.min(1, widest / (img.naturalWidth || widest));
  const c = document.createElement("canvas");
  c.width = Math.max(1, Math.round((img.naturalWidth || widest) * k)); c.height = Math.max(1, Math.round((img.naturalHeight || widest) * k));
  c.getContext("2d")!.drawImage(img, 0, 0, c.width, c.height);
  const out = f.type === "image/jpeg" ? c.toDataURL("image/jpeg", 0.88) : c.toDataURL("image/png");
  return { src: out.length < src.length || !/png|jpe?g|gif/.test(f.type) ? out : src, width: c.width };
}

export function pickPicture(then: (f: File) => void) {
  const i = document.createElement("input");
  i.type = "file"; i.accept = "image/*";
  i.onchange = () => { const f = i.files?.[0]; if (f) then(f); };
  i.click();
}

/** Click a picture in an editor: a small bar sets its size or takes it out. */
export function PictureBar({ editor, onChange }: { editor: React.RefObject<HTMLElement>; onChange: () => void }) {
  const [img, setImg] = useState<HTMLImageElement | null>(null);
  const [, again] = useState(0);
  useEffect(() => {
    const down = (e: MouseEvent) => {
      const t = e.target as HTMLElement;
      if (t.closest?.(".picture-bar")) return;
      setImg(t instanceof HTMLImageElement && !!editor.current?.contains(t) && !t.closest("blockquote[type=cite]") ? t : null);
    };
    const gone = () => setImg(null);
    document.addEventListener("mousedown", down);
    document.addEventListener("keydown", gone);
    document.addEventListener("scroll", gone, true);
    return () => { document.removeEventListener("mousedown", down); document.removeEventListener("keydown", gone); document.removeEventListener("scroll", gone, true); };
  }, [editor]);
  if (!img || !img.isConnected) return null;
  const r = img.getBoundingClientRect();
  const size = (w: number) => { img.removeAttribute("height"); img.style.height = ""; img.style.width = ""; if (w) img.setAttribute("width", String(w)); else img.removeAttribute("width"); onChange(); again((n) => n + 1); };
  const now = Number(img.getAttribute("width")) || 0;
  return (
    <OnTop>
      <div className="picture-bar" style={{ left: Math.max(8, Math.min(r.left, window.innerWidth - 330)), top: Math.max(8, r.top - 40) }}>
        {([["Small", 120], ["Medium", 240], ["Large", 480], ["Original", 0]] as const).map(([l, w]) => (
          <button key={l} className={"btn small" + (now === w ? " on" : "")} disabled={w > 0 && w > img.naturalWidth} onClick={() => size(w)}>{l}</button>
        ))}
        <button className="icon-btn" title="Remove picture" onClick={() => { img.remove(); setImg(null); onChange(); }}><Trash2 size={15} /></button>
      </div>
    </OnTop>
  );
}

/** A small editor with formatting, for signatures and snippets. */
export function RichText({ value, onChange, label, pictures = true, tall }: { value: string; onChange: (html: string) => void; label: string; pictures?: boolean; tall?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const last = useRef<string | null>(null);
  const [problem, setProblem] = useState("");
  useEffect(() => {
    // only when it was changed from outside: the cursor must not jump while writing
    if (ref.current && value !== last.current) { ref.current.innerHTML = cleanHtml(value, { remote: true }); last.current = value; }
  }, [value]);
  const changed = () => {
    const el = ref.current;
    if (!el) return;
    const empty = !el.textContent?.trim() && !el.querySelector("img,hr,table");
    last.current = empty ? "" : el.innerHTML;
    onChange(last.current);
  };
  const b = (icon: React.ReactNode, title: string, run: () => void) => (
    <button type="button" className="fmt-btn" title={title} aria-label={title} onMouseDown={(e) => { e.preventDefault(); if (!ref.current?.contains(document.activeElement)) ref.current?.focus(); run(); changed(); }}>{icon}</button>
  );
  return (
    <div className={"rich-text" + (tall ? " tall" : "")}>
      <div className="format-bar">
        {b(<Bold size={15} />, "Bold", () => exec("bold"))}
        {b(<Italic size={15} />, "Italic", () => exec("italic"))}
        {b(<Underline size={15} />, "Underline", () => exec("underline"))}
        <label className="fmt-btn color-pick" title="Text color"><Palette size={15} /><input type="color" aria-label="Text color" onChange={(e) => { ref.current?.focus(); exec("foreColor", e.target.value); changed(); }} /></label>
        <span className="fmt-sep" />
        {b(<List size={15} />, "Bulleted list", () => exec("insertUnorderedList"))}
        {b(<PilcrowRight size={15} />, "Left to right", () => turnSelection(ref.current!, "ltr"))}
        {b(<PilcrowLeft size={15} />, "Right to left", () => turnSelection(ref.current!, "rtl"))}
        <span className="fmt-sep" />
        {b(<Link size={15} />, "Insert link", () => { const u = prompt("Link address", "https://"); if (u && u !== "https://") exec("createLink", /^[a-z][a-z0-9+.-]*:/i.test(u) ? u : `https://${u}`); })}
        {pictures && b(<ImageIcon size={15} />, "Insert picture", () => {
          const s = window.getSelection(), at = s?.rangeCount && ref.current?.contains(s.anchorNode) ? s.getRangeAt(0).cloneRange() : null;
          pickPicture(async (f) => {
            try {
              setProblem("");
              const p = await smallPicture(f);
              ref.current?.focus();
              if (at) { s!.removeAllRanges(); s!.addRange(at); }
              exec("insertHTML", `<img src="${p.src}" width="${Math.min(p.width, 240)}" alt="">`);
              changed();
            } catch (e) { setProblem((e as Error).message); }
          });
        })}
        {b(<RemoveFormatting size={15} />, "Remove formatting", () => exec("removeFormat"))}
      </div>
      <div ref={ref} className="rich-area" role="textbox" aria-multiline="true" aria-label={label} contentEditable suppressContentEditableWarning
        onFocus={() => exec("defaultParagraphSeparator", "div")} onInput={() => { if (ref.current) turnWhileWriting(ref.current); changed(); }} onBlur={changed}
        onKeyDown={(e) => { if (e.key !== "Escape") e.stopPropagation(); }} />
      {problem && <div className="field-hint bad" role="alert">{problem}</div>}
      <PictureBar editor={ref} onChange={changed} />
    </div>
  );
}
