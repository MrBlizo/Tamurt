import { accountColor, escapeHtml, initials, isAndroid } from "../util";
import { RichText } from "./RichText";
import { AwaySettings } from "./Writing";
import React, { useEffect, useRef, useState } from "react";
import { ArrowDown, ArrowLeft, ArrowUp, ChevronDown, ChevronRight, ChevronUp, Plus, Minus, Trash2, HardDrive, Filter } from "lucide-react";
import { api, Account, errText, Identity, isGraph, isShared, Rec } from "../api";
import { useApp } from "../store";
import { AccountPref } from "../sounds";
import { pauseAccount } from "../mailActions";
import { Dialog, Field, Toggle } from "./Dialog";
import { FolderPicker } from "./mail/FolderPane";

const FIELDS: [string, string][] = [
  ["subject", "Subject"], ["from", "From"], ["to", "To"], ["cc", "Cc"], ["toOrCc", "To or Cc"], ["anyAddress", "From, To, Cc or Bcc"], ["body", "Body"],
  ["date", "Date"], ["ageDays", "Age in days"], ["priority", "Priority"], ["tag", "Tags"], ["hasAttachment", "Attachment status"], ["status", "Status"], ["size", "Size (KB)"],
];
const TEXT_OPS: [string, string][] = [["contains", "contains"], ["notContains", "doesn't contain"], ["is", "is"], ["isNot", "isn't"], ["beginsWith", "begins with"], ["endsWith", "ends with"]];
const OPS: Record<string, [string, string][]> = {
  date: [["is", "is"], ["isBefore", "is before"], ["isAfter", "is after"]],
  ageDays: [["isGreaterThan", "is greater than"], ["isLessThan", "is less than"], ["is", "is"]],
  priority: [["is", "is"], ["isNot", "isn't"], ["isHigherThan", "is higher than"], ["isLowerThan", "is lower than"]],
  tag: [["contains", "contains"], ["notContains", "doesn't contain"]],
  hasAttachment: [["is", "is"], ["isNot", "isn't"]],
  status: [["is", "is"], ["isNot", "isn't"]],
  size: [["isGreaterThan", "is greater than"], ["isLessThan", "is less than"]],
};
const ACTIONS: [string, string][] = [
  ["moveTo", "Move Message to"], ["copyTo", "Copy Message to"], ["addTag", "Tag Message"], ["markRead", "Mark As Read"], ["markUnread", "Mark As Unread"],
  ["star", "Add Star"], ["setPriority", "Set Priority to"], ["markJunk", "Set Junk Status to Junk"], ["markNotJunk", "Set Junk Status to Not Junk"], ["delete", "Delete Message"], ["stop", "Stop Filter Execution"],
];

interface Cond { field: string; op: string; value: string }
/** conditions of their own, joined with the other word; `not`: none of them */
interface Group { matchAll: boolean; not?: boolean; conditions: Cond[] }
const isGroup = (c: Cond | Group): c is Group => Array.isArray((c as Group).conditions);
export interface FilterData {
  name: string; enabled: boolean; matchAll: boolean; onNewMail: boolean; manual: boolean; afterSend: boolean;
  conditions: (Cond | Group)[]; actions: { kind: string; value: any }[]; order?: number;
}
const freshCond = (): Cond => ({ field: "subject", op: "contains", value: "" });

/** One condition: where, how, what. */
function CondRow({ c, change, add, remove }: { c: Cond; change: (c: Cond) => void; add: () => void; remove?: () => void }) {
  const app = useApp();
  const set = (value: string) => change({ ...c, value });
  const pick = (list: [string, string][], now: string) => <select aria-label="Value" value={now} onChange={(e) => set(e.target.value)}>{list.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select>;
  return (
    <div className="rule-row">
      <select aria-label="Field" value={c.field} onChange={(e) => change({ field: e.target.value, op: (OPS[e.target.value] || TEXT_OPS)[0][0], value: "" })}>{FIELDS.map(([k, l]) => <option key={k} value={k}>{l}</option>)}</select>
      <select aria-label="Comparison" value={c.op} onChange={(e) => change({ ...c, op: e.target.value })}>{(OPS[c.field] || TEXT_OPS).map(([k, l]) => <option key={k} value={k}>{l}</option>)}</select>
      {c.field === "tag" ? pick([["", "Choose..."], ...app.tags.map((t) => [t.key, t.name] as [string, string])], c.value)
        : c.field === "priority" ? pick(PRIORITIES, c.value)
        : c.field === "hasAttachment" ? pick([["yes", "has attachments"], ["no", "has no attachments"]], c.value || "yes")
        : c.field === "status" ? pick([["read", "Read"], ["unread", "Unread"], ["starred", "Starred"], ["junk", "Junk"]], c.value || "read")
        : <input aria-label="Value" value={c.value} type={c.field === "date" ? "date" : c.field === "size" || c.field === "ageDays" ? "number" : "text"} onChange={(e) => set(e.target.value)} />}
      <button className="icon-btn" title="Add a condition" onClick={add}><Plus size={14} /></button>
      <button className="icon-btn" title="Remove this condition" disabled={!remove} onClick={remove}><Minus size={14} /></button>
    </div>
  );
}
const PRIORITIES: [string, string][] = [["1", "Highest"], ["2", "High"], ["3", "Normal"], ["4", "Low"], ["5", "Lowest"]];

export function FilterEditor({ accountId, filter, recId, onClose, onSaved }: { accountId: number; filter: FilterData; recId?: number; onClose: () => void; onSaved?: () => void }) {
  const app = useApp();
  const [f, setF] = useState<FilterData>(filter);
  const put = (list: FilterData["conditions"]) => setF({ ...f, conditions: list });
  const swap = <T,>(l: T[], i: number, ...now: T[]) => [...l.slice(0, i), ...now, ...l.slice(i + 1)];
  const setAct = (i: number, patch: any) => setF({ ...f, actions: f.actions.map((c, j) => (j === i ? { ...c, ...patch } : c)) });
  const save = async () => {
    if (!f.name.trim()) { app.toast("Please name the rule", "error"); return; }
    await api.saveRecord({ id: recId || 0, kind: "filter", parentId: accountId, data: { ...f, order: f.order ?? Date.now() } });
    onSaved?.();
    onClose();
    app.toast("Rule saved", "ok");
  };
  return (
    <Dialog title="Rule" onClose={onClose} width={760}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" onClick={save}>OK</button></>}>
      <Field label="Name of the rule"><input autoFocus value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} /></Field>
      <fieldset className="box">
        <legend>Apply filter when</legend>
        <Toggle checked={f.manual} onChange={(v) => setF({ ...f, manual: v })} label="Manually run" />
        <Toggle checked={f.onNewMail} onChange={(v) => setF({ ...f, onNewMail: v })} label="Getting new mail" />
        <Toggle checked={f.afterSend} onChange={(v) => setF({ ...f, afterSend: v })} label="After sending" />
      </fieldset>
      <div className="radio-row">
        <label><input type="radio" checked={f.matchAll} onChange={() => setF({ ...f, matchAll: true })} /> Match all of the following</label>
        <label><input type="radio" checked={!f.matchAll} onChange={() => setF({ ...f, matchAll: false })} /> Match any of the following</label>
      </div>
      <div className="rule-list conditions">
        {f.conditions.map((c, i) => isGroup(c) ? (
          <div key={i} className="rule-group" role="group" aria-label="Group of conditions">
            <div className="rule-row"><select aria-label="How the group is joined" value={c.not ? "none" : c.matchAll ? "all" : "any"} onChange={(e) => put(swap(f.conditions, i, { ...c, matchAll: e.target.value === "all", not: e.target.value === "none" }))}>
              <option value="any">Any of these</option><option value="all">All of these</option><option value="none">None of these</option></select>
              <button className="icon-btn" title="Remove this group" disabled={f.conditions.length < 2} onClick={() => put(f.conditions.filter((_, j) => j !== i))}><Minus size={14} /></button></div>
            {c.conditions.map((x, k) => <CondRow key={k} c={x} change={(n) => put(swap(f.conditions, i, { ...c, conditions: swap(c.conditions, k, n) }))} add={() => put(swap(f.conditions, i, { ...c, conditions: swap(c.conditions, k, x, freshCond()) }))}
              remove={c.conditions.length > 1 ? () => put(swap(f.conditions, i, { ...c, conditions: c.conditions.filter((_, j) => j !== k) })) : undefined} />)}
          </div>
        ) : <CondRow key={i} c={c} change={(n) => put(swap(f.conditions, i, n))} add={() => put(swap(f.conditions, i, c, freshCond()))} remove={f.conditions.length > 1 ? () => put(f.conditions.filter((_, j) => j !== i)) : undefined} />)}
      </div>
      <button className="link-btn" onClick={() => put([...f.conditions, { matchAll: !f.matchAll, conditions: [freshCond(), freshCond()] }])}><Plus size={13} /> Add a group{f.matchAll ? ' ("any of these")' : ' ("all of these")'}</button>
      <h4>Perform these actions:</h4>
      <div className="rule-list">
        {f.actions.map((a, i) => (
          <div key={i} className="rule-row">
            <select value={a.kind} onChange={(e) => setAct(i, { kind: e.target.value, value: "" })}>
              {ACTIONS.map(([k, l]) => <option key={k} value={k}>{l}</option>)}
            </select>
            {(a.kind === "moveTo" || a.kind === "copyTo") && <FolderPicker value={Number(a.value) || null} onChange={(id) => setAct(i, { value: id })} accountId={accountId} allowNone />}
            {a.kind === "addTag" && <select value={a.value} onChange={(e) => setAct(i, { value: e.target.value })}><option value="">Choose...</option>{app.tags.map((t) => <option key={t.key} value={t.key}>{t.name}</option>)}</select>}
            {a.kind === "setPriority" && <select value={a.value || "2"} onChange={(e) => setAct(i, { value: e.target.value })}>{[["1", "Highest"], ["2", "High"], ["3", "Normal"], ["4", "Low"], ["5", "Lowest"]].map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select>}
            <div className="grow" />
            <button className="icon-btn" onClick={() => setF({ ...f, actions: [...f.actions.slice(0, i + 1), { kind: "markRead", value: "" }, ...f.actions.slice(i + 1)] })}><Plus size={14} /></button>
            <button className="icon-btn" disabled={f.actions.length < 2} onClick={() => setF({ ...f, actions: f.actions.filter((_, j) => j !== i) })}><Minus size={14} /></button>
          </div>
        ))}
      </div>
    </Dialog>
  );
}

export function FiltersDialog({ accountId: initialAcc, onClose }: { accountId?: number; onClose: () => void }) {
  const app = useApp();
  const accounts = app.accounts;
  const [accountId, setAccountId] = useState<number>(initialAcc ?? accounts.find((a) => a.kind !== "local")?.id ?? accounts[0]?.id);
  const [filters, setFilters] = useState<Rec<FilterData>[]>([]);
  const [sel, setSel] = useState<number | null>(null);
  const [editing, setEditing] = useState<{ rec?: Rec<FilterData>; data: FilterData } | null>(null);
  const [runFolder, setRunFolder] = useState<number | null>(app.folders.find((f) => f.accountId === accountId && f.role === "inbox")?.id ?? null);
  const [q, setQ] = useState("");

  const load = () => api.records<FilterData>("filter").then((r) => setFilters(r.filter((x) => x.parentId === accountId).sort((a, b) => (a.data.order ?? a.id) - (b.data.order ?? b.id))));
  useEffect(() => { load(); setRunFolder(app.folders.find((f) => f.accountId === accountId && f.role === "inbox")?.id ?? null); }, [accountId]);

  const move = async (dir: number) => {
    const i = filters.findIndex((f) => f.id === sel);
    const j = i + dir;
    if (i < 0 || j < 0 || j >= filters.length) return;
    const list = [...filters];
    [list[i], list[j]] = [list[j], list[i]];
    for (let k = 0; k < list.length; k++) await api.saveRecord({ ...list[k], data: { ...list[k].data, order: k } });
    load();
  };
  const toggle = async (r: Rec<FilterData>) => { await api.saveRecord({ ...r, data: { ...r.data, enabled: !r.data.enabled } }); load(); };
  const blank: FilterData = { name: "", enabled: true, matchAll: true, onNewMail: true, manual: true, afterSend: false, conditions: [{ field: "subject", op: "contains", value: "" }], actions: [{ kind: "moveTo", value: "" }] };
  const shown = filters.filter((f) => f.data.name.toLowerCase().includes(q.toLowerCase()));

  return (
    <>
      <Dialog title="Rules" onClose={onClose} width={680} footer={<button className="btn primary" onClick={onClose}>Close</button>}>
        <div className="filters-top">
          <Field label="Rules for"><select value={accountId} onChange={(e) => setAccountId(Number(e.target.value))}>{accounts.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}</select></Field>
          <input placeholder="Search rules by name..." value={q} onChange={(e) => setQ(e.target.value)} />
        </div>
        <div className="filters-body">
          <div className="filter-list">
            <div className="filter-head"><span>Filter Name</span><span>Enabled</span></div>
            {shown.length === 0 && <div className="empty-note">No rules yet. Rules sort, tag and clean up new mail by themselves.</div>}
            {shown.map((r) => (
              <div key={r.id} className={"filter-row" + (sel === r.id ? " selected" : "")} onClick={() => setSel(r.id)} onDoubleClick={() => setEditing({ rec: r, data: r.data })}>
                <span>{r.data.name}</span>
                <input type="checkbox" checked={r.data.enabled} onChange={() => toggle(r)} onClick={(e) => e.stopPropagation()} />
              </div>
            ))}
          </div>
          <div className="filter-buttons">
            <button className="btn" onClick={() => setEditing({ data: blank })}>New...</button>
            <button className="btn" disabled={!sel} onClick={() => { const r = filters.find((f) => f.id === sel); if (r) setEditing({ rec: r, data: r.data }); }}>Edit...</button>
            <button className="btn" disabled={!sel} onClick={() => { const r = filters.find((f) => f.id === sel); if (r) setEditing({ data: { ...r.data, name: r.data.name + " (copy)" } }); }}>Copy...</button>
            <button className="btn danger" disabled={!sel} onClick={async () => { if (sel) { await api.deleteRecord(sel); setSel(null); load(); } }}><Trash2 size={14} /> Delete</button>
            <div className="sep-h" />
            <button className="btn" disabled={!sel} onClick={() => move(-1)}><ArrowUp size={14} /> Move Up</button>
            <button className="btn" disabled={!sel} onClick={() => move(1)}><ArrowDown size={14} /> Move Down</button>
          </div>
        </div>
        <div className="filters-run">
          <span>Run selected filter(s) on:</span>
          <FolderPicker value={runFolder} onChange={setRunFolder} accountId={accountId} />
          <button className="btn" disabled={!runFolder} onClick={async () => {
            if (!runFolder) return;
            try { const n = await api.runFilters(runFolder, sel); app.toast(`${n} email${n === 1 ? "" : "s"} matched a rule`, "ok"); app.invalidate(); } catch (e) { app.toast(errText(e), "error"); }
          }}>Run Now</button>
        </div>
      </Dialog>
      {editing && <FilterEditor accountId={accountId} filter={editing.data} recId={editing.rec?.id} onClose={() => setEditing(null)} onSaved={load} />}
    </>
  );
}

// ---------------------------------------------------------------- account settings tab

type Section = "away" | "account" | "server" | "copies" | "composition" | "junk" | "smtp" | "identities";

/** The signature with formatting and pictures; one written as plain text before is taken over. */
function SignatureField({ id, onChange }: { id: Identity; onChange: (p: Partial<Identity>) => void }) {
  const [code, setCode] = useState(false);
  const html = id.signatureHtml ? id.signature : escapeHtml(id.signature || "").replace(/\n/g, "<br>");
  return (
    <div className="field signature-field">
      <span className="field-label">Signature</span>
      <span className="field-input">
        {code ? <textarea rows={7} aria-label="Signature as HTML" className="mono" value={html} onChange={(e) => onChange({ signature: e.target.value, signatureHtml: true })} />
          : <RichText label="Signature" value={html} onChange={(v) => onChange({ signature: v, signatureHtml: true })} />}
        <button type="button" className="link-btn" onClick={() => setCode(!code)}>{code ? "Back to the editor" : "Edit as HTML"}</button>
      </span>
    </div>
  );
}

/** Mailboxes that colleagues share, like info@company.com: each becomes an account of its own. */
function SharedMailbox({ owner }: { owner: Account }) {
  const app = useApp();
  const [open, setOpen] = useState(false);
  const [email, setEmail] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const have = app.accounts.filter((a) => isShared(a) && a.username.toLowerCase() === owner.email.toLowerCase());
  const add = async () => {
    setBusy(true);
    try {
      const id = await api.addSharedMailbox(owner.id, email.trim(), name.trim());
      await app.refresh(); app.invalidate();
      app.toast(`${email.trim()} is in Tamurt now`, "ok");
      setOpen(false); setEmail(""); setName("");
      app.getNewMail(id);
    } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(false); }
  };
  return (
    <>
      <h3>Shared mailboxes</h3>
      <p className="muted small">An address that you answer together with others at work, like info@company.com. Tamurt opens it with your own sign-in, and what you send from it carries its address.</p>
      {have.length > 0 && <p>{have.map((a) => a.email).join(", ")}</p>}
      {!open ? <button className="btn" onClick={() => setOpen(true)}>Add a shared mailbox...</button> : (
        <div className="shared-add">
          <div className="row2">
            <Field label="Its address"><input autoFocus type="email" value={email} placeholder="info@company.com" onChange={(e) => setEmail(e.target.value)} onKeyDown={(e) => e.key === "Enter" && /@.+\./.test(email) && !busy && add()} /></Field>
            <Field label="Name people see"><input value={name} placeholder="Customer support" onChange={(e) => setName(e.target.value)} /></Field>
          </div>
          <div className="btn-row"><button className="btn primary" disabled={busy || !/@.+\./.test(email)} onClick={add}>{busy ? "Waiting for browser..." : "Sign in and add"}</button><button className="btn" disabled={busy} onClick={() => setOpen(false)}>Cancel</button></div>
        </div>
      )}
    </>
  );
}

/** All accounts, and the pages of the one that is opened. `list` shows only the list (used while searching). */
export function AccountsSettings({ accountId, n, list }: { accountId?: number; n?: number; list?: boolean }) {
  const app = useApp();
  const prefs = app.setting<Record<string, AccountPref>>("account.prefs") || {};
  const [accId, setAccId] = useState<number>(accountId ?? 0);
  const [section, setSection] = useState<Section>("account");
  const acc = app.accounts.find((a) => a.id === accId);
  const local = app.accounts.find((a) => a.kind === "local");
  const [form, setForm] = useState<Account | null>(acc || null);
  const [password, setPassword] = useState("");
  const [idents, setIdents] = useState<Rec<Identity>[]>([]);
  const [busy, setBusy] = useState("");

  useEffect(() => { setAccId(accountId ?? 0); setSection("account"); }, [accountId, n]);
  useEffect(() => { setForm(app.accounts.find((a) => a.id === accId) || null); setPassword(""); }, [accId, app.accounts]);
  useEffect(() => { setIdents(app.identitiesFor(accId)); }, [accId, app.identities]);

  const mine = app.accounts.filter((a) => a.kind !== "local");
  const dragged = useRef<number | null>(null);
  const [over, setOver] = useState(-1);
  const move = async (from: number, to: number) => {
    if (from === to || to < 0 || to >= mine.length) return;
    // the colours go by the order: each account keeps the one it has
    app.setSetting("accounts.colors", { ...(app.setting<Record<string, string>>("accounts.colors") || {}), ...Object.fromEntries(mine.map((a) => [a.id, accountColor(a.sortOrder, a.id)])) });
    const next = [...mine];
    next.splice(to, 0, ...next.splice(from, 1));
    try { await api.reorderAccounts(next.map((a) => a.id)); await app.refresh(); app.invalidate(); } catch (e) { app.toast(errText(e), "error"); }
  };

  if (!form || list) return (
    <section>
      <h2>Accounts</h2>
      {mine.map((a, i) => (
        <div key={a.id} className={"account-line" + (over === i && dragged.current !== null && dragged.current !== i ? " over" : "")} draggable={!isAndroid && mine.length > 1}
          onDragStart={(e) => { dragged.current = i; e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", a.email); }} onDragOver={(e) => { if (dragged.current !== null) { e.preventDefault(); setOver(i); } }} onDragEnd={() => { dragged.current = null; setOver(-1); }}
          onDrop={(e) => { e.preventDefault(); const from = dragged.current; dragged.current = null; setOver(-1); if (from !== null) move(from, i); }}>
        <button className="account-card" onClick={() => { setAccId(a.id); setSection("account"); }}>
          <span className="avatar" style={{ background: accountColor(a.sortOrder, a.id) }}>{initials(a.fullName || a.email)}</span>
          <span className="grow"><b>{a.name}{prefs[a.id]?.paused && <em className="paused-mark">Paused</em>}</b><small>{[a.email !== a.name && a.email, a.oauthProvider === "google" ? "Google" : isShared(a) ? "Shared mailbox" : isGraph(a) ? "Microsoft 365" : a.oauthProvider === "microsoft" ? "Microsoft" : a.kind.toUpperCase()].filter(Boolean).join(" · ")}</small></span>
          <ChevronRight size={17} />
        </button>
        {mine.length > 1 && <span className="account-move">
          <button className="icon-btn" title="Move up" aria-label={`Move ${a.name} up`} disabled={i === 0} onClick={() => move(i, i - 1)}><ChevronUp size={16} /></button>
          <button className="icon-btn" title="Move down" aria-label={`Move ${a.name} down`} disabled={i === mine.length - 1} onClick={() => move(i, i + 1)}><ChevronDown size={16} /></button>
        </span>}
        </div>
      ))}
      {mine.length > 1 && <p className="muted small">The folders beside your mail stand in this order.</p>}
      {!app.accounts.some((a) => a.kind !== "local") && <p className="muted">No email account yet.</p>}
      <div className="btn-row">
        <button className="btn primary" onClick={() => app.openDialog("accountWizard")}><Plus size={15} /> Add an email account</button>
        {!isAndroid && <button className="btn" onClick={() => app.openDialog("thunderbirdImport")}>Import from Thunderbird</button>}
        <button className="btn" onClick={() => app.openDialog("bringIn")}>Import files</button>
        {local && <button className="btn" onClick={() => setAccId(local.id)}><HardDrive size={15} /> {local.name}</button>}
      </div>
    </section>
  );
  const set = (patch: Partial<Account>) => setForm({ ...form, ...patch });
  const paused = !!prefs[form.id]?.paused;
  const save = async () => {
    try {
      await api.saveAccount({ ...form, password: password ? password : null });
      for (const i of idents) await api.saveRecord(i);
      await app.refresh();
      app.toast("Account settings saved", "ok");
    } catch (e) { app.toast(errText(e), "error"); }
  };
  const ident = idents.find((i) => i.data.isDefault) || idents[0];
  const setIdent = (id: number, patch: Partial<Identity>) => setIdents(idents.map((i) => (i.id === id ? { ...i, data: { ...i.data, ...patch } } : i)));
  const real = form.kind === "imap" || form.kind === "pop3", graph = isGraph(form);

  const nav: [Section, string][] = [["account", "You and signature"], ["identities", "Other addresses"], ["server", "Server and sign-in"], ["smtp", "Sending"], ["copies", "Folders"], ["composition", "Writing"], ["away", "Automatic reply"], ["junk", "Junk mail"]].filter(([k]) => !graph || k !== "smtp") as [Section, string][];

  return (
    <div className="account-page">
      <div className="account-top">
        <button className="back-btn" onClick={() => setAccId(0)}><ArrowLeft size={17} /> All accounts</button>
        <span className="grow" />
        <button className="btn" onClick={() => app.openDialog("filters", { accountId: accId })}><Filter size={14} /> Rules</button>
        {form.kind !== "local" && <button className="btn danger" onClick={() => app.openDialog("confirm", {
          title: "Remove Account", text: `Remove "${form.name}" from Tamurt, with its emails and its synced calendar, contacts and tasks? Nothing is deleted on the server.`, okLabel: "Remove", danger: true,
          onOk: async () => { await api.deleteAccount(form.id); setAccId(0); await app.refresh(); app.invalidate(); },
        })}>Remove account</button>}
      </div>
      <h1 className="account-name">{form.kind !== "local" && <i className="acc-mark" style={{ background: accountColor(form.sortOrder, form.id) }} />}{form.name}</h1>
      {paused && <div className="notice paused-note"><span className="grow">This account is paused. Tamurt doesn't check it, and its mail here stays as it is.</span><button className="btn" onClick={() => pauseAccount(app, form, false)}>Resume</button></div>}
      {form.kind !== "local" && <div className="account-tabs" role="tablist">{nav.map(([k, l]) => <button key={k} role="tab" aria-selected={section === k} className={section === k ? "on" : ""} onClick={() => setSection(k)}>{l}</button>)}</div>}
        {form.kind === "local" ? (
          <section>
            <h2>{isAndroid ? "On This Device" : "On This Computer"}</h2>
            <p className="muted">These folders hold the Outbox (messages waiting to be sent) and anything you keep only on this {isAndroid ? "phone" : "computer"}.</p>
            <Field label="Account name"><input value={form.name} onChange={(e) => set({ name: e.target.value })} /></Field>
            <div className="form-actions"><button className="btn primary" onClick={save}>Save</button></div>
          </section>
        ) : (
          <>
            {section === "account" && (
              <section>
                <h2>You and signature</h2>
                <Field label="Account name"><input value={form.name} onChange={(e) => set({ name: e.target.value })} /></Field>
                <h3>Default identity</h3>
                <p className="muted small">Each account has an identity, which is the information other people see when they read your messages.</p>
                {ident && (
                  <>
                    <Field label="Your name"><input value={ident.data.name} onChange={(e) => setIdent(ident.id, { name: e.target.value })} /></Field>
                    <Field label="Email address"><input value={ident.data.email} onChange={(e) => { setIdent(ident.id, { email: e.target.value }); set({ email: e.target.value }); }} /></Field>
                    <Field label="Reply-to address"><input value={ident.data.replyTo} onChange={(e) => setIdent(ident.id, { replyTo: e.target.value })} placeholder="Recipients will reply to this other address" /></Field>
                    <Field label="Organization"><input value={ident.data.organization} onChange={(e) => setIdent(ident.id, { organization: e.target.value })} /></Field>
                    <SignatureField key={ident.id} id={ident.data} onChange={(p) => setIdent(ident.id, p)} />
                  </>
                )}
                <div className="form-actions"><button className="btn primary" onClick={save}>Save</button></div>
              </section>
            )}
            {section === "identities" && (
              <section>
                <h2>Other addresses</h2>
                <p className="muted small">Send from different addresses with this account. The default identity is used unless you pick another in the From field.</p>
                {idents.map((i) => (
                  <div key={i.id} className="identity-card">
                    <div className="row2">
                      <Field label="Name"><input value={i.data.name} onChange={(e) => setIdent(i.id, { name: e.target.value })} /></Field>
                      <Field label="Email"><input value={i.data.email} onChange={(e) => setIdent(i.id, { email: e.target.value })} /></Field>
                    </div>
                    <SignatureField id={i.data} onChange={(p) => setIdent(i.id, p)} />
                    <div className="row2">
                      <label className="check"><input type="radio" checked={i.data.isDefault} onChange={() => setIdents(idents.map((x) => ({ ...x, data: { ...x.data, isDefault: x.id === i.id } })))} /> Default</label>
                      <Toggle checked={i.data.composeHtml} onChange={(v) => setIdent(i.id, { composeHtml: v })} label="Compose in HTML" />
                      <button className="btn small danger" disabled={idents.length < 2} onClick={async () => { await api.deleteRecord(i.id); await app.refresh(); }}>Delete</button>
                    </div>
                  </div>
                ))}
                <div className="form-actions">
                  <button className="btn" onClick={async () => { await api.saveRecord({ id: 0, kind: "identity", parentId: accId, data: { name: ident?.data.name || "", email: "", replyTo: "", organization: "", signature: "", signatureHtml: false, isDefault: false, composeHtml: true } }); await app.refresh(); }}><Plus size={14} /> Add Identity</button>
                  <button className="btn primary" onClick={save}>Save</button>
                </div>
              </section>
            )}
            {section === "server" && (
              <section>
                <h2>Server and sign-in</h2>
                {!real && <div className="notice">This is a sample account. It has no real server: Get Messages delivers sample mail and sending keeps a copy in Sent.</div>}
                {graph ? <p className="muted">{isShared(form) ? `A shared mailbox. Tamurt opens it with the Microsoft account of ${form.username}.` : "Microsoft 365, through Microsoft's own way in. There is no server to set up."}</p> : <><Field label="Server type"><input disabled value={form.kind === "imap" ? "IMAP Mail Server" : form.kind === "pop3" ? "POP Mail Server" : "Sample (offline)"} /></Field>
                <div className="row2">
                  <Field label="Server name"><input value={form.inHost} disabled={!real} onChange={(e) => set({ inHost: e.target.value })} /></Field>
                  <Field label="Port"><input type="number" value={form.inPort} disabled={!real} onChange={(e) => set({ inPort: Number(e.target.value) })} /></Field>
                </div>
                <Field label="User name"><input value={form.username} disabled={!real} onChange={(e) => set({ username: e.target.value })} /></Field>
                <div className="row2">
                  <Field label="Connection security"><select value={form.inSecurity} disabled={!real} onChange={(e) => set({ inSecurity: e.target.value })}><option value="ssl">SSL/TLS</option><option value="starttls">STARTTLS</option><option value="none">None</option></select></Field>
                  <Field label="Authentication method"><select value={form.auth} disabled={!real} onChange={(e) => set({ auth: e.target.value })}><option value="password">Normal password</option><option value="oauth2">OAuth2</option></select></Field>
                </div></>}
                {form.auth === "oauth2" ? (
                  <div className="row2">
                    <span className="muted">{form.oauthSignedIn ? "Signed in." : "Not signed in yet."}</span>
                    <button className="btn" disabled={!!busy} onClick={async () => { setBusy("oauth"); try { await save(); app.toast(await api.oauthSignIn(form.id, isShared(form) ? "microsoft-mail-shared" : graph ? "microsoft-mail" : form.oauthProvider || (form.inHost.includes("gmail") ? "google" : "microsoft"), graph ? form.username : form.email), "ok"); await app.refresh(); } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(""); } }}>{busy === "oauth" ? "Waiting for browser..." : "Sign in..."}</button>
                  </div>
                ) : real && (
                  <Field label="Password" hint={form.hasPassword ? "A password is saved. Type a new one to replace it." : "No password saved."}><input type="password" value={password} onChange={(e) => setPassword(e.target.value)} /></Field>
                )}
                {form.oauthProvider === "microsoft" && form.oauthSignedIn && !isShared(form) && !/@(outlook|hotmail|live|msn)\./i.test(form.email) && <SharedMailbox owner={form} />}
                {form.oauthProvider === "microsoft" && form.oauthSignedIn && !isShared(form) && (
                  <>
                    <h3>Focused Inbox</h3>
                    <p className="muted small">Show the Inbox in Outlook's own two tabs, Focused and Other, sorted by Microsoft the same as in Outlook.{!graph && " It needs one more Microsoft sign-in that only lets Tamurt read how your mail is sorted."}</p>
                    {app.accountOf(form.id)?.focused ? (
                      <div className="row2">
                        <span className="muted">Focused Inbox is on.</span>
                        <button className="btn" disabled={!!busy} onClick={async () => { setBusy("focused"); try { await api.focusedOff(form.id); await app.refresh(); app.toast("Focused Inbox is off.", "ok"); } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(""); } }}>Turn off</button>
                      </div>
                    ) : (
                      <button className="btn" disabled={!!busy} onClick={async () => { setBusy("focused"); try { app.toast(await api.focusedOn(form.id), "ok"); await app.refresh(); } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(""); } }}>{busy === "focused" ? "Waiting for browser..." : "Turn on Focused Inbox..."}</button>
                    )}
                  </>
                )}
                {(form.oauthProvider === "google" || form.oauthProvider === "microsoft") && form.oauthSignedIn && !isShared(form) && (
                  <>
                    <h3>Calendar, contacts and tasks</h3>
                    <p className="muted small">Sync this account's {form.oauthProvider === "google" ? "Google Calendar, Contacts and Tasks" : "Outlook calendar, contacts and To Do tasks"} with Tamurt, both ways, so the same events, people and tasks show on your phone, laptop and the web. It needs one more sign-in that only gives Tamurt those three.</p>
                    {app.accountOf(form.id)?.calendarSync ? (
                      <div className="row2">
                        <span className="muted">Calendar, contacts and tasks are synced.</span>
                        <button className="btn" disabled={!!busy} onClick={async () => { setBusy("cal"); try { await api.calendarSyncOff(form.id); await app.refresh(); app.toast("Sync is off.", "ok"); } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(""); } }}>Turn off</button>
                      </div>
                    ) : (
                      <button className="btn" disabled={!!busy} onClick={async () => { setBusy("cal"); try { app.toast(await api.calendarSyncOn(form.id), "ok"); await app.refresh(); } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(""); } }}>{busy === "cal" ? "Waiting for browser..." : "Sync calendar, contacts and tasks..."}</button>
                    )}
                  </>
                )}
                <h3>Checking for mail</h3>
                <Toggle checked={paused} onChange={(v) => pauseAccount(app, form, v)} label="Pause this account: stop checking it for a while" />
                <Toggle checked={prefs[form.id]?.alerts !== false} onChange={(v) => app.setSetting("account.prefs", { ...prefs, [form.id]: { ...prefs[form.id], alerts: v } })} label="Alerts and sounds for this account's new mail" />
                <Toggle checked={form.checkOnStart} onChange={(v) => set({ checkOnStart: v })} label="Check for new messages at startup" />
                <div className="inline-field">
                  <Toggle checked={form.checkEvery > 0} onChange={(v) => set({ checkEvery: v ? 10 : 0 })} label="Check for new messages every" />
                  <input type="number" min={1} className="tiny-input" value={form.checkEvery || 10} disabled={!form.checkEvery} onChange={(e) => set({ checkEvery: Number(e.target.value) })} /> minutes
                </div>
                {form.kind === "pop3" && <Toggle checked={form.leaveOnServer} onChange={(v) => set({ leaveOnServer: v })} label="Leave messages on server" />}
                <div className="form-actions">
                  {real && <button className="btn" disabled={!!busy} onClick={async () => { setBusy("test"); try { const l = await api.testAccount({ ...form, password: password || null }); app.toast(l.join(" "), "ok"); } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(""); } }}>{busy === "test" ? "Testing..." : "Test Connection"}</button>}
                  <button className="btn primary" onClick={save}>Save</button>
                </div>
              </section>
            )}
            {section === "copies" && (
              <section>
                <h2>Folders</h2>
                <p className="muted small">Where Tamurt keeps copies of what you send, your drafts and templates.</p>
                {["sent", "drafts", "templates", "archive", "junk", "trash"].map((role) => {
                  const f = app.folders.find((x) => x.accountId === accId && x.role === role);
                  return <Field key={role} label={{ sent: "Sent copies in", drafts: "Drafts in", templates: "Templates in", archive: "Archives in", junk: "Junk in", trash: "Deleted messages in" }[role]!}><input disabled value={f ? f.name : "(created when first needed)"} /></Field>;
                })}
              </section>
            )}
            {section === "composition" && ident && (
              <section>
                <h2>Writing</h2>
                <Toggle checked={ident.data.composeHtml} onChange={(v) => setIdent(ident.id, { composeHtml: v })} label="Compose messages in HTML format" />
                <p className="muted small">Reply position, quoting and signature placement are shared settings: see Settings &gt; Writing.</p>
                <div className="form-actions"><button className="btn primary" onClick={save}>Save</button></div>
              </section>
            )}
            {section === "away" && <AwaySettings account={form} />}
            {section === "junk" && (
              <section>
                <h2>Junk mail</h2>
                <p className="muted small">Tamurt learns from what you mark as Junk or Not Junk, then marks similar new mail by itself.</p>
                <Toggle checked={form.junkEnabled} onChange={(v) => set({ junkEnabled: v })} label="Enable adaptive junk mail controls for this account" />
                <Toggle checked={form.junkMove} onChange={(v) => set({ junkMove: v })} label='Move new junk messages to the "Junk" folder' />
                <Toggle checked={form.junkMarkRead} onChange={(v) => set({ junkMarkRead: v })} label="Mark messages determined to be junk as read" />
                <Toggle checked={app.setting("junk.trustContacts")} onChange={(v) => app.setSetting("junk.trustContacts", v)} label="Don't mark mail as junk if the sender is in my address books" />
                <div className="form-actions"><button className="btn primary" onClick={save}>Save</button></div>
              </section>
            )}
            {section === "smtp" && (
              <section>
                <h2>Sending (SMTP server)</h2>
                {!real && <div className="notice">Sample accounts don't connect to an outgoing server.</div>}
                <div className="row2">
                  <Field label="Server name"><input value={form.outHost} disabled={!real} onChange={(e) => set({ outHost: e.target.value })} /></Field>
                  <Field label="Port"><input type="number" value={form.outPort} disabled={!real} onChange={(e) => set({ outPort: Number(e.target.value) })} /></Field>
                </div>
                <Field label="Connection security"><select value={form.outSecurity} disabled={!real} onChange={(e) => set({ outSecurity: e.target.value })}><option value="ssl">SSL/TLS</option><option value="starttls">STARTTLS</option><option value="none">None</option></select></Field>
                <Field label="User name"><input value={form.outUsername} disabled={!real} onChange={(e) => set({ outUsername: e.target.value })} placeholder={form.username} /></Field>
                <div className="form-actions"><button className="btn primary" onClick={save}>Save</button></div>
              </section>
            )}
          </>
        )}
    </div>
  );
}
