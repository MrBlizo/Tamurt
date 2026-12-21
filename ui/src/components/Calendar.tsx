import React, { useEffect, useMemo, useRef, useState } from "react";
import { Cloud, CloudOff, RefreshCw, ChevronDown, ChevronLeft, ChevronRight, Plus, CalendarPlus, ListTodo, Bell, Trash2, Repeat, MapPin, Clock, CheckCircle2, Circle, Download, Upload, Search } from "lucide-react";
import { api, errText, Rec } from "../api";
import { listen } from "@tauri-apps/api/event";
import { useApp } from "../store";
import { DAY, EventData, expandEvents, fmtTime, fromLocalInput, monthGrid, Occurrence, parseIcs, pickFile, sameDay, startOfDay, toIcs, toLocalInput, usePhone, weekNumber } from "../util";
import { Dialog, Field, Toggle } from "./Dialog";
import { menuAt, showMenu } from "./Menu";
import { Chip, EmptyState, Fab, PhoneTopBar, SPRING } from "./Phone";
import { motion } from "motion/react";

export interface CalData { name: string; color: string; visible: boolean; readOnly?: boolean; sync?: { accountId: number; provider: string } }
export interface TaskData { title: string; due: number | null; start?: number | null; priority: number; percent: number; completed: boolean; completedAt?: number | null; description: string; category?: string }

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

export function EventDialog({ event, onClose }: { event: Rec<Partial<EventData>>; onClose: () => void }) {
  const app = useApp();
  const [cals, setCals] = useState<Rec<CalData>[]>([]);
  useEffect(() => { api.records<CalData>("calendar").then(setCals); }, []);
  const defLen = app.setting<number>("cal.defaultLength") * 60_000;
  const now = Date.now();
  const start0 = event.data.start || Math.ceil(now / 1800_000) * 1800_000;
  const [d, setD] = useState<EventData>({
    title: "", location: "", start: start0, end: event.data.end || start0 + defLen, allDay: false, repeat: "none", repeatUntil: null,
    reminder: app.setting<number>("cal.defaultReminder"), description: "", status: "confirmed", category: "", ...event.data,
  } as EventData);
  const [cal, setCal] = useState(event.parentId || 0);
  // a new event goes to a synced calendar when there is one, so it reaches the phone too
  useEffect(() => { if (!cal && cals.length) setCal(cals.find((c) => c.data.sync && !c.data.readOnly)?.id || cals.find((c) => !c.data.readOnly)?.id || cals[0].id); }, [cals]);
  const save = async () => {
    if (!d.title.trim()) { app.toast("Please give the event a title", "error"); return; }
    const end = d.end <= d.start ? d.start + (d.allDay ? DAY : defLen) : d.end;
    await api.saveRecord({ id: event.id, kind: "event", parentId: cal, data: { ...d, end } });
    app.invalidate();
    app.toast("Event saved", "ok");
    onClose();
  };
  return (
    <Dialog title={event.id ? "Edit Event" : "New Event"} onClose={onClose} width={560}
      footer={<>
        {event.id ? <button className="btn danger" onClick={async () => { await api.deleteRecord(event.id); app.invalidate(); onClose(); }}><Trash2 size={14} /> Delete</button> : null}
        <div className="grow" />
        <button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn primary" onClick={save}>Save and Close</button>
      </>}>
      <Field label="Title"><input autoFocus value={d.title} onChange={(e) => setD({ ...d, title: e.target.value })} onKeyDown={(e) => e.key === "Enter" && save()} /></Field>
      <Field label="Location"><input value={d.location} onChange={(e) => setD({ ...d, location: e.target.value })} /></Field>
      <Field label="Calendar">
        <select value={cal} onChange={(e) => setCal(Number(e.target.value))}>{cals.map((c) => <option key={c.id} value={c.id} disabled={c.data.readOnly}>{c.data.name}</option>)}</select>
      </Field>
      <Toggle checked={d.allDay} onChange={(v) => setD({ ...d, allDay: v, start: v ? startOfDay(d.start).getTime() : d.start, end: v ? startOfDay(d.start).getTime() + DAY : d.start + defLen })} label="All day event" />
      <div className="row2">
        <Field label="Start"><input type={d.allDay ? "date" : "datetime-local"} value={toLocalInput(d.start, !d.allDay)} onChange={(e) => { const s = fromLocalInput(e.target.value); setD({ ...d, start: s, end: s + (d.end - d.start) }); }} /></Field>
        <Field label="End"><input type={d.allDay ? "date" : "datetime-local"} value={toLocalInput(d.allDay ? d.end - DAY : d.end, !d.allDay)} onChange={(e) => setD({ ...d, end: fromLocalInput(e.target.value) + (d.allDay ? DAY : 0) })} /></Field>
      </div>
      <div className="row2">
        <Field label="Repeat">
          <select value={d.repeat} onChange={(e) => setD({ ...d, repeat: e.target.value as any })}>
            <option value="none">Does not repeat</option><option value="daily">Daily</option><option value="weekdays">Every weekday</option>
            <option value="weekly">Weekly</option><option value="monthly">Monthly</option><option value="yearly">Yearly</option>
          </select>
        </Field>
        {d.repeat !== "none" && <Field label="Until"><input type="date" value={d.repeatUntil ? toLocalInput(d.repeatUntil, false) : ""} onChange={(e) => setD({ ...d, repeatUntil: e.target.value ? fromLocalInput(e.target.value) + DAY - 1 : null })} /></Field>}
      </div>
      <Field label="Reminder">
        <select value={d.reminder ?? -1} onChange={(e) => setD({ ...d, reminder: Number(e.target.value) < 0 ? null : Number(e.target.value) })}>
          <option value={-1}>No reminder</option><option value={0}>At start time</option><option value={5}>5 minutes before</option><option value={15}>15 minutes before</option>
          <option value={30}>30 minutes before</option><option value={60}>1 hour before</option><option value={1440}>1 day before</option>
        </select>
      </Field>
      <Field label="Description"><textarea rows={4} value={d.description} onChange={(e) => setD({ ...d, description: e.target.value })} /></Field>
    </Dialog>
  );
}

export function TaskDialog({ task, onClose }: { task: Rec<Partial<TaskData>>; onClose: () => void }) {
  const app = useApp();
  const [cals, setCals] = useState<Rec<CalData>[]>([]);
  useEffect(() => { api.records<CalData>("calendar").then(setCals); }, []);
  const [d, setD] = useState<TaskData>({ title: "", due: null, start: null, priority: 5, percent: 0, completed: false, description: "", ...task.data } as TaskData);
  const [cal, setCal] = useState(task.parentId || 0);
  // a new task goes to a synced account (Google Tasks, Microsoft To Do) when there is one
  useEffect(() => { if (!cal && cals.length) setCal(cals.find((c) => c.data.sync)?.id || cals[0].id); }, [cals]);
  const save = async () => {
    if (!d.title.trim()) return;
    await api.saveRecord({ id: task.id, kind: "task", parentId: cal, data: { ...d, completed: d.percent >= 100 || d.completed, completedAt: d.completed ? d.completedAt || Date.now() : null } });
    app.invalidate();
    onClose();
  };
  return (
    <Dialog title={task.id ? "Edit Task" : "New Task"} onClose={onClose} width={520}
      footer={<>
        {task.id ? <button className="btn danger" onClick={async () => { await api.deleteRecord(task.id); app.invalidate(); onClose(); }}><Trash2 size={14} /> Delete</button> : null}
        <div className="grow" />
        <button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn primary" onClick={save}>Save and Close</button>
      </>}>
      <Field label="Title"><input autoFocus value={d.title} onChange={(e) => setD({ ...d, title: e.target.value })} /></Field>
      <Field label="Calendar"><select value={cal} onChange={(e) => setCal(Number(e.target.value))}>{cals.map((c) => <option key={c.id} value={c.id}>{c.data.name}</option>)}</select></Field>
      <div className="row2">
        <Field label="Start"><input type="datetime-local" value={d.start ? toLocalInput(d.start) : ""} onChange={(e) => setD({ ...d, start: e.target.value ? fromLocalInput(e.target.value) : null })} /></Field>
        <Field label="Due"><input type="datetime-local" value={d.due ? toLocalInput(d.due) : ""} onChange={(e) => setD({ ...d, due: e.target.value ? fromLocalInput(e.target.value) : null })} /></Field>
      </div>
      <div className="row2">
        <Field label="Priority"><select value={d.priority} onChange={(e) => setD({ ...d, priority: Number(e.target.value) })}><option value={1}>High</option><option value={5}>Normal</option><option value={9}>Low</option></select></Field>
        <Field label="% complete"><input type="number" min={0} max={100} step={10} value={d.percent} onChange={(e) => { const p = Math.max(0, Math.min(100, Number(e.target.value))); setD({ ...d, percent: p, completed: p >= 100 }); }} /></Field>
      </div>
      <Toggle checked={d.completed} onChange={(v) => setD({ ...d, completed: v, percent: v ? 100 : Math.min(d.percent, 90) })} label="Completed" />
      <Field label="Description"><textarea rows={4} value={d.description} onChange={(e) => setD({ ...d, description: e.target.value })} /></Field>
    </Dialog>
  );
}

/** Turns on two-way sync with the calendars of Google and Outlook accounts. */
export function CalendarSyncPanel({ compact, onChange }: { compact?: boolean; onChange?: () => void }) {
  const app = useApp();
  const [busy, setBusy] = useState<number | "all" | null>(null);
  const can = app.accounts.filter((a) => a.oauthProvider === "google" || a.oauthProvider === "microsoft");
  if (!can.length) return compact ? null : <p className="muted small">Sync works with Gmail and Outlook accounts that sign in with Google or Microsoft.</p>;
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
      {synced.length > 0 && (
        <button className={compact ? "link-btn" : "btn small"} disabled={busy !== null} onClick={now}><RefreshCw size={13} className={busy === "all" ? "spin" : ""} /> Sync now</button>
      )}
    </div>
  );
}

function CalendarSidebar({ cals, date, setDate, reload, events }: { cals: Rec<CalData>[]; date: Date; setDate: (d: Date) => void; reload: () => void; events: Occurrence[] }) {
  const app = useApp();
  const marks = useMemo(() => new Set(events.map((o) => startOfDay(o.start).getTime())), [events]);
  return (
    <aside className="cal-side">
      <MiniMonth date={date} onPick={setDate} marks={marks} weekStart={app.setting("cal.weekStart")} />
      <div className="cal-list-head">
        <span>Calendars</span>
        <button className="icon-btn tiny" title="New Calendar" onClick={() => app.openDialog("prompt", { title: "New Calendar", label: "Name", okLabel: "Create", onOk: async (n: string) => {
          const colors = ["#2f6fd6", "#8a4fd1", "#c2410c", "#2e9e4f", "#b4237a"];
          await api.saveRecord({ id: 0, kind: "calendar", parentId: 0, data: { name: n, color: colors[cals.length % colors.length], visible: true } });
          reload();
        } })}><Plus size={14} /></button>
      </div>
      {cals.map((c) => (
        <label key={c.id} className="cal-item" onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, [
          { label: "Rename...", onClick: () => app.openDialog("prompt", { title: "Rename Calendar", label: "Name", initial: c.data.name, onOk: async (n: string) => { await api.saveRecord({ ...c, data: { ...c.data, name: n } }); reload(); } }) },
          { label: "Change Color", submenu: ["#0e9f9a", "#e07b00", "#2f6fd6", "#8a4fd1", "#c2410c", "#2e9e4f", "#b4237a", "#5b6b7f"].map((col) => ({ label: col, color: col, onClick: async () => { await api.saveRecord({ ...c, data: { ...c.data, color: col } }); reload(); } })) },
          { label: "Show Only This Calendar", onClick: async () => { for (const x of cals) await api.saveRecord({ ...x, data: { ...x.data, visible: x.id === c.id } }); reload(); } },
          ...(c.data.sync ? [] : cals.filter((x) => x.data.sync).map((x) => ({ label: `Move all events to ${x.data.name}`, onClick: () => app.openDialog("confirm", {
            title: "Move events", okLabel: "Move", text: `Move every event of "${c.data.name}" to ${x.data.name}? They will sync to that account's calendar.`,
            onOk: async () => { const evs = (await api.records<EventData>("event")).filter((e) => e.parentId === c.id); for (const e of evs) await api.saveRecord({ ...e, parentId: x.id }); app.toast(`${evs.length} event${evs.length === 1 ? "" : "s"} moved to ${x.data.name}`, "ok"); reload(); },
          }) }))),
          { label: "Export Calendar...", onClick: async () => { const evs = await api.records<EventData>("event"); const p = await api.writeTextFile(`${c.data.name}.ics`, toIcs(evs.filter((e) => e.parentId === c.id))); app.toast(`Exported to ${p}`, "ok"); } },
          { separator: true },
          ...(c.data.sync ? [{ label: "Stop syncing this calendar", onClick: () => app.openDialog("confirm", { title: "Stop syncing", okLabel: "Stop syncing", text: `Remove ${c.data.name} from Tamurt? Its events stay in the account's own calendar.`, onOk: async () => { await api.calendarSyncOff(c.data.sync!.accountId); await app.refresh(); reload(); } }) }] : []),
          { label: "Delete Calendar", disabled: cals.length < 2 || !!c.data.sync, onClick: () => app.openDialog("confirm", { title: "Delete Calendar", text: `Delete "${c.data.name}" with all of its events and tasks?`, danger: true, okLabel: "Delete", onOk: async () => { await api.deleteRecord(c.id); reload(); } }) },
        ]); }}>
          <input type="checkbox" checked={c.data.visible} onChange={async (e) => { await api.saveRecord({ ...c, data: { ...c.data, visible: e.target.checked } }); reload(); }} />
          <span className="cal-swatch" style={{ background: c.data.color }} />
          <span className="ellipsis">{c.data.name}</span>
          {c.data.sync && <span title="Synced with the account's calendar" className="cal-synced"><Cloud size={13} /></span>}
        </label>
      ))}
      <CalendarSyncPanel compact onChange={reload} />
      <div className="cal-side-actions">
        <button className="link-btn" onClick={async () => {
          const files = await pickFile(".ics,text/calendar");
          const target = cals[0];
          if (!files[0] || !target) return;
          const text = await files[0].text();
          const blocks = text.split(/BEGIN:VEVENT/).slice(1).map((b) => "BEGIN:VEVENT" + b);
          let n = 0;
          for (const b of blocks) { const ev = parseIcs(b); if (ev) { await api.saveRecord({ id: 0, kind: "event", parentId: target.id, data: ev }); n++; } }
          app.toast(`Imported ${n} event${n === 1 ? "" : "s"} into ${target.data.name}`, "ok");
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
  const [phoneView, setPhoneView] = useState<"day" | "month">("day");
  const view = phone ? phoneView : savedView;
  const mainRef = useRef<HTMLDivElement>(null);
  const slide = useRef(0);
  const [syncing, setSyncing] = useState(false);
  const weekStart = app.setting<number>("cal.weekStart");
  const [q, setQ] = useState("");
  const scroller = useRef<HTMLDivElement>(null);

  const range = useMemo(() => {
    if (view === "day") return { from: date.getTime(), days: 1 };
    if (view === "week") {
      const shift = (date.getDay() - weekStart + 7) % 7;
      return { from: date.getTime() - shift * DAY, days: 7 };
    }
    if (view === "multiweek") {
      const shift = (date.getDay() - weekStart + 7) % 7;
      return { from: date.getTime() - shift * DAY, days: 28 };
    }
    const g = monthGrid(date.getFullYear(), date.getMonth(), weekStart);
    return { from: g[0].getTime(), days: 42 };
  }, [view, date, weekStart]);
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
        title={<button className="m3-month" onClick={() => setPhoneView((v) => (v === "month" ? "day" : "month"))}>
          {date.toLocaleDateString(undefined, { month: "long", year: date.getFullYear() === today.getFullYear() ? undefined : "numeric" })}
          <motion.span animate={{ rotate: view === "month" ? 180 : 0 }} transition={SPRING} style={{ display: "inline-flex" }}><ChevronDown size={20} /></motion.span>
        </button>}
        actions={<>
          {cals.some((c) => c.data.sync) && <button className="m3-icon" title="Sync calendars" onClick={async () => { setSyncing(true); try { const errs = await api.calendarSyncNow(); errs.forEach((e) => app.toast(e, "error")); await load(); } finally { setSyncing(false); } }}><RefreshCw size={20} className={syncing ? "spin" : ""} /></button>}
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
  const title = view === "month" ? date.toLocaleDateString(undefined, { month: "long", year: "numeric" })
    : view === "day" ? date.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" })
    : `${dayList[0].toLocaleDateString(undefined, { day: "numeric", month: "short" })} - ${dayList[dayList.length - 1].toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" })}`;

  const openEvent = (o: Occurrence) => {
    const rec = events.find((e) => e.id === o.recId);
    if (rec) app.openDialog("event", { event: rec });
  };
  const newAt = (t: number, allDay = false) => app.openDialog("event", { event: { id: 0, kind: "event", parentId: 0, data: { start: t, end: allDay ? t + DAY : t + app.setting<number>("cal.defaultLength") * 60_000, allDay } } });

  const evChip = (o: Occurrence, extra?: React.CSSProperties) => (
    <div key={o.key} className="ev-chip" style={{ background: calColor(cals, o.calId), ...extra }} title={`${o.data.title}${o.data.location ? " - " + o.data.location : ""}`}
      onClick={(e) => { e.stopPropagation(); openEvent(o); }}
      onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); showMenu(e.clientX, e.clientY, [
        { label: "Edit...", onClick: () => openEvent(o) },
        { label: "Duplicate", onClick: async () => { const rec = events.find((x) => x.id === o.recId); if (rec) { await api.saveRecord({ ...rec, id: 0, data: { ...rec.data, title: rec.data.title + " (copy)" } }); load(); } } },
        { label: "Move to Calendar", submenu: cals.map((c) => ({ label: c.data.name, color: c.data.color, onClick: async () => { const rec = events.find((x) => x.id === o.recId); if (rec) { await api.saveRecord({ ...rec, parentId: c.id }); load(); } } })) },
        { separator: true },
        { label: o.data.repeat !== "none" ? "Delete All Occurrences" : "Delete", onClick: async () => { await api.deleteRecord(o.recId); load(); } },
      ]); }}>
      {!o.data.allDay && <span className="ev-time">{fmtTime(o.start)}</span>} {o.data.title}
      {o.data.repeat !== "none" && <Repeat size={10} />}{o.data.reminder != null && <Bell size={10} />}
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

  const names = Array.from({ length: 7 }, (_, i) => new Date(2023, 0, 1 + ((i + weekStart) % 7)).toLocaleDateString(undefined, { weekday: "long" }));
  const monthView = (
    <div className="month-view">
      <div className="mv-head">{names.map((n) => <div key={n}>{n}</div>)}</div>
      <div className={"mv-grid" + (view === "multiweek" ? " four" : "")}>
        {dayList.map((d) => {
          const dayOcc = shownOcc.filter((o) => o.start < d.getTime() + DAY && o.end > d.getTime());
          return (
            <div key={d.getTime()} className={"mv-cell" + (view === "month" && d.getMonth() !== date.getMonth() ? " other" : "") + (sameDay(d, Date.now()) ? " today" : "") + (sameDay(d, date) ? " sel" : "")}
              onClick={() => { setDate(d); if (phone) { slide.current = 0; setPhoneView("day"); } }} onDoubleClick={() => newAt(d.getTime() + 9 * 3600_000)}>
              <div className="mv-date">{d.getDate() === 1 ? d.toLocaleDateString(undefined, { day: "numeric", month: "short" }) : d.getDate()}{app.setting("cal.weekNumbers") && d.getDay() === weekStart && <span className="wk">W{weekNumber(d)}</span>}</div>
              {dayOcc.slice(0, 4).map((o) => evChip(o))}
              {dayOcc.length > 4 && <div className="more muted small">+{dayOcc.length - 4} more</div>}
            </div>
          );
        })}
      </div>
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
          <button className="btn" onClick={() => app.openDialog("task", { task: { id: 0, kind: "task", parentId: 0, data: {} } })}><ListTodo size={15} /> New Task</button>
          <span className="tb-sep" />
          <button className="btn" onClick={() => setDate(startOfDay(Date.now()))}>Today</button>
          <button className="icon-btn" onClick={() => step(-1)} title="Previous"><ChevronLeft size={17} /></button>
          <button className="icon-btn" onClick={() => step(1)} title="Next"><ChevronRight size={17} /></button>
          <h2 className="cal-title">{title}</h2>
          <div className="grow" />
          <div className="ab-search small"><Search size={13} /><input placeholder="Search events" value={q} onChange={(e) => setQ(e.target.value)} /></div>
          <div className="seg">
            {[["day", "Day"], ["week", "Week"], ["multiweek", "Multiweek"], ["month", "Month"]].map(([k, l]) => (
              <button key={k} className={view === k ? "on" : ""} onClick={() => app.setSetting("cal.view", k)}>{l}</button>
            ))}
          </div>
        </div>
        <div className="cal-grid-host" onTouchStart={phone ? touchStart : undefined} onTouchEnd={phone ? touchEnd : undefined}>
          {view === "month" || view === "multiweek" ? monthView : timeGrid}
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
  const cur = tasks.find((t) => t.id === sel);
  const toggleDone = async (t: Rec<TaskData>) => {
    await api.saveRecord({ ...t, data: { ...t.data, completed: !t.data.completed, percent: t.data.completed ? 0 : 100, completedAt: t.data.completed ? null : Date.now() } });
    load();
  };
  const addQuick = async () => {
    if (!quick.trim() || !cals.length) return;
    await api.saveRecord({ id: 0, kind: "task", parentId: (cals.find((c) => c.data.sync) || cals[0]).id, data: { title: quick.trim(), due: null, priority: 5, percent: 0, completed: false, description: "" } });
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
          {list.length === 0 && (phone ? <EmptyState title={filter === "completed" ? "Nothing done yet" : "All clear"} text={filter === "completed" ? undefined : "Add a task above, or tap New task."} /> : <div className="empty-note">No tasks here.</div>)}
          {list.map((t, i) => (
            <div key={t.id} className={"task-row" + (sel === t.id && !phone ? " selected" : "") + (t.data.completed ? " done" : "") + (!t.data.completed && t.data.due && t.data.due < now ? " overdue" : "") + (phone && i < 16 ? " row-in" : "")}
              style={phone && i < 16 ? { animationDelay: `${i * 30}ms` } : undefined}
              onClick={() => (phone ? app.openDialog("task", { task: t }) : setSel(t.id))} onDoubleClick={() => app.openDialog("task", { task: t })}
              onContextMenu={(e) => { e.preventDefault(); setSel(t.id); showMenu(e.clientX, e.clientY, [
                { label: "Edit...", onClick: () => app.openDialog("task", { task: t }) },
                { label: t.data.completed ? "Mark Not Completed" : "Mark Completed", onClick: () => toggleDone(t) },
                { label: "Priority", submenu: [[1, "High"], [5, "Normal"], [9, "Low"]].map(([p, l]) => ({ label: String(l), checked: t.data.priority === p, radio: true, onClick: async () => { await api.saveRecord({ ...t, data: { ...t.data, priority: Number(p) } }); load(); } })) },
                { label: "Progress", submenu: [0, 25, 50, 75, 100].map((p) => ({ label: `${p}%`, checked: t.data.percent === p, radio: true, onClick: async () => { await api.saveRecord({ ...t, data: { ...t.data, percent: p, completed: p === 100 } }); load(); } })) },
                { separator: true },
                { label: "Delete", onClick: async () => { await api.deleteRecord(t.id); setSel(null); load(); } },
              ]); }}>
              <motion.span className="tc-done" whileTap={{ scale: 0.7 }} onClick={(e) => { e.stopPropagation(); try { navigator.vibrate?.(8); } catch {} toggleDone(t); }}>
                {t.data.completed
                  ? <motion.span key="d" initial={{ scale: 0.3, rotate: -30 }} animate={{ scale: 1, rotate: 0 }} transition={SPRING} style={{ display: "inline-flex" }}><CheckCircle2 size={phone ? 24 : 16} className="ok-icon" /></motion.span>
                  : <Circle size={phone ? 24 : 16} />}
              </motion.span>
              <span className="tc-prio">{t.data.priority <= 3 ? "!" : t.data.priority >= 7 ? "↓" : ""}</span>
              <span className="tc-title ellipsis">{t.data.title}</span>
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
              <div key={o.key} className="tp-event" onClick={() => { const rec = events.find((e) => e.id === o.recId); if (rec) app.openDialog("event", { event: rec }); }}>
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
          if (e.key === "Enter" && quick.trim() && cals.length) { await api.saveRecord({ id: 0, kind: "task", parentId: cals[0].id, data: { title: quick.trim(), due: null, priority: 5, percent: 0, completed: false, description: "" } }); setQuick(""); load(); }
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

export function ReminderWatcher() {
  const app = useApp();
  const [alarms, setAlarms] = useState<Occurrence[]>([]);
  const dismissed = useRef<Record<string, number>>(JSON.parse(localStorage.getItem("pw.dismissed") || "{}"));
  useEffect(() => {
    if (app.boot?.screenshot) return;
    const tick = async () => {
      if (!app.setting<boolean>("cal.alarmPopups")) return;
      const evs = await api.records<EventData>("event");
      const now = Date.now();
      const occ = expandEvents(evs, now - 3600_000, now + 2 * DAY).filter((o) => o.data.reminder != null);
      const due = occ.filter((o) => {
        const at = o.start - (o.data.reminder || 0) * 60_000;
        const d = dismissed.current[o.key];
        return now >= at && o.end > now - 600_000 && (!d || (d > 0 && now >= d));
      });
      setAlarms((cur) => {
        const keys = new Set(cur.map((c) => c.key));
        return [...cur, ...due.filter((d) => !keys.has(d.key))];
      });
    };
    tick();
    const t = setInterval(tick, 30_000);
    return () => clearInterval(t);
  }, [app.boot]);
  const persist = () => localStorage.setItem("pw.dismissed", JSON.stringify(dismissed.current));
  const dismiss = (o: Occurrence) => { dismissed.current[o.key] = -1; persist(); setAlarms((a) => a.filter((x) => x.key !== o.key)); };
  const snooze = (o: Occurrence, mins: number) => { dismissed.current[o.key] = Date.now() + mins * 60_000; persist(); setAlarms((a) => a.filter((x) => x.key !== o.key)); };
  if (!alarms.length) return null;
  return (
    <Dialog title={`${alarms.length} Reminder${alarms.length > 1 ? "s" : ""}`} onClose={() => alarms.forEach((a) => snooze(a, 5))} width={460}
      footer={<><button className="btn" onClick={() => alarms.forEach((a) => snooze(a, 15))}>Snooze All 15 min</button><button className="btn primary" onClick={() => alarms.forEach(dismiss)}>Dismiss All</button></>}>
      {alarms.map((o) => (
        <div key={o.key} className="alarm-row">
          <Bell size={18} className="alarm-icon" />
          <div className="grow">
            <b>{o.data.title}</b>
            <div className="muted small">{new Date(o.start).toLocaleString(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit", day: "numeric", month: "short" })}{o.data.location && ` · ${o.data.location}`}</div>
          </div>
          <select defaultValue="" onChange={(e) => e.target.value && snooze(o, Number(e.target.value))}>
            <option value="">Snooze...</option><option value="5">5 minutes</option><option value="15">15 minutes</option><option value="60">1 hour</option><option value="1440">1 day</option>
          </select>
          <button className="btn small" onClick={() => dismiss(o)}>Dismiss</button>
        </div>
      ))}
    </Dialog>
  );
}

export { Download };
