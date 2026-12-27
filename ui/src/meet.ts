// Meetings and birthdays: free times, who is busy when, a second time zone. The invitations
// themselves are sent by the engine (src/meet.rs).
import { DAY, EventData, Guest, nameOf, addrOf, Occurrence, startOfDay } from "./util";

export type Span = [from: number, to: number];
/** by address, in small letters; who isn't in it doesn't share their times */
export type Busy = Record<string, Span[]>;

/** `Tom Keller <tom@example.com>` or a plain address; nothing for anything else. */
export function guestOf(text: string): Guest | null {
  const email = addrOf(text).trim();
  if (!/^[^\s@<>"]+@[^\s@<>"]+\.[^\s@<>"]+$/.test(email)) return null;
  const name = nameOf(text).trim();
  return { name: name.toLowerCase() === email.toLowerCase() ? "" : name, email, status: "" };
}

export const guestName = (g: Guest) => g.name || g.email;
export const sameGuest = (a: Guest, b: Guest) => a.email.toLowerCase() === b.email.toLowerCase();

/** What the guests of a meeting would want to know about: null when nothing of that changed. */
export function whatChanged(a: EventData, b: EventData): null | "guests" | "time" | "details" {
  const differs = (ks: (keyof EventData)[]) => ks.some((k) => (a[k] ?? "") !== (b[k] ?? ""));
  if (differs(["start", "end", "allDay", "repeat", "rrule", "repeatUntil"])) return "time";
  if (differs(["title", "location", "description"])) return "details";
  const [x, y] = [a.guests || [], b.guests || []];
  return x.length !== y.length || x.some((g) => !y.some((h) => sameGuest(g, h))) ? "guests" : null;
}

/** The next times when nobody is busy: on working days, between the hours the calendar starts and ends. */
export function freeTimes({ busy, from, len, dayStart, dayEnd, count, perDay = 2, days = 28 }: { busy: Span[]; from: number; len: number; dayStart: number; dayEnd: number; count: number; perDay?: number; days?: number }): number[] {
  const out: number[] = [];
  const day = startOfDay(from);
  for (let i = 0; i < days && out.length < count; i++, day.setDate(day.getDate() + 1)) {
    if (day.getDay() === 0 || day.getDay() === 6) continue;
    let here = 0;
    for (let min = dayStart * 60; min * 60_000 + len <= dayEnd * 3600_000 && here < perDay && out.length < count; min += 30) {
      const t = new Date(day);
      t.setHours(0, min, 0, 0);
      const a = t.getTime(), b = a + len;
      if (a < from || busy.some(([x, y]) => x < b && y > a)) continue;
      out.push(a);
      here++;
      // not two that are nearly the same
      min += Math.max(90, len / 60_000 - 30);
    }
  }
  return out;
}

/** The busy times of several people as blocks that don't overlap, each with who is busy in it. */
export function busyBlocks(busy: Busy, who: Guest[], from: number, to: number): { start: number; end: number; names: string[] }[] {
  const list = who.flatMap((g) => (busy[g.email.toLowerCase()] || []).filter(([a, b]) => a < to && b > from).map(([a, b]) => ({ a: Math.max(a, from), b: Math.min(b, to), name: (g.name || g.email).split(/[\s@]/)[0] })));
  const cuts = [...new Set(list.flatMap((x) => [x.a, x.b]))].sort((x, y) => x - y);
  const out: { start: number; end: number; names: string[] }[] = [];
  for (let i = 0; i + 1 < cuts.length; i++) {
    const names = [...new Set(list.filter((x) => x.a < cuts[i + 1] && x.b > cuts[i]).map((x) => x.name))];
    if (!names.length) continue;
    const last = out[out.length - 1];
    if (last && last.end === cuts[i] && last.names.join() === names.join()) last.end = cuts[i + 1];
    else out.push({ start: cuts[i], end: cuts[i + 1], names });
  }
  return out;
}

// ---- birthdays

export const BIRTHDAYS = -1;
export const BIRTHDAY_COLOR = "#a8500f";

/** Birthdays of contacts between two times, as events that nobody has to make. */
export function birthdays(contacts: { id: number; data: any }[], from: number, to: number): Occurrence[] {
  const out: Occurrence[] = [];
  const seen = new Set<string>();
  for (const c of contacts) {
    const m = /^(\d{4})-(\d\d)-(\d\d)/.exec(c.data.birthday || "");
    if (!m) continue;
    const name = c.data.nickname || c.data.firstName || c.data.displayName || c.data.email;
    // the same person in two address books has one birthday
    const key = `${(c.data.displayName || name || "").toLowerCase()}|${m[0].slice(5)}`;
    if (!name || seen.has(key)) continue;
    seen.add(key);
    for (let y = new Date(from).getFullYear(); y <= new Date(to).getFullYear(); y++) {
      const month = Number(m[2]) - 1;
      const d = new Date(y, month, Number(m[3]));
      // born on 29 February: the 28th in other years
      if (d.getMonth() !== month) d.setDate(0);
      const start = d.getTime(), end = startOfDay(start + DAY * 1.5).getTime(), age = y - Number(m[1]);
      if (start >= to || end <= from || age < 0) continue;
      // years before 1905 stand for "unknown" (address books use 1604 or 1904)
      const title = Number(m[1]) > 1904 && age > 0 ? `${name} turns ${age}` : `${name}'s birthday`;
      out.push({ recId: -c.id, calId: BIRTHDAYS, data: { title, location: "", start, end, allDay: true, repeat: "none", reminder: null, description: "" }, start, end, key: `b${c.id}:${y}`, plan: start, repeats: false });
    }
  }
  return out;
}

// ---- a second time zone

/** "Africa/Casablanca" is Casablanca to people. */
export const zoneCity = (zone: string) => (zone.split("/").pop() || zone).replace(/_/g, " ");
export const timeIn = (t: number, zone: string) => { try { return new Date(t).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit", timeZone: zone }); } catch { return ""; } };
export const myZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;
export function allZones(): string[] {
  const f = (Intl as any).supportedValuesOf;
  return f ? f("timeZone") : [myZone(), "UTC", "Europe/London", "Europe/Paris", "Africa/Casablanca", "America/New_York", "America/Los_Angeles", "Asia/Dubai", "Asia/Kolkata", "Asia/Tokyo"];
}
