import type { EventData } from "./util";

/** How an event repeats (iCalendar's RRULE), worked out into days. */
export interface Rule { freq: string; interval: number; count: number; byDay: { n: number; d: number }[]; byMonthDay: number[]; byMonth: number[]; bySetPos: number[]; wkst: number }
const DAYS = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];
const DAY = 86_400_000;

export function parseRule(text: string): Rule {
  const get = (k: string) => text.toUpperCase().split(";").map((p) => p.split("=")).find(([n]) => n.trim() === k)?.[1]?.trim() || "";
  const nums = (k: string) => get(k).split(",").filter(Boolean).map(Number).filter((n) => Number.isInteger(n));
  return {
    freq: get("FREQ"), interval: Math.max(1, Number(get("INTERVAL")) || 1), count: Number(get("COUNT")) || 0,
    byDay: get("BYDAY").split(",").map((x) => x.match(/^([+-]?\d+)?(SU|MO|TU|WE|TH|FR|SA)$/)).filter(Boolean).map((m) => ({ n: Number(m![1] || 0), d: DAYS.indexOf(m![2]) })),
    byMonthDay: nums("BYMONTHDAY"), byMonth: nums("BYMONTH"), bySetPos: nums("BYSETPOS"), wkst: Math.max(0, DAYS.indexOf(get("WKST") || "MO")),
  };
}

export function ruleText(r: Partial<Rule> & { freq: string }) {
  const p = [`FREQ=${r.freq}`];
  if ((r.interval || 1) > 1) p.push(`INTERVAL=${r.interval}`);
  if (r.byMonth?.length) p.push(`BYMONTH=${r.byMonth.join(",")}`);
  if (r.byMonthDay?.length) p.push(`BYMONTHDAY=${r.byMonthDay.join(",")}`);
  if (r.byDay?.length) p.push(`BYDAY=${r.byDay.map((x) => (x.n ? x.n : "") + DAYS[x.d]).join(",")}`);
  if (r.bySetPos?.length) p.push(`BYSETPOS=${r.bySetPos.join(",")}`);
  if (r.count) p.push(`COUNT=${r.count}`);
  return p.join(";");
}

/** The rule of an event; the simple kinds have names, the others carry their rule. */
export function ruleOf(d: Pick<EventData, "repeat" | "rrule">): Rule | null {
  switch (d.repeat) {
    case "daily": return parseRule("FREQ=DAILY");
    case "weekdays": return parseRule("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR");
    case "weekly": return parseRule("FREQ=WEEKLY");
    case "monthly": return parseRule("FREQ=MONTHLY");
    case "yearly": return parseRule("FREQ=YEARLY");
    case "custom": { const r = parseRule(d.rrule || ""); return r.freq ? r : null; }
    default: return null;
  }
}

// Days are counted as UTC midnights here, so nothing shifts when clocks change.
const ymd = (y: number, m: number, d: number) => Date.UTC(y, m, d);
const len = (y: number, m: number) => new Date(Date.UTC(y, m + 1, 0)).getUTCDate();

function inMonth(r: Rule, y: number, m: number, first: Date): number[] {
  const n = len(y, m);
  let out: number[] = [];
  if (r.byDay.length) {
    for (const { n: nth, d } of r.byDay) {
      const hits: number[] = [];
      for (let i = 1; i <= n; i++) if (new Date(ymd(y, m, i)).getUTCDay() === d) hits.push(i);
      if (!nth) out.push(...hits);
      else { const h = nth > 0 ? hits[nth - 1] : hits[hits.length + nth]; if (h) out.push(h); }
    }
    if (r.byMonthDay.length) { const ok = new Set(r.byMonthDay.map((x) => (x > 0 ? x : n + x + 1))); out = out.filter((x) => ok.has(x)); }
  } else {
    out = (r.byMonthDay.length ? r.byMonthDay.map((x) => (x > 0 ? x : n + x + 1)) : [first.getUTCDate()]).filter((x) => x >= 1 && x <= n);
  }
  return [...new Set(out)].sort((a, b) => a - b).map((x) => ymd(y, m, x));
}

function pick(list: number[], pos: number[]) {
  if (!pos.length) return list;
  return [...new Set(pos.map((p) => (p > 0 ? list[p - 1] : list[list.length + p])).filter((x) => x !== undefined))].sort((a, b) => a - b);
}

/** The days (UTC midnights) a rule gives, from `first` on, one period after another. */
function* periods(r: Rule, firstDay: number): Generator<number[]> {
  const first = new Date(firstDay);
  const y0 = first.getUTCFullYear(), m0 = first.getUTCMonth();
  for (let i = 0; i < 40_000; i++) {
    const k = i * r.interval;
    let list: number[] = [];
    if (r.freq === "DAILY") {
      const t = firstDay + k * DAY, d = new Date(t);
      const n = len(d.getUTCFullYear(), d.getUTCMonth());
      if ((!r.byDay.length || r.byDay.some((x) => x.d === d.getUTCDay())) && (!r.byMonth.length || r.byMonth.includes(d.getUTCMonth() + 1)) &&
        (!r.byMonthDay.length || r.byMonthDay.some((x) => (x > 0 ? x : n + x + 1) === d.getUTCDate()))) list = [t];
    } else if (r.freq === "WEEKLY") {
      const start = firstDay - ((first.getUTCDay() - r.wkst + 7) % 7) * DAY + k * 7 * DAY;
      const days = r.byDay.length ? r.byDay.map((x) => x.d) : [first.getUTCDay()];
      for (let j = 0; j < 7; j++) { const t = start + j * DAY, d = new Date(t); if (days.includes(d.getUTCDay()) && (!r.byMonth.length || r.byMonth.includes(d.getUTCMonth() + 1))) list.push(t); }
      list = pick(list, r.bySetPos);
    } else if (r.freq === "MONTHLY") {
      const y = y0 + Math.floor((m0 + k) / 12), m = (m0 + k) % 12;
      if (!r.byMonth.length || r.byMonth.includes(m + 1)) list = pick(inMonth(r, y, m, first), r.bySetPos);
    } else if (r.freq === "YEARLY") {
      const y = y0 + k;
      if (r.byDay.length && !r.byMonth.length && !r.byMonthDay.length) {
        // "the 20th Monday of the year"
        const all: number[] = [];
        for (const { n: nth, d } of r.byDay) {
          const hits: number[] = [];
          for (let t = ymd(y, 0, 1); t < ymd(y + 1, 0, 1); t += DAY) if (new Date(t).getUTCDay() === d) hits.push(t);
          if (!nth) all.push(...hits); else { const h = nth > 0 ? hits[nth - 1] : hits[hits.length + nth]; if (h !== undefined) all.push(h); }
        }
        list = pick([...new Set(all)].sort((a, b) => a - b), r.bySetPos);
      } else {
        const months = r.byMonth.length ? [...r.byMonth].sort((a, b) => a - b).map((x) => x - 1) : r.byMonthDay.length ? Array.from({ length: 12 }, (_, m) => m) : [m0];
        list = pick(months.flatMap((m) => inMonth(r, y, m, first)), r.bySetPos);
      }
    } else return;
    yield list;
  }
}

/** Every day from `firstDay` on that the rule gives, until `last`. */
export function ruleDays(r: Rule, firstDay: number, last: number): number[] {
  const out: number[] = [];
  let n = 0, empty = 0;
  for (const list of periods(r, firstDay)) {
    let past = false;
    for (const t of list) {
      if (t < firstDay) continue;
      if (t > last) { past = true; break; }
      out.push(t);
      if (r.count && ++n >= r.count) return out;
    }
    if (past) return out;
    // a rule that never hits (30 February) ends the search
    empty = list.length ? 0 : empty + 1;
    if (empty > 1500) return out;
    if (!list.length && r.freq === "DAILY" && firstDay + empty * r.interval * DAY > last) return out;
    if (!list.length && (r.freq === "MONTHLY" || r.freq === "YEARLY") && firstDay + empty * r.interval * (r.freq === "MONTHLY" ? 28 : 365) * DAY > last) return out;
  }
  return out;
}

// ---------------------------------------------------------------- clock times in another zone

const formats = new Map<string, Intl.DateTimeFormat>();
const here = Intl.DateTimeFormat().resolvedOptions().timeZone;

/** The clock time at `ms` in a zone, as if it were UTC. */
function wall(ms: number, zone: string) {
  if (!zone || zone === here) { const d = new Date(ms); return Date.UTC(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds()); }
  if (zone === "UTC") return ms;
  let f = formats.get(zone);
  if (!f) { f = new Intl.DateTimeFormat("en-US", { timeZone: zone, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric", second: "numeric" }); formats.set(zone, f); }
  const p = Object.fromEntries(f.formatToParts(ms).map((x) => [x.type, Number(x.value)]));
  return Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute, p.second);
}

/** The moment when a zone's clocks show `w`. */
function moment(w: number, zone: string) {
  if (!zone || zone === here) { const d = new Date(w); return new Date(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds()).getTime(); }
  if (zone === "UTC") return w;
  let t = w - (wall(w, zone) - w);
  t = w - (wall(t, zone) - t);
  return t;
}

const known = new Map<string, string>();
function safeZone(z?: string) {
  if (!z || z === here) return "";
  if (!known.has(z)) { try { new Intl.DateTimeFormat("en-US", { timeZone: z }); known.set(z, z); } catch { known.set(z, ""); } }
  return known.get(z)!;
}

/** When a repeating event starts, between `from` and `to` (without the days taken out). */
export function starts(d: EventData, from: number, to: number): number[] {
  const r = ruleOf(d);
  if (!r) return [d.start];
  const zone = d.allDay ? "" : safeZone(d.zone);
  const w0 = wall(d.start, zone), first = Math.floor(w0 / DAY) * DAY, time = w0 - first;
  const until = Math.min(d.repeatUntil || Infinity, to);
  const last = Math.floor((until === Infinity ? to : until) / DAY) * DAY + 2 * DAY;
  // a rule that has run for years starts its search nearer (not when days are counted)
  let base = first;
  if (!r.count && from - d.start > 800 * DAY) {
    const day = Math.floor(from / DAY) * DAY - 370 * DAY;
    if (r.freq === "DAILY") base = first + Math.floor((day - first) / (r.interval * DAY)) * r.interval * DAY;
    else if (r.freq === "WEEKLY") base = first + Math.floor((day - first) / (r.interval * 7 * DAY)) * r.interval * 7 * DAY;
  }
  const skip = new Set(d.skip || []);
  const out: number[] = [];
  for (const day of ruleDays(r, base, last)) {
    const t = moment(day + time, zone);
    if (t > (d.repeatUntil || Infinity) || t >= to) break;
    if (t >= from && !skip.has(t)) out.push(t);
  }
  return out;
}

/** How many times a repeating event took place before `t`. */
export const countBefore = (d: EventData, t: number) => starts({ ...d, skip: [] }, d.start, t).length;
