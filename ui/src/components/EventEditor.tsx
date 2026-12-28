import React, { useEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, Check, ChevronDown, Clock, HelpCircle, Minus, Repeat, Search, Send, Trash2, UserPlus, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { api, errText, Rec } from "../api";
import { useApp } from "../store";
import { avatarColor, DAY, EventData, expandEvents, fmtTime, fromLocalInput, Guest, initials, Occurrence, startOfDay, toLocalInput, usePhone } from "../util";
import { Busy, freeTimes, guestName, guestOf, sameGuest, Span, whatChanged } from "../meet";
import { SPRING } from "../motion";
import { LEVEL, useBack } from "../back";
import { CalData, MailLink } from "./Calendar";
import { useAddressSuggestions } from "./Compose";
import { Dialog, Field, Toggle } from "./Dialog";
import { RepeatFields, restOfRule, Scope, ScopeDialog } from "./Repeat";
import { Chip, PhoneTopBar } from "./Phone";

export type EventRec = Rec<Partial<EventData>> & { day?: Occurrence };

// ---------------------------------------------------------------- the panel beside the week

/** What the open editor shows in the week: its own time, and when the guests are busy. */
export interface Draft { start: number; end: number; allDay: boolean; title: string; busy: Busy; guests: Guest[]; id: number; plan: number | null }
export interface PanelLink { draft: (d: Draft | null) => void; move: React.MutableRefObject<((start: number, end: number) => void) | null>; dirty: React.MutableRefObject<boolean> }

let openPanel: ((event: EventRec) => void) | null = null;
/** The calendar takes events to edit into its panel while it is on the screen. */
export function panelHost(open: ((event: EventRec) => void) | null) { openPanel = open; }

/** An event to edit: beside the week when the calendar is open on a computer, else in a window. */
export function EventDialog({ event, onClose }: { event: EventRec; onClose: () => void }) {
  const [here] = useState(() => !openPanel);
  useEffect(() => { if (!here) { onClose(); openPanel?.(event); } }, []); // eslint-disable-line react-hooks/exhaustive-deps
  return here ? <EventEditor event={event} onClose={onClose} /> : null;
}

// ---------------------------------------------------------------- guests

export function useHost() {
  const app = useApp();
  const mine = [...app.identities.map((x) => x.data.email), ...app.accounts.map((a) => a.email)].filter(Boolean).map((e) => e.toLowerCase());
  return (d: Partial<EventData>) => !!d.guests?.length && (d.mine === true || (!!d.organizer?.email && mine.includes(d.organizer.email.toLowerCase())));
}

export const ANSWERS: Record<string, [text: string, cls: string, icon: React.ReactNode]> = {
  accepted: ["Coming", "yes", <Check size={15} strokeWidth={2.6} />], tentative: ["Maybe", "maybe", <HelpCircle size={15} strokeWidth={2.4} />],
  declined: ["Not coming", "no", <X size={15} strokeWidth={2.6} />], "": ["No answer yet", "open", <Minus size={15} strokeWidth={2.4} />],
};

export function Face({ g }: { g: Guest }) {
  return <span className="guest-face" aria-hidden style={{ background: avatarColor(g.email.toLowerCase()) }}>{initials(guestName(g))}</span>;
}

function GuestInput({ guests, onAdd }: { guests: Guest[]; onAdd: (g: Guest[]) => void }) {
  const app = useApp();
  const [text, setText] = useState("");
  const [hi, setHi] = useState(0);
  const people = useAddressSuggestions();
  const t = text.trim().toLowerCase();
  const hits = useMemo(() => (t ? people.filter((s) => s.label.toLowerCase().includes(t) && !guests.some((g) => s.value.toLowerCase().includes(g.email.toLowerCase()))).slice(0, 6) : []), [t, people, guests]);
  const take = (raw: string) => {
    const list = people.find((s) => s.isList && s.value.toLowerCase() === raw.trim().toLowerCase());
    const names = list?.members || raw.split(/[,;]/).map((x) => x.trim()).filter(Boolean);
    const good = names.map(guestOf).filter((g): g is Guest => !!g && !guests.some((x) => sameGuest(x, g)));
    if (!good.length) { if (raw.trim() && !names.some((n) => guestOf(n))) app.toast(`"${raw.trim()}" is not an email address.`, "error"); setText(""); return; }
    onAdd(good); setText(""); setHi(0);
  };
  return (
    <div className="guest-add">
      <UserPlus size={17} aria-hidden />
      <input aria-label="Add a guest" placeholder="Add guests: name or email address" value={text} onChange={(e) => { setText(e.target.value); setHi(0); }}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" && hits.length) { e.preventDefault(); setHi((h) => Math.min(hits.length - 1, h + 1)); }
          else if (e.key === "ArrowUp" && hits.length) { e.preventDefault(); setHi((h) => Math.max(0, h - 1)); }
          else if ((e.key === "Enter" || e.key === "," || e.key === ";" || (e.key === "Tab" && text.trim())) && !e.nativeEvent.isComposing) { e.preventDefault(); if (text.trim()) take(hits[hi]?.value || text); }
          else if (e.key === "Escape" && text) { e.stopPropagation(); setText(""); }
        }} onBlur={() => { const v = text; if (guestOf(v)) take(v); }} />
      {hits.length > 0 && <div className="autocomplete">{hits.map((m, i) => <div key={m.label} className={"ac-item" + (i === hi ? " hi" : "")} onMouseDown={(e) => { e.preventDefault(); take(m.value); }}>{m.isList ? <b>{m.label}</b> : m.label}</div>)}</div>}
    </div>
  );
}

/** "Send the new time to 4 guests?" with room for a few words. */
export function TellDialog({ title, text, before, after, words, go, danger, busy, onGo, onBack }: { title: string; text: string; before?: string; after?: string; words?: string; go: string; danger?: boolean; busy: boolean; onGo: (words: string) => void; onBack: () => void }) {
  const [w, setW] = useState(words || "");
  return (
    <Dialog title={title} onClose={onBack} width={480} className="tell"
      footer={<><button className="btn" onClick={onBack}>Back</button><div className="grow" /><button className={"btn " + (danger ? "danger solid" : "primary")} disabled={busy} onClick={() => onGo(w)}>{busy ? "Sending..." : go}</button></>}>
      <p>{text}</p>
      {before && after && <div className="tell-times"><s>{before}</s><b>{after}</b></div>}
      <Field label="Add a message, if you like"><textarea rows={3} dir="auto" value={w} onChange={(e) => setW(e.target.value)} /></Field>
    </Dialog>
  );
}

export function whenText(start: number, end: number, allDay: boolean) {
  const day = (t: number) => new Date(t).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });
  const last = allDay ? end - 1 : end, one = startOfDay(start).getTime() === startOfDay(last).getTime();
  if (allDay) return one ? `${day(start)}, all day` : `${day(start)} to ${day(last)}`;
  return one ? `${day(start)}, ${fmtTime(start)} to ${fmtTime(end)}` : `${day(start)}, ${fmtTime(start)} to ${day(end)}, ${fmtTime(end)}`;
}

/** Calls off a meeting and tells its guests. `day`: the chosen day of a repeating one. */
export function CancelDialog({ event, scope, onClose, onBack = onClose }: { event: EventRec; scope: Scope | ""; onClose: () => void; onBack?: () => void }) {
  const app = useApp();
  const [busy, setBusy] = useState(false);
  const n = event.data.guests?.length || 0;
  return <TellDialog title={n === 1 ? "Cancel it for your guest?" : `Cancel it for all ${n} guests?`} danger busy={busy} go="Cancel the meeting" onBack={onBack}
    text={n === 1 ? "Your guest gets an email, and the event leaves their calendar." : "Each guest gets an email, and the event leaves their calendar."}
    onGo={async (words) => {
      setBusy(true);
      try {
        const r = await api.changeMeeting(event.id, event.day?.plan ?? event.data.start ?? 0, scope, null, words);
        app.invalidate();
        if (r.waiting) app.toast(`Cancelled here. Your guests will hear when Tamurt reaches the calendar: ${r.waiting}`, "info"); else app.toast("The meeting is cancelled", "ok");
        onClose();
      } catch (e) { app.toast(errText(e), "error"); setBusy(false); }
    }} />;
}

// ---------------------------------------------------------------- the editor

/** Where a new event goes: a synced calendar when there is one, so it reaches the phone too. */
export const usualCalendar = (cals: Rec<CalData>[]) => { const ok = cals.filter((c) => !c.data.readOnly && c.data.sync?.events !== false); return ok.find((c) => c.data.sync)?.id || ok[0]?.id || cals[0]?.id || 0; };

/** `event.day`: which day of a repeating event was opened. */
export function EventEditor({ event, onClose, panel }: { event: EventRec; onClose: () => void; panel?: PanelLink }) {
  const app = useApp();
  const phone = usePhone() && !panel;
  const isHost = useHost();
  const [cals, setCals] = useState<Rec<CalData>[]>([]);
  const [events, setEvents] = useState<Rec<EventData>[]>([]);
  useEffect(() => { api.records<CalData>("calendar").then(setCals); api.records<EventData>("event").then(setEvents); }, []);
  const defLen = app.setting<number>("cal.defaultLength") * 60_000;
  const now = Date.now();
  const day = event.day?.repeats ? event.day : undefined;
  const start0 = day?.start ?? event.data.start ?? Math.ceil(now / 1800_000) * 1800_000;
  const first = useMemo<EventData>(() => ({
    title: "", location: "", allDay: false, repeat: "none", rrule: "", repeatUntil: null,
    reminder: app.setting<number>("cal.defaultReminder"), description: "", status: "confirmed", category: "", guests: [], ...event.data, start: start0, end: day?.end ?? event.data.end ?? start0 + defLen,
  } as EventData), []); // eslint-disable-line react-hooks/exhaustive-deps
  const [was, setWas] = useState(first);
  const [d, setD] = useState<EventData>(first);
  const [cal, setCal] = useState(event.parentId || 0);
  const [ask, setAsk] = useState<"Change" | "Delete" | null>(null);
  const [tell, setTell] = useState<null | { scope: Scope | "" }>(null);
  const [cancel, setCancel] = useState<null | { scope: Scope | "" }>(null);
  const [times, setTimes] = useState(false);
  const [more, setMore] = useState(!panel || !!event.id);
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
  const fits = (l: Rec<CalData>[]) => l.filter((c) => (!c.data.readOnly && c.data.sync?.events !== false) || c.id === event.parentId);
  const usual = (l: Rec<CalData>[]) => fits(l).find((c) => c.data.sync)?.id || fits(l)[0]?.id || l[0]?.id || 0;
  const usable = fits(cals);
  useEffect(() => { if (!cal && cals.length) setCal(usual(cals)); }, [cals]); // eslint-disable-line react-hooks/exhaustive-deps
  const locked = !!event.id && !!cals.find((c) => c.id === event.parentId)?.data.readOnly;

  // who invites: the calendar's own account, or for Tamurt's own calendars any address of yours
  const service = app.accounts.find((a) => a.id === cals.find((c) => c.id === cal)?.data.sync?.accountId);
  const hosts = service ? [{ name: service.fullName || "", email: service.email }] : [
    ...app.accounts.filter((a) => a.kind !== "local").map((a) => ({ name: app.identities.find((x) => x.data.email.toLowerCase() === a.email.toLowerCase())?.data.name || a.fullName || "", email: a.email })),
    ...app.identities.filter((x) => x.data.email && !app.accounts.some((a) => a.email.toLowerCase() === x.data.email.toLowerCase())).map((x) => ({ name: x.data.name || "", email: x.data.email })),
  ];
  const guests = d.guests || [], had = was.guests || [];
  const host = had.length ? isHost(was) : hosts.length > 0;
  const organizer = (had.length ? was.organizer : null) || hosts.find((h) => h.email === d.organizer?.email) || hosts[0] || null;
  const meeting = host && (guests.length > 0 || had.length > 0);
  const up = (p: Partial<EventData>) => setD((x) => ({ ...x, ...p }));

  // when the guests are busy, where their calendars say so
  const [guestBusy, setGuestBusy] = useState<Busy>({});
  const emails = guests.map((g) => g.email.toLowerCase()).sort().join();
  const from = startOfDay(Math.min(d.start, now)).getTime();
  useEffect(() => {
    if (!emails || !host || !cal) { setGuestBusy({}); return; }
    let alive = true;
    api.guestTimes(cal, emails.split(","), from, from + 42 * DAY).then((b) => alive && setGuestBusy(b || {})).catch(() => {});
    return () => { alive = false; };
  }, [emails, cal, host, from]);
  const sharing = Object.keys(guestBusy).length > 0;
  const mineBusy = useMemo<Span[]>(() => expandEvents(events.filter((e) => e.id !== event.id && e.data.partOf !== event.id), now, now + 45 * DAY).filter((o) => !o.data.allDay && o.end > o.start).map((o) => [o.start, o.end]), [events]); // eslint-disable-line react-hooks/exhaustive-deps
  const len = Math.max(900_000, d.end - d.start);
  const find = (count: number, len: number) => freeTimes({ busy: [...mineBusy, ...Object.values(guestBusy).flat()], from: Math.max(now, startOfDay(d.start).getTime()), len, dayStart: app.setting("cal.dayStart"), dayEnd: app.setting("cal.dayEnd"), count });
  const offers = useMemo(() => (guests.length && !d.allDay && !phone ? find(3, len) : []), [mineBusy, guestBusy, guests.length, d.allDay, len, startOfDay(d.start).getTime(), phone]); // eslint-disable-line react-hooks/exhaustive-deps
  const dayName = (t: number) => new Date(t).toLocaleDateString(undefined, t - now < 6 * DAY ? { weekday: "short" } : { weekday: "short", day: "numeric", month: "short" });
  const freeNow = (g: Guest) => { const b = guestBusy[g.email.toLowerCase()]; return b ? !b.some(([x, y]) => x < d.end && y > d.start) : null; };

  // the week beside the panel shows this event as it is being written
  const dirty = JSON.stringify(d) !== JSON.stringify(was);
  useEffect(() => { if (panel) { panel.dirty.current = dirty; panel.move.current = locked ? null : (start, end) => up({ start, end }); } });
  // gone, saved or not: nothing is left to ask about
  useEffect(() => () => { if (panel) { panel.dirty.current = false; panel.move.current = null; } }, []); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { panel?.draft({ start: d.start, end: d.end, allDay: d.allDay, title: d.title, busy: guestBusy, guests, id: event.id, plan: day?.plan ?? null }); }, [d.start, d.end, d.allDay, d.title, guestBusy, d.guests]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => panel?.draft(null), []); // eslint-disable-line react-hooks/exhaustive-deps
  useBack(times, () => setTimes(false), LEVEL.dialog);

  const ruleChanged = (["repeat", "rrule", "repeatUntil"] as const).some((k) => (d[k] || "") !== (was[k] || ""));
  const done = (text: string) => { app.invalidate(); app.toast(text, "ok"); onClose(); };
  const ready = () => ({ ...d, end: d.end <= d.start ? d.start + (d.allDay ? DAY : defLen) : d.end, ...(host && guests.length ? { organizer } : {}) });
  const changed = whatChanged(was, d);
  const plural = (n: number) => `${n} guest${n === 1 ? "" : "s"}`;
  /** Saves and tells the guests. */
  const send = async (scope: Scope | "", words: string) => {
    setBusy(true);
    try {
      const x = ready();
      const r = scope ? await api.changeMeeting(event.id, planOf(), scope, laterData(x, scope), words) : await api.saveMeeting({ id: event.id, kind: "event", parentId: await home(), data: x }, words);
      app.invalidate();
      if (r.waiting) app.toast(`Saved. Your guests will hear when Tamurt reaches the calendar: ${r.waiting}`, "info");
      else app.toast(!guests.length ? "Your guests know it's off" : had.length ? "The change is on its way to your guests" : `${guests.length === 1 ? "Invitation" : `${guests.length} invitations`} sent`, "ok");
      onClose();
    } catch (e) { app.toast(errText(e), "error"); setTell(null); setBusy(false); }
  };
  const planOf = () => (event.data.series ? was.start : day!.plan);
  const laterData = (x: EventData, scope: Scope) => scope === "later" && !ruleChanged ? { ...x, rrule: restOfRule(master || ({ ...was, start: event.data.start! } as EventData), planOf()) } : x;
  /** Those who were invited before hear about it only after a question. */
  const tellOrSend = (scope: Scope | "") => { if (had.length && changed !== "guests") setTell({ scope }); else send(scope, ""); };
  // Save pressed before the calendars were read: an event without one would not be shown
  const home = async () => cal || usual(await api.records<CalData>("calendar"));
  const save = async () => {
    if (!d.title.trim()) { app.toast("Please give the event a title", "error"); return; }
    if (day && cal === event.parentId) { setAsk("Change"); return; }
    if (meeting && changed) { tellOrSend(""); return; }
    await api.saveRecord({ id: event.id, kind: "event", parentId: await home(), data: ready() });
    done("Event saved");
  };
  const remove = async () => {
    if (day) { setAsk("Delete"); return; }
    if (isHost(was)) { setCancel({ scope: "" }); return; }
    await api.deleteRecord(event.id);
    app.invalidate(); onClose();
  };
  const apply = async (scope: Scope) => {
    if (ask === "Delete" && isHost(was)) { setAsk(null); setCancel({ scope }); return; }
    if (ask === "Change" && meeting && changed) { setAsk(null); tellOrSend(scope); return; }
    setBusy(true);
    try {
      await api.changeSeries(event.id, planOf(), scope, ask === "Delete" ? null : laterData(ready(), scope));
      done(ask === "Delete" ? "Deleted" : "Event saved");
    } catch (e) { app.toast(errText(e), "error"); setAsk(null); } finally { setBusy(false); }
  };

  const over = <>
    {ask && <ScopeDialog verb={ask} title={d.title || "Event"} first={!event.data.series && !event.data.partOf && day!.plan <= (event.data.start || 0)} ruleChanged={ask === "Change" && ruleChanged} onPick={busy ? () => {} : apply} onClose={() => setAsk(null)} />}
    {tell && <TellDialog title={changed === "time" ? `Send the new time to ${plural(had.length)}?` : `Send the change to ${plural(had.length)}?`} busy={busy} go="Send the change" onBack={() => setTell(null)} onGo={(w) => send(tell.scope, w)}
      text={changed === "time" ? "They get an updated invitation and can answer again." : "They get an updated invitation."}
      before={changed === "time" ? whenText(was.start, was.end, was.allDay) : undefined} after={changed === "time" ? whenText(d.start, d.end, d.allDay) : undefined} />}
    {cancel && <CancelDialog event={{ ...event, data: was }} scope={cancel.scope} onBack={() => setCancel(null)} onClose={() => { setCancel(null); onClose(); }} />}
  </>;
  if (!panel && (ask || tell || cancel)) return over;

  const title = locked ? "Event" : event.id ? "Edit Event" : "New Event";
  const main = meeting && !had.length && guests.length ? `Send ${guests.length === 1 ? "the invitation" : `${guests.length} invitations`}` : panel ? "Save" : "Save and Close";
  const time = (
    <div className="ev-time-set">
      <Toggle checked={d.allDay} onChange={(v) => up({ allDay: v, start: v ? startOfDay(d.start).getTime() : d.start, end: v ? startOfDay(d.start).getTime() + DAY : d.start + defLen })} label="All day event" />
      <div className="row2">
        <Field label="Start"><input type={d.allDay ? "date" : "datetime-local"} value={toLocalInput(d.start, !d.allDay)} onChange={(e) => { const s = fromLocalInput(e.target.value); if (s) up({ start: s, end: s + (d.end - d.start) }); }} /></Field>
        <Field label="End"><input type={d.allDay ? "date" : "datetime-local"} value={toLocalInput(d.allDay ? d.end - DAY : d.end, !d.allDay)} onChange={(e) => { const s = fromLocalInput(e.target.value); if (s) up({ end: s + (d.allDay ? DAY : 0) }); }} /></Field>
      </div>
      {offers.length > 0 && <div className="offers" role="group" aria-label="Free times"><span>{sharing ? "Free for all who share:" : "You are free:"}</span>{offers.map((t) => <button key={t} type="button" className={"m3-chip" + (t === d.start ? " on" : "")} aria-pressed={t === d.start} onClick={() => up({ start: t, end: t + len })}>{dayName(t)} {fmtTime(t)}</button>)}</div>}
    </div>
  );
  const people = (host || guests.length > 0) && (
    <section className="guests" aria-label="Guests">
      <h3>Guests</h3>
      {host && !locked && <GuestInput guests={guests} onAdd={(l) => up({ guests: [...guests, ...l] })} />}
      {!host && d.organizer && <p className="muted small">{d.organizer.name || d.organizer.email} invited you.</p>}
      {guests.map((g) => {
        const free = freeNow(g), [text, cls, icon] = free === false ? ["Busy at this time", "no", <AlertTriangle size={14} />] : had.some((x) => sameGuest(x, g)) ? ANSWERS[g.status || ""] || ANSWERS[""] : free ? ["Free", "yes", ANSWERS.accepted[2]] : sharing ? ["Does not share free times", "open", <HelpCircle size={14} />] : [g.name ? g.email : "", "open", null];
        return (
          <div key={g.email} className="guest-row"><Face g={g} />
            <span className="guest-who"><b>{guestName(g)}</b>{text && <small className={cls as string}>{icon} {text}</small>}</span>
            {host && !locked && <button type="button" className="icon-btn tiny" title={`Remove ${guestName(g)}`} aria-label={`Remove ${guestName(g)}`} onClick={() => up({ guests: guests.filter((x) => x !== g) })}><X size={15} /></button>}
          </div>
        );
      })}
      {phone && host && guests.length > 0 && !d.allDay && <button type="button" className="btn soft find-time" onClick={() => setTimes(true)}><Search size={17} /> Find a time</button>}
      {host && guests.length > 0 && !had.length && hosts.length > 1 && <Field label="Invite from"><select value={organizer?.email} onChange={(e) => up({ organizer: hosts.find((h) => h.email === e.target.value) })}>{hosts.map((h) => <option key={h.email} value={h.email}>{h.email}</option>)}</select></Field>}
    </section>
  );
  const rest = <>
    <Field label="Calendar">
      <select value={cal} disabled={!!event.data.partOf || !!event.data.series || (!!event.id && had.length > 0)} onChange={(e) => setCal(Number(e.target.value))}>{(locked ? cals : usable).map((c) => <option key={c.id} value={c.id}>{c.data.name}</option>)}</select>
    </Field>
    {rule === "known" ? <RepeatFields d={d} set={up} weekStart={app.setting<number>("cal.weekStart")} />
      : <p className="muted small"><Repeat size={13} /> {rule === "asking" ? "This event repeats. Asking the server how..." : "This event repeats. Go online to see or change how."}</p>}
    <Field label="Reminder">
      <select value={d.reminder ?? -1} onChange={(e) => up({ reminder: Number(e.target.value) < 0 ? null : Number(e.target.value) })}>
        <option value={-1}>No reminder</option><option value={0}>At start time</option>
        {[...new Set([5, 10, 15, 30, 60, 120, 1440, 2880, 10080, ...(d.reminder ? [d.reminder] : [])])].sort((a, b) => a - b).map((m) => <option key={m} value={m}>{m % 1440 === 0 ? `${m / 1440} day${m > 1440 ? "s" : ""}` : m % 60 === 0 ? `${m / 60} hour${m > 60 ? "s" : ""}` : `${m} minutes`} before</option>)}
      </select>
    </Field>
  </>;
  const form = (
    <fieldset className="plain-set ev-form" disabled={locked}>
      <Field label="Title"><input className="ev-name-in" autoFocus={!locked} placeholder="Title" value={d.title} onChange={(e) => up({ title: e.target.value })} onKeyDown={(e) => e.key === "Enter" && !e.nativeEvent.isComposing && save()} dir="auto" /></Field>
      {time}
      {people}
      <Field label="Place or video link"><input value={d.location} onChange={(e) => up({ location: e.target.value })} dir="auto" /></Field>
      <Field label={meeting ? "Message for the guests" : "Description"}><textarea rows={panel ? 3 : 4} value={d.description} onChange={(e) => up({ description: e.target.value })} dir="auto" /></Field>
      {panel && <button type="button" className="link-btn ev-more" aria-expanded={more} onClick={() => setMore(!more)}><ChevronDown size={16} style={{ transform: more ? "rotate(180deg)" : undefined }} /> Repeat, reminder, calendar</button>}
      {more && rest}
      <MailLink mail={(event.data as any).mail} onGo={onClose} />
    </fieldset>
  );
  const buttons = locked ? <><span className="muted small grow">This calendar can only be read.</span><button className="btn primary" onClick={onClose}>Close</button></> : <>
    {event.id ? <button className="btn danger" onClick={remove}><Trash2 size={14} /> {isHost(was) ? "Cancel meeting" : "Delete"}</button> : null}
    <div className="grow" />
    {!panel && <button className="btn" onClick={onClose}>Cancel</button>}
    <button className="btn primary" disabled={busy} onClick={save}>{meeting && !had.length && guests.length > 0 && <Send size={15} />} {busy ? "Sending..." : main}</button>
  </>;

  if (panel) return (
    <aside className="event-panel" role="dialog" aria-label={title}>
      <div className="ep-head"><h2>{title}</h2><button className="icon-btn" title="Close" aria-label="Close" onClick={onClose}><X size={17} /></button></div>
      <div className="ep-body">{form}</div>
      <div className="ep-foot">{buttons}</div>
      <AnimatePresence>{over}</AnimatePresence>
    </aside>
  );
  if (times) return <FindTime len={len} sharing={guests.filter((g) => guestBusy[g.email.toLowerCase()])} silent={guests.filter((g) => !guestBusy[g.email.toLowerCase()])} find={find} now={d.start} onBack={() => setTimes(false)} onTake={(start, end) => { up({ start, end }); setTimes(false); }} />;
  return <Dialog title={title} onClose={onClose} width={560} className="event-edit" footer={buttons}>{form}</Dialog>;
}

/** Phone: the next times that suit, for a length you choose. */
function FindTime({ len, sharing, silent, find, now, onBack, onTake }: { len: number; sharing: Guest[]; silent: Guest[]; find: (count: number, len: number) => number[]; now: number; onBack: () => void; onTake: (start: number, end: number) => void }) {
  const lengths = [...new Set([1800_000, 3600_000, 7200_000, len])].sort((a, b) => a - b);
  const [l, setL] = useState(len);
  const list = useMemo(() => find(8, l), [l]); // eslint-disable-line react-hooks/exhaustive-deps
  const [pick, setPick] = useState<number | null>(list.includes(now) ? now : list[0] ?? null);
  const names = (n: Guest[]) => (n.length > 2 ? `${n.length} guests` : n.map(guestName).join(" and "));
  const label = (ms: number) => (ms % 3600_000 ? `${ms / 60_000} min` : `${ms / 3600_000} hour${ms > 3600_000 ? "s" : ""}`);
  return (
    <div className="modal-backdrop"><motion.div className="dialog find-time-page" role="dialog" aria-label="Find a time" initial={{ x: "30%", opacity: 0 }} animate={{ x: 0, opacity: 1 }} transition={SPRING}>
      <PhoneTopBar title="Find a time" onBack={onBack} />
      <div className="m3-chips">{lengths.map((x) => <Chip key={x} on={x === l} onClick={() => { setL(x); setPick(null); }}>{label(x)}</Chip>)}</div>
      <div className="ft-list" role="radiogroup" aria-label="Free times">
        {list.map((t, i) => (<React.Fragment key={t}>
          {(i === 0 || startOfDay(t).getTime() !== startOfDay(list[i - 1]).getTime()) && <h3>{new Date(t).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" })}</h3>}
          <button role="radio" aria-checked={pick === t} className={"ft-item" + (pick === t ? " on" : "")} onClick={() => setPick(t)}>
            <span><b>{fmtTime(t)} to {fmtTime(t + l)}</b><small>{sharing.length ? "You are free too" : "You are free"}</small></span>{sharing.slice(0, 4).map((g) => <Face key={g.email} g={g} />)}
          </button>
        </React.Fragment>))}
        {!list.length && <p className="ft-note"><Clock size={18} /> No free time that long in the next four weeks.</p>}
        {silent.length > 0 && <p className="ft-note"><HelpCircle size={18} /> <span>{names(silent)} {silent.length === 1 ? "does" : "do"} not share free times. {silent.length === 1 ? "The invitation" : "The invitations"} can still be answered.</span></p>}
      </div>
      <div className="dialog-footer"><button className="btn primary" disabled={pick == null} onClick={() => pick != null && onTake(pick, pick + l)}>{pick == null ? "Choose a time" : `Take ${new Date(pick).toLocaleDateString(undefined, { weekday: "long" })}, ${fmtTime(pick)}`}</button></div>
    </motion.div></div>
  );
}
