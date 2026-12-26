import DOMPurify from "dompurify";
import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import { tell, useApp } from "./store";

/** What a note is about: an email, an event, a task or a person. `id` is the same on every device. */
export interface NoteLink { kind: "mail" | "event" | "task" | "contact"; id: string; title: string; start?: number }
export interface Note {
  sid: string; title: string; html: string; text: string; tags: string[]; pinned: boolean; created: number;
  /** when its text was last changed, and the version the engine knows (src/notes.rs) */
  updated: number; rev: number;
  remind: number | null; deleted: number | null; links: NoteLink[];
}

// ---------------------------------------------------------------- all notes, loaded once for every place that shows them

let list: Note[] | null = null;
let version = -1;
const subs = new Set<() => void>();
const redraw = () => subs.forEach((f) => f());
/** Notes of older versions of Tamurt may lack a field. */
const whole = (n: Partial<Note>): Note => ({ sid: "", title: "", html: "", text: "", created: 0, updated: 0, rev: 0, pinned: false, ...n, tags: n.tags || [], links: n.links || [], remind: n.remind || null, deleted: n.deleted || null });

export async function reloadNotes() {
  try { list = (await api.notesList()).map(whole); redraw(); } catch { /* what is shown stays */ }
}
let hears = false;

export function useNotes(): Note[] {
  const app = useApp();
  const [, again] = useState(0);
  useEffect(() => {
    const f = () => again((n) => n + 1);
    subs.add(f);
    if (!hears) { hears = true; listen("tamurt-notes", reloadNotes).catch(() => {}); }
    return () => { subs.delete(f); };
  }, []);
  useEffect(() => { if (app.boot && version !== app.dataVersion) { version = app.dataVersion; reloadNotes(); } }, [app.boot, app.dataVersion]);
  return list || NONE;
}
const NONE: Note[] = [];
export const notesLoaded = () => list !== null;
export const noteNow = (sid: string) => list?.find((n) => n.sid === sid);

export const newSid = () => crypto.randomUUID().replace(/-/g, "").slice(0, 24);
export const blankNote = (more: Partial<Note> = {}): Note => whole({ sid: newSid(), created: Date.now(), ...more });

/** Saves are done one after the other: each one starts from what the one before it left. */
let line: Promise<unknown> = Promise.resolve();
/** Version to version, by this window's own saves: they are no change from outside. */
const own = new Map<string, number>();
export function followed(sid: string, rev: number): number {
  for (let i = 0; i < 9999; i++) { const n = own.get(`${sid} ${rev}`); if (n === undefined) break; rev = n; }
  return rev;
}

/** `make`: the note as it should be, asked for when its turn comes. `rev`: the version it was made from. */
export function saveNote(make: () => Note, rev: number): Promise<Note> {
  const run = async () => {
    const n = make(), base = followed(n.sid, rev);
    const clash = !!noteNow(n.sid) && noteNow(n.sid)!.rev !== base;
    const saved = whole(await api.noteSave(n, base) as Partial<Note>);
    own.set(`${n.sid} ${base}`, saved.rev);
    list = [saved, ...(list || []).filter((x) => x.sid !== saved.sid)].sort((a, b) => b.updated - a.updated);
    redraw();
    tell("notes");
    // the engine kept another device's version beside it: show that one too
    if (clash) reloadNotes();
    return saved;
  };
  const p = line.then(run, run);
  line = p.catch(() => {});
  return p;
}
/** Changes a tag, a pin, a reminder or a link; the text stays as it is. */
export function patchNote(sid: string, change: Partial<Note> | ((n: Note) => Partial<Note>)): Promise<Note | null> {
  const at = noteNow(sid);
  if (!at) return Promise.resolve(null);
  return saveNote(() => { const n = noteNow(sid) || at; return { ...n, ...(typeof change === "function" ? change(n) : change) }; }, at.rev);
}

export async function eraseNotes(sids: string[]) {
  await line;
  await api.notesErase(sids);
  list = (list || []).filter((n) => !sids.includes(n.sid));
  redraw();
  tell("notes");
}

export const linkedTo = (notes: Note[], kind: NoteLink["kind"], id: string) => (id ? notes.filter((n) => !n.deleted && n.links.some((l) => l.kind === kind && l.id === id)) : []);

/** Every word somewhere in the note. Accents and capitals don't matter. */
const plain = (s: string) => s.normalize("NFD").replace(/[\u0300-\u036f\u064b-\u0652]/g, "").toLowerCase();
export function searchNotes(notes: Note[], q: string, tagName: (k: string) => string = () => ""): Note[] {
  const words = plain(q).split(/\s+/).filter(Boolean);
  if (!words.length) return notes;
  return notes.filter((n) => { const t = plain([n.title, n.text, ...n.tags.map(tagName), ...n.links.map((l) => l.title)].join(" ")); return words.every((w) => t.includes(w)); });
}

export const noteName = (n: Note) => n.title.trim() || n.text.split("\n").map((l) => l.trim()).find(Boolean) || (n.html.includes("<img") ? "Picture" : "New note");
/** The text under the name in a list. */
export const noteGist = (n: Note) => { const l = n.text.split("\n").map((x) => x.trim()).filter(Boolean); return (n.title.trim() ? l : l.slice(1)).join(" ").slice(0, 200); };

// ---------------------------------------------------------------- the text

const purify = DOMPurify(window);
purify.addHook("afterSanitizeAttributes", (node) => {
  const el = node as HTMLElement;
  const own = (el.getAttribute("class") || "").split(/\s+/).filter((c) => c === "pw-check" || c === "pw-done");
  if (own.length) el.setAttribute("class", own.join(" ")); else el.removeAttribute("class");
  if (el.tagName === "IMG" && !/^[0-9a-f]{32}$/.test(el.getAttribute("data-pic") || "")) el.remove();
  if (el.tagName === "A" && !/^(https?|mailto|tel):/i.test(el.getAttribute("href") || "")) el.removeAttribute("href");
});

/** Only what a note can hold: no colours, sizes or scripts from where a text was copied. */
export function noteHtml(html: string): string {
  return html ? purify.sanitize(html.replace(/<(\/?)h[12]\b[^>]*>/gi, "<$1h3>").replace(/<(\/?)h[456]\b[^>]*>/gi, "<$1h3>"), {
    ALLOWED_TAGS: ["b", "strong", "i", "em", "u", "s", "a", "ul", "ol", "li", "h3", "div", "p", "br", "img", "blockquote", "code", "pre", "hr"],
    ALLOWED_ATTR: ["href", "class", "data-pic", "width", "alt", "dir"], ALLOW_DATA_ATTR: false, ALLOW_ARIA_ATTR: false,
  }) as unknown as string : "";
}

const BLOCK = /^(DIV|P|UL|OL|H3|BLOCKQUOTE|PRE|HR|IMG)$/;
/** An editor leaves lists inside lines and words outside of them: one block after the other instead. */
function tidyPage(c: HTMLElement) {
  for (let again = true; again;) {
    again = false;
    for (const d of Array.from(c.children)) {
      if (d.tagName === "DIV" && Array.from(d.children).some((x) => BLOCK.test(x.tagName))) { d.replaceWith(...Array.from(d.childNodes)); again = true; }
    }
  }
  let run: HTMLElement | null = null;
  for (const n of Array.from(c.childNodes)) {
    if (n.nodeType === 1 && BLOCK.test((n as HTMLElement).tagName)) { run = null; continue; }
    if (!run && n.nodeType === 3 && !n.textContent?.trim()) { n.remove(); continue; }
    if (!run) { run = document.createElement("div"); n.replaceWith(run); }
    run.append(n);
    if (n.nodeName === "BR") run = null;
  }
}

/** What is kept of an editor's page: pictures by their name, never their bytes. */
export function pageOf(el: HTMLElement): { html: string; text: string } {
  const c = el.cloneNode(true) as HTMLElement;
  c.querySelectorAll("img").forEach((i) => i.removeAttribute("src"));
  tidyPage(c);
  const html = noteHtml(c.innerHTML);
  return { html: /^(<div>)?(<br>)?(<\/div>)?$/.test(html) ? "" : html, text: textOf(html) };
}

/** The words of a note, a line for each paragraph and each point. */
export function textOf(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("br").forEach((b) => b.replaceWith("\n"));
  doc.querySelectorAll("div,p,li,h3,blockquote,pre,hr").forEach((b) => { b.prepend("\n"); b.append("\n"); });
  return (doc.body.textContent || "").replace(/[ \t\u00a0]+/g, " ").replace(/ *\n[\n ]*/g, "\n").trim();
}

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
/** Text from another place: a short first line is the title, addresses become links. */
export function fromText(t: string): Pick<Note, "title" | "html" | "text"> {
  const lines = t.trim().split(/\r?\n/), first = lines[0]?.trim() || "";
  const named = first.length > 0 && first.length <= 80 && !/^https?:\/\/\S+$/.test(first);
  const body = (named ? lines.slice(1) : lines).join("\n").trim();
  const line = (l: string) => (l.trim() ? esc(l).replace(/https?:\/\/[^\s<]+[^\s<.,;:)]/g, (u) => `<a href="${u.replace(/"/g, "%22")}">${u}</a>`) : "<br>");
  return { title: named ? first : "", html: body ? body.split("\n").map((l) => `<div>${line(l)}</div>`).join("") : "", text: body };
}
/** A note without lists or pictures can be written in a plain box. */
export const isPlain = (n: Note) => !/<(ul|ol|img|h3|a|b|i|u|s|strong|em|blockquote|pre|code|hr)\b/i.test(n.html);
export const asText = (n: Note) => [n.title.trim(), n.text].filter(Boolean).join("\n");

/** The points of the checklists: what it says and whether it is done. */
export function points(html: string): { text: string; done: boolean }[] {
  if (!html.includes("pw-check")) return [];
  const doc = new DOMParser().parseFromString(html, "text/html");
  return Array.from(doc.querySelectorAll("ul.pw-check > li")).map((l) => {
    const own = l.cloneNode(true) as HTMLElement;
    own.querySelectorAll("ul,ol").forEach((u) => u.remove());
    return { text: (own.textContent || "").trim(), done: l.classList.contains("pw-done") };
  }).filter((p) => p.text);
}
/** The words that stand outside the checklists. */
export function proseOf(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("ul.pw-check").forEach((u) => u.remove());
  return textOf(doc.body.innerHTML);
}
export const firstPic = (html: string) => html.match(/data-pic="([0-9a-f]{32})"/)?.[1] || "";

/** As Markdown, which every notes program reads. Pictures are left out by name. */
export function toMarkdown(n: Note): string {
  const doc = new DOMParser().parseFromString(n.html, "text/html");
  const walk = (x: Node): string => {
    if (x.nodeType === 3) return (x.textContent || "").replace(/\s+/g, " ");
    const el = x as HTMLElement, inner = () => Array.from(el.childNodes).map(walk).join("");
    switch (el.tagName) {
      case "BR": return "\n";
      case "B": case "STRONG": return inner().trim() ? `**${inner()}**` : "";
      case "I": case "EM": return inner().trim() ? `*${inner()}*` : "";
      case "S": return `~~${inner()}~~`;
      case "A": return el.getAttribute("href") ? `[${inner()}](${el.getAttribute("href")})` : inner();
      case "H3": return `\n## ${inner().trim()}\n\n`;
      case "HR": return "\n---\n\n";
      case "IMG": return "[picture]";
      case "BLOCKQUOTE": return inner().trim().split("\n").map((l) => `> ${l}`).join("\n") + "\n\n";
      case "UL": case "OL": return "\n" + Array.from(el.children).filter((c) => c.tagName === "LI").map((li, i) => {
        const mark = el.classList.contains("pw-check") ? (li.classList.contains("pw-done") ? "- [x] " : "- [ ] ") : el.tagName === "OL" ? `${i + 1}. ` : "- ";
        return mark + Array.from(li.childNodes).map(walk).join("").trim().replace(/\n+/g, "\n  ");
      }).join("\n") + "\n\n";
      case "DIV": case "P": return inner().replace(/\n+$/, "") + "\n";
      default: return inner();
    }
  };
  const body = Array.from(doc.body.childNodes).map(walk).join("").replace(/\n{3,}/g, "\n\n").trim();
  return `${n.title.trim() ? `# ${n.title.trim()}\n\n` : ""}${body}\n`;
}

// ---------------------------------------------------------------- pictures

const pics = new Map<string, Promise<string | null>>();
export function picture(hash: string): Promise<string | null> {
  let p = pics.get(hash);
  if (!p) {
    p = api.notePic(hash).catch(() => null);
    pics.set(hash, p);
    // not here yet: ask again the next time
    p.then((s) => { if (!s) pics.delete(hash); });
  }
  return p;
}
/** Shows the pictures of a page; one that is still on its way says so. */
export function fillPictures(el: HTMLElement) {
  el.querySelectorAll<HTMLImageElement>("img[data-pic]:not([src])").forEach((i) => {
    if (!i.alt) i.alt = "Picture";
    picture(i.dataset.pic!).then((s) => { if (s) i.src = s; });
  });
}

/** No larger than it can be seen in a note, so that notes stay quick to sync. */
export async function keepPicture(f: Blob): Promise<string> {
  const url = URL.createObjectURL(f);
  try {
    const img = new Image();
    img.src = url;
    try { await img.decode(); } catch { throw new Error("This is not a picture that Tamurt can read."); }
    const k = Math.min(1, 1600 / Math.max(img.naturalWidth || 1600, img.naturalHeight || 1));
    let blob: Blob = f;
    if (k < 1 || f.size > 600_000 || !/^image\/(png|jpeg|gif|webp)$/.test(f.type)) {
      const c = document.createElement("canvas");
      c.width = Math.max(1, Math.round((img.naturalWidth || 1600) * k)); c.height = Math.max(1, Math.round((img.naturalHeight || 900) * k));
      const x = c.getContext("2d")!;
      const as = async (type: string) => new Promise<Blob | null>((r) => c.toBlob(r, type, 0.86));
      x.drawImage(img, 0, 0, c.width, c.height);
      const png = f.type === "image/jpeg" ? null : await as("image/png");
      if (png && png.size < 900_000) blob = png;
      else {
        // a photo; what was see-through becomes white
        x.globalCompositeOperation = "destination-over"; x.fillStyle = "#fff"; x.fillRect(0, 0, c.width, c.height);
        const jpg = await as("image/jpeg");
        if (jpg && (jpg.size < f.size || !/^image\/(png|jpeg|gif|webp)$/.test(f.type))) blob = jpg;
      }
    }
    const b64 = await new Promise<string>((r, no) => { const d = new FileReader(); d.onload = () => r(String(d.result).split(",")[1] || ""); d.onerror = () => no(new Error("The picture could not be read.")); d.readAsDataURL(blob); });
    return await api.notePicAdd(b64);
  } finally { URL.revokeObjectURL(url); }
}
