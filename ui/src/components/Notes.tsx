import React, { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  AlarmClock, ArrowLeft, Bold, CalendarDays, Heading, Image as ImageIcon, Link as LinkIcon, List, ListChecks, ListFilter, ListTodo, Mail, Menu as MenuIcon, MoreHorizontal, MoreVertical, Pin, Plus, Search, StickyNote, UserRound, X,
} from "lucide-react";
import { api, errText, MsgHeader, Rec } from "../api";
import { useApp } from "../store";
import { blankCompose, useMailActions } from "../mailActions";
import { EventData, fmtDate, fmtTime, HM, isAndroid, startOfDay, usePhone, useWide } from "../util";
import { LEVEL, useBack } from "../back";
import { origin, SPRING } from "../motion";
import {
  blankNote, eraseNotes, fillPictures, firstPic, followed, fromText, keepPicture, linkedTo, Note, noteGist, noteHtml, NoteLink, noteName, noteNow, notesLoaded, pageOf, patchNote, picture, points, proseOf, saveNote, searchNotes, textOf, toMarkdown, useNotes,
} from "../notes";
import { Dialog } from "./Dialog";
import { MenuItem, menuAt, showMenu } from "./Menu";
import { exec, pickPicture, PictureBar } from "./RichText";
import { EnvelopeArt, Chip, EmptyState, Fab, Sheet, useScrollingDown } from "./Phone";
import { timeChoices, whenText } from "./Productivity";
import { taskHome } from "./Calendar";

type App = ReturnType<typeof useApp>;
interface TaskData { title: string; due: number | null; completed: boolean; uid?: string }

/** Shows a note in the Notes space, from anywhere. */
export const openNote = (app: App, sid: string) => app.openTab({ id: "notes", kind: "notes", title: "Notes", params: { sid, n: Date.now() } });
export const newNoteTab = (app: App, note?: Note) => app.openTab({ id: "notes", kind: "notes", title: "Notes", params: { fresh: note || blankNote(), n: Date.now() } });

// ---------------------------------------------------------------- what can be done with a note

/** "Friday, 09:00", and the date when it is further away. */
export function remindText(t: number) {
  const d = new Date(t), days = Math.round((startOfDay(t).getTime() - startOfDay(Date.now()).getTime()) / 86_400_000);
  const day = days === 0 ? "Today" : days === 1 ? "Tomorrow" : days === -1 ? "Yesterday" : days > 1 && days < 7 ? d.toLocaleDateString(undefined, { weekday: "long" }) : d.toLocaleDateString(undefined, { day: "numeric", month: "short" });
  return `${day}, ${fmtTime(t)}`;
}

/** The note as a page of its own, for an email, the printer or a PDF. */
async function outHtml(n: Note): Promise<string> {
  const el = document.createElement("div");
  el.innerHTML = noteHtml(n.html);
  for (const i of Array.from(el.querySelectorAll<HTMLImageElement>("img[data-pic]"))) {
    const s = await picture(i.dataset.pic!);
    if (s) { i.src = s; i.removeAttribute("data-pic"); i.style.maxWidth = "100%"; } else i.remove();
  }
  el.querySelectorAll<HTMLElement>("ul.pw-check").forEach((u) => {
    u.removeAttribute("class"); u.style.listStyle = "none"; u.style.paddingLeft = "0";
    Array.from(u.children).forEach((li) => { li.prepend(li.classList.contains("pw-done") ? "\u2611 " : "\u2610 "); li.removeAttribute("class"); });
  });
  return el.innerHTML;
}

const eventKey = (e: Rec<EventData>) => (e.data as any).uid || (e.data as any).remoteId || "";
const taskKey = (t: Rec<TaskData>) => t.data.uid || "";
/** An event or task that was only ever here may have no lasting name yet. */
async function lasting(r: Rec<any>): Promise<string> {
  const id = r.data.uid || r.data.remoteId;
  if (id) return id;
  r.data.uid = crypto.randomUUID();
  await api.saveRecord(r);
  return r.data.uid;
}

export function useNoteActions() {
  const app = useApp();
  const actions = useMailActions();
  const safe = async (f: () => Promise<unknown>) => { try { await f(); } catch (e) { app.toast(errText(e), "error"); } };
  const tagName = (k: string) => app.tags.find((t) => t.key === k)?.name || "";
  const remove = (n: Note) => safe(async () => {
    await patchNote(n.sid, { deleted: Date.now(), pinned: false });
    app.toast("Note deleted", "info", { label: "Undo", run: () => { patchNote(n.sid, { deleted: null, pinned: n.pinned }); } });
  });
  const remindMenu = (n: Note): MenuItem[] => {
    const set = (t: number | null) => safe(async () => { await patchNote(n.sid, { remind: t }); app.toast(t ? `Tamurt will remind you ${whenText(t)}` : "No reminder any more", "ok"); });
    return [
      ...(n.remind ? [{ label: "No reminder", onClick: () => set(null) }, { separator: true }] : []),
      ...timeChoices().map((c) => ({ label: c.label, checked: n.remind ? n.remind === c.at : undefined, shortcut: new Date(c.at).toLocaleString(undefined, { weekday: "short", ...HM() }), onClick: () => set(c.at) })),
      { separator: true },
      { label: "Pick a date and time...", onClick: () => app.openDialog("pickTime", { title: "Remind me of this note", okLabel: "Remind me", onPick: set }) },
    ];
  };
  const tagMenu = (n: Note): MenuItem[] => [
    ...app.tags.map((t) => ({ label: t.name, color: t.color, checked: n.tags.includes(t.key), onClick: () => { safe(() => patchNote(n.sid, (x) => ({ tags: x.tags.includes(t.key) ? x.tags.filter((k) => k !== t.key) : [...x.tags, t.key] }))); } })),
    { separator: true }, { label: "New tag...", onClick: () => app.openDialog("tagEdit") },
  ];
  const makeTasks = (n: Note, titles: string[]) => safe(async () => {
    const cals = await api.records("calendar");
    const links: NoteLink[] = [];
    for (const title of titles) {
      const uid = crypto.randomUUID();
      await api.saveRecord({ id: 0, kind: "task", parentId: taskHome(cals), data: { title, due: null, priority: 5, percent: 0, completed: false, description: "", uid } });
      links.push({ kind: "task", id: uid, title });
    }
    await patchNote(n.sid, (x) => ({ links: [...x.links, ...links] }));
    app.invalidate();
    app.toast(titles.length === 1 ? `Task added: ${titles[0]}` : `${titles.length} tasks added`, "ok", { label: "Show", run: () => app.openTab({ id: "tasks", kind: "tasks", title: "Tasks" }) });
  });
  const page = async (n: Note) => `<!doctype html><html><head><meta charset="utf-8"><title>${(noteName(n)).replace(/[&<>]/g, "")}</title><style>body{font:15px/1.55 "Segoe UI",Roboto,sans-serif;color:#1d2330;margin:32px;unicode-bidi:plaintext}h1{font-size:26px;margin:0 0 4px}h3{font-size:18px;margin:20px 0 6px}small{color:#566072}img{max-width:100%}@media print{body{margin:0}}</style></head><body dir="auto"><h1></h1><small>${fmtDate(n.updated, "full")}</small>${await outHtml(n)}</body></html>`.replace("<h1></h1>", () => (n.title.trim() ? `<h1>${n.title.trim().replace(/&/g, "&amp;").replace(/</g, "&lt;")}</h1>` : ""));
  const fileName = (n: Note) => noteName(n).replace(/[\\/:*?"<>|]/g, "_").slice(0, 80);
  const print = (n: Note) => safe(async () => {
    const html = await page(n);
    if (isAndroid) { await api.savePdf(fileName(n), html); return; }
    const w = document.createElement("iframe");
    w.setAttribute("sandbox", "allow-same-origin allow-modals");
    w.style.cssText = "position:fixed;right:0;bottom:0;width:0;height:0;border:0";
    w.srcdoc = html;
    w.onload = () => { w.contentWindow?.focus(); w.contentWindow?.print(); setTimeout(() => w.remove(), 60_000); };
    document.body.appendChild(w);
  });
  const openLink = (l: NoteLink) => safe(async () => {
    const gone = (what: string) => app.toast(`That ${what} isn't here any more.`, "error");
    if (l.kind === "contact") { actions.person(l.id, l.title); return; }
    if (l.kind === "mail") { const [, id] = await api.noteMail(l.id); if (id) actions.openInTab({ id, subject: l.title } as MsgHeader); else gone("email"); return; }
    const r = (await api.records(l.kind)).find((x) => (l.kind === "event" ? eventKey(x) : taskKey(x)) === l.id || x.data.uid === l.id);
    if (!r) gone(l.kind); else app.openDialog(l.kind === "event" ? "eventView" : "task", { [l.kind]: r });
  });
  const more = (n: Note): MenuItem[] => {
    const open = points(n.html).filter((p) => !p.done).map((p) => p.text);
    if (n.deleted) return [
      { label: "Put back", onClick: () => safe(() => patchNote(n.sid, { deleted: null })) },
      { label: "Delete forever", onClick: () => app.openDialog("confirm", { title: "Delete this note forever?", text: "It goes from all your devices, and can't be brought back.", okLabel: "Delete", danger: true, onOk: () => safe(() => eraseNotes([n.sid])) }) },
    ];
    return [
      { label: n.pinned ? "Unpin" : "Pin to the top", onClick: () => safe(() => patchNote(n.sid, { pinned: !n.pinned })) },
      { label: "Remind me", submenu: () => remindMenu(n) },
      { label: "Tags", submenu: () => tagMenu(n) },
      { label: "Link to an email, event, task or person...", onClick: () => app.openDialog("noteLink", { sid: n.sid }) },
      { separator: true },
      { label: "Send as an email", onClick: () => safe(async () => { const c = blankCompose(app); app.openCompose({ ...c, isHtml: true, subject: n.title.trim(), bodyHtml: `${await outHtml(n)}${c.bodyHtml || ""}` }, true); }) },
      ...(open.length ? [{ label: open.length === 1 ? "Make a task of the open point" : `Make tasks of the ${open.length} open points`, onClick: () => makeTasks(n, open) }] : []),
      { separator: true },
      ...(isAndroid ? [] : [{ label: "Print...", onClick: () => { print(n); } }]),
      { label: "Save as PDF", onClick: () => safe(async () => { const p = await api.savePdf(fileName(n), await page(n)); if (p) app.toast(`Saved to ${p}`, "ok"); }) },
      { label: "Save as a text file", onClick: () => safe(async () => { const p = await api.writeTextFile(`${fileName(n)}.md`, toMarkdown(n)); if (p) app.toast(`Saved to ${p}`, "ok"); }) },
      { separator: true },
      { label: "Delete", shortcut: "Del", onClick: () => remove(n) },
    ];
  };
  return { safe, tagName, remove, remindMenu, tagMenu, makeTasks, more, openLink, print };
}

const LINK_ICON = { mail: Mail, event: CalendarDays, task: ListTodo, contact: UserRound };
const linkText = (l: NoteLink) => (l.kind === "event" && l.start ? `${l.title}, ${remindText(l.start)}` : l.title) || { mail: "(no subject)", event: "Event", task: "Task", contact: l.id }[l.kind];

// ---------------------------------------------------------------- one note, being written

/** One note. Everything typed is saved by itself, a moment later and when leaving. */
export function NoteEditor({ first, isNew, phone, onBack, onGone }: { first: Note; isNew?: boolean; phone?: boolean; onBack?: () => void; onGone?: () => void }) {
  const app = useApp();
  const act = useNoteActions();
  const notes = useNotes();
  const sid = first.sid;
  const now = notes.find((n) => n.sid === sid) || first;
  const locked = !!now.deleted;
  const [title, setTitle] = useState(first.title);
  const [state, setState] = useState<"" | "saving" | "saved" | "bad">("");
  const page = useRef<HTMLDivElement>(null);
  const head = useRef<HTMLTextAreaElement>(null);
  const st = useRef({ title: first.title, html: first.html, rev: first.rev, dirty: false, timer: 0 as any, made: !isNew });
  const [empty, setEmpty] = useState(!first.html);

  const show = (html: string) => {
    const el = page.current!;
    el.innerHTML = noteHtml(html);
    fillPictures(el);
    setEmpty(!html);
  };
  useEffect(() => {
    show(first.html);
    exec("defaultParagraphSeparator", "div");
    if (isNew && !first.title) head.current?.focus();
    return () => { leave.current(); };
  }, []);

  const save = async () => {
    const s = st.current;
    clearTimeout(s.timer);
    if (!s.dirty || !page.current) return;
    s.dirty = false;
    const { html, text } = pageOf(page.current);
    const t = s.title;
    // an empty new note is no note
    if (!s.made && !html && !t.trim() && !first.links.length) return;
    s.html = html;
    setState("saving");
    try {
      const saved = await saveNote(() => ({ ...(noteNow(sid) || first), title: t, html, text }), s.rev);
      s.made = true;
      s.rev = saved.rev;
      if (!s.dirty) setState("saved");
    } catch (e) { s.dirty = true; setState("bad"); app.toast(`The note could not be saved: ${errText(e)}`, "error"); s.timer = setTimeout(save, 5000); }
  };
  const leave = useRef(() => {});
  leave.current = () => {
    save();
    const s = st.current, n = noteNow(sid);
    // everything was taken out of it: nothing is worth keeping
    if (s.made && n && !n.deleted && !s.title.trim() && !s.html && !n.links.length) eraseNotes([sid]).catch(() => {});
  };
  const changed = () => {
    const s = st.current;
    s.dirty = true;
    if (page.current) setEmpty(!page.current.textContent?.trim() && !page.current.querySelector("img,li,hr"));
    clearTimeout(s.timer);
    s.timer = setTimeout(save, 700);
  };
  useEffect(() => {
    const f = () => { if (document.visibilityState === "hidden") save(); };
    document.addEventListener("visibilitychange", f);
    window.addEventListener("pagehide", save);
    return () => { document.removeEventListener("visibilitychange", f); window.removeEventListener("pagehide", save); };
  }, []);
  // another device or window changed it: shown at once, unless something is being written here
  useEffect(() => {
    const s = st.current;
    if (!page.current || s.dirty || now.rev === 0 || followed(sid, s.rev) === now.rev && now.html === s.html && now.title === s.title) { fillPictures(page.current!); return; }
    s.rev = now.rev; s.made = true;
    if (now.title !== s.title) { s.title = now.title; setTitle(now.title); }
    if (now.html !== s.html) { s.html = now.html; show(now.html); }
  }, [now]);
  // it was erased on another device
  const was = useRef(false);
  useEffect(() => { const here = notes.some((n) => n.sid === sid); if (was.current && !here) onGone?.(); was.current = here; }, [notes]);
  useEffect(() => { const h = head.current; if (h) { h.style.height = "0"; h.style.height = `${h.scrollHeight}px`; } }, [title]);
  // a reminder that has rung is done once the note is read
  useEffect(() => { if (now.remind && now.remind <= Date.now()) patchNote(sid, { remind: null }).catch(() => {}); }, []);

  // ---- formatting
  const near = (sel: string): HTMLElement | null => {
    const n = window.getSelection()?.anchorNode, el = (n?.nodeType === 1 ? n : n?.parentElement) as HTMLElement | null;
    const hit = el?.closest<HTMLElement>(sel) || null;
    return hit && page.current?.contains(hit) && hit !== page.current ? hit : null;
  };
  const checklist = () => {
    const l = near("ul,ol");
    if (l?.classList.contains("pw-check")) { exec("insertUnorderedList"); return; }
    if (l?.tagName !== "UL") exec("insertUnorderedList");
    near("ul")?.classList.add("pw-check");
  };
  const bullets = () => { const l = near("ul"); if (l?.classList.contains("pw-check")) l.classList.remove("pw-check"); else exec("insertUnorderedList"); };
  const heading = () => exec("formatBlock", near("h3") ? "div" : "h3");
  const kept = useRef<Range | null>(null);
  const keep = () => { const s = window.getSelection(); kept.current = s?.rangeCount && page.current?.contains(s.anchorNode) ? s.getRangeAt(0).cloneRange() : null; };
  const back = () => {
    page.current?.focus();
    const s = window.getSelection();
    if (!s) return;
    s.removeAllRanges();
    if (kept.current) s.addRange(kept.current);
    else { const r = document.createRange(); r.selectNodeContents(page.current!); r.collapse(false); s.addRange(r); }
  };
  const link = () => {
    keep();
    app.openDialog("prompt", { title: "Link", label: "Web address", initial: near("a")?.getAttribute("href") || "https://", okLabel: "Add", onOk: (u: string) => {
      const url = /^[a-z][a-z0-9+.-]*:/i.test(u) ? u : `https://${u}`;
      if (!/^(https?|mailto|tel):./i.test(url)) return;
      back();
      if (window.getSelection()?.isCollapsed) exec("insertHTML", `<a href="${url.replace(/"/g, "%22")}">${url.replace(/&/g, "&amp;").replace(/</g, "&lt;")}</a>&nbsp;`); else exec("createLink", url);
      changed();
    } });
  };
  const addPictures = async (files: Blob[]) => {
    for (const f of files) {
      try {
        const h = await keepPicture(f), src = await picture(h);
        back();
        exec("insertHTML", `<img data-pic="${h}" alt="Picture" src="${src || ""}"><div><br></div>`);
        keep();
        changed();
      } catch (e) { app.toast(errText(e), "error"); }
    }
  };
  const tools: [string, React.ReactNode, () => void, boolean?][] = [
    ["Heading", <Heading size={18} />, heading], ["Bold", <Bold size={18} />, () => exec("bold")], ["List", <List size={18} />, bullets], ["Checklist", <ListChecks size={18} />, checklist],
    ["Link", <LinkIcon size={18} />, link, true], ["Picture", <ImageIcon size={18} />, () => { keep(); pickPicture((f) => addPictures([f])); }, true],
  ];
  const shown = phone ? [3, 1, 0, 2, 5].map((i) => tools[i]) : tools;
  const bar = shown.map(([label, icon, run, own]) => (
    <button key={label} className={phone ? "m3-icon" : "act"} title={label} aria-label={label} disabled={locked} onMouseDown={(e) => e.preventDefault()}
      onClick={() => { if (!own) { if (!page.current?.contains(document.activeElement)) back(); run(); changed(); } else run(); }}>{icon}</button>
  ));
  const addLink = <button className={phone ? "m3-icon" : "act"} title="Link to an email, event, task or person" aria-label="Link to an email, event, task or person" disabled={locked} onMouseDown={(e) => e.preventDefault()} onClick={async () => { await ensure(); app.openDialog("noteLink", { sid }); }}><Plus size={phone ? 21 : 18} /></button>;
  /** A tag, reminder or link needs the note to exist. */
  const ensure = async () => {
    await save();
    if (!noteNow(sid)) { const saved = await saveNote(() => ({ ...first, title: st.current.title }), 0); st.current.made = true; st.current.rev = saved.rev; }
  };
  const menu = (make: (n: Note) => MenuItem[]) => async (e: React.MouseEvent<HTMLElement>) => { const at = e.currentTarget; await ensure(); const n = noteNow(sid); if (n) menuAt(at, make(n)); };

  const onKey = (e: React.KeyboardEvent) => {
    if (e.key !== "Escape") e.stopPropagation();
    if (e.nativeEvent.isComposing) return;
    const ctrl = e.ctrlKey || e.metaKey;
    if (ctrl && e.key === "Enter") { const li = near("ul.pw-check > li"); if (li) { e.preventDefault(); li.classList.toggle("pw-done"); changed(); } return; }
    if (e.key === "Enter" && !e.shiftKey) setTimeout(() => { const li = near("li.pw-done"); if (li && !li.textContent) { li.classList.remove("pw-done"); changed(); } });
    if (e.key === "Tab" && near("li")) { e.preventDefault(); exec(e.shiftKey ? "outdent" : "indent"); page.current?.querySelectorAll(".pw-check ul").forEach((u) => u.classList.add("pw-check")); changed(); return; }
    // "[] ", "- " and "# " at the start of a line, as many people write
    if (e.key === " " && !near("li,h3,pre")) {
      const s = window.getSelection(), n = s?.anchorNode;
      if (!s?.isCollapsed || n?.nodeType !== 3) return;
      const before = (n.textContent || "").slice(0, s.anchorOffset), prev = n.previousSibling;
      const what = prev && prev.nodeName !== "BR" ? null : { "[]": checklist, "[ ]": checklist, "-": bullets, "*": bullets, "#": heading }[before];
      if (!what) return;
      e.preventDefault();
      const r = document.createRange();
      r.setStart(n, 0); r.setEnd(n, before.length);
      s.removeAllRanges(); s.addRange(r);
      exec("delete"); what(); changed();
    }
  };
  const onClick = (e: React.MouseEvent) => {
    const t = e.target as HTMLElement;
    const a = t.closest("a");
    if (a?.getAttribute("href")) { e.preventDefault(); api.openExternal(a.getAttribute("href")!).catch((x) => app.toast(errText(x), "error")); return; }
    const li = t.closest<HTMLElement>("ul.pw-check > li");
    if (!li || locked) return;
    const r = li.getBoundingClientRect(), rtl = getComputedStyle(li).direction === "rtl";
    if (rtl ? e.clientX > r.right - 32 : e.clientX < r.left + 32) { try { navigator.vibrate?.(6); } catch { /* no vibrator */ } li.classList.toggle("pw-done"); changed(); }
  };
  const save_ = state === "saving" ? "Saving" : state === "bad" ? "Not saved yet" : now.rev || state === "saved" ? "Saved" : "";
  const remind = now.remind ? remindText(now.remind) : "";
  const pin = <button className={(phone ? "m3-icon" : "act") + (now.pinned ? " pinned" : "")} title={now.pinned ? "Unpin" : "Pin to the top"} aria-label={now.pinned ? "Unpin" : "Pin to the top"} aria-pressed={now.pinned} onClick={async () => { await ensure(); patchNote(sid, (n) => ({ pinned: !n.pinned })).catch((e) => app.toast(errText(e), "error")); }}><Pin size={phone ? 21 : 18} /></button>;
  return (
    <article className={"note-page" + (phone ? " on-phone" : "")} aria-label={noteName(now)}>
      {phone ? (
        <header className="m3-topbar">
          <button className="m3-icon" title="Back" onClick={onBack}><ArrowLeft size={22} /></button>
          <span className="note-state" role="status">{save_}</span><span className="grow" />
          {!locked && pin}
          <button className="m3-icon" title="More" onClick={menu(act.more)}><MoreVertical size={21} /></button>
        </header>
      ) : (
        <div className="note-bar">
          {bar}{addLink}
          <span className="grow" />
          <span className="note-state" role="status">{save_}</span>
          {!locked && <button className={"act words" + (now.remind ? " main" : "")} title="Remind me of this note" onClick={menu(act.remindMenu)}><AlarmClock size={17} />{remind || "Remind me"}</button>}
          {!locked && pin}
          <button className="act" title="More" aria-label="More" onClick={menu(act.more)}><MoreHorizontal size={18} /></button>
        </div>
      )}
      <div className="note-scroll" onDragOver={(e) => { if (e.dataTransfer.types.includes("Files")) e.preventDefault(); }}
        onDrop={(e) => { const f = Array.from(e.dataTransfer.files).filter((x) => x.type.startsWith("image/")); if (f.length) { e.preventDefault(); keep(); addPictures(f); } }}>
        <div className="note-col">
          {locked && <div className="notice">This note is deleted. It goes for good 30 days after that.<button className="btn small" onClick={() => act.safe(() => patchNote(sid, { deleted: null }))}>Put back</button></div>}
          <textarea ref={head} className="note-title" rows={1} dir="auto" value={title} readOnly={locked} placeholder="Title" aria-label="Title" onBlur={save}
            onChange={(e) => { const t = e.target.value.replace(/\n/g, " "); setTitle(t); st.current.title = t; changed(); }}
            onKeyDown={(e) => { if (e.key !== "Escape") e.stopPropagation(); if ((e.key === "Enter" || e.key === "ArrowDown") && !e.nativeEvent.isComposing) { e.preventDefault(); kept.current = null; const p = page.current!; p.focus(); window.getSelection()?.collapse(p.firstChild || p, 0); } }} />
          <div className="note-facts"><span>{now.updated ? `Changed ${fmtDate(now.updated)}` : "New note"}</span>
            {now.tags.map((k) => { const t = app.tags.find((x) => x.key === k); return t && <button key={k} className="note-tag" title={`Tag: ${t.name}`} onClick={menu(act.tagMenu)}><i style={{ background: t.color }} />{t.name}</button>; })}
            {!locked && !now.tags.length && <button className="note-tag add" onClick={menu(act.tagMenu)}>Add a tag</button>}</div>
          {(phone && remind || now.links.length > 0) && <div className="note-links">
            {phone && remind && <button className="note-ring" onClick={menu(act.remindMenu)}><AlarmClock size={18} />{remind}</button>}
            {now.links.map((l) => { const I = LINK_ICON[l.kind]; return (
              <span key={l.kind + l.id} className="note-link"><button onClick={() => act.openLink(l)}><I size={17} /><span className="ellipsis" dir="auto">{linkText(l)}</span></button>
                {!locked && <button className="note-unlink" title="Remove this link" aria-label={`Remove the link to ${linkText(l)}`} onClick={() => act.safe(() => patchNote(sid, (n) => ({ links: n.links.filter((x) => x.kind !== l.kind || x.id !== l.id) })))}><X size={14} /></button>}</span>); })}
          </div>}
          <div className={"note-text-box" + (empty ? " empty" : "")} data-hint="Write here. Type [] for a checklist">
            <div ref={page} className="note-body" role="textbox" aria-multiline="true" aria-label="Note" contentEditable={!locked} suppressContentEditableWarning dir="auto" spellCheck={app.setting<boolean>("compose.spellcheck")}
              onInput={changed} onBlur={() => { keep(); save(); }} onKeyDown={onKey} onClick={onClick}
              onContextMenu={(e) => { const li = (e.target as HTMLElement).closest("ul.pw-check > li"); const t = li && points(`<ul class="pw-check">${li.outerHTML}</ul>`)[0]?.text; if (!t || phone || locked) return; e.preventDefault(); e.stopPropagation(); showMenu(e.clientX, e.clientY, [{ label: "Make a task of this", onClick: async () => { await ensure(); const n = noteNow(sid); if (n) act.makeTasks(n, [t]); } }]); }}
              onPaste={(e) => {
                const f = Array.from(e.clipboardData.files).filter((x) => x.type.startsWith("image/")), html = e.clipboardData.getData("text/html");
                if (f.length && !html) { e.preventDefault(); keep(); addPictures(f); return; }
                if (html) { e.preventDefault(); exec("insertHTML", noteHtml(html).trim()); fillPictures(page.current!); changed(); }
              }} />
          </div>
        </div>
      </div>
      {phone && !locked && <div className="note-tools" role="group" aria-label="Formatting">{bar}{addLink}</div>}
      <PictureBar editor={page} onChange={changed} />
    </article>
  );
}

// ---------------------------------------------------------------- the space

const VIEWS: [string, string][] = [["all", "All notes"], ["remind", "With a reminder"], ["mail", "On emails"], ["deleted", "Deleted"]];
const inView = (view: string) => (n: Note) => (view === "deleted" ? !!n.deleted : !n.deleted && (view === "remind" ? !!n.remind : view === "mail" ? n.links.some((l) => l.kind === "mail") : view.startsWith("t:") ? n.tags.includes(view.slice(2)) : true));

function groupOf(n: Note): string {
  if (n.pinned) return "Pinned";
  const day = 86_400_000, today = startOfDay(Date.now()).getTime();
  return n.updated >= today ? "Today" : n.updated >= today - 6 * day ? "Last 7 days" : n.updated >= today - 29 * day ? "Last 30 days" : "Earlier";
}
const low = (t: string) => t.replace(/^(Today|Tomorrow|Yesterday)/, (w) => w.toLowerCase());
const shortDay = (t: number) => { const d = startOfDay(t).getTime(), today = startOfDay(Date.now()).getTime(); return d === today ? fmtTime(t) : d >= today - 6 * 86_400_000 && d < today ? new Date(t).toLocaleDateString(undefined, { weekday: "short" }) : new Date(t).toLocaleDateString(undefined, { day: "numeric", month: "short", year: new Date(t).getFullYear() === new Date().getFullYear() ? undefined : "numeric" }); };
function extra(n: Note): string {
  if (n.remind) return n.remind <= Date.now() ? `Rang ${low(remindText(n.remind))}` : `Rings ${low(remindText(n.remind))}`;
  const m = n.links.filter((l) => l.kind === "mail").length;
  return m > 1 ? `On ${m} emails` : m ? "On an email" : n.links.length ? `On ${{ event: "an event", task: "a task", contact: "a person", mail: "" }[n.links[0].kind]}` : "";
}

export function NotesTab({ params, active }: { params?: { sid?: string; fresh?: Note; n?: number }; active: boolean }) {
  const app = useApp();
  const phone = usePhone();
  const wide = useWide();
  const act = useNoteActions();
  const notes = useNotes();
  const [view, setView] = useState("all");
  const [q, setQ] = useState("");
  const [finding, setFinding] = useState(false);
  const [open, setOpen] = useState<{ note: Note; isNew: boolean } | null>(null);
  const rows = useMemo(() => {
    const l = searchNotes(notes.filter(inView(view)), q, act.tagName);
    return view === "deleted" ? l : [...l].sort((a, b) => Number(b.pinned) - Number(a.pinned) || b.updated - a.updated);
  }, [notes, view, q, app.tags]);
  const show = (n: Note) => setOpen({ note: n, isNew: false });
  const write = (e?: { currentTarget: HTMLElement }) => {
    origin.rect = phone && e ? e.currentTarget.getBoundingClientRect() : null;
    setOpen({ note: blankNote(view.startsWith("t:") ? { tags: [view.slice(2)] } : {}), isNew: true });
    if (view === "deleted" || view === "remind" || view === "mail") setView("all");
    setQ("");
  };
  // opened from an email, a reminder or a search
  useEffect(() => {
    if (!params?.n) return;
    if (params.fresh) { setOpen({ note: params.fresh, isNew: true }); setView("all"); setQ(""); return; }
    if (!params.sid) return;
    const go = () => { const n = noteNow(params.sid!); if (n) { setView(n.deleted ? "deleted" : "all"); setQ(""); origin.rect = null; show(n); } return !!n; };
    if (go()) return;
    const t = setInterval(() => { if (go() || notesLoaded()) clearInterval(t); }, 100);
    return () => clearInterval(t);
  }, [params?.n]);
  // on a wide screen there is always a note to read
  useEffect(() => { if (!phone && active && !open && rows.length && !q) show(rows[0]); }, [phone, active, open, rows.length]);
  useBack(phone && active && !!open, () => setOpen(null), LEVEL.panel);
  useBack(phone && active && !open && (view !== "all" || !!q), () => { setView("all"); setQ(""); }, LEVEL.panel);
  const used = app.tags.filter((t) => notes.some((n) => !n.deleted && n.tags.includes(t.key)));
  const count = (v: string) => notes.filter(inView(v)).length;
  const title = VIEWS.find(([k]) => k === view)?.[1] || app.tags.find((t) => `t:${t.key}` === view)?.name || "Notes";
  const empty = { all: ["No notes yet", "Write down what you want to keep. Notes can hold lists, links and pictures."], remind: ["No note has a reminder", ""], mail: ["No notes on emails", "Open an email and press E, or choose Note in its menu."], deleted: ["Nothing is deleted", ""] }[view] || ["No notes with this tag", ""];
  const emptyBin = () => app.openDialog("confirm", { title: "Delete these notes forever?", text: `${rows.length} note${rows.length === 1 ? " goes" : "s go"} from all your devices, and can't be brought back.`, okLabel: "Delete", danger: true, onOk: () => act.safe(async () => { setOpen(null); await eraseNotes(rows.map((n) => n.sid)); }) });
  const gone = () => setOpen(null);

  const root = useRef<HTMLDivElement>(null);
  const small = useScrollingDown(root, ".note-board", phone);
  if (phone) {
    const cols = columns(rows, wide ? (open ? 2 : 4) : 2);
    return (
      <div className={"notes-tab" + (wide && open ? " two" : "")} ref={root}>
        <div className="m3-headwrap"><div className="m3-headrow">
          <button className="m3-icon" title="Which notes" onClick={(e) => menuAt(e.currentTarget, [...VIEWS.map(([k, l]) => ({ label: l, checked: view === k, onClick: () => setView(k) })), ...(view === "deleted" && rows.length ? [{ separator: true }, { label: "Delete them all forever...", onClick: emptyBin }] : [])])}>{wide ? <ListFilter size={22} /> : <MenuIcon size={22} />}</button>
          <div className="m3-pill-search typing notes-find"><input enterKeyHint="search" placeholder={view === "all" ? "Search notes" : `Search in ${title}`} aria-label="Search notes" value={q} onChange={(e) => setQ(e.target.value)} />{q && <button className="m3-icon" title="Clear" onClick={() => setQ("")}><X size={20} /></button>}</div>
        </div></div>
        {(used.length > 0 || view !== "all") && <div className="m3-chips"><Chip on={view === "all"} onClick={() => setView("all")}>All</Chip>
          {!VIEWS.slice(1).every(([k]) => k !== view) && <Chip on onClick={() => setView("all")}>{title}</Chip>}
          {used.map((t) => <Chip key={t.key} on={view === `t:${t.key}`} onClick={() => setView(view === `t:${t.key}` ? "all" : `t:${t.key}`)}>{t.name}</Chip>)}</div>}
        <div className="note-board">
          <OnlyHere />
          {!rows.length ? notesLoaded() && <EmptyState title={q ? "No note has these words" : empty[0]} text={q ? undefined : empty[1]} /> : <div className="note-cols" style={{ gridTemplateColumns: `repeat(${cols.length}, minmax(0, 1fr))` }}>{cols.map((c, i) => <div key={i} className="note-colm"><AnimatePresence initial={false}>{c.map((n) => (
            <NoteTile key={n.sid} n={n} onOpen={(r) => { origin.rect = r; show(n); }} onHold={() => showMenu(0, 0, act.more(n))} />
          ))}</AnimatePresence></div>)}</div>}
        </div>
        {view !== "deleted" && (!open || wide) && <Fab icon={<Plus size={24} />} label="Note" title="New note" small={small} onClick={() => write()} />}
        {wide && open ? <section className="m3-pane" aria-label="Note"><NoteEditor key={open.note.sid} first={open.note} isNew={open.isNew} phone onBack={() => setOpen(null)} onGone={gone} /></section>
          : <Sheet show={!!open} id={open?.note.sid || ""}>{open && <NoteEditor key={open.note.sid} first={open.note} isNew={open.isNew} phone onBack={() => setOpen(null)} onGone={gone} />}</Sheet>}
      </div>
    );
  }
  let last = "";
  const move = (e: React.KeyboardEvent, i: number) => {
    const to = e.key === "ArrowDown" ? rows[i + 1] : e.key === "ArrowUp" ? rows[i - 1] : null;
    if (to) { e.preventDefault(); show(to); (e.currentTarget.parentElement?.querySelector(`[data-sid="${to.sid}"]`) as HTMLElement)?.focus(); }
    if (e.key === "Delete") { e.preventDefault(); e.stopPropagation(); const n = rows[i]; if (n.deleted) return; act.remove(n); const next = rows[i + 1] || rows[i - 1]; if (next) show(next); else setOpen(null); }
  };
  return (
    <div className="cal-tab notes-tab">
      <aside className="cal-side notes-side" aria-label="Notes">
        <button className="btn primary note-new" title="Write a new note" onClick={() => write()}><Plus size={17} /> New note</button>
        {VIEWS.map(([k, l]) => <button key={k} className={"note-nav" + (view === k ? " on" : "")} aria-current={view === k || undefined} onClick={() => { setView(k); setOpen(null); }}><span className="grow">{l}</span>{k !== "deleted" && count(k) > 0 && <b>{count(k)}</b>}</button>)}
        {app.tags.length > 0 && <div className="note-nav-label">Tags</div>}
        {app.tags.map((t) => <button key={t.key} className={"note-nav" + (view === `t:${t.key}` ? " on" : "")} aria-current={view === `t:${t.key}` || undefined} onClick={() => { setView(`t:${t.key}`); setOpen(null); }}><i style={{ background: t.color }} /><span className="grow ellipsis">{t.name}</span>{count(`t:${t.key}`) > 0 && <b>{count(`t:${t.key}`)}</b>}</button>)}
        <OnlyHere />
      </aside>
      <section className="note-list" aria-label={title}>
        <div className="list-head"><div className="list-title"><h1>{title}</h1>{rows.length > 0 && <span className="list-unread">{rows.length}</span>}</div>
          {view === "deleted" && rows.length > 0 && <button className="link-btn" onClick={emptyBin}>Delete all</button>}
          <button className={"icon-btn" + (finding ? " on" : "")} title="Find in these notes" aria-label="Find in these notes" onClick={() => { setFinding(!finding); setQ(""); }}><Search size={17} /></button></div>
        {finding && <label className="note-find"><Search size={15} /><input autoFocus value={q} placeholder="Find a note" aria-label="Find a note" onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") { setFinding(false); setQ(""); } }} /></label>}
        <div className="note-rows">
          {!rows.length && notesLoaded() && <div className="empty-note">{q ? "No note has these words." : <><b>{empty[0]}</b><br />{empty[1]}</>}</div>}
          {rows.map((n, i) => { const g = view === "deleted" ? "" : groupOf(n), head = g !== last ? g : ""; last = g; const x = extra(n); return (
            <React.Fragment key={n.sid}>
              {head && <div className="ol-group">{head}</div>}
              <button data-sid={n.sid} className={"note-row" + (open?.note.sid === n.sid ? " on" : "")} aria-current={open?.note.sid === n.sid || undefined} onClick={() => show(n)} onKeyDown={(e) => move(e, i)} onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, act.more(n)); }}>
                <span className="note-line"><b className="ellipsis" dir="auto">{noteName(n)}</b><span>{shortDay(n.updated)}</span></span>
                {noteGist(n) && <span className="note-gist ellipsis" dir="auto">{noteGist(n)}</span>}
                {(x || n.tags.length > 0) && <span className="note-extra">{x}{n.tags.map((k) => { const t = app.tags.find((y) => y.key === k); return t && <i key={k} title={t.name} style={{ background: t.color }} />; })}</span>}
              </button>
            </React.Fragment>); })}
        </div>
      </section>
      <div className="note-sheet">
        {open ? <NoteEditor key={open.note.sid} first={open.note} isNew={open.isNew} onGone={gone} />
          : <div className="empty-reader"><EnvelopeArt /><div>{notes.some((n) => !n.deleted) ? "Choose a note on the left" : "Your notes will be here"}</div><button className="btn" onClick={() => write()}><Plus size={15} /> New note</button></div>}
      </div>
    </div>
  );
}

/** Notes stay on this device until the person lets their mailbox carry them. */
function OnlyHere() {
  const app = useApp();
  const [on, setOn] = useState(true);
  useEffect(() => { api.syncState().then((s) => setOn(s.on || s.joining)).catch(() => {}); }, [app.dataVersion, app.active]);
  if (on || !app.accounts.some((a) => a.kind === "imap")) return null;
  return <p className="note-here">Your notes are only on this device. <button className="link-btn" onClick={() => app.openTab({ id: "settings", kind: "settings", title: "Settings", params: { section: "safety", n: Date.now() } })}>Have them on all devices</button></p>;
}

/** Two columns of about the same height, in reading order. */
function columns(rows: Note[], count: number): Note[][] {
  const h = Array(count).fill(0), out: Note[][] = Array.from({ length: count }, () => []);
  for (const n of rows) {
    const p = Math.min(5, points(n.html).length), size = 70 + (firstPic(n.html) ? 110 : 0) + Math.min(8, Math.ceil(proseOf(n.html).length / 24)) * 21 + p * 26 + (extra(n) ? 24 : 0);
    const i = h.indexOf(Math.min(...h));
    out[i].push(n); h[i] += size;
  }
  return out;
}

export function Pic({ hash }: { hash: string }) {
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => { let on = true; picture(hash).then((s) => on && setSrc(s)); return () => { on = false; }; }, [hash]);
  return src ? <img className="note-pic" src={src} alt="" /> : <span className="note-pic wait" />;
}

function NoteTile({ n, onOpen, onHold }: { n: Note; onOpen: (r: DOMRect) => void; onHold: () => void }) {
  const app = useApp();
  const press = useRef({ t: 0 as any, held: false });
  const list = points(n.html), left = list.filter((p) => !p.done), shown = (left.length ? left : list).slice(0, 5);
  const prose = proseOf(n.html), pic = firstPic(n.html), x = extra(n), tag = app.tags.find((t) => t.key === n.tags[0]);
  const text = n.title.trim() ? prose : prose.split("\n").slice(1).join("\n");
  const end = () => clearTimeout(press.current.t);
  return (
    <motion.button layout="position" className="note-tile" initial={{ opacity: 0, scale: 0.94 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 0.94, transition: { duration: 0.12 } }} transition={SPRING}
      onPointerDown={() => { press.current.held = false; end(); press.current.t = setTimeout(() => { press.current.held = true; try { navigator.vibrate?.(14); } catch { /* no vibrator */ } onHold(); }, 460); }} onPointerUp={end} onPointerCancel={end} onPointerLeave={end}
      onContextMenu={(e) => { e.preventDefault(); if (!press.current.held) onHold(); }}
      onClick={(e) => { if (press.current.held) { press.current.held = false; return; } onOpen(e.currentTarget.getBoundingClientRect()); }}>
      {pic && <Pic hash={pic} />}
      <span className="note-tile-head"><b dir="auto">{noteName(n)}</b>{n.pinned && <Pin size={15} aria-label="Pinned" />}</span>
      {text && <span className="note-tile-text" dir="auto">{text}</span>}
      {shown.length > 0 && <span className="note-tile-list">{shown.map((p, i) => <span key={i} className={p.done ? "done" : ""}><i aria-hidden />{p.text}</span>)}{list.length > shown.length && <small>{left.length ? `${left.length} of ${list.length} open` : `All ${list.length} done`}</small>}</span>}
      {x && <span className="note-tile-extra">{x}</span>}
      <span className="note-tile-foot">{tag && <><i style={{ background: tag.color }} />{tag.name}</>}<span>{shortDay(n.updated)}</span></span>
    </motion.button>
  );
}

// ---------------------------------------------------------------- links, both ways

/** Finds an email, event, task or person to link a note to. */
export function NoteLinkDialog({ sid, onClose }: { sid: string; onClose: () => void }) {
  const app = useApp();
  const [q, setQ] = useState("");
  const [found, setFound] = useState<{ link: () => Promise<NoteLink>; kind: NoteLink["kind"]; title: string; sub: string; key: string }[]>([]);
  useEffect(() => {
    let on = true;
    const t = setTimeout(async () => {
      const w = q.trim().toLowerCase().split(/\s+/).filter(Boolean), has = (s: string) => w.every((x) => s.toLowerCase().includes(x));
      const [mails, events, tasks, people] = await Promise.all([
        w.length ? api.search({ text: q, limit: 12 }).catch(() => []) : app.folders.filter((f) => f.role === "inbox").length ? api.messages(app.folders.filter((f) => f.role === "inbox").map((f) => f.id)).then((l) => [...l].sort((a, b) => b.date - a.date).slice(0, 6)).catch(() => []) : [],
        api.records<EventData>("event").catch(() => []), api.records<TaskData>("task").catch(() => []), w.length ? api.records("contact").catch(() => []) : [],
      ]);
      if (!on) return;
      const now = Date.now(), near = (e: Rec<EventData>) => Math.abs(e.data.start - now);
      const seen = new Set<string>();
      setFound([
        ...events.filter((e) => (w.length ? has(`${e.data.title} ${e.data.location || ""}`) : e.data.start > now - 86_400_000)).sort((a, b) => near(a) - near(b)).slice(0, w.length ? 6 : 3).map((e) => ({ key: `e${e.id}`, kind: "event" as const, title: e.data.title || "Event", sub: remindText(e.data.start), link: async () => ({ kind: "event" as const, id: await lasting(e), title: e.data.title || "Event", start: e.data.start }) })),
        ...tasks.filter((x) => !x.data.completed && has(x.data.title)).slice(0, w.length ? 6 : 3).map((x) => ({ key: `t${x.id}`, kind: "task" as const, title: x.data.title, sub: x.data.due ? `Due ${remindText(x.data.due)}` : "Task", link: async () => ({ kind: "task" as const, id: await lasting(x), title: x.data.title }) })),
        ...people.filter((p) => p.data.email && has(`${p.data.displayName} ${p.data.email}`)).slice(0, 5).map((p) => ({ key: `p${p.id}`, kind: "contact" as const, title: p.data.displayName || p.data.email, sub: p.data.email, link: async () => ({ kind: "contact" as const, id: String(p.data.email).toLowerCase(), title: p.data.displayName || p.data.email }) })),
        ...mails.filter((m) => m.messageId && !seen.has(m.messageId) && !!seen.add(m.messageId)).slice(0, 8).map((m) => ({ key: `m${m.id}`, kind: "mail" as const, title: m.subject || "(no subject)", sub: `${m.fromName || m.fromAddr}, ${fmtDate(m.date, "short")}`, link: async () => ({ kind: "mail" as const, id: m.messageId, title: m.subject }) })),
      ]);
    }, q ? 160 : 0);
    return () => { on = false; clearTimeout(t); };
  }, [q]);
  const add = async (f: (typeof found)[number]) => {
    onClose();
    try { const l = await f.link(); await patchNote(sid, (n) => ({ links: [...n.links.filter((x) => x.kind !== l.kind || x.id !== l.id), l] })); } catch (e) { app.toast(errText(e), "error"); }
  };
  return (
    <Dialog title="Link this note to" onClose={onClose} width={480} className="sheet">
      <label className="note-find"><Search size={15} /><input autoFocus value={q} placeholder="An email, event, task or person" aria-label="Find an email, event, task or person" onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && found[0]) add(found[0]); }} /></label>
      <div className="link-list">
        {found.map((f) => { const I = LINK_ICON[f.kind]; return <button key={f.key} onClick={() => add(f)}><I size={17} /><span className="ellipsis" dir="auto">{f.title}</span><small className="ellipsis">{f.sub}</small></button>; })}
        {!found.length && q && <div className="empty-note">Nothing found.</div>}
      </div>
    </Dialog>
  );
}

/** The notes on an event, a task or a person, and a way to write one. */
export function LinkedNotes({ kind, rec, id, title, start, onGo }: { kind: NoteLink["kind"]; rec?: Rec<any>; id?: string; title: string; start?: number; onGo?: () => void }) {
  const app = useApp();
  const notes = useNotes();
  const key = id || (rec ? rec.data.uid || rec.data.remoteId || "" : "");
  const mine = linkedTo(notes, kind, key);
  const add = async () => {
    try { const link = { kind, id: key || (rec ? await lasting(rec) : ""), title, start }; onGo?.(); newNoteTab(app, blankNote({ title, links: [link] })); } catch (e) { app.toast(errText(e), "error"); }
  };
  return (
    <div className="linked-notes">
      {mine.map((n) => <button key={n.sid} className="linked-note" onClick={() => { onGo?.(); openNote(app, n.sid); }}><StickyNote size={16} /><b className="ellipsis" dir="auto">{noteName(n)}</b><span className="ellipsis" dir="auto">{noteGist(n)}</span></button>)}
      <button className="link-btn" onClick={add}><Plus size={14} /> {mine.length ? "Another note" : "Write a note"}</button>
    </div>
  );
}

// ---------------------------------------------------------------- a quick note, in a small window from the tray

export function QuickNote() {
  const app = useApp();
  // what was written when Tamurt was quit is still there the next time
  const [text, setText] = useState(() => { try { return localStorage.getItem("quick-note") || ""; } catch { return ""; } });
  useEffect(() => { try { localStorage.setItem("quick-note", text); } catch { /* it is saved with Save */ } }, [text]);
  const [remind, setRemind] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const now = useRef({ text, remind }); now.current = { text, remind };
  const save = async () => {
    const { text, remind } = now.current;
    if (!text.trim()) { app.leave(); return; }
    setBusy(true);
    try { await saveNote(() => blankNote({ ...fromText(text), remind }), 0); try { localStorage.removeItem("quick-note"); } catch { /* nothing was kept */ } app.leave(); } catch (e) { setBusy(false); app.toast(`The note could not be saved: ${errText(e)}`, "error"); }
  };
  // closing the window keeps what was written
  useEffect(() => { let off: (() => void) | undefined; import("@tauri-apps/api/event").then(({ listen }) => listen("own-close", save)).then((f) => { off = f; }).catch(() => {}); return () => off?.(); }, []);
  return (
    <div className="quick-note">
      <textarea autoFocus dir="auto" value={text} placeholder="Write a quick note" aria-label="Quick note" onChange={(e) => setText(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape" || (e.key === "Enter" && (e.ctrlKey || e.metaKey))) { e.preventDefault(); save(); } }} />
      <div className="quick-foot">
        <button className={"btn" + (remind ? " on" : "")} onClick={(e) => menuAt(e.currentTarget, [...(remind ? [{ label: "No reminder", onClick: () => setRemind(null) }, { separator: true }] : []), ...timeChoices().map((c) => ({ label: c.label, onClick: () => setRemind(c.at) })), { label: "Pick a date and time...", onClick: () => app.openDialog("pickTime", { title: "Remind me of this note", okLabel: "Remind me", onPick: setRemind }) }])}><AlarmClock size={15} /> {remind ? remindText(remind) : "Remind me"}</button>
        <span className="grow" />
        <button className="btn primary" disabled={busy || !text.trim()} title="Save (Ctrl+Enter)" onClick={save}>Save</button>
      </div>
    </div>
  );
}

/** What Android's Share brought: text and pictures become a note. */
export async function sharedNote(app: App, s: { subject: string; text: string; files: { mime: string; dataB64: string }[] }) {
  const t = fromText([s.subject, s.text].filter((x) => x.trim()).join("\n"));
  let html = t.html;
  for (const f of s.files.filter((x) => x.mime.startsWith("image/"))) {
    const bytes = Uint8Array.from(atob(f.dataB64), (c) => c.charCodeAt(0));
    html += `<img data-pic="${await keepPicture(new Blob([bytes], { type: f.mime }))}" alt="Picture">`;
  }
  const n = await saveNote(() => blankNote({ ...t, html, text: textOf(html) }), 0);
  openNote(app, n.sid);
}
