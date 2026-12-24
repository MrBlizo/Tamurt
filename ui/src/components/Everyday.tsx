import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ArrowDown, ArrowUp, Pencil, Plus, StickyNote, Trash2, X, Zap } from "lucide-react";
import { api, errText, MsgHeader, Rec } from "../api";
import { useApp } from "../store";
import { useMailActions } from "../mailActions";
import { SPRING } from "../motion";
import { Dialog, Field } from "./Dialog";
import { MenuItem } from "./Menu";
import { FolderPicker } from "./mail/FolderPane";
import { fmtDate } from "../util";

// ---------------------------------------------------------------- records shared by many places

/** Records of one kind, loaded once for every place that shows them. */
const cache = new Map<string, { list: Rec[]; version: number; subs: Set<() => void> }>();
const entry = (kind: string) => { let e = cache.get(kind); if (!e) { e = { list: [], version: -1, subs: new Set() }; cache.set(kind, e); } return e; };
export async function reloadShared(kind: string) {
  const e = entry(kind);
  e.list = (await api.records(kind).catch(() => null)) ?? e.list;
  e.subs.forEach((f) => f());
}
export function useShared<T>(kind: string): Rec<T>[] {
  const app = useApp();
  const [, redraw] = useState(0);
  const e = entry(kind);
  useEffect(() => { const f = () => redraw((n) => n + 1); e.subs.add(f); return () => { e.subs.delete(f); }; }, [kind]);
  useEffect(() => { if (app.boot && e.version !== app.dataVersion) { e.version = app.dataVersion; reloadShared(kind); } }, [app.boot, app.dataVersion, kind]);
  return e.list as Rec<T>[];
}

// ---------------------------------------------------------------- notes on emails

export interface Note { messageId: string; subject: string; text: string; updated: number }

/** Asks the open email to show its note for writing (menus and the E key). */
export const editNote = (id: number) => window.dispatchEvent(new CustomEvent("tamurt-note", { detail: id }));

export function NoteCard({ m }: { m: MsgHeader }) {
  const app = useApp();
  const notes = useShared<Note>("note");
  const rec = notes.find((n) => n.data.messageId === m.messageId);
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState("");
  const box = useRef<HTMLTextAreaElement>(null);
  const now = useRef({ rec, text, editing }); now.current = { rec, text, editing };
  const save = async () => {
    const { rec, text, editing } = now.current;
    if (!editing) return;
    now.current.editing = false;
    setEditing(false);
    const t = text.trim();
    if (t === (rec?.data.text || "")) return;
    try {
      if (!t && rec) await api.deleteRecord(rec.id);
      else if (t) await api.saveRecord({ id: rec?.id || 0, kind: "note", parentId: 0, data: { messageId: m.messageId, subject: m.subject, text: t, updated: Date.now() } });
      await reloadShared("note");
    } catch (e) { app.toast(errText(e), "error"); }
  };
  useEffect(() => {
    const f = (e: Event) => { if ((e as CustomEvent).detail !== m.id) return; setText(now.current.rec?.data.text || ""); setEditing(true); setTimeout(() => { const b = box.current; b?.focus(); b?.setSelectionRange(b.value.length, b.value.length); }, 30); };
    window.addEventListener("tamurt-note", f);
    // leaving the email keeps what was written
    return () => { window.removeEventListener("tamurt-note", f); save(); };
  }, [m.id]);
  const remove = async () => {
    if (!rec) return;
    await api.deleteRecord(rec.id); await reloadShared("note");
    app.toast("Note removed", "info", { label: "Undo", run: async () => { await api.saveRecord({ ...rec, id: 0 }); reloadShared("note"); } });
  };
  return (
    <AnimatePresence initial={false}>
      {(rec || editing) && (
        <motion.div key={m.id} className="note-card" initial={{ opacity: 0, height: 0 }} animate={{ opacity: 1, height: "auto" }} exit={{ opacity: 0, height: 0 }} transition={SPRING}>
          <StickyNote size={16} />
          {editing
            ? <textarea ref={box} value={text} rows={Math.min(8, Math.max(2, text.split("\n").length))} placeholder="Only you see this note" onChange={(e) => setText(e.target.value)} onBlur={save}
              onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape" || (e.key === "Enter" && (e.ctrlKey || e.metaKey))) { e.preventDefault(); save(); } }} />
            : <div className="note-text" onClick={() => editNote(m.id)}>{rec!.data.text}<span className="muted small">{fmtDate(rec!.data.updated)}</span></div>}
          {editing ? <button className="btn small" onMouseDown={(e) => e.preventDefault()} onClick={save}>Done</button> : <>
            <button className="icon-btn tiny" title="Edit note" onClick={() => editNote(m.id)}><Pencil size={13} /></button>
            <button className="icon-btn tiny" title="Remove note" onClick={remove}><Trash2 size={13} /></button></>}
        </motion.div>
      )}
    </AnimatePresence>
  );
}

// ---------------------------------------------------------------- blocked senders

export function useBlock() {
  const app = useApp();
  const list = useShared<{ address: string; since: number }>("blocked");
  const block = async (address: string) => {
    if (app.accounts.some((a) => a.email.toLowerCase() === address.trim().toLowerCase())) { app.toast("That is your own address.", "error"); return false; }
    try {
      const moved = await api.blockSender(address);
      await reloadShared("blocked"); app.invalidate();
      app.toast(`${address} is blocked: their mail goes to Junk${moved.length ? ` (${moved.length} moved)` : ""}`, "ok", { label: "Undo", run: async () => { await api.unblockSender(address, moved); await reloadShared("blocked"); app.invalidate(); } });
      return true;
    } catch (e) { app.toast(errText(e), "error"); return false; }
  };
  const unblock = async (address: string) => {
    await api.unblockSender(address, []); await reloadShared("blocked");
    app.toast(`${address} is no longer blocked`, "ok");
  };
  const covers = (rule: string, from: string) => (rule.startsWith("@") ? from.endsWith(rule) || from.split("@")[1]?.endsWith("." + rule.slice(1)) : rule === from);
  return { list, block, unblock, isBlocked: (from: string) => list.some((r) => covers(r.data.address, from.toLowerCase())), rulesFor: (from: string) => list.filter((r) => covers(r.data.address, from.toLowerCase())).map((r) => r.data.address) };
}

export function BlockedSettings() {
  const b = useBlock();
  const [text, setText] = useState("");
  const add = async () => { if (text.trim() && await b.block(text.trim())) setText(""); };
  return (
    <>
      <h3>Blocked senders</h3>
      <p className="muted small">Mail from these addresses goes straight to Junk, without a notification. To block everyone at a company, write its domain, like @example.com.</p>
      {b.list.map((r) => <div key={r.id} className="chip-row blocked-row">{r.data.address} <button className="btn small" onClick={() => b.unblock(r.data.address)}>Unblock</button></div>)}
      <div className="chip-row"><input value={text} placeholder="name@example.com or @example.com" onChange={(e) => setText(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") add(); }} /><button className="btn" disabled={!text.includes("@")} onClick={add}>Block</button></div>
    </>
  );
}

// ---------------------------------------------------------------- quick steps

type Do = "read" | "unread" | "star" | "pin" | "mute" | "tag" | "move" | "archive" | "junk" | "delete" | "reply" | "forward";
export interface Step { do: Do; value?: string }
export interface QuickStep { name: string; steps: Step[]; order: number }
const KINDS: [Do, string][] = [["read", "Mark as read"], ["unread", "Mark as unread"], ["star", "Star"], ["pin", "Pin to the top"], ["mute", "Mute the conversation"], ["tag", "Add a tag"], ["reply", "Start a reply with this text"], ["forward", "Start a forward to"], ["archive", "Archive"], ["move", "Move to folder"], ["junk", "Move to Junk"], ["delete", "Delete"]];
const ENDS: Do[] = ["archive", "move", "junk", "delete"];
const IDEAS: QuickStep[] = [
  { name: "Done", order: 0, steps: [{ do: "read" }, { do: "archive" }] },
  { name: "Quick thanks", order: 0, steps: [{ do: "reply", value: "Thank you, that works for me." }, { do: "read" }] },
  { name: "Keep in sight", order: 0, steps: [{ do: "pin" }, { do: "star" }] },
];

export function useQuickSteps() {
  const app = useApp();
  const actions = useMailActions();
  const list = [...useShared<QuickStep>("quickstep")].sort((a, b) => (a.data.order || 0) - (b.data.order || 0) || a.id - b.id);
  const run = async (q: QuickStep, hs: MsgHeader[]) => {
    if (!hs.length) { app.toast("Select an email first"); return; }
    try {
      const ids = hs.map((h) => h.id);
      // what moves the email away comes last, whatever the order in the list
      for (const s of [...q.steps].sort((a, b) => Number(ENDS.includes(a.do)) - Number(ENDS.includes(b.do)))) {
        if (s.do === "read" || s.do === "unread") await api.setFlag(ids, "read", s.do === "read");
        else if (s.do === "star") await api.setFlag(ids, "starred", true);
        else if (s.do === "pin") await api.setPinned(ids, true);
        else if (s.do === "mute") await api.setMuted(ids, true);
        else if (s.do === "tag" && s.value) await api.setTags(ids, s.value, "add");
        else if (s.do === "reply") await actions.reply(hs[0].id, "reply", s.value);
        else if (s.do === "forward") await actions.forward(hs[0].id, undefined, s.value);
        else if (s.do === "archive") await actions.archive(hs);
        else if (s.do === "junk") await actions.junk(hs, true);
        else if (s.do === "delete") await actions.del(hs);
        else if (s.do === "move" && s.value) {
          const f = app.folders.find((x) => x.id === Number(s.value));
          if (!f) throw new Error(`The folder of “${q.name}” is gone. Edit the quick step and choose another one.`);
          await actions.move(hs, f.id);
        }
      }
      if (!q.steps.some((s) => ENDS.includes(s.do) || s.do === "reply" || s.do === "forward")) app.toast(q.name, "ok");
      app.invalidate();
    } catch (e) { app.toast(errText(e), "error"); }
  };
  const menu = (hs: MsgHeader[]): MenuItem[] => [
    ...list.map((r, i) => ({ label: r.data.name, shortcut: i < 9 ? `Ctrl+Shift+${i + 1}` : undefined, onClick: () => run(r.data, hs) })),
    ...(list.length ? [{ separator: true }] : [{ header: true, label: "Several actions in one click" }]),
    { label: list.length ? "Edit quick steps..." : "Make a quick step...", onClick: () => app.openDialog("quickSteps") },
  ];
  return { list, run, menu };
}

const describe = (app: ReturnType<typeof useApp>, s: Step) => {
  const l = KINDS.find(([k]) => k === s.do)?.[1] || s.do;
  if (s.do === "tag") return `Tag ${app.tags.find((t) => t.key === s.value)?.name || "?"}`;
  if (s.do === "move") return `Move to ${app.folderName(Number(s.value)) || "?"}`;
  if (s.do === "forward") return `Forward${s.value ? ` to ${s.value}` : ""}`;
  return s.do === "reply" ? "Reply" : l;
};

export function QuickStepsDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const { list } = useQuickSteps();
  const [edit, setEdit] = useState<{ id: number; data: QuickStep } | null>(null);
  const save = async (r: { id: number; data: QuickStep }) => { await api.saveRecord({ id: r.id, kind: "quickstep", parentId: 0, data: r.data }); await reloadShared("quickstep"); };
  const shift = async (i: number, by: number) => {
    const l = [...list]; const [x] = l.splice(i, 1); l.splice(i + by, 0, x);
    for (const [n, r] of l.entries()) if (r.data.order !== n) await api.saveRecord({ ...r, data: { ...r.data, order: n } });
    reloadShared("quickstep");
  };
  if (edit) {
    const d = edit.data;
    const set = (p: Partial<QuickStep>) => setEdit({ ...edit, data: { ...d, ...p } });
    const setStep = (i: number, p: Partial<Step>) => set({ steps: d.steps.map((s, n) => (n === i ? { ...s, ...p } : s)) });
    const ok = !!d.name.trim() && d.steps.length > 0 && d.steps.every((s) => (s.do !== "tag" && s.do !== "move") || !!s.value);
    return (
      <Dialog title={edit.id ? "Edit quick step" : "New quick step"} onClose={() => setEdit(null)} width={520}
        footer={<><button className="btn" onClick={() => setEdit(null)}>Cancel</button><button className="btn primary" disabled={!ok} onClick={async () => { await save(edit); setEdit(null); }}>Save</button></>}>
        <Field label="Name"><input autoFocus value={d.name} onChange={(e) => set({ name: e.target.value })} /></Field>
        <div className="qs-steps">
          <AnimatePresence initial={false}>
            {d.steps.map((s, i) => (
              <motion.div key={i} layout className="qs-step" initial={{ opacity: 0, y: -8 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={SPRING}>
                <select aria-label="Action" value={s.do} onChange={(e) => setStep(i, { do: e.target.value as Do, value: undefined })}>{KINDS.map(([k, l]) => <option key={k} value={k}>{l}</option>)}</select>
                {s.do === "tag" && <select aria-label="Tag" value={s.value || ""} onChange={(e) => setStep(i, { value: e.target.value })}><option value="">Choose…</option>{app.tags.map((t) => <option key={t.key} value={t.key}>{t.name}</option>)}</select>}
                {s.do === "move" && <FolderPicker value={Number(s.value) || null} onChange={(id) => setStep(i, { value: String(id) })} allowNone />}
                {s.do === "reply" && <textarea aria-label="Text" rows={2} value={s.value || ""} placeholder="Text of the reply; you still press Send" onChange={(e) => setStep(i, { value: e.target.value })} />}
                {s.do === "forward" && <input aria-label="Address" type="email" value={s.value || ""} placeholder="name@example.com" onChange={(e) => setStep(i, { value: e.target.value })} />}
                <button className="icon-btn tiny" title="Remove" onClick={() => set({ steps: d.steps.filter((_, n) => n !== i) })}><X size={14} /></button>
              </motion.div>
            ))}
          </AnimatePresence>
          <button className="btn small" onClick={() => set({ steps: [...d.steps, { do: "read" }] })}><Plus size={13} /> Add an action</button>
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog title="Quick steps" onClose={onClose} width={520} footer={<><button className="btn" onClick={() => setEdit({ id: 0, data: { name: "", steps: [{ do: "read" }], order: list.length } })}><Plus size={14} /> New</button><button className="btn primary" onClick={onClose}>Done</button></>}>
      <p className="muted small">A quick step does several things to an email in one go. Run one from the toolbar, the right-click menu, or with Ctrl+Shift+1 to 9.</p>
      {list.map((r, i) => (
        <motion.div layout key={r.id} className="qs-row" transition={SPRING}>
          <Zap size={16} /><div className="qs-text"><b>{r.data.name}</b><span className="muted small">{r.data.steps.map((s) => describe(app, s)).join(", ")}</span></div>
          <button className="icon-btn tiny" title="Up" disabled={i === 0} onClick={() => shift(i, -1)}><ArrowUp size={14} /></button>
          <button className="icon-btn tiny" title="Down" disabled={i === list.length - 1} onClick={() => shift(i, 1)}><ArrowDown size={14} /></button>
          <button className="icon-btn tiny" title={`Edit ${r.data.name}`} onClick={() => setEdit({ id: r.id, data: r.data })}><Pencil size={14} /></button>
          <button className="icon-btn tiny" title={`Delete ${r.data.name}`} onClick={async () => { await api.deleteRecord(r.id); reloadShared("quickstep"); }}><Trash2 size={14} /></button>
        </motion.div>
      ))}
      {IDEAS.some((x) => !list.some((r) => r.data.name === x.name)) && <div className="qs-ideas"><span className="muted small">Ideas:</span>
        {IDEAS.filter((x) => !list.some((r) => r.data.name === x.name)).map((x) => <button key={x.name} className="word-chip" title={x.steps.map((s) => describe(app, s)).join(", ")} onClick={() => save({ id: 0, data: { ...x, order: list.length } })}><Plus size={12} /> {x.name}</button>)}</div>}
    </Dialog>
  );
}
