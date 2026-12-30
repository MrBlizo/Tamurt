import { LinkedNotes } from "./Notes";
import { QuickAdd } from "./Today";
import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { CalendarDays, Cloud, CloudOff, CornerDownRight, Globe, Mail, List, RefreshCw, ChevronDown, ChevronLeft, ChevronRight, Plus, CalendarPlus, ListTodo, Bell, Cake, Users, Trash2, Repeat, MapPin, Clock, CheckCircle2, Circle, Download, Upload, Search, AlignLeft, Copy, Pencil, Video } from "lucide-react";
import { api, Account, errText, Rec } from "../api";
import { listen } from "@tauri-apps/api/event";
import { LEVEL, useBack } from "../back";
import { useApp } from "../store";
import { byDue, clockHours, DAY, fmtDue, fmtHour, isLate, isLong, useNewDay, EventData, expandEvents, fmtTime, fromLocalInput, hasTime, monthGrid, Occurrence, htmlToText, pickFile, sameDay, startOfDay, toLocalInput, usePhone, useWide, weekNumber } from "../util";
import { Dialog, Field, Toggle } from "./Dialog";
import { menuAt, showMenu } from "./Menu";
import { Chip, EmptyState, Fab, PhoneTopBar, SPRING } from "./Phone";
import { motion } from "motion/react";
import { repeatText, Scope, ScopeDialog } from "./Repeat";
import { ANSWERS, CancelDialog, Draft, EventEditor, EventRec, Face, panelHost, PanelLink, useHost, whenText } from "./EventEditor";
import { BIRTHDAY_COLOR, BIRTHDAYS, birthdays, busyBlocks, guestName, timeIn, zoneCity } from "../meet";

export interface CalData { name: string; color: string; visible: boolean; readOnly?: boolean; sync?: { accountId?: number; provider: string; url?: string; last?: number; tasks?: boolean; events?: boolean } }
export interface TaskData { title: string; due: number | null; start?: number | null; priority: number; percent: number; completed: boolean; completedAt?: number | null; description: string; category?: string; uid?: string; parentUid?: string }
/** the email an event or a task was made from */
export interface FromMail { mid: string; subject: string }

export function useCalData() {
  const app = useApp();
  const [cals, setCals] = useState<Rec<CalData>[]>([]);
  const [events, setEvents] = useState<Rec<EventData>[]>([]);
  const [tasks, setTasks] = useState<Rec<TaskData>[]>([]);
  const [contacts, setContacts] = useState<Rec[]>([]);
  const showBirthdays = app.setting<boolean>("cal.birthdays") !== false;
  const load = async () => {
    const [c, e, t, p] = await Promise.all([api.records<CalData>("calendar"), api.records<EventData>("event"), api.records<TaskData>("task"), api.records("contact")]);
    setCals(c); setEvents(e); setTasks(t); setContacts(p.filter((x) => x.data.birthday));
  };
  useEffect(() => { load(); }, [app.dataVersion]);
  // a synced calendar (Google, Outlook) brought in changes from the server
  useEffect(() => {
    let off: (() => void) | undefined;
    listen("calendar-changed", () => load()).then((f) => { off = f; }).catch(() => {});
    return () => off?.();
  }, []);
  const birthdaysIn = useCallback((from: number, to: number) => (showBirthdays ? birthdays(contacts, from, to) : []), [contacts, showBirthdays]);
  const visible = new Set(cals.filter((c) => c.data.visible).map((c) => c.id));
  return { cals, events: events.filter((e) => visible.has(e.parentId) || !cals.length), allEvents: events, tasks: tasks.filter((t) => visible.has(t.parentId)), allTasks: tasks, load, hasBirthdays: contacts.length > 0, birthdaysIn };
}

export const calColor = (cals: Rec<CalData>[], id: number) => id === BIRTHDAYS ? BIRTHDAY_COLOR : cals.find((c) => c.id === id)?.data.color || "#0e9f9a";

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
export function MailLink({ mail, onGo }: { mail?: FromMail; onGo: () => void }) {
  const app = useApp();
  if (!mail?.mid) return null;
  return <button className="link-btn mail-link" onClick={async () => {
    const at = await api.findMessage(mail.mid).catch(() => null);
    if (!at) { app.toast("That email isn't in Tamurt any more.", "error"); return; }
    onGo(); app.focusMessage(at[0], at[1]);
  }}><Mail size={14} /> <span className="ellipsis">{mail.subject || "Open the email"}</span></button>;
}

const MEETINGS = /^https:\/\/(?:[\w-]+\.)*(?:zoom\.us|zoom\.com|meet\.google\.com|teams\.microsoft\.com|teams\.live\.com|webex\.com|whereby\.com|meet\.jit\.si|gotomeeting\.com|bigbluebutton\.org)\/\S/i;
/** The page of an online meeting in an event's place or text (src/remind.rs knows the same services). */
export const joinLink = (d: Pick<EventData, "location" | "description" | "join">) => (/^https:\/\/\S+$/.test(d.join || "") ? d.join! : "") || (`${d.location || ""} ${d.description || ""}`.replace(/&amp;/g, "&").match(/https:\/\/[^\s"'<>\\)]+/g) || []).map((u) => u.replace(/[.,;]+$/, "")).find((u) => MEETINGS.test(u)) || "";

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
const again = <T extends Record<string, any>>(data: T) => { const { uid, remoteId, newId, remoteList, partOf, origStart, series, skip, guests, organizer, mine, seq, ...rest } = data as any; return { ...rest, uid: crypto.randomUUID() }; };

/** An event to read: when, where, what, and the button to join. Editing is one step further. */
export function EventView({ event: opened, onClose }: { event: Rec<EventData> & { day?: Occurrence }; onClose: () => void }) {
  const app = useApp();
  const isHost = useHost();
  // an answer that comes in while it is open shows at once
  const [event, setEvent] = useState(opened);
  useEffect(() => {
    const look = () => api.records<EventData>("event").then((l) => { const now = l.find((e) => e.id === opened.id); if (now) setEvent({ ...now, day: opened.day }); }).catch(() => {});
    look();
    const off = listen("calendar-changed", look);
    return () => { off.then((f) => f()).catch(() => {}); };
  }, [app.dataVersion]); // eslint-disable-line react-hooks/exhaustive-deps
  const [cancel, setCancel] = useState(false);
  const [cals, setCals] = useState<Rec<CalData>[]>([]);
  useEffect(() => { api.records<CalData>("calendar").then(setCals); }, []);
  const d = event.data, start = event.day?.start ?? d.start, end = event.day?.end ?? d.end;
  const cal = cals.find((c) => c.id === event.parentId);
  const locked = !!cal?.data.readOnly;
  const join = joinLink(d);
  const when = whenText(start, end, d.allDay) + (new Date(start).getFullYear() === new Date().getFullYear() ? "" : `, ${new Date(start).getFullYear()}`);
  const zone2 = app.setting<string>("cal.zone2");
  const guests = d.guests || [], host = isHost(d);
  const coming = guests.filter((g) => g.status === "accepted").length;
  const text = /<[a-z][^>]*>/i.test(d.description || "") ? htmlToText(d.description) : d.description || "";
  const edit = () => { onClose(); app.openDialog("event", { event }); };
  const remove = async () => {
    if (host && !event.day?.repeats) { setCancel(true); return; }
    onClose();
    if (event.day?.repeats) { app.openDialog("scope", { occurrence: event.day }); return; }
    await api.deleteRecord(event.id);
    app.invalidate();
    app.toast("Event deleted", "info", { label: "Undo", run: async () => { await api.saveRecord({ id: 0, kind: "event", parentId: event.parentId, data: again(d) }); app.invalidate(); } });
  };
  const mins = d.reminder;
  if (cancel) return <CancelDialog event={event} scope="" onBack={() => setCancel(false)} onClose={onClose} />;
  return (
    <Dialog title={d.title || "Event"} onClose={onClose} width={500} className="sheet event-view"
      footer={<>
        {!locked && <button className="btn danger" title={host ? "Cancel the meeting" : "Delete"} onClick={remove}>{!host && <Trash2 size={15} />} {host ? "Cancel the meeting" : "Delete"}</button>}
        <div className="grow" />
        {locked ? <button className="btn" onClick={onClose}>Close</button> : <button className="btn" onClick={edit}><Pencil size={15} /> Edit</button>}
        {join && <button className="btn primary" onClick={() => api.openExternal(join).catch((e) => app.toast(errText(e), "error"))}><Video size={16} /> Join</button>}
      </>}>
      <div className="ev-line"><Clock size={17} /><span>{when}{(d.repeat && d.repeat !== "none") && <small>{repeatText(d)}</small>}{zone2 && !d.allDay && <small>{timeIn(start, zone2)} to {timeIn(end, zone2)} in {zoneCity(zone2)}</small>}</span></div>
      {d.location && <div className="ev-line"><MapPin size={17} /><span dir="auto"><Linked text={d.location} /></span></div>}
      {mins != null && <div className="ev-line"><Bell size={17} /><span>{mins === 0 ? "Reminder when it starts" : `Reminder ${mins % 1440 === 0 ? `${mins / 1440} day${mins > 1440 ? "s" : ""}` : mins % 60 === 0 ? `${mins / 60} hour${mins > 60 ? "s" : ""}` : `${mins} minutes`} before`}</span></div>}
      {cal && <div className="ev-line"><CalendarDays size={17} /><span><i className="cal-swatch" style={{ background: cal.data.color }} /> {cal.data.name}{locked && <small>This calendar can only be read.</small>}</span></div>}
      {text.trim() && <div className="ev-line text"><AlignLeft size={17} /><span dir="auto"><Linked text={text.trim()} /></span></div>}
      {guests.length > 0 && <section className="guests" aria-label="Guests">
        <h3>{guests.length === 1 ? "1 guest" : `${guests.length} guests`}{coming ? `, ${coming === 1 ? "1 is" : `${coming} are`} coming` : ""}</h3>
        {!host && d.organizer?.email && <div className="guest-row"><Face g={d.organizer} /><span className="guest-who"><b>{guestName(d.organizer)}</b></span><span className="guest-said">Organizer</span></div>}
        {guests.map((g) => { const [t, cls, icon] = ANSWERS[g.status || ""] || ANSWERS[""]; return <div key={g.email} className="guest-row" title={g.email}><Face g={g} /><span className="guest-who"><b>{guestName(g)}</b></span><span className={"guest-said " + cls}>{icon} {t}</span></div>; })}
        <button className="link-btn" onClick={() => { onClose(); app.openCompose({ to: [...guests, ...(!host && d.organizer ? [d.organizer] : [])].map((g) => (g.name ? `${g.name} <${g.email}>` : g.email)), subject: d.title }); }}><Mail size={15} /> {guests.length === 1 && host ? "Email the guest" : "Email everyone"}</button>
      </section>}
      <MailLink mail={(d as any).mail} onGo={onClose} />
      <LinkedNotes kind="event" rec={event} title={d.title || "Event"} start={start} onGo={onClose} />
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

/** Ticks a task off, or open again. A finished task has no open parts; Undo brings them back. */
export async function finishTask(app: ReturnType<typeof useApp>, all: Rec<TaskData>[], t: Rec<TaskData>, load: () => void) {
  const mark = (x: Rec<TaskData>, done: boolean) => api.saveRecord({ ...x, data: { ...x.data, completed: done, percent: done ? 100 : 0, completedAt: done ? Date.now() : null } });
  const done = !t.data.completed, open = done && t.data.uid ? all.filter((k) => k.data.parentUid === t.data.uid && k.parentId === t.parentId && !k.data.completed) : [];
  try {
    await mark(t, done);
    for (const k of open) await mark(k, true);
    if (open.length) app.toast(`Done, with its ${open.length} open sub-task${open.length === 1 ? "" : "s"}`, "ok", { label: "Undo", run: async () => { await mark(t, false); for (const k of open) await mark(k, false); load(); } });
  } catch (e) { app.toast(errText(e), "error"); }
  load();
}

/** Deletes a task with its sub-tasks; Undo makes them again. */
export async function deleteTask(app: ReturnType<typeof useApp>, t: Rec<TaskData>, kids: Rec<TaskData>[]) {
  // the time it was given on a day goes with it
  const mine = [t, ...kids], plans = (await api.records<EventData>("event")).filter((e) => mine.some((x) => (!!e.data.taskId && e.data.taskId === x.id) || (!!e.data.taskUid && e.data.taskUid === x.data.uid)));
  for (const e of plans) await api.deleteRecord(e.id);
  for (const k of kids) await api.deleteRecord(k.id);
  await api.deleteRecord(t.id);
  app.toast(kids.length ? `Task deleted, with ${kids.length} sub-task${kids.length === 1 ? "" : "s"}` : "Task deleted", "info", { label: "Undo", run: async () => {
    const top = again(t.data);
    const made = [{ was: t, id: await api.saveRecord({ id: 0, kind: "task", parentId: t.parentId, data: top }), uid: top.uid as string }];
    for (const k of kids) { const data = { ...again(k.data), parentUid: top.uid }; made.push({ was: k, id: await api.saveRecord({ id: 0, kind: "task", parentId: k.parentId, data }), uid: data.uid as string }); }
    for (const e of plans) { const m = made.find((x) => x.was.id === e.data.taskId || x.was.data.uid === e.data.taskUid) || made[0]; await api.saveRecord({ id: 0, kind: "event", parentId: e.parentId, data: { ...again(e.data), taskId: m.id, taskUid: m.uid } }); }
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
      {task.id > 0 && <LinkedNotes kind="task" rec={task as Rec<TaskData>} title={d.title} onGo={onClose} />}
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
        <button className={compact ? "link-btn" : "btn small sync-now"} disabled={busy !== null} onClick={now}><RefreshCw size={13} className={busy === "all" ? "spin" : ""} /> Sync now</button>
      )}
    </div>
  );
}

function CalendarSidebar({ cals, date, setDate, reload, events, birthdays: has }: { cals: Rec<CalData>[]; date: Date; setDate: (d: Date) => void; reload: () => void; events: Occurrence[]; birthdays: boolean }) {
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
      {has && <label className="cal-item" title="From the birthdays in your address book">
        <input type="checkbox" checked={app.setting<boolean>("cal.birthdays") !== false} onChange={(e) => app.setSetting("cal.birthdays", e.target.checked)} />
        <span className="cal-swatch" style={{ background: BIRTHDAY_COLOR }} /><span className="ellipsis">Birthdays</span>
      </label>}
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

export function layoutLanes(list: Occurrence[]) {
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
  const { cals, events, load, birthdaysIn, hasBirthdays } = useCalData();
  const isHost = useHost();
  const [date, setDate] = useState(startOfDay(Date.now()));
  useNewDay(setDate);
  // a tablet has room for the week, a phone for one day
  const wide = useWide();
  const phone = usePhone() && !wide;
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
  const withBirthdays = (from: number, to: number) => [...birthdaysIn(from, to), ...expandEvents(events, from, to)];
  const occ = useMemo(() => withBirthdays(range.from - DAY, dayList[dayList.length - 1].getTime() + 2 * DAY), [events, range, birthdaysIn]); // eslint-disable-line react-hooks/exhaustive-deps
  const qq = q.trim();
  const shownOcc = qq ? occ.filter((o) => `${o.data.title} ${o.data.location}`.toLowerCase().includes(qq.toLowerCase())) : occ;
  const monthOcc = useMemo(() => withBirthdays(date.getTime() - 45 * DAY, date.getTime() + 45 * DAY), [events, date, birthdaysIn]); // eslint-disable-line react-hooks/exhaustive-deps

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

  // ---- the editor beside the week (computers and tablets)
  const [panel, setPanel] = useState<{ event: EventRec; key: number } | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const move = useRef<PanelLink["move"]["current"]>(null), dirty = useRef(false);
  const link = useMemo<PanelLink>(() => ({ draft: setDraft, move, dirty }), []);
  const shut = () => { dirty.current = false; setPanel(null); setDraft(null); };
  const here = app.active === "calendar" && !phone;
  useEffect(() => {
    if (!here) return;
    const open = (event: EventRec) => {
      const show = () => { dirty.current = false; setDraft(null); setPanel({ event, key: Date.now() }); if (event.data.start || event.day) { const t = event.day?.start ?? event.data.start!; if (t < range.from || t >= range.from + range.days * DAY) setDate(startOfDay(t)); } };
      if (dirty.current) app.openDialog("confirm", { title: "Leave this event?", text: "What you changed in the event beside the calendar isn't saved yet.", okLabel: "Leave it", danger: true, onOk: show }); else show();
    };
    panelHost(open);
    return () => panelHost(null);
  }, [here, range]); // eslint-disable-line react-hooks/exhaustive-deps

  useBack(here && wide && !!panel, shut, LEVEL.panel);

  const openEvent = (o: Occurrence) => {
    if (o.calId === BIRTHDAYS) { app.openTab({ id: "addressbook", kind: "addressbook", title: "Address Book", params: { contact: -o.recId } }); return; }
    const rec = events.find((e) => e.id === o.recId);
    if (rec) app.openDialog("eventView", { event: { ...rec, day: o } });
  };
  const editEvent = (o: Occurrence) => { const rec = events.find((e) => e.id === o.recId); if (rec) app.openDialog("event", { event: { ...rec, day: o } }); };
  const canChange = (o: Occurrence) => o.calId !== BIRTHDAYS && !cals.find((c) => c.id === o.calId)?.data.readOnly;
  const newAt = (t: number, allDay = false, fresh = false) => !fresh && panel && draft && move.current ? move.current(t, allDay ? t + DAY : t + (draft.allDay ? app.setting<number>("cal.defaultLength") * 60_000 : draft.end - draft.start)) : app.openDialog("event", { event: { id: 0, kind: "event", parentId: 0, data: { start: t, end: allDay ? t + DAY : t + app.setting<number>("cal.defaultLength") * 60_000, allDay } } });

  /** The time an event shows on one of its days: its start, its end on the last one, nothing in between. */
  const timeOn = (o: Occurrence, d?: Date) => {
    if (o.data.allDay) return "";
    if (!d || o.start >= d.getTime()) return fmtTime(o.start);
    return o.end <= d.getTime() + DAY ? `until ${fmtTime(o.end)}` : "";
  };
  const evMenu = (e: React.MouseEvent, o: Occurrence) => {
    e.preventDefault(); e.stopPropagation(); if (o.calId === BIRTHDAYS) return;
    showMenu(e.clientX, e.clientY, [
      { label: canChange(o) ? "Edit..." : "Open...", onClick: () => (canChange(o) ? editEvent(o) : openEvent(o)) },
      { label: "Duplicate", onClick: async () => { const rec = events.find((x) => x.id === o.recId); if (rec) { const data = again(rec.data) as EventData; await api.saveRecord({ ...rec, id: 0, parentId: canChange(o) ? rec.parentId : cals.find((c) => !c.data.readOnly)!.id, data: { ...data, repeat: rec.data.series ? "none" : data.repeat, title: data.title + " (copy)" } }); load(); } } },
      { label: "Move to Calendar", disabled: !canChange(o) || o.data.partOf != null || !!o.data.series || !!o.data.guests?.length, submenu: cals.filter((c) => !c.data.readOnly && c.data.sync?.events !== false).map((c) => ({ label: c.data.name, color: c.data.color, onClick: async () => { const rec = events.find((x) => x.id === o.recId); if (rec) { await api.saveRecord({ ...rec, parentId: c.id }); load(); } } })) },
      { separator: true },
      { label: isHost(o.data) ? "Cancel the meeting..." : o.repeats ? "Delete..." : "Delete", disabled: !canChange(o), onClick: async () => { if (o.repeats) app.openDialog("scope", { occurrence: o }); else if (isHost(o.data)) app.openDialog("cancelMeeting", { event: { ...events.find((x) => x.id === o.recId), day: o }, scope: "" }); else { await api.deleteRecord(o.recId); load(); } } },
    ]);
  };
  const evChip = (o: Occurrence, d?: Date) => (
    <div key={o.key} className={"ev-chip" + (d && o.start < d.getTime() ? " goes-on" : "")} style={{ background: calColor(cals, o.calId) }} title={`${o.data.title}${o.data.location ? " - " + o.data.location : ""}`}
      onClick={(e) => { e.stopPropagation(); openEvent(o); }}
      onContextMenu={(e) => evMenu(e, o)}>
      {o.calId === BIRTHDAYS && <Cake size={12} />}{timeOn(o, d) && !(phone && view === "month") && <span className="ev-time">{timeOn(o, d)}</span>} <span className="ev-name" dir="auto">{o.data.title}</span>
      {o.repeats && <Repeat size={10} />}{o.data.reminder != null && <Bell size={10} />}
    </div>
  );

  const PX = 48; // per hour
  // the hours of a second place stand beside mine; on the day that is shown first, or today
  const zone2 = phone ? "" : app.setting<string>("cal.zone2");
  const zoneDay = dayList.find((d) => sameDay(d, Date.now())) || dayList[0];
  const gutters = "wv-gutter" + (zone2 ? " two" : "");
  // while an event is being edited, its place in the week can be dragged
  const drag = (e: React.PointerEvent) => {
    // on another day the block is a new element: the week around it follows the pointer
    const el = scroller.current;
    if (!draft || !el || e.button !== 0) return;
    const len = draft.end - draft.start;
    const cols = [...(scroller.current?.querySelectorAll<HTMLElement>(".wv-col") || [])];
    const grip = e.clientY - e.currentTarget.getBoundingClientRect().top;
    el.setPointerCapture(e.pointerId);
    let moved = false;
    const mv = (m: PointerEvent) => {
      moved = true;
      const i = cols.findIndex((c) => { const b = c.getBoundingClientRect(); return m.clientX < b.right; });
      const c = cols[i < 0 ? cols.length - 1 : i], d = dayList[i < 0 ? cols.length - 1 : i];
      const min = Math.max(0, Math.min(24 * 60 - 15, Math.round(((m.clientY - grip - c.getBoundingClientRect().top) / PX) * 4) * 15));
      const t = new Date(d); t.setHours(0, min, 0, 0);
      move.current?.(t.getTime(), t.getTime() + len);
    };
    // where it is let go counts, also when a quick drag skipped the last steps
    const up = (u: PointerEvent) => { if (u.type === "pointerup" && moved) mv(u); el.removeEventListener("pointermove", mv); el.removeEventListener("pointerup", up); el.removeEventListener("pointercancel", up); };
    el.addEventListener("pointermove", mv); el.addEventListener("pointerup", up); el.addEventListener("pointercancel", up);
  };
  const timeGrid = (
    <div className="week-view">
      <div className="wv-head">
        <div className={gutters}>{zone2 ? <><span title="Here">{zoneCity(Intl.DateTimeFormat().resolvedOptions().timeZone)}</span><span className="z2" title={zone2}>{zoneCity(zone2)}</span></> : app.setting("cal.weekNumbers") ? `W${weekNumber(dayList[0])}` : ""}</div>
        {dayList.map((d) => (
          <div key={d.getTime()} className={"wv-day-head" + (sameDay(d, Date.now()) ? " today" : "")} onClick={() => { setDate(d); app.setSetting("cal.view", "day"); }}>
            <span className="dow">{d.toLocaleDateString(undefined, { weekday: "short" })}</span> <span className="dnum">{d.getDate()}</span>
          </div>
        ))}
      </div>
      <div className="wv-allday">
        <div className={gutters + " small muted allday"}>all day</div>
        {dayList.map((d) => (
          <div key={d.getTime()} className="wv-allday-cell" onDoubleClick={() => newAt(d.getTime(), true)}>
            {shownOcc.filter((o) => isLong(o) && o.start < d.getTime() + DAY && o.end > d.getTime()).map((o) => evChip(o, d))}
          </div>
        ))}
      </div>
      <div className="wv-scroll" ref={scroller}>
        <div className="wv-grid" style={{ height: 24 * PX }}>
          <div className={gutters + " hours"}>
            {Array.from({ length: 24 }, (_, h) => <div key={h} className="hour-label" style={{ top: h * PX }}>{fmtHour(h)}</div>)}
            {zone2 && Array.from({ length: 24 }, (_, h) => { const t = new Date(zoneDay); t.setHours(h); return <div key={"z" + h} className="hour-label z2" style={{ top: h * PX }}>{timeIn(t.getTime(), zone2).replace(/:00(?=\s?[AP]M)/i, "")}</div>; })}
          </div>
          {dayList.map((d) => {
            const dayOcc = shownOcc.filter((o) => !isLong(o) && o.start < d.getTime() + DAY && o.end > d.getTime() && !(draft?.id && o.recId === draft.id && (draft.plan == null || o.plan === draft.plan)));
            const lanes = layoutLanes(dayOcc);
            const ds = app.setting<number>("cal.dayStart"), de = app.setting<number>("cal.dayEnd");
            return (
              <div key={d.getTime()} className={"wv-col" + (sameDay(d, Date.now()) ? " today" : "")}
                onDoubleClick={(e) => { const r = e.currentTarget.getBoundingClientRect(); const mins = Math.floor(((e.clientY - r.top) / PX) * 2) * 30; newAt(d.getTime() + mins * 60_000); }}>
                <div className="off-hours" style={{ top: 0, height: ds * PX }} />
                <div className="off-hours" style={{ top: de * PX, height: (24 - de) * PX }} />
                {Array.from({ length: 24 }, (_, h) => <div key={h} className="hour-line" style={{ top: h * PX }} />)}
                {draft && busyBlocks(draft.busy, draft.guests, d.getTime(), startOfDay(d.getTime() + DAY * 1.5).getTime()).map((b) => <div key={"b" + b.start} className="ev-busy" style={{ top: ((b.start - d.getTime()) / 3600_000) * PX, height: ((b.end - b.start) / 3600_000) * PX - 2 }}><span>{b.names.join(", ")} busy</span></div>)}
                {draft && !draft.allDay && draft.start < d.getTime() + DAY && draft.end > d.getTime() && (() => { const s = Math.max(draft.start, d.getTime()), e = Math.min(draft.end, d.getTime() + DAY); return <div className="ev-draft" onPointerDown={drag} onMouseDown={(ev) => ev.preventDefault()} onDoubleClick={(ev) => ev.stopPropagation()} title="Drag to move it" style={{ top: ((s - d.getTime()) / 3600_000) * PX, height: Math.max(20, ((e - s) / 3600_000) * PX - 2) }}><b>{draft.title || "New event"}</b><span>{fmtTime(draft.start)} to {fmtTime(draft.end)}</span></div>; })()}
                {sameDay(d, Date.now()) && <div className="now-line" style={{ top: clockHours(Date.now(), d.getTime()) * PX }} />}
                {dayOcc.map((o) => {
                  const s = Math.max(o.start, d.getTime()), e = Math.min(o.end, d.getTime() + DAY);
                  const L = lanes.get(o.key) || { lane: 0, lanes: 1 };
                  return (
                    <div key={o.key} className="ev-block" style={{
                      top: clockHours(s, d.getTime()) * PX, height: Math.max(18, (clockHours(e, d.getTime()) - clockHours(s, d.getTime())) * PX - 2),
                      left: `${(L.lane / L.lanes) * 100}%`, width: `calc(${100 / L.lanes}% - 3px)`, background: calColor(cals, o.calId),
                    }} onClick={(ev) => { ev.stopPropagation(); openEvent(o); }} onDoubleClick={(ev) => ev.stopPropagation()} onContextMenu={(ev) => evMenu(ev, o)} title={o.data.title}>
                      <div className="ev-title">{o.data.title}{!!o.data.guests?.length && <Users size={11} />}</div>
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
              <button key={o.key} className="ag-event" onClick={() => openEvent(o)} onContextMenu={(ev) => evMenu(ev, o)} title={o.repeats && o.data.repeat !== "none" ? repeatText(o.data) : undefined}>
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
      <CalendarSidebar cals={cals} date={date} setDate={setDate} reload={load} events={monthOcc} birthdays={hasBirthdays} />
      <div className="cal-main" ref={mainRef}>
        {phoneHead}
        {(phone || wide) && <Fab icon={<CalendarPlus size={22} />} label="New event" onClick={() => newAt(Math.max(date.getTime() + 9 * 3600_000, Math.ceil(Date.now() / 1800_000) * 1800_000), false, true)} />}
        <div className="cal-toolbar">
          <button className="btn primary" onClick={() => newAt(Math.max(date.getTime() + 9 * 3600_000, Math.ceil(Date.now() / 1800_000) * 1800_000), false, true)}><CalendarPlus size={15} /> New Event</button>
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
        <div className="cal-grid-host" onTouchStart={phone || wide ? touchStart : undefined} onTouchEnd={phone || wide ? touchEnd : undefined}>
          {view === "agenda" ? agenda : view === "month" || view === "multiweek" ? monthView : timeGrid}
        </div>
      </div>
      {wide && !panel && <DayTasks date={date} />}
      {panel && !phone && <EventEditor key={panel.key} event={panel.event} panel={link} onClose={() => { shut(); load(); }} />}
    </div>
  );
}

/** Tablet: the tasks of the chosen day beside the week. */
function DayTasks({ date }: { date: Date }) {
  const app = useApp();
  const { cals, tasks, load } = useCalData();
  const [quick, setQuick] = useState("");
  const isToday = sameDay(date, Date.now());
  // what is late, or has no day, stands with today's
  const list = tasks.filter((t) => { const d = t.data; if (d.completed) return !!d.completedAt && sameDay(d.completedAt, date); return d.due ? sameDay(d.due, date) || (isToday && d.due < date.getTime()) : isToday; });
  return (
    <aside className="day-tasks" aria-label="Tasks of the day">
      <h2>{isToday ? "Today's tasks" : `${date.toLocaleDateString(undefined, { weekday: "long" })}'s tasks`}</h2>
      <div className="dt-list">{list.map((t) => (
        <div key={t.id} className={"dt-row" + (t.data.completed ? " done" : "")}>
          <button className="m3-icon" role="checkbox" aria-checked={t.data.completed} aria-label={t.data.title} onClick={() => finishTask(app, tasks, t, load)}>{t.data.completed ? <CheckCircle2 size={23} className="ok-icon" /> : <Circle size={23} />}</button>
          <button className="dt-title" dir="auto" onClick={() => app.openDialog("task", { task: t })}>{t.data.title}</button>
        </div>))}
        {!list.length && <p className="muted">Nothing to do.</p>}
      </div>
      <QuickAdd className="dt-add" cals={cals} load={load} day={date} />
    </aside>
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
  useNewDay(setDate);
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
      case "overdue": return !d.completed && isLate(d.due, now);
      case "completed": return d.completed;
      case "notCompleted": return !d.completed;
      default: return true;
    }
  }).sort((a, b) => (a.data.completed === b.data.completed ? byDue(a, b) : a.data.completed ? 1 : -1));
  // sub-tasks stand under their task, all of them, whatever the filter says about each
  const kidsOf = (t: Rec<TaskData>) => (t.data.uid ? tasks.filter((x) => x.data.parentUid === t.data.uid && x.parentId === t.parentId) : []);
  const [shut, setShut] = useState<Record<number, boolean>>({});
  const shownTop = new Map<number, Rec<TaskData>>();
  for (const t of list) { const top = (t.data.parentUid && tasks.find((x) => x.data.uid === t.data.parentUid && x.parentId === t.parentId)) || t; shownTop.set(top.id, top); }
  const rows = [...shownTop.values()].flatMap((t) => { const kids = kidsOf(t); return [{ t, kids, sub: false }, ...(shut[t.id] ? [] : [...kids].sort((a, b) => Number(a.data.completed) - Number(b.data.completed)).map((k) => ({ t: k, kids: [] as Rec<TaskData>[], sub: true })))]; });
  // a heading for each day
  const groupOf = (t: Rec<TaskData>) => {
    const { due, completed } = t.data;
    if (completed) return "Done";
    if (!due) return "No day";
    if (isLate(due, now)) return "Late";
    const days = Math.round((startOfDay(due).getTime() - startOfDay(now).getTime()) / DAY);
    return days === 0 ? "Today" : days === 1 ? "Tomorrow" : new Date(due).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", ...(new Date(due).getFullYear() === new Date(now).getFullYear() || days < 60 ? {} : { year: "numeric" }) });
  };
  let lastGroup = "";
  const severalCals = new Set(tasks.map((t) => t.parentId)).size > 1;
  const addSub = async (t: Rec<TaskData>) => { app.openDialog("task", { task: { id: 0, kind: "task", parentId: t.parentId, partOf: t.id, data: {} } }); };
  const cur = tasks.find((t) => t.id === sel);
  const toggleDone = (t: Rec<TaskData>) => finishTask(app, tasks, t, load);
  const phone = usePhone();
  const newTask = () => app.openDialog("task", { task: { id: 0, kind: "task", parentId: 0, data: {} } });
  return (
    <div className="cal-tab tasks-tab">
      <CalendarSidebar cals={cals} date={date} setDate={setDate} reload={load} events={[]} birthdays={false} />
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
        <QuickAdd className="in-tasks" cals={cals} load={load} placeholder={phone ? "Add a task" : "Add a task, like: Send the report Friday 14:00"} />
        <div className="task-table">
          {rows.length === 0 && (phone ? <EmptyState title={filter === "completed" ? "Nothing done yet" : "All clear"} text={filter === "completed" ? undefined : "Add a task above, or tap New task."} /> : <div className="empty-note">No tasks here.</div>)}
          {rows.map(({ t, kids, sub }, i) => (<React.Fragment key={t.id}>
            {!sub && groupOf(t) !== lastGroup && <div className={"task-group" + (groupOf(t) === "Late" ? " late" : "")} role="heading" aria-level={2}>{(lastGroup = groupOf(t))}</div>}
            <div className={"task-row" + (sub ? " sub" : "") + (sel === t.id && !phone ? " selected" : "") + (t.data.completed ? " done" : "") + (!t.data.completed && isLate(t.data.due, now) ? " overdue" : "") + (phone && i < 16 ? " row-in" : "")}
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
              {t.data.percent > 0 && t.data.percent < 100 && <span className="tc-pct" title={`${t.data.percent}% done`}><span className="pct-bar"><span style={{ width: `${t.data.percent}%` }} /></span></span>}
              <span className="tc-date">{!t.data.due ? "" : sub || t.data.completed || isLate(t.data.due, now) ? fmtDue(t.data.due) : hasTime(t.data.due) ? fmtTime(t.data.due) : ""}</span>
              {severalCals && <span className="tc-cal"><span className="cal-swatch" style={{ background: calColor(cals, t.parentId) }} /><span className="ellipsis">{cals.find((c) => c.id === t.parentId)?.data.name}</span></span>}
            </div>
          </React.Fragment>))}
        </div>
        {cur && !phone && (
          <div className="task-detail">
            <h3>{cur.data.title}</h3>
            <div className="task-meta">
              <span><Clock size={13} /> Due: {cur.data.due ? fmtDue(cur.data.due) : "no due date"}</span>
              <span>Priority: {cur.data.priority <= 3 ? "High" : cur.data.priority >= 7 ? "Low" : "Normal"}</span>
              <span>Status: {cur.data.completed ? `Completed${cur.data.completedAt ? " " + new Date(cur.data.completedAt).toLocaleDateString() : ""}` : cur.data.percent ? `In progress (${cur.data.percent}%)` : "Not started"}</span>
            </div>
            <p className="pre">{cur.data.description || <span className="muted">No description.</span>}</p>
            <div className="form-actions">
              <button className="btn" onClick={() => toggleDone(cur)}>{cur.data.completed ? "Mark Not Completed" : "Mark Completed"}</button>
              <button className="btn" onClick={() => app.openDialog("task", { task: cur })}>Edit</button>
              {!cur.data.parentUid && <button className="btn" onClick={() => addSub(cur)}><Plus size={14} /> Sub-task</button>}
              <button className="btn danger" title="Delete" onClick={async () => { await deleteTask(app, cur, kidsOf(cur)); setSel(null); load(); }}><Trash2 size={14} /></button>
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
  const { cals, events, tasks, load, birthdaysIn } = useCalData();
  const [date, setDate] = useState(startOfDay(Date.now()));
  useNewDay(setDate);
  const [quick, setQuick] = useState("");
  const occ = [...birthdaysIn(date.getTime(), date.getTime() + 6 * DAY), ...expandEvents(events, date.getTime(), date.getTime() + 6 * DAY)];
  const openIt = (o: Occurrence) => { if (o.calId === BIRTHDAYS) { app.openTab({ id: "addressbook", kind: "addressbook", title: "Address Book", params: { contact: -o.recId } }); return; } const rec = events.find((e) => e.id === o.recId); if (rec) app.openDialog("eventView", { event: { ...rec, day: o } }); };
  const groups: [string, Occurrence[]][] = [
    ["Today", occ.filter((o) => o.start < date.getTime() + DAY)],
    ["Tomorrow", occ.filter((o) => o.start >= date.getTime() + DAY && o.start < date.getTime() + 2 * DAY)],
    ["Upcoming (5 days)", occ.filter((o) => o.start >= date.getTime() + 2 * DAY)],
  ];
  const open = tasks.filter((t) => !t.data.completed).sort(byDue);
  return (
    <aside className="today-pane">
      <div className="tp-title">Events and tasks</div>
      <MiniMonth date={date} onPick={setDate} weekStart={app.setting("cal.weekStart")} />
      <div className="tp-section">
        <div className="tp-head"><span>Events</span><button className="icon-btn tiny" title="New Event" onClick={() => app.openDialog("event", { event: { id: 0, kind: "event", parentId: 0, data: {} } })}><Plus size={13} /></button></div>
        {groups.map(([label, list]) => (
          <div key={label} className="tp-group">
            <div className="tp-group-label">{label}</div>
            {list.length === 0 && <div className="muted small tp-none">No events</div>}
            {list.map((o) => (
              <div key={o.key} className="tp-event" onClick={() => openIt(o)}>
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
        <QuickAdd className="small" cals={cals} load={load} />
        {open.slice(0, 12).map((t) => (
          <div key={t.id} className={"tp-task" + (isLate(t.data.due) ? " overdue" : "")}>
            <button className="icon-btn tiny" role="checkbox" aria-checked={false} aria-label={t.data.title} onClick={() => finishTask(app, tasks, t, load)}><Circle size={14} /></button>
            <span className="ellipsis" onDoubleClick={() => app.openDialog("task", { task: t })}>{t.data.title}</span>
          </div>
        ))}
      </div>
    </aside>
  );
}

export { Download };

/** "Delete..." in the menu of a repeating event. */
export function DeleteDayDialog({ occurrence: o, onClose }: { occurrence: Occurrence; onClose: () => void }) {
  const app = useApp();
  const isHost = useHost();
  const [busy, setBusy] = useState(false);
  const [cancel, setCancel] = useState<Scope | "">("");
  if (cancel) return <CancelDialog event={{ id: o.recId, kind: "event", parentId: o.calId, data: o.data, day: o }} scope={cancel} onClose={onClose} />;
  return <ScopeDialog verb="Delete" title={o.data.title} first={!o.data.series && o.data.partOf == null && o.plan <= o.data.start} onClose={onClose} onPick={async (scope) => {
    if (busy) return;
    if (isHost(o.data)) { setCancel(scope); return; }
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
