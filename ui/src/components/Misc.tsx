import React, { useEffect, useMemo, useState } from "react";
import { Search, Paperclip, Star, Users, Folder as FolderIcon, Tag as TagIcon, CalendarDays, X, Copy } from "lucide-react";
import { api, Folder, MsgHeader, Rec } from "../api";
import { useApp } from "../store";
import { fmtDate, fmtSize, DAY, expandEvents, EventData } from "../util";
import { MessageView } from "./mail/MessageView";
import { Dialog, Field } from "./Dialog";
import { SHORTCUTS, TagEditDialogBody } from "./Settings";
import { useMailActions } from "../mailActions";

export function SearchTab({ params, tabId }: { params?: any; tabId: string }) {
  const app = useApp();
  const actions = useMailActions();
  const [text, setText] = useState<string>(params?.text || "");
  const [results, setResults] = useState<MsgHeader[]>([]);
  const [people, setPeople] = useState<Rec[]>([]);
  const [events, setEvents] = useState<Rec<EventData>[]>([]);
  const [facet, setFacet] = useState<{ from?: string; folder?: number; tag?: string; attach?: boolean; starred?: boolean; range?: number }>({});
  const [sel, setSel] = useState<number | null>(null);
  const [fields, setFields] = useState<string[]>(["subject", "from", "to", "body"]);

  useEffect(() => { setText(params?.text || ""); }, [params?.text]);
  useEffect(() => {
    let alive = true;
    if (!text.trim()) { setResults([]); return; }
    // Gmail keeps one message in several folders (Inbox, Sent, All Mail): show it once
    const rank: Record<string, number> = { inbox: 0, sent: 1, drafts: 2, templates: 3, "": 4, junk: 5, trash: 6, archive: 7 };
    const roleOf = (fid: number) => app.folders.find((f) => f.id === fid)?.role || "";
    api.search({ text, fields }).then((r) => {
      if (!alive) return;
      const best = new Map<string, MsgHeader>();
      for (const m of r) {
        const k = m.messageId ? `${m.accountId} ${m.messageId}` : `id ${m.id}`;
        const have = best.get(k);
        if (!have || (rank[roleOf(m.folderId)] ?? 4) < (rank[roleOf(have.folderId)] ?? 4)) best.set(k, m);
      }
      setResults(r.filter((m) => best.get(m.messageId ? `${m.accountId} ${m.messageId}` : `id ${m.id}`) === m));
    });
    api.records("contact").then((c) => alive && setPeople(c.filter((x) => `${x.data.displayName} ${x.data.email}`.toLowerCase().includes(text.toLowerCase())).slice(0, 6)));
    api.records<EventData>("event").then((e) => alive && setEvents(e.filter((x) => `${x.data.title} ${x.data.location}`.toLowerCase().includes(text.toLowerCase())).slice(0, 6)));
    app.updateTab(tabId, { title: `Search: ${text}` });
    return () => { alive = false; };
  }, [text, fields, app.dataVersion]);

  const filtered = results.filter((m) =>
    (!facet.from || m.fromAddr === facet.from) && (!facet.folder || m.folderId === facet.folder) && (!facet.tag || m.tags.includes(facet.tag)) &&
    (!facet.attach || m.hasAttachments) && (!facet.starred || m.starred) && (!facet.range || m.date > Date.now() - facet.range * DAY));

  const top = <T,>(list: T[], key: (t: T) => string | number) => {
    const m = new Map<string | number, number>();
    list.forEach((x) => m.set(key(x), (m.get(key(x)) || 0) + 1));
    return [...m.entries()].sort((a, b) => b[1] - a[1]).slice(0, 8);
  };
  const senders = top(results, (m) => m.fromAddr);
  const folders = top(results, (m) => m.folderId);
  const tags = top(results.flatMap((m) => m.tags.map((t) => ({ t }))), (x) => x.t);
  const nameFor = (addr: string) => results.find((m) => m.fromAddr === addr)?.fromName || addr;

  // simple timeline: counts per month for the last 12 months
  const timeline = useMemo(() => {
    const now = new Date();
    return Array.from({ length: 12 }, (_, i) => {
      const d = new Date(now.getFullYear(), now.getMonth() - 11 + i, 1);
      const e = new Date(d.getFullYear(), d.getMonth() + 1, 1);
      return { label: d.toLocaleDateString(undefined, { month: "short" }), n: filtered.filter((m) => m.date >= d.getTime() && m.date < e.getTime()).length };
    });
  }, [filtered]);
  const maxN = Math.max(1, ...timeline.map((t) => t.n));

  return (
    <div className="search-tab">
      <div className="search-head">
        <div className="big-search"><Search size={16} /><input value={text} onChange={(e) => setText(e.target.value)} placeholder="Search messages, people and events" autoFocus /></div>
        <div className="seg small">
          {[["subject", "Subject"], ["from", "From"], ["to", "To / Cc"], ["body", "Body"]].map(([k, l]) => (
            <button key={k} className={fields.includes(k) ? "on" : ""} onClick={() => setFields(fields.includes(k) ? fields.filter((x) => x !== k) : [...fields, k])}>{l}</button>
          ))}
        </div>
        <span className="muted">{filtered.length} of {results.length} messages</span>
      </div>
      <div className="search-body">
        <aside className="facets">
          <div className="facet">
            <label className="check"><input type="checkbox" checked={!!facet.attach} onChange={(e) => setFacet({ ...facet, attach: e.target.checked })} /> <Paperclip size={13} /> Has attachments</label>
            <label className="check"><input type="checkbox" checked={!!facet.starred} onChange={(e) => setFacet({ ...facet, starred: e.target.checked })} /> <Star size={13} /> Starred</label>
          </div>
          <div className="facet"><div className="facet-title"><CalendarDays size={13} /> Date</div>
            {[[0, "Any time"], [7, "Last week"], [31, "Last month"], [365, "Last year"]].map(([d, l]) => (
              <div key={d} className={"facet-item" + ((facet.range || 0) === d ? " on" : "")} onClick={() => setFacet({ ...facet, range: Number(d) || undefined })}>{l}</div>
            ))}
          </div>
          <div className="facet"><div className="facet-title"><Users size={13} /> People</div>
            {senders.map(([a, n]) => <div key={a} className={"facet-item" + (facet.from === a ? " on" : "")} onClick={() => setFacet({ ...facet, from: facet.from === a ? undefined : String(a) })}><span className="ellipsis">{nameFor(String(a))}</span><span className="muted">{n}</span></div>)}
          </div>
          <div className="facet"><div className="facet-title"><FolderIcon size={13} /> Folders</div>
            {folders.map(([f, n]) => <div key={f} className={"facet-item" + (facet.folder === f ? " on" : "")} onClick={() => setFacet({ ...facet, folder: facet.folder === f ? undefined : Number(f) })}><span className="ellipsis">{app.folderName(Number(f))} <span className="muted small">{app.accountOf(app.folders.find((x) => x.id === f)?.accountId || 0)?.name}</span></span><span className="muted">{n}</span></div>)}
          </div>
          {tags.length > 0 && <div className="facet"><div className="facet-title"><TagIcon size={13} /> Tags</div>
            {tags.map(([t, n]) => { const tg = app.tags.find((x) => x.key === t); return <div key={t} className={"facet-item" + (facet.tag === t ? " on" : "")} onClick={() => setFacet({ ...facet, tag: facet.tag === t ? undefined : String(t) })}><span className="tag-dot" style={{ background: tg?.color }} /> <span className="ellipsis">{tg?.name || t}</span><span className="muted">{n}</span></div>; })}
          </div>}
          {(facet.from || facet.folder || facet.tag || facet.attach || facet.starred || facet.range) && <button className="link-btn" onClick={() => setFacet({})}><X size={12} /> Clear filters</button>}
        </aside>
        <section className="search-results">
          {(people.length > 0 || events.length > 0) && (
            <div className="search-extra">
              {people.map((p) => <span key={p.id} className="addr-pill" onClick={() => actions.newMessage(undefined, [`${p.data.displayName} <${p.data.email}>`])} title="Write a message"><Users size={12} /> {p.data.displayName}</span>)}
              {events.map((e) => <span key={e.id} className="addr-pill" onClick={() => app.openDialog("event", { event: e })}><CalendarDays size={12} /> {e.data.title} · {new Date(e.data.start).toLocaleDateString()}</span>)}
            </div>
          )}
          <div className="timeline">
            {timeline.map((t, i) => <div key={i} className="tl-col" title={`${t.n} messages`}><div className="tl-bar" style={{ height: `${(t.n / maxN) * 100}%` }} /><span>{t.label}</span></div>)}
          </div>
          <div className="result-list">
            {!text.trim() && <div className="empty-note">Type something to search all your mail.</div>}
            {text.trim() && filtered.length === 0 && <div className="empty-note">No messages found.</div>}
            {filtered.map((m) => (
              <div key={m.id} className={"result-row" + (sel === m.id ? " selected" : "") + (m.read ? "" : " unread")} onClick={() => setSel(m.id)} onDoubleClick={() => actions.openInTab(m)}>
                <div className="rr-line1"><b className="ellipsis">{m.fromName || m.fromAddr}</b><span className="muted small">{app.folderName(m.folderId)}</span><span className="rr-date">{fmtDate(m.date)}</span></div>
                <div className="rr-subject ellipsis">{m.hasAttachments && <Paperclip size={12} />} {m.subject}</div>
                <div className="rr-snippet ellipsis muted">{m.snippet}</div>
              </div>
            ))}
          </div>
        </section>
        <section className="search-reader">
          {sel ? <MessageView id={sel} /> : <div className="empty-reader"><Search size={40} className="muted" /><p className="muted">Select a result to read it.</p></div>}
        </section>
      </div>
    </div>
  );
}

export function SourceTab({ params }: { params?: any }) {
  const app = useApp();
  const [raw, setRaw] = useState("Loading...");
  useEffect(() => { api.raw(params.id).then(setRaw).catch((e) => setRaw(String(e))); }, [params?.id]);
  return (
    <div className="source-tab">
      <div className="source-bar"><button className="btn small" onClick={() => { navigator.clipboard.writeText(raw); app.toast("Source copied", "ok"); }}><Copy size={13} /> Copy</button></div>
      <pre className="source">{raw}</pre>
    </div>
  );
}

export function MessageTab({ params, tabId }: { params?: any; tabId: string }) {
  const app = useApp();
  return <div className="message-tab"><MessageView id={params.id} inTab onClose={() => app.closeTab(tabId)} /></div>;
}

export function FolderPropsDialog({ folder, onClose }: { folder: Folder; onClose: () => void }) {
  const app = useApp();
  const f = app.folders.find((x) => x.id === folder.id) || folder;
  const acc = app.accountOf(f.accountId);
  return (
    <Dialog title={`${f.name} Properties`} onClose={onClose} width={420} footer={<button className="btn primary" onClick={onClose}>OK</button>}>
      <table className="simple-table">
        <tbody>
          <tr><th>Name</th><td>{f.name}</td></tr>
          <tr><th>Account</th><td>{acc?.name}</td></tr>
          <tr><th>Type</th><td>{f.role ? f.role[0].toUpperCase() + f.role.slice(1) + " folder" : "Folder"}</td></tr>
          {f.remotePath && <tr><th>Server path</th><td>{f.remotePath}</td></tr>}
          <tr><th>Messages</th><td>{f.total} ({f.unread} unread)</td></tr>
          <tr><th>Size</th><td>{fmtSize(f.size)}</td></tr>
          <tr><th>Favorite</th><td>{f.favorite ? "Yes" : "No"}</td></tr>
        </tbody>
      </table>
    </Dialog>
  );
}

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  return (
    <Dialog title="Keyboard Shortcuts" onClose={onClose} width={640} footer={<button className="btn primary" onClick={onClose}>Close</button>}>
      <div className="shortcut-cols">
        {SHORTCUTS.map(([group, list]) => (
          <div key={group}>
            <h4>{group}</h4>
            <table className="simple-table keys"><tbody>{list.map(([k, d]) => <tr key={k}><td><kbd>{k}</kbd></td><td>{d}</td></tr>)}</tbody></table>
          </div>
        ))}
      </div>
    </Dialog>
  );
}

export function TagEditDialog({ applyTo, onClose }: { applyTo?: MsgHeader[]; onClose: () => void }) {
  const app = useApp();
  return (
    <Dialog title="New Tag" onClose={onClose} width={380}>
      <TagEditDialogBody onDone={async (t) => {
        await api.saveRecord({ id: 0, kind: "tag", parentId: 0, data: { ...t, order: app.tags.length } });
        if (applyTo?.length) await api.setTags(applyTo.map((h) => h.id), t.key, "add");
        await app.refresh();
        app.invalidate();
        onClose();
      }} />
    </Dialog>
  );
}

export function AdvancedSearchDialog({ accountId, onClose }: { accountId?: number; onClose: () => void }) {
  const app = useApp();
  const [text, setText] = useState("");
  return (
    <Dialog title="Search Messages" onClose={onClose} width={460}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={!text.trim()} onClick={() => { app.openTab({ kind: "search", title: `Search: ${text}`, params: { text, accountId } }); onClose(); }}>Search</button></>}>
      <Field label="Find messages containing"><input autoFocus value={text} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && text.trim()) { app.openTab({ kind: "search", title: `Search: ${text}`, params: { text } }); onClose(); } }} /></Field>
      <p className="muted small">Searches subject, people and message text in all accounts. Narrow the results with the filters on the left of the results tab.</p>
    </Dialog>
  );
}

export function upcomingCount(events: Rec<EventData>[]) {
  return expandEvents(events, Date.now(), Date.now() + DAY).length;
}
