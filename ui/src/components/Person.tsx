import { LinkedNotes } from "./Notes";
import { useEffect, useState } from "react";
import { motion } from "motion/react";
import { ArrowDownLeft, ArrowUpRight, Ban, Mail, Paperclip, Search } from "lucide-react";
import { api, errText, Person } from "../api";
import { useApp } from "../store";
import { useMailActions } from "../mailActions";
import { avatarColor, fmtDate, fmtSize, initials, usePhone } from "../util";
import { SOFT } from "../motion";
import { PhoneTopBar } from "./Phone";
import { FileGlyph, openFiles } from "./Viewer";
import { useBlock } from "./Everyday";

/** Everything between you and one person: when you write, every email, every file. */
export function PersonPanel({ address, full }: { address: string; full?: boolean }) {
  const app = useApp();
  const actions = useMailActions();
  const blocker = useBlock();
  const [p, setP] = useState<Person | null>(null);
  const [error, setError] = useState("");
  const [view, setView] = useState<"mails" | "files">("mails");
  const [limit, setLimit] = useState(20);
  useEffect(() => {
    let alive = true;
    setError("");
    api.personCard(address).then((x) => alive && setP(x)).catch((e) => alive && setError(errText(e)));
    return () => { alive = false; };
  }, [address, app.dataVersion]);
  useEffect(() => { setLimit(20); setView("mails"); }, [address]);
  if (error) return <p className="muted small">{error}</p>;
  if (!p || p.address !== address.trim().toLowerCase()) return <div className="person-panel loading" />;
  const total = p.received + p.sent;
  const most = Math.max(1, ...p.months);
  const now = new Date();
  const blocked = blocker.isBlocked(p.address);
  return (
    <div className="person-panel">
      {full && (
        <div className="person-head">
          <div className="avatar big" style={{ background: avatarColor(p.name || p.address) }}>{initials(p.name || p.address)}</div>
          <div className="grow"><h2>{p.name || p.address}</h2><p className="muted">{p.address}{blocked && " · blocked"}</p></div>
          <div className="person-actions">
            <button className="btn primary" onClick={() => actions.newMessage(undefined, [p.name ? `${p.name} <${p.address}>` : p.address])}><Mail size={15} /> Write</button>
            <button className="btn" onClick={() => app.openTab({ kind: "search", title: `Search: ${p.address}`, params: { text: `from:${p.address} OR to:${p.address}` } })}><Search size={15} /> Search</button>
            {blocked ? <button className="btn" onClick={() => blocker.rulesFor(p.address).forEach((a) => blocker.unblock(a))}>Unblock</button>
              : <button className="btn" onClick={() => blocker.block(p.address)}><Ban size={15} /> Block</button>}
          </div>
        </div>
      )}
      {full && <LinkedNotes kind="contact" id={p.address} title={p.name || p.address} />}
      {total === 0 ? <p className="muted small">No emails with this address yet.</p> : <>
        <div className="person-facts">
          <span><ArrowDownLeft size={14} /> <b>{p.received.toLocaleString()}</b> received</span>
          <span><ArrowUpRight size={14} /> <b>{p.sent.toLocaleString()}</b> sent</span>
          <span className="muted">since {new Date(p.first).toLocaleDateString(undefined, { month: "long", year: "numeric" })}</span>
        </div>
        <div className="timeline person-months" aria-hidden>
          {p.months.map((n, i) => {
            const d = new Date(now.getFullYear(), now.getMonth() - 11 + i, 1);
            return <div key={i} className="tl-col" title={`${n} emails`}><motion.div className="tl-bar" initial={{ height: 0 }} animate={{ height: `${(n / most) * 100}%` }} transition={{ ...SOFT, delay: i * 0.02 }} /><span>{d.toLocaleDateString(undefined, { month: "short" })}</span></div>;
          })}
        </div>
        <div className="seg person-tabs">
          <button className={view === "mails" ? "on" : ""} onClick={() => setView("mails")}><Mail size={13} /> Emails</button>
          <button className={view === "files" ? "on" : ""} onClick={() => setView("files")}><Paperclip size={13} /> Files {p.files.length > 0 && `(${p.files.length})`}</button>
        </div>
        {view === "mails" && <div className="person-list">
          {p.mails.slice(0, limit).map((m) => (
            <button key={m.id} className={"person-row" + (m.read ? "" : " unread")} onClick={() => actions.openInTab(m)}>
              {m.fromAddr.toLowerCase() === p.address ? <ArrowDownLeft size={14} className="muted" /> : <ArrowUpRight size={14} className="muted" />}
              <span className="grow ellipsis">{m.subject || "(no subject)"}</span>{m.hasAttachments && <Paperclip size={12} />}<span className="muted small">{fmtDate(m.date, "short")}</span>
            </button>
          ))}
          {p.mails.length > limit && <button className="link-btn" onClick={() => setLimit(limit + 50)}>Show more</button>}
          {total > p.mails.length && limit >= p.mails.length && <button className="link-btn" onClick={() => app.openTab({ kind: "search", title: `Search: ${p.address}`, params: { text: `from:${p.address} OR to:${p.address}` } })}>Search the other {(total - p.mails.length).toLocaleString()}</button>}
        </div>}
        {view === "files" && <div className="person-list">
          {!p.files.length && <p className="muted small">No files yet. Files of older emails show up here once you open the email.</p>}
          {p.files.map((f, i) => (
            <button key={f.id} className="person-row" title={`${f.filename}, from “${f.subject}”`} onClick={(e) => openFiles(p.files, i, e.currentTarget)}>
              <FileGlyph file={f} /><span className="grow ellipsis">{f.filename}</span><span className="muted small">{fmtSize(f.size)}</span><span className="muted small">{f.mine ? "you, " : ""}{fmtDate(f.date, "short")}</span>
            </button>
          ))}
        </div>}
      </>}
    </div>
  );
}

export function PersonTab({ params, tabId }: { params?: any; tabId: string }) {
  const app = useApp();
  const phone = usePhone();
  return (
    <div className="tool-page">
      {phone && <PhoneTopBar title="" onBack={() => app.closeTab(tabId)} />}
      <PersonPanel address={params?.address || ""} full />
    </div>
  );
}
