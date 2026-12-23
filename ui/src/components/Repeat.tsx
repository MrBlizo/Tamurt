import React, { useState } from "react";
import { DAY, EventData, fromLocalInput, startOfDay, toLocalInput } from "../util";
import { countBefore, parseRule, ruleOf, ruleText } from "../recur";
import { Dialog, Field } from "./Dialog";

const LONG = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const ORD: Record<string, string> = { "1": "first", "2": "second", "3": "third", "4": "fourth", "5": "fifth", "-1": "last" };
const UNIT: Record<string, [string, string]> = { DAILY: ["day", "days"], WEEKLY: ["week", "weeks"], MONTHLY: ["month", "months"], YEARLY: ["year", "years"] };
const list = (l: string[]) => (l.length < 2 ? l.join("") : `${l.slice(0, -1).join(", ")} and ${l[l.length - 1]}`);

/** "Every 2 weeks on Monday and Thursday, until 1 March 2027" */
export function repeatText(d: Pick<EventData, "repeat" | "rrule" | "repeatUntil" | "start">) {
  const r = ruleOf(d);
  if (!r) return "Does not repeat";
  const day = new Date(d.start), u = UNIT[r.freq];
  if (!u) return "Repeats";
  let s = r.interval > 1 ? `Every ${r.interval} ${u[1]}` : `Every ${u[0]}`;
  if (d.repeat === "weekdays") s = "Every weekday";
  else if (r.freq === "WEEKLY") s += ` on ${list((r.byDay.length ? [...r.byDay].sort((a, b) => ((a.d + 6) % 7) - ((b.d + 6) % 7)).map((x) => LONG[x.d]) : [LONG[day.getDay()]]))}`;
  else if (r.freq === "MONTHLY" || r.freq === "YEARLY") {
    const pos = r.byDay[0]?.n || r.bySetPos[0];
    if (r.byDay.length && pos) s += ` on the ${ORD[pos] || `${pos}.`} ${r.byDay.length > 1 ? "of " : ""}${list(r.byDay.map((x) => LONG[x.d]))}`;
    else if (r.freq === "MONTHLY") s += ` on day ${list((r.byMonthDay.length ? r.byMonthDay : [day.getDate()]).map((x) => (x === -1 ? "last" : String(x))))}`;
    if (r.freq === "YEARLY") s += `${r.byDay.length ? " of" : " on"} ${r.byDay.length ? "" : `${r.byMonthDay[0] || day.getDate()} `}${new Date(2024, (r.byMonth[0] || day.getMonth() + 1) - 1, 1).toLocaleDateString(undefined, { month: "long" })}`;
  }
  if (r.count) s += `, ${r.count} times`;
  else if (d.repeatUntil) s += `, until ${new Date(d.repeatUntil).toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" })}`;
  return s;
}

/** How an event repeats: the usual kinds, or "Custom" with every 2 weeks, chosen days, the second Tuesday... */
export function RepeatFields({ d, set, weekStart }: { d: EventData; set: (p: Partial<EventData>) => void; weekStart: number }) {
  const r = ruleOf(d);
  const start = new Date(d.start);
  const nth = Math.floor((start.getDate() - 1) / 7) + 1;
  const isLast = new Date(start.getFullYear(), start.getMonth(), start.getDate() + 7).getMonth() !== start.getMonth();
  const change = (p: Parameters<typeof ruleText>[0]) => set({ repeat: "custom", rrule: ruleText({ ...r!, ...p }) });
  const pick = (v: string) => {
    if (v !== "custom") { set({ repeat: v as EventData["repeat"], rrule: "" }); return; }
    const from = r || parseRule("FREQ=WEEKLY");
    set({ repeat: "custom", rrule: ruleText({ ...from, interval: from.interval > 1 ? from.interval : 2, byDay: from.freq === "WEEKLY" && !from.byDay.length ? [{ n: 0, d: start.getDay() }] : from.byDay }) });
  };
  const ends = r?.count ? "count" : d.repeatUntil ? "until" : "never";
  // which day of the month or year a monthly or yearly rule falls on
  const on = r?.byDay.length ? String(r.byDay[0].n || r.bySetPos[0] || 1) : "date";
  const setOn = (v: string) => {
    const month = r!.freq === "YEARLY" ? { byMonth: [start.getMonth() + 1] } : {};
    change(v === "date" ? { freq: r!.freq, byDay: [], bySetPos: [], byMonthDay: [], ...month } : { freq: r!.freq, byMonthDay: [], bySetPos: [], byDay: [{ n: Number(v), d: start.getDay() }], ...month });
  };
  return (
    <>
      <Field label="Repeat">
        <select aria-label="Repeat" value={d.repeat || "none"} onChange={(e) => pick(e.target.value)}>
          <option value="none">Does not repeat</option><option value="daily">Every day</option><option value="weekdays">Every weekday</option>
          <option value="weekly">Every week</option><option value="monthly">Every month</option><option value="yearly">Every year</option><option value="custom">Custom...</option>
        </select>
      </Field>
      {d.repeat === "custom" && r && (
        <div className="repeat-box">
          <div className="repeat-line">
            <span>Every</span>
            <input type="number" className="tiny-input" min={1} max={99} aria-label="Repeat every" value={r.interval} onChange={(e) => change({ freq: r.freq, interval: Math.max(1, Math.min(99, Number(e.target.value) || 1)) })} />
            <select aria-label="Repeat unit" value={r.freq} onChange={(e) => set({ rrule: ruleText({ freq: e.target.value, interval: r.interval, count: r.count, byDay: e.target.value === "WEEKLY" ? [{ n: 0, d: start.getDay() }] : [] }) })}>
              {Object.entries(UNIT).map(([k, [one, many]]) => <option key={k} value={k}>{r.interval > 1 ? many : one}</option>)}
            </select>
          </div>
          {r.freq === "WEEKLY" && (
            <div className="day-picks" role="group" aria-label="Days of the week">
              {LONG.map((_, i) => (i + weekStart) % 7).map((n) => {
                const has = r.byDay.some((x) => x.d === n);
                return <button key={n} type="button" className={"day-pick" + (has ? " on" : "")} aria-pressed={has} aria-label={LONG[n]} title={LONG[n]}
                  onClick={() => { const l = has ? r.byDay.filter((x) => x.d !== n) : [...r.byDay, { n: 0, d: n }].sort((a, b) => ((a.d + 6) % 7) - ((b.d + 6) % 7)); if (l.length) change({ freq: r.freq, byDay: l }); }}>{LONG[n].slice(0, 2)}</button>;
              })}
            </div>
          )}
          {(r.freq === "MONTHLY" || r.freq === "YEARLY") && (
            <div className="repeat-line"><span>On</span>
              <select aria-label="Which day" value={on} onChange={(e) => setOn(e.target.value)}>
                <option value="date">{r.freq === "YEARLY" ? start.toLocaleDateString(undefined, { day: "numeric", month: "long" }) : `day ${start.getDate()}`}</option>
                {nth < 5 && <option value={nth}>the {ORD[nth]} {LONG[start.getDay()]}{r.freq === "YEARLY" ? ` of ${start.toLocaleDateString(undefined, { month: "long" })}` : ""}</option>}
                {isLast && <option value="-1">the last {LONG[start.getDay()]}{r.freq === "YEARLY" ? ` of ${start.toLocaleDateString(undefined, { month: "long" })}` : ""}</option>}
                {on !== "date" && on !== String(nth) && !(isLast && on === "-1") && <option value={on}>the {ORD[on]} {LONG[r.byDay[0].d]}</option>}
              </select>
            </div>
          )}
        </div>
      )}
      {d.repeat && d.repeat !== "none" && (
        <div className="repeat-line ends">
          <span>Ends</span>
          <select aria-label="Ends" value={ends} onChange={(e) => {
            const base = ruleText({ ...r!, count: 0 });
            if (e.target.value === "never") set({ repeatUntil: null, rrule: d.repeat === "custom" ? base : "" });
            else if (e.target.value === "until") set({ repeatUntil: startOfDay(d.start).getTime() + 91 * DAY - 1, rrule: d.repeat === "custom" ? base : "" });
            else set({ repeatUntil: null, repeat: "custom", rrule: ruleText({ ...r!, count: 10 }) });
          }}><option value="never">Never</option><option value="until">On a date</option><option value="count">After a number of times</option></select>
          {ends === "until" && <input type="date" aria-label="Last day" value={toLocalInput(d.repeatUntil!, false)} onChange={(e) => e.target.value && set({ repeatUntil: fromLocalInput(e.target.value) + DAY - 1 })} />}
          {ends === "count" && <><input type="number" className="tiny-input" min={1} max={999} aria-label="Number of times" value={r!.count} onChange={(e) => change({ freq: r!.freq, count: Math.max(1, Math.min(999, Number(e.target.value) || 1)) })} /><span>times</span></>}
        </div>
      )}
      {d.repeat && d.repeat !== "none" && <p className="muted small repeat-says">{repeatText(d)}</p>}
    </>
  );
}

export type Scope = "one" | "later" | "all";

/** Which days of a repeating event a change is for. */
export function ScopeDialog({ verb, title, first, onPick, onClose, ruleChanged }: { verb: "Change" | "Delete"; title: string; first?: boolean; ruleChanged?: boolean; onPick: (s: Scope) => void; onClose: () => void }) {
  const choices = ([["one", "Only this day"], ["later", "This day and all later days"], ["all", "All days"]] as [Scope, string][]).filter(([k]) => !(k === "one" && ruleChanged) && !(k === "later" && first));
  const [pick, setPick] = useState<Scope>(choices[0][0]);
  return (
    <Dialog title={`${verb} a repeating event`} onClose={onClose} width={420}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className={"btn " + (verb === "Delete" ? "danger solid" : "primary")} onClick={() => onPick(pick)}>{verb}</button></>}>
      <p>“{title}” repeats. {verb} which days?</p>
      <div className="scope-list" role="radiogroup" aria-label="Which days">
        {choices.map(([k, l]) => <label key={k} className="check"><input type="radio" name="scope" checked={pick === k} onChange={() => setPick(k)} /> {l}</label>)}
      </div>
    </Dialog>
  );
}

/** For "this and later": what is left of a rule that counts its times. */
export function restOfRule(d: EventData, plan: number): string {
  const r = ruleOf(d);
  if (!r?.count) return d.rrule || "";
  return ruleText({ ...r, count: Math.max(1, r.count - countBefore(d, plan)) });
}
