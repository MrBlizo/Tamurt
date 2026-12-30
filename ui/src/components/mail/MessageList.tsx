import React, { useLayoutEffect, useEffect, useMemo, useRef, useState } from "react";
import {
  Check, ChevronDown, ChevronRight, Columns3, Flame, Forward, Layers, Paperclip, Reply, Star, Tag as TagIcon, Users, Mail, Search, X, Pin, ArrowUp, ArrowDown, CircleDot, Trash2, MailOpen, Lock, AlarmClock, BellOff, StickyNote } from "lucide-react";
import { Folder, MsgHeader } from "../../api";
import { useApp } from "../../store";
import { fmtDate, fmtSize, initials, avatarColor, nameOf, accountColor } from "../../util";
import { MenuItem, menuAt, showMenu } from "../Menu";
import { whenText } from "../Productivity";
import { EmptyState, EnvelopeArt, SPRING, SwipeRow } from "../Phone";
import { motion } from "motion/react";
import { calm, folded, origin } from "../../motion";

import { useNotes } from "../../notes";
export interface QuickFilter {
  open: boolean; sticky: boolean; unread: boolean; starred: boolean; contact: boolean; attachment: boolean; tags: string[];
  text: string; fields: { sender: boolean; recipients: boolean; subject: boolean; body: boolean };
}
export const emptyQF: QuickFilter = { open: false, sticky: false, unread: false, starred: false, contact: false, attachment: false, tags: [], text: "", fields: { sender: true, recipients: true, subject: true, body: false } };

export interface Row { m: MsgHeader; depth: number; root: boolean; count: number; unreadInThread: number; collapsed: boolean; pinned?: boolean; hidden?: boolean; latest: number; people?: string; lead?: string }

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

/** Who is in a conversation, the way Gmail writes it: "Studentlodge .. me", "me, Bern". */
export function peopleOf(list: MsgHeader[], me?: Set<string>) {
  const seen = new Map<string, string>();
  for (const m of [...list].sort((a, b) => a.date - b.date)) {
    const a = m.fromAddr.toLowerCase();
    if (!seen.has(a)) seen.set(a, me?.has(a) ? "me" : (m.fromName || m.fromAddr));
  }
  const names = [...seen.values()];
  if (names.length === 1) return names[0];
  const short = names.map((n) => (n === "me" || n.includes("@") ? n : n.split(/\s+/)[0]));
  if (short.length === 2) return short.join(", ");
  // three or more: the first person .. "me" when you wrote in it, else whoever wrote last
  const newest = [...list].sort((a, b) => b.date - a.date)[0];
  const last = short.includes("me") ? "me" : short[names.indexOf(seen.get(newest.fromAddr.toLowerCase())!)];
  return `${short[0]} .. ${last === short[0] ? short[short.length - 1] : last}`;
}

/** The other person in a conversation (for its picture), not you. */
export function leadOf(list: MsgHeader[], me?: Set<string>) {
  const other = [...list].sort((a, b) => a.date - b.date).find((m) => !me?.has(m.fromAddr.toLowerCase()));
  return other ? other.fromName || other.fromAddr : undefined;
}

/** When an email counts as arrived: a snoozed one counts from when it came back. */
export const arrived = (m: MsgHeader) => Math.max(m.date, m.resurfaced || 0);

export function sortValue(m: MsgHeader, key: string, ctx: { sentLike: boolean; folderName: (id: number) => string; accountName: (id: number) => string }): string | number {
  switch (key) {
    case "date": return arrived(m);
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

export function buildRows(msgs: MsgHeader[], opts: { threaded: boolean; sortKey: string; sortDir: string; collapsed: Set<number>; ctx: Parameters<typeof sortValue>[2]; unreadThreadsOnly?: boolean; collapsedByDefault?: boolean; me?: Set<string>; newestFirst?: boolean }): Row[] {
  const dir = opts.sortDir === "asc" ? 1 : -1;
  const cmp = (a: MsgHeader, b: MsgHeader) => {
    const va = sortValue(a, opts.sortKey, opts.ctx), vb = sortValue(b, opts.sortKey, opts.ctx);
    if (va < vb) return -dir;
    if (va > vb) return dir;
    return (arrived(a) - arrived(b)) * dir;
  };
  if (!opts.threaded) return [...msgs].sort((a, b) => Number(b.pinned || 0) - Number(a.pinned || 0) || cmp(a, b)).map((m) => ({ m, pinned: m.pinned, depth: 0, root: false, count: 1, unreadInThread: m.read ? 0 : 1, collapsed: false, latest: arrived(m) }));
  const groups = new Map<number, MsgHeader[]>();
  for (const m of msgs) {
    if (!groups.has(m.threadId)) groups.set(m.threadId, []);
    groups.get(m.threadId)!.push(m);
  }
  const threads = [...groups.values()].map((list) => {
    list.sort((a, b) => a.date - b.date);
    // representative for sorting: newest message for dates, root otherwise
    const rep = opts.sortKey === "date" || opts.sortKey === "received" ? list.reduce((a, b) => (arrived(b) > arrived(a) ? b : a)) : list[0];
    return { list, rep, pinned: list.some((m) => m.pinned) };
  });
  threads.sort((a, b) => Number(b.pinned) - Number(a.pinned) || cmp(a.rep, b.rep));
  const rows: Row[] = [];
  for (const { list, pinned } of threads) {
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
    const flipped = opts.collapsed.has(root.threadId);
    const isCollapsed = list.length > 1 && (opts.collapsedByDefault ? !flipped : flipped);
    const latest = list.reduce((a, b) => Math.max(a, arrived(b)), 0);
    // a closed conversation shows (and opens) its newest message, like Outlook and Gmail
    const newest = list.reduce((a, b) => (b.date >= a.date ? b : a));
    // opened, a conversation reads from the newest reply down (or as a tree of replies, if that is switched off)
    const down = !!opts.collapsedByDefault && !!opts.newestFirst;
    rows.push({ m: opts.collapsedByDefault && (isCollapsed || down) ? newest : root, depth: 0, root: list.length > 1, count: list.length, unreadInThread: unread, collapsed: isCollapsed, latest, pinned,
      people: list.length > 1 ? peopleOf(list, opts.me) : undefined,
      lead: list.length > 1 ? leadOf(list, opts.me) : undefined });
    const rest = down ? [...list].sort((a, b) => b.date - a.date).filter((m) => m.id !== newest.id) : ordered.slice(1);
    if (!isCollapsed) for (const m of rest) rows.push({ m, depth: down ? 1 : depth.get(m.id) || 1, root: false, count: 1, unreadInThread: m.read ? 0 : 1, collapsed: false, latest, pinned });
  }
  return rows;
}

// Outlook-style group headings for a date-sorted list.
// Made once per list draw: day limits are worked out once and month names are
// formatted once per month (formatting dates is slow; 20,000 rows made it take seconds).
export function makeDateGrouper(now = new Date()) {
  const DAY = 86400000;
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const weekStart = today - ((now.getDay() + 6) % 7) * DAY; // Monday
  const fmtMonth = new Intl.DateTimeFormat(undefined, { month: "long" });
  const fmtMonthYear = new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric" });
  const months = new Map<number, string>();
  return (t: number): string => {
    if (t >= today) return "Today";
    if (t >= today - DAY) return "Yesterday";
    if (t >= weekStart) return "This week";
    if (t >= weekStart - 7 * DAY) return "Last week";
    const d = new Date(t);
    const key = d.getFullYear() * 12 + d.getMonth();
    let label = months.get(key);
    if (!label) {
      label = d.getFullYear() === now.getFullYear() ? fmtMonth.format(d) : fmtMonthYear.format(d);
      months.set(key, label);
    }
    return label;
  };
}
export const dateGroup = (t: number, now = new Date()) => makeDateGrouper(now)(t);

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
  onCheck: (id: number) => void; onDelete: (m: MsgHeader) => void;
  /** changes when another folder or tab is shown: the list starts again at the top */
  listKey: string;
  categories: { key: string; label: string; count: number; unread: number }[]; category: string; onCategory: (c: string) => void;
  /** on a phone: the folder's name, selection mode, and the swipe actions */
  phone?: { title: string; unread: number; under?: React.ReactNode; picking: boolean; two?: boolean; onArchive: (m: MsgHeader) => void; onLongPress: (id: number) => void };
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

  // Only the rows near the screen are drawn, so 50,000 emails scroll as smoothly as 50.
  // Rows have fixed heights (measured from the first drawn row), which places every row exactly.
  const [win, setWin] = useState({ top: 0, h: 900 });
  const [sizes, setSizes] = useState({ row: 32, card: 54, group: 30 });
  // how tall an email is: one line, two lines, or two lines and a preview
  const density = app.setting<string>("app.density"), ph0 = !!props.phone;
  const compact = density === "compact", lines = compact ? 0 : Number(app.setting("view.previewLines")) || 0;
  const cardH = compact ? (ph0 ? 52 : 32) : (density === "relaxed" ? (ph0 ? 72 : 62) : (ph0 ? 64 : 54)) + lines * (ph0 ? 20 : 18);
  const showAddr = app.setting<boolean>("view.showAddress");
  const posRef = useRef(new Map<number, [number, number]>());
  useEffect(() => {
    const el = bodyRef.current;
    if (!el) return;
    const update = () => setWin((w) => (Math.abs(w.top - el.scrollTop) < 60 && w.h === el.clientHeight ? w : { top: el.scrollTop, h: el.clientHeight }));
    const ro = new ResizeObserver(update);
    el.addEventListener("scroll", update, { passive: true });
    ro.observe(el);
    update();
    return () => { el.removeEventListener("scroll", update); ro.disconnect(); };
  }, [props.mode]);
  useLayoutEffect(() => {
    const el = bodyRef.current;
    if (!el) return;
    const h = (sel: string, d: number) => (el.querySelector(sel) as HTMLElement | null)?.offsetHeight || d;
    const next = { row: h(".tr", sizes.row), card: cardH, group: h(".ol-group:not(.floating)", sizes.group) };
    if (next.row !== sizes.row || next.card !== sizes.card || next.group !== sizes.group) setSizes(next);
  });
  useEffect(() => {
    if (props.focusId == null) return;
    const el = bodyRef.current;
    const pos = posRef.current.get(props.focusId);
    if (!el || !pos) return;
    const [top, h] = pos;
    if (top < el.scrollTop) el.scrollTop = top - (props.mode === "cards" ? sizes.group : 0);
    else if (top + h > el.scrollTop + el.clientHeight) el.scrollTop = top + h - el.clientHeight;
  }, [props.focusId]);
  // When emails leave or arrive, the others glide to their new places instead of jumping.
  // Places are counted from the top of the list, so scrolling never sets this off.
  const placed = useRef(new Map<number, number>());
  useLayoutEffect(() => {
    const el = bodyRef.current;
    const before = placed.current, now = new Map<number, number>();
    posRef.current.forEach((v, id) => now.set(id, v[0]));
    placed.current = now;
    if (!el || !before.size || calm() || Date.now() - folded.at < 900) return;
    const shown = [...el.querySelectorAll<HTMLElement>("[data-id]")].filter((n) => n.offsetParent);
    const fresh = shown.filter((n) => !before.has(Number(n.dataset.id)));
    // another folder, search or sort order: nothing to follow
    if (fresh.length > Math.max(4, shown.length / 3)) return;
    const lo = el.scrollTop - 200, hi = el.scrollTop + el.clientHeight + 200;
    for (const n of shown) {
      const id = Number(n.dataset.id), to = now.get(id) ?? 0, from = before.get(id);
      if (to < lo || to > hi) continue;
      if (from === undefined) n.animate([{ opacity: 0, transform: "translateX(-18px)" }, { opacity: 1, transform: "none" }], { duration: 260, easing: "cubic-bezier(.2,0,0,1)" });
      else if (from !== to && Math.abs(from - to) < 600) n.animate([{ transform: `translateY(${from - to}px)` }, { transform: "none" }], { duration: 230, easing: "cubic-bezier(.2,0,0,1)" });
    }
  }, [props.rows]);
  const OVERSCAN = 900;
  useLayoutEffect(() => {
    const el = bodyRef.current;
    if (el) el.scrollTop = 0;
    setWin((w) => ({ ...w, top: 0 }));
  }, [props.listKey]);
  // rows drawn just after the list changes come in one after another
  const enterUntil = useRef(0);
  const lastKey = useRef("");
  if (lastKey.current !== props.listKey) { lastKey.current = props.listKey; enterUntil.current = Date.now() + 650; }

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
  const notes = useNotes();
  const noted = useMemo(() => new Set(notes.filter((n) => !n.deleted).flatMap((n) => n.links.filter((l) => l.kind === "mail").map((l) => l.id))), [notes]);
  const marks = (m: MsgHeader) => <>
    {m.pinned && <Pin size={12} className="status-icon pin-icon" fill="currentColor" aria-label="Pinned" />}
    {m.muted && <BellOff size={12} className="status-icon" aria-label="Muted" />}
    {noted.has(m.messageId) && <StickyNote size={12} className="status-icon note-icon" aria-label="Has a note" />}
  </>;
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
          <span className="subject-cell" style={{ paddingLeft: threaded ? Math.min(r.depth, 3) * 16 : 0 }}>
            {m.replied && <Reply size={12} className="status-icon" />}
            {m.forwarded && <Forward size={12} className="status-icon" />}
            {marks(m)}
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
      case "date": return <span className="ellipsis date-cell">{m.sendAt > 0 ? `Goes out ${whenText(m.sendAt)}` : fmtDate(m.date)}</span>;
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
    e.dataTransfer.setData("application/x-tamurt-msgs", JSON.stringify(hs));
    e.dataTransfer.effectAllowed = "copyMove";
  };

  const checking = props.selected.size > 1;
  const rowBox = (r: Row) => (
    <input type="checkbox" className="sel-box" aria-label="Select message" checked={props.selected.has(r.m.id) && (checking || props.mode !== "cards")}
      onChange={() => props.onCheck(r.m.id)} onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()} />
  );

  const filter = app.setting<string>("view.threadsFilter"), unreadOnly = filter === "unread";
  const catTabs = (
    <div className="cat-tabs" role="tablist" aria-label={props.categories.length > 1 ? "Inbox categories" : "Which messages"}>
      {props.categories.length > 1 ? props.categories.map((c) => (
        <button key={c.key} role="tab" aria-selected={props.category === c.key} className={"cat-tab cat-" + c.key + (props.category === c.key ? " on" : "")} onClick={() => props.onCategory(c.key)}>
          <span>{c.label}</span>{c.unread > 0 && c.key !== "primary" && <span className="cat-new" title={`${c.unread} unread`}>{c.unread > 999 ? "999+" : c.unread}</span>}
        </button>
      )) : !props.phone && <>
        <button role="tab" aria-selected={!unreadOnly} className={"cat-tab" + (unreadOnly ? "" : " on")} onClick={() => app.setSetting("view.threadsFilter", "all")}>All</button>
        <button role="tab" aria-selected={unreadOnly} className={"cat-tab" + (unreadOnly ? " on" : "")} onClick={() => app.setSetting("view.threadsFilter", "unread")}>Unread</button>
      </>}
      {props.categories.length > 1 && !props.phone && <><span className="grow" />
        <button className={"icon-btn unread-only" + (unreadOnly ? " on" : "")} aria-pressed={unreadOnly} title={unreadOnly ? "Show all messages" : "Show only unread messages"} onClick={() => app.setSetting("view.threadsFilter", unreadOnly ? "all" : "unread")}><MailOpen size={16} /></button></>}
    </div>
  );

  // mail from several accounts in one list (All Inboxes): mark each with its account colour
  const multiAccount = new Set(props.rows.slice(0, 200).map((r) => r.m.accountId)).size > 1;

  if (props.mode === "cards") {
    const byDate = sortKey === "date" || sortKey === "received";
    const sortLabel = ({ date: "Date", received: "Received", subject: "Subject", from: "From", correspondent: "From", size: "Size", starred: "Star", unread: "Read status", tags: "Tags", priority: "Priority", attachment: "Attachments" } as Record<string, string>)[sortKey] || "Date";
    const sortMenu = (): MenuItem[] => [
      ...[["date", "Date"], ["from", "From"], ["subject", "Subject"], ["size", "Size"], ["starred", "Star"], ["unread", "Read status"], ["attachment", "Attachments"]].map(([k, l]) => ({ label: l, checked: sortKey === k, radio: true, onClick: () => app.setSetting("view.sortKey", k) })),
      { separator: true },
      { label: byDate ? "Newest on top" : "Z to A", checked: sortDir === "desc", radio: true, onClick: () => app.setSetting("view.sortDir", "desc") },
      { label: byDate ? "Oldest on top" : "A to Z", checked: sortDir === "asc", radio: true, onClick: () => app.setSetting("view.sortDir", "asc") },
    ];
    type Item = { kind: "g"; label: string; top: number } | { kind: "r"; r: Row; top: number };
    const items: Item[] = [];
    const pos = new Map<number, [number, number]>();
    let y = 0, lastGroup = "";
    const groupOf = makeDateGrouper();
    for (const r of props.rows) {
      const group = r.depth > 0 ? "" : r.pinned ? "Pinned" : byDate ? groupOf(r.latest) : lastGroup === "Pinned" ? "Others" : "";
      if (group && group !== lastGroup) { items.push({ kind: "g", label: group, top: y }); y += sizes.group; lastGroup = group; }
      items.push({ kind: "r", r, top: y });
      pos.set(r.m.id, [y, sizes.card]);
      y += sizes.card;
    }
    posRef.current = pos;
    const total = y;
    const lo = win.top - OVERSCAN, hi = win.top + win.h + OVERSCAN;
    let first = items.findIndex((it) => it.top + sizes.card >= lo);
    if (first < 0) first = items.length;
    let last = first;
    while (last < items.length && items[last].top <= hi) last++;
    const shown = items.slice(first, last);
    const padTop = shown.length ? shown[0].top : 0;
    const padBottom = Math.max(0, total - (last < items.length ? items[last].top : total));
    // the heading of the group the screen starts in stays on top while scrolling
    const lead = shown[0]?.kind === "r" ? [...items.slice(0, first)].reverse().find((it) => it.kind === "g") : undefined;
    return (
      <div className="ol-list">
        {props.phone && (
          <div className="ol-head m3-listhead">
            <motion.h1 key={props.phone.title} className="m3-folder-label" initial={{ opacity: 0, x: -10 }} animate={{ opacity: 1, x: 0 }} transition={SPRING}>{props.phone.title}</motion.h1>
            <span className="m3-unread">{props.phone.unread > 0 ? `${props.phone.unread.toLocaleString()} unread` : ""}</span>
            <span className="ol-spacer" />
            <button className={"m3-icon small" + (unreadOnly ? " on" : "")} aria-pressed={unreadOnly} title={unreadOnly ? "Show all messages" : "Show only unread messages"} onClick={() => app.setSetting("view.threadsFilter", unreadOnly ? "all" : "unread")}><MailOpen size={20} /></button>
            <button className="m3-icon small" title={`Sort: ${sortLabel}`} onClick={(e) => menuAt(e.currentTarget, sortMenu())}>{sortDir === "asc" ? <ArrowUp size={20} /> : <ArrowDown size={20} />}</button>
          </div>
        )}
        {props.phone?.under}
        {(!props.phone || props.categories.length > 1) && catTabs}
        <div className="msg-list cards" ref={bodyRef} tabIndex={0} role="listbox" aria-label="Messages" aria-multiselectable>
          {props.rows.length === 0 && (props.phone
            ? <EmptyState title={props.emptyText.startsWith("No messages match") ? "No matches" : `Nothing in ${props.phone.title}`} text={props.emptyText.startsWith("No messages match") ? "Try other words or clear the filter." : "Pull down to check for new mail."} />
            : <div className="empty-list"><EnvelopeArt /><p>{props.emptyText}</p></div>)}
          <div style={{ height: padTop }} />
          {lead && lead.kind === "g" && <div className="ol-group floating" style={{ marginBottom: -sizes.group }}>{lead.label}</div>}
          {shown.map((it) => {
            if (it.kind === "g") return <div key={"g" + it.label + it.top} className="ol-group">{it.label}</div>;
            const r = it.r;
            const m = r.m;
            const who = props.sentLike ? m.to.split(",").map((s) => nameOf(s)).join(", ") : (r.root && r.collapsed && r.people) || m.fromName || m.fromAddr;
            const unread = !m.read || (r.root && r.collapsed && r.unreadInThread > 0);
            const sel = props.selected.has(m.id);
            const ph = props.phone;
            const picked = !!ph && ph.picking && sel;
            const entering = Date.now() < enterUntil.current;
            const idx = shown.indexOf(it);
            const acc = multiAccount ? app.accountOf(m.accountId) : undefined;
            const rowEl = (
                <div data-id={m.id} draggable={!ph} onDragStart={(e) => onDragStart(e, r)} role="option" aria-selected={sel}
                  className={"card-row" + (compact && !ph ? " one-line" : "") + (sel && (!ph || ph.picking || ph.two) ? " selected" : "") + (unread ? " unread" : "") + (props.focusId === m.id && !ph ? " focused" : "") + (r.depth ? " child" : "") + (checking ? " checking" : "") + (picked ? " picked" : "") + (ph && entering ? " row-in" : "")}
                  style={{ height: cardH, paddingLeft: (ph ? 14 : 10) + (threaded ? Math.min(r.depth, 3) * 18 : 0), ...(rowColor(m) ? { boxShadow: `inset 3px 0 0 ${rowColor(m)}` } : {}), ...(ph && entering ? { animationDelay: `${Math.min(idx, 14) * 32}ms` } : {}) }}
                  onClick={(e) => { origin.rect = ph ? e.currentTarget.getBoundingClientRect() : null; props.onRowClick(r, e); }} onDoubleClick={() => props.onRowDouble(r)} onContextMenu={(e) => props.onContext(r, e)}>
                  <div className="ol-pick">
                    {picked
                      ? <motion.div className="avatar picked-check" initial={{ rotateY: 90 }} animate={{ rotateY: 0 }} transition={SPRING}><Check size={20} /></motion.div>
                      : compact && !ph ? <i className="unread-dot" />
                      : <div className="avatar" style={{ background: avatarColor((r.root && r.collapsed && r.lead) || who) }}>{initials((r.root && r.collapsed && r.lead) || who)}</div>}
                    {ph && acc && !picked && <i className="acc-dot" style={{ background: accountColor(acc.sortOrder, acc.id) }} title={acc.name} />}
                    {rowBox(r)}
                  </div>
                  <div className="card-main">
                    <div className="card-line1">
                      {r.root && <span className="twisty clickable" title={r.collapsed ? "Show conversation" : "Hide conversation"} onClick={(e) => { e.stopPropagation(); props.onToggleThread(r); }}>{r.collapsed ? <ChevronRight size={14} /> : <ChevronDown size={14} />}</span>}
                      <span className="card-sender ellipsis">{props.sentLike ? "To: " : ""}{who}{showAddr && !props.sentLike && !(r.root && r.collapsed && r.people) && m.fromName && <span className="card-addr">{m.fromAddr}</span>}</span>
                      {r.root && r.count > 1 && <span className="thread-count">{r.count}</span>}
                    </div>
                    <div className="card-line2">
                      {m.replied && <Reply size={12} className="status-icon" />}
                      {m.forwarded && <Forward size={12} className="status-icon" />}
                      {marks(m)}
                      {m.tags.map((t) => tagMap.get(t) && <span key={t} className="tag-chip small" style={{ background: tagMap.get(t)!.color }}>{tagMap.get(t)!.name}</span>)}
                      <span className="subject-text ellipsis">{m.subject || "(no subject)"}</span>
                      {m.hasAttachments && <Paperclip size={13} className="cell-icon" />}
                      {(m.security || "").includes('"encrypted":true') && <Lock size={12} className="cell-icon" aria-label="Encrypted" />}
                      {m.junk && <Flame size={13} className="cell-icon junk" />}
                    </div>
                    {lines > 0 && <div className="card-snippet" style={{ WebkitLineClamp: lines }}>{m.snippet || "\u00a0"}</div>}
                  </div>
                  <div className="card-end">
                    {m.sendAt > 0
                      ? <span className="card-date sched" title={`Goes out ${new Date(m.sendAt).toLocaleString()}`}><AlarmClock size={12} /> {whenText(m.sendAt)}</span>
                      : <span className="card-date">{fmtDate(m.date, "compact")}</span>}
                    <span className="card-signs">
                      {m.starred && <Star size={13} className="cell-icon starred ol-flag" fill="currentColor" />}
                      {!ph && acc && <i className="acc-dot" style={{ background: accountColor(acc.sortOrder, acc.id) }} title={acc.name} />}
                    </span>
                  </div>
                  {!ph && <span className="ol-actions">
                    <button className="icon-btn tiny" title="Delete" onClick={(e) => { e.stopPropagation(); props.onDelete(m); }}><Trash2 size={15} /></button>
                    <button className="icon-btn tiny" title={m.read ? "Mark as unread" : "Mark as read"} onClick={(e) => { e.stopPropagation(); props.onRead(m); }}>{m.read ? <Mail size={15} /> : <MailOpen size={15} />}</button>
                    <button className={"icon-btn tiny" + (m.starred ? " starred" : "")} title={m.starred ? "Remove star" : "Star"} onClick={(e) => { e.stopPropagation(); props.onStar(m); }}><Star size={15} fill={m.starred ? "currentColor" : "none"} /></button>
                  </span>}
                </div>
            );
            return (
              <React.Fragment key={m.id}>
                {ph ? <SwipeRow disabled={ph.picking} onArchive={() => ph.onArchive(m)} onDelete={() => props.onDelete(m)} onLongPress={() => ph.onLongPress(m.id)}>{rowEl}</SwipeRow> : rowEl}
              </React.Fragment>
            );
          })}
          <div style={{ height: padBottom }} />
        </div>
      </div>
    );
  }

  return (
    <div className="msg-list table" role="grid" aria-label="Messages">
      {catTabs}
      <div className="msg-head">
        <div className="th icon-col sel-col" />
        {cols.map((c) => (
          <div key={c.key} className={"th col-" + c.key + (c.flex ? " flex" : "") + (c.icon ? " icon-col" : "") + (sortKey === c.sortKey ? " sorted" : "")}
            style={c.flex ? { minWidth: 120 } : { width: widths[c.key] || c.width, minWidth: c.key === "date" ? 144 : c.icon ? undefined : 48 }}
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
        {(() => {
          const rh = sizes.row;
          const pos = new Map<number, [number, number]>();
          props.rows.forEach((r, i) => pos.set(r.m.id, [i * rh, rh]));
          posRef.current = pos;
          const first = Math.max(0, Math.floor((win.top - OVERSCAN) / rh));
          return <div style={{ height: first * rh }} />;
        })()}
        {props.rows.slice(Math.max(0, Math.floor((win.top - OVERSCAN) / sizes.row)), Math.min(props.rows.length, Math.ceil((win.top + win.h + OVERSCAN) / sizes.row))).map((r) => {
          const m = r.m;
          const color = rowColor(m);
          return (
            <div key={m.id} data-id={m.id} draggable onDragStart={(e) => onDragStart(e, r)}
              className={"tr" + ((posRef.current.get(m.id)?.[0] ?? 0) / sizes.row % 2 ? " alt" : "") + (props.selected.has(m.id) ? " selected" : "") + (m.read ? "" : " unread") + (r.root && r.collapsed && r.unreadInThread ? " unread" : "") + (props.focusId === m.id ? " focused" : "") + (m.junk ? " is-junk" : "")}
              style={color ? ({ "--tag-color": color } as React.CSSProperties) : undefined}
              onClick={(e) => props.onRowClick(r, e)} onDoubleClick={() => props.onRowDouble(r)} onContextMenu={(e) => props.onContext(r, e)}>
              <div className="td icon-col sel-col">{rowBox(r)}</div>
              {cols.map((c) => (
                <div key={c.key} className={"td col-" + c.key + (c.flex ? " flex" : "") + (c.icon ? " icon-col" : "") + (color && c.key === "subject" ? " tagged" : "")} style={c.flex ? { minWidth: 120 } : { width: widths[c.key] || c.width, minWidth: c.key === "date" ? 144 : c.icon ? undefined : 48 }}>
                  {cell(c, r)}
                </div>
              ))}
              <div className="td picker" />
            </div>
          );
        })}
        <div style={{ height: Math.max(0, props.rows.length - Math.ceil((win.top + win.h + OVERSCAN) / sizes.row)) * sizes.row }} />
      </div>
    </div>
  );
}
