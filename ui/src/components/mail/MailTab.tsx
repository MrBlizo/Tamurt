import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Archive, ArrowLeft, ChevronDown, Download, Filter, Flame, Forward, Mail, MailOpen, Menu as MenuIcon, Pencil, Search, Reply, ReplyAll, Trash2, Tag as TagIcon, MoreHorizontal, MoreVertical, SlidersHorizontal, RefreshCw, X, Layers, UserPlus, UserCog, Zap } from "lucide-react";
import { isAndroid, accountColor, initials, usePhone } from "../../util";
import { Drawer, Fab, PhoneTopBar, PullToRefresh, Sheet, SPRING, useScrollingDown } from "../Phone";
import { AnimatePresence, motion } from "motion/react";
import { Logo } from "../Logo";
import { api, MsgHeader } from "../../api";
import { useApp } from "../../store";
import { current, useMailActions } from "../../mailActions";
import { useSnooze, useUnsubscribe } from "../Productivity";
import { FolderPane, folderIdsForKey, folderKeyLabel } from "./FolderPane";
import { buildRows, emptyQF, MessageList, QuickFilter, QuickFilterBar, Row } from "./MessageList";
import { PhoneSearch } from "../Search";
import { editNote, useBlock, useQuickSteps } from "../Everyday";
import { MessageView, MultiSummary } from "./MessageView";
import { MenuItem, menuAt, showMenu } from "../Menu";

export function folderMenuItems(app: ReturnType<typeof useApp>, pick: (id: number) => void): MenuItem[] {
  return app.accounts.map((a) => ({
    label: a.name,
    submenu: () => {
      const out: MenuItem[] = [];
      const walk = (parent: number | null, depth: number) => {
        app.folders.filter((f) => f.accountId === a.id && (f.parentId ?? null) === parent).forEach((f) => {
          out.push({ label: `${"   ".repeat(depth)}${f.name}`, onClick: () => pick(f.id) });
          walk(f.id, depth + 1);
        });
      };
      walk(null, 0);
      return out;
    },
  }));
}

function isTyping(e: KeyboardEvent) {
  const t = e.target as HTMLElement;
  return !!t?.closest?.("input, textarea, select, [contenteditable=true], [contenteditable='']");
}

export function MailTab({ tabId, active, params }: { tabId: string; active: boolean; params?: any }) {
  const app = useApp();
  const actions = useMailActions();
  const snoozer = useSnooze();
  const unsubscribe = useUnsubscribe();
  const firstInbox = app.folders.find((f) => f.role === "inbox");
  const [folderKey, setFolderKey] = useState<string>(params?.folderKey || app.setting<string>("view.lastFolder") || (firstInbox ? `f:${firstInbox.id}` : ""));
  const [msgs, setMsgs] = useState<MsgHeader[]>([]);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [focusId, setFocusId] = useState<number | null>(null);
  const [anchor, setAnchor] = useState<number | null>(null);
  // ids of conversations the user opened or closed against the default
  const [collapsed, setCollapsed] = useState<Set<number>>(new Set());
  const [qf, setQf] = useState<QuickFilter>(emptyQF);
  const [contacts, setContacts] = useState<Set<string>>(new Set());
  const [loading, setLoading] = useState(false);
  const readTimer = useRef<number | null>(null);

  const layout = app.setting<string>("view.layout");
  const listMode = app.setting<string>("view.listMode");
  const collapsedByDefault = listMode === "cards" && app.setting<boolean>("view.collapseThreads") !== false;
  const expandAll = () => setCollapsed(collapsedByDefault ? new Set(msgs.map((m) => m.threadId)) : new Set());
  const collapseAll = () => setCollapsed(collapsedByDefault ? new Set() : new Set(msgs.map((m) => m.threadId)));
  const threaded = app.setting<boolean>("view.threaded");
  const sortKey = app.setting<string>("view.sortKey");
  const sortDir = app.setting<string>("view.sortDir");
  const showFolderPane = app.setting<boolean>("view.folderPane");
  const showMsgPane = app.setting<boolean>("view.messagePane");
  const folderW = app.setting<number>("view.folderPaneWidth");
  const listH = app.setting<number>("view.listHeight");
  const listW = app.setting<number>("view.listWidth");
  const threadsView = app.setting<string>("view.threadsFilter") || "all";

  useEffect(() => {
    if (!folderKey && firstInbox) setFolderKey(`f:${firstInbox.id}`);
  }, [firstInbox, folderKey]);

  const folderIds = useMemo(() => folderIdsForKey(folderKey, app.folders), [folderKey, app.folders]);
  const folderIdsKey = folderIds.join(",");
  const folder = folderKey.startsWith("f:") ? app.folders.find((f) => f.id === Number(folderKey.slice(2))) || null : null;
  const role = folder?.role || (folderKey.startsWith("u:") ? folderKey.slice(2) : "");
  const sentLike = role === "sent" || role === "drafts" || role === "outbox" || role === "templates";
  const withSent = threaded && !sentLike && role !== "trash" && role !== "junk";
  const [extras, setExtras] = useState<MsgHeader[]>([]);
  const me = useMemo(() => new Set([...app.accounts.map((a) => a.email.toLowerCase()), ...app.identities.map((i) => i.data.email.toLowerCase())].filter(Boolean)), [app.accounts, app.identities]);

  useEffect(() => {
    let alive = true;
    if (!folderIds.length) { setMsgs([]); return; }
    setLoading(true);
    // like Gmail, a conversation also shows your own replies (they stay in Sent)
    (withSent ? api.conversations(folderIds) : api.messages(folderIds)).then((list) => {
      if (!alive) return;
      const own = new Set(folderIds);
      setMsgs(list.filter((m) => own.has(m.folderId)));
      setExtras(list.filter((m) => !own.has(m.folderId)));
      setLoading(false);
    }).catch(() => setLoading(false));
    return () => { alive = false; };
  }, [folderIdsKey, app.dataVersion, withSent]);

  useEffect(() => {
    if (!qf.contact) return;
    api.records("contact").then((r) => setContacts(new Set(r.map((c) => String(c.data.email || "").toLowerCase()).filter(Boolean))));
  }, [qf.contact]);

  // external "show this message" requests (notifications, search results)
  useEffect(() => {
    const r = app.focusRequest;
    if (!r || tabId !== "mail") return;
    setFolderKey(`f:${r.folderId}`);
    setSelected(new Set([r.msgId]));
    setFocusId(r.msgId);
  }, [app.focusRequest]);

  // the command palette asks to show a folder
  useEffect(() => {
    if (tabId !== "mail") return;
    const h = (e: Event) => selectFolder(`f:${(e as CustomEvent).detail}`);
    window.addEventListener("tamurt-open-folder", h);
    return () => window.removeEventListener("tamurt-open-folder", h);
  });

  const selectFolder = (key: string) => {
    setFolderKey(key);
    setSelected(new Set());
    setFocusId(null);
    if (!qf.sticky) setQf((q) => ({ ...emptyQF, open: q.open }));
    if (tabId === "mail") app.setSetting("view.lastFolder", key);
    else app.updateTab(tabId, { title: folderKeyLabel(key, app.folders) });
  };

  // Inbox tabs like Gmail: Primary, Promotions, Social, Updates, Forums
  const [category, setCategory] = useState("primary");
  const tabsOn = role === "inbox" && app.setting<boolean>("view.inboxTabs") !== false;
  // an Outlook Inbox with Focused Inbox on uses Microsoft's own two tabs
  const focusedAcc = !!(folder && app.accountOf(folder.accountId)?.focused);
  const catOf = (m: MsgHeader) => {
    const c = m.category || "primary";
    if (c === "other") return "other";
    if (focusedAcc || c === "focused") return "primary";
    return c;
  };
  const categories = useMemo(() => {
    if (!tabsOn) return [];
    const kinds = focusedAcc
      ? [["primary", "Focused"], ["other", "Other"]]
      : [["primary", "Primary"], ["promotions", "Promotions"], ["social", "Social"], ["updates", "Updates"], ["forums", "Forums"], ["other", "Other"]];
    const all = kinds.map(([key, label]) => ({ key, label, count: 0, unread: 0 }));
    for (const m of msgs) { const c = all.find((x) => x.key === catOf(m)) || all[0]; c.count++; if (!m.read) c.unread++; }
    return all.filter((c) => c.key === "primary" || c.count > 0 || (focusedAcc && c.key === "other"));
  }, [msgs, tabsOn, focusedAcc]);
  const activeCat = categories.some((c) => c.key === category) ? category : "primary";
  const filtered = useMemo(() => {
    const t = qf.text.toLowerCase();
    return msgs.filter((m) => {
      if (tabsOn && !t && catOf(m) !== activeCat) return false;
      if (qf.unread && m.read) return false;
      if (qf.starred && !m.starred) return false;
      if (qf.attachment && !m.hasAttachments) return false;
      if (qf.tags.length && !m.tags.some((x) => qf.tags.includes(x))) return false;
      if (qf.contact && !contacts.has(m.fromAddr.toLowerCase())) return false;
      if (t) {
        const hay = [
          qf.fields.sender ? `${m.fromName} ${m.fromAddr}` : "",
          qf.fields.recipients ? `${m.to} ${m.cc}` : "",
          qf.fields.subject ? m.subject : "",
          qf.fields.body ? m.snippet : "",
        ].join(" ").toLowerCase();
        if (!t.split(/\s+/).every((w) => hay.includes(w))) return false;
      }
      return true;
    });
  }, [msgs, qf, contacts, tabsOn, activeCat]);

  // your replies join the conversations that are listed
  const listed = useMemo(() => {
    if (!extras.length || !threaded) return filtered;
    const threads = new Set(filtered.map((m) => m.threadId));
    return [...filtered, ...extras.filter((m) => threads.has(m.threadId))];
  }, [filtered, extras, threaded]);

  const rows = useMemo(() => buildRows(listed, {
    threaded, sortKey, sortDir, collapsed, collapsedByDefault, me,
    unreadThreadsOnly: threadsView === "unreadThreads",
    ctx: { sentLike, folderName: app.folderName, accountName: (id) => app.accountOf(id)?.name || "" },
  }).filter((r) => threadsView !== "unread" || !r.m.read), [listed, me, threaded, sortKey, sortDir, collapsed, collapsedByDefault, sentLike, threadsView, app.folderName, app.accountOf]);

  // an email opened from the phone's search; it may be in any folder
  const [found, setFound] = useState<MsgHeader | null>(null);
  const byId = useMemo(() => new Map([...(found ? [found] : []), ...msgs, ...extras].map((m) => [m.id, m])), [msgs, extras, found]);
  const selHeaders = useMemo(() => [...selected].map((id) => byId.get(id)).filter(Boolean) as MsgHeader[], [selected, byId]);
  // a collapsed thread root acts for its whole thread
  const actHeaders = useCallback(() => {
    const out: MsgHeader[] = [];
    for (const h of selHeaders) {
      const row = rows.find((r) => r.m.id === h.id);
      if (row?.root && row.collapsed) out.push(...msgs.filter((m) => m.threadId === h.threadId));
      else out.push(h);
    }
    return out;
  }, [selHeaders, rows, msgs]);

  const single = selHeaders.length === 1 ? selHeaders[0] : null;
  // phones: one screen at a time (folders, the list, one email); the phone's Back goes back
  const phone = usePhone();
  const [phonePane, setPhonePaneState] = useState<"folders" | "list" | "message">("list");
  const [searching, setSearching] = useState(false);
  const [query, setQuery] = useState("");
  const startSearch = () => { if (searching) return; window.history.pushState({ tamurtPane: "search" }, ""); setSearching(true); };
  // long-press a row to pick several (Gmail's selection mode)
  const [picking, setPicking] = useState(false);
  const [accountsOpen, setAccountsOpen] = useState(false);
  const setPhonePane = (p: "folders" | "list" | "message") => {
    if (p !== "list") window.history.pushState({ tamurtPane: p }, "");
    setPhonePaneState(p);
  };
  const startPicking = (id: number) => {
    if (!picking) window.history.pushState({ tamurtPane: "pick" }, "");
    setPicking(true);
    setSelected(new Set([id]));
  };
  // one step at a time: an opened email first, then the search
  const phoneAt = useRef("");
  phoneAt.current = phonePane !== "list" || picking ? "open" : searching ? "search" : "";
  useEffect(() => {
    if (!phone) return;
    const back = () => {
      if (phoneAt.current !== "search") { setPhonePaneState("list"); setPicking(false); setFound(null); return; }
      setSearching(false); setQuery("");
    };
    window.addEventListener("popstate", back);
    return () => window.removeEventListener("popstate", back);
  }, [phone]);
  useEffect(() => { if (picking && selected.size === 0) { setPicking(false); window.history.back(); } }, [picking, selected.size]);
  const phoneRef = useRef<HTMLDivElement>(null);
  const barAway = useScrollingDown(phoneRef, ".msg-list", `${folderKey}|${phone}`);
  const refreshNow = useCallback(() => app.getNewMail(null), [app]);

  useEffect(() => {
    if (!active) return;
    current.headers = actHeaders();
    current.folderIds = folderIds;
  }, [active, actHeaders, folderIdsKey]);

  // mark as read when shown
  useEffect(() => {
    if (readTimer.current) window.clearTimeout(readTimer.current);
    if (!single || single.read || !showMsgPane) return;
    const mode = app.setting<string>("read.markRead");
    if (mode === "never") return;
    const delay = mode === "delay" ? app.setting<number>("read.markReadDelay") * 1000 : 0;
    readTimer.current = window.setTimeout(() => { api.setFlag([single.id], "read", true).then(() => app.invalidate()); }, delay);
  }, [single?.id, showMsgPane]);

  const selectRow = (id: number, e?: { ctrlKey?: boolean; shiftKey?: boolean; metaKey?: boolean }) => {
    if (e?.shiftKey && anchor != null) {
      const ids = rows.map((r) => r.m.id);
      const a = ids.indexOf(anchor), b = ids.indexOf(id);
      if (a >= 0 && b >= 0) {
        setSelected(new Set(ids.slice(Math.min(a, b), Math.max(a, b) + 1)));
        setFocusId(id);
        return;
      }
    }
    if (e?.ctrlKey || e?.metaKey) {
      setSelected((s) => { const n = new Set(s); if (n.has(id)) n.delete(id); else n.add(id); return n; });
    } else setSelected(new Set([id]));
    setFocusId(id);
    setAnchor(id);
  };

  const openRow = (r: Row) => {
    const f = app.folders.find((x) => x.id === r.m.folderId);
    if (f?.role === "drafts" || f?.role === "outbox") { actions.openDraft(r.m.id); return; }
    if (f?.role === "templates") { actions.editAsNew(r.m.id); return; }
    if (app.setting("read.openIn") === "window" && !phone) actions.openInWindow(r.m); else actions.openInTab(r.m);
  };

  const quick = useQuickSteps();
  const blocker = useBlock();
  const noteOn = (m: MsgHeader) => { if (!showMsgPane && !phone) app.setSetting("view.messagePane", true); setTimeout(() => editNote(m.id), selected.has(m.id) ? 0 : 250); };
  const blockItem = (m: MsgHeader): MenuItem => blocker.isBlocked(m.fromAddr)
    ? { label: `Unblock ${m.fromAddr}`, onClick: () => blocker.rulesFor(m.fromAddr).forEach((a) => blocker.unblock(a)) }
    : { label: `Block ${m.fromAddr}`, shortcut: "Shift+B", onClick: () => blocker.block(m.fromAddr) };

  const toggleThread = (r: Row) => setCollapsed((c) => { const n = new Set(c); if (n.has(r.m.threadId)) n.delete(r.m.threadId); else n.add(r.m.threadId); return n; });

  const ctxMenu = (r: Row, e: React.MouseEvent) => {
    e.preventDefault();
    if (!selected.has(r.m.id)) selectRow(r.m.id);
    const hs = selected.has(r.m.id) ? actHeaders() : [r.m];
    const m = r.m;
    showMenu(e.clientX, e.clientY, [
      { label: "Open in New Tab", onClick: () => actions.openInTab(m), shortcut: "Enter" },
      ...(isAndroid ? [] : [{ label: "Open in New Window", onClick: () => actions.openInWindow(m), shortcut: "Shift+Enter" }]),
      { separator: true },
      { label: "Reply", onClick: () => actions.reply(m.id), shortcut: "Ctrl+R" },
      { label: "Reply All", onClick: () => actions.reply(m.id, "all"), shortcut: "Ctrl+Shift+R" },
      { label: "Forward", onClick: () => actions.forward(m.id), shortcut: "Ctrl+L" },
      { label: "Forward As", submenu: [{ label: "Inline", onClick: () => actions.forward(m.id, "inline") }, { label: "Attachment", onClick: () => actions.forward(m.id, "attachment") }] },
      { label: "Edit As New Message", onClick: () => actions.editAsNew(m.id), shortcut: "Ctrl+E" },
      { separator: true },
      { label: "Snooze", shortcut: "Z", submenu: () => snoozer.menu(hs) },
      { label: m.pinned ? "Unpin" : "Pin to Top", onClick: () => actions.pin(hs, !m.pinned), shortcut: "I" },
      { label: m.muted ? "Unmute Conversation" : "Mute Conversation", onClick: () => actions.mute(hs, !m.muted), shortcut: "Shift+M" },
      { label: "Note...", onClick: () => noteOn(m), shortcut: "E" },
      { label: "Quick Steps", submenu: () => quick.menu(hs) },
      blockItem(m),
      ...(m.unsub ? [{ label: "Unsubscribe", onClick: () => unsubscribe(m.id, m.fromName || m.fromAddr) }] : []),
      { label: "Tag", submenu: () => [
        { label: "Remove All Tags", onClick: () => actions.tag(hs, null, "clear"), shortcut: "0" },
        { separator: true },
        ...app.tags.map((t, i) => ({ label: t.name, color: t.color, checked: hs.every((h) => h.tags.includes(t.key)), shortcut: i < 9 ? String(i + 1) : undefined, onClick: () => actions.tag(hs, t.key) })),
        { separator: true },
        { label: "Manage Tags...", onClick: () => app.openTab({ id: "settings", kind: "settings", title: "Settings", params: { section: "general", anchor: "tags" } }) },
      ] },
      { label: "Mark", submenu: [
        { label: "As Read", onClick: () => actions.read(hs, true), shortcut: "M" },
        { label: "As Unread", onClick: () => actions.read(hs, false), shortcut: "M" },
        { label: "Thread As Read", onClick: () => actions.read(msgs.filter((x) => x.threadId === m.threadId), true), shortcut: "R" },
        { label: "Folder As Read", onClick: async () => { await api.markFolderRead(folderIds); app.invalidate(); }, shortcut: "Shift+C" },
        { separator: true },
        { label: "As Starred", checked: m.starred, onClick: () => actions.star(hs), shortcut: "S" },
        { label: "As Junk", onClick: () => actions.junk(hs, true), shortcut: "J" },
        { label: "As Not Junk", onClick: () => actions.junk(hs, false), shortcut: "Shift+J" },
        { separator: true },
        { label: "Priority: High", onClick: () => actions.priority(hs, 2) },
        { label: "Priority: Normal", onClick: () => actions.priority(hs, 3) },
        { label: "Priority: Low", onClick: () => actions.priority(hs, 4) },
      ] },
      { separator: true },
      { label: "Archive", onClick: () => actions.archive(hs), shortcut: "A" },
      { label: "Move To", submenu: () => folderMenuItems(app, (fid) => actions.move(hs, fid)) },
      { label: "Copy To", submenu: () => folderMenuItems(app, (fid) => actions.move(hs, fid, true)) },
      { label: "Delete", onClick: () => actions.del(hs), shortcut: "Del" },
      { separator: true },
      { label: "Create Filter From Message...", onClick: () => actions.createFilterFrom(m) },
      { label: "Save As...", onClick: () => actions.saveAs(m), shortcut: "Ctrl+S" },
      { label: "Save as PDF", onClick: () => actions.savePdf(m), shortcut: "Ctrl+Shift+P" },
      { label: "Print...", onClick: () => actions.print(m), shortcut: "Ctrl+P" },
      { label: "View Source", onClick: () => actions.viewSource(m), shortcut: "Ctrl+U" },
    ]);
  };

  const move = (delta: number, pred?: (r: Row) => boolean, extend = false) => {
    if (!rows.length) return;
    const i = rows.findIndex((r) => r.m.id === focusId);
    let j = i;
    for (;;) {
      j = j < 0 ? (delta > 0 ? 0 : rows.length - 1) : j + delta;
      if (j < 0 || j >= rows.length) { if (pred) app.setStatus("No more messages"); return; }
      if (!pred || pred(rows[j])) break;
    }
    selectRow(rows[j].m.id, extend ? { shiftKey: true } : undefined);
  };

  // keyboard shortcuts for the mail view
  useEffect(() => {
    if (!active) return;
    const k = (e: KeyboardEvent) => {
      if (isTyping(e) || document.querySelector('.modal-backdrop:not([style*="pointer-events: none"])') || document.querySelector(".compose-win:not(.minimized)")) return;
      const key = e.key;
      const ctrl = e.ctrlKey || e.metaKey;
      const hs = actHeaders();
      const one = single;
      const handled = () => { e.preventDefault(); e.stopPropagation(); };
      if (ctrl && e.shiftKey && key.toLowerCase() === "k") { setQf((q) => ({ ...q, open: true })); handled(); return; }
      if (ctrl && e.shiftKey && key.toLowerCase() === "r" && one) { actions.reply(one.id, "all"); handled(); return; }
      if (ctrl && !e.shiftKey && key.toLowerCase() === "r" && one) { actions.reply(one.id); handled(); return; }
      if (ctrl && key.toLowerCase() === "l" && one) { actions.forward(one.id); handled(); return; }
      if (ctrl && key.toLowerCase() === "e" && one) { actions.editAsNew(one.id); handled(); return; }
      if (ctrl && key.toLowerCase() === "u" && one) { actions.viewSource(one); handled(); return; }
      if (ctrl && e.shiftKey && key.toLowerCase() === "p" && one) { actions.savePdf(one); handled(); return; }
      if (ctrl && key.toLowerCase() === "p" && one) { actions.print(one); handled(); return; }
      if (ctrl && key.toLowerCase() === "s" && one) { actions.saveAs(one); handled(); return; }
      if (ctrl && key.toLowerCase() === "a") { setSelected(new Set(rows.map((r) => r.m.id))); handled(); return; }
      if (ctrl && e.shiftKey && /^Digit[1-9]$/.test(e.code)) { const q = quick.list[Number(e.code[5]) - 1]; if (q) { quick.run(q.data, hs); handled(); } return; }
      if (ctrl || e.altKey) return;
      switch (key) {
        case "ArrowDown": move(1, undefined, e.shiftKey); break;
        case "ArrowUp": move(-1, undefined, e.shiftKey); break;
        case "Home": if (rows[0]) selectRow(rows[0].m.id); break;
        case "End": if (rows.length) selectRow(rows[rows.length - 1].m.id); break;
        case "Enter": if (one && e.shiftKey && !isAndroid) actions.openInWindow(one); else if (one) { const r = rows.find((x) => x.m.id === one.id); if (r) openRow(r); } break;
        case "Delete": actions.del(hs, e.shiftKey); break;
        case "ArrowRight": { const r = rows.find((x) => x.m.id === focusId); if (r?.root && r.collapsed) toggleThread(r); else return; break; }
        case "ArrowLeft": { const r = rows.find((x) => x.m.id === focusId); if (r?.root && !r.collapsed) toggleThread(r); else return; break; }
        case "*": expandAll(); break;
        case "\\": collapseAll(); break;
        case "F8": app.setSetting("view.messagePane", !showMsgPane); break;
        default: {
          const lk = key.toLowerCase();
          if (lk === "a" && !e.shiftKey) actions.archive(hs);
          else if (lk === "j") actions.junk(hs, !e.shiftKey);
          else if (lk === "s") actions.star(hs);
          else if (lk === "z" && hs.length) showMenu(Math.round(window.innerWidth / 2) - 100, Math.round(window.innerHeight / 3), snoozer.menu(hs));
          else if (lk === "m" && e.shiftKey) actions.mute(hs);
          else if (lk === "m") actions.read(hs);
          else if (lk === "i") actions.pin(hs);
          else if (lk === "e" && one) noteOn(one);
          else if (lk === "b" && e.shiftKey && one) blocker.block(one.fromAddr);
          else if (lk === "r" && one) actions.read(msgs.filter((x) => x.threadId === one.threadId), true);
          else if (lk === "c" && e.shiftKey) { api.markFolderRead(folderIds).then(() => app.invalidate()); }
          else if (lk === "f") move(1);
          else if (lk === "b") move(-1);
          else if (lk === "n") move(1, (r) => !r.m.read || (r.collapsed && r.unreadInThread > 0));
          else if (lk === "p") move(-1, (r) => !r.m.read);
          else if (lk === "t") move(1, (r) => r.depth === 0 && r.unreadInThread > 0 && r.m.id !== focusId);
          else if (/^[0-9]$/.test(key)) {
            const n = Number(key);
            if (n === 0) actions.tag(hs, null, "clear");
            else if (app.tags[n - 1]) actions.tag(hs, app.tags[n - 1].key);
          } else return;
        }
      }
      handled();
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  });

  // the email opened from the phone's search follows changes too (read, star, pin)
  useEffect(() => { if (found) api.message(found.id).then((m) => setFound((f) => (f && f.id === m.id ? m : f))).catch(() => {}); }, [app.dataVersion]);
  // keep selection valid
  useEffect(() => {
    setSelected((s) => {
      const n = new Set([...s].filter((id) => byId.has(id)));
      return n.size === s.size ? s : n;
    });
  }, [msgs]);

  // restore the message that was selected last time (first start: the newest one)
  const restored = useRef(false);
  useEffect(() => {
    if (restored.current || tabId !== "mail" || !rows.length) return;
    restored.current = true;
    const last = app.setting<number | undefined>("view.lastMessage");
    const target = rows.find((r) => r.m.id === last) || (last === undefined ? rows[0] : undefined);
    if (target) { setSelected(new Set([target.m.id])); setFocusId(target.m.id); setAnchor(target.m.id); }
  }, [rows]);
  useEffect(() => {
    if (tabId === "mail" && single && restored.current) app.setSetting("view.lastMessage", single.id);
  }, [single?.id]);

  const dragSplit = (kind: "folder" | "listH" | "listW", e: React.MouseEvent) => {
    e.preventDefault();
    const container = (e.currentTarget.parentElement as HTMLElement).getBoundingClientRect();
    const move = (ev: MouseEvent) => {
      if (kind === "folder") app.setSetting("view.folderPaneWidth", Math.min(480, Math.max(170, ev.clientX - container.left)));
      if (kind === "listH") app.setSetting("view.listHeight", Math.min(80, Math.max(18, ((ev.clientY - container.top) / container.height) * 100)));
      if (kind === "listW") app.setSetting("view.listWidth", Math.min(75, Math.max(25, ((ev.clientX - container.left) / container.width) * 100)));
    };
    const up = () => { window.removeEventListener("mousemove", move); window.removeEventListener("mouseup", up); document.body.classList.remove("resizing"); };
    document.body.classList.add("resizing");
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  const title = folderKeyLabel(folderKey, app.folders);
  const acc = folder ? app.accountOf(folder.accountId) : null;
  const total = msgs.length;
  const unread = msgs.filter((m) => !m.read).length;
  const hs = selHeaders;
  // the status bar shows the counts of the folder on screen, like Thunderbird
  useEffect(() => {
    if (!active) return;
    window.dispatchEvent(new CustomEvent("tamurt-folder-counts", { detail: { name: folderKeyLabel(folderKey, app.folders), unread, total } }));
  }, [active, unread, total, folderKey, app.folders]);

  const viewMenu = (): MenuItem[] => [
    { header: true, label: "Message list" },
    { label: "Table View", checked: listMode === "table", radio: true, onClick: () => app.setSetting("view.listMode", "table") },
    { label: "Cards View", checked: listMode === "cards", radio: true, onClick: () => app.setSetting("view.listMode", "cards") },
    { separator: true },
    { label: "Threaded", checked: threaded, radio: true, onClick: () => app.setSetting("view.threaded", true) },
    { label: "Unthreaded", checked: !threaded, radio: true, onClick: () => app.setSetting("view.threaded", false) },
    { separator: true },
    { label: "Show", submenu: [
      { label: "All Messages", checked: threadsView === "all", radio: true, onClick: () => app.setSetting("view.threadsFilter", "all") },
      { label: "Unread Messages", checked: threadsView === "unread", radio: true, onClick: () => app.setSetting("view.threadsFilter", "unread") },
      { label: "Threads with Unread", checked: threadsView === "unreadThreads", radio: true, onClick: () => app.setSetting("view.threadsFilter", "unreadThreads") },
    ] },
    { label: "Sort by", submenu: [
      ...[["date", "Date"], ["received", "Received"], ["subject", "Subject"], ["from", "From"], ["correspondent", "Correspondents"], ["size", "Size"], ["starred", "Star"], ["unread", "Read status"], ["tags", "Tags"], ["priority", "Priority"], ["attachment", "Attachments"]].map(([k, l]) => ({ label: l, checked: sortKey === k, radio: true, onClick: () => app.setSetting("view.sortKey", k) })),
      { separator: true },
      { label: "Ascending", checked: sortDir === "asc", radio: true, onClick: () => app.setSetting("view.sortDir", "asc") },
      { label: "Descending", checked: sortDir === "desc", radio: true, onClick: () => app.setSetting("view.sortDir", "desc") },
    ] },
    { separator: true },
    { label: "Inbox tabs (Primary, Promotions, Social…)", checked: app.setting<boolean>("view.inboxTabs") !== false, onClick: () => app.setSetting("view.inboxTabs", app.setting<boolean>("view.inboxTabs") === false) },
    { separator: true },
    { label: "Expand All Threads", shortcut: "*", onClick: expandAll },
    { label: "Collapse All Threads", shortcut: "\\", onClick: collapseAll },
  ];

  const list = (
    <div className="thread-pane">
      <div className="thread-head">
        <div className="thread-title">
          <span className="thread-folder">{title}</span>
          {acc && <span className="muted small">{acc.name}</span>}
          <span className="thread-count-label">{total} message{total === 1 ? "" : "s"}{unread ? ` · ${unread} unread` : ""}</span>
        </div>
        <div className="thread-tools">
          {loading && <RefreshCw size={14} className="spin muted" />}
          <button className={"btn small" + (qf.open ? " on" : "")} onClick={() => setQf((q) => ({ ...q, open: !q.open }))} title="Quick Filter (Ctrl+Shift+K)"><Filter size={14} /> Quick Filter</button>
          <button className="icon-btn" title="Message list display options" onClick={(e) => menuAt(e.currentTarget, viewMenu())}><SlidersHorizontal size={16} /></button>
        </div>
      </div>
      {qf.open && <QuickFilterBar qf={qf} setQf={setQf} count={filtered.length} />}
      {(role === "trash" || role === "junk") && total > 0 && (
        <div className="folder-banner">
          {role === "trash" ? "Messages in the Trash can be restored by moving them to another folder." : "Messages here were marked as junk."}
          <button className="btn small" onClick={() => app.openDialog("confirm", { title: role === "trash" ? "Empty Trash" : "Empty Junk", text: `Permanently delete ${total} messages?`, okLabel: "Delete All", danger: true, onOk: async () => { for (const id of folderIds) await api.emptyFolder(id); app.invalidate(); } })}>{role === "trash" ? "Empty Trash" : "Delete All Junk"}</button>
        </div>
      )}
      {role === "outbox" && total > 0 && (
        <div className="folder-banner">{total} unsent message{total === 1 ? "" : "s"} waiting.
          <button className="btn small" onClick={async () => { const r = await api.sendOutbox(); r.errors.forEach((x) => app.toast(x, "error")); if (r.sent) app.toast(`${r.sent} message(s) sent`, "ok"); app.invalidate(); }}>Send Unsent Messages</button>
        </div>
      )}
      <MessageList
        rows={rows} selected={selected} focusId={focusId} folder={folder} sentLike={sentLike} mode={listMode}
        onRowClick={(r, e) => {
          if (phone && picking) { selectRow(r.m.id, { ctrlKey: true }); return; }
          selectRow(r.m.id, e); if (phone && !e.ctrlKey && !e.shiftKey && !e.metaKey) setPhonePane("message");
        }} onRowDouble={openRow} onContext={ctxMenu} onToggleThread={toggleThread}
        phone={phone ? { title, picking, onArchive: (m) => actions.archive([m]), onLongPress: startPicking } : undefined}
        onStar={(m) => actions.star([m])} onRead={(m) => actions.read([m])} onJunk={(m) => actions.junk([m], !m.junk)}
        dragHeaders={actHeaders}
        listKey={`${folderKey}|${activeCat}`}
        categories={categories} category={activeCat} onCategory={(c) => { setCategory(c); setSelected(new Set()); }}
        onCheck={(id) => { selectRow(id, { ctrlKey: true }); }}
        onSelectAll={(all) => setSelected(all ? new Set(rows.map((r) => r.m.id)) : new Set())}
        onDelete={(m) => actions.del(selected.has(m.id) ? actHeaders() : [m])}
        emptyText={qf.text || qf.unread || qf.starred || qf.tags.length || qf.attachment || qf.contact ? "No messages match your filters." : "This folder is empty."}
      />
    </div>
  );

  const reader = !showMsgPane ? null : single ? (
    <MessageView id={single.id} />
  ) : hs.length > 1 ? (
    <MultiSummary headers={hs} onArchive={() => actions.archive(actHeaders())} onDelete={() => actions.del(actHeaders())} />
  ) : (
    <div className="msg-pane empty">
      <div className="empty-reader">
        <div className="empty-art" />
        <p>{total ? "Select a message to read it." : "Nothing here yet."}</p>
        {acc && acc.kind !== "local" && <p className="muted small">{acc.email}</p>}
      </div>
    </div>
  );

  const toolbar = (
    <div className="mail-toolbar">
      <div className="split-btn">
        <button className="tb-btn" onClick={() => app.getNewMail(null)} disabled={app.checking} title="Get new messages for all accounts (F5)"><Download size={16} className={app.checking ? "pulse" : ""} /> Get Messages</button>
        <button className="tb-btn split-arrow" onClick={(e) => menuAt(e.currentTarget, [
          { label: "Get All New Messages", onClick: () => app.getNewMail(null), shortcut: "Shift+F5" },
          { separator: true },
          ...app.accounts.filter((a) => a.kind !== "local").map((a) => ({ label: a.name, onClick: () => app.getNewMail(a.id) })),
        ])}><ChevronDown size={13} /></button>
      </div>
      <div className="split-btn">
        <button className="tb-btn" onClick={() => actions.newMessage(folder?.accountId)} title="Write a new message (Ctrl+N)"><Pencil size={16} /> Write</button>
        <button className="tb-btn split-arrow" title="Start from a template" onClick={async (e) => {
          const target = e.currentTarget;
          const tf = app.folders.filter((f) => f.role === "templates").map((f) => f.id);
          const list = tf.length ? await api.messages(tf) : [];
          menuAt(target, list.length
            ? [{ header: true, label: "New from template" }, ...list.slice(0, 30).map((t) => ({ label: t.subject || "(no subject)", onClick: () => actions.newFromTemplate(t.id) })),
               { separator: true }, { label: "Manage templates", onClick: () => selectFolder(`f:${tf[0]}`) }]
            : [{ header: true, label: "No templates yet" }, { label: "To make one, write an email and choose Save as Template.", disabled: true },
               { label: "Fields you can use: {{name}}, {{first name}}, {{date}}, {{my name}}", disabled: true }]);
        }}><ChevronDown size={13} /></button>
      </div>
      <span className="tb-sep" />
      <button className="tb-btn" disabled={!single} onClick={() => single && actions.reply(single.id)}><Reply size={16} /> Reply</button>
      <button className="tb-btn" disabled={!single} onClick={() => single && actions.reply(single.id, "all")}><ReplyAll size={16} /> Reply All</button>
      <button className="tb-btn" disabled={!single} onClick={() => single && actions.forward(single.id)}><Forward size={16} /> Forward</button>
      <span className="tb-sep" />
      <button className="tb-btn" disabled={!hs.length} onClick={() => actions.archive(actHeaders())}><Archive size={16} /> Archive</button>
      <button className="tb-btn" disabled={!hs.length} onClick={() => actions.junk(actHeaders(), !(hs[0]?.junk))}><Flame size={16} /> {hs[0]?.junk ? "Not Junk" : "Junk"}</button>
      <button className="tb-btn" disabled={!hs.length} onClick={() => actions.del(actHeaders())}><Trash2 size={16} /> Delete</button>
      <button className="tb-btn" disabled={!hs.length} onClick={(e) => menuAt(e.currentTarget, [
        { label: "Remove All Tags", onClick: () => actions.tag(actHeaders(), null, "clear"), shortcut: "0" },
        { separator: true },
        ...app.tags.map((t, i) => ({ label: t.name, color: t.color, checked: hs.length > 0 && hs.every((h) => h.tags.includes(t.key)), shortcut: i < 9 ? String(i + 1) : undefined, onClick: () => actions.tag(actHeaders(), t.key) })),
        { separator: true },
        { label: "New Tag...", onClick: () => app.openDialog("tagEdit", { applyTo: actHeaders() }) },
      ])}><TagIcon size={16} /> Tag <ChevronDown size={12} /></button>
      <button className="tb-btn" title="Several actions in one click (Ctrl+Shift+1 to 9)" onClick={(e) => menuAt(e.currentTarget, quick.menu(actHeaders()))}><Zap size={16} /> Quick Steps <ChevronDown size={12} /></button>
      <div className="tb-spacer" />
      <button className="tb-btn" onClick={(e) => menuAt(e.currentTarget, [
        { header: true, label: "Layout" },
        { label: "Classic View", checked: layout === "classic", radio: true, onClick: () => app.setSetting("view.layout", "classic") },
        { label: "Wide View", checked: layout === "wide", radio: true, onClick: () => app.setSetting("view.layout", "wide") },
        { label: "Vertical View", checked: layout === "vertical", radio: true, onClick: () => app.setSetting("view.layout", "vertical") },
        { separator: true },
        { label: "Folder Pane", checked: showFolderPane, onClick: () => app.setSetting("view.folderPane", !showFolderPane) },
        { label: "Message Pane", checked: showMsgPane, shortcut: "F8", onClick: () => app.setSetting("view.messagePane", !showMsgPane) },
        { separator: true },
        { label: "Message Filters...", onClick: () => app.openDialog("filters", { accountId: folder?.accountId }) },
        { label: "Run Filters on Folder", disabled: !folder, onClick: async () => { if (folder) { const n = await api.runFilters(folder.id, null); app.toast(`Filters matched ${n} message(s)`); app.invalidate(); } } },
      ])} title="View options"><MoreHorizontal size={16} /></button>
    </div>
  );

  let content: React.ReactNode;
  if (layout === "vertical") {
    content = (
      <div className="split-h">
        <div style={{ width: showMsgPane ? `${listW}%` : "100%" }} className="split-cell">{list}</div>
        {showMsgPane && <div className="splitter v" onMouseDown={(e) => dragSplit("listW", e)} />}
        {showMsgPane && <div className="split-cell grow">{reader}</div>}
      </div>
    );
  } else {
    content = (
      <div className="split-v">
        <div style={{ height: showMsgPane ? `${listH}%` : "100%" }} className="split-cell">{list}</div>
        {showMsgPane && <div className="splitter h" onMouseDown={(e) => dragSplit("listH", e)} />}
        {showMsgPane && <div className="split-cell grow">{reader}</div>}
      </div>
    );
  }

  if (phone) {
    const back = () => window.history.back();
    const picked = actHeaders();
    const anyUnread = picked.some((m) => !m.read);
    const me = folder ? app.accountOf(folder.accountId) : app.accounts.find((a) => a.kind !== "local");
    const mailAccounts = app.accounts.filter((a) => a.kind !== "local");
    const allUnread = app.folders.filter((f) => f.role === "inbox").reduce((n, f) => n + (f.unread || 0), 0);
    return (
      <div className="mail-tab phone" ref={phoneRef}>
        <motion.div className="m3-headwrap" animate={{ marginTop: barAway && !searching && !picking ? -76 : 0, opacity: barAway && !searching && !picking ? 0 : 1 }} transition={SPRING}>
          <AnimatePresence mode="popLayout" initial={false}>
            {picking ? (
              <motion.header key="pick" className="m3-topbar m3-pickbar" initial={{ y: -24, opacity: 0 }} animate={{ y: 0, opacity: 1 }} exit={{ y: -24, opacity: 0 }} transition={SPRING}>
                <button className="m3-icon" title="Stop selecting" onClick={() => setSelected(new Set())}><X size={22} /></button>
                <motion.h1 key={picked.length} className="m3-title" initial={{ y: 10, opacity: 0 }} animate={{ y: 0, opacity: 1 }} transition={SPRING}>{picked.length}</motion.h1>
                <span className="grow" />
                <button className="m3-icon" title="Archive" onClick={() => { actions.archive(picked); setSelected(new Set()); }}><Archive size={21} /></button>
                <button className="m3-icon" title="Delete" onClick={() => { actions.del(picked); setSelected(new Set()); }}><Trash2 size={21} /></button>
                <button className="m3-icon" title={anyUnread ? "Mark as read" : "Mark as unread"} onClick={() => { actions.read(picked); setSelected(new Set()); }}>{anyUnread ? <MailOpen size={21} /> : <Mail size={21} />}</button>
                <button className="m3-icon" title="More" onClick={(e) => menuAt(e.currentTarget, [
                  { label: "Select all", onClick: () => setSelected(new Set(rows.map((r) => r.m.id))) },
                  { label: "Star", onClick: () => { actions.star(picked); setSelected(new Set()); } },
                  { label: picked.some((m) => m.pinned) ? "Unpin" : "Pin to top", onClick: () => { actions.pin(picked); setSelected(new Set()); } },
                  { label: picked.some((m) => m.muted) ? "Unmute" : "Mute", onClick: () => { actions.mute(picked); setSelected(new Set()); } },
                  { label: "Quick steps", submenu: () => quick.menu(picked) },
                  { label: "Move to junk", onClick: () => { actions.junk(picked, true); setSelected(new Set()); } },
                ])}><MoreVertical size={21} /></button>
              </motion.header>
            ) : (
              <motion.div key="search" className="m3-headrow" initial={{ opacity: 0, scale: 0.97 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 0.97 }} transition={SPRING}>
                <div className={"m3-pill-search" + (searching ? " typing" : "")} onClick={startSearch}>
                  {searching
                    ? <button className="m3-icon" title="Close search" onClick={(e) => { e.stopPropagation(); window.history.back(); }}><ArrowLeft size={22} /></button>
                    : <button className="m3-icon" title="Folders" onClick={(e) => { e.stopPropagation(); setPhonePane("folders"); }}><MenuIcon size={22} /></button>}
                  {searching
                    ? <input autoFocus enterKeyHint="search" autoCapitalize="none" placeholder="Search all mail and files" value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") (e.target as HTMLElement).blur(); }} />
                    : <span className="m3-pill-text">Search in mail</span>}
                  {searching && query && <button className="m3-icon" title="Clear" onClick={(e) => { e.stopPropagation(); setQuery(""); }}><X size={20} /></button>}
                </div>
                <AnimatePresence initial={false}>
                  {!searching && (
                    <motion.button key="me" className="m3-me" title={folderKey.startsWith("u:") ? "All accounts" : me?.email || "Accounts"}
                      style={{ background: folderKey.startsWith("u:") ? "var(--m3-container-top)" : me ? accountColor(me.sortOrder, me.id) : "var(--accent)" }}
                      initial={{ scale: 0.5, opacity: 0 }} animate={{ scale: 1, opacity: 1 }} exit={{ scale: 0.5, opacity: 0 }} whileTap={{ scale: 0.9 }} transition={SPRING}
                      onClick={() => setAccountsOpen(true)}>
                      {folderKey.startsWith("u:") ? <Layers size={20} /> : initials(me?.fullName || me?.email || "T")}
                    </motion.button>
                  )}
                </AnimatePresence>
              </motion.div>
            )}
          </AnimatePresence>
        </motion.div>
        <div className="phone-body">
          {searching && <PhoneSearch text={query} setText={setQuery} onOpen={(m) => { setFound(m); setSelected(new Set([m.id])); setFocusId(m.id); setPhonePane("message"); }} />}
          <PullToRefresh busy={app.checking} result={/new message/.test(app.status) ? app.status.replace(/ received$/, "") : undefined} onRefresh={refreshNow}>{list}</PullToRefresh>
        </div>
        {!picking && !searching && <Fab icon={<Pencil size={22} />} label="Compose" small={barAway} title="Write a new message" onClick={() => actions.newMessage(folder?.accountId)} />}
        <AnimatePresence>
          {accountsOpen && (
            <>
              <motion.div key="scrim" className="m3-scrim on" onClick={() => setAccountsOpen(false)} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} />
              <motion.div key="sheet" className="m3-accounts" initial={{ y: "100%" }} animate={{ y: 0 }} exit={{ y: "100%" }} transition={SPRING}
                drag="y" dragConstraints={{ top: 0, bottom: 0 }} dragElastic={{ top: 0, bottom: 0.6 }} onDragEnd={(_, i) => { if (i.offset.y > 80 || i.velocity.y > 500) setAccountsOpen(false); }}>
                <div className="m3-handle" />
                <div className="m3-accounts-title">Accounts</div>
                {mailAccounts.length > 1 && (
                  <button className={"m3-acc-row" + (folderKey === "u:inbox" ? " on" : "")} onClick={() => { selectFolder("u:inbox"); setAccountsOpen(false); }}>
                    <span className="m3-acc-av all"><Layers size={20} /></span>
                    <span className="m3-acc-text"><b>All inboxes</b><small>{mailAccounts.length} accounts</small></span>
                    {allUnread > 0 && <span className="m3-acc-count">{allUnread}</span>}
                  </button>
                )}
                {mailAccounts.map((a) => {
                  const inbox = app.folders.find((f) => f.accountId === a.id && f.role === "inbox");
                  const on = !!inbox && folderKey === `f:${inbox.id}`;
                  return (
                    <button key={a.id} className={"m3-acc-row" + (on ? " on" : "")} onClick={() => { if (inbox) selectFolder(`f:${inbox.id}`); setAccountsOpen(false); }}>
                      <span className="m3-acc-av" style={{ background: accountColor(a.sortOrder, a.id) }}>{initials(a.fullName || a.email)}</span>
                      <span className="m3-acc-text"><b>{a.fullName || a.name}</b><small>{a.email}</small></span>
                      {(inbox?.unread || 0) > 0 && <span className="m3-acc-count">{inbox!.unread}</span>}
                    </button>
                  );
                })}
                <div className="m3-acc-sep" />
                <button className="m3-acc-row" onClick={() => { setAccountsOpen(false); app.openDialog("accountWizard"); }}>
                  <span className="m3-acc-av plain"><UserPlus size={20} /></span><span className="m3-acc-text"><b>Add another account</b></span>
                </button>
                <button className="m3-acc-row" onClick={() => { setAccountsOpen(false); app.openTab({ id: "accountSettings", kind: "accountSettings", title: "Account Settings", params: {} }); }}>
                  <span className="m3-acc-av plain"><UserCog size={20} /></span><span className="m3-acc-text"><b>Manage accounts</b></span>
                </button>
              </motion.div>
            </>
          )}
        </AnimatePresence>
        <Drawer open={phonePane === "folders"} onClose={back}>
          <div className="m3-drawer-head"><Logo size={30} /><span>Tamurt</span></div>
          <FolderPane current={folderKey} onSelect={(k) => { selectFolder(k); back(); }} />
          <div className="m3-drawer-more">
            {([["addressbook", "Contacts"], ["calendar", "Calendar"], ["tasks", "Tasks"], ["files", "Files"], ["snoozed", "Snoozed"], ["subscriptions", "Newsletters"], ["space", "Free up space"], ["settings", "Settings"]] as const)
              .filter(([k]) => !(app.setting<string[]>("phone.tabs") || []).includes(k))
              .map(([k, l]) => <button key={k} className="m3-row" onClick={() => { back(); app.openTab({ id: k, kind: k, title: l }); }}><span className="m3-row-text"><span className="m3-row-title">{l}</span></span></button>)}
          </div>
        </Drawer>
        <Sheet show={phonePane === "message" && !!single} id={single?.id ?? 0}>
          {single && (
            <>
              <PhoneTopBar
                title=""
                onBack={back}
                actions={<>
                  <button className="m3-icon" title="Archive" onClick={() => { actions.archive([single]); back(); }}><Archive size={21} /></button>
                  <button className="m3-icon" title="Delete" onClick={() => { actions.del([single]); back(); }}><Trash2 size={21} /></button>
                  <button className="m3-icon" title={single.read ? "Mark as unread" : "Mark as read"} onClick={() => { actions.read([single]); if (single.read) back(); }}><Mail size={21} /></button>
                  <button className="m3-icon" title="More" onClick={(e) => menuAt(e.currentTarget, [
                    { label: single.starred ? "Remove star" : "Star", onClick: () => actions.star([single]) },
                    { label: single.junk ? "Not junk" : "Junk", onClick: () => { actions.junk([single], !single.junk); back(); } },
                    { label: single.pinned ? "Unpin" : "Pin to top", onClick: () => actions.pin([single]) },
                    { label: single.muted ? "Unmute" : "Mute", onClick: () => actions.mute([single]) },
                    { label: "Note", onClick: () => editNote(single.id) },
                    { label: `Emails and files with ${single.fromName || single.fromAddr}`, onClick: () => actions.person(single.fromAddr, single.fromName) },
                    { label: "Snooze", submenu: () => snoozer.menu([single]) },
                    { label: "Quick steps", submenu: () => quick.menu([single]) },
                    blockItem(single),
                    { label: "Forward as attachment", onClick: () => actions.forward(single.id, "attachment") },
                    { label: "Print or save as PDF", onClick: () => actions.savePdf(single) },
                  ])}><MoreVertical size={21} /></button>
                </>}
              />
              <div className="phone-body m3-reader"><MessageView id={single.id} /></div>
              <motion.div className="m3-replybar" initial={{ y: 80, opacity: 0 }} animate={{ y: 0, opacity: 1 }} transition={{ ...SPRING, delay: 0.12 }}>
                <button className="m3-reply" onClick={() => actions.reply(single.id)}><Reply size={18} /> Reply</button>
                <button className="m3-reply" onClick={() => actions.reply(single.id, "all")}><ReplyAll size={18} /> Reply all</button>
                <button className="m3-reply" onClick={() => actions.forward(single.id)}><Forward size={18} /> Forward</button>
              </motion.div>
            </>
          )}
        </Sheet>
      </div>
    );
  }

  return (
    <div className="mail-tab">
      {toolbar}
      {layout === "wide" ? (
        <div className="split-v grow">
          <div className="split-h" style={{ height: showMsgPane ? `${listH}%` : "100%" }}>
            {showFolderPane && <div style={{ width: folderW }} className="split-cell">
              <FolderPane current={folderKey} onSelect={selectFolder} />
            </div>}
            {showFolderPane && <div className="splitter v" onMouseDown={(e) => dragSplit("folder", e)} />}
            <div className="split-cell grow">{list}</div>
          </div>
          {showMsgPane && <div className="splitter h" onMouseDown={(e) => dragSplit("listH", e)} />}
          {showMsgPane && <div className="split-cell grow">{reader}</div>}
        </div>
      ) : (
        <div className="split-h grow">
          {showFolderPane && <div style={{ width: folderW }} className="split-cell">
            <FolderPane current={folderKey} onSelect={selectFolder} />
          </div>}
          {showFolderPane && <div className="splitter v" onMouseDown={(e) => dragSplit("folder", e)} />}
          <div className="split-cell grow">{content}</div>
        </div>
      )}
    </div>
  );
}
