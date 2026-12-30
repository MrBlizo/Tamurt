// Writing help: snippets with fields to fill in, one personal email to each of many people,
// and automatic replies.
import React, { useEffect, useMemo, useState } from "react";
import { AlertCircle, ArrowLeft, ArrowRight, CalendarClock, Check, FileUp, Moon, Plus, Search, Trash2, Users } from "lucide-react";
import { api, Account, AutoReply, Compose, errText, Rec, Snippet } from "../api";
import { cleanHtml } from "../cleanHtml";
import { fieldKey, fieldsIn, fillFields, isEmail, MergePerson, parseTable, peopleOf, withNames } from "../fields";
import { useApp } from "../store";
import { reloadShared, useShared } from "./Everyday";
import { addrOf, DAY, escapeHtml, expandEvents, fileToB64, fmtHour, fmtTime, htmlToText, nameOf } from "../util";
import { freeTimes } from "../meet";
import { useCalData } from "./Calendar";
import { Dialog, Field, Toggle } from "./Dialog";
import { MenuItem } from "./Menu";
import { whenText } from "./Productivity";
import { RichText } from "./RichText";

// ------------------------------------------------------------------ snippets

export function useSnippets(): Rec<Snippet>[] {
  const list = useShared<Snippet>("snippet");
  return useMemo(() => [...list].sort((a, b) => a.data.name.localeCompare(b.data.name)), [list]);
}
const say = () => reloadShared("snippet");

/** The fields every email can use without a table. */
const COMMON = ["first name", "name", "date", "my name", "my email"];

export function writingMenu(snippets: Rec<Snippet>[], use: (s: Snippet) => void, field: (name: string) => void, manage: () => void, times?: () => void): MenuItem[] {
  return [
    { header: true, label: "Snippets" },
    ...(snippets.length ? snippets.slice(0, 40).map((s) => ({ label: s.data.name, shortcut: s.data.short ? `${s.data.short} + Tab` : undefined, onClick: () => use(s.data) })) : [{ label: "Text you write often, ready to insert", disabled: true }]),
    { label: snippets.length ? "Edit snippets..." : "Make a snippet...", onClick: manage },
    { separator: true },
    { label: "Insert field", submenu: COMMON.map((f) => ({ label: `{{${f}}}`, onClick: () => field(f) })) },
    ...(times ? [{ label: "Offer times from your calendar...", onClick: times }] : []),
  ];
}

export function SnippetsDialog({ onClose, first }: { onClose: () => void; first?: string }) {
  const app = useApp();
  const list = useSnippets();
  const [q, setQ] = useState("");
  const [open, setOpen] = useState<Rec<Snippet> | null>(first !== undefined ? { id: 0, kind: "snippet", parentId: 0, data: { name: "", short: "", html: first } } as Rec<Snippet> : null);
  const d = open?.data;
  const set = (p: Partial<Snippet>) => open && setOpen({ ...open, data: { ...open.data, ...p } });
  const shown = list.filter((s) => `${s.data.name} ${s.data.short}`.toLowerCase().includes(q.toLowerCase()));
  const save = async () => {
    if (!open || !d) return;
    const short = d.short.trim();
    if (!d.name.trim()) { app.toast("Give the snippet a name.", "error"); return; }
    if (/\s/.test(short)) { app.toast("A shortcut is one word, without spaces.", "error"); return; }
    const other = short && list.find((s) => s.id !== open.id && s.data.short.toLowerCase() === short.toLowerCase());
    if (other) { app.toast(`"${short}" already belongs to "${other.data.name}".`, "error"); return; }
    try { await api.saveRecord({ ...open, data: { ...d, name: d.name.trim(), short } }); say(); setOpen(null); } catch (e) { app.toast(errText(e), "error"); }
  };
  const fields = d ? fieldsIn(d.html) : [];
  return (
    <Dialog title={open ? (open.id ? "Edit snippet" : "New snippet") : "Snippets"} onClose={onClose} width={620} className="snippets"
      footer={open ? <>
        {open.id > 0 && <button className="btn danger" onClick={async () => { await api.deleteRecord(open.id); say(); setOpen(null); }}><Trash2 size={14} /> Delete</button>}
        <span className="grow" />
        <button className="btn" onClick={() => setOpen(null)}>Back</button><button className="btn primary" onClick={save}><Check size={15} /> Save</button>
      </> : <><button className="btn" onClick={() => setOpen({ id: 0, kind: "snippet", parentId: 0, data: { name: "", short: "", html: "" } } as Rec<Snippet>)}><Plus size={15} /> New snippet</button><span className="grow" /><button className="btn primary" onClick={onClose}>Done</button></>}>
      {!open || !d ? <>
        <p className="muted">Text you write often. Insert it from the Snippets button while writing, or type its shortcut and press Tab.</p>
        {list.length > 6 && <input className="wide" placeholder="Search snippets" value={q} onChange={(e) => setQ(e.target.value)} />}
        <div className="snippet-list">
          {shown.map((s) => (
            <button key={s.id} className="snippet-row" onClick={() => setOpen(s)}>
              <span className="grow"><b>{s.data.name}</b><small>{htmlToText(s.data.html).slice(0, 140)}</small></span>
              {s.data.short && <kbd>{s.data.short}</kbd>}
            </button>
          ))}
          {!shown.length && <div className="empty-note">{list.length ? "No snippet matches." : "No snippets yet."}</div>}
        </div>
      </> : <>
        <div className="row2">
          <Field label="Name"><input autoFocus={!open.id} value={d.name} onChange={(e) => set({ name: e.target.value })} placeholder="Meeting follow-up" /></Field>
          <Field label="Shortcut (optional)"><input value={d.short} onChange={(e) => set({ short: e.target.value })} placeholder=";meet" /></Field>
        </div>
        <RichText label="Snippet text" value={d.html} onChange={(html) => set({ html })} tall />
        <p className="muted small">
          {fields.length ? <>Fields to fill in: {fields.map((f) => <code key={f.key} className="field-tag">{f.name}{f.or !== undefined && ` (or "${f.or}")`}</code>)}</>
            : <>Write a field as <code>{"{{order number}}"}</code> and Tamurt asks for it when you insert the snippet. <code>{"{{first name|there}}"}</code> uses "there" when there is no name.</>}
        </p>
      </>}
    </Dialog>
  );
}

/** Asks for the fields of a snippet that Tamurt can't know. */
export function FillDialog({ snippet, known, onInsert, onClose }: { snippet: Snippet; known: (key: string) => string | undefined; onInsert: (html: string) => void; onClose: () => void }) {
  const ask = useMemo(() => fieldsIn(snippet.html).filter((f) => !COMMON.includes(f.key)), [snippet]);
  const [v, setV] = useState<Record<string, string>>({});
  const value = (k: string) => (v[k]?.trim() ? v[k] : known(k));
  const done = () => { onInsert(fillFields(snippet.html, value, true)); onClose(); };
  return (
    <Dialog title={snippet.name} onClose={onClose} width={480}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" onClick={done}>Insert</button></>}>
      <form onSubmit={(e) => { e.preventDefault(); done(); }}>
        {ask.map((f, i) => <Field key={f.key} label={f.name}><input autoFocus={i === 0} value={v[f.key] || ""} placeholder={f.or} onChange={(e) => setV({ ...v, [f.key]: e.target.value })} /></Field>)}
        <button type="submit" hidden />
      </form>
      <div className="fill-preview" dangerouslySetInnerHTML={{ __html: cleanHtml(fillFields(snippet.html, value, true), { remote: false }) }} />
    </Dialog>
  );
}

// ------------------------------------------------------------------ times to offer

/** Free times out of the calendar, to put into an email. Nothing is booked and nobody sees the calendar. */
export function OfferTimes({ onInsert, onClose }: { onInsert: (html: string) => void; onClose: () => void }) {
  const app = useApp();
  const { events } = useCalData();
  const [len, setLen] = useState(app.setting<number>("cal.defaultLength") || 60);
  const [off, setOff] = useState<Set<number>>(new Set());
  const [more, setMore] = useState(0);
  const slots = useMemo(() => {
    const now = Date.now();
    // from the next whole hour but one: nobody can take a time that is about to begin
    const from = Math.ceil(now / 3_600_000 + 1) * 3_600_000;
    const busy = expandEvents(events, now, now + 40 * DAY).filter((o) => !o.data.allDay).map((o) => [o.start, o.end] as [number, number]);
    return freeTimes({ busy, from, len: len * 60_000, dayStart: app.setting("cal.dayStart"), dayEnd: app.setting("cal.dayEnd"), count: 6 + more, perDay: 2 });
  }, [events, len, more]); // eslint-disable-line react-hooks/exhaustive-deps
  const picked = slots.filter((s) => !off.has(s));
  const text = (s: number) => `${new Date(s).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" })}, ${fmtTime(s)} - ${fmtTime(s + len * 60_000)}`;
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone.replace(/_/g, " ");
  const insert = () => { onInsert(`<p>I'm free at these times (${escapeHtml(zone)} time):</p><ul>${picked.map((s) => `<li>${escapeHtml(text(s))}</li>`).join("")}</ul>`); onClose(); };
  return (
    <Dialog title="Offer times" onClose={onClose} width={460}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={!picked.length} onClick={insert}>{picked.length === 1 ? "Insert 1 time" : `Insert ${picked.length} times`}</button></>}>
      <Field label="How long"><select value={len} onChange={(e) => { setLen(Number(e.target.value)); setOff(new Set()); }}>{[...new Set([15, 30, 45, 60, 90, 120, len])].sort((a, b) => a - b).map((m) => <option key={m} value={m}>{m < 60 ? `${m} minutes` : m === 60 ? "1 hour" : `${m / 60} hours`}</option>)}</select></Field>
      <div className="offer-list">{slots.map((s) => <Toggle key={s} checked={!off.has(s)} onChange={(v) => setOff((x) => { const n = new Set(x); if (v) n.delete(s); else n.add(s); return n; })} label={text(s)} />)}</div>
      {!slots.length ? <p className="muted">No free time on the working days of the next four weeks.</p> : more < 18 && <button className="link-btn" onClick={() => setMore(more + 6)}>Show more times</button>}
      <p className="muted small">Working days between {fmtHour(app.setting<number>("cal.dayStart"))} and {fmtHour(app.setting<number>("cal.dayEnd"))}, without your events. Nothing is booked: add the event when somebody has chosen.</p>
    </Dialog>
  );
}

// ------------------------------------------------------------------ one personal email to each

/** The values a contact gives to an email's fields. */
function ofContact(c: any): MergePerson {
  const name = (c.displayName || `${c.firstName || ""} ${c.lastName || ""}`).trim();
  const values: Record<string, string> = { email: c.email, organization: c.org || "", company: c.org || "", "job title": c.jobTitle || "", department: c.department || "", nickname: c.nickname || "" };
  return { email: c.email, name: name === c.email ? "" : name, values: withNames(values, name === c.email ? "" : name, c.firstName || "", c.lastName || "") };
}

type Source = "to" | "contacts" | "table";

export function MergeDialog({ compose, onClose, onSent }: { compose: Compose; onClose: () => void; onSent: (group: string, count: number, first: number) => void }) {
  const app = useApp();
  const [contacts, setContacts] = useState<Rec[]>([]);
  const [lists, setLists] = useState<Rec[]>([]);
  const start = [...compose.to, ...compose.cc, ...compose.bcc];
  const [from, setFrom] = useState<Source>(start.length > 1 ? "to" : "contacts");
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [q, setQ] = useState("");
  const [paste, setPaste] = useState("");
  const [rows, setRows] = useState<string[][]>([]);
  const [file, setFile] = useState("");
  const [at, setAt] = useState(0);
  const [gap, setGap] = useState(5);
  const [when, setWhen] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => { api.records("contact").then((r) => setContacts(r.filter((c) => isEmail(c.data.email || "")))); api.records("list").then(setLists); }, []);

  const table = useMemo(() => (rows.length ? peopleOf(rows) : null), [rows]);
  const people = useMemo<MergePerson[]>(() => {
    const byMail = new Map(contacts.map((c) => [String(c.data.email).toLowerCase(), c.data]));
    let out: MergePerson[] = [];
    if (from === "to") out = start.map((a) => {
      const c = byMail.get(addrOf(a)), shown = nameOf(a) === addrOf(a) ? "" : nameOf(a);
      return c ? { ...ofContact(c), email: addrOf(a) } : { email: addrOf(a), name: shown, values: withNames({ email: addrOf(a) }, shown) };
    });
    else if (from === "contacts") out = contacts.filter((c) => picked.has(c.id)).map((c) => ofContact(c.data));
    else out = table?.people || [];
    const seen = new Set<string>();
    return out.filter((p) => isEmail(p.email) && !seen.has(p.email.toLowerCase()) && !!seen.add(p.email.toLowerCase()));
  }, [from, contacts, picked, table]);

  const text = compose.isHtml ? compose.bodyHtml : compose.bodyText;
  const used = useMemo(() => fieldsIn(compose.subject, text), [compose.subject, text]);
  const today = new Date().toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" });
  const valueFor = (p: MergePerson) => (k: string) => (k in p.values ? p.values[k] : k === "date" ? today : k === "my name" ? compose.fromName : k === "my email" ? compose.fromAddr : undefined);
  const missing = (p: MergePerson) => used.filter((f) => f.or === undefined && !valueFor(p)(f.key)?.trim()).map((f) => f.name);
  const problems = useMemo(() => people.map(missing), [people, used]);
  const bad = problems.filter((m) => m.length).length;
  const i = Math.min(at, Math.max(0, people.length - 1)), who = people[i];
  const fill = (p: MergePerson) => ({ subject: fillFields(compose.subject, valueFor(p)), html: compose.isHtml ? fillFields(compose.bodyHtml, valueFor(p), true) : "", text: compose.isHtml ? "" : fillFields(compose.bodyText, valueFor(p)) });
  const shown = who ? fill(who) : null;
  const available = from === "table" ? table?.columns || [] : ["first name", "last name", "name", "organization", "job title"];

  const load = async (f: File) => {
    try {
      const data = /\.(xlsx|xlsm|xls|ods)$/i.test(f.name)
        ? ((await api.tableFile(await fileToB64(f))).find((s) => s.rows.some((r) => r.some((c) => isEmail(String(c ?? "")))))?.rows || []).map((r) => r.map((c) => (c === null || c === undefined ? "" : String(c))))
        : parseTable(await f.text());
      setRows(data.filter((r) => r.some(Boolean))); setFile(f.name); setPaste(""); setAt(0);
      if (!data.length) app.toast("No email addresses were found in that file.", "error");
    } catch (e) { app.toast(errText(e), "error"); }
  };
  const send = async () => {
    setBusy(true);
    try {
      const list = people.map((p) => { const f = fill(p); const n = p.name.replace(/["<>,;\r\n]/g, " ").trim(); return { to: n ? `${n} <${p.email}>` : p.email, subject: f.subject, bodyHtml: f.html, bodyText: f.text }; });
      const [group, first] = await api.sendPersonal(compose, list, gap, when);
      onSent(group, list.length, first);
    } catch (e) { app.toast(errText(e), "error"); setBusy(false); }
  };
  const last = (when ?? Date.now()) + gap * 1000 * Math.max(0, people.length - 1);
  const list = contacts.filter((c) => `${c.data.displayName} ${c.data.email} ${c.data.org || ""}`.toLowerCase().includes(q.toLowerCase()));
  const toggle = (ids: number[]) => setPicked((s) => { const n = new Set(s), all = ids.every((x) => s.has(x)); ids.forEach((x) => (all ? n.delete(x) : n.add(x))); return n; });

  return (
    <Dialog title="A personal email to each person" onClose={onClose} width={940} className="merge"
      footer={<>
        <span className="muted grow merge-sum">{people.length > 0 && (bad ? `${bad} of ${people.length} can't be sent yet` : `${people.length} email${people.length > 1 ? "s" : ""}, the last one leaves ${whenText(last)}`)}</span>
        <button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn primary" disabled={busy || !people.length || bad > 0} onClick={send}>{when ? "Schedule" : "Send"} {people.length || ""} {people.length === 1 ? "email" : "emails"}</button>
      </>}>
      <div className="merge-body">
        <div className="merge-side">
          <div className="seg" role="tablist">
            {start.length > 0 && <button role="tab" aria-selected={from === "to"} className={from === "to" ? "on" : ""} onClick={() => setFrom("to")}>Recipients</button>}
            <button role="tab" aria-selected={from === "contacts"} className={from === "contacts" ? "on" : ""} onClick={() => setFrom("contacts")}><Users size={14} /> Contacts</button>
            <button role="tab" aria-selected={from === "table"} className={from === "table" ? "on" : ""} onClick={() => setFrom("table")}><FileUp size={14} /> Table</button>
          </div>
          {from === "contacts" && <>
            <label className="merge-search"><Search size={14} /><input placeholder="Search contacts" value={q} onChange={(e) => setQ(e.target.value)} /></label>
            {lists.length > 0 && !q && <div className="merge-lists">{lists.map((l) => <button key={l.id} className="btn small" onClick={() => setPicked((s) => new Set([...s, ...(l.data.members || []).filter((id: number) => contacts.some((c) => c.id === id))]))}><Plus size={12} /> {l.data.name}</button>)}</div>}
            <div className="merge-list">
              {list.length > 1 && <label className="merge-row all"><input type="checkbox" checked={list.every((c) => picked.has(c.id))} onChange={() => toggle(list.map((c) => c.id))} /><span>All {list.length}</span></label>}
              {list.slice(0, 500).map((c) => <label key={c.id} className="merge-row"><input type="checkbox" checked={picked.has(c.id)} onChange={() => toggle([c.id])} /><span className="grow"><b>{c.data.displayName || c.data.email}</b><small>{c.data.email}</small></span></label>)}
              {!list.length && <div className="empty-note">No contacts here.</div>}
            </div>
          </>}
          {from === "table" && <>
            <button className="btn" onClick={() => { const x = document.createElement("input"); x.type = "file"; x.accept = ".csv,.tsv,.txt,.xlsx,.xlsm,.xls,.ods"; x.onchange = () => { const f = x.files?.[0]; if (f) load(f); }; x.click(); }}><FileUp size={15} /> {file || "Open a CSV or Excel file..."}</button>
            <textarea rows={file ? 2 : 6} placeholder={"Or paste cells from a spreadsheet, with the column names in the first row:\n\nName\tEmail\tOrder"} value={paste} onChange={(e) => { setPaste(e.target.value); setFile(""); setRows(parseTable(e.target.value)); setAt(0); }} />
            {table?.error && <div className="notice error"><AlertCircle size={15} /> {table.error}</div>}
            {!!table?.bad.length && <p className="muted small">Skipped, no valid address: row{table.bad.length > 1 ? "s" : ""} {table.bad.slice(0, 12).join(", ")}{table.bad.length > 12 ? "..." : ""}</p>}
            {!!table?.twice && <p className="muted small">{table.twice} repeated address{table.twice > 1 ? "es are" : " is"} used once.</p>}
          </>}
          {from !== "contacts" && people.length > 0 && <div className="merge-list">
            {people.slice(0, 500).map((p, n) => <button key={p.email} className={"merge-row" + (n === i ? " on" : "")} onClick={() => setAt(n)}><span className="grow"><b>{p.name || p.email}</b><small>{problems[n].length ? `Missing: ${problems[n].join(", ")}` : p.email}</small></span>{problems[n].length > 0 && <AlertCircle size={15} className="bad" />}</button>)}
            {people.length > 500 && <div className="empty-note">and {people.length - 500} more</div>}
          </div>}
        </div>
        <div className="merge-main">
          {who && shown ? <>
            <div className="merge-nav">
              <button className="icon-btn" title="Previous person" disabled={i === 0} onClick={() => setAt(i - 1)}><ArrowLeft size={16} /></button>
              <span className="grow ellipsis"><b>{who.name || who.email}</b> <span className="muted">{who.name && who.email}</span></span>
              <span className="muted">{i + 1} of {people.length}</span>
              <button className="icon-btn" title="Next person" disabled={i >= people.length - 1} onClick={() => setAt(i + 1)}><ArrowRight size={16} /></button>
            </div>
            <div className="merge-subject">{shown.subject || "(no subject)"}</div>
            <div className="merge-text" dangerouslySetInnerHTML={{ __html: compose.isHtml ? cleanHtml(shown.html, { remote: app.setting<boolean>("privacy.remoteContent") }) : escapeHtml(shown.text).replace(/\n/g, "<br>") }} />
            {problems[i].length > 0 && <div className="notice warn"><AlertCircle size={15} /> <span>No value for {problems[i].join(", ")}. Add it to the person, or write a word to use instead: <code>{`{{${problems[i][0]}|...}}`}</code></span></div>}
          </> : <div className="merge-empty"><Users size={30} /><p>Choose who gets this email. Each person gets their own copy and sees nobody else.</p></div>}
          <p className="muted small">{used.length ? "Fields in this email: " : "This email has no fields yet, so everyone gets the same text. You can write: "}{(used.length ? used.map((f) => f.name) : available.slice(0, 8)).map((f) => <code key={f} className="field-tag">{`{{${fieldKey(f)}}}`}</code>)}</p>
          <div className="merge-when">
            <label>Wait <select value={gap} onChange={(e) => setGap(Number(e.target.value))}>{[[2, "2 seconds"], [5, "5 seconds"], [15, "15 seconds"], [60, "1 minute"], [300, "5 minutes"]].map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select> between emails</label>
            <button className="btn small" onClick={() => app.openDialog("pickTime", { title: "Start sending at", okLabel: "Choose", onPick: (t: number) => setWhen(t) })}><CalendarClock size={14} /> {when ? `Starts ${whenText(when)}` : "Start now"}</button>
            {when && <button className="link-btn" onClick={() => setWhen(null)}>Now instead</button>}
          </div>
          {people.length > 100 && <p className="muted small">Mail providers limit how much one address sends in a day, often to 300 or 500 emails. What goes over is refused and stays in the Outbox.</p>}
        </div>
      </div>
    </Dialog>
  );
}

// ------------------------------------------------------------------ automatic replies

const dayText = (t: number | null) => { if (!t) return ""; const d = new Date(t); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`; };
const dayOf = (s: string) => { const [y, m, d] = s.split("-").map(Number); return y > 1970 && m && d ? new Date(y, m - 1, d).getTime() : null; };

export function AwaySettings({ account }: { account: Account }) {
  const app = useApp();
  const [way, setWay] = useState<string | null>(null);
  const [a, setA] = useState<AutoReply | null>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const load = () => { setA(null); setProblem(""); api.autoreplyRead(account.id).then((r) => { setWay(r.way); setProblem(r.error); setA(r.reply); }).catch((e) => { setProblem(errText(e)); setWay(""); }); };
  useEffect(load, [account.id]);
  const set = (p: Partial<AutoReply>) => a && setA({ ...a, ...p });
  const save = async (next: AutoReply) => {
    setBusy(true);
    try {
      await api.autoreplyWrite(account.id, next);
      setA(next);
      sayAway();
      app.toast(next.on ? (next.from && next.from > Date.now() ? `The automatic reply starts ${new Date(next.from).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" })}.` : "The automatic reply is on.") : "The automatic reply is off.", "ok");
    } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(false); }
  };
  return (
    <section>
      <h2>Automatic reply</h2>
      {way === null ? <p className="muted">Asking your mail provider...</p>
        : way === "gmail" ? <>
          <p className="muted">Gmail keeps its automatic reply on its own page, under Settings, General, Vacation responder.</p>
          <button className="btn" onClick={() => api.openExternal("https://mail.google.com/mail/u/0/#settings/general")}>Open Gmail's settings</button>
        </> : way === "" || problem || !a ? <>
          <p className="muted">{problem || "This account's provider doesn't let mail apps set automatic replies. Look for \"Out of office\" on its website."}</p>
          {problem && <button className="btn" onClick={load}>Try again</button>}
        </> : <>
          <p className="muted small">{account.name} answers by itself while you are away. Your mail provider sends the replies, so your computer and phone can be off.{way === "outlook" && " The first time, Microsoft asks you to allow it."}</p>
          <Toggle checked={a.on} onChange={(on) => set({ on })} label="Answer new emails automatically" />
          <div className={a.on ? "" : "dimmed"}>
            <div className="row2">
              <Field label="First day" hint="Empty: right away"><input type="date" value={dayText(a.from)} onChange={(e) => set({ from: dayOf(e.target.value) })} /></Field>
              <Field label="Last day" hint="Empty: until you turn it off"><input type="date" value={dayText(a.to)} min={dayText(a.from)} onChange={(e) => set({ to: dayOf(e.target.value) })} /></Field>
            </div>
            {way === "sieve" && <Field label="Subject" hint={'Empty: "Auto:" and the subject of their email'}><input dir="auto" value={a.subject} onChange={(e) => set({ subject: e.target.value })} /></Field>}
            <Field label="Message"><textarea dir="auto" rows={6} value={a.text} placeholder="I'm away until 5 January and will answer when I'm back." onChange={(e) => set({ text: e.target.value })} /></Field>
            {way === "sieve" ? <Field label="The same person gets it again after"><select value={a.days || 7} onChange={(e) => set({ days: Number(e.target.value) })}>{[1, 3, 7, 14, 30].map((d) => <option key={d} value={d}>{d === 1 ? "1 day" : `${d} days`}</option>)}</select></Field>
              : <Toggle checked={a.contactsOnly} onChange={(v) => set({ contactsOnly: v })} label="Only answer people in my contacts" />}
          </div>
          <div className="form-actions"><button className="btn primary" disabled={busy || (a.on && !a.text.trim())} onClick={() => save(a)}>{busy ? "Saving..." : "Save"}</button></div>
        </>}
    </section>
  );
}

const awayHeard = new Set<() => void>();
const sayAway = () => awayHeard.forEach((f) => f());

/** While an automatic reply is running, a line says so: it is easily forgotten after a holiday. */
export function AwayNote() {
  const app = useApp();
  const [ids, setIds] = useState<number[]>([]);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    const load = () => { api.autoreplyRunning().then((r) => setIds(r || [])).catch(() => {}); };
    load();
    awayHeard.add(load);
    const t = setInterval(load, 30 * 60_000);
    return () => { awayHeard.delete(load); clearInterval(t); };
  }, []);
  const on = app.accounts.filter((a) => ids.includes(a.id));
  if (!on.length) return null;
  const off = async () => {
    setBusy(true);
    try { for (const a of on) { const now = await api.autoreplyRead(a.id); if (now.error) throw now.error; await api.autoreplyWrite(a.id, { ...now.reply, on: false }); } app.toast("The automatic reply is off.", "ok"); }
    catch (e) { app.toast(errText(e), "error"); } finally { setBusy(false); sayAway(); }
  };
  return (
    <div className="top-note away" role="status"><Moon size={14} /><span>Automatic reply is on for {on.map((a) => a.name).join(", ")}.</span>
      <button className="link-btn" disabled={busy} onClick={off}>Turn off</button></div>
  );
}
