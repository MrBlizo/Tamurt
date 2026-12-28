// "Call Tom Friday 14:00" in plain words: finds the day, the time, how long, how often and
// what matters, and leaves the rest as the title. Only what is certain counts; numbers and
// words that could be part of the title stay there.

export interface Quick {
  title: string;
  /** when: a day (at midnight) without a time of its own, or the moment itself */
  at: number | null;
  timed: boolean;
  end: number | null;
  repeat: "none" | "daily" | "weekdays" | "weekly" | "monthly" | "yearly";
  high: boolean;
  /** the words that were understood */
  found: string[];
}

const HOUR = 3_600_000;
const DAYS: Record<string, number> = {
  sunday: 0, monday: 1, tuesday: 2, wednesday: 3, thursday: 4, friday: 5, saturday: 6,
  mon: 1, tue: 2, tues: 2, wed: 3, thu: 4, thur: 4, thurs: 4, fri: 5,
};
const MONTHS = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const MONTH = "(jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|june?|july?|aug(?:ust)?|sept?(?:ember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)";
const NAMES = Object.keys(DAYS).sort((a, b) => b.length - a.length).join("|");
const CLOCK = "(\\d{1,2})(?:[:h](\\d{2}))?\\s?(am|pm|h)?";
/** the little words in front of a day or a time belong to it */
const LEAD = "(?:(?:on|at|by|due|this|from)\\s+)?";

const midnight = (t: number | Date) => { const d = new Date(t); d.setHours(0, 0, 0, 0); return d; };
const real = (y: number, m: number, d: number) => { const x = new Date(y, m, d); return x.getMonth() === m && x.getDate() === d ? x : null; };

export function parseQuick(text: string, now = Date.now(), repeats = true): Quick {
  let rest = ` ${text.replace(/\s+/g, " ").trim()} `;
  const out: Quick = { title: "", at: null, timed: false, end: null, repeat: "none", high: false, found: [] };
  const today = midnight(now);
  let day: Date | null = null;
  /** takes a piece out of the text when `f` can read it */
  const take = (re: string, f: (m: RegExpExecArray) => boolean) => {
    const m = new RegExp(`(?<=\\s)${re}(?=\\s|[,.;]\\s)`, "i").exec(rest);
    if (!m || !f(m)) return false;
    out.found.push(m[0].trim());
    rest = `${rest.slice(0, m.index)}${rest.slice(m.index + m[0].length)}`.replace(/\s+/g, " ");
    return true;
  };
  const plus = (n: number) => { const d = new Date(today); d.setDate(d.getDate() + n); return d; };
  const ahead = (wd: number) => (wd - today.getDay() + 7) % 7;
  /** a date without its year is the next one */
  const next = (m: number, d: number) => { const x = real(today.getFullYear(), m, d); return x && x.getTime() < today.getTime() - 86_400_000 * 60 ? real(today.getFullYear() + 1, m, d) : x; };
  const month = (s: string) => MONTHS.indexOf(s.slice(0, 3).toLowerCase());

  take("!{1,3}", () => (out.high = true)) || take("(?:urgent|important)!?", (m) => (rest.trim().split(" ").length > 1 && /!$/.test(m[0]) ? (out.high = true) : false));

  if (repeats) take(`every (day|weekday|week|month|year|${NAMES})`, (m) => {
    const w = m[1].toLowerCase();
    out.repeat = ({ day: "daily", weekday: "weekdays", week: "weekly", month: "monthly", year: "yearly" } as Record<string, Quick["repeat"]>)[w] || "weekly";
    if (w in DAYS) day = plus(ahead(DAYS[w]));
    else day = w === "weekday" && [0, 6].includes(today.getDay()) ? plus(today.getDay() === 0 ? 1 : 2) : today;
    return true;
  });

  let from: number | null = null, to: number | null = null, len: number | null = null, moment: number | null = null;
  const minutes = (h: string, m: string | undefined, half: string | undefined) => {
    let n = Number(h);
    const pm = half?.toLowerCase();
    if (pm === "am" || pm === "pm") { if (n < 1 || n > 12) return null; n = (n % 12) + (pm === "pm" ? 12 : 0); }
    if (n > 23 || Number(m || 0) > 59) return null;
    return n * 60 + Number(m || 0);
  };

  take("for (?:(\\d+(?:[.,]5)?)\\s?(minutes?|mins?|min|hours?|hrs?|h)|(half an hour)|(an hour))", (m) => {
    len = m[3] ? 0.5 * HOUR : m[4] ? HOUR : Number(m[1].replace(",", ".")) * (/^m/i.test(m[2]) ? 60_000 : HOUR);
    return len > 0 && len <= 24 * HOUR;
  });
  take("in (?:(\\d{1,3})|an?) (minutes?|mins?|hours?|days?|weeks?|months?)", (m) => {
    const n = Number(m[1] || 1), u = m[2].toLowerCase();
    if (/^(min|hour)/.test(u)) { moment = Math.round((now + n * (u.startsWith("m") ? 60_000 : HOUR)) / 60_000) * 60_000; return true; }
    if (u.startsWith("month")) { const d = new Date(today); d.setMonth(d.getMonth() + n); day = d; } else day = plus(n * (u.startsWith("week") ? 7 : 1));
    return true;
  });

  // the day
  if (!day && moment === null) {
    take(`${LEAD}(\\d{4})-(\\d{2})-(\\d{2})`, (m) => !!(day = real(Number(m[1]), Number(m[2]) - 1, Number(m[3])))) ||
    take(`${LEAD}(\\d{1,2})\\.(\\d{1,2})\\.(\\d{4}|\\d{2})?`, (m) => !!(day = m[3] ? real(Number(m[3]) + (m[3].length === 2 ? 2000 : 0), Number(m[2]) - 1, Number(m[1])) : next(Number(m[2]) - 1, Number(m[1])))) ||
    take(`${LEAD}(?:the )?(\\d{1,2})(?:st|nd|rd|th)? (?:of )?${MONTH}(?: (\\d{4}))?`, (m) => !!(day = m[3] ? real(Number(m[3]), month(m[2]), Number(m[1])) : next(month(m[2]), Number(m[1])))) ||
    take(`${LEAD}${MONTH} (\\d{1,2})(?:st|nd|rd|th)?(?:,? (\\d{4}))?(?!:)`, (m) => !!(day = m[3] ? real(Number(m[3]), month(m[1]), Number(m[2])) : next(month(m[1]), Number(m[2])))) ||
    take(`${LEAD}(?:the )?day after tomorrow`, () => !!(day = plus(2))) ||
    take(`${LEAD}(?:tomorrow|tmrw)`, () => !!(day = plus(1))) ||
    take(`${LEAD}today`, () => !!(day = today)) ||
    take("tonight", () => { day = today; from = 20 * 60; return true; }) ||
    take("next week", () => !!(day = plus(ahead(1) || 7))) ||
    take("next month", () => !!(day = new Date(today.getFullYear(), today.getMonth() + 1, 1))) ||
    // "next Friday" is the one of next week
    take(`next (${NAMES})`, (m) => { const mon = (today.getDay() + 6) % 7; return !!(day = plus(7 - mon + ((DAYS[m[1].toLowerCase()] + 6) % 7))); }) ||
    take(`${LEAD}(${NAMES})`, (m) => !!(day = plus(ahead(DAYS[m[1].toLowerCase()]) || 7)));
  }

  // the time: 14:00, 2pm, 14h30, "at 14", 14:00-15:30, 2-3pm
  const sure = (m: RegExpExecArray, k: number) => !!(m[k + 1] || m[k + 2]);
  if (moment === null) {
    take(`${LEAD}${CLOCK}\\s?(?:-|–|to|until|till)\\s?${CLOCK}`, (m) => {
      if (!sure(m, 1) && !sure(m, 4) && !/^from /i.test(m[0])) return false;
      let a = minutes(m[1], m[2], m[3] || (m[6] && m[6].toLowerCase() !== "h" ? m[6] : undefined));
      const b = minutes(m[4], m[5], m[6]);
      if (a === null || b === null) return false;
      // "11-1pm" starts in the morning
      if (a > b && !m[3] && a >= 720) a -= 720;
      if (b <= a) return false;
      from = a; to = b;
      return true;
    }) ||
    take(`(?:at |by |from )${CLOCK}`, (m) => {
      // "look at 3 flats" is no time
      if (!sure(m, 1) && !/^\s*(?:$|[,.;])/.test(rest.slice(m.index + m[0].length))) return false;
      const a = minutes(m[1], m[2], m[3]); if (a === null) return false; from = a; return true; }) ||
    take(CLOCK, (m) => { if (!sure(m, 1)) return false; const a = minutes(m[1], m[2], m[3]); if (a === null) return false; from = a; return true; }) ||
    take("(?:at )?noon", () => { from = 720; return true; }) ||
    take("(?:in the |this )?(morning|afternoon|evening)", (m) => { if (!day && !/this/i.test(m[0])) return false; day = day || today; from = { morning: 9, afternoon: 14, evening: 18 }[m[1].toLowerCase() as "morning"] * 60; return true; });
  }

  if (moment !== null) { out.at = moment; out.timed = true; }
  else if (from !== null) {
    const at = new Date(day || today);
    at.setHours(0, from, 0, 0);
    // "at 9" said in the afternoon is tomorrow's
    if (at.getTime() < now && (!day || (out.repeat !== "none" && midnight(at).getTime() === today.getTime()))) {
      at.setDate(at.getDate() + (out.repeat === "weekly" ? 7 : 1));
      while (out.repeat === "weekdays" && [0, 6].includes(at.getDay())) at.setDate(at.getDate() + 1);
    }
    out.at = at.getTime();
    out.timed = true;
    if (to !== null) { const e = new Date(at); e.setHours(0, to, 0, 0); out.end = e.getTime(); }
  } else if (day) out.at = (day as Date).getTime();
  if (len !== null && out.timed && out.at !== null && out.end === null) out.end = out.at + len;
  out.title = rest.replace(/\s+([,.;])/g, "$1").replace(/^[\s,;-]+|[\s,;-]+$/g, "").replace(/\s+/g, " ").trim();
  // nothing left to call it: it all is the title
  if (!out.title) return { title: text.trim(), at: null, timed: false, end: null, repeat: "none", high: false, found: [] };
  return out;
}
