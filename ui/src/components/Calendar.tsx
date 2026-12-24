import React, { useEffect, useMemo, useRef, useState } from "react";
import { CalendarDays, Cloud, CloudOff, CornerDownRight, Globe, Mail, List, RefreshCw, ChevronDown, ChevronLeft, ChevronRight, Plus, CalendarPlus, ListTodo, Bell, Trash2, Repeat, MapPin, Clock, CheckCircle2, Circle, Download, Upload, Search, AlignLeft, Copy, Pencil, Video } from "lucide-react";
import { api, Account, errText, Rec, Reminder } from "../api";
import { listen } from "@tauri-apps/api/event";
import { useApp } from "../store";
import { DAY, EventData, expandEvents, fmtTime, fromLocalInput, monthGrid, Occurrence, htmlToText, pickFile, sameDay, startOfDay, toLocalInput, usePhone, weekNumber } from "../util";
import { Dialog, Field, Toggle } from "./Dialog";
import { menuAt, showMenu } from "./Menu";
import { Chip, EmptyState, Fab, PhoneTopBar, SPRING } from "./Phone";
import { motion } from "motion/react";
import { repeatText, RepeatFields, restOfRule, Scope, ScopeDialog } from "./Repeat";

export interface CalData { name: string; color: string; visible: boolean; readOnly?: boolean; sync?: { accountId?: number; provider: string; url?: string; last?: number; tasks?: boolean; events?: boolean } }
export interface TaskData { title: string; due: number | null; start?: number | null; priority: number; percent: number; completed: boolean; completedAt?: number | null; description: string; category?: string; uid?: string; parentUid?: string }
/** the email an event or a task was made from */
export interface FromMail { mid: string; subject: string }

export function useCalData() {
  const app = useApp();
  const [cals, setCals] = useState<Rec<CalData>[]>([]);
  const [events, setEvents] = useState<Rec<EventData>[]>([]);
  const [tasks, setTasks] = useState<Rec<TaskData>[]>([]);
  const load = async () => {
    const [c, e, t] = await Promise.all([api.records<CalData>("calendar"), api.records<EventData>("event"), api.records<TaskData>("task")]);
    setCals(c); setEvents(e); setTasks(t);
  };
  useEffect(() => { load(); }, [app.dataVersion]);
  // a synced calendar (Google, Outlook) brought in changes from the server
  useEffect(() => {
    let off: (() => void) | undefined;
    listen("calendar-changed", () => load()).then((f) => { off = f; }).catch(() => {});
    return () => off?.();
  }, []);
  const visible = new Set(cals.filter((c) => c.data.visible).map((c) => c.id));
  return { cals, events: events.filter((e) => visible.has(e.parentId) || !cals.length), allEvents: events, tasks: tasks.filter((t) => visible.has(t.parentId)), allTasks: tasks, load };
}

const calColor = (cals: Rec<CalData>[], id: number) => cals.find((c) => c.id === id)?.data.color || "#0e9f9a";

export function MiniMonth({ date, onPick, marks, weekStart }: { date: Date; onPick: (d: Date) => void; marks?: Set<number>; weekStart: number }) {
  const [cursor, setCursor] = useState(new Date(date.getFullYear(), date.getMonth(), 1));
  useEffect(() => setCursor(new Date(date.getFullYear(), date.getMonth(), 1)), [date.getFullYear(), date.getMonth()]);
  const days = monthGrid(cursor.getFullYear(), cursor.getMonth(), weekStart);
  const names = Array.from({ length: 7 }, (_, i) => new Date(2023, 0, 1 + ((i + weekStart) % 7)).toLocaleDateString(undefined, { weekday: "narrow" }));
  const today = new Date();
  return (
    <div className="mini-month">
      <div className="mm-head">
        <button className="icon-btn tiny" onClick={() => setCursor(new Date(cursor.getFullYear(), cursor.getMonth() - 1, 1))}><ChevronLeft size={14} /></button>
        <span>{cursor.toLocaleDateString(undefined, { month: "long", year: "numeric" })}</span>
        <button className="icon-btn tiny" onClick={() => setCursor(new Date(cursor.getFullYear(), cursor.getMonth() + 1, 1))}><ChevronRight size={14} /></button>
      </div>
      <div className="mm-grid">
        {names.map((n, i) => <span key={i} className="mm-dow">{n}</span>)}
        {days.map((d) => (
          <span key={d.getTime()} onClick={() => onPick(d)}
            className={"mm-day" + (d.getMonth() !== cursor.getMonth() ? " other" : "") + (sameDay(d, today) ? " today" : "") + (sameDay(d, date) ? " sel" : "") + (marks?.has(startOfDay(d).getTime()) ? " mark" : "")}>
            {d.getDate()}
          </span>
        ))}
      </div>
    </div>
  );
}

/** The email behind an event or task: opens it, wherever it is now. */
function MailLink({ mail, onGo }: { mail?: FromMail; onGo: () => void }) {
  const app = useApp();
  if (!mail?.mid) return null;
  return <button className="link-btn mail-link" onClick={async () => {
    const at = await api.findMessage(mail.mid).catch(() => null);
    if (!at) { app.toast("That email isn't in Tamurt any more.", "error"); return; }
    onGo(); app.focusMessage(at[0], at[1]);
  }}><Mail size={14} /> <span className="ellipsis">{mail.subject || "Open the email"}</span></button>;
}

/** `event.day`: which day of a repeating event was opened. */
export function EventDialog({ event, onClose }: { event: Rec<Partial<EventData>> & { day?: Occurrence }; onClose: () => void }) {
  const app = useApp();
  const [cals, setCals] = useState<Rec<CalData>[]>([]);
  useEffect(() => { api.records<CalData>("calendar").then(setCals); }, []);
  const defLen = app.setting<number>("cal.defaultLength") * 60_000;
  const now = Date.now();
  const day = event.day?.repeats ? event.day : undefined;
  const start0 = day?.start ?? event.data.start ?? Math.ceil(now / 1800_000) * 1800_000;
  const first = useMemo<EventData>(() => ({
    title: "", location: "", allDay: false, repeat: "none", rrule: "", repeatUntil: null,
    reminder: app.setting<number>("cal.defaultReminder"), description: "", status: "confirmed", category: "", ...event.data, start: start0, end: day?.end ?? event.data.end ?? start0 + defLen,
  } as EventData), []); // eslint-disable-line react-hooks/exhaustive-deps
  const [was, setWas] = useState(first);
  const [d, setD] = useState<EventData>(first);
  const [cal, setCal] = useState(event.parentId || 0);
  const [ask, setAsk] = useState<"Change" | "Delete" | null>(null);
  const [master, setMaster] = useState<EventData | null>(null);
  const [busy, setBusy] = useState(false);
  // a day that Google or Outlook spread out, or one that was changed: how the whole event repeats is asked for
  const [rule, setRule] = useState<"known" | "asking" | "unknown">(!day || (event.data.repeat && event.data.repeat !== "none") ? "known" : "asking");
  useEffect(() => {
    if (rule !== "asking") return;
    const got = (m: EventData) => { setMaster(m); const r = { repeat: m.repeat, rrule: m.rrule || "", repeatUntil: m.repeatUntil ?? null }; setWas((x) => ({ ...x, ...r })); setD((x) => ({ ...x, ...r })); setRule("known"); };
    (event.data.partOf != null ? api.records<EventData>("event").then((l) => l.find((e) => e.id === event.data.partOf)!.data) : api.seriesMaster(event.id)).then(got).catch(() => setRule("unknown"));
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  // a new event goes to a synced calendar when there is one, so it reaches the phone too
  const usable = cals.filter((c) => (!c.data.readOnly && c.data.sync?.events !== false) || c.id === event.parentId);
  useEffect(() => { if (!cal && cals.length) setCal(usable.find((c) => c.data.sync)?.id || usable[0]?.id || cals[0].id); }, [cals]);
  const locked = !!event.id && !!cals.find((c) => c.id === event.parentId)?.data.readOnly;
  const ruleChanged = (["repeat", "rrule", "repeatUntil"] as const).some((k) => (d[k] || "") !== (was[k] || ""));
  const done = (text: string) => { app.invalidate(); app.toast(text, "ok"); onClose(); };
  const ready = () => ({ ...d, end: d.end <= d.start ? d.start + (d.allDay ? DAY : defLen) : d.end });
  const save = async () => {
    if (!d.title.trim()) { app.toast("Please give the event a title", "error"); return; }
    if (day && cal === event.parentId) { setAsk("Change"); return; }
    await api.saveRecord({ id: event.id, kind: "event", parentId: cal, data: ready() });
    done("Event saved");
  };
  const remove = async () => {
    if (day) { setAsk("Delete"); return; }
    await api.deleteRecord(event.id);
    app.invalidate(); onClose();
  };
  const apply = async (scope: Scope) => {
    setBusy(true);
    try {
      const x = ready();
      const plan = event.data.series ? was.start : day!.plan;
      const whole = master || ({ ...was, start: event.data.start! } as EventData);
      const data = ask === "Delete" ? null : scope === "later" && !ruleChanged ? { ...x, rrule: restOfRule(whole, plan) } : x;
      await api.changeSeries(event.id, plan, scope, data);
      done(ask === "Delete" ? "Deleted" : "Event saved");
    } catch (e) { app.toast(errText(e), "error"); setAsk(null); } finally { setBusy(false); }
  };
  if (ask) return <ScopeDialog verb={ask} title={d.title || "Event"} first={!event.data.series && !event.data.partOf && day!.plan <= (event.data.start || 0)} ruleChanged={ask === "Change" && ruleChanged} onPick={busy ? () => {} : apply} onClose={() => setAsk(null)} />;
  const up = (p: Partial<EventData>) => setD((x) => ({ ...x, ...p }));
  return (
    <Dialog title={locked ? "Event" : event.id ? "Edit Event" : "New Event"} onClose={onClose} width={560}
      footer={locked ? <><span className="muted small grow">This calendar can only be read.</span><button className="btn primary" onClick={onClose}>Close</button></> : <>
        {event.id ? <button className="btn danger" onClick={remove}><Trash2 size={14} /> Delete</button> : null}
        <div className="grow" />
        <button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn primary" onClick={save}>Save and Close</button>
      </>}>
      <fieldset className="plain-set" disabled={locked}>
      <Field label="Title"><input autoFocus={!locked} value={d.title} onChange={(e) => up({ title: e.target.value })} onKeyDown={(e) => e.key === "Enter" && save()} dir="auto" /></Field>
      <Field label="Location"><input value={d.location} onChange={(e) => up({ location: e.target.value })} dir="auto" /></Field>
      <Field label="Calendar">
        <select value={cal} disabled={!!event.data.partOf || !!event.data.series} onChange={(e) => setCal(Number(e.target.value))}>{(locked ? cals : usable).map((c) => <option key={c.id} value={c.id}>{c.data.name}</option>)}</select>
      </Field>
      <Toggle checked={d.allDay} onChange={(v) => up({ allDay: v, start: v ? startOfDay(d.start).getTime() : d.start, end: v ? startOfDay(d.start).getTime() + DAY : d.start + defLen })} label="All day event" />
      <div className="row2">
        <Field label="Start"><input type={d.allDay ? "date" : "datetime-local"} value={toLocalInput(d.start, !d.allDay)} onChange={(e) => { const s = fromLocalInput(e.target.value); if (s) up({ start: s, end: s + (d.end - d.start) }); }} /></Field>
        <Field label="End"><input type={d.allDay ? "date" : "datetime-local"} value={toLocalInput(d.allDay ? d.end - DAY : d.end, !d.allDay)} onChange={(e) => { const s = fromLocalInput(e.target.value); if (s) up({ end: s + (d.allDay ? DAY : 0) }); }} /></Field>
      </div>
      {rule === "known" ? <RepeatFields d={d} set={up} weekStart={app.setting<number>("cal.weekStart")} />
        : <p className="muted small"><Repeat size={13} /> {rule === "asking" ? "This event repeats. Asking the server how..." : "This event repeats. Go online to see or change how."}</p>}
      <Field label="Reminder">
        <select value={d.reminder ?? -1} onChange={(e) => up({ reminder: Number(e.target.value) < 0 ? null : Number(e.target.value) })}>
          <option value={-1}>No reminder</option><option value={0}>At start time</option>
          {[...new Set([5, 10, 15, 30, 60, 120, 1440, 2880, 10080, ...(d.reminder ? [d.reminder] : [])])].sort((a, b) => a - b).map((m) => <option key={m} value={m}>{m % 1440 === 0 ? `${m / 1440} day${m > 1440 ? "s" : ""}` : m % 60 === 0 ? `${m / 60} hour${m > 60 ? "s" : ""}` : `${m} minutes`} before</option>)}
        </select>
      </Field>
      <Field label="Description"><textarea rows={4} value={d.description} onChange={(e) => up({ description: e.target.value })} dir="auto" /></Field>
      </fieldset>
      <MailLink mail={(event.data as any).mail} onGo={onClose} />
    </Dialog>
  );
}

const MEETINGS = /^https:\/\/(?:[\w-]+\.)*(?:zoom\.us|zoom\.com|meet\.google\.com|teams\.microsoft\.com|teams\.live\.com|webex\.com|whereby\.com|meet\.jit\.si|gotomeeting\.com|bigbluebutton\.org)\/\S/i;
/** The page of an online meeting in an event's place or text (src/remind.rs knows the same services). */
export const joinLink = (d: Pick<EventData, "location" | "description">) => (`${d.location || ""} ${d.description || ""}`.replace(/&amp;/g, "&").match(/https:\/\/[^\s"'<>\\)]+/g) || []).map((u) => u.replace(/[.,;]+$/, "")).find((u) => MEETINGS.test(u)) || "";

/** Plain text whose web addresses can be clicked. */
export function Linked({ text }: { text: string }) {
  const app = useApp();
  const parts = text.split(/(https?:\/\/[^\s"'<>]+)/g);
  return <>{parts.map((p, i) => {
    if (i % 2 === 0) return p;
    const url = p.replace(/[.,;:!?)\]]+$/, "");
    return <React.Fragment key={i}><button className="link-btn text-link" title={url} onClick={() => api.openExternal(url).catch((e) => app.toast(errText(e), "error"))}>{url.replace(/^https?:\/\/(www\.)?/, "")}</button>{p.slice(url.length)}</React.Fragment>;
  })}</>;
}

/** The new copy of a deleted record: the servers know the old ids as deleted. */
const again = <T extends Record<string, any>>(data: T) => { const { uid, remoteId, remoteList, partOf, origStart, series, skip, ...rest } = data as any; return { ...rest, uid: crypto.randomUUID() }; };

/** An event to read: when, where, what, and the button to join. Editing is one step further. */
export function EventView({ event, onClose }: { event: Rec<EventData> & { day?: Occurrence }; onClose: () => void }) {
  const app = useApp();
  const [cals, setCals] = useState<Rec<CalData>[]>([]);
  useEffect(() => { api.records<CalData>("calendar").then(setCals); }, []);
  const d = event.data, start = event.day?.start ?? d.start, end = event.day?.end ?? d.end;
  const cal = cals.find((c) => c.id === event.parentId);
  const locked = !!cal?.data.readOnly;
  const join = joinLink(d);
  const day = (t: number) => new Date(t).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: new Date(t).getFullYear() === new Date().getFullYear() ? undefined : "numeric" });
  const last = d.allDay ? end - 1 : end;
  const when = d.allDay ? (sameDay(new Date(start), new Date(last)) ? `${day(start)}, all day` : `${day(start)} to ${day(last)}`)
    : sameDay(new Date(start), new Date(end)) ? `${day(start)}, ${fmtTime(start)} to ${fmtTime(end)}` : `${day(start)}, ${fmtTime(start)} to ${day(end)}, ${fmtTime(end)}`;
  const text = /<[a-z][^>]*>/i.test(d.description || "") ? htmlToText(d.description) : d.description || "";
  const edit = () => { onClose(); app.openDialog("event", { event }); };
  const remove = async () => {
    onClose();
    if (event.day?.repeats) { app.openDialog("scope", { occurrence: event.day }); return; }
    await api.deleteRecord(event.id);
    app.invalidate();
    app.toast("Event deleted", "info", { label: "Undo", run: async () => { await api.saveRecord({ id: 0, kind: "event", parentId: event.parentId, data: again(d) }); app.invalidate(); } });
  };
  const mins = d.reminder;
  return (
    <Dialog title={d.title || "Event"} onClose={onClose} width={500} className="sheet event-view"
      footer={<>
        {!locked && <button className="btn danger" title="Delete" onClick={remove}><Trash2 size={15} /> Delete</button>}
        <div className="grow" />
        {locked ? <button className="btn" onClick={onClose}>Close</button> : <button className="btn" onClick={edit}><Pencil size={15} /> Edit</button>}
        {join && <button className="btn primary" onClick={() => api.openExternal(join).catch((e) => app.toast(errText(e), "error"))}><Video size={16} /> Join</button>}
      </>}>
      <div className="ev-line"><Clock size={17} /><span>{when}{(d.repeat && d.repeat !== "none") && <small>{repeatText(d)}</small>}</span></div>
      {d.location && <div className="ev-line"><MapPin size={17} /><span dir="auto"><Linked text={d.location} /></span></div>}
      {mins != null && <div className="ev-line"><Bell size={17} /><span>{mins === 0 ? "Reminder when it starts" : `Reminder ${mins % 1440 === 0 ? `${mins / 1440} day${mins > 1440 ? "s" : ""}` : mins % 60 === 0 ? `${mins / 60} hour${mins > 60 ? "s" : ""}` : `${mins} minutes`} before`}</span></div>}
      {cal && <div className="ev-line"><CalendarDays size={17} /><span><i className="cal-swatch" style={{ background: cal.data.color }} /> {cal.data.name}{locked && <small>This calendar can only be read.</small>}</span></div>}
      {text.trim() && <div className="ev-line text"><AlignLeft size={17} /><span dir="auto"><Linked text={text.trim()} /></span></div>}
      <MailLink mail={(d as any).mail} onGo={onClose} />
    </Dialog>
  );
}

/** Where a new task goes: a synced list when there is one. */
export const taskHome = (cals: Rec<CalData>[]) => { const ok = cals.filter((c) => !c.data.readOnly && c.data.sync?.tasks !== false); return (ok.find((c) => c.data.sync) || ok[0] || cals[0])?.id || 0; };

/** Sub-tasks point to their task's id, which older tasks don't have yet. */
async function withUid(t: Rec<TaskData>) {
  if (!t.data.uid) { t.data.uid = crypto.randomUUID(); await api.saveRecord(t); }
  return t.data.uid;
}

/** Deletes a task with its sub-tasks; Undo makes them again. */
async function deleteTask(app: ReturnType<typeof useApp>, t: Rec<TaskData>, kids: Rec<TaskData>[]) {
  for (const k of kids) await api.deleteRecord(k.id);
  await api.deleteRecord(t.id);
  app.toast(kids.length ? `Task deleted, with ${kids.length} sub-task${kids.length === 1 ? "" : "s"}` : "Task deleted", "info", { label: "Undo", run: async () => {
    const top = again(t.data);
    await api.saveRecord({ id: 0, kind: "task", parentId: t.parentId, data: top });
    for (const k of kids) await api.saveRecord({ id: 0, kind: "task", parentId: k.parentId, data: { ...again(k.data), parentUid: top.uid } });
    app.invalidate();
  } });
}

export function TaskDialog({ task, onClose }: { task: Rec<Partial<TaskData>> & { partOf?: number }; onClose: () => void }) {
  const app = useApp();
  const [cals, setCals] = useState<Rec<CalData>[]>([]);
  useEffect(() => { api.records<CalData>("calendar").then(setCals); }, []);
  const [d, setD] = useState<TaskData>({ title: "", due: null, start: null, priority: 5, percent: 0, completed: false, description: "", ...task.data } as TaskData);
  const [cal, setCal] = useState(task.parentId || 0);
  const [all, setAll] = useState<Rec<TaskData>[]>([]);
  // the task it belongs to, by its record: its id changes when Google or Microsoft get it
  const [partOf, setPartOf] = useState(task.partOf || 0);
  useEffect(() => { api.records<TaskData>("task").then((l) => { setAll(l); if (d.parentUid) setPartOf((p) => p || l.find((t) => t.data.uid === d.parentUid)?.id || 0); }); }, []);
  // a task with sub-tasks stays on top: one level is what Google and Microsoft have too
  const hasKids = !!d.uid && all.some((t) => t.data.parentUid === d.uid);
  const parents = all.filter((t) => t.parentId === cal && t.id !== task.id && !t.data.parentUid && (!t.data.completed || t.id === partOf));
  // a new task goes to a synced account (Google Tasks, Microsoft To Do) when there is one
  useEffect(() => { if (!cal && cals.length) setCal(taskHome(cals)); }, [cals]);
  const save = async () => {
    if (!d.title.trim()) { app.toast("Please give the task a title", "error"); return; }
    const parent = partOf ? (await api.records<TaskData>("task")).find((t) => t.id === partOf) : undefined;
    const parentUid = parent ? await withUid(parent) : "";
    await api.saveRecord({ id: task.id, kind: "task", parentId: cal, data: { ...d, parentUid, completed: d.percent >= 100 || d.completed, completedAt: d.completed ? d.completedAt || Date.now() : null } });
    app.invalidate();
    onClose();
  };
  return (
    <Dialog title={task.id ? "Edit Task" : "New Task"} onClose={onClose} width={520}
      footer={<>
        {task.id ? <button className="btn danger" onClick={async () => { onClose(); await deleteTask(app, task as Rec<TaskData>, all.filter((t) => d.uid && t.data.parentUid === d.uid)); app.invalidate(); }}><Trash2 size={14} /> Delete</button> : null}
        <div className="grow" />
        <button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn primary" onClick={save}>Save and Close</button>
      </>}>
      <Field label="Title"><input autoFocus dir="auto" value={d.title} onChange={(e) => setD({ ...d, title: e.target.value })} onKeyDown={(e) => { if (e.key === "Enter" && !e.nativeEvent.isComposing) save(); }} /></Field>
      <Field label="Calendar"><select value={cal} disabled={hasKids} onChange={(e) => { setCal(Number(e.target.value)); setPartOf(0); }}>{cals.filter((c) => (!c.data.readOnly && c.data.sync?.tasks !== false) || c.id === cal).map((c) => <option key={c.id} value={c.id}>{c.data.name}</option>)}</select></Field>
      {!hasKids && parents.length > 0 && <Field label="Part of"><select aria-label="Part of" value={parents.some((t) => t.id === partOf) ? partOf : 0} onChange={(e) => setPartOf(Number(e.target.value))}><option value={0}>Nothing: a task of its own</option>{parents.map((t) => <option key={t.id} value={t.id}>{t.data.title}</option>)}</select></Field>}
      <div className="row2">
        <Field label="Start"><input type="datetime-local" value={d.start ? toLocalInput(d.start) : ""} onChange={(e) => setD({ ...d, start: e.target.value ? fromLocalInput(e.target.value) : null })} /></Field>
        <Field label="Due"><input type="datetime-local" value={d.due ? toLocalInput(d.due) : ""} onChange={(e) => setD({ ...d, due: e.target.value ? fromLocalInput(e.target.value) : null })} /></Field>
      </div>
      <div className="row2">
        <Field label="Priority"><select value={d.priority} onChange={(e) => setD({ ...d, priority: Number(e.target.value) })}><option value={1}>High</option><option value={5}>Normal</option><option value={9}>Low</option></select></Field>
        <Field label="% complete"><input type="number" min={0} max={100} step={10} value={d.percent} onChange={(e) => { const p = Math.max(0, Math.min(100, Number(e.target.value))); setD({ ...d, percent: p, completed: p >= 100 }); }} /></Field>
      </div>
      <Toggle checked={d.completed} onChange={(v) => setD({ ...d, completed: v, percent: v ? 100 : Math.min(d.percent, 90) })} label="Completed" />
      <Field label="Description"><textarea rows={4} value={d.description} onChange={(e) => setD({ ...d, description: e.target.value })} dir="auto" /></Field>
      <MailLink mail={(task.data as any).mail} onGo={onClose} />
    </Dialog>
  );
}

/** Turns on two-way sync with the calendars of Google and Outlook accounts. */
export function CalendarSyncPanel({ compact, onChange }: { compact?: boolean; onChange?: () => void }) {
  const app = useApp();
  const [busy, setBusy] = useState<number | "all" | null>(null);
  const can = app.accounts.filter((a) => a.oauthProvider === "google" || a.oauthProvider === "microsoft");
  const dav = app.davAccounts;
  const on = async (id: number) => {
    setBusy(id);
    try { app.toast(await api.calendarSyncOn(id), "ok"); await app.refresh(); onChange?.(); } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(null); }
  };
  const off = async (id: number) => { await api.calendarSyncOff(id); await app.refresh(); onChange?.(); };
  const now = async () => {
    setBusy("all");
    try { const errs = await api.calendarSyncNow(); errs.forEach((e) => app.toast(e, "error")); if (!errs.length) app.toast("Calendars, contacts and tasks are up to date", "ok"); onChange?.(); } finally { setBusy(null); }
  };
  const synced = can.filter((a) => a.calendarSync);
  const left = can.filter((a) => !a.calendarSync);
  return (
    <div className={"cal-sync" + (compact ? " compact" : "")}>
      {!compact && synced.map((a) => (
        <div key={a.id} className="cal-sync-row">
          <Cloud size={16} className="ok-icon" />
          <span className="grow ellipsis">{a.email}<span className="muted small"> · calendar, contacts and tasks synced</span></span>
          <button className="btn small" onClick={() => off(a.id)}>Stop syncing</button>
        </div>
      ))}
      {left.map((a) => (
        <div key={a.id} className="cal-sync-row">
          {!compact && <CloudOff size={16} className="muted" />}
          {compact
            ? <button className="link-btn" disabled={busy !== null} onClick={() => on(a.id)}><Cloud size={13} /> {busy === a.id ? "Waiting for the browser..." : `Sync ${a.email}`}</button>
            : <><span className="grow ellipsis">{a.email}</span><button className="btn small primary" disabled={busy !== null} onClick={() => on(a.id)}>{busy === a.id ? "Waiting for the browser..." : "Sync"}</button></>}
        </div>
      ))}
      {!compact && dav.map((a) => (
        <div key={a.id} className="cal-sync-row">
          <Cloud size={16} className="ok-icon" />
          <span className="grow ellipsis">{a.name}<span className="muted small"> · {a.inHost.replace(/^https?:\/\//, "").split("/")[0]}</span></span>
          <button className="btn small" onClick={() => app.openDialog("davChange", { account: a })}>Change</button>
          <button className="btn small" onClick={() => app.openDialog("confirm", { title: "Stop syncing", okLabel: "Remove", text: `Take ${a.name} out of Tamurt? Its calendars, tasks and contacts stay on the server.`, onOk: async () => { await off(a.id); app.invalidate(); } })}>Remove</button>
        </div>
      ))}
      {!compact && <div className="btn-row"><button className="btn small" onClick={() => app.openDialog("dav")}><Plus size={13} /> iCloud, Nextcloud, Fastmail and others</button><button className="btn small" onClick={() => app.openDialog("webCalendar")}><Globe size={13} /> Web calendar</button></div>}
      {(synced.length > 0 || dav.length > 0) && (
        <button className={compact ? "link-btn" : "btn small"} disabled={busy !== null} onClick={now}><RefreshCw size={13} className={busy === "all" ? "spin" : ""} /> Sync now</button>
      )}
    </div>
  );
}

function CalendarSidebar({ cals, date, setDate, reload, events }: { cals: Rec<CalData>[]; date: Date; setDate: (d: Date) => void; reload: () => void; events: Occurrence[] }) {
  const app = useApp();
  const marks = useMemo(() => new Set(events.map((o) => startOfDay(o.start).getTime())), [events]);
  const stopItem = (c: Rec<CalData>) => {
    const y = c.data.sync!, web = !!y.url, account = app.davAccounts.find((a) => a.id === y.accountId);
    const ask = web ? { title: "Unsubscribe", okLabel: "Unsubscribe", text: `Take ${c.data.name} out of Tamurt? You can subscribe again with its address.` }
      : { title: "Stop syncing", okLabel: "Stop syncing", text: account ? `Take every calendar and address book of ${account.name} out of Tamurt? They stay on the server.` : `Remove ${c.data.name} from Tamurt? Its events stay in the account's own calendar.` };
    return { label: web ? "Unsubscribe..." : "Stop syncing this calendar", onClick: () => app.openDialog("confirm", { ...ask, onOk: async () => {
      if (web) await api.deleteRecord(c.id); else { await api.calendarSyncOff(y.accountId!); await app.refresh(); }
      app.invalidate(); reload();
    } }) };
  };
  return (
    <aside className="cal-side">
      <MiniMonth date={date} onPick={setDate} marks={marks} weekStart={app.setting("cal.weekStart")} />
      <div className="cal-list-head">
        <span>Calendars</span>
        <button className="icon-btn tiny" title="New Calendar" aria-label="Add a calendar" onClick={(e) => menuAt(e.currentTarget, [{ label: "New calendar...", onClick: () => app.openDialog("prompt", { title: "New Calendar", label: "Name", okLabel: "Create", onOk: async (n: string) => {
          const colors = ["#2f6fd6", "#8a4fd1", "#c2410c", "#2e9e4f", "#b4237a"];
          await api.saveRecord({ id: 0, kind: "calendar", parentId: 0, data: { name: n, color: colors[cals.length % colors.length], visible: true } });
          reload();
        } }) },
        { label: "iCloud, Nextcloud, Fastmail and others...", onClick: () => app.openDialog("dav") },
        { label: "Web calendar (.ics address)...", onClick: () => app.openDialog("webCalendar") }])}><Plus size={14} /></button>
      </div>
      {cals.map((c) => (
        <label key={c.id} className="cal-item" onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, [
          { label: "Rename...", onClick: () => app.openDialog("prompt", { title: "Rename Calendar", label: "Name", initial: c.data.name, onOk: async (n: string) => { await api.saveRecord({ ...c, data: { ...c.data, name: n } }); reload(); } }) },
          { label: "Change Color", submenu: ["#0e9f9a", "#e07b00", "#2f6fd6", "#8a4fd1", "#c2410c", "#2e9e4f", "#b4237a", "#5b6b7f"].map((col) => ({ label: col, color: col, onClick: async () => { await api.saveRecord({ ...c, data: { ...c.data, color: col } }); reload(); } })) },
          { label: "Show Only This Calendar", onClick: async () => { for (const x of cals) await api.saveRecord({ ...x, data: { ...x.data, visible: x.id === c.id } }); reload(); } },
          ...(c.data.sync ? [] : cals.filter((x) => x.data.sync && !x.data.readOnly && x.data.sync.events !== false).map((x) => ({ label: `Move all events to ${x.data.name}`, onClick: () => app.openDialog("confirm", {
            title: "Move events", okLabel: "Move", text: `Move every event of "${c.data.name}" to ${x.data.name}? They will sync to that account's calendar.`,
            onOk: async () => { const evs = (await api.records<EventData>("event")).filter((e) => e.parentId === c.id); for (const e of evs) await api.saveRecord({ ...e, parentId: x.id }); app.toast(`${evs.length} event${evs.length === 1 ? "" : "s"} moved to ${x.data.name}`, "ok"); reload(); },
          }) }))),
          { label: "Export Calendar...", onClick: async () => { try { app.toast(`Exported to ${await api.exportCalendar(c.id)}`, "ok"); } catch (e) { app.toast(errText(e), "error"); } } },
          { separator: true },
          ...(c.data.sync ? [stopItem(c)] : []),
          { label: "Delete Calendar", disabled: cals.length < 2 || !!c.data.sync, onClick: () => app.openDialog("confirm", { title: "Delete Calendar", text: `Delete "${c.data.name}" with all of its events and tasks?`, danger: true, okLabel: "Delete", onOk: async () => { await api.deleteRecord(c.id); reload(); } }) },
        ]); }}>
          <input type="checkbox" checked={c.data.visible} onChange={async (e) => { await api.saveRecord({ ...c, data: { ...c.data, visible: e.target.checked } }); reload(); }} />
          <span className="cal-swatch" style={{ background: c.data.color }} />
          <span className="ellipsis">{c.data.name}</span>
          {c.data.sync && <span title={c.data.sync.url ? "A calendar on the web" : "Synced with the account's calendar"} className="cal-synced">{c.data.sync.url ? <Globe size={13} /> : <Cloud size={13} />}</span>}
        </label>
      ))}
      <CalendarSyncPanel compact onChange={reload} />
      <div className="cal-side-actions">
        <button className="link-btn" onClick={async () => {
          const files = await pickFile(".ics,text/calendar");
          const target = cals.find((c) => !c.data.readOnly);
          if (!files[0] || !target) return;
          try { const n = await api.importCalendar(target.id, await files[0].text()); app.toast(`Imported ${n} item${n === 1 ? "" : "s"} into ${target.data.name}`, "ok"); }
          catch (e) { app.toast(errText(e), "error"); }
          reload();
        }}><Upload size={13} /> Import events (.ics)</button>
      </div>
    </aside>
  );
}

function layoutLanes(list: Occurrence[]) {
  const lanes: number[] = [];
  const out = new Map<string, { lane: number; lanes: number }>();
  const groups: Occurrence[][] = [];
  let cur: Occurrence[] = [];
  let curEnd = 0;
  for (const o of [...list].sort((a, b) => a.start - b.start)) {
    if (cur.length && o.start >= curEnd) { groups.push(cur); cur = []; curEnd = 0; }
    cur.push(o);
    curEnd = Math.max(curEnd, o.end);
  }
  if (cur.length) groups.push(cur);
  for (const g of groups) {
    lanes.length = 0;
    const assigned: [Occurrence, number][] = [];
    for (const o of g) {
      let l = lanes.findIndex((end) => end <= o.start);
      if (l < 0) { l = lanes.length; lanes.push(o.end); } else lanes[l] = o.end;
      assigned.push([o, l]);
    }
    for (const [o, l] of assigned) out.set(o.key, { lane: l, lanes: lanes.length });
  }
  return out;
}

export function CalendarTab() {
  const app = useApp();
  const { cals, events, load } = useCalData();
  const [date, setDate] = useState(startOfDay(Date.now()));
  const phone = usePhone();
  const savedView = app.setting<string>("cal.view");
  // a phone shows a day (with the week above it) or the month; the desktop's choice stays as it is
  const phoneView = app.setting<string>("cal.phoneView") as "day" | "month" | "agenda";
  const setPhoneView = (v: "day" | "month" | "agenda") => app.setSetting("cal.phoneView", v);
  const view = phone ? phoneView : savedView;
  const mainRef = useRef<HTMLDivElement>(null);
  const slide = useRef(0);
  const [syncing, setSyncing] = useState(false);
  const weekStart = app.setting<number>("cal.weekStart");
  const [q, setQ] = useState("");
  const scroller = useRef<HTMLDivElement>(null);
  // the agenda grows as you scroll down
  const [agendaDays, setAgendaDays] = useState(45);
  useEffect(() => setAgendaDays(45), [date, view]);

  const range = useMemo(() => {
    if (view === "day") return { from: date.getTime(), days: 1 };
    if (view === "week") {
      const shift = (date.getDay() - weekStart + 7) % 7;
      return { from: date.getTime() - shift * DAY, days: 7 };
    }
    if (view === "agenda") return { from: date.getTime(), days: agendaDays };
    if (view === "multiweek") {
      const shift = (date.getDay() - weekStart + 7) % 7;
      return { from: date.getTime() - shift * DAY, days: 28 };
    }
    const g = monthGrid(date.getFullYear(), date.getMonth(), weekStart);
    return { from: g[0].getTime(), days: 42 };
  }, [view, date, weekStart, agendaDays]);
  const dayList = Array.from({ length: range.days }, (_, i) => { const d = new Date(range.from); d.setDate(d.getDate() + i); return d; });
  const occ = useMemo(() => expandEvents(events, range.from - DAY, dayList[dayList.length - 1].getTime() + 2 * DAY), [events, range]);
  const qq = q.trim();
  const shownOcc = qq ? occ.filter((o) => `${o.data.title} ${o.data.location}`.toLowerCase().includes(qq.toLowerCase())) : occ;
  const monthOcc = useMemo(() => expandEvents(events, date.getTime() - 45 * DAY, date.getTime() + 45 * DAY), [events, date]);

  useEffect(() => {
    if (scroller.current) scroller.current.scrollTop = app.setting<number>("cal.dayStart") * 48;
  }, [view]);

  const step = (dir: number) => {
    slide.current = dir;
    const d = new Date(date);
    if (view === "day") d.setDate(d.getDate() + dir);
    else if (view === "week") d.setDate(d.getDate() + 7 * dir);
    else if (view === "multiweek") d.setDate(d.getDate() + 7 * dir);
    else if (view === "agenda") d.setDate(d.getDate() + 30 * dir);
    else d.setMonth(d.getMonth() + dir);
    setDate(startOfDay(d));
  };
  // phone: swipe the day or month sideways to go back and forth; it slides in from that side
  useEffect(() => {
    const el = mainRef.current?.querySelector(".cal-grid-host") as HTMLElement | null;
    if (!el || !slide.current) return;
    el.animate([{ transform: `translateX(${slide.current * 40}%)`, opacity: 0.3 }, { transform: "none", opacity: 1 }], { duration: 320, easing: "cubic-bezier(.2,0,0,1)" });
    slide.current = 0;
  }, [date, view]);
  const swipe = useRef({ x: 0, y: 0, on: false });
  const touchStart = (e: React.TouchEvent) => { swipe.current = { x: e.touches[0].clientX, y: e.touches[0].clientY, on: true }; };
  const touchEnd = (e: React.TouchEvent) => {
    const t = swipe.current; if (!t.on) return; t.on = false;
    const dx = e.changedTouches[0].clientX - t.x, dy = e.changedTouches[0].clientY - t.y;
    if (Math.abs(dx) > 70 && Math.abs(dy) < 50) step(dx < 0 ? 1 : -1);
  };
  const weekDays = (() => {
    const shift = (date.getDay() - weekStart + 7) % 7;
    return Array.from({ length: 7 }, (_, i) => { const d = new Date(date); d.setDate(d.getDate() - shift + i); return startOfDay(d); });
  })();
  const busyDays = useMemo(() => new Set(monthOcc.map((o) => startOfDay(o.start).getTime())), [monthOcc]);
  const goWeek = (dir: number) => { slide.current = dir; const d = new Date(date); d.setDate(d.getDate() + 7 * dir); setDate(startOfDay(d)); };
  const today = startOfDay(Date.now());
  const phoneHead = phone && (
    <div className="m3-cal-head">
      <PhoneTopBar
        title={<button className="m3-month" onClick={() => setPhoneView(view === "month" ? "day" : "month")}>
          {date.toLocaleDateString(undefined, { month: "long", year: date.getFullYear() === today.getFullYear() ? undefined : "numeric" })}
          <motion.span animate={{ rotate: view === "month" ? 180 : 0 }} transition={SPRING} style={{ display: "inline-flex" }}><ChevronDown size={20} /></motion.span>
        </button>}
        actions={<>
          {cals.some((c) => c.data.sync) && <button className="m3-icon" title="Sync calendars" onClick={async () => { setSyncing(true); try { const errs = await api.calendarSyncNow(); errs.forEach((e) => app.toast(e, "error")); await load(); } finally { setSyncing(false); } }}><RefreshCw size={20} className={syncing ? "spin" : ""} /></button>}
          <button className="m3-icon" title={view === "agenda" ? "Show as days" : "Show as a list"} onClick={() => setPhoneView(view === "agenda" ? "day" : "agenda")}>{view === "agenda" ? <CalendarDays size={21} /> : <List size={21} />}</button>
          <button className="m3-icon" title="Search events" onClick={() => setQ((x) => (x ? "" : " "))}><Search size={21} /></button>
          <button className="m3-icon m3-today" title="Today" onClick={() => { slide.current = date < today ? 1 : -1; setDate(today); }}><span>{today.getDate()}</span></button>
        </>}
      />
      {q !== "" && <div className="m3-pill-search typing slim"><span className="m3-icon"><Search size={18} /></span><input autoFocus placeholder="Search events" value={q.trimStart()} onChange={(e) => setQ(e.target.value || " ")} /></div>}
      {view === "day" && (
        <div className="m3-week" onTouchStart={(e) => { swipe.current = { x: e.touches[0].clientX, y: e.touches[0].clientY, on: true }; }}
          onTouchEnd={(e) => { const t = swipe.current; if (!t.on) return; t.on = false; const dx = e.changedTouches[0].clientX - t.x; if (Math.abs(dx) > 50) goWeek(dx < 0 ? 1 : -1); }}>
          {weekDays.map((d) => {
            const on = sameDay(d, date), isToday = sameDay(d, today);
            return (
              <button key={d.getTime()} className={"m3-day" + (on ? " on" : "") + (isToday ? " today" : "")} onClick={() => { slide.current = d > date ? 1 : -1; setDate(d); }}>
                <span className="m3-day-name">{d.toLocaleDateString(undefined, { weekday: "narrow" })}</span>
                <span className="m3-day-num">
                  {on && <motion.span layoutId="m3-day-sel" className="m3-day-sel" transition={SPRING} />}
                  <span>{d.getDate()}</span>
                </span>
                <i className={busyDays.has(d.getTime()) ? "dot" : ""} />
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
  const title = view === "agenda" ? `From ${date.toLocaleDateString(undefined, { day: "numeric", month: "short" })}` : view === "month" ? date.toLocaleDateString(undefined, { month: "long", year: "numeric" })
    : view === "day" ? date.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" })
    : `${dayList[0].toLocaleDateString(undefined, { day: "numeric", month: "short" })} - ${dayList[dayList.length - 1].toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" })}`;

  const openEvent = (o: Occurrence) => {
    const rec = events.find((e) => e.id === o.recId);
    if (rec) app.openDialog("eventView", { event: { ...rec, day: o } });
  };
  const editEvent = (o: Occurrence) => { const rec = events.find((e) => e.id === o.recId); if (rec) app.openDialog("event", { event: { ...rec, day: o } }); };
  const canChange = (o: Occurrence) => !cals.find((c) => c.id === o.calId)?.data.readOnly;
  const newAt = (t: number, allDay = false) => app.openDialog("event", { event: { id: 0, kind: "event", parentId: 0, data: { start: t, end: allDay ? t + DAY : t + app.setting<number>("cal.defaultLength") * 60_000, allDay } } });

  /** The time an event shows on one of its days: its start, its end on the last one, nothing in between. */
  const timeOn = (o: Occurrence, d?: Date) => {
    if (o.data.allDay) return "";
    if (!d || o.start >= d.getTime()) return fmtTime(o.start);
    return o.end <= d.getTime() + DAY ? `until ${fmtTime(o.end)}` : "";
  };
  const evChip = (o: Occurrence, d?: Date) => (
    <div key={o.key} className={"ev-chip" + (d && o.start < d.getTime() ? " goes-on" : "")} style={{ background: calColor(cals, o.calId) }} title={`${o.data.title}${o.data.location ? " - " + o.data.location : ""}`}
      onClick={(e) => { e.stopPropagation(); openEvent(o); }}
      onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); showMenu(e.clientX, e.clientY, [
        { label: canChange(o) ? "Edit..." : "Open...", onClick: () => (canChange(o) ? editEvent(o) : openEvent(o)) },
        { label: "Duplicate", onClick: async () => { const rec = events.find((x) => x.id === o.recId); if (rec) { const { uid, partOf, origStart, series, skip, ...data } = rec.data; await api.saveRecord({ ...rec, id: 0, parentId: canChange(o) ? rec.parentId : cals.find((c) => !c.data.readOnly)!.id, data: { ...data, title: data.title + " (copy)" } }); load(); } } },
        { label: "Move to Calendar", disabled: !canChange(o) || o.data.partOf != null || !!o.data.series, submenu: cals.filter((c) => !c.data.readOnly && c.data.sync?.events !== false).map((c) => ({ label: c.data.name, color: c.data.color, onClick: async () => { const rec = events.find((x) => x.id === o.recId); if (rec) { await api.saveRecord({ ...rec, parentId: c.id }); load(); } } })) },
        { separator: true },
        { label: o.repeats ? "Delete..." : "Delete", disabled: !canChange(o), onClick: async () => { if (o.repeats) app.openDialog("scope", { occurrence: o }); else { await api.deleteRecord(o.recId); load(); } } },
      ]); }}>
      {timeOn(o, d) && !(phone && view === "month") && <span className="ev-time">{timeOn(o, d)}</span>} <span className="ev-name" dir="auto">{o.data.title}</span>
      {o.repeats && <Repeat size={10} />}{o.data.reminder != null && <Bell size={10} />}
    </div>
  );

  const PX = 48; // per hour
  const timeGrid = (
    <div className="week-view">
      <div className="wv-head">
        <div className="wv-gutter">{app.setting("cal.weekNumbers") ? `W${weekNumber(dayList[0])}` : ""}</div>
        {dayList.map((d) => (
          <div key={d.getTime()} className={"wv-day-head" + (sameDay(d, Date.now()) ? " today" : "")} onClick={() => { setDate(d); app.setSetting("cal.view", "day"); }}>
            <span className="dow">{d.toLocaleDateString(undefined, { weekday: "short" })}</span> <span className="dnum">{d.getDate()}</span>
          </div>
        ))}
      </div>
      <div className="wv-allday">
        <div className="wv-gutter small muted">all day</div>
        {dayList.map((d) => (
          <div key={d.getTime()} className="wv-allday-cell" onDoubleClick={() => newAt(d.getTime(), true)}>
            {shownOcc.filter((o) => o.data.allDay && o.start < d.getTime() + DAY && o.end > d.getTime()).map((o) => evChip(o))}
          </div>
        ))}
      </div>
      <div className="wv-scroll" ref={scroller}>
        <div className="wv-grid" style={{ height: 24 * PX }}>
          <div className="wv-gutter hours">
            {Array.from({ length: 24 }, (_, h) => <div key={h} className="hour-label" style={{ top: h * PX }}>{new Date(2020, 0, 1, h).toLocaleTimeString(undefined, { hour: "numeric" })}</div>)}
          </div>
          {dayList.map((d) => {
            const dayOcc = shownOcc.filter((o) => !o.data.allDay && o.start < d.getTime() + DAY && o.end > d.getTime());
            const lanes = layoutLanes(dayOcc);
            const ds = app.setting<number>("cal.dayStart"), de = app.setting<number>("cal.dayEnd");
            return (
              <div key={d.getTime()} className={"wv-col" + (sameDay(d, Date.now()) ? " today" : "")}
                onDoubleClick={(e) => { const r = e.currentTarget.getBoundingClientRect(); const mins = Math.floor(((e.clientY - r.top) / PX) * 2) * 30; newAt(d.getTime() + mins * 60_000); }}>
                <div className="off-hours" style={{ top: 0, height: ds * PX }} />
                <div className="off-hours" style={{ top: de * PX, height: (24 - de) * PX }} />
                {Array.from({ length: 24 }, (_, h) => <div key={h} className="hour-line" style={{ top: h * PX }} />)}
                {sameDay(d, Date.now()) && <div className="now-line" style={{ top: ((Date.now() - d.getTime()) / 3600_000) * PX }} />}
                {dayOcc.map((o) => {
                  const s = Math.max(o.start, d.getTime()), e = Math.min(o.end, d.getTime() + DAY);
                  const L = lanes.get(o.key) || { lane: 0, lanes: 1 };
                  return (
                    <div key={o.key} className="ev-block" style={{
                      top: ((s - d.getTime()) / 3600_000) * PX, height: Math.max(18, ((e - s) / 3600_000) * PX - 2),
                      left: `${(L.lane / L.lanes) * 100}%`, width: `calc(${100 / L.lanes}% - 3px)`, background: calColor(cals, o.calId),
                    }} onClick={(ev) => { ev.stopPropagation(); openEvent(o); }} onDoubleClick={(ev) => ev.stopPropagation()} title={o.data.title}>
                      <div className="ev-title">{o.data.title}</div>
                      <div className="ev-meta">{fmtTime(o.start)} - {fmtTime(o.end)}{o.data.location && <> · <MapPin size={10} /> {o.data.location}</>}</div>
                    </div>
                  );
                })}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );

  const names = Array.from({ length: 7 }, (_, i) => new Date(2023, 0, 1 + ((i + weekStart) % 7)).toLocaleDateString(undefined, { weekday: phone ? "narrow" : "long" }));
  const monthView = (
    <div className="month-view">
      <div className="mv-head">{names.map((n, i) => <div key={i}>{n}</div>)}</div>
      <div className={"mv-grid" + (view === "multiweek" ? " four" : "")}>
        {dayList.map((d) => {
          const dayOcc = shownOcc.filter((o) => o.start < d.getTime() + DAY && o.end > d.getTime());
          return (
            <div key={d.getTime()} className={"mv-cell" + (view === "month" && d.getMonth() !== date.getMonth() ? " other" : "") + (sameDay(d, Date.now()) ? " today" : "") + (sameDay(d, date) ? " sel" : "")}
              onClick={() => { setDate(d); if (phone) { slide.current = 0; setPhoneView("day"); } }} onDoubleClick={() => newAt(d.getTime() + 9 * 3600_000)}>
              <div className="mv-date">{d.getDate() === 1 ? d.toLocaleDateString(undefined, { day: "numeric", month: "short" }) : d.getDate()}{app.setting("cal.weekNumbers") && d.getDay() === weekStart && <span className="wk">W{weekNumber(d)}</span>}</div>
              {dayOcc.slice(0, 4).map((o) => evChip(o, d))}
              {dayOcc.length > 4 && <div className="more muted small">+{dayOcc.length - 4} more</div>}
            </div>
          );
        })}
      </div>
    </div>
  );

  // a plain list of what is coming, day by day
  const agendaList = view === "agenda" ? dayList.map((d) => ({ d, items: shownOcc.filter((o) => o.start < d.getTime() + DAY && Math.max(o.end, o.start + 1) > d.getTime()) })).filter((x) => x.items.length) : [];
  const agenda = (
    <div className="agenda" onScroll={(e) => { const el = e.currentTarget; if (el.scrollHeight - el.scrollTop - el.clientHeight < 500 && agendaDays < 760) setAgendaDays((n) => n + 45); }}>
      {agendaList.map(({ d, items }, n) => (<React.Fragment key={d.getTime()}>
        {(n === 0 || agendaList[n - 1].d.getMonth() !== d.getMonth()) && <h3 className="ag-month">{d.toLocaleDateString(undefined, { month: "long", year: "numeric" })}</h3>}
        <section key={d.getTime()} className={"ag-day" + (sameDay(d, today) ? " today" : "")} aria-label={d.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" })}>
          <button className="ag-date" title="Show this day" onClick={() => { setDate(d); if (phone) setPhoneView("day"); else app.setSetting("cal.view", "day"); }}>
            <b>{d.getDate()}</b><span>{d.toLocaleDateString(undefined, { weekday: "short" })}</span>
          </button>
          <div className="ag-list">
            {items.map((o) => (
              <button key={o.key} className="ag-event" onClick={() => openEvent(o)} title={o.repeats && o.data.repeat !== "none" ? repeatText(o.data) : undefined}>
                <i style={{ background: calColor(cals, o.calId) }} />
                <span className="ag-time">{timeOn(o, d) || "All day"}</span>
                <span className="grow"><b dir="auto"><span className="ellipsis">{o.data.title}</span>{o.repeats && <Repeat size={12} />}</b>{(o.data.location || !o.data.allDay) && <small className="ellipsis">{[!o.data.allDay && o.end > o.start && o.start >= d.getTime() && `until ${sameDay(new Date(o.start), new Date(o.end)) ? "" : new Date(o.end).toLocaleDateString(undefined, { weekday: "short" }) + " "}${fmtTime(o.end)}`, o.data.location].filter(Boolean).join(" · ")}</small>}</span>
              </button>
            ))}
          </div>
        </section>
      </React.Fragment>))}
      {!agendaList.length && (phone ? <EmptyState title="Nothing planned" text={qq ? "No event has these words." : "The next weeks are free."} /> : <div className="empty-note">{qq ? "No event has these words." : "Nothing planned in the next weeks."}</div>)}
      {agendaList.length > 0 && agendaDays < 760 && <button className="link-btn ag-more" onClick={() => setAgendaDays((n) => n + 90)}>Show later days</button>}
    </div>
  );

  return (
    <div className="cal-tab">
      <CalendarSidebar cals={cals} date={date} setDate={setDate} reload={load} events={monthOcc} />
      <div className="cal-main" ref={mainRef}>
        {phoneHead}
        {phone && <Fab icon={<CalendarPlus size={22} />} label="New event" onClick={() => newAt(Math.max(date.getTime() + 9 * 3600_000, Math.ceil(Date.now() / 1800_000) * 1800_000))} />}
        <div className="cal-toolbar">
          <button className="btn primary" onClick={() => newAt(Math.max(date.getTime() + 9 * 3600_000, Math.ceil(Date.now() / 1800_000) * 1800_000))}><CalendarPlus size={15} /> New Event</button>
          <button className="btn btn-new-task" onClick={() => app.openDialog("task", { task: { id: 0, kind: "task", parentId: 0, data: {} } })}><ListTodo size={15} /> New Task</button>
          <span className="tb-sep" />
          <button className="btn" onClick={() => setDate(startOfDay(Date.now()))}>Today</button>
          <button className="icon-btn" onClick={() => step(-1)} title="Previous"><ChevronLeft size={17} /></button>
          <button className="icon-btn" onClick={() => step(1)} title="Next"><ChevronRight size={17} /></button>
          <h2 className="cal-title">{title}</h2>
          <div className="grow" />
          <div className="ab-search small"><Search size={13} /><input placeholder="Search events" value={q} onChange={(e) => setQ(e.target.value)} /></div>
          <div className="seg">
            {[["day", "Day"], ["week", "Week"], ["multiweek", "Multiweek"], ["month", "Month"], ["agenda", "Agenda"]].map(([k, l]) => (
              <button key={k} className={view === k ? "on" : ""} onClick={() => app.setSetting("cal.view", k)}>{l}</button>
            ))}
          </div>
        </div>
        <div className="cal-grid-host" onTouchStart={phone ? touchStart : undefined} onTouchEnd={phone ? touchEnd : undefined}>
          {view === "agenda" ? agenda : view === "month" || view === "multiweek" ? monthView : timeGrid}
        </div>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- tasks

export function TasksTab() {
  const app = useApp();
  const { cals, tasks, load } = useCalData();
  const [sel, setSel] = useState<number | null>(null);
  const [quick, setQuick] = useState("");
  const [q, setQ] = useState("");
  const [date, setDate] = useState(startOfDay(Date.now()));
  const filter = app.setting<string>("tasks.filter");
  const now = Date.now();
  const endToday = startOfDay(now).getTime() + DAY;
  const list = tasks.filter((t) => {
    const d = t.data;
    if (q.trim() && !d.title.toLowerCase().includes(q.trim().toLowerCase())) return false;
    switch (filter) {
      case "today": return !d.completed && (!d.due || d.due < endToday);
      case "next7": return !d.completed && d.due != null && d.due < endToday + 7 * DAY;
      case "notStarted": return !d.completed && d.percent === 0;
      case "overdue": return !d.completed && d.due != null && d.due < now;
      case "completed": return d.completed;
      case "notCompleted": return !d.completed;
      default: return true;
    }
  }).sort((a, b) => (a.data.completed === b.data.completed ? (a.data.due ?? Infinity) - (b.data.due ?? Infinity) : a.data.completed ? 1 : -1));
  // sub-tasks stand under their task, all of them, whatever the filter says about each
  const kidsOf = (t: Rec<TaskData>) => (t.data.uid ? tasks.filter((x) => x.data.parentUid === t.data.uid && x.parentId === t.parentId) : []);
  const [shut, setShut] = useState<Record<number, boolean>>({});
  const shownTop = new Map<number, Rec<TaskData>>();
  for (const t of list) { const top = (t.data.parentUid && tasks.find((x) => x.data.uid === t.data.parentUid && x.parentId === t.parentId)) || t; shownTop.set(top.id, top); }
  const rows = [...shownTop.values()].flatMap((t) => { const kids = kidsOf(t); return [{ t, kids, sub: false }, ...(shut[t.id] ? [] : [...kids].sort((a, b) => Number(a.data.completed) - Number(b.data.completed)).map((k) => ({ t: k, kids: [] as Rec<TaskData>[], sub: true })))]; });
  const addSub = async (t: Rec<TaskData>) => { app.openDialog("task", { task: { id: 0, kind: "task", parentId: t.parentId, partOf: t.id, data: {} } }); };
  const cur = tasks.find((t) => t.id === sel);
  const mark = (t: Rec<TaskData>, done: boolean) => api.saveRecord({ ...t, data: { ...t.data, completed: done, percent: done ? 100 : 0, completedAt: done ? Date.now() : null } });
  const toggleDone = async (t: Rec<TaskData>) => {
    const done = !t.data.completed, open = done ? kidsOf(t).filter((k) => !k.data.completed) : [];
    await mark(t, done);
    // a finished task has no open parts; Undo brings them back
    for (const k of open) await mark(k, true);
    if (open.length) app.toast(`Done, with its ${open.length} open sub-task${open.length === 1 ? "" : "s"}`, "ok", { label: "Undo", run: async () => { await mark(t, false); for (const k of open) await mark(k, false); load(); } });
    load();
  };
  const addQuick = async () => {
    if (!quick.trim() || !cals.length) return;
    await api.saveRecord({ id: 0, kind: "task", parentId: taskHome(cals), data: { title: quick.trim(), due: null, priority: 5, percent: 0, completed: false, description: "", uid: crypto.randomUUID() } });
    setQuick("");
    load();
  };
  const phone = usePhone();
  const newTask = () => app.openDialog("task", { task: { id: 0, kind: "task", parentId: 0, data: {} } });
  return (
    <div className="cal-tab tasks-tab">
      <CalendarSidebar cals={cals} date={date} setDate={setDate} reload={load} events={[]} />
      <div className="cal-main">
        {phone && (
          <>
            <PhoneTopBar title="Tasks" actions={<button className="m3-icon" title="Search tasks" onClick={() => setQ((x) => (x ? "" : " "))}><Search size={21} /></button>} />
            {q !== "" && <div className="m3-pill-search typing slim"><span className="m3-icon"><Search size={18} /></span><input autoFocus placeholder="Search tasks" value={q.trimStart()} onChange={(e) => setQ(e.target.value || " ")} /></div>}
            <div className="m3-chips">
              {([["notCompleted", "To do"], ["today", "Today"], ["next7", "Next 7 days"], ["overdue", "Overdue"], ["completed", "Done"], ["all", "All"]] as const).map(([k, l]) => (
                <Chip key={k} on={filter === k} onClick={() => app.setSetting("tasks.filter", k)}>{l}</Chip>
              ))}
            </div>
            <Fab icon={<Plus size={24} />} label="New task" onClick={newTask} />
          </>
        )}
        <div className="cal-toolbar">
          <button className="btn primary" onClick={() => app.openDialog("task", { task: { id: 0, kind: "task", parentId: 0, data: {} } })}><ListTodo size={15} /> New Task</button>
          <span className="tb-sep" />
          <select value={filter} onChange={(e) => app.setSetting("tasks.filter", e.target.value)}>
            <option value="all">All</option><option value="today">Today</option><option value="next7">Next seven days</option><option value="notStarted">Not started tasks</option>
            <option value="overdue">Overdue tasks</option><option value="completed">Completed tasks</option><option value="notCompleted">Incomplete tasks</option>
          </select>
          <div className="grow" />
          <div className="ab-search small"><Search size={13} /><input placeholder="Filter tasks" value={q} onChange={(e) => setQ(e.target.value)} /></div>
        </div>
        <div className="task-quick"><Plus size={15} /><input placeholder={phone ? "Add a task" : "Click here to add a new task"} value={quick} onChange={(e) => setQuick(e.target.value)} onKeyDown={(e) => e.key === "Enter" && addQuick()} /></div>
        <div className="task-table">
          <div className="task-row head"><span className="tc-done">Done</span><span className="tc-prio">!</span><span className="tc-title">Title</span><span className="tc-date">Due</span><span className="tc-pct">%</span><span className="tc-cal">Calendar</span></div>
          {rows.length === 0 && (phone ? <EmptyState title={filter === "completed" ? "Nothing done yet" : "All clear"} text={filter === "completed" ? undefined : "Add a task above, or tap New task."} /> : <div className="empty-note">No tasks here.</div>)}
          {rows.map(({ t, kids, sub }, i) => (
            <div key={t.id} className={"task-row" + (sub ? " sub" : "") + (sel === t.id && !phone ? " selected" : "") + (t.data.completed ? " done" : "") + (!t.data.completed && t.data.due && t.data.due < now ? " overdue" : "") + (phone && i < 16 ? " row-in" : "")}
              style={phone && i < 16 ? { animationDelay: `${i * 30}ms` } : undefined}
              onClick={() => (phone ? app.openDialog("task", { task: t }) : setSel(t.id))} onDoubleClick={() => app.openDialog("task", { task: t })}
              onContextMenu={(e) => { e.preventDefault(); setSel(t.id); showMenu(e.clientX, e.clientY, [
                { label: "Edit...", onClick: () => app.openDialog("task", { task: t }) },
                { label: t.data.completed ? "Mark Not Completed" : "Mark Completed", onClick: () => toggleDone(t) },
                ...(sub ? [] : [{ label: "Add Sub-Task...", onClick: () => addSub(t) }]),
                { label: "Priority", submenu: [[1, "High"], [5, "Normal"], [9, "Low"]].map(([p, l]) => ({ label: String(l), checked: t.data.priority === p, radio: true, onClick: async () => { await api.saveRecord({ ...t, data: { ...t.data, priority: Number(p) } }); load(); } })) },
                { label: "Progress", submenu: [0, 25, 50, 75, 100].map((p) => ({ label: `${p}%`, checked: t.data.percent === p, radio: true, onClick: async () => { await api.saveRecord({ ...t, data: { ...t.data, percent: p, completed: p === 100 } }); load(); } })) },
                { separator: true },
                { label: kids.length ? `Delete with ${kids.length} sub-task${kids.length === 1 ? "" : "s"}` : "Delete", onClick: async () => { await deleteTask(app, t, kids); setSel(null); load(); } },
              ]); }}>
              <motion.span className="tc-done" whileTap={{ scale: 0.7 }} onClick={(e) => { e.stopPropagation(); try { navigator.vibrate?.(8); } catch {} toggleDone(t); }}>
                {t.data.completed
                  ? <motion.span key="d" initial={{ scale: 0.3, rotate: -30 }} animate={{ scale: 1, rotate: 0 }} transition={SPRING} style={{ display: "inline-flex" }}><CheckCircle2 size={phone ? 24 : 16} className="ok-icon" /></motion.span>
                  : <Circle size={phone ? 24 : 16} />}
              </motion.span>
              <span className="tc-prio">{t.data.priority <= 3 ? "!" : t.data.priority >= 7 ? "↓" : ""}</span>
              <span className="tc-title ellipsis" dir="auto">{sub && <CornerDownRight size={14} className="sub-ic" />}{t.data.title}
                {kids.length > 0 && <button className="sub-count" aria-expanded={!shut[t.id]} title={shut[t.id] ? "Show sub-tasks" : "Hide sub-tasks"} onClick={(e) => { e.stopPropagation(); setShut((s) => ({ ...s, [t.id]: !s[t.id] })); }}>{kids.filter((k) => k.data.completed).length} of {kids.length} <ChevronDown size={12} style={{ transform: shut[t.id] ? "rotate(-90deg)" : undefined }} /></button>}</span>
              <span className="tc-date">{t.data.due ? new Date(t.data.due).toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : ""}</span>
              <span className="tc-pct"><span className="pct-bar"><span style={{ width: `${t.data.percent}%` }} /></span></span>
              <span className="tc-cal"><span className="cal-swatch" style={{ background: calColor(cals, t.parentId) }} /> {cals.find((c) => c.id === t.parentId)?.data.name}</span>
            </div>
          ))}
        </div>
        {cur && !phone && (
          <div className="task-detail">
            <h3>{cur.data.title}</h3>
            <div className="task-meta">
              <span><Clock size={13} /> Due: {cur.data.due ? new Date(cur.data.due).toLocaleString() : "no due date"}</span>
              <span>Priority: {cur.data.priority <= 3 ? "High" : cur.data.priority >= 7 ? "Low" : "Normal"}</span>
              <span>Status: {cur.data.completed ? `Completed${cur.data.completedAt ? " " + new Date(cur.data.completedAt).toLocaleDateString() : ""}` : cur.data.percent ? `In progress (${cur.data.percent}%)` : "Not started"}</span>
            </div>
            <p className="pre">{cur.data.description || <span className="muted">No description.</span>}</p>
            <div className="form-actions">
              <button className="btn" onClick={() => toggleDone(cur)}>{cur.data.completed ? "Mark Not Completed" : "Mark Completed"}</button>
              <button className="btn" onClick={() => app.openDialog("task", { task: cur })}>Edit</button>
              {!cur.data.parentUid && <button className="btn" onClick={() => addSub(cur)}><Plus size={14} /> Sub-task</button>}
              <button className="btn danger" onClick={async () => { await api.deleteRecord(cur.id); setSel(null); load(); }}><Trash2 size={14} /></button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- today pane

export function TodayPane() {
  const app = useApp();
  const { cals, events, tasks, load } = useCalData();
  const [date, setDate] = useState(startOfDay(Date.now()));
  const [quick, setQuick] = useState("");
  const occ = expandEvents(events, date.getTime(), date.getTime() + 6 * DAY);
  const groups: [string, Occurrence[]][] = [
    ["Today", occ.filter((o) => o.start < date.getTime() + DAY)],
    ["Tomorrow", occ.filter((o) => o.start >= date.getTime() + DAY && o.start < date.getTime() + 2 * DAY)],
    ["Upcoming (5 days)", occ.filter((o) => o.start >= date.getTime() + 2 * DAY)],
  ];
  const open = tasks.filter((t) => !t.data.completed).sort((a, b) => (a.data.due ?? Infinity) - (b.data.due ?? Infinity));
  return (
    <aside className="today-pane">
      <div className="tp-title">Today Pane</div>
      <MiniMonth date={date} onPick={setDate} weekStart={app.setting("cal.weekStart")} />
      <div className="tp-section">
        <div className="tp-head"><span>Events</span><button className="icon-btn tiny" title="New Event" onClick={() => app.openDialog("event", { event: { id: 0, kind: "event", parentId: 0, data: {} } })}><Plus size={13} /></button></div>
        {groups.map(([label, list]) => (
          <div key={label} className="tp-group">
            <div className="tp-group-label">{label}</div>
            {list.length === 0 && <div className="muted small tp-none">No events</div>}
            {list.map((o) => (
              <div key={o.key} className="tp-event" onClick={() => { const rec = events.find((e) => e.id === o.recId); if (rec) app.openDialog("eventView", { event: { ...rec, day: o } }); }}>
                <span className="cal-swatch" style={{ background: calColor(cals, o.calId) }} />
                <span className="tp-time">{o.data.allDay ? "all day" : label === "Upcoming (5 days)" ? new Date(o.start).toLocaleDateString(undefined, { weekday: "short" }) + " " + fmtTime(o.start) : fmtTime(o.start)}</span>
                <span className="ellipsis">{o.data.title}</span>
              </div>
            ))}
          </div>
        ))}
      </div>
      <div className="tp-section">
        <div className="tp-head"><span>Tasks</span></div>
        <div className="task-quick small"><Plus size={13} /><input placeholder="Add a task" value={quick} onChange={(e) => setQuick(e.target.value)} onKeyDown={async (e) => {
          if (e.key === "Enter" && quick.trim() && cals.length) { await api.saveRecord({ id: 0, kind: "task", parentId: taskHome(cals), data: { title: quick.trim(), due: null, priority: 5, percent: 0, completed: false, description: "" } }); setQuick(""); load(); }
        }} /></div>
        {open.slice(0, 12).map((t) => (
          <div key={t.id} className={"tp-task" + (t.data.due && t.data.due < Date.now() ? " overdue" : "")}>
            <span className="clickable" onClick={async () => { await api.saveRecord({ ...t, data: { ...t.data, completed: true, percent: 100, completedAt: Date.now() } }); load(); }}><Circle size={14} /></span>
            <span className="ellipsis" onDoubleClick={() => app.openDialog("task", { task: t })}>{t.data.title}</span>
          </div>
        ))}
      </div>
    </aside>
  );
}

// ---------------------------------------------------------------- reminders

/** Events that are about to start. Rust decides what is due and sends a notification with a sound
 *  (src/remind.rs); this shows the same reminders inside Tamurt, and answering one answers both. */
export function ReminderWatcher() {
  const app = useApp();
  const [alarms, setAlarms] = useState<Reminder[]>([]);
  useEffect(() => {
    if (!app.boot || app.boot.screenshot || app.own) return;
    const load = () => { api.remindersDue().then((r) => setAlarms(r || [])).catch(() => {}); };
    load();
    const off = listen("reminders", load);
    window.addEventListener("focus", load);
    return () => { off.then((f) => f()).catch(() => {}); window.removeEventListener("focus", load); };
  }, [app.boot, app.own, app.setting("cal.alarmPopups")]);
  const set = (list: Reminder[], until: number) => {
    const keys = list.map((x) => x.key);
    setAlarms((a) => a.filter((x) => !keys.includes(x.key)));
    api.remindersSet(keys, until).catch((e) => app.toast(errText(e), "error"));
  };
  const later = (list: Reminder[], mins: number) => set(list, Date.now() + mins * 60_000);
  if (!alarms.length || !app.setting<boolean>("cal.alarmPopups")) return null;
  const when = (o: Reminder) => {
    const d = new Date(o.start), today = d.toDateString() === new Date().toDateString();
    const day = today ? "Today" : d.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
    return o.allDay ? day : `${day}, ${d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`;
  };
  return (
    <Dialog title={alarms.length > 1 ? `${alarms.length} reminders` : "Reminder"} onClose={() => later(alarms, 5)} width={480} className="sheet alarms"
      footer={alarms.length > 1 ? <><button className="btn" onClick={() => later(alarms, 15)}>Snooze all 15 min</button><button className="btn primary" onClick={() => set(alarms, -1)}>Dismiss all</button></> : undefined}>
      {alarms.map((o) => (
        <div key={o.key} className="alarm-row">
          <Bell size={18} className="alarm-icon" />
          <div className="grow">
            <b>{o.title}</b>
            <div className="muted small">{when(o)}{o.location && !o.location.startsWith("http") && ` · ${o.location}`}</div>
          </div>
          <div className="alarm-do">
            {o.join && <button className="btn small primary" onClick={() => { api.openExternal(o.join).catch((e) => app.toast(errText(e), "error")); set([o], -1); }}><Video size={14} /> Join</button>}
            <button className="btn small" onClick={(e) => menuAt(e.currentTarget, [[5, "5 minutes"], [15, "15 minutes"], [60, "1 hour"], [1440, "1 day"]].map(([m, l]) => ({ label: `In ${l}`, onClick: () => later([o], m as number) })))}>Snooze</button>
            <button className="btn small" onClick={() => set([o], -1)}>Dismiss</button>
          </div>
        </div>
      ))}
    </Dialog>
  );
}

export { Download };

/** "Delete..." in the menu of a repeating event. */
export function DeleteDayDialog({ occurrence: o, onClose }: { occurrence: Occurrence; onClose: () => void }) {
  const app = useApp();
  const [busy, setBusy] = useState(false);
  return <ScopeDialog verb="Delete" title={o.data.title} first={!o.data.series && o.data.partOf == null && o.plan <= o.data.start} onClose={onClose} onPick={async (scope) => {
    if (busy) return;
    setBusy(true);
    try { await api.changeSeries(o.recId, o.plan, scope, null); app.invalidate(); app.toast("Deleted", "ok"); } catch (e) { app.toast(errText(e), "error"); }
    onClose();
  }} />;
}

/** A new name or password for a CalDAV account. */
export function DavChangeDialog({ account, onClose }: { account: Account; onClose: () => void }) {
  const app = useApp();
  const [name, setName] = useState(account.name);
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const save = async () => { setBusy(true); try { await api.davChange(account.id, name, password); await app.refresh(); app.toast("Saved", "ok"); onClose(); } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(false); } };
  return (
    <Dialog title={account.name} onClose={onClose} width={420} footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={busy || !name.trim()} onClick={save}>Save</button></>}>
      <Field label="Name in Tamurt"><input value={name} onChange={(e) => setName(e.target.value)} /></Field>
      <Field label="New password" hint="Leave it empty to keep the one you have."><input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="new-password" /></Field>
    </Dialog>
  );
}
