import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronDown, ChevronRight, Columns3, Flame, Forward, Layers, Paperclip, Reply, Star, Tag as TagIcon, Users, Mail, Search, X, Pin, ArrowUp, ArrowDown, CircleDot,
} from "lucide-react";
import { Folder, MsgHeader } from "../../api";
import { useApp } from "../../store";
import { fmtDate, fmtSize, initials, avatarColor, nameOf } from "../../util";
import { MenuItem, menuAt, showMenu } from "../Menu";

export interface QuickFilter {
  open: boolean; sticky: boolean; unread: boolean; starred: boolean; contact: boolean; attachment: boolean; tags: string[];
  text: string; fields: { sender: boolean; recipients: boolean; subject: boolean; body: boolean };
}
export const emptyQF: QuickFilter = { open: false, sticky: false, unread: false, starred: false, contact: false, attachment: false, tags: [], text: "", fields: { sender: true, recipients: true, subject: true, body: false } };

export interface Row { m: MsgHeader; depth: number; root: boolean; count: number; unreadInThread: number; collapsed: boolean; hidden?: boolean }

export const COLUMNS: { key: string; label: string; icon?: React.ReactNode; width: number; flex?: boolean; sortKey?: string }[] = [
  { key: "thread", label: "Thread", icon: <Layers size={13} />, width: 28 },
  { key: "star", label: "Starred", icon: <Star size={13} />, width: 26, sortKey: "starred" },
  { key: "attachment", label: "Attachments", icon: <Paperclip size={13} />, width: 26, sortKey: "attachment" },
  { key: "subject", label: "Subject", width: 320, flex: true, sortKey: "subject" },
  { key: "unread", label: "Read status", icon: <CircleDot size={12} />, width: 26, sortKey: "unread" },
  { key: "correspondent", label: "Correspondents", width: 190, sortKey: "correspondent" },
  { key: "from", label: "From", width: 180, sortKey: "from" },
  { key: "recipient", label: "Recipient", width: 180, sortKey: "recipient" },
  { key: "junk", label: "Junk status", icon: <Flame size={13} />, width: 26, sortKey: "junk" },
  { key: "date", label: "Date", width: 150, sortKey: "date" },
  { key: "received", label: "Received", width: 150, sortKey: "received" },
  { key: "size", label: "Size", width: 80, sortKey: "size" },
  { key: "tags", label: "Tags", width: 110, sortKey: "tags" },
  { key: "priority", label: "Priority", width: 70, sortKey: "priority" },
  { key: "account", label: "Account", width: 140, sortKey: "account" },
  { key: "location", label: "Location", width: 120, sortKey: "location" },
];

export function sortValue(m: MsgHeader, key: string, ctx: { sentLike: boolean; folderName: (id: number) => string; accountName: (id: number) => string }): string | number {
  switch (key) {
    case "date": return m.date;
    case "received": return m.received;
    case "subject": return m.subject.replace(/^((re|fwd?)\s*:\s*)+/i, "").toLowerCase();
    case "from": return (m.fromName || m.fromAddr).toLowerCase();
    case "recipient": return m.to.toLowerCase();
    case "correspondent": return ctx.sentLike ? m.to.toLowerCase() : (m.fromName || m.fromAddr).toLowerCase();
    case "size": return m.size;
    case "starred": return m.starred ? 1 : 0;
    case "attachment": return m.hasAttachments ? 1 : 0;
    case "unread": return m.read ? 1 : 0;
    case "junk": return m.junk ? 1 : 0;
    case "tags": return m.tags.join(",");
    case "priority": return -m.priority;
    case "account": return ctx.accountName(m.accountId);
    case "location": return ctx.folderName(m.folderId);
    default: return m.date;
  }
}

export function buildRows(msgs: MsgHeader[], opts: { threaded: boolean; sortKey: string; sortDir: string; collapsed: Set<number>; ctx: Parameters<typeof sortValue>[2]; unreadThreadsOnly?: boolean }): Row[] {
  const dir = opts.sortDir === "asc" ? 1 : -1;
  const cmp = (a: MsgHeader, b: MsgHeader) => {
    const va = sortValue(a, opts.sortKey, opts.ctx), vb = sortValue(b, opts.sortKey, opts.ctx);
    if (va < vb) return -dir;
    if (va > vb) return dir;
    return (a.date - b.date) * dir;
  };
  if (!opts.threaded) return [...msgs].sort(cmp).map((m) => ({ m, depth: 0, root: false, count: 1, unreadInThread: m.read ? 0 : 1, collapsed: false }));
  const groups = new Map<number, MsgHeader[]>();
  for (const m of msgs) {
    if (!groups.has(m.threadId)) groups.set(m.threadId, []);
    groups.get(m.threadId)!.push(m);
  }
  const threads = [...groups.values()].map((list) => {
    list.sort((a, b) => a.date - b.date);
    // representative for sorting: newest message for dates, root otherwise
    const rep = opts.sortKey === "date" || opts.sortKey === "received" ? list.reduce((a, b) => (b.date > a.date ? b : a)) : list[0];
    return { list, rep };
  });
  threads.sort((a, b) => cmp(a.rep, b.rep));
  const rows: Row[] = [];
  for (const { list } of threads) {
    const byMid = new Map(list.map((m) => [m.messageId, m]));
    const depth = new Map<number, number>();
    const children = new Map<number, MsgHeader[]>();
    const roots: MsgHeader[] = [];
    for (const m of list) {
      const parent = m.inReplyTo ? byMid.get(m.inReplyTo) : undefined;
      if (parent && parent.id !== m.id) {
        if (!children.has(parent.id)) children.set(parent.id, []);
        children.get(parent.id)!.push(m);
      } else roots.push(m);
    }
    const ordered: MsgHeader[] = [];
    const walk = (m: MsgHeader, d: number) => {
      depth.set(m.id, d);
      ordered.push(m);
      (children.get(m.id) || []).forEach((c) => walk(c, d + 1));
    };
    roots.forEach((r, i) => walk(r, i === 0 ? 0 : 1));
    const root = ordered[0];
    const unread = list.filter((m) => !m.read).length;
    if (opts.unreadThreadsOnly && !unread) continue;
    const isCollapsed = list.length > 1 && opts.collapsed.has(root.threadId) ? true : false;
    rows.push({ m: root, depth: 0, root: list.length > 1, count: list.length, unreadInThread: unread, collapsed: isCollapsed });
    if (!isCollapsed) for (const m of ordered.slice(1)) rows.push({ m, depth: depth.get(m.id) || 1, root: false, count: 1, unreadInThread: m.read ? 0 : 1, collapsed: false });
  }
  return rows;
}

export function QuickFilterBar({ qf, setQf, count }: { qf: QuickFilter; setQf: (q: QuickFilter) => void; count: number }) {
  const app = useApp();
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => { if (qf.open) ref.current?.focus(); }, [qf.open]);
  const t = (k: keyof QuickFilter) => setQf({ ...qf, [k]: !qf[k] });
  const active = qf.unread || qf.starred || qf.contact || qf.attachment || qf.tags.length || qf.text;
  return (
    <div className="quick-filter">
      <button className={"qf-btn" + (qf.sticky ? " on" : "")} title="Keep filters applied when switching folders" onClick={() => t("sticky")}><Pin size={14} /></button>
      <button className={"qf-btn" + (qf.unread ? " on" : "")} onClick={() => t("unread")}><Mail size={14} /> Unread</button>
      <button className={"qf-btn" + (qf.starred ? " on" : "")} onClick={() => t("starred")}><Star size={14} /> Starred</button>
      <button className={"qf-btn" + (qf.contact ? " on" : "")} onClick={() => t("contact")} title="Only messages from people in your address books"><Users size={14} /> Contact</button>
      <button className={"qf-btn" + (qf.tags.length ? " on" : "")} onClick={(e) => menuAt(e.currentTarget, [
        { label: "Any tag", checked: qf.tags.length === app.tags.length && app.tags.length > 0, onClick: () => setQf({ ...qf, tags: qf.tags.length ? [] : app.tags.map((x) => x.key) }) },
        { separator: true },
        ...app.tags.map((tg) => ({ label: tg.name, color: tg.color, checked: qf.tags.includes(tg.key), onClick: () => setQf({ ...qf, tags: qf.tags.includes(tg.key) ? qf.tags.filter((x) => x !== tg.key) : [...qf.tags, tg.key] }) })),
      ])}><TagIcon size={14} /> Tags{qf.tags.length ? ` (${qf.tags.length})` : ""}</button>
      <button className={"qf-btn" + (qf.attachment ? " on" : "")} onClick={() => t("attachment")}><Paperclip size={14} /> Attachment</button>
      <div className="qf-search">
        <Search size={14} />
        <input ref={ref} placeholder="Filter these messages <Ctrl+Shift+K>" value={qf.text} onChange={(e) => setQf({ ...qf, text: e.target.value })}
          onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); if (qf.text) setQf({ ...qf, text: "" }); else setQf({ ...emptyQF, open: false, sticky: qf.sticky }); } }} />
        {qf.text && <button className="icon-btn tiny" onClick={() => setQf({ ...qf, text: "" })}><X size={12} /></button>}
      </div>
      {qf.text && (
        <div className="qf-fields">
          {(["sender", "recipients", "subject", "body"] as const).map((f) => (
            <button key={f} className={"qf-chip" + (qf.fields[f] ? " on" : "")} onClick={() => setQf({ ...qf, fields: { ...qf.fields, [f]: !qf.fields[f] } })}>{f[0].toUpperCase() + f.slice(1)}</button>
          ))}
        </div>
      )}
      {active ? <span className="qf-count">{count} message{count === 1 ? "" : "s"}</span> : null}
    </div>
  );
}

export function MessageList(props: {
  rows: Row[]; selected: Set<number>; focusId: number | null; folder: Folder | null; sentLike: boolean; mode: string;
  onRowClick: (row: Row, e: React.MouseEvent) => void; onRowDouble: (row: Row) => void; onContext: (row: Row, e: React.MouseEvent) => void;
  onToggleThread: (row: Row) => void; onStar: (m: MsgHeader) => void; onRead: (m: MsgHeader) => void; onJunk: (m: MsgHeader) => void;
  dragHeaders: () => MsgHeader[]; emptyText: string;
}) {
  const app = useApp();
  const columns = app.setting<string[]>("view.columns");
  const widths = app.setting<Record<string, number>>("view.colWidths");
  const sortKey = app.setting<string>("view.sortKey");
  const sortDir = app.setting<string>("view.sortDir");
  const threaded = app.setting<boolean>("view.threaded");
  const cols = COLUMNS.filter((c) => columns.includes(c.key)).sort((a, b) => columns.indexOf(a.key) - columns.indexOf(b.key));
  const bodyRef = useRef<HTMLDivElement>(null);
  const tagMap = useMemo(() => new Map(app.tags.map((t) => [t.key, t])), [app.tags]);

  useEffect(() => {
    if (props.focusId == null) return;
    const el = bodyRef.current?.querySelector(`[data-id="${props.focusId}"]`) as HTMLElement | null;
    el?.scrollIntoView({ block: "nearest" });
  }, [props.focusId]);

  const sortBy = (k?: string) => {
    if (!k) return;
    if (k === sortKey) app.setSetting("view.sortDir", sortDir === "asc" ? "desc" : "asc");
    else { app.setSetting("view.sortKey", k); app.setSetting("view.sortDir", k === "date" || k === "received" || k === "size" ? "desc" : "asc"); }
  };

  const startResize = (key: string, e: React.MouseEvent) => {
    e.preventDefault(); e.stopPropagation();
    const startX = e.clientX;
    const startW = widths[key] || COLUMNS.find((c) => c.key === key)!.width;
    const move = (ev: MouseEvent) => app.setSetting("view.colWidths", { ...widths, [key]: Math.max(24, startW + ev.clientX - startX) });
    const up = () => { window.removeEventListener("mousemove", move); window.removeEventListener("mouseup", up); };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  const pickerMenu = (): MenuItem[] => [
    ...COLUMNS.map((c) => ({
      label: c.label, checked: columns.includes(c.key), disabled: c.key === "subject",
      onClick: () => app.setSetting("view.columns", columns.includes(c.key) ? columns.filter((x) => x !== c.key) : [...columns, c.key]),
    })),
    { separator: true },
    { label: "Restore default columns", onClick: () => { app.setSetting("view.columns", ["thread", "star", "attachment", "subject", "unread", "correspondent", "junk", "date"]); app.setSetting("view.colWidths", {}); } },
  ];

  const ctx = { sentLike: props.sentLike };
  const cell = (c: typeof COLUMNS[number], r: Row) => {
    const m = r.m;
    switch (c.key) {
      case "thread":
        return r.root ? (
          <span className="twisty clickable" onClick={(e) => { e.stopPropagation(); props.onToggleThread(r); }}>
            {r.collapsed ? <ChevronRight size={14} /> : <ChevronDown size={14} />}
          </span>
        ) : null;
      case "star":
        return <span className={"cell-icon clickable" + (m.starred ? " starred" : " dim")} onClick={(e) => { e.stopPropagation(); props.onStar(m); }}><Star size={14} fill={m.starred ? "currentColor" : "none"} /></span>;
      case "attachment":
        return m.hasAttachments ? <Paperclip size={14} className="cell-icon" /> : null;
      case "subject":
        return (
          <span className="subject-cell" style={{ paddingLeft: threaded ? r.depth * 16 : 0 }}>
            {m.replied && <Reply size={12} className="status-icon" />}
            {m.forwarded && <Forward size={12} className="status-icon" />}
            <span className="subject-text">{m.subject || "(no subject)"}</span>
            {r.root && r.collapsed && <span className="thread-count">{r.count}{r.unreadInThread ? ` (${r.unreadInThread} unread)` : ""}</span>}
          </span>
        );
      case "unread":
        return <span className={"read-dot clickable" + (m.read ? "" : " unread")} title={m.read ? "Mark as unread" : "Mark as read"} onClick={(e) => { e.stopPropagation(); props.onRead(m); }} />;
      case "correspondent":
        return props.sentLike ? <span className="ellipsis">→ {m.to.split(",").map((s) => nameOf(s)).join(", ")}</span> : <span className="ellipsis">{m.fromName || m.fromAddr}</span>;
      case "from": return <span className="ellipsis">{m.fromName || m.fromAddr}</span>;
      case "recipient": return <span className="ellipsis">{m.to.split(",").map((s) => nameOf(s)).join(", ")}</span>;
      case "junk":
        return <span className={"cell-icon clickable" + (m.junk ? " junk" : " dim")} title={m.junk ? "Junk" : "Not junk"} onClick={(e) => { e.stopPropagation(); props.onJunk(m); }}><Flame size={14} /></span>;
      case "date": return <span className="ellipsis date-cell">{fmtDate(m.date)}</span>;
      case "received": return <span className="ellipsis date-cell">{fmtDate(m.received)}</span>;
      case "size": return <span className="ellipsis num">{fmtSize(m.size)}</span>;
      case "tags": return <span className="ellipsis">{m.tags.map((t) => tagMap.get(t)?.name || t).join(", ")}</span>;
      case "priority": return <span className="ellipsis">{m.priority <= 2 ? "High" : m.priority >= 4 ? "Low" : ""}</span>;
      case "account": return <span className="ellipsis">{app.accountOf(m.accountId)?.name}</span>;
      case "location": return <span className="ellipsis">{app.folderName(m.folderId)}</span>;
    }
    return null;
  };

  const rowColor = (m: MsgHeader) => {
    const t = m.tags.map((k) => tagMap.get(k)).find(Boolean);
    return t ? t.color : undefined;
  };

  const onDragStart = (e: React.DragEvent, r: Row) => {
    const hs = props.selected.has(r.m.id) ? props.dragHeaders() : [r.m];
    e.dataTransfer.setData("application/x-postwell-msgs", JSON.stringify(hs));
    e.dataTransfer.effectAllowed = "copyMove";
  };

  if (props.mode === "cards") {
    return (
      <div className="msg-list cards" ref={bodyRef} tabIndex={0} role="listbox" aria-label="Messages">
        {props.rows.length === 0 && <div className="empty-list">{props.emptyText}</div>}
        {props.rows.map((r) => {
          const m = r.m;
          const who = props.sentLike ? m.to.split(",").map((s) => nameOf(s)).join(", ") : m.fromName || m.fromAddr;
          return (
            <div key={m.id} data-id={m.id} draggable onDragStart={(e) => onDragStart(e, r)}
              className={"card-row" + (props.selected.has(m.id) ? " selected" : "") + (m.read ? "" : " unread") + (props.focusId === m.id ? " focused" : "") + (r.depth ? " child" : "")}
              style={{ paddingLeft: 12 + (threaded ? r.depth * 14 : 0), borderLeftColor: rowColor(m) || "transparent" }}
              onClick={(e) => props.onRowClick(r, e)} onDoubleClick={() => props.onRowDouble(r)} onContextMenu={(e) => props.onContext(r, e)}>
              <div className="avatar small" style={{ background: avatarColor(who) }}>{initials(who)}</div>
              <div className="card-main">
                <div className="card-line1">
                  {r.root && <span className="twisty clickable" onClick={(e) => { e.stopPropagation(); props.onToggleThread(r); }}>{r.collapsed ? <ChevronRight size={13} /> : <ChevronDown size={13} />}</span>}
                  <span className="card-sender ellipsis">{props.sentLike ? "→ " : ""}{who}</span>
                  {r.root && <span className="thread-count">{r.count}</span>}
                  <span className="card-date">{fmtDate(m.date)}</span>
                </div>
                <div className="card-line2">
                  <span className="subject-text ellipsis">{m.subject || "(no subject)"}</span>
                  {m.tags.map((t) => tagMap.get(t) && <span key={t} className="tag-chip small" style={{ background: tagMap.get(t)!.color }}>{tagMap.get(t)!.name}</span>)}
                  {m.hasAttachments && <Paperclip size={13} className="cell-icon" />}
                  {m.junk && <Flame size={13} className="cell-icon junk" />}
                  <span className={"cell-icon clickable" + (m.starred ? " starred" : " dim")} onClick={(e) => { e.stopPropagation(); props.onStar(m); }}><Star size={13} fill={m.starred ? "currentColor" : "none"} /></span>
                </div>
                <div className="card-snippet ellipsis">{m.snippet}</div>
              </div>
            </div>
          );
        })}
      </div>
    );
  }

  return (
    <div className="msg-list table" role="grid" aria-label="Messages">
      <div className="msg-head">
        {cols.map((c) => (
          <div key={c.key} className={"th" + (c.flex ? " flex" : "") + (c.icon ? " icon-col" : "") + (sortKey === c.sortKey ? " sorted" : "")}
            style={c.flex ? { minWidth: 120 } : { width: widths[c.key] || c.width }}
            onClick={() => (c.key === "thread" ? app.setSetting("view.threaded", !threaded) : sortBy(c.sortKey))}
            onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, pickerMenu()); }}
            title={c.key === "thread" ? "Toggle threads" : `Sort by ${c.label}`}>
            {c.icon ? c.icon : <span className="ellipsis">{c.label}</span>}
            {sortKey === c.sortKey && !c.icon && (sortDir === "asc" ? <ArrowUp size={12} /> : <ArrowDown size={12} />)}
            {!c.flex && <span className="col-resize" onMouseDown={(e) => startResize(c.key, e)} onClick={(e) => e.stopPropagation()} />}
          </div>
        ))}
        <div className="th picker" title="Choose columns to display" onClick={(e) => menuAt(e.currentTarget, pickerMenu())}><Columns3 size={14} /></div>
      </div>
      <div className="msg-body" ref={bodyRef} tabIndex={0}>
        {props.rows.length === 0 && <div className="empty-list">{props.emptyText}</div>}
        {props.rows.map((r) => {
          const m = r.m;
          const color = rowColor(m);
          return (
            <div key={m.id} data-id={m.id} draggable onDragStart={(e) => onDragStart(e, r)}
              className={"tr" + (props.selected.has(m.id) ? " selected" : "") + (m.read ? "" : " unread") + (r.root && r.collapsed && r.unreadInThread ? " unread" : "") + (props.focusId === m.id ? " focused" : "") + (m.junk ? " is-junk" : "")}
              style={color ? ({ "--tag-color": color } as React.CSSProperties) : undefined}
              onClick={(e) => props.onRowClick(r, e)} onDoubleClick={() => props.onRowDouble(r)} onContextMenu={(e) => props.onContext(r, e)}>
              {cols.map((c) => (
                <div key={c.key} className={"td" + (c.flex ? " flex" : "") + (c.icon ? " icon-col" : "") + (color && c.key === "subject" ? " tagged" : "")} style={c.flex ? { minWidth: 120 } : { width: widths[c.key] || c.width }}>
                  {cell(c, r)}
                </div>
              ))}
              <div className="td picker" />
            </div>
          );
        })}
      </div>
    </div>
  );
}
