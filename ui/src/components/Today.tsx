// Today: one page to plan a day. Meetings and planned tasks on the hours, what there is to do,
// emails that wait for a reply or come back from their snooze, and notes.
import React, { useEffect, useMemo, useRef, useState } from "react";
import { AlarmClock, CalendarPlus, Check, ChevronLeft, ChevronRight, MapPin, MoreHorizontal, Plus, Sunrise, Users, Video, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { api, errText, MsgHeader, Rec } from "../api";
import { useApp } from "../store";
import { addDays, atHour, DAY, EventData, expandEvents, fmtDate, fmtTime, Occurrence, sameDay, startOfDay, usePhone, useWide } from "../util";
import { BIRTHDAYS } from "../meet";
import { calColor, CalData, deleteTask, finishTask, joinLink, layoutLanes, MiniMonth, TaskData, taskHome, useCalData } from "./Calendar";
import { usualCalendar } from "./EventEditor";
import { menuAt, MenuItem, showMenu } from "./Menu";
import { useMailActions } from "../mailActions";
import { useSnooze, useWaiting } from "./Productivity";
import { Fab, useScrollingDown } from "./Phone";
import { newNoteTab, openNote } from "./Notes";
import { noteGist, noteName, useNotes } from "../notes";
import { SPRING } from "../motion";
import { parseQuick, Quick } from "../quick";

type App = ReturnType<typeof useApp>;
type Task = Rec<TaskData>;
const HOUR = 3_600_000;
const MIN = 60_000;

/** The time, again every half minute. */
function useClock() {
  const [now, setNow] = useState(Date.now());
  useEffect(() => { const t = setInterval(() => setNow(Date.now()), 30_000); return () => clearInterval(t); }, []);
  return now;
}

const dayName = (t: number, now = Date.now()) => {
  const n = Math.round((startOfDay(t).getTime() - startOfDay(now).getTime()) / DAY);
  return n === 0 ? "Today" : n === 1 ? "Tomorrow" : n === -1 ? "Yesterday" : new Date(t).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short", ...(new Date(t).getFullYear() !== new Date(now).getFullYear() ? { year: "numeric" } : {}) });
};
const REPEATS: Record<Quick["repeat"], string> = { none: "", daily: "every day", weekdays: "every weekday", weekly: "every week", monthly: "every month", yearly: "every year" };

// ---------------------------------------------------------------- adding in plain words

/** One line that understands "Call Tom Friday 14:00". What it understood stands below it. */
export function QuickAdd({ cals, load, day, events = false, placeholder = "Add a task", className = "", inputRef }: { cals: Rec<CalData>[]; load: () => void; day?: Date; events?: boolean; placeholder?: string; className?: string; inputRef?: React.RefObject<HTMLInputElement> }) {
  const app = useApp();
  const phone = usePhone();
  const [text, setText] = useState("");
  /** the words as they are, without a day or a time in them */
  const [plain, setPlain] = useState(false);
  const [kind, setKind] = useState<null | "task" | "event">(null);
  const read = parseQuick(text, Date.now(), events);
  const q: Quick = plain ? { title: text.trim(), at: null, timed: false, end: null, repeat: "none", high: false, found: [] } : read;
  const what = !events ? "task" : kind || (q.end || q.repeat !== "none" ? "event" : "task");
  const saving = useRef(false);
  const add = async () => {
    if (!q.title || !cals.length || saving.current) return;
    saving.current = true;
    try {
      const base = q.at ?? (day ? day.getTime() : null);
      if (what === "event") {
        const start = base ?? startOfDay(Date.now()).getTime(), allDay = !q.timed;
        const end = q.end ?? (allDay ? addDays(new Date(start), 1).getTime() : start + app.setting<number>("cal.defaultLength") * MIN);
        await api.saveRecord({ id: 0, kind: "event", parentId: usualCalendar(cals), data: { title: q.title, start, end, allDay, repeat: q.repeat, rrule: "", repeatUntil: null, reminder: allDay ? null : app.setting<number>("cal.defaultReminder"), location: "", description: "", status: "confirmed", category: "", guests: [] } });
      } else {
        // a day without a time is due in the afternoon
        const due = base === null ? null : q.timed ? base : atHour(base, 17);
        await api.saveRecord({ id: 0, kind: "task", parentId: taskHome(cals), data: { title: q.title, due, start: null, priority: q.high ? 1 : 5, percent: 0, completed: false, description: "", uid: crypto.randomUUID() } });
      }
      const at = q.at ?? null;
      setText(""); setPlain(false); setKind(null);
      load();
      // it went to a day that isn't on the screen
      if (day && at !== null && !sameDay(at, day)) app.toast(`Added for ${dayName(at)}`, "ok");
    } catch (e) { app.toast(errText(e), "error"); }
    saving.current = false;
  };
  const when = q.at === null ? "" : `${dayName(q.at)}${q.timed ? `, ${fmtTime(q.at)}${q.end ? ` - ${fmtTime(q.end)}` : ""}` : ""}`;
  const understood = !!text.trim() && (q.found.length > 0 || plain && read.found.length > 0);
  return (
    <div className={"quick-add " + className}>
      <label className="qa-line"><Plus size={phone ? 21 : 16} />
        <input ref={inputRef} aria-label={placeholder} placeholder={placeholder} dir="auto" enterKeyHint="done" value={text} onChange={(e) => { setText(e.target.value); if (!e.target.value.trim()) { setPlain(false); setKind(null); } }}
          onKeyDown={(e) => { if (e.key === "Enter" && !e.nativeEvent.isComposing) { e.preventDefault(); add(); } else if (e.key === "Escape" && text) { e.stopPropagation(); setText(""); } }} />
        {text.trim() && <button className="btn small primary" onClick={add}>Add</button>}
      </label>
      {(understood || (events && !!text.trim())) && (
        <div className="qa-read" aria-live="polite">
          {events && <span className="seg small" role="group" aria-label="What to add">{(["task", "event"] as const).map((k) => <button key={k} aria-pressed={what === k} className={what === k ? "on" : ""} onClick={() => setKind(k)}>{k === "task" ? "Task" : "Event"}</button>)}</span>}
          {understood && !plain && <button className="qa-when" title="Keep these words in the title instead" onClick={() => setPlain(true)}>
            <span>{[when, REPEATS[q.repeat], q.high ? "important" : ""].filter(Boolean).join(", ")}</span><X size={13} /></button>}
          {plain && <button className="link-btn" onClick={() => setPlain(false)}>Read the date from the words</button>}
        </div>
      )}
    </div>
  );
}

// ---------------------------------------------------------------- the day

/** A task that has its place on the hours is an event with the same title that knows its task. */
const planOf = (t: Task, occ: Occurrence[]) => occ.find((o) => !o.data.allDay && ((o.data.taskId === t.id && !!t.id) || (!!o.data.taskUid && o.data.taskUid === t.data.uid)));

/** Where there is room between `from` and `to`, in steps of half an hour. */
export function openSlots(busy: [number, number][], from: number, to: number, len: number, most: number): number[] {
  const out: number[] = [];
  for (let t = Math.ceil(from / (30 * MIN)) * 30 * MIN; t + len <= to && out.length < most; t += 30 * MIN) if (!busy.some(([a, b]) => a < t + len && b > t)) out.push(t);
  return out;
}

function useDay(date: Date) {
  const app = useApp();
  const cal = useCalData();
  const waiting = useWaiting();
  const notes = useNotes();
  const [snoozed, setSnoozed] = useState<MsgHeader[]>([]);
  useEffect(() => { api.snoozed().then((l) => setSnoozed(l || [])).catch(() => {}); }, [app.dataVersion]);
  const now = useClock();
  const from = date.getTime(), to = addDays(date, 1).getTime(), isToday = sameDay(date, now);
  const occ = useMemo(() => [...cal.birthdaysIn(from, to), ...expandEvents(cal.events, from, to)].sort((a, b) => a.start - b.start || a.end - b.end), [cal.events, cal.birthdaysIn, from, to]);
  const timed = occ.filter((o) => !o.data.allDay), allDay = occ.filter((o) => o.data.allDay);
  const top = cal.tasks.filter((t) => !t.data.parentUid || !cal.tasks.some((x) => x.data.uid === t.data.parentUid && (!x.data.completed || t.data.completed)));
  const of = (t: Task) => (t.data.due ? t.data.due >= from && t.data.due < to : false) || !!planOf(t, timed);
  // what is late comes first, then what has its hour
  const rank = (t: Task) => (planOf(t, timed) ? 1 : t.data.due && t.data.due < from ? 0 : 2);
  const order = (a: Task, b: Task) => rank(a) - rank(b) || (planOf(a, timed)?.start ?? 0) - (planOf(b, timed)?.start ?? 0) || (a.data.due ?? Infinity) - (b.data.due ?? Infinity) || a.data.priority - b.data.priority || a.id - b.id;
  const open = top.filter((t) => !t.data.completed);
  const tasks = open.filter((t) => of(t) || (isToday && !!t.data.due && t.data.due < from)).sort(order);
  const later = open.filter((t) => !t.data.due && !planOf(t, timed)).sort((a, b) => a.data.priority - b.data.priority || b.id - a.id);
  const done = top.filter((t) => t.data.completed && (t.data.completedAt ? sameDay(t.data.completedAt, date) : of(t)));
  const wait = (waiting.list || []).filter((w) => (isToday ? true : w.due >= from && w.due < to));
  const back = snoozed.filter((m) => m.snoozeUntil >= from && m.snoozeUntil < to).sort((a, b) => a.snoozeUntil - b.snoozeUntil);
  const shownNotes = notes.filter((n) => !n.deleted && ((n.remind && n.remind >= from && n.remind < to) || (isToday && n.pinned))).sort((a, b) => Number(!!b.remind) - Number(!!a.remind) || b.updated - a.updated).slice(0, 4);
  return { ...cal, now, from, to, isToday, occ, timed, allDay, tasks, later, done, wait, waiting, back, notes: shownNotes };
}
type Day = ReturnType<typeof useDay>;

/** "Free until 11:00", "Seminar until 11:30", "Nothing more today" */
function headline(d: Day): string {
  const real = d.timed.filter((o) => o.data.status !== "tentative" || o.data.guests);
  if (!d.isToday) return real.length ? `${real.length === 1 ? "One thing" : `${real.length} things`} on the calendar, the first at ${fmtTime(real[0].start)}.` : "Nothing on the calendar yet.";
  const on = real.filter((o) => o.start <= d.now && o.end > d.now), next = real.find((o) => o.start > d.now);
  if (on.length) return `${on[on.length - 1].data.title || "Event"} until ${fmtTime(on[on.length - 1].end)}.`;
  if (next) { const m = Math.ceil((next.start - d.now) / MIN); return m <= 60 ? `${next.data.title || "Event"} in ${m} minute${m === 1 ? "" : "s"}.` : `Free until ${fmtTime(next.start)}.`; }
  return real.length ? "Nothing more on the calendar today." : "Nothing on the calendar today.";
}

// the sky over the page: the sun stands where the day is
const RIDGE = "M0 62 L58 47 L96 53 L172 25 L214 40 L262 30 L330 55 L402 42 L446 48 L540 14 L584 32 L632 22 L716 52 L790 39 L838 46 L930 8 L978 30 L1034 18 L1124 50 L1200 36 V80 H0 Z";
const SNOW = "M172 25 L214 40 L262 30 L290 41 L262 39 L240 46 L214 47 L190 40 L172 38 L146 43 Z M540 14 L584 32 L632 22 L668 36 L632 34 L608 42 L584 41 L560 32 L540 30 L506 36 Z M930 8 L978 30 L1034 18 L1072 33 L1034 31 L1008 40 L978 39 L950 28 L930 26 L890 27 Z";
function Sky({ now, still, small }: { now: number; still: boolean; small: boolean }) {
  const d = new Date(now), h = d.getHours() + d.getMinutes() / 60;
  const phase = still ? "day" : h < 5.5 || h >= 20.5 ? "night" : h < 8.5 ? "dawn" : h < 17 ? "day" : "dusk";
  // from left to right between 6 and 20 o'clock, highest at one
  const k = Math.min(1, Math.max(0, (h - 6) / 14)), x = small ? 66 + k * 26 : 40 + k * 56, y = 84 - Math.sin(k * Math.PI) * 58;
  return (
    <div className={"sky " + phase} aria-hidden="true">
      {!still && phase !== "night" && <i className="sun" style={{ left: `${x}%`, top: `${y}%` }} />}
      <svg viewBox="0 0 1200 80" preserveAspectRatio="none"><path className="ridge" d={RIDGE} /><path className="snow" d={SNOW} /><path className="dune" d="M0 80 V72 C180 58 330 78 520 70 S860 56 1200 70 V80 Z" /></svg>
    </div>
  );
}

export function TodayTab() {
  const app = useApp();
  const phone = usePhone(), wide = useWide();
  const actions = useMailActions();
  const [date, setDate] = useState(startOfDay(Date.now()));
  const d = useDay(date);
  const shownToday = useRef(startOfDay(Date.now()).getTime());
  // the page goes with the clock: left open overnight, it shows the new day
  useEffect(() => { const t = startOfDay(d.now).getTime(); if (t !== shownToday.current) { if (date.getTime() === shownToday.current) setDate(new Date(t)); shownToday.current = t; } }, [d.now]); // eslint-disable-line react-hooks/exhaustive-deps
  const quick = useRef<HTMLInputElement>(null);
  const page = useRef<HTMLDivElement>(null);
  const down = useScrollingDown(page, ".today-page");
  const step = (n: number) => setDate((x) => startOfDay(addDays(x, n)));
  const show = (o: Occurrence) => {
    if (o.calId === BIRTHDAYS) { app.openTab({ id: "addressbook", kind: "addressbook", title: "Address Book", params: { contact: -o.recId } }); return; }
    const rec = d.allEvents.find((e) => e.id === o.recId);
    if (rec) app.openDialog("eventView", { event: { ...rec, day: o } });
  };
  const newEvent = (start?: number) => app.openDialog("event", { event: { id: 0, kind: "event", parentId: 0, data: start ? { start, end: start + app.setting<number>("cal.defaultLength") * MIN } : d.isToday ? {} : { start: atHour(date.getTime(), 9), end: atHour(date.getTime(), 9) + app.setting<number>("cal.defaultLength") * MIN } } });
  const busy = d.timed.map((o) => [o.start, o.end] as [number, number]);

  // ---- giving a task a time of the day
  const plan = async (t: Task, start: number) => {
    const had = planOf(t, d.timed), len = had ? had.end - had.start : app.setting<number>("cal.defaultLength") * MIN;
    try {
      const old = had && !had.repeats ? d.allEvents.find((e) => e.id === had.recId) : undefined;
      if (old) await api.saveRecord({ ...old, data: { ...old.data, start, end: start + len } });
      else await api.saveRecord({ id: 0, kind: "event", parentId: usualCalendar(d.cals), data: { title: t.data.title, start, end: start + len, allDay: false, repeat: "none", rrule: "", repeatUntil: null, reminder: null, location: "", description: "", status: "confirmed", category: "", guests: [], taskId: t.id, taskUid: t.data.uid || "" } });
      d.load();
    } catch (e) { app.toast(errText(e), "error"); }
  };
  const unplan = async (t: Task) => { const had = planOf(t, d.timed); if (had) { try { await api.deleteRecord(had.recId); d.load(); } catch (e) { app.toast(errText(e), "error"); } } };
  const due = async (list: Task[], at: number | null) => {
    try {
      for (const t of list) await api.saveRecord({ ...t, data: { ...t.data, due: at } });
      d.load();
      app.toast(`${list.length === 1 ? "Task" : `${list.length} tasks`} moved ${at === null ? "to no day" : `to ${dayName(at).toLowerCase().replace(/^(\w{3}),/, (m) => m[0].toUpperCase() + m.slice(1))}`}`, "ok", { label: "Undo", run: async () => { for (const t of list) await api.saveRecord(t); d.load(); } });
    } catch (e) { app.toast(errText(e), "error"); }
  };
  /** the same time on another day; tasks without one are due in the afternoon */
  const on = (t: Task, day: Date) => { const x = new Date(day), was = t.data.due ? new Date(t.data.due) : null; x.setHours(was ? was.getHours() : 17, was ? was.getMinutes() : 0, 0, 0); return x.getTime(); };
  const kids = (t: Task) => (t.data.uid ? d.allTasks.filter((x) => x.data.parentUid === t.data.uid && x.parentId === t.parentId) : []);
  const planItems = (t: Task): MenuItem[] => {
    const len = app.setting<number>("cal.defaultLength") * MIN, ds = app.setting<number>("cal.dayStart"), de = app.setting<number>("cal.dayEnd");
    const start = Math.max(atHour(date.getTime(), ds), d.isToday ? d.now : 0);
    // in the evening there is still the rest of the day
    const end = Math.max(atHour(date.getTime(), de), d.isToday ? Math.min(d.now + 4 * HOUR, d.to) : 0);
    const free = openSlots(busy, start, end, len, 6), had = planOf(t, d.timed);
    return [
      ...(free.length ? free.map((s) => ({ label: `${fmtTime(s)} - ${fmtTime(s + len)}`, onClick: () => plan(t, s) })) : [{ label: "No free time left on this day", disabled: true }]),
      { separator: true },
      { label: "Another time...", onClick: () => app.openDialog("pickTime", { title: "When will you do it?", okLabel: "Plan", onPick: (at: number) => plan(t, at) }) },
      ...(had ? [{ label: "Take it off the hours", onClick: () => unplan(t) }] : []),
    ];
  };
  const taskMenu = (t: Task): MenuItem[] => [
    { label: "Edit...", onClick: () => app.openDialog("task", { task: t }) },
    { label: "Plan a time", submenu: planItems(t) },
    { separator: true },
    ...([["Due today", new Date()], ["Due tomorrow", addDays(new Date(), 1)], ["Due next week", addDays(new Date(), 7)]] as [string, Date][]).filter(([, x]) => !t.data.due || !sameDay(t.data.due, x)).map(([label, x]) => ({ label, onClick: () => due([t], on(t, x)) })),
    ...(t.data.due ? [{ label: "No day", onClick: () => due([t], null) }] : []),
    { separator: true },
    { label: "Delete", onClick: async () => { await unplan(t); await deleteTask(app, t, kids(t)); d.load(); } },
  ];
  const finish = (t: Task) => { try { navigator.vibrate?.(8); } catch { /* no motor */ } finishTask(app, d.allTasks, t, d.load); };

  const taskRow = (t: Task) => {
    const at = planOf(t, d.timed), late = !t.data.completed && !!t.data.due && t.data.due < startOfDay(d.now).getTime(), parts = kids(t), has = (n: number) => new Date(n).getHours() !== 17 || new Date(n).getMinutes() !== 0;
    const meta = [at ? `${fmtTime(at.start)} - ${fmtTime(at.end)}` : late ? `Late, ${dayName(t.data.due!, d.now)}` : t.data.due && sameDay(t.data.due, date) && has(t.data.due) ? `by ${fmtTime(t.data.due)}` : "", parts.length ? `${parts.filter((k) => k.data.completed).length} of ${parts.length}` : ""].filter(Boolean).join(", ");
    return (
      <motion.li layout="position" key={t.id} transition={SPRING} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0, transition: { duration: 0.12 } }} className={"td-task" + (t.data.completed ? " done" : "") + (late && !at ? " late" : "")}
        draggable={!phone && !t.data.completed} onDragStartCapture={(e) => { const x = e as unknown as React.DragEvent; x.dataTransfer.setData("text/plain", t.data.title); x.dataTransfer.effectAllowed = "move"; held = { task: t }; }} onDragEndCapture={() => { held = null; }}
        onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, taskMenu(t)); }}>
        <button className="tick" role="checkbox" aria-checked={t.data.completed} aria-label={t.data.title} onClick={() => finish(t)}>{t.data.completed && <Check size={phone ? 15 : 12} strokeWidth={3.2} />}</button>
        <button className="td-name" dir="auto" onClick={() => app.openDialog("task", { task: t })}><span className="ellipsis">{t.data.priority <= 3 && !t.data.completed && <b className="hot" aria-label="Important">!</b>}{t.data.title}</span>{meta && <small>{meta}</small>}</button>
        {!t.data.completed && !phone && <button className="icon-btn" title="Plan a time for it" aria-label={`Plan a time for ${t.data.title}`} onClick={(e) => menuAt(e.currentTarget, planItems(t))}><CalendarPlus size={16} /></button>}
        {!t.data.completed && <button className={phone ? "m3-icon" : "icon-btn"} title="More" aria-label={`More for ${t.data.title}`} onClick={(e) => menuAt(e.currentTarget, taskMenu(t))}><MoreHorizontal size={phone ? 20 : 16} /></button>}
      </motion.li>
    );
  };

  const [all, setAll] = useState(false);
  const left = d.tasks.filter((t) => !planOf(t, d.timed) || d.isToday);
  const tomorrow = startOfDay(addDays(new Date(d.now), 1));
  const lists = (
    <div className="td-lists">
      <section aria-labelledby="td-tasks">
        <header><h2 id="td-tasks">Tasks</h2>{d.done.length > 0 && <span className="muted">{d.done.length} done</span>}<span className="grow" />
          {d.isToday && left.length > 0 && new Date(d.now).getHours() >= 15 && <button className="link-btn" onClick={() => due(left, atHour(tomorrow.getTime(), 17))}>Move the rest to tomorrow</button>}</header>
        <QuickAdd cals={d.cals} load={d.load} day={date} events inputRef={quick} placeholder={phone ? "Add a task or an event" : "Add a task or an event, like: Call Tom Friday 14:00"} />
        <ul className="td-list"><AnimatePresence initial={false}>{[...d.tasks, ...d.done].map(taskRow)}</AnimatePresence></ul>
        {!d.tasks.length && !d.done.length && <p className="td-none">{d.isToday ? "Nothing to do today." : "No task for this day yet."}</p>}
        {d.later.length > 0 && <>
          <h3>Without a day</h3>
          <ul className="td-list">{(all ? d.later : d.later.slice(0, 3)).map(taskRow)}</ul>
          {d.later.length > 3 && <button className="link-btn td-more" onClick={() => setAll(!all)}>{all ? "Show fewer" : `Show all ${d.later.length}`}</button>}
        </>}
      </section>
      {d.wait.length > 0 && (
        <section aria-labelledby="td-wait">
          <header><h2 id="td-wait">Waiting for a reply</h2></header>
          <ul className="td-list">{d.wait.slice(0, 6).map((w) => (
            <li key={w.key} className="td-mail">
              <button className="td-name" onClick={() => (w.mail ? actions.openInTab({ id: w.mail, subject: w.subject } as MsgHeader) : app.toast("That email isn't here any more. It was deleted.", "error"))}><span className="ellipsis">{w.to || "Nobody"}</span><small className={"ellipsis" + (w.due <= d.now ? " late" : "")}>{w.due <= d.now ? "No reply yet" : fmtDate(w.sent)}: {w.subject || "(no subject)"}</small></button>
              {w.mail > 0 && !w.theirs && <button className="btn small" onClick={() => actions.reply(w.mail)}>Follow up</button>}
              <button className={phone ? "m3-icon" : "icon-btn"} title="Change the reminder" aria-label={`Change the reminder for ${w.subject}`} onClick={(e) => menuAt(e.currentTarget, d.waiting.change(w))}><MoreHorizontal size={phone ? 20 : 16} /></button>
            </li>))}</ul>
          {d.wait.length > 6 && <button className="link-btn td-more" onClick={() => app.openTab({ id: "waiting", kind: "waiting", title: "Waiting for a reply" })}>Show all {d.wait.length}</button>}
        </section>
      )}
      {d.back.length > 0 && <Back d={d} phone={phone} />}
      {(d.notes.length > 0 || d.isToday) && (
        <section aria-labelledby="td-notes">
          <header><h2 id="td-notes">Notes</h2><span className="grow" /><button className={phone ? "m3-icon" : "icon-btn"} title="New note" aria-label="New note" onClick={() => newNoteTab(app)}><Plus size={phone ? 21 : 17} /></button></header>
          {d.notes.length > 0 ? <div className="td-notes">{d.notes.map((n) => <button key={n.sid} onClick={() => openNote(app, n.sid)} dir="auto"><b className="ellipsis">{noteName(n)}</b><span>{noteGist(n)}</span>{n.remind && n.remind >= d.from && n.remind < d.to && <small><AlarmClock size={13} /> {fmtTime(n.remind)}</small>}</button>)}</div>
            : <p className="td-none">Pin a note to keep it here.</p>}
        </section>
      )}
    </div>
  );

  const soon = d.isToday ? d.timed.find((o) => joinLink(o.data) && o.end > d.now && o.start - d.now < 15 * MIN) : undefined;
  const title = d.isToday ? "Today" : dayName(date.getTime(), d.now);
  const head = (
    <header className="td-head">
      <Sky now={d.now} still={!d.isToday} small={phone && !wide} />
      <div className="td-date">
        <h1>{date.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" })}</h1>
        <p>{headline(d)}{d.isToday && d.tasks.length > 0 && ` ${d.tasks.length === 1 ? "One task" : `${d.tasks.length} tasks`} to do.`}</p>
        {d.allDay.length > 0 && <div className="td-allday">{d.allDay.map((o) => <button key={o.key} onClick={() => show(o)}><i style={{ background: calColor(d.cals, o.calId) }} /><span className="ellipsis">{o.data.title || "Event"}</span></button>)}</div>}
      </div>
      <div className="td-go">
        {soon && <button className="btn primary" onClick={() => api.openExternal(joinLink(soon.data)).catch((e) => app.toast(errText(e), "error"))}><Video size={16} /> Join {soon.data.title}</button>}
        <button className="icon-btn" title="The day before" aria-label="The day before" onClick={() => step(-1)}><ChevronLeft size={19} /></button>
        <button className="btn" disabled={d.isToday} onClick={() => setDate(startOfDay(Date.now()))}>Today</button>
        <button className="icon-btn" title="The next day" aria-label="The next day" onClick={() => step(1)}><ChevronRight size={19} /></button>
      </div>
    </header>
  );

  if (phone && !wide) {
    return (
      <div className="today-page small" ref={page} aria-label={title}>
        {head}
        <Agenda d={d} show={show} />
        {lists}
        <Morning />
        <Fab icon={<Plus size={24} />} label="New event" small={down} onClick={() => newEvent()} />
      </div>
    );
  }
  return (
    <div className="today-tab">
      {!phone && <aside className="cal-side today-side">
        <MiniMonth date={date} onPick={(x) => setDate(startOfDay(x))} weekStart={app.setting("cal.weekStart")} />
        <Morning />
      </aside>}
      <main className="today-page" aria-label={title}>
        {head}
        <div className="td-cols">
          <Hours d={d} date={date} show={show} plan={plan} newEvent={newEvent} />
          {lists}
        </div>
        {phone && <Fab icon={<Plus size={24} />} label="New event" onClick={() => newEvent()} />}
      </main>
    </div>
  );
}

function Back({ d, phone }: { d: Day; phone: boolean }) {
  const actions = useMailActions();
  const { menu } = useSnooze();
  return (
    <section aria-labelledby="td-back">
      <header><h2 id="td-back">Coming back</h2></header>
      <ul className="td-list">{d.back.map((m) => (
        <li key={m.id} className="td-mail">
          <button className="td-name" onClick={() => actions.openInTab(m)}><span className="ellipsis">{m.fromName || m.fromAddr}</span><small className="ellipsis">{fmtTime(m.snoozeUntil)}: {m.subject || "(no subject)"}</small></button>
          <button className={phone ? "m3-icon" : "icon-btn"} title="Change when it comes back" aria-label={`Change when ${m.subject} comes back`} onClick={(e) => menuAt(e.currentTarget, menu([m]))}><MoreHorizontal size={phone ? 20 : 16} /></button>
        </li>))}</ul>
    </section>
  );
}

/** "Tell me about the day each morning at 08:00" */
export function Morning() {
  const app = useApp();
  const at = app.setting<string>("today.brief") || "";
  return (
    <div className="td-morning">
      <label className="toggle-line"><input type="checkbox" checked={!!at} onChange={(e) => app.setSetting("today.brief", e.target.checked ? "08:00" : "")} /> <span><Sunrise size={15} /> Overview each morning</span></label>
      {at && <div className="td-at"><input type="time" aria-label="When the overview comes" value={at} onChange={(e) => e.target.value && app.setSetting("today.brief", e.target.value)} />
        <select aria-label="On which days" value={app.setting("today.briefWork") ? "work" : "all"} onChange={(e) => app.setSetting("today.briefWork", e.target.value === "work")}><option value="all">every day</option><option value="work">Monday to Friday</option></select></div>}
      <p className="muted small">{at ? "A notification with your events, tasks and new emails." : "A notification with what the day brings."}</p>
    </div>
  );
}

// ---------------------------------------------------------------- the hours

/** what is dragged: a task from the list, or one that has its place already */
let held: { task?: Task; block?: Occurrence } | null = null;
const PX = 52;

function Hours({ d, date, show, plan, newEvent }: { d: Day; date: Date; show: (o: Occurrence) => void; plan: (t: Task, at: number) => void; newEvent: (at: number) => void }) {
  const app = useApp();
  const phone = usePhone();
  const [ghost, setGhost] = useState<number | null>(null);
  const grid = useRef<HTMLDivElement>(null);
  const hours = (t: number) => (t - d.from) / HOUR;
  const first = Math.max(0, Math.min(app.setting<number>("cal.dayStart"), ...d.timed.map((o) => Math.floor(hours(Math.max(o.start, d.from))))));
  const last = Math.min(24, Math.max(app.setting<number>("cal.dayEnd"), ...d.timed.map((o) => Math.ceil(hours(Math.min(o.end, d.to)))), d.isToday ? Math.ceil(hours(d.now)) : 0));
  const y = (t: number) => (hours(t) - first) * PX;
  const lanes = layoutLanes(d.timed);
  const len = held?.block ? held.block.end - held.block.start : app.setting<number>("cal.defaultLength") * MIN;
  const at = (clientY: number, snap: number) => { const r = grid.current!.getBoundingClientRect(); return Math.min(d.to - 15 * MIN, Math.max(d.from, d.from + Math.floor((first * 60 + ((clientY - r.top) / PX) * 60) / snap) * snap * MIN)); };
  const taskOf = (o: Occurrence) => (o.data.taskId || o.data.taskUid ? d.allTasks.find((t) => t.id === o.data.taskId || (!!o.data.taskUid && t.data.uid === o.data.taskUid)) : undefined);
  const drop = async (t: number) => {
    const h = held; held = null; setGhost(null);
    if (h?.task) plan(h.task, t);
    else if (h?.block) { const mine = taskOf(h.block); if (mine) plan(mine, t); }
  };
  return (
    <section className="td-hours" aria-label="The hours of the day">
      <div className="td-grid" ref={grid} style={{ height: (last - first) * PX }}
        onDragOver={(e) => { if (!held) return; e.preventDefault(); e.dataTransfer.dropEffect = "move"; setGhost(at(e.clientY, 15)); }} onDragLeave={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node)) setGhost(null); }} onDrop={(e) => { e.preventDefault(); drop(at(e.clientY, 15)); }}
        onDoubleClick={(e) => { if (!(e.target as HTMLElement).closest(".td-ev")) newEvent(at(e.clientY, 30)); }}>
        {Array.from({ length: last - first + 1 }, (_, i) => <div key={i} className="td-hour" style={{ top: i * PX }}><span>{new Date(2020, 0, 1, (first + i) % 24).toLocaleTimeString(undefined, { hour: "numeric", ...(/[AP]M/i.test(fmtTime(0)) ? {} : { minute: "2-digit" }) })}</span></div>)}
        <div className="td-evs">
          {d.timed.map((o) => {
            const L = lanes.get(o.key) || { lane: 0, lanes: 1 }, s = Math.max(o.start, d.from), e = Math.min(o.end, d.to), tall = ((e - s) / HOUR) * PX, mine = taskOf(o), join = joinLink(o.data), place = join && /^https?:/.test(o.data.location || "") ? "Video call" : o.data.location;
            const color = calColor(d.cals, o.calId);
            return (
              <button key={o.key} className={"td-ev" + (o.end <= d.now ? " past" : "") + (mine || o.data.taskUid ? " plan" : "") + (mine?.data.completed ? " done" : "") + (tall < 40 ? " low" : "")} draggable={!!mine && !phone} onDragStart={(ev) => { ev.dataTransfer.setData("text/plain", o.data.title); held = { block: o }; }} onDragEnd={() => { held = null; setGhost(null); }}
                style={{ top: y(s), height: Math.max(22, tall - 3), left: `${(L.lane / L.lanes) * 100}%`, width: `calc(${100 / L.lanes}% - 4px)`, "--ev": color } as React.CSSProperties} onClick={() => show(o)} title={o.data.title}>
                <b className="ellipsis" dir="auto">{mine?.data.completed && <Check size={13} strokeWidth={3} />}{o.data.title || "Event"}</b>
                <span className="ellipsis">{fmtTime(o.start)} - {fmtTime(o.end)}{place && <> <MapPin size={11} /> {place}</>}{!!o.data.guests?.length && <> <Users size={11} /> {o.data.guests.length}</>}</span>
              </button>
            );
          })}
          {ghost !== null && <div className="td-ghost" style={{ top: y(ghost), height: (len / HOUR) * PX - 3 }}>{fmtTime(ghost)}</div>}
          {d.isToday && <div className="td-now" style={{ top: y(d.now) }} />}
        </div>
      </div>
      {!d.timed.length && <p className="td-hint">{phone ? "Nothing planned. Give a task a time with its menu." : "Drag a task here to give it a time, or double-click an hour for a new event."}</p>}
    </section>
  );
}

/** Phone: the same as a list, with the time that is left between two events. */
function Agenda({ d, show }: { d: Day; show: (o: Occurrence) => void }) {
  if (!d.timed.length) return null;
  const nowAt = d.isToday ? d.timed.findIndex((o) => o.end > d.now) : -1;
  let until = 0;
  return (
    <section className="td-agenda" aria-label="Calendar">
      <ol>{d.timed.map((o, i) => {
        const gap = until && o.start - until >= 45 * MIN && (!d.isToday || o.start > d.now) ? o.start - Math.max(until, d.isToday ? d.now : 0) : 0;
        until = Math.max(until, o.end);
        const mins = Math.round(gap / MIN), h = Math.floor(mins / 60), m = Math.floor((mins % 60) / 5) * 5;
        const join = joinLink(o.data), place = join && /^https?:/.test(o.data.location || "") ? "Video call" : o.data.location;
        const done = !!o.data.taskId && !!d.allTasks.find((t) => t.id === o.data.taskId)?.data.completed;
        return (
          <React.Fragment key={o.key}>
            {gap >= 45 * MIN && <li className="gap">{[h && `${h} h`, m && `${m} min`].filter(Boolean).join(" ")} free</li>}
            <li className={(o.end <= d.now ? "past" : "") + (d.isToday && i === nowAt && o.start <= d.now ? " on" : "")}>
              <button onClick={() => show(o)}><time>{fmtTime(o.start)}<small>{fmtTime(o.end)}</small></time><i style={{ background: calColor(d.cals, o.calId) }} /><span><b className="ellipsis" dir="auto">{done && <Check size={14} strokeWidth={3} />} {o.data.title || "Event"}</b>{(place || !!o.data.guests?.length) && <small className="ellipsis">{[place, o.data.guests?.length ? `${o.data.guests.length} guest${o.data.guests.length === 1 ? "" : "s"}` : ""].filter(Boolean).join(", ")}</small>}</span></button>
            </li>
          </React.Fragment>
        );
      })}</ol>
    </section>
  );
}

