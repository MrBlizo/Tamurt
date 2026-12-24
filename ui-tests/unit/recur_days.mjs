// Writes tests/recur.json: the days Tamurt's interface (ui/src/recur.ts) works out for many
// repeating events. src/remind.rs has the same rules in Rust, and its test compares them.
// Run after a change to recur.ts:  node ui-tests/unit/recur_days.mjs
import { buildSync } from "esbuild";
import { writeFileSync } from "node:fs";

const js = buildSync({ entryPoints: ["ui/src/recur.ts"], bundle: true, format: "esm", write: false }).outputFiles[0].text;
const { starts } = await import("data:text/javascript;base64," + Buffer.from(js).toString("base64"));

let seed = 20261224;
const rnd = () => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff);
const one = (a) => a[Math.floor(rnd() * a.length)];
const some = (a, n) => [...a].sort(() => rnd() - 0.5).slice(0, 1 + Math.floor(rnd() * n));
const D = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"], HOUR = 3_600_000, DAY = 24 * HOUR;
const rules = ["FREQ=MONTHLY;BYMONTHDAY=30;BYMONTH=2", "FREQ=YEARLY;BYDAY=20MO", "FREQ=YEARLY;BYDAY=-1FR", "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", "FREQ=YEARLY;BYMONTHDAY=29;BYMONTH=2"];
for (let i = 0; i < 90; i++) {
  const f = one(["DAILY", "WEEKLY", "WEEKLY", "MONTHLY", "MONTHLY", "YEARLY"]), p = [`FREQ=${f}`];
  if (rnd() < 0.5) p.push(`INTERVAL=${1 + Math.floor(rnd() * 4)}`);
  if (f === "DAILY" && rnd() < 0.3) p.push(`BYDAY=${some(D, 4)}`);
  if (f === "WEEKLY" && rnd() < 0.8) { p.push(`BYDAY=${some(D, 4)}`); if (rnd() < 0.3) p.push(`WKST=${one(["SU", "MO"])}`); }
  if (f === "MONTHLY" || f === "YEARLY") {
    const k = rnd();
    if (f === "YEARLY" && rnd() < 0.7) p.push(`BYMONTH=${some([1, 2, 3, 6, 9, 11, 12], 3)}`);
    if (k < 0.35) p.push(`BYMONTHDAY=${some([1, 5, 15, 28, 29, 30, 31, -1, -2], 3)}`);
    else if (k < 0.6) p.push(`BYDAY=${some(D, 2).map((d) => one([1, 2, 3, 4, -1]) + d)}`);
    else if (k < 0.7) p.push(`BYDAY=${some(D, 4)};BYSETPOS=${one([1, 2, -1])}`);
  }
  if (rnd() < 0.2) p.push(`COUNT=${1 + Math.floor(rnd() * 30)}`);
  rules.push(p.join(";"));
}
const cases = rules.map((rrule, i) => {
  const start = Date.UTC(2021 + Math.floor(rnd() * 6), Math.floor(rnd() * 12), 1 + Math.floor(rnd() * 28), Math.floor(rnd() * 24), one([0, 30]));
  const event = { start, end: start + HOUR, repeat: "custom", rrule, zone: one(["UTC", "Europe/Zurich", "America/New_York", "Asia/Kolkata"]) };
  if (i % 7 === 0) event.repeatUntil = start + Math.floor(rnd() * 900) * DAY;
  // a window that crosses the days when clocks change
  const from = one([start, start + 300 * DAY, Date.UTC(2027, 2, 1)]), to = from + (rrule.includes("YEARLY") ? 1500 : 60) * DAY;
  const all = starts(event, from, to);
  if (i % 5 === 0 && all.length > 2) event.skip = [all[1]];
  return { event, from, to, starts: starts(event, from, to) };
});
writeFileSync("tests/recur.json", "[\n" + cases.map((c) => JSON.stringify(c)).join(",\n") + "\n]\n");
console.log(`${cases.length} events, ${cases.reduce((n, c) => n + c.starts.length, 0)} days`);
