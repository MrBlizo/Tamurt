import { addDays, isAndroid } from "../util";
// 0.6 "beyond Thunderbird": snooze, undo / scheduled send, follow-up reminders,
// unsubscribe and Subscriptions, Files, the Ctrl+K command palette and the app lock.
import React, { useEffect, useMemo, useRef, useState } from "react";
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import {
  AlarmClock, Hourglass, ArrowLeft, BellOff, MoreVertical, Command, FileText, Image as ImageIcon, Lock, MailMinus, Paperclip, Search, Fingerprint, ScanFace, ShieldCheck, Undo2,
} from "lucide-react";
import { api, errText, FileRow, MsgHeader, Subscription, Waiting } from "../api";
import { FileGlyph, openFiles } from "./Viewer";
import { tell, useApp } from "../store";
import { useMailActions } from "../mailActions";
import { MenuItem, menuAt } from "./Menu";
import { Dialog, Field, Toggle } from "./Dialog";
import { accountColor, fmtDate, fmtSize, usePhone } from "../util";

/** The icon beside a page's name; on a phone, an arrow that leads back. */
function ToolBack({ icon }: { icon: React.ReactNode }) {
  const app = useApp();
  return usePhone() ? <button className="m3-icon" title="Back" onClick={() => app.closeTab(app.active)}><ArrowLeft size={22} /></button> : <>{icon}</>;
}

// ------------------------------------------------------------------ times

const at = (d: Date, h: number, m = 0) => { const x = new Date(d); x.setHours(h, m, 0, 0); return x.getTime(); };

/** The usual "when": later today, tomorrow morning, the weekend, next week. */
export function timeChoices(now = new Date()): { label: string; at: number }[] {
  const out: { label: string; at: number }[] = [];
  if (now.getHours() < 17) out.push({ label: "Later today", at: at(now, Math.max(now.getHours() + 3, 13)) });
  out.push({ label: "Tomorrow", at: at(addDays(now, 1), 8) });
  const day = now.getDay();
  if (day >= 1 && day <= 4) out.push({ label: "This weekend", at: at(addDays(now, 6 - day), 9) });
  out.push({ label: "Next week", at: at(addDays(now, ((8 - day) % 7) || 7), 8) });
  return out;
}

const whenText = (t: number) => {
  const d = new Date(t);
  const today = new Date();
  const days = Math.round((at(d, 0) - at(today, 0)) / 86_400_000);
  const time = d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  if (days === 0) return `today at ${time}`;
  if (days === 1) return `tomorrow at ${time}`;
  if (days > 1 && days < 7) return `${d.toLocaleDateString(undefined, { weekday: "long" })} at ${time}`;
  return `${d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: d.getFullYear() === today.getFullYear() ? undefined : "numeric" })} at ${time}`;
};
export { whenText };

/** Asks for a date and time. */
export function PickTimeDialog({ title, okLabel, onPick, onClose }: { title: string; okLabel: string; onPick: (t: number) => void; onClose: () => void }) {
  const tomorrow = at(addDays(new Date(), 1), 8);
  const pad = (n: number) => String(n).padStart(2, "0");
  const local = (t: number) => { const d = new Date(t); return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`; };
  const [v, setV] = useState(local(tomorrow));
  const t = new Date(v).getTime();
  const bad = !t || t <= Date.now();
  return (
    <Dialog title={title} onClose={onClose} width={360} className="pick-time"
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={bad} onClick={() => { onPick(t); onClose(); }}>{okLabel}</button></>}>
      <Field label="Date and time" hint={bad ? "Choose a time in the future." : whenText(t)}>
        <input type="datetime-local" value={v} min={local(Date.now())} max="9999-12-31T23:59" onChange={(e) => setV(e.target.value)} autoFocus />
      </Field>
    </Dialog>
  );
}

// ------------------------------------------------------------------ snooze

export function useSnooze() {
  const app = useApp();
  const snooze = async (hs: MsgHeader[], until: number) => {
    if (!hs.length) return;
    try {
      await api.snooze(hs.map((h) => h.id), until);
      app.toast(`Snoozed until ${whenText(until)}`, "info", { label: "Undo", run: async () => { await api.snooze(hs.map((h) => h.id), 0); app.invalidate(); } });
      app.invalidate();
    } catch (e) { app.toast(errText(e), "error"); }
  };
  const menu = (hs: MsgHeader[]): MenuItem[] => [
    ...timeChoices().map((c) => ({ label: c.label, shortcut: new Date(c.at).toLocaleString(undefined, { weekday: "short", hour: "numeric", minute: "2-digit" }), onClick: () => snooze(hs, c.at) })),
    { separator: true },
    { label: "Pick a date and time...", onClick: () => app.openDialog("pickTime", { title: "Snooze until", okLabel: "Snooze", onPick: (t: number) => snooze(hs, t) }) },
    ...(hs.some((h) => h.snoozeUntil > 0) ? [{ separator: true }, { label: "Unsnooze (back now)", onClick: async () => { await api.snooze(hs.map((h) => h.id), 0); app.invalidate(); } }] : []),
  ];
  return { snooze, menu };
}

export function SnoozedTab() {
  const app = useApp();
  const actions = useMailActions();
  const { menu } = useSnooze();
  const phone = usePhone();
  const [list, setList] = useState<MsgHeader[] | null>(null);
  useEffect(() => { api.snoozed().then(setList).catch(() => setList([])); }, [app.dataVersion]);
  return (
    <div className="tool-page">
      <div className="tool-head"><ToolBack icon={<AlarmClock size={20} />} /><h2>Snoozed</h2><span className="muted">Emails you put aside. Each one comes back to the top of its folder, unread, at its time.</span></div>
      {list === null ? <div className="muted pad">Loading...</div> : !list.length ? (
        <div className="empty-state"><AlarmClock size={34} /><div>Nothing is snoozed.</div><div className="muted small">{phone ? "Open an email and choose Snooze in its menu." : "Right-click an email, or use the clock button above it, to snooze it."}</div></div>
      ) : (
        <div className="tool-list" role="list">
          {list.map((m) => (
            <div key={m.id} className="tool-row snoozed-row" role="listitem" onDoubleClick={() => actions.openInTab(m)}>
              <div className="grow ellipsis">
                <div className="ellipsis"><b>{m.fromName || m.fromAddr}</b> <span className="muted">· {app.folderName(m.folderId)}</span></div>
                <div className="ellipsis">{m.subject || "(no subject)"}</div>
              </div>
              <span className="snooze-when" title={new Date(m.snoozeUntil).toLocaleString()}><AlarmClock size={13} /> {whenText(m.snoozeUntil)}</span>
              <button className="btn small" onClick={() => actions.openInTab(m)}>Open</button>
              <button className="btn small" onClick={(e) => menuAt(e.currentTarget, menu([m]))}>Change</button>
              <button className="btn small" onClick={async () => { await api.snooze([m.id], 0); app.invalidate(); }}>Back now</button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ "remind me if nobody replies"

/** Nine in the morning, on each of the coming days. */
function dayChoices(now = new Date()): { label: string; at: number }[] {
  return [1, 2, 3, 4, 5, 6, 7].map((n) => {
    const d = addDays(now, n);
    return { label: n === 1 ? "Tomorrow" : n === 7 ? "In a week" : d.toLocaleDateString(undefined, { weekday: "long" }), at: at(d, 9) };
  });
}

/** The days to choose from, a date of your own and, when one is set, no reminder. */
export function useReplyDays() {
  const app = useApp();
  return (current: number, pick: (t: number) => void): MenuItem[] => [
    ...(current ? [{ label: "No reminder", onClick: () => pick(0) }, { separator: true }] : []),
    ...dayChoices().map((c) => ({ label: c.label, checked: current ? c.at === current : undefined, shortcut: new Date(c.at).toLocaleString(undefined, { day: "numeric", month: "short", hour: "numeric", minute: "2-digit" }), onClick: () => pick(c.at) })),
    { separator: true },
    { label: "Pick a date and time...", onClick: () => app.openDialog("pickTime", { title: "Remind me if nobody has replied by", okLabel: "Remind me", onPick: pick }) },
  ];
}

/** Sent emails that wait for an answer; the list follows what comes in. */
export function useWaiting(on = true) {
  const app = useApp();
  const days = useReplyDays();
  const [list, setList] = useState<Waiting[] | null>(null);
  useEffect(() => {
    if (!on || !app.boot || app.boot.screenshot) return;
    const load = () => { api.waiting().then((w) => setList(w || [])).catch(() => setList([])); };
    load();
    const off = listen("reminders", load);
    return () => { off.then((f) => f()).catch(() => {}); };
  }, [on, app.boot, app.dataVersion]);
  const say = (t: number) => app.toast(t ? `You'll be reminded ${whenText(t)} if nobody has replied` : "No reminder for this email any more", "ok");
  const run = async (f: () => Promise<unknown>, t: number) => { try { await f(); say(t); app.invalidate(); } catch (e) { app.toast(errText(e), "error"); } };
  /** for emails you sent */
  const menu = (hs: MsgHeader[]): MenuItem[] => days(list?.find((w) => hs.length === 1 && w.mail === hs[0].id)?.due || 0, (t) => run(() => api.waitingSet(hs.map((h) => h.id), t), t));
  /** for one that waits already */
  const change = (w: Waiting): MenuItem[] => days(w.due, (t) => run(() => api.waitingMove(w.key, t), t));
  const stop = (w: Waiting) => run(() => api.waitingMove(w.key, 0), 0);
  return { list, menu, change, stop };
}

/** Whether every one of these emails is one you sent, so somebody could answer it. */
export function useSentByMe() {
  const app = useApp();
  const own = useMemo(() => new Set([...app.accounts.map((a) => a.email.toLowerCase()), ...app.identities.map((i) => i.data.email.toLowerCase())]), [app.accounts, app.identities]);
  return (hs: MsgHeader[]) => hs.length > 0 && hs.every((h) => own.has(h.fromAddr.toLowerCase()) && !["drafts", "outbox", "templates"].includes(app.folders.find((f) => f.id === h.folderId)?.role || ""));
}

/** What the reminder on these emails is called: for ones you sent, or for one that somebody sent you. Empty: it makes no sense for them. */
export function useWaitLabel() {
  const app = useApp();
  const mine = useSentByMe();
  return (hs: MsgHeader[], phone = false) => {
    if (mine(hs)) return phone ? "Remind me if nobody replies" : "Remind Me if Nobody Replies";
    const role = hs.length === 1 && (app.folders.find((f) => f.id === hs[0].folderId)?.role || "");
    if (role === false || ["drafts", "outbox", "templates", "sent", "junk", "trash"].includes(role)) return "";
    return phone ? "Remind me if they don't write again" : "Remind Me if They Don't Write Again";
  };
}

export function WaitingTab() {
  const app = useApp();
  const actions = useMailActions();
  const { list, change, stop } = useWaiting();
  const phone = usePhone();
  const open = (w: Waiting) => (w.mail ? actions.openInTab({ id: w.mail, subject: w.subject } as MsgHeader) : app.toast("That email isn't here any more. It was deleted.", "error"));
  return (
    <div className="tool-page">
      <div className="tool-head"><ToolBack icon={<Hourglass size={20} />} /><h2>Waiting for a reply</h2><span className="muted">Emails with a reminder: ones you sent, and ones whose sender still owes you something. An email leaves this list by itself when somebody answers.</span></div>
      {list === null ? <div className="muted pad">Loading...</div> : !list.length ? (
        <div className="empty-state"><Hourglass size={34} /><div>No email is waiting for a reply.</div><div className="muted small">{phone ? "Open an email you sent and choose Remind me if nobody replies in its menu." : "Press Remind when you write an email, or right-click one you sent."}</div></div>
      ) : (
        <div className="tool-list" role="list">
          {list.map((w) => (
            <div key={w.key} className="tool-row snoozed-row waiting-row" role="listitem" onDoubleClick={() => open(w)}>
              <div className="grow ellipsis">
                <div className="ellipsis"><b>{w.to || "Nobody"}</b> <span className="muted">{w.theirs ? "wrote" : "sent"} {fmtDate(w.sent)}</span></div>
                <div className="ellipsis">{w.subject || "(no subject)"}</div>
              </div>
              <span className={"snooze-when" + (w.due <= Date.now() ? " late" : "")} title={new Date(w.due).toLocaleString()}>{w.due <= Date.now() ? "No reply yet" : <><AlarmClock size={13} /> {whenText(w.due)}</>}</span>
              {w.mail > 0 && <button className="btn small" onClick={() => actions.reply(w.mail)}>{w.theirs ? "Reply" : "Follow up"}</button>}
              <button className="btn small" onClick={(e) => menuAt(e.currentTarget, change(w))}>Change</button>
              {!phone && <button className="btn small" onClick={() => stop(w)}>Remove</button>}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ unsubscribe

export function useUnsubscribe() {
  const app = useApp();
  return async (id: number, name: string) => {
    try {
      const r = await api.unsubscribe(id);
      if (r.kind === "done") {
        app.toast(`Unsubscribed from ${name}. They may need a few days to stop.`, "ok");
      } else if (r.kind === "open") {
        await api.openExternal(r.url);
        await api.markUnsubscribed(r.sender);
        app.toast(`${name}'s unsubscribe page is open in your browser. Finish there.`, "info");
      } else {
        app.openDialog("confirm", {
          title: "Unsubscribe by email",
          text: `${name} asks for an email to ${r.to} to unsubscribe. Send it from your account now?`,
          okLabel: "Send",
          onOk: async () => {
            const acc = app.accountOf((await api.message(id)).accountId);
            try {
              await api.send({ accountId: acc?.id || 0, fromName: acc?.name || "", fromAddr: acc?.email || "", to: [r.to], cc: [], bcc: [], replyTo: "", subject: r.subject || "unsubscribe", bodyHtml: "", bodyText: "unsubscribe", isHtml: false, attachments: [], inReplyTo: "", references: "", priority: 3, receipt: false, sendAt: Date.now() }, false);
              await api.markUnsubscribed(r.sender);
              app.toast(`Unsubscribe email sent to ${name}.`, "ok");
            } catch (e) { app.toast(errText(e), "error"); }
          },
        });
      }
      app.invalidate();
    } catch (e) { app.toast(errText(e), "error"); }
  };
}

/** "All accounts" or one email account; remembered between visits. */
function useToolAccount(): [number | null, (id: number | null) => void] {
  const app = useApp();
  const v = app.setting<number | null>("tools.account") ?? null;
  const ok = v === null || app.accounts.some((a) => a.id === v);
  return [ok ? v : null, (id) => app.setSetting("tools.account", id)];
}

function AccountPicker({ value, onChange }: { value: number | null; onChange: (id: number | null) => void }) {
  const app = useApp();
  const mail = app.accounts.filter((a) => a.kind !== "local");
  if (mail.length < 2) return null;
  return (
    <div className="account-picker" role="tablist" aria-label="Email account">
      <button role="tab" aria-selected={value === null} className={"acc-chip" + (value === null ? " on" : "")} onClick={() => onChange(null)}>All accounts</button>
      {mail.map((a) => (
        <button key={a.id} role="tab" aria-selected={value === a.id} className={"acc-chip" + (value === a.id ? " on" : "")} onClick={() => onChange(a.id)} title={a.email || a.name}>
          <i style={{ background: accountColor(a.sortOrder, a.id) }} />{a.email || a.name}
        </button>
      ))}
    </div>
  );
}

export function SubscriptionsTab() {
  const app = useApp();
  const actions = useMailActions();
  const unsubscribe = useUnsubscribe();
  const [list, setList] = useState<Subscription[] | null>(null);
  const [q, setQ] = useState("");
  const [sort, setSort] = useState<"count" | "last" | "name">("count");
  const [account, setAccount] = useToolAccount();
  useEffect(() => { setList(null); api.subscriptions(account).then(setList).catch(() => setList([])); }, [app.dataVersion, account]);
  const shown = useMemo(() => {
    const t = q.trim().toLowerCase();
    const l = (list || []).filter((s) => !t || `${s.name} ${s.sender}`.toLowerCase().includes(t));
    return [...l].sort((a, b) => sort === "count" ? b.count - a.count : sort === "last" ? b.last - a.last : a.name.localeCompare(b.name));
  }, [list, q, sort]);
  const clean = async (s: Subscription) => {
    const hs = await api.messagesFrom(s.sender, account);
    app.openDialog("confirm", {
      title: `Delete ${hs.length} emails?`, okLabel: "Move to Trash",
      text: `Move all ${hs.length} emails from ${s.name || s.sender} to the Trash? You can still get them back from the Trash.`,
      onOk: () => actions.del(hs),
    });
  };
  return (
    <div className="tool-page">
      <div className="tool-head"><ToolBack icon={<MailMinus size={20} />} /><h2>Subscriptions</h2><span className="muted">Newsletters and mailing lists that send you email, and a way out of each.</span></div>
      <AccountPicker value={account} onChange={setAccount} />
      <div className="tool-bar">
        <div className="tool-search"><Search size={14} /><input placeholder="Find a sender" value={q} onChange={(e) => setQ(e.target.value)} /></div>
        <select value={sort} onChange={(e) => setSort(e.target.value as any)} aria-label="Sort">
          <option value="count">Most emails</option><option value="last">Most recent</option><option value="name">Name</option>
        </select>
      </div>
      {list === null ? <div className="muted pad">Loading...</div> : !shown.length ? (
        <div className="empty-state"><MailMinus size={34} /><div>{q ? "No sender matches." : "No subscriptions found yet."}</div><div className="muted small">Emails that carry an unsubscribe link show up here.</div></div>
      ) : (
        <div className="tool-list" role="list">
          {shown.map((s) => (
            <div key={s.sender} className={"tool-row" + (s.unsubscribed ? " done" : "")} role="listitem">
              <div className="grow ellipsis">
                <div className="ellipsis"><b>{s.name || s.sender}</b> <span className="muted small">{s.sender}</span></div>
                <div className="muted small">{s.count} email{s.count === 1 ? "" : "s"}{s.unread ? `, ${s.unread} unread` : ""} · last {fmtDate(s.last, "short")}
                  {s.unsubscribed ? <> · <span className="ok-text">unsubscribed {fmtDate(s.unsubscribed, "short")}</span></> : null}</div>
              </div>
              <button className="btn small" onClick={async () => { const hs = await api.messagesFrom(s.sender); app.openTab({ kind: "search", title: s.name || s.sender, params: { text: s.sender } }); void hs; }}>Show</button>
              <button className="btn small" onClick={() => clean(s)}>Delete all</button>
              <button className={"btn small" + (s.unsubscribed ? "" : " primary")} title={s.oneClick ? "Tamurt unsubscribes for you in one step" : "Opens their unsubscribe page or sends their unsubscribe email"}
                onClick={() => unsubscribe(s.latestId, s.name || s.sender)}><BellOff size={13} /> {s.unsubscribed ? "Again" : "Unsubscribe"}</button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ files

const isImage = (m: string) => m.startsWith("image/");

export function FilesTab() {
  const app = useApp();
  const actions = useMailActions();
  const [q, setQ] = useState("");
  const [kind, setKind] = useState<"all" | "images" | "docs" | "other">("all");
  const [list, setList] = useState<FileRow[] | null>(null);
  const [account, setAccount] = useToolAccount();
  // files of emails that haven't been downloaded: older ones wait until they are asked for
  const [away, setAway] = useState<[number, number, number][]>([]);
  const [getting, setGetting] = useState<{ done: number; of: number } | null>(null);
  const stop = useRef(false);
  useEffect(() => { api.filesNotHere().then((r) => setAway(r || [])).catch(() => {}); return () => { stop.current = true; }; }, []);
  const missing = away.filter((x) => account === null || x[1] === account);
  const getAll = async () => {
    stop.current = false;
    const todo = [...missing], n = todo.length;
    try {
      for (let i = 0; i < n && !stop.current; i += 10) {
        setGetting({ done: i, of: n });
        const now = todo.slice(i, i + 10).map((x) => x[0]);
        await api.downloadEmails(now);
        setAway((a) => a.filter((x) => !now.includes(x[0])));
        api.attachmentsList(q, 2000).then(setList).catch(() => {});
      }
    } catch (e) { app.toast(errText(e), "error"); }
    setGetting(null);
  };
  useEffect(() => {
    const t = setTimeout(() => api.attachmentsList(q, 2000).then(setList).catch(() => setList([])), 150);
    return () => clearTimeout(t);
  }, [q, app.dataVersion]);
  const phone = usePhone();
  const save = async (f: FileRow) => { try { const p = await api.saveAttachment(f.id, false); if (p) app.toast(`Saved to ${p}`, "ok"); } catch (e) { app.toast(errText(e), "error"); } };
  const toMail = (f: FileRow) => actions.openInTab({ id: f.messageId, subject: f.subject } as MsgHeader);
  const docRe = /(pdf|word|document|sheet|excel|presentation|powerpoint|text|rtf|opendocument)/;
  const shown = (list || []).filter((f) => account === null || f.accountId === account).filter((f) => kind === "all" || (kind === "images" ? isImage(f.mime) : kind === "docs" ? docRe.test(f.mime) || /\.(pdf|docx?|xlsx?|pptx?|txt|odt|ods|csv)$/i.test(f.filename) : !isImage(f.mime) && !docRe.test(f.mime)));
  return (
    <div className="tool-page">
      <div className="tool-head"><ToolBack icon={<Paperclip size={20} />} /><h2>Files</h2><span className="muted">The attachments in your email, newest first.</span></div>
      <AccountPicker value={account} onChange={setAccount} />
      <div className="tool-bar">
        <div className="tool-search"><Search size={14} /><input placeholder="File name, sender or subject" value={q} onChange={(e) => setQ(e.target.value)} /></div>
        <div className="seg" role="tablist">
          {(["all", "images", "docs", "other"] as const).map((k) => <button key={k} role="tab" aria-selected={kind === k} className={kind === k ? "on" : ""} onClick={() => setKind(k)}>{k === "all" ? "All" : k === "images" ? "Images" : k === "docs" ? "Documents" : "Other"}</button>)}
        </div>
      </div>
      {(missing.length > 0 || getting) && (
        <div className="files-away" role="status">
          <Paperclip size={15} />
          <span className="grow">{getting ? `Downloading emails with files: ${getting.done} of ${getting.of}` : `${missing.length.toLocaleString()} older email${missing.length === 1 ? " has files that aren't" : "s have files that aren't"} here yet (${fmtSize(missing.reduce((s, x) => s + x[2], 0))}).`}</span>
          <button className="btn small" onClick={() => (getting ? (stop.current = true) : getAll())}>{getting ? "Stop" : "Download"}</button>
        </div>
      )}
      {list === null ? <div className="muted pad">Loading...</div> : !shown.length ? (
        <div className="empty-state"><Paperclip size={34} /><div>No files found.</div></div>
      ) : (
        <div className="tool-list" role="list">
          {shown.map((f, i) => (
            <div key={f.id} className="tool-row file-row" role="listitem" tabIndex={0} onClick={(e) => { if (!(e.target as HTMLElement).closest("button")) openFiles(shown, i, e.currentTarget); }} onKeyDown={(e) => { if ((e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) { e.preventDefault(); openFiles(shown, i, e.currentTarget); } }}>
              <FileGlyph file={f} size={18} />
              <div className="grow ellipsis">
                <div className="ellipsis"><b>{f.filename}</b> <span className="muted small">{fmtSize(f.size)}</span></div>
                <div className="muted small ellipsis">{f.from} · {f.subject || "(no subject)"} · {fmtDate(f.date, "short")}</div>
              </div>
              {phone ? <button className="m3-icon" title="More" onClick={(e) => menuAt(e.currentTarget, [{ label: "Open", onClick: () => openFiles(shown, i) }, { label: "Save to Downloads", onClick: () => save(f) }, { label: "Show the email", onClick: () => toMail(f) }])}><MoreVertical size={20} /></button> : <>
              <button className="btn small" onClick={(e) => openFiles(shown, i, e.currentTarget.closest(".file-row"))}>Open</button>
              <button className="btn small" onClick={() => save(f)}>Save</button>
              <button className="btn small" onClick={() => toMail(f)}>Email</button></>}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

// ------------------------------------------------------------------ command palette (Ctrl+K)

interface Cmd { id: string; label: string; hint?: string; group: string; run: () => void; icon?: React.ReactNode }

export function CommandPalette({ commands, onClose }: { commands: Cmd[]; onClose: () => void }) {
  const app = useApp();
  const [q, setQ] = useState("");
  const [sel, setSel] = useState(0);
  const [msgs, setMsgs] = useState<MsgHeader[]>([]);
  const listRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const t = q.trim();
    if (t.length < 2) { setMsgs([]); return; }
    const h = setTimeout(() => api.search({ text: t, fields: ["subject", "from"], limit: 8 }).then(setMsgs).catch(() => setMsgs([])), 120);
    return () => clearTimeout(h);
  }, [q]);
  const items: Cmd[] = useMemo(() => {
    const words = q.toLowerCase().split(/\s+/).filter(Boolean);
    const match = (c: Cmd) => words.every((w) => `${c.label} ${c.group} ${c.hint || ""}`.toLowerCase().includes(w));
    const folders = app.folders.map((f) => ({
      id: `f${f.id}`, group: "Go to folder", label: f.name, hint: app.accountOf(f.accountId)?.name,
      run: () => { app.selectTab("mail"); window.dispatchEvent(new CustomEvent("tamurt-open-folder", { detail: f.id })); },
    }));
    const found = msgs.map((m) => ({ id: `m${m.id}`, group: "Emails", label: m.subject || "(no subject)", hint: m.fromName || m.fromAddr, run: () => app.openTab({ kind: "message", title: m.subject || "(no subject)", params: { id: m.id } }) }));
    const search = q.trim() ? [{ id: "search", group: "Search", label: `Search all email for "${q.trim()}"`, run: () => app.openTab({ kind: "search", title: `Search: ${q.trim()}`, params: { text: q.trim() } }) }] : [];
    return [...commands.filter(match), ...folders.filter(match).slice(0, words.length ? 8 : 0), ...found, ...search];
  }, [q, commands, msgs, app]);
  useEffect(() => setSel(0), [q]);
  useEffect(() => { listRef.current?.querySelector(".cp-item.on")?.scrollIntoView({ block: "nearest" }); }, [sel]);
  const run = (c?: Cmd) => { if (!c) return; onClose(); setTimeout(c.run, 0); };
  let lastGroup = "";
  return (
    <div className="modal-backdrop cp-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="command-palette" role="dialog" aria-label="Command palette">
        <div className="cp-input"><Command size={16} />
          <input autoFocus placeholder="Type a command, a folder or an email..." value={q} onChange={(e) => setQ(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") { e.stopPropagation(); onClose(); }
              else if (e.key === "ArrowDown") { e.preventDefault(); setSel((s) => Math.min(items.length - 1, s + 1)); }
              else if (e.key === "ArrowUp") { e.preventDefault(); setSel((s) => Math.max(0, s - 1)); }
              else if (e.key === "Enter") { e.preventDefault(); run(items[sel]); }
            }} />
          <kbd>Esc</kbd>
        </div>
        <div className="cp-list" ref={listRef} role="listbox">
          {!items.length && <div className="cp-empty muted">Nothing matches.</div>}
          {items.map((c, i) => {
            const head = c.group !== lastGroup ? <div className="cp-group" key={`g${c.group}`}>{c.group}</div> : null;
            lastGroup = c.group;
            return (
              <React.Fragment key={c.id}>
                {head}
                <div className={"cp-item" + (i === sel ? " on" : "")} role="option" aria-selected={i === sel} onMouseMove={() => setSel(i)} onClick={() => run(c)}>
                  {c.icon}<span className="ellipsis">{c.label}</span>{c.hint && <span className="cp-hint ellipsis">{c.hint}</span>}
                </div>
              </React.Fragment>
            );
          })}
        </div>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ app lock

/** A privacy screen in front of Tamurt: a PIN, asked at start and after a time away. */
export function AppLock() {
  const app = useApp();
  const enabled = app.setting<boolean>("lock.enabled");
  const minutes = app.setting<number>("lock.minutes");
  // a window of its own opens from an unlocked Tamurt, and locks and unlocks with it
  const [locked, setLockedHere] = useState<boolean>(() => !!enabled && !app.own);
  const setLocked = (v: boolean) => { setLockedHere(v); tell("lock", v); };
  const [pin, setPin] = useState("");
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const last = useRef(Date.now());
  useEffect(() => {
    const lockNow = () => { if (app.setting<boolean>("lock.enabled")) setLocked(true); };
    window.addEventListener("tamurt-lock", lockNow);
    const offs = [
      listen<{ value: boolean }>("tamurt-lock", (e) => { setLockedHere(e.payload.value); if (!e.payload.value) last.current = Date.now(); }),
      listen("tamurt-seen", () => { last.current = Date.now(); }),
    ];
    return () => { window.removeEventListener("tamurt-lock", lockNow); offs.forEach((o) => o.then((f) => f())); };
  }, [app]);
  useEffect(() => {
    if (!enabled || !minutes) return;
    // using one window keeps the others open
    const seen = () => { if (app.own && Date.now() - last.current > 10_000) tell("seen"); last.current = Date.now(); };
    const evs = ["mousemove", "keydown", "mousedown", "wheel"];
    evs.forEach((e) => window.addEventListener(e, seen, { passive: true }));
    const t = setInterval(() => { if (!app.own && Date.now() - last.current > minutes * 60_000) setLocked(true); }, 15_000);
    return () => { evs.forEach((e) => window.removeEventListener(e, seen)); clearInterval(t); };
  }, [enabled, minutes]);
  // Windows Hello: offered when it's turned on and set up on this computer
  const helloOn = !!app.setting<boolean>("lock.hello");
  const [hello, setHello] = useState(false);
  const asked = useRef(false);
  useEffect(() => { if (helloOn) api.helloAvailable().then(setHello).catch(() => setHello(false)); }, [helloOn]);
  const unlock = () => { setLocked(false); setPin(""); setErr(""); last.current = Date.now(); asked.current = false; };
  const tryHello = async () => {
    setBusy(true);
    try { if (await api.helloVerify()) unlock(); }
    catch (e) { setErr(errText(e)); }
    finally { setBusy(false); }
  };
  // ask once by itself when the lock shows, but only while Tamurt is in front
  // (not when it starts hidden in the tray at sign-in)
  useEffect(() => {
    if (!enabled || !locked || !hello || asked.current) return;
    const go = () => {
      if (asked.current || document.visibilityState !== "visible" || !document.hasFocus()) return;
      asked.current = true;
      tryHello();
    };
    go();
    window.addEventListener("focus", go);
    document.addEventListener("visibilitychange", go);
    return () => { window.removeEventListener("focus", go); document.removeEventListener("visibilitychange", go); };
  }, [enabled, locked, hello]);
  if (!enabled || !locked) return null;
  const tryPin = async () => {
    if (!pin) return;
    setBusy(true);
    try {
      if (await api.checkAppPin(pin)) unlock();
      else { setErr("That PIN is not right."); setPin(""); }
    } catch (e) { setErr(errText(e)); } finally { setBusy(false); }
  };
  return (
    <div className="app-lock" role="dialog" aria-label="Tamurt is locked">
      <div className="app-lock-box">
        <Lock size={34} />
        <h2>Tamurt is locked</h2>
        <p className="muted">{hello ? (isAndroid ? "Use your fingerprint, face or PIN to open your email." : "Use Windows Hello or your PIN to open your email.") : "Enter your PIN to open your email."}</p>
        {hello && <button className="btn primary" disabled={busy} onClick={tryHello}>{isAndroid ? <Fingerprint size={15} /> : <ScanFace size={15} />} {isAndroid ? "Use fingerprint or face" : "Use Windows Hello"}</button>}
        <input type="password" inputMode="numeric" autoComplete="off" autoFocus value={pin} maxLength={12} aria-label="PIN"
          onChange={(e) => setPin(e.target.value.replace(/\D/g, ""))} onKeyDown={(e) => { if (e.key === "Enter") tryPin(); }} />
        <button className={hello ? "btn" : "btn primary"} disabled={busy || pin.length < 4} onClick={tryPin}>{busy ? "Checking..." : "Unlock"}</button>
        {err && <div className="error-text" role="alert">{err}</div>}
      </div>
    </div>
  );
}

export function LockSettings() {
  const app = useApp();
  const enabled = app.setting<boolean>("lock.enabled");
  const [pin, setPin] = useState("");
  const [pin2, setPin2] = useState("");
  const [cur, setCur] = useState("");
  const save = async (newPin: string) => {
    try {
      await api.setAppPin(newPin, cur);
      app.setSetting("lock.enabled", !!newPin);
      setPin(""); setPin2(""); setCur("");
      app.toast(newPin ? "App lock is on." : "App lock is off.", "ok");
    } catch (e) { app.toast(errText(e), "error"); }
  };
  const digits = (s: string) => s.replace(/\D/g, "").slice(0, 12);
  return (
    <div className="settings-group">
      <h3><ShieldCheck size={16} /> App lock</h3>
      <p className="muted small">A PIN screen in front of Tamurt, asked when it starts and after a time away. It keeps people who use your {isAndroid ? "phone" : "computer"} out of your email; it does not encrypt the email stored on your disk (Windows BitLocker does that).</p>
      {enabled && <Field label="Current PIN"><input type="password" inputMode="numeric" value={cur} onChange={(e) => setCur(digits(e.target.value))} /></Field>}
      <Field label={enabled ? "New PIN" : "PIN (4 to 12 digits)"}><input type="password" inputMode="numeric" value={pin} onChange={(e) => setPin(digits(e.target.value))} /></Field>
      <Field label="PIN again" hint={pin2 && pin !== pin2 ? "The two PINs are not the same." : undefined}><input type="password" inputMode="numeric" value={pin2} onChange={(e) => setPin2(digits(e.target.value))} /></Field>
      <div className="row gap">
        <button className="btn primary" disabled={pin.length < 4 || pin !== pin2 || (enabled && cur.length < 4)} onClick={() => save(pin)}>{enabled ? "Change PIN" : "Turn on app lock"}</button>
        {enabled && <button className="btn" disabled={cur.length < 4} onClick={() => save("")}>Turn off</button>}
        {enabled && <button className="btn" onClick={() => window.dispatchEvent(new Event("tamurt-lock"))}><Lock size={13} /> Lock now</button>}
      </div>
      {enabled && <HelloToggle />}
      {enabled && (
        <Field label="Lock after being away">
          <select value={app.setting<number>("lock.minutes")} onChange={(e) => app.setSetting("lock.minutes", Number(e.target.value))}>
            {[[0, "Only when Tamurt starts"], [1, "1 minute"], [5, "5 minutes"], [10, "10 minutes"], [30, "30 minutes"], [60, "1 hour"]].map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </select>
        </Field>
      )}
    </div>
  );
}

/** Windows Hello for the app lock; shown only where Windows Hello is set up. */
function HelloToggle() {
  const app = useApp();
  const [can, setCan] = useState<boolean | null>(null);
  useEffect(() => { api.helloAvailable().then(setCan).catch(() => setCan(false)); }, []);
  if (!can) return null;
  const on = !!app.setting<boolean>("lock.hello");
  const flip = async () => {
    if (on) { app.setSetting("lock.hello", false); return; }
    try {
      // confirm once, so it's only turned on by someone who can pass it
      if (await api.helloVerify()) { app.setSetting("lock.hello", true); app.toast(isAndroid ? "Your fingerprint or face unlocks Tamurt now." : "Windows Hello unlocks Tamurt now.", "ok"); }
    } catch (e) { app.toast(errText(e), "error"); }
  };
  return <Toggle checked={on} onChange={flip} label={isAndroid ? "Unlock with your fingerprint, face or screen lock; your Tamurt PIN still works" : "Unlock with Windows Hello (face, fingerprint or Windows PIN); your Tamurt PIN still works"} />;
}

// ------------------------------------------------------------------ what the scheduler reports

export function TimedEvents() {
  const app = useApp();
  useEffect(() => {
    if (!app.boot || app.boot.screenshot) return;
    const offs: Promise<UnlistenFn>[] = [
      listen<{ id: number; subject: string; error: string }>("mail-sent", (e) => {
        app.invalidate();
        if (e.payload.error) app.toast(`"${e.payload.subject || "(no subject)"}" could not be sent: ${e.payload.error}. Tamurt tries again in 5 minutes (it stays in the Outbox).`, "error");
        else app.setStatus(`Sent "${e.payload.subject || "(no subject)"}"`);
      }),
      listen<{ id: number; subject: string; from: string }[]>("snooze-back", (e) => {
        app.invalidate();
        const n = e.payload.length;
        app.setStatus(n === 1 ? `Back from snooze: ${e.payload[0].subject}` : `${n} snoozed emails are back`);
      }),
      // the system hides Tamurt's notifications: this is the only place left to say so
      listen<string>("notifications-blocked", (e) => app.toast(`${e.payload}. ${isAndroid ? "Your phone" : "Windows"} hides Tamurt's notifications.`, "error", { label: "Turn them on", run: () => { api.openNotificationSettings().catch((x) => app.toast(errText(x), "error")); } }, 60_000)),
    ];
    return () => offs.forEach((p) => p.then((f) => f()));
  }, [app.boot]); // eslint-disable-line react-hooks/exhaustive-deps
  return null;
}

export const ICONS = { Undo2 };
