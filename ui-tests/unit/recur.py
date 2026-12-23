"""Compares Tamurt's repeat rules (ui/src/recur.ts) with python-dateutil on thousands of random ones.
Run:  python3 ui-tests/unit/recur.py   (needs python-dateutil and node)"""
import datetime as dt
import json
import random
import subprocess
import tempfile
from pathlib import Path

from dateutil.rrule import rrulestr

ROOT = Path(__file__).resolve().parents[2]
D = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"]


def rule(rnd):
    f = rnd.choice(["DAILY", "WEEKLY", "MONTHLY", "YEARLY"])
    p = [f"FREQ={f}"]
    if rnd.random() < .5:
        p.append(f"INTERVAL={rnd.randint(1, 5)}")
    days = rnd.sample(D, rnd.randint(1, 4))
    if f == "DAILY" and rnd.random() < .3:
        p.append("BYDAY=" + ",".join(days))
    if f == "WEEKLY" and rnd.random() < .7:
        p.append("BYDAY=" + ",".join(days))
        if rnd.random() < .3:
            p.append("WKST=" + rnd.choice(["SU", "MO"]))
    if f in ("MONTHLY", "YEARLY"):
        kind = rnd.random()
        if f == "YEARLY" and (kind < .7 or rnd.random() < .5):
            p.append("BYMONTH=" + ",".join(map(str, sorted(rnd.sample(range(1, 13), rnd.randint(1, 3))))))
        if kind < .3:
            p.append("BYMONTHDAY=" + ",".join(map(str, rnd.sample([1, 5, 15, 28, 29, 30, 31, -1, -2], rnd.randint(1, 3)))))
        elif kind < .6:
            p.append("BYDAY=" + ",".join(f"{rnd.choice([1, 2, 3, 4, -1])}{d}" for d in days[:2]))
        elif kind < .7:
            p.append("BYDAY=" + ",".join(days) + f";BYSETPOS={rnd.choice([1, 2, -1])}")
    if rnd.random() < .3:
        p.append(f"COUNT={rnd.randint(1, 40)}")
    return ";".join(p)


rnd = random.Random(16)
cases = []
for _ in range(4000):
    first = dt.datetime(2020, 1, 1) + dt.timedelta(days=rnd.randint(0, 2500))
    r = rule(rnd)
    last = first + dt.timedelta(days=rnd.choice([60, 400, 1500]))
    want = [int(x.replace(tzinfo=dt.timezone.utc).timestamp() * 1000) for x in rrulestr(r, dtstart=first).between(first, last, inc=True)]
    cases.append({"rule": r, "first": int(first.replace(tzinfo=dt.timezone.utc).timestamp() * 1000), "last": int(last.replace(tzinfo=dt.timezone.utc).timestamp() * 1000), "want": want})
# a weekly 9:00 meeting in Zurich seen from New York, across both changes of the clocks
zone = {"d": {"repeat": "weekly", "start": 1772438400000, "end": 1772442000000, "zone": "Europe/Zurich", "allDay": False}, "from": 1772438400000, "to": 1772438400000 + 300 * 86400000}

with tempfile.TemporaryDirectory() as t:
    data, js, main = Path(t) / "cases.json", Path(t) / "out.js", Path(t) / "main.ts"
    data.write_text(json.dumps({"cases": cases, "zone": zone}))
    main.write_text(f'''import {{ parseRule, ruleDays, starts, ruleText }} from "{ROOT}/ui/src/recur";
import {{ readFileSync }} from "node:fs";
const {{ cases, zone }} = JSON.parse(readFileSync("{data}", "utf8"));
let bad = 0;
for (const c of cases) {{
  const got = ruleDays(parseRule(c.rule), c.first, c.last);
  if (JSON.stringify(got) !== JSON.stringify(c.want) && bad++ < 5) console.log("DIFFERENT", c.rule, new Date(c.first).toISOString().slice(0, 10), got.slice(0, 6).map((x) => new Date(x).toISOString().slice(0, 10)), c.want.slice(0, 6).map((x) => new Date(x).toISOString().slice(0, 10)), got.length, c.want.length);
  if (JSON.stringify(parseRule(ruleText(parseRule(c.rule)))) !== JSON.stringify({{ ...parseRule(c.rule), wkst: 1 }}) && bad++ < 5) console.log("NOT WRITTEN BACK", c.rule);
}}
const clock = new Set(starts(zone.d, zone.from, zone.to).map((t) => new Date(t).toLocaleTimeString("en-GB", {{ timeZone: "Europe/Zurich" }})));
if (clock.size !== 1) {{ bad++; console.log("clock times differ", [...clock]); }}
const far = starts({{ ...zone.d, start: zone.d.start - 520 * 7 * 86400000 }}, zone.from, zone.to), near = starts(zone.d, zone.from, zone.to);
if (far.length !== near.length || far.some((t, i) => t !== near[i])) {{ bad++; console.log("a rule that began ten years ago differs", far.length, near.length); }}
console.log(bad ? `FAILED: ${{bad}}` : `PASS ${{cases.length}} rules agree with python-dateutil`);
process.exit(bad ? 1 : 0);
''')
    subprocess.run([str(ROOT / "node_modules/.bin/esbuild"), str(main), "--bundle", "--platform=node", f"--outfile={js}", "--log-level=error"], check=True)
    raise SystemExit(subprocess.run(["node", str(js)], env={"TZ": "America/New_York", "PATH": __import__('os').environ['PATH']}).returncode)
