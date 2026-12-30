import { LEVEL, useBack } from "../../back";
import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Archive, ArrowLeft, Forward, Mail, MailOpen, Menu as MenuIcon, Pencil, Reply, ReplyAll, Trash2, MoreVertical, MoreHorizontal, X, Layers, UserPlus, UserCog, Settings as Gear, Flame, Send } from "lucide-react";
import { isAndroid, accountColor, initials, usePhone, useWide } from "../../util";
import { LateMailCard } from "../Background";
import { Drawer, EmptyState, EnvelopeArt, Fab, PhoneTopBar, PullToRefresh, Sheet, SPRING, useScrollingDown } from "../Phone";
import { AnimatePresence, motion } from "motion/react";
import { Logo } from "../Logo";
import { api, MsgHeader } from "../../api";
import { useApp } from "../../store";
import { current, useMailActions } from "../../mailActions";
import { useWaitLabel, useSnooze, useUnsubscribe, useWaiting } from "../Productivity";
import { FolderPane, folderIdsForKey, folderKeyLabel, NewMessage } from "./FolderPane";
import { ActionBar, folderMenuItems } from "./ActionBar";
import { hit } from "../../shortcuts";
import { buildRows, emptyQF, MessageList, QuickFilter, QuickFilterBar, Row } from "./MessageList";
import { PhoneSearch } from "../Search";
import { editNote, useBlock, useQuickSteps } from "../Everyday";
import { MessageView, MultiSummary } from "./MessageView";
import { MenuItem, menuAt, showMenu } from "../Menu";

function isTyping(e: KeyboardEvent) {
  const t = e.target as HTMLElement;
  return !!t?.closest?.("input, textarea, select, [contenteditable=true], [contenteditable='']");
}

/** One line, two lines, or two lines and a preview: how much of each email the list shows. */
export function useDensity() {
  const app = useApp();
  return [app.setting<string>("app.density"), (v: string) => { app.setSetting("app.density", v); app.setSetting("view.previewLines", v === "relaxed" ? 2 : 0); }] as const;
}
/** What a folder like the Trash is about, above its emails, with the one thing to do there. */
function FolderBanner({ icon, title, text, children }: { icon: React.ReactNode; title: string; text: string; children: React.ReactNode }) {
  return <div className="folder-banner"><span className="fb-ic">{icon}</span><span className="fb-words"><b>{title}</b><small>{text}</small></span>{children}</div>;
}

export const DENSITIES: [string, string][] = [["compact", "Compact"], ["normal", "Normal"], ["relaxed", "Roomy"]];

export function MailTab({ tabId, active, params }: { tabId: string; active: boolean; params?: any }) {
  const app = useApp();
  const actions = useMailActions();
  const snoozer = useSnooze();
  const waitLabel = useWaitLabel();
  const waiting = useWaiting(active);
  const unsubscribe = useUnsubscribe();
  const firstInbox = app.folders.find((f) => f.role === "inbox");
  const [folderKey, setFolderKey] = useState<string>(() => {
    const last = params?.folderKey || app.setting<string>("view.lastFolder") || "";
    // a phone starts with new mail, wherever it was left (Spam, a search through old folders)
    const inbox = last === "u:inbox" || app.folders.some((f) => f.role === "inbox" && last === `f:${f.id}`);
    if (last && (inbox || params?.folderKey || !isAndroid)) return last;
    return isAndroid && app.folders.filter((f) => f.role === "inbox").length > 1 ? "u:inbox" : firstInbox ? `f:${firstInbox.id}` : "";
  });
  const [msgs, setMsgs] = useState<MsgHeader[]>([]);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [focusId, setFocusId] = useState<number | null>(null);
  const [anchor, setAnchor] = useState<number | null>(null);
  // ids of conversations the user opened or closed against the default
  const [collapsed, setCollapsed] = useState<Set<number>>(new Set());
  const [qf, setQf] = useState<QuickFilter>(emptyQF);
  const [contacts, setContacts] = useState<Set<string>>(new Set());
  const readTimer = useRef<number | null>(null);

  const layout = app.setting<string>("view.layout");
  const listMode = app.setting<string>("view.listMode");
  const collapsedByDefault = listMode === "cards" && app.setting<boolean>("view.collapseThreads") !== false;
  const expandAll = () => setCollapsed(collapsedByDefault ? new Set(msgs.map((m) => m.threadId)) : new Set());
  const collapseAll = () => setCollapsed(collapsedByDefault ? new Set() : new Set(msgs.map((m) => m.threadId)));
  const threaded = app.setting<boolean>("view.threaded");
  const newestFirst = app.setting<boolean>("view.newestFirst") !== false;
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
    // like Gmail, a conversation also shows your own replies (they stay in Sent)
    (withSent ? api.conversations(folderIds) : api.messages(folderIds)).then((list) => {
      if (!alive) return;
      const own = new Set(folderIds);
      setMsgs(list.filter((m) => own.has(m.folderId)));
      setExtras(list.filter((m) => !own.has(m.folderId)));
    }).catch(() => {});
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
    threaded, sortKey, sortDir, collapsed, collapsedByDefault, me, newestFirst,
    unreadThreadsOnly: threadsView === "unreadThreads",
    ctx: { sentLike, folderName: app.folderName, accountName: (id) => app.accountOf(id)?.name || "" },
  }).filter((r) => threadsView !== "unread" || !r.m.read), [listed, me, newestFirst, threaded, sortKey, sortDir, collapsed, collapsedByDefault, sentLike, threadsView, app.folderName, app.accountOf]);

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
  // the other emails of the open one's conversation, for the reading page
  const others = useMemo(() => {
    if (!single || !threaded) return [];
    const seen = new Set([single.messageId]);
    return [...msgs, ...extras].filter((m) => m.threadId === single.threadId && m.id !== single.id && !seen.has(m.messageId) && !!seen.add(m.messageId)).sort((a, b) => (newestFirst ? b.date - a.date : a.date - b.date));
  }, [single, msgs, extras, threaded, newestFirst]);
  const openOther = (id: number) => { setSelected(new Set([id])); setFocusId(id); };
  // phones: one screen at a time (folders, the list, one email); the phone's Back goes back
  const phone = usePhone();
  const wide = useWide();
  const [phonePane, setPhonePaneState] = useState<"folders" | "list" | "message">("list");
  const [searching, setSearching] = useState(false);
  const [query, setQuery] = useState("");
  const startSearch = () => setSearching(true);
  const endSearch = () => { setSearching(false); setQuery(""); };
  // long-press a row to pick several (Gmail's selection mode)
  const [picking, setPicking] = useState(false);
  const [accountsOpen, setAccountsOpen] = useState(false);
  const setPhonePane = setPhonePaneState;
  // side by side the email stays open, also when the tablet is turned to a narrow screen afterwards
  const toList = () => { if (wide) { setPhonePaneState("message"); return; } setPhonePaneState("list"); setFound(null); };
  const startPicking = (id: number) => {
    setPicking(true);
    setSelected(new Set([id]));
  };
  // Back closes one thing at a time: an opened email first, then the search
  useBack(phone && active && searching, endSearch, LEVEL.pane);
  useBack(phone && active && (wide ? phonePane === "folders" : phonePane !== "list"), toList, LEVEL.pane);
  // the button on top of a tablet's bar
  useEffect(() => {
    const open = () => setPhonePaneState("folders");
    window.addEventListener("tamurt-folders", open);
    return () => window.removeEventListener("tamurt-folders", open);
  }, []);
  // from a widget or a shortcut: the search, or every Inbox (the widget counts them all)
  const asked = useRef<(what: string) => void>(() => {});
  asked.current = (what) => {
    setPhonePaneState("list"); setFound(null); setSelected(new Set());
    if (what === "search") { startSearch(); return; }
    endSearch();
    const inboxes = app.folders.filter((f) => f.role === "inbox");
    if (inboxes.length) selectFolder(inboxes.length > 1 ? "u:inbox" : `f:${inboxes[0].id}`);
  };
  useEffect(() => {
    if (tabId !== "mail") return;
    const go = (e: Event) => asked.current((e as CustomEvent).detail);
    window.addEventListener("tamurt-mail", go);
    return () => window.removeEventListener("tamurt-mail", go);
  }, []);
  useBack(phone && active && picking, () => setSelected(new Set()), LEVEL.pane);
  useBack(phone && accountsOpen, () => setAccountsOpen(false), LEVEL.panel);
  useEffect(() => { if (picking && selected.size === 0) setPicking(false); }, [picking, selected.size]);
  // a page opened from the side panel: the panel is closed when Mail is shown again
  useEffect(() => { if (!active && phonePane === "folders") setPhonePaneState("list"); }, [active]);
  const phoneRef = useRef<HTMLDivElement>(null);
  const barAway = useScrollingDown(phoneRef, ".msg-list", `${folderKey}|${phone}`) && !wide;
  const refreshNow = useCallback(() => app.getNewMail(null), [app]);

  useEffect(() => {
    if (!active) return;
    current.headers = actHeaders();
    current.folderIds = folderIds;
  }, [active, actHeaders, folderIdsKey]);

  // mark as read when shown
  useEffect(() => {
    if (readTimer.current) window.clearTimeout(readTimer.current);
    // not while another page is in front of it
    if (!active || !single || single.read || !showMsgPane) return;
    const mode = app.setting<string>("read.markRead");
    if (mode === "never") return;
    const delay = mode === "delay" ? app.setting<number>("read.markReadDelay") * 1000 : 0;
    readTimer.current = window.setTimeout(() => { api.setFlag([single.id], "read", true).then(() => app.invalidate()); }, delay);
  }, [single?.id, showMsgPane, active]);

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
  const mine = new Set([...app.accounts.map((a) => a.email.toLowerCase()), ...app.identities.map((i) => (i.data.email || "").toLowerCase())]);
  const noteOn = (m: MsgHeader) => { if (!showMsgPane && !phone) app.setSetting("view.messagePane", true); setTimeout(() => editNote(m.id), selected.has(m.id) ? 0 : 250); };
  const blockItem = (m: MsgHeader): MenuItem[] => (mine.has(m.fromAddr.toLowerCase()) ? [] : [blocker.isBlocked(m.fromAddr)
    ? { label: `Unblock ${m.fromAddr}`, onClick: () => blocker.rulesFor(m.fromAddr).forEach((a) => blocker.unblock(a)) }
    : { label: `Block ${m.fromAddr}`, shortcut: "Shift+B", onClick: () => blocker.block(m.fromAddr) }]);

  const toggleThread = (r: Row) => setCollapsed((c) => { const n = new Set(c); if (n.has(r.m.threadId)) n.delete(r.m.threadId); else n.add(r.m.threadId); return n; });

  const tagItems = (hs: MsgHeader[]): MenuItem[] => [
    { label: "Remove All Tags", onClick: () => actions.tag(hs, null, "clear"), shortcut: "0" },
    { separator: true },
    ...app.tags.map((t, i) => ({ label: t.name, color: t.color, checked: hs.every((h) => h.tags.includes(t.key)), shortcut: i < 9 ? String(i + 1) : undefined, onClick: () => actions.tag(hs, t.key) })),
    { separator: true },
    { label: "Manage Tags...", onClick: () => app.openTab({ id: "settings", kind: "settings", title: "Settings", params: { section: "tags" } }) },
  ];

  const ctxMenu = (r: Row, e: React.MouseEvent) => {
    e.preventDefault();
    if (phone) return; // holding an email picks it (SwipeRow); its actions are in the bar on top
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
      ...(waitLabel(hs) ? [{ label: waitLabel(hs), submenu: () => waiting.menu(hs) }] : []),
      { label: m.pinned ? "Unpin" : "Pin to Top", onClick: () => actions.pin(hs, !m.pinned), shortcut: "I" },
      { label: m.muted ? "Unmute Conversation" : "Mute Conversation", onClick: () => actions.mute(hs, !m.muted), shortcut: "Shift+M" },
      { label: "Note...", onClick: () => noteOn(m), shortcut: "E" },
      { label: "Quick Steps", submenu: () => quick.menu(hs) },
      ...blockItem(m),
      ...(m.unsub ? [{ label: "Unsubscribe", onClick: () => unsubscribe(m.id, m.fromName || m.fromAddr) }] : []),
      { label: "Tag", submenu: () => tagItems(hs) },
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
      { label: "New rule from this email...", onClick: () => actions.createFilterFrom(m) },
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

  // what each shortcut does; the menus run the same actions by name
  const does: Record<string, () => void> = (() => {
    const hs = actHeaders(), one = single;
    const withOne = (f: (m: MsgHeader) => void) => () => { if (one) f(one); };
    return {
      quickFilter: () => setQf((q) => ({ ...q, open: true })),
      reply: withOne((m) => actions.reply(m.id)), replyAll: withOne((m) => actions.reply(m.id, "all")), forward: withOne((m) => actions.forward(m.id)), editAsNew: withOne((m) => actions.editAsNew(m.id)),
      source: withOne((m) => actions.viewSource(m)), pdf: withOne((m) => actions.savePdf(m)), print: withOne((m) => actions.print(m)), save: withOne((m) => actions.saveAs(m)),
      selectAll: () => setSelected(new Set(rows.map((r) => r.m.id))),
      openWindow: withOne((m) => (isAndroid ? undefined : actions.openInWindow(m))), open: withOne((m) => { const r = rows.find((x) => x.m.id === m.id); if (r) openRow(r); }),
      delete: () => actions.del(hs), deleteForever: () => actions.del(hs, true), expand: expandAll, collapse: collapseAll, pane: () => app.setSetting("view.messagePane", !showMsgPane),
      archive: () => actions.archive(hs), junk: () => actions.junk(hs, true), notJunk: () => actions.junk(hs, false), star: () => actions.star(hs), read: () => actions.read(hs), pin: () => actions.pin(hs), mute: () => actions.mute(hs),
      snooze: () => { if (hs.length) showMenu(Math.round(window.innerWidth / 2) - 100, Math.round(window.innerHeight / 3), snoozer.menu(hs)); },
      note: withOne(noteOn), block: withOne((m) => blocker.block(m.fromAddr)), untag: () => actions.tag(hs, null, "clear"),
      readThread: withOne((m) => actions.read(msgs.filter((x) => x.threadId === m.threadId), true)), readFolder: () => { api.markFolderRead(folderIds).then(() => app.invalidate()); },
      next: () => move(1), prev: () => move(-1), nextUnread: () => move(1, (r) => !r.m.read || (r.collapsed && r.unreadInThread > 0)), prevUnread: () => move(-1, (r) => !r.m.read),
      nextThread: () => move(1, (r) => r.depth === 0 && r.unreadInThread > 0 && r.m.id !== focusId),
    };
  })();
  useEffect(() => {
    if (!active) return;
    const k = (e: KeyboardEvent) => {
      if (isTyping(e) || document.querySelector('.modal-backdrop:not([style*="pointer-events: none"])') || document.querySelector(".compose-win:not(.minimized)")) return;
      const handled = () => { e.preventDefault(); e.stopPropagation(); };
      const ctrl = e.ctrlKey || e.metaKey, at = rows.find((x) => x.m.id === focusId);
      if (ctrl && e.shiftKey && /^Digit[1-9]$/.test(e.code)) { const q = quick.list[Number(e.code[5]) - 1]; if (q) { quick.run(q.data, actHeaders()); handled(); } return; }
      const act = hit(e, "Reading mail") || (hit(e, "General") === "quickFilter" ? "quickFilter" : "");
      if (act && does[act]) { does[act](); handled(); return; }
      if (ctrl || e.altKey) return;
      switch (e.key) {
        case "ArrowDown": move(1, undefined, e.shiftKey); break;
        case "ArrowUp": move(-1, undefined, e.shiftKey); break;
        case "Home": if (rows[0]) selectRow(rows[0].m.id); break;
        case "End": if (rows.length) selectRow(rows[rows.length - 1].m.id); break;
        case "ArrowRight": if (!at?.root || !at.collapsed) return; toggleThread(at); break;
        case "ArrowLeft": if (!at?.root || at.collapsed) return; toggleThread(at); break;
        default: { const tag = /^[1-9]$/.test(e.key) && app.tags[Number(e.key) - 1]; if (!tag) return; actions.tag(actHeaders(), tag.key); }
      }
      handled();
    };
    const named = (e: Event) => does[(e as CustomEvent).detail]?.();
    window.addEventListener("keydown", k);
    window.addEventListener("tamurt-do", named);
    return () => { window.removeEventListener("keydown", k); window.removeEventListener("tamurt-do", named); };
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
    // a phone begins with the list: an email nobody opened must not count as read
    if (phone && !wide) { restored.current = true; return; }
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
      if (kind === "folder") app.setSetting("view.folderPaneWidth", Math.min(480, Math.max(190, ev.clientX - container.left)));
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

  const setFolder = (on: boolean) => app.setSetting("view.folderPane", on);
  const viewMenu = (): MenuItem[] => [
    { label: "Select All", shortcut: "Ctrl+A", onClick: does.selectAll },
    { label: "Quick Filter", shortcut: "Ctrl+Shift+K", checked: qf.open, onClick: () => setQf((q) => ({ ...q, open: !q.open })) },
    { separator: true },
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
    { separator: true },
    { label: "Layout", submenu: [
      { label: "Email on the Right", checked: layout === "vertical", radio: true, onClick: () => app.setSetting("view.layout", "vertical") },
      { label: "Email Below", checked: layout === "classic", radio: true, onClick: () => app.setSetting("view.layout", "classic") },
      { label: "Email Below, Full Width", checked: layout === "wide", radio: true, onClick: () => app.setSetting("view.layout", "wide") },
      { separator: true },
      { label: "Folder Pane", checked: showFolderPane, onClick: () => setFolder(!showFolderPane) },
      { label: "Message Pane", checked: showMsgPane, shortcut: "F8", onClick: does.pane },
    ] },
    { label: "Rules...", onClick: () => app.openDialog("filters", { accountId: folder?.accountId }) },
    { label: "Run rules on this folder", disabled: !folder, onClick: async () => { if (folder) { const n = await api.runFilters(folder.id, null); app.toast(`${n} email${n === 1 ? "" : "s"} matched a rule`); app.invalidate(); } } },
  ];

  const allPicked = rows.length > 0 && rows.every((r) => selected.has(r.m.id));
  const roleOf = (m: MsgHeader | null) => (m && app.folders.find((f) => f.id === m.folderId)?.role) || "";
  const banner = total === 0 ? null : <>
      {(role === "trash" || role === "junk") && (
        <FolderBanner icon={role === "trash" ? <Trash2 size={17} /> : <Flame size={17} />} title={`${total.toLocaleString()} ${role === "trash" ? "deleted" : "junk"} email${total === 1 ? "" : "s"}`}
          text={role === "trash" ? "To keep one, move it to another folder." : "Not junk? Open it and choose Not Junk."}>
          <button className="btn small away" onClick={() => app.openDialog("confirm", { title: role === "trash" ? "Empty Trash" : "Empty Junk", text: `Permanently delete ${total === 1 ? "this email" : `these ${total.toLocaleString()} emails`}?`, okLabel: "Delete All", danger: true, onOk: async () => { for (const id of folderIds) await api.emptyFolder(id); app.invalidate(); } })}>{role === "trash" ? "Empty Trash" : "Delete All Junk"}</button>
        </FolderBanner>
      )}
      {role === "outbox" && (
        <FolderBanner icon={<Send size={16} />} title={`${total} email${total === 1 ? "" : "s"} not sent yet`} text="They go out as soon as there is a connection.">
          <button className="btn small primary" onClick={async () => { const r = await api.sendOutbox(); r.errors.forEach((x) => app.toast(x, "error")); if (r.sent) app.toast(`${r.sent} message(s) sent`, "ok"); app.invalidate(); }}>Send now</button>
        </FolderBanner>
      )}
  </>;
  const list = (
    <div className="thread-pane">
      {!phone && (
        <div className="list-head">
          {hs.length > 1 ? <>
            <input type="checkbox" className="sel-box" aria-label="Select all messages" title={allPicked ? "Clear selection" : "Select all"} checked={allPicked} ref={(el) => { if (el) el.indeterminate = !allPicked; }} onChange={() => (allPicked ? setSelected(new Set()) : does.selectAll())} />
            <span className="ol-selcount">{hs.length.toLocaleString()} selected</span>
            <button className="icon-btn" title="Clear selection" onClick={() => setSelected(new Set())}><X size={15} /></button>
          </> : <>
            <div className="list-title"><h1 className="ellipsis" title={acc ? `${title}, ${acc.name}` : title}>{title}</h1>
            <span className="list-unread" title={`${total.toLocaleString()} messages`}>{unread ? `${unread.toLocaleString()} unread` : total ? "All read" : ""}</span></div>
          </>}
          {hs.length > 1 && <span className="grow" />}
          <button className="icon-btn" title="Message list options" aria-label="Message list options" onClick={(e) => menuAt(e.currentTarget, viewMenu())}><MoreHorizontal size={18} /></button>
          {!showFolderPane && <NewMessage accountId={folder?.accountId} onManage={(id) => selectFolder(`f:${id}`)} />}
        </div>
      )}
      {!phone && !showMsgPane && hs.length > 0 && <ActionBar targets={actHeaders()} single={single} role={roleOf(single)} />}
      {qf.open && <QuickFilterBar qf={qf} setQf={setQf} count={filtered.length} />}
      {!phone && banner}
      {phone && role === "inbox" && !picking && <LateMailCard />}
      <MessageList
        rows={rows} selected={selected} focusId={focusId} folder={folder} sentLike={sentLike} mode={listMode}
        onRowClick={(r, e) => {
          if (phone && picking) { selectRow(r.m.id, { ctrlKey: true }); return; }
          selectRow(r.m.id, e); if (phone && !e.ctrlKey && !e.shiftKey && !e.metaKey) setPhonePane("message");
        }} onRowDouble={openRow} onContext={ctxMenu} onToggleThread={toggleThread}
        phone={phone ? { title, unread, under: banner, picking, two: wide, onArchive: (m) => actions.archive([m]), onLongPress: startPicking } : undefined}
        onStar={(m) => actions.star([m])} onRead={(m) => actions.read([m])} onJunk={(m) => actions.junk([m], !m.junk)}
        dragHeaders={actHeaders}
        listKey={`${folderKey}|${activeCat}`}
        categories={categories} category={activeCat} onCategory={(c) => { setCategory(c); setSelected(new Set()); }}
        onCheck={(id) => { selectRow(id, { ctrlKey: true }); }}
        onDelete={(m) => actions.del(selected.has(m.id) ? actHeaders() : [m])}
        emptyText={qf.text || qf.unread || qf.starred || qf.tags.length || qf.attachment || qf.contact ? "No messages match your filters." : ({ trash: "The Trash is empty", junk: "No junk", drafts: "No drafts", outbox: "Nothing is waiting to be sent" } as Record<string, string>)[role] || "Nothing here yet"}
      />
    </div>
  );

  const reader = !showMsgPane ? null : single ? (
    <MessageView id={single.id} targets={actHeaders()} thread={others} onOpen={openOther} />
  ) : hs.length > 1 ? (
    <div className="msg-pane"><ActionBar targets={actHeaders()} single={null} /><MultiSummary headers={hs} /></div>
  ) : (
    <div className="msg-pane empty">
      <div className="empty-reader">
        <EnvelopeArt />
        <p>{total ? "Select a message to read it." : "Nothing here yet."}</p>
      </div>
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
    const back = toList;
    const picked = actHeaders();
    const anyUnread = picked.some((m) => !m.read);
    const me = folder ? app.accountOf(folder.accountId) : app.accounts.find((a) => a.kind !== "local");
    const mailAccounts = app.accounts.filter((a) => a.kind !== "local");
    const allUnread = app.folders.filter((f) => f.role === "inbox").reduce((n, f) => n + (f.unread || 0), 0);
    const email = single && (
            <>
              <PhoneTopBar
                title=""
                onBack={wide ? undefined : back}
                actions={<>
                  <button className="m3-icon" title="Archive" onClick={() => { actions.archive([single]); back(); }}><Archive size={21} /></button>
                  <button className="m3-icon" title="Delete" onClick={() => { actions.del([single]); back(); }}><Trash2 size={21} /></button>
                  <button className="m3-icon" title="More" onClick={(e) => menuAt(e.currentTarget, [
                    { label: single.read ? "Mark as unread" : "Mark as read", onClick: () => { actions.read([single]); if (single.read) back(); } },
                    { label: single.junk ? "Not junk" : "Junk", onClick: () => { actions.junk([single], !single.junk); back(); } },
                    { label: single.pinned ? "Unpin" : "Pin to top", onClick: () => actions.pin([single]) },
                    { label: single.muted ? "Unmute" : "Mute", onClick: () => actions.mute([single]) },
                    { label: "Note", onClick: () => editNote(single.id) },
                    { label: `Emails and files with ${single.fromName || single.fromAddr}`, onClick: () => actions.person(single.fromAddr, single.fromName) },
                    { label: "Snooze", submenu: () => snoozer.menu([single]) },
                    ...(waitLabel([single]) ? [{ label: waitLabel([single], true), submenu: () => waiting.menu([single]) }] : []),
                    { label: "Tag", submenu: () => tagItems([single]) },
                    { label: "Move to", submenu: () => folderMenuItems(app, (fid) => { actions.move([single], fid); back(); }) },
                    { label: "New event from this email", onClick: () => actions.plan("event", single.id) },
                    { label: "New task from this email", onClick: () => actions.plan("task", single.id) },
                    { label: "Quick steps", submenu: () => quick.menu([single]) },
                    ...blockItem(single),
                    { label: "Forward as attachment", onClick: () => actions.forward(single.id, "attachment") },
                    { label: "Print or save as PDF", onClick: () => actions.savePdf(single) },
                  ])}><MoreVertical size={21} /></button>
                </>}
              />
              <div className="phone-body m3-reader"><MessageView id={single.id} thread={others} onOpen={openOther} /></div>
              <motion.div className="m3-replybar" initial={{ y: 80, opacity: 0 }} animate={{ y: 0, opacity: 1 }} transition={{ ...SPRING, delay: 0.12 }}>
                <button className="m3-reply main" onClick={() => actions.reply(single.id)}><Reply size={18} /> Reply</button>
                <button className="m3-reply" onClick={() => actions.reply(single.id, "all")}><ReplyAll size={18} /> Reply all</button>
                <button className="m3-reply" onClick={() => actions.forward(single.id)}><Forward size={18} /> Forward</button>
              </motion.div>
            </>
    );
    return (
      <div className={"mail-tab phone" + (wide ? " two" : "")} ref={phoneRef}>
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
                  { label: "Snooze", submenu: () => snoozer.menu(picked) },
                  { label: "Tag", submenu: () => tagItems(picked) },
                  { label: "Move to", submenu: () => folderMenuItems(app, (fid) => { actions.move(picked, fid); setSelected(new Set()); }) },
                  { label: "Quick steps", submenu: () => quick.menu(picked) },
                  { label: "Move to junk", onClick: () => { actions.junk(picked, true); setSelected(new Set()); } },
                ])}><MoreVertical size={21} /></button>
              </motion.header>
            ) : (
              <motion.div key="search" className="m3-headrow" initial={{ opacity: 0, scale: 0.97 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 0.97 }} transition={SPRING}>
                {!searching && <button className="m3-icon" title="Folders" onClick={() => setPhonePane("folders")}><MenuIcon size={23} /></button>}
                <div className={"m3-pill-search" + (searching ? " typing" : "")} onClick={startSearch}>
                  {searching && <button className="m3-icon" title="Close search" onClick={(e) => { e.stopPropagation(); endSearch(); }}><ArrowLeft size={22} /></button>}
                  {searching
                    ? <input autoFocus enterKeyHint="search" autoCapitalize="none" placeholder="Search mail, files and notes" value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") (e.target as HTMLElement).blur(); }} />
                    : <span className="m3-pill-text">Search mail</span>}
                  {searching && query && <button className="m3-icon" title="Clear" onClick={(e) => { e.stopPropagation(); setQuery(""); }}><X size={20} /></button>}
                </div>
                <AnimatePresence initial={false}>
                  {!searching && (
                    <motion.button key="me" className="m3-me" title={folderKey.startsWith("u:") ? "All accounts" : me?.email || "Accounts"}
                      style={{ color: folderKey.startsWith("u:") ? "var(--m3-on-pill)" : undefined, background: folderKey.startsWith("u:") ? "var(--m3-container-top)" : me ? accountColor(me.sortOrder, me.id) : "var(--accent)" }}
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
        {!picking && !searching && <Fab icon={<Pencil size={22} />} label="Write" small={barAway} title="Write a new message" onClick={() => actions.newMessage(folder?.accountId)} />}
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
                <button className="m3-acc-row" onClick={() => { setAccountsOpen(false); app.openTab({ id: "settings", kind: "settings", title: "Settings", params: {} }); }}>
                  <span className="m3-acc-av plain"><Gear size={20} /></span><span className="m3-acc-text"><b>Settings</b></span>
                </button>
              </motion.div>
            </>
          )}
        </AnimatePresence>
        <Drawer open={phonePane === "folders"} onClose={back}>
          <div className="m3-drawer-head"><Logo size={30} /><span>Tamurt</span></div>
          <FolderPane current={folderKey} onSelect={(k) => { selectFolder(k); back(); }} />
          <div className="m3-drawer-more">
            {([["today", "Today"], ["addressbook", "Contacts"], ["calendar", "Calendar"], ["tasks", "Tasks"], ["files", "Files"], ["snoozed", "Snoozed"], ["waiting", "Waiting for a reply"], ["subscriptions", "Newsletters"], ["space", "Free up space"], ["settings", "Settings"]] as const)
              .filter(([k]) => !(app.setting<string[]>("phone.tabs") || []).includes(k))
              .map(([k, l]) => <button key={k} className="m3-row" onClick={() => { back(); app.openTab({ id: k, kind: k, title: l }); }}><span className="m3-row-text"><span className="m3-row-title">{l}</span></span></button>)}
          </div>
        </Drawer>
        {wide ? <section className="m3-pane" aria-label="Email">{email && !picking ? email : <EmptyState title={picking ? `${picked.length} picked` : "Choose an email"} text={picking ? "The buttons above the list are for all of them." : undefined} />}</section>
          : <Sheet show={phonePane === "message" && !!single} id={single?.id ?? 0}>{email}</Sheet>}
      </div>
    );
  }

  return (
    <div className="mail-tab">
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
