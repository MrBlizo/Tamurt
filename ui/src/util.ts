import { fillFields, withNames } from "./fields";
import { starts } from "./recur";
import { useEffect, useState } from "react";
export const DAY = 86_400_000;

/** Tamurt on a phone or tablet (the Android app): no tray, no Windows startup, no desktop updater. */
export const isAndroid = typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent);
const NARROW = "(max-width: 700px)";
export const isNarrow = () => typeof window !== "undefined" && window.matchMedia(NARROW).matches;

function useNarrow(): boolean {
  const [on, setOn] = useState(isNarrow);
  useEffect(() => {
    const m = window.matchMedia(NARROW);
    const f = () => setOn(m.matches);
    f();
    m.addEventListener("change", f);
    return () => m.removeEventListener("change", f);
  }, []);
  return on;
}
/** True in the Android app and in narrow windows: made for fingers, Android's look. */
export function usePhone(): boolean { return useNarrow() || isAndroid; }
/** A tablet, or a phone on its side: Android's look with room for two panes side by side. */
export function useWide(): boolean { return !useNarrow() && isAndroid; }

export function startOfDay(t: number | Date): Date {
  const d = new Date(t);
  d.setHours(0, 0, 0, 0);
  return d;
}

export const addDays = (d: Date, n: number) => { const x = new Date(d); x.setDate(x.getDate() + n); return x; };
/** An hour of the day that `t` is in, by the clock on the wall. */
export const atHour = (t: number, h: number, m = 0) => { const x = new Date(t); x.setHours(h, m, 0, 0); return x.getTime(); };
/** Where the clock stood at `t` on the day that began at `day`, in hours: right also when the clocks change that day. */
export const clockHours = (t: number, day: number) => (t <= day ? 0 : sameDay(t, day) ? new Date(t).getHours() + new Date(t).getMinutes() / 60 : 24);

export function sameDay(a: number | Date, b: number | Date) {
  return startOfDay(a).getTime() === startOfDay(b).getTime();
}

/** 14:30 or 2:30 PM, as Windows or the phone is set (undefined: as the language does). */
let clock24: boolean | undefined;
export const setClock = (on: boolean | null | undefined) => { clock24 = on ?? undefined; };
/** The part of a date format that writes the time. */
export const HM = (): Intl.DateTimeFormatOptions => {
  const half = clock24 === undefined ? /[AP]M/i.test(new Date(2020, 0, 1, 14).toLocaleTimeString(undefined, { hour: "numeric" })) : !clock24;
  return { hour: half ? "numeric" : "2-digit", minute: "2-digit", ...(clock24 === undefined ? {} : { hourCycle: clock24 ? "h23" : "h12" }) };
};
export function fmtTime(t: number) {
  return new Date(t).toLocaleTimeString(undefined, HM());
}
/** An hour beside a day: 2 PM or 14:00. */
export const fmtHour = (h: number) => fmtTime(new Date(2020, 0, 1, h % 24).getTime()).replace(/:00(?=\s?[AP]M)/i, "");

/** Whether a task has a time and not only a day. A day alone is kept as 17:00 here, and as midnight by other services. */
export const hasTime = (due: number) => { const d = new Date(due), m = d.getHours() * 60 + d.getMinutes(); return m !== 0 && m !== 17 * 60; };
/** Late: past its time, or a day alone when that day is over. */
export const isLate = (due: number | null | undefined, now = Date.now()) => !!due && (hasTime(due) ? due < now : due < startOfDay(now).getTime());
export const fmtDue = (due: number) => new Date(due).toLocaleDateString(undefined, { month: "short", day: "numeric", ...(new Date(due).getFullYear() === new Date().getFullYear() ? {} : { year: "numeric" }) }) + (hasTime(due) ? `, ${fmtTime(due)}` : "");
type Dated = { id: number; data: { due: number | null; priority: number; title: string } };
/** Tasks by day, on a day those with a time first, then by importance and name ("9:00 ..." before "11:00 ..."). */
export const byDue = (a: Dated, b: Dated) => {
  const day = (t: Dated) => (t.data.due ? startOfDay(t.data.due).getTime() : Infinity), time = (t: Dated) => (t.data.due && hasTime(t.data.due) ? t.data.due : Number.MAX_SAFE_INTEGER);
  const x = day(a), y = day(b);
  return (x === y ? 0 : x - y) || time(a) - time(b) || a.data.priority - b.data.priority || a.data.title.localeCompare(b.data.title, undefined, { numeric: true }) || a.id - b.id;
};
/** An event of a whole day or longer stands above the hours: among them it would cover everything else. */
export const isLong = (o: { start: number; end: number; data: { allDay?: boolean } }) => !!o.data.allDay || o.end - o.start >= DAY;

export function fmtDate(t: number, style: "list" | "full" | "short" | "compact" = "list") {
  const d = new Date(t);
  const now = new Date();
  if (style === "compact") {
    if (sameDay(d, now)) return fmtTime(t);
    if (now.getTime() - t < 6 * DAY) return d.toLocaleDateString(undefined, { weekday: "short" }) + " " + fmtTime(t);
    if (d.getFullYear() === now.getFullYear()) return d.toLocaleDateString(undefined, { weekday: "short", month: "numeric", day: "numeric" });
    return d.toLocaleDateString(undefined, { year: "numeric", month: "numeric", day: "numeric" });
  }
  if (style === "full") return d.toLocaleString(undefined, { weekday: "short", year: "numeric", month: "short", day: "numeric", ...HM() });
  if (style === "short") return d.toLocaleDateString(undefined, { month: "short", day: "numeric" });
  if (sameDay(d, now)) return fmtTime(t);
  const y = new Date(now.getTime() - DAY);
  if (sameDay(d, y)) return "Yesterday " + fmtTime(t);
  if (now.getTime() - t < 6 * DAY) return d.toLocaleDateString(undefined, { weekday: "long" }) + " " + fmtTime(t);
  return d.toLocaleDateString(undefined, { year: "numeric", month: "2-digit", day: "2-digit" }) + " " + fmtTime(t);
}

export function fmtSize(n: number) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
  if (n < 1000 * 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  return `${(n / 1024 / 1024 / 1024).toFixed(1)} GB`;
}

export function addrOf(s: string) {
  const m = s.match(/<([^>]+)>/);
  return (m ? m[1] : s).trim().toLowerCase();
}
export function nameOf(s: string) {
  const m = s.match(/^\s*"?([^"<]*?)"?\s*</);
  return m && m[1].trim() ? m[1].trim() : addrOf(s);
}
/**
 * Fills a template's fields. {{date}}, {{my name}} and {{my email}} are known when the
 * email is started; {{name}} and {{first name}} come from the first recipient at send time.
 */
export function fillTemplate(text: string, f: { name?: string; myName?: string; myEmail?: string }, html = false) {
  if (!text.includes("{{")) return text;
  const who = f.name === undefined ? {} : withNames({}, f.name);
  const known: Record<string, string | undefined> = { ...who, date: new Date().toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" }), "my name": f.myName, "my email": f.myEmail };
  return fillFields(text, (k) => known[k], html);
}

export function splitAddrs(s: string): string[] {
  const out: string[] = [];
  let cur = "", q = false;
  for (const ch of s) {
    if (ch === '"') q = !q;
    if ((ch === "," || ch === ";") && !q) { if (cur.trim()) out.push(cur.trim()); cur = ""; continue; }
    cur += ch;
  }
  if (cur.trim()) out.push(cur.trim());
  return out;
}
export function validEmail(s: string) {
  return /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]+$/.test(addrOf(s));
}

export function initials(name: string) {
  // of an address without a name, the part before the @
  const parts = name.replace(/<.*>/, "").replace(/@.*$/, "").replace(/(\p{L})\d+$/u, "$1").replace(/[^\p{L}\p{N} ]/gu, " ").trim().split(/\s+/).filter(Boolean);
  if (!parts.length) return "?";
  return ((parts[0][0] || "") + (parts.length > 1 ? parts[parts.length - 1][0] : "")).toUpperCase();
}

const AVATAR_COLORS = ["#0e7c86", "#2f6fd6", "#8a4fd1", "#c2410c", "#2e9e4f", "#b4237a", "#5b6b7f", "#a16207"];
/** A steady colour per account, so mail from different accounts can be told apart in one list. */
export const ACCOUNT_COLORS = ["#1a73e8", "#d93025", "#188038", "#e37400", "#7b3fc4", "#00838f", "#c2185b", "#5d4037"];
export const ACCOUNT_COLOR_NAMES = ["Blue", "Red", "Green", "Orange", "Purple", "Teal", "Pink", "Brown"];
// Each mail account gets the next colour in order, so no two share one until there are more
// accounts than colours; a colour the person picks for an account wins.
let colorIndex = new Map<number, number>();
let colorPicked: Record<string, string> = {};
export function setAccountColors(accounts: { id: number; sortOrder: number; kind: string }[], picked: Record<string, string> | undefined) {
  const mail = accounts.filter((a) => a.kind !== "local").sort((a, b) => a.sortOrder - b.sortOrder || a.id - b.id);
  const taken = new Set(Object.entries(picked || {}).filter(([id]) => mail.some((a) => String(a.id) === id)).map(([, c]) => c));
  const free = ACCOUNT_COLORS.filter((c) => !taken.has(c));
  const next = new Map<number, number>();
  let i = 0;
  for (const a of mail) if (!(picked || {})[a.id]) next.set(a.id, i++);
  colorIndex = next;
  colorPicked = picked || {};
  freeColors = free.length ? free : ACCOUNT_COLORS;
}
let freeColors = ACCOUNT_COLORS;
export function accountColor(_sortOrder: number, id: number) {
  if (colorPicked[id]) return colorPicked[id];
  const i = colorIndex.get(id);
  return i === undefined ? ACCOUNT_COLORS[Math.abs(id) % ACCOUNT_COLORS.length] : freeColors[i % freeColors.length];
}

/** The system's own colour picker, for any colour at all. */
export function pickColour(now: string, done: (c: string) => void) {
  const i = document.createElement("input");
  i.type = "color"; i.value = now;
  i.style.cssText = "position:fixed;left:50%;top:40%;width:1px;height:1px;opacity:0";
  i.onchange = () => { done(i.value); i.remove(); };
  document.body.appendChild(i);
  i.click();
}

export function avatarColor(s: string) {
  let h = 0;
  for (const c of s) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return AVATAR_COLORS[h % AVATAR_COLORS.length];
}

export function escapeHtml(s: string) {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

export function textToHtml(s: string) {
  return escapeHtml(s)
    .split("\n")
    .map((l) => (l.startsWith("&gt;") ? `<span class="q">${l}</span>` : l))
    .join("<br>")
    .replace(/(https?:\/\/[^\s<]+)/g, '<a href="$1">$1</a>');
}

export function normSubject(s: string) {
  return s.replace(/^\s*((re|fw|fwd|aw|wg|sv|tr)\s*(\[\d+\])?\s*:\s*)+/i, "").trim();
}

export function fileToB64(f: File): Promise<string> {
  return new Promise((res, rej) => {
    const r = new FileReader();
    r.onload = () => res(String(r.result).split(",")[1] || "");
    r.onerror = rej;
    r.readAsDataURL(f);
  });
}

export function b64ToBlob(b64: string, mime: string) {
  const bin = atob(b64);
  const arr = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
  return new Blob([arr], { type: mime });
}

export function downloadText(name: string, text: string, mime = "text/plain") {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([text], { type: mime }));
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 2000);
}

export function pickFile(accept: string, multiple = false): Promise<File[]> {
  return new Promise((res) => {
    const i = document.createElement("input");
    i.type = "file";
    i.accept = accept;
    i.multiple = multiple;
    i.onchange = () => res(Array.from(i.files || []));
    i.click();
  });
}

export function toLocalInput(t: number, withTime = true) {
  const d = new Date(t);
  const pad = (n: number) => String(n).padStart(2, "0");
  const date = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  return withTime ? `${date}T${pad(d.getHours())}:${pad(d.getMinutes())}` : date;
}
export function fromLocalInput(s: string) {
  return new Date(s.length <= 10 ? s + "T00:00" : s).getTime();
}

// ---------------------------------------------------------------- calendar

export interface EventData {
  title: string; location: string; start: number; end: number; allDay: boolean;
  repeat: "none" | "daily" | "weekdays" | "weekly" | "monthly" | "yearly" | "custom"; repeatUntil?: number | null;
  /** how a "custom" event repeats (iCalendar's RRULE without its end date) */
  rrule?: string;
  /** days taken out of a repeating event, by their planned start */
  skip?: number[];
  /** the time zone whose clocks a repeating event follows */
  zone?: string;
  /** a changed day: the repeating event it belongs to, and when it was planned */
  partOf?: number; origStart?: number;
  /** the task whose place on the day this is (Today.tsx): its record, and the id it has on every device */
  taskId?: number; taskUid?: string;
  /** one day of a repeating event that Google or Outlook spreads out */
  series?: string;
  reminder: number | null; description: string; status?: string; category?: string; uid?: string;
  /** everybody invited but the organizer */
  guests?: Guest[]; organizer?: { name: string; email: string } | null;
  /** the calendar's own account organizes this meeting (Google, Outlook) */
  mine?: boolean;
  /** the page of its video call, from Google or Outlook */
  join?: string;
}
/** status: "" while there is no answer */
export interface Guest { name: string; email: string; status?: "" | "accepted" | "tentative" | "declined" }
/** plan: when this day of a repeating event was planned */
export interface Occurrence { recId: number; calId: number; data: EventData; start: number; end: number; key: string; plan: number; repeats: boolean }

export function expandEvents(events: { id: number; parentId: number; data: EventData }[], from: number, to: number): Occurrence[] {
  const out: Occurrence[] = [];
  // days that were changed stand as events of their own
  const moved = new Map<number, Set<number>>();
  for (const e of events) if (e.data.partOf != null && e.data.origStart != null) { if (!moved.has(e.data.partOf)) moved.set(e.data.partOf, new Set()); moved.get(e.data.partOf)!.add(e.data.origStart); }
  for (const e of events) {
    const d = e.data;
    if (d.status === "cancelled") continue;
    const len = Math.max(d.end - d.start, 0);
    if (!d.repeat || d.repeat === "none") {
      if (d.start < to && d.start + Math.max(len, 1) > from) out.push({ recId: e.id, calId: e.parentId, data: d, start: d.start, end: d.end, key: `${e.id}`, plan: d.origStart ?? d.start, repeats: d.partOf != null || !!d.series });
      continue;
    }
    const gone = moved.get(e.id);
    for (const st of starts(d, from - Math.max(len, 1) + 1, to)) {
      if (!gone?.has(st)) out.push({ recId: e.id, calId: e.parentId, data: d, start: st, end: st + len, key: `${e.id}:${st}`, plan: st, repeats: true });
    }
  }
  return out.sort((a, b) => a.start - b.start);
}

export function monthGrid(year: number, month: number, weekStart: number) {
  const first = new Date(year, month, 1);
  const shift = (first.getDay() - weekStart + 7) % 7;
  const start = new Date(year, month, 1 - shift);
  const days: Date[] = [];
  for (let i = 0; i < 42; i++) days.push(new Date(start.getFullYear(), start.getMonth(), start.getDate() + i));
  return days;
}

export function weekNumber(d: Date) {
  const t = new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()));
  const day = t.getUTCDay() || 7;
  t.setUTCDate(t.getUTCDate() + 4 - day);
  const y = new Date(Date.UTC(t.getUTCFullYear(), 0, 1));
  return Math.ceil(((t.getTime() - y.getTime()) / DAY + 1) / 7);
}

// ---------------------------------------------------------------- vCard

export function toVcard(c: any) {
  const lines = ["BEGIN:VCARD", "VERSION:4.0", `FN:${c.displayName || ""}`, `N:${c.lastName || ""};${c.firstName || ""};;;`];
  if (c.email) lines.push(`EMAIL;PREF=1:${c.email}`);
  if (c.email2) lines.push(`EMAIL:${c.email2}`);
  if (c.phoneWork) lines.push(`TEL;TYPE=work:${c.phoneWork}`);
  if (c.phoneHome) lines.push(`TEL;TYPE=home:${c.phoneHome}`);
  if (c.phoneMobile) lines.push(`TEL;TYPE=cell:${c.phoneMobile}`);
  if (c.org) lines.push(`ORG:${c.org}`);
  if (c.jobTitle) lines.push(`TITLE:${c.jobTitle}`);
  if (c.birthday) lines.push(`BDAY:${c.birthday.replace(/-/g, "")}`);
  if (c.notes) lines.push(`NOTE:${c.notes.replace(/\n/g, "\\n")}`);
  if (c.nickname) lines.push(`NICKNAME:${c.nickname}`);
  if (c.website) lines.push(`URL:${c.website}`);
  lines.push("END:VCARD");
  return lines.join("\r\n");
}

export function parseVcards(text: string) {
  const cards = text.split(/BEGIN:VCARD/i).slice(1);
  return cards.map((card) => {
    const get = (k: string, filter?: RegExp) => {
      const re = new RegExp(`^${k}([;][^:]*)?:(.*)$`, "gim");
      let m: RegExpExecArray | null;
      while ((m = re.exec(card))) if (!filter || filter.test(m[1] || "")) return m[2].trim();
      return "";
    };
    const n = get("N").split(";");
    const bday = get("BDAY").replace(/^(\d{4})(\d{2})(\d{2})$/, "$1-$2-$3");
    const emails = [...card.matchAll(/^EMAIL[^:]*:(.*)$/gim)].map((m) => m[1].trim());
    return {
      firstName: n[1] || "", lastName: n[0] || "", displayName: get("FN") || `${n[1] || ""} ${n[0] || ""}`.trim(),
      email: emails[0] || "", email2: emails[1] || "", phoneWork: get("TEL", /work/i), phoneHome: get("TEL", /home/i),
      phoneMobile: get("TEL", /cell|mobile/i), org: get("ORG").split(";")[0], jobTitle: get("TITLE"), birthday: bday,
      notes: get("NOTE").replace(/\\n/g, "\n"), nickname: get("NICKNAME"), website: get("URL"), favorite: false,
    };
  });
}

/** What the text looks like without formatting, for plain-text emails. */
export function htmlToText(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("br").forEach((b) => b.replaceWith("\n"));
  doc.querySelectorAll("li").forEach((l) => l.prepend("- "));
  // each paragraph is a line of its own
  doc.querySelectorAll("p,div,li,h1,h2,h3,h4,tr,blockquote").forEach((b) => { if (b.nextSibling && !/\n$/.test(b.textContent || "")) b.append("\n"); });
  return (doc.body.textContent || "").replace(/\u00a0/g, " ").replace(/\n{3,}/g, "\n\n").trim();
}

/** A page left open overnight goes on to the new day, when it was showing the old one. */
export function useNewDay(set: (f: (d: Date) => Date) => void) {
  useEffect(() => {
    let was = startOfDay(Date.now()).getTime();
    const look = () => { const now = startOfDay(Date.now()).getTime(); if (now !== was) { const old = was; was = now; set((d) => (d.getTime() === old ? new Date(now) : d)); } };
    const t = setInterval(look, 30_000);
    return () => clearInterval(t);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
}
