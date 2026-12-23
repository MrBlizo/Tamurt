import { useEffect, useState } from "react";
export const DAY = 86_400_000;

/** Tamurt on a phone (the Android app): no tray, no Windows startup, no desktop updater. */
/** True on narrow screens (phones): one screen at a time instead of panes side by side. */
export function usePhone(): boolean {
  const q = "(max-width: 700px)";
  const [on, setOn] = useState(() => typeof window !== "undefined" && window.matchMedia(q).matches);
  useEffect(() => {
    const m = window.matchMedia(q);
    const f = () => setOn(m.matches);
    m.addEventListener("change", f);
    return () => m.removeEventListener("change", f);
  }, []);
  return on;
}

export const isAndroid = typeof navigator !== "undefined" && /Android/i.test(navigator.userAgent);

export function startOfDay(t: number | Date): Date {
  const d = new Date(t);
  d.setHours(0, 0, 0, 0);
  return d;
}

export function sameDay(a: number | Date, b: number | Date) {
  return startOfDay(a).getTime() === startOfDay(b).getTime();
}

export function fmtTime(t: number) {
  return new Date(t).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
}

export function fmtDate(t: number, style: "list" | "full" | "short" | "compact" = "list") {
  const d = new Date(t);
  const now = new Date();
  if (style === "compact") {
    if (sameDay(d, now)) return fmtTime(t);
    if (now.getTime() - t < 6 * DAY) return d.toLocaleDateString(undefined, { weekday: "short" }) + " " + fmtTime(t);
    if (d.getFullYear() === now.getFullYear()) return d.toLocaleDateString(undefined, { weekday: "short", month: "numeric", day: "numeric" });
    return d.toLocaleDateString(undefined, { year: "numeric", month: "numeric", day: "numeric" });
  }
  if (style === "full") return d.toLocaleString(undefined, { weekday: "short", year: "numeric", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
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
export function fillTemplate(text: string, f: { name?: string; myName?: string; myEmail?: string }) {
  if (!text.includes("{{")) return text;
  const first = (f.name || "").split(/\s+/)[0] || "";
  const today = new Date().toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" });
  return text.replace(/\{\{\s*(first name|name|date|my name|my email)\s*\}\}/gi, (all, key: string) => {
    switch (key.toLowerCase()) {
      case "date": return today;
      case "my name": return f.myName ?? all;
      case "my email": return f.myEmail ?? all;
      case "name": return f.name ?? all;
      case "first name": return f.name !== undefined ? first : all;
      default: return all;
    }
  });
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
  const parts = name.replace(/<.*>/, "").replace(/[^\p{L}\p{N} ]/gu, " ").trim().split(/\s+/).filter(Boolean);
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
  repeat: "none" | "daily" | "weekdays" | "weekly" | "monthly" | "yearly"; repeatUntil?: number | null;
  reminder: number | null; description: string; status?: string; category?: string;
}
export interface Occurrence { recId: number; calId: number; data: EventData; start: number; end: number; key: string }

export function expandEvents(events: { id: number; parentId: number; data: EventData }[], from: number, to: number): Occurrence[] {
  const out: Occurrence[] = [];
  for (const e of events) {
    const d = e.data;
    const len = Math.max(d.end - d.start, 0);
    const until = d.repeatUntil || Infinity;
    if (!d.repeat || d.repeat === "none") {
      if (d.start < to && d.start + Math.max(len, 1) > from) out.push({ recId: e.id, calId: e.parentId, data: d, start: d.start, end: d.end, key: `${e.id}` });
      continue;
    }
    const base = new Date(d.start);
    let i = 0;
    // jump close to the window for daily-ish repeats
    for (let n = 0; n < 2000; n++) {
      const s = new Date(base);
      if (d.repeat === "daily" || d.repeat === "weekdays") s.setDate(base.getDate() + i);
      else if (d.repeat === "weekly") s.setDate(base.getDate() + i * 7);
      else if (d.repeat === "monthly") s.setMonth(base.getMonth() + i);
      else if (d.repeat === "yearly") s.setFullYear(base.getFullYear() + i);
      i++;
      const st = s.getTime();
      if (st >= to || st > until) break;
      if (d.repeat === "weekdays" && (s.getDay() === 0 || s.getDay() === 6)) continue;
      if (st + Math.max(len, 1) > from) out.push({ recId: e.id, calId: e.parentId, data: d, start: st, end: st + len, key: `${e.id}:${st}` });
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

export function parseIcs(text: string): Partial<EventData> | null {
  const get = (k: string) => {
    const m = text.match(new RegExp(`^${k}(;[^:]*)?:(.*)$`, "m"));
    return m ? m[2].trim() : "";
  };
  const parseDt = (v: string) => {
    const m = v.match(/^(\d{4})(\d{2})(\d{2})(T(\d{2})(\d{2})(\d{2})(Z)?)?/);
    if (!m) return 0;
    if (!m[4]) return new Date(+m[1], +m[2] - 1, +m[3]).getTime();
    if (m[8]) return Date.UTC(+m[1], +m[2] - 1, +m[3], +m[5], +m[6], +m[7]);
    return new Date(+m[1], +m[2] - 1, +m[3], +m[5], +m[6], +m[7]).getTime();
  };
  if (!/BEGIN:VEVENT/.test(text)) return null;
  const s = get("DTSTART"), e = get("DTEND");
  return {
    title: get("SUMMARY") || "Event",
    location: get("LOCATION"),
    description: get("DESCRIPTION").replace(/\\n/g, "\n"),
    start: parseDt(s),
    end: parseDt(e) || parseDt(s) + 3600_000,
    allDay: s.length === 8,
    repeat: "none",
    reminder: 15,
  };
}

export function toIcs(events: { data: EventData }[]) {
  const f = (t: number) => new Date(t).toISOString().replace(/[-:]/g, "").replace(/\.\d{3}/, "");
  const lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//MrBlizo//Tamurt//EN"];
  events.forEach((e, i) => {
    lines.push("BEGIN:VEVENT", `UID:${e.data.start}-${i}@tamurt`, `DTSTART:${f(e.data.start)}`, `DTEND:${f(e.data.end)}`, `SUMMARY:${e.data.title}`);
    if (e.data.location) lines.push(`LOCATION:${e.data.location}`);
    if (e.data.description) lines.push(`DESCRIPTION:${e.data.description.replace(/\n/g, "\\n")}`);
    const rr: Record<string, string> = { daily: "FREQ=DAILY", weekdays: "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", weekly: "FREQ=WEEKLY", monthly: "FREQ=MONTHLY", yearly: "FREQ=YEARLY" };
    if (rr[e.data.repeat]) lines.push(`RRULE:${rr[e.data.repeat]}`);
    lines.push("END:VEVENT");
  });
  lines.push("END:VCALENDAR");
  return lines.join("\r\n");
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
