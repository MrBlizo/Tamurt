import { LEVEL, useBack } from "./back";
import { MoveInFiles } from "./components/MoveIn";
import { ThunderbirdImport } from "./components/ThunderbirdImport";
import React, { useEffect, useRef, useState } from "react";
import {
  Mail, SlidersHorizontal, BookUser, CalendarDays, ListTodo, Settings as Gear, Menu as MenuIcon, Search, X, Wifi, WifiOff, PanelRight, MessageSquare,
  FileCode, UserCog, Bell, Loader2, CheckCircle2, AlertCircle, Info, AlarmClock, Hourglass, Sun, MailMinus, Paperclip, Lock, RefreshCw, PenSquare, Upload, Moon, Bookmark, History, Zap, HardDrive, UserRound, DatabaseBackup, TextQuote, StickyNote } from "lucide-react";
import { api, errText, SearchHit } from "./api";
import { DEFAULTS, Tab, useApp } from "./store";
import { MenuHost, MenuItem, menuAt, showMenu } from "./components/Menu";
import { MailTab } from "./components/mail/MailTab";
import { ComposeHost } from "./components/Compose";
import { AccountWizard } from "./components/AccountWizard";
import { FiltersDialog, FilterEditor } from "./components/AccountTools";
import { ArrangeBarDialog } from "./components/mail/ActionBar";
import { comboOf, doKey, hint, hit, keysOf, setKeys } from "./shortcuts";
import { accentVars } from "./theme";
import { AddressBookTab } from "./components/AddressBook";
import { DavDialog, WebCalendarDialog } from "./components/AddCalendar";
import { CalendarTab, DavChangeDialog, DeleteDayDialog, EventView, TaskDialog, TasksTab, TodayPane } from "./components/Calendar";
import { CancelDialog, EventDialog } from "./components/EventEditor";
import { TodayTab } from "./components/Today";
import { SettingsTab, About } from "./components/Settings";
import { QuickStepsDialog } from "./components/Everyday";
import { BackupDialog, MoveInDialog, MoveOutDialog, SyncCodeDialog, SyncOffDialog, RestoreDialog, StartNews } from "./components/Safety";
import { newNoteTab, NoteLinkDialog, NotesTab, openNote, sharedNote } from "./components/Notes";
import { noteGist, noteName, searchNotes, useNotes } from "./notes";
import { Survey, useSurvey } from "./components/Survey";
import { PersonTab } from "./components/Person";
import { SpaceTab } from "./components/SpaceCleaner";
import { AdvancedSearchDialog, Marked, plainWords, SearchTab, useSavedSearches } from "./components/Search";
import { ExportDialog, FolderPropsDialog, MessageTab, SourceTab, TagEditDialog } from "./components/Misc";
import { ConfirmDialog, Dialog, PromptDialog } from "./components/Dialog";
import { Logo } from "./components/Logo";
import { AwayNote, SnippetsDialog } from "./components/Writing";
import { UpdateNotice } from "./components/UpdateBanner";
import { Welcome } from "./components/Welcome";
import { checkForUpdate } from "./updater";
import { buildReply, current, useMailActions } from "./mailActions";
import { pickFile, fileToB64, isAndroid, isNarrow, usePhone, useWide, setAccountColors } from "./util";
import { ViewerHost } from "./components/Viewer";
import { ArrangeTabs, OnScreen, SPRING, useRipple } from "./components/Phone";
import { AnimatePresence, motion, MotionConfig } from "motion/react";
import { calm, setMotion, SNAP } from "./motion";
import { listen } from "@tauri-apps/api/event";
import { AppLock, CommandPalette, FilesTab, PickTimeDialog, SnoozedTab, SubscriptionsTab, TimedEvents, WaitingTab } from "./components/Productivity";

const TAB_ICON: Record<string, React.ReactNode> = {
  notes: <StickyNote size={15} />, mail: <Mail size={15} />, message: <MessageSquare size={15} />, search: <Search size={15} />, addressbook: <BookUser size={15} />,
  calendar: <CalendarDays size={15} />, tasks: <ListTodo size={15} />, settings: <Gear size={15} />, accountSettings: <UserCog size={15} />, source: <FileCode size={15} />,
  snoozed: <AlarmClock size={15} />, waiting: <Hourglass size={15} />, subscriptions: <MailMinus size={15} />, files: <Paperclip size={15} />, person: <UserRound size={15} />, space: <HardDrive size={15} />,
};

/** The parts of Tamurt that have a place of their own; everything else is a tab. */
const SPACES = ["today", "calendar", "addressbook", "tasks", "notes", "settings"];

function useSpaces() {
  const app = useApp();
  return (kind: string) => {
    // Settings opens on its first page, not where it was left
    const titles: Record<string, string> = { mail: "Mail", today: "Today", addressbook: "Address Book", calendar: "Calendar", tasks: "Tasks", notes: "Notes", settings: "Settings" };
    if (kind === "mail") app.selectTab("mail");
    else app.openTab({ id: kind, kind: kind as any, title: titles[kind] });
  };
}

function GlobalSearch({ inputRef }: { inputRef: React.RefObject<HTMLInputElement> }) {
  const app = useApp();
  const [q, setQ] = useState("");
  const [open, setOpen] = useState(false);
  const [people, setPeople] = useState<{ name: string; email: string }[]>([]);
  const [msgs, setMsgs] = useState<SearchHit[]>([]);
  const saves = useSavedSearches();
  const notes = useNotes();
  const inNotes = q.trim() ? searchNotes(notes.filter((n) => !n.deleted), q, (k) => app.tags.find((t) => t.key === k)?.name || "").slice(0, 4) : [];
  useEffect(() => {
    if (!q.trim()) { setPeople([]); setMsgs([]); return; }
    const t = setTimeout(() => {
      api.records("contact").then((c) => setPeople(c.filter((x) => `${x.data.displayName} ${x.data.email}`.toLowerCase().includes(q.toLowerCase())).slice(0, 4).map((x) => ({ name: x.data.displayName, email: x.data.email }))));
      api.search({ text: q, limit: 12 }).then((r) => setMsgs(r.filter((m, i) => r.findIndex((x) => x.messageId && x.messageId === m.messageId) === i || !m.messageId).slice(0, 5)));
    }, 150);
    return () => clearTimeout(t);
  }, [q]);
  const go = (text: string) => { if (!text.trim()) return; saves.remember(text); app.openTab({ kind: "search", title: `Search: ${text}`, params: { text } }); setOpen(false); setQ(""); inputRef.current?.blur(); };
  return (
    <div className="global-search">
      <Search size={14} />
      <input ref={inputRef} value={q} placeholder="Search mail, files and notes" aria-label="Search mail, files and notes" onChange={(e) => { setQ(e.target.value); setOpen(true); }} onFocus={() => setOpen(true)} onBlur={() => setTimeout(() => setOpen(false), 150)}
        onKeyDown={(e) => { if (e.key === "Enter") go(q); if (e.key === "Escape") { setQ(""); inputRef.current?.blur(); } }} />
      {q ? <button className="icon-btn tiny" onClick={() => setQ("")}><X size={14} /></button> : <span className="gs-key">{keysOf("search")[0]}</span>}
      {open && !q.trim() && (saves.saved.length > 0 || saves.recent.length > 0) && (
        <div className="gs-drop">
          {saves.saved.length > 0 && <div className="gs-label">Saved searches</div>}
          {saves.saved.slice(0, 6).map((r) => <div key={r.id} className="gs-item" onMouseDown={() => go(r.data.text)}><Bookmark size={13} /> <span className="ellipsis">{r.data.name}</span></div>)}
          {saves.recent.length > 0 && <div className="gs-label">Recent</div>}
          {saves.recent.slice(0, 5).map((r) => <div key={r} className="gs-item" onMouseDown={() => go(r)}><History size={13} /> <span className="ellipsis">{r}</span></div>)}
        </div>
      )}
      {open && q.trim() && (
        <div className="gs-drop">
          <div className="gs-item strong" onMouseDown={() => go(q)}><Search size={13} /> Search messages for "{q}"</div>
          {people.length > 0 && <div className="gs-label">People</div>}
          {people.map((p) => <div key={p.email} className="gs-item" onMouseDown={() => go(p.email)}><BookUser size={13} /> {p.name} <span className="muted small">{p.email}</span></div>)}
          {inNotes.length > 0 && <div className="gs-label">Notes</div>}
          {inNotes.map((n) => <div key={n.sid} className="gs-item" onMouseDown={() => { openNote(app, n.sid); setQ(""); }}><StickyNote size={13} /> <span className="ellipsis">{noteName(n)} <span className="muted small">{noteGist(n)}</span></span></div>)}
          {msgs.length > 0 && <div className="gs-label">Messages</div>}
          {msgs.map((m) => <div key={m.id} className="gs-item" onMouseDown={() => { app.openTab({ kind: "message", title: m.subject || "(no subject)", params: { id: m.id } }); setQ(""); }}><Mail size={13} /> <span className="ellipsis"><Marked text={m.subject || "(no subject)"} words={plainWords(q)} /></span> <span className="muted small">{m.fromName}</span></div>)}
        </div>
      )}
    </div>
  );
}

export function DialogHost() {
  const app = useApp();
  return <AnimatePresence>{app.dialog && <OpenDialog key={app.dialog.kind} d={app.dialog} />}</AnimatePresence>;
}

function OpenDialog({ d }: { d: { kind: string; props?: any } }) {
  const app = useApp();
  const close = app.closeDialog;
  const p = d.props || {};
  switch (d.kind) {
    case "accountWizard": return <AccountWizard onClose={close} />;
    case "bringIn": return <MoveInFiles onClose={close} />;
    case "thunderbirdImport": return <ThunderbirdImport onClose={close} />;
    case "filters": return <FiltersDialog accountId={p.accountId} onClose={close} />;
    case "filterEdit": return <FilterEditor accountId={p.accountId} filter={p.filter} onClose={close} />;
    case "event": return <EventDialog event={p.event} onClose={close} />;
    case "eventView": return <EventView event={p.event} onClose={close} />;
    case "cancelMeeting": return <CancelDialog {...p} onClose={close} />;
    case "scope": return <DeleteDayDialog {...p} onClose={close} />;
    case "dav": return <DavDialog {...p} onClose={close} />;
    case "davChange": return <DavChangeDialog {...p} onClose={close} />;
    case "webCalendar": return <WebCalendarDialog onClose={close} />;
    case "noteLink": return <NoteLinkDialog sid={p.sid} onClose={close} />;
    case "survey": return <Survey {...p} onClose={close} />;
    case "task": return <TaskDialog task={p.task} onClose={close} />;
    case "prompt": return <PromptDialog {...p} onClose={close} />;
    case "confirm": return <ConfirmDialog {...p} onClose={() => { p.onClose?.(); close(); }} />;
    case "folderProps": return <FolderPropsDialog folder={p.folder} onClose={close} />;
    case "tagEdit": return <TagEditDialog applyTo={p.applyTo} onClose={close} />;
    case "advancedSearch": return <AdvancedSearchDialog accountId={p.accountId} onClose={close} />;
    case "backup": return <BackupDialog onClose={close} />;
    case "restore": return <RestoreDialog onClose={close} />;
    case "exportFolders": return <ExportDialog folderIds={p.folderIds} onClose={close} />;
    case "syncCode": return <SyncCodeDialog onClose={close} />;
    case "syncOff": return <SyncOffDialog onStop={p.onStop} onClose={close} />;
    case "moveOut": return <MoveOutDialog onClose={close} />;
    case "moveIn": return <MoveInDialog onClose={close} />;
    case "snippets": return <SnippetsDialog onClose={close} />;
    case "arrangeBar": return <ArrangeBarDialog onClose={close} />;
    case "quickSteps": return <QuickStepsDialog onClose={close} />;
    case "pickTime": return <PickTimeDialog {...p} onClose={close} />;
    case "about": return <Dialog title="About Tamurt" onClose={close} width={420} footer={<button className="btn primary" onClick={close}>OK</button>}><About /></Dialog>;
    default: return null;
  }
}

const isPhoneNow = () => isNarrow() || isAndroid;

export function Toasts() {
  const app = useApp();
  return (
    <div className="toasts">
      <AnimatePresence mode="popLayout">
      {app.toasts.map((t) => (
        <motion.div key={t.id} layout className={"toast " + (t.kind || "info")} initial={{ y: 26, opacity: 0, scale: 0.96 }} animate={{ y: 0, opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 0.94, transition: { duration: 0.13 } }} transition={SPRING}
          drag={isPhoneNow() ? "x" : false} dragSnapToOrigin dragElastic={0.7} onDragEnd={(_, i) => { if (Math.abs(i.offset.x) > 90) app.dismissToast(t.id); }}>
          {t.kind === "error" ? <AlertCircle size={16} /> : t.kind === "ok" ? <CheckCircle2 size={16} /> : <Info size={16} />}
          <span>{t.text}</span>
          {t.action && <button className="link-btn" onClick={() => { app.dismissToast(t.id); t.action!.run(); }}>{t.action.label}</button>}
        </motion.div>
      ))}
      </AnimatePresence>
    </div>
  );
}

function TabContent({ tab, active }: { tab: Tab; active: boolean }) {
  switch (tab.kind) {
    case "mail": return <MailTab tabId={tab.id} active={active} params={tab.params} />;
    case "message": return <MessageTab params={tab.params} tabId={tab.id} />;
    case "search": return <SearchTab params={tab.params} tabId={tab.id} />;
    case "addressbook": return <AddressBookTab params={tab.params} />;
    case "calendar": return <CalendarTab />;
    case "tasks": return <TasksTab />;
    case "today": return <TodayTab />;
    case "notes": return <NotesTab params={tab.params} active={active} />;
    case "settings": return <SettingsTab params={tab.params} />;
    case "source": return <SourceTab params={tab.params} />;
    case "snoozed": return <SnoozedTab />;
    case "waiting": return <WaitingTab />;
    case "subscriptions": return <SubscriptionsTab />;
    case "person": return <PersonTab params={tab.params} tabId={tab.id} />;
    case "space": return <SpaceTab tabId={tab.id} />;
    case "files": return <FilesTab />;
  }
}

export default function App() {
  const app = useApp();
  const actions = useMailActions();
  const openSpace = useSpaces();
  const phone = usePhone();
  const wide = useWide();
  const phoneRoot = useRef<HTMLDivElement>(null);
  const phoneContent = useRef<HTMLDivElement>(null);
  useRipple(phoneRoot, phone);
  // Phone: coming back to Tamurt after a while checks for mail at once (Android may have
  // paused it and cut its connections while it was away)
  useEffect(() => {
    if (!isAndroid && !phone) return;
    let hiddenAt = 0;
    const vis = () => {
      if (document.visibilityState === "hidden") { hiddenAt = Date.now(); return; }
      if (hiddenAt && Date.now() - hiddenAt > 20_000) app.getNewMail(null);
      hiddenAt = 0;
    };
    document.addEventListener("visibilitychange", vis);
    return () => document.removeEventListener("visibilitychange", vis);
  }, [phone]);
  // a widget on Android's home screen, or a shortcut of the app's icon (Widgets.kt)
  const goFrom = (what: string) => {
    if (what === "write") actions.newMessage();
    else if (what === "note") newNoteTab(app);
    else if (what === "event") {
      openSpace("calendar");
      setTimeout(() => app.openDialog("event", { event: { id: 0, kind: "event", parentId: 0, data: {} } }), 120);
    } else if (what === "search" || what === "inbox") {
      app.selectTab("mail");
      setTimeout(() => window.dispatchEvent(new CustomEvent("tamurt-mail", { detail: what })), 60);
    } else openSpace(what);
  };
  // Share > Tamurt on Android, and email links on Android and Windows, start a new email
  useEffect(() => {
    if (!app.boot || app.boot.screenshot || !app.accounts.some((a) => a.kind !== "local")) return;
    const take = () => api.takeShared().then((sh) => {
      if (!sh) return;
      if (sh.go) { goFrom(sh.go); return; }
      if (sh.openCalendar) { openSpace("calendar"); return; }
      if (sh.openNote) { openNote(app, sh.openNote); return; }
      if (sh.note) { sharedNote(app, sh).catch((e) => app.toast(errText(e), "error")); return; }
      if (sh.openMessage) { api.message(sh.openMessage).then((m) => { app.focusMessage(m.folderId, m.id); if (sh.reply) app.openCompose(buildReply(app, m, "reply")); }).catch(() => app.toast("That email isn't here any more. It was moved or deleted on another device.")); return; }
      actions.newMessageWith({ to: sh.to, cc: sh.cc, bcc: sh.bcc, subject: sh.subject, text: sh.text, attachments: sh.files });
      if (sh.skipped.length) app.toast(`Not attached (larger than 25 MB or unreadable): ${sh.skipped.join(", ")}`, "error");
    }).catch(() => {});
    take();
    const off = listen("mail-link", take);
    const off2 = listen("open-calendar", () => openSpace("calendar"));
    const off4 = listen("open-today", () => openSpace("today"));
    const off3 = listen<string>("open-note", (e) => openNote(app, e.payload));
    const onShow = () => { if (document.visibilityState === "visible") setTimeout(take, 150); };
    document.addEventListener("visibilitychange", onShow);
    window.addEventListener("focus", onShow);
    return () => { document.removeEventListener("visibilitychange", onShow); window.removeEventListener("focus", onShow); off.then((f) => f()).catch(() => {}); off2.then((f) => f()).catch(() => {}); off3.then((f) => f()).catch(() => {}); off4.then((f) => f()).catch(() => {}); };
  }, [!!app.boot, app.accounts.some((a) => a.kind !== "local")]);
  setMotion(app.setting<string>("app.motion") || "full");
  // Android's Back: from another page to Mail, from an opened page to the one before it
  useBack(phone && app.active !== "mail", () => (SPACES.includes(app.space()) ? app.selectTab("mail") : app.closeTab(app.active)), LEVEL.page);
  // the keyboard is open when the page is much shorter than it was; the bottom bar makes room for it
  const [keyboard, setKeyboard] = useState(false);
  useEffect(() => {
    if (!phone) return;
    const tallest: Record<number, number> = {};
    const look = () => {
      const w = window.innerWidth, h = window.innerHeight;
      tallest[w] = Math.max(tallest[w] || 0, h);
      setKeyboard(h < tallest[w] - 140);
    };
    look();
    window.addEventListener("resize", look);
    return () => window.removeEventListener("resize", look);
  }, [phone]);
  // switching screens: the new one rises and fades in
  const lastActive = useRef(app.active);
  useEffect(() => {
    if (lastActive.current === app.active) return;
    lastActive.current = app.active;
    if (calm()) return;
    const el = document.querySelector(`[data-tab="${CSS.escape(app.active)}"]`) as HTMLElement | null;
    el?.animate([{ opacity: phone ? 0 : 0.35, transform: phone ? "translateY(18px) scale(.99)" : "translateY(5px)" }, { opacity: 1, transform: "none" }], { duration: phone ? 360 : 170, easing: "cubic-bezier(.2,0,0,1)" });
  }, [app.active, phone]);
  setAccountColors(app.accounts, app.setting<Record<string, string>>("accounts.colors"));
  setKeys(app.setting("keys.custom"));
  const searchRef = useRef<HTMLInputElement>(null);
  const [altMenu, setAltMenu] = useState(false);
  const [palette, setPalette] = useState(false);
  const [arranging, setArranging] = useState(false);
  useBack(arranging, () => setArranging(false), LEVEL.panel);
  const press = useRef({ t: 0 as any, held: false });
  const theme = app.setting<string>("app.theme");
  const resolvedTheme = theme === "system" ? (window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light") : theme;
  const offline = app.setting<boolean>("app.offline");
  const space = app.space();

  // `--open <screen>` start option
  const opened = useRef(false);
  useEffect(() => {
    const what = app.boot?.openOnStart;
    if (!what || opened.current || !app.accounts.length) return;
    opened.current = true;
    const [kind, arg] = what.split(":");
    if (SPACES.includes(kind)) openSpace(kind);
    else if (kind === "accountSettings") app.openTab({ id: "accountSettings", kind: "accountSettings", title: "Account Settings" });
    else if (kind === "compose") actions.newMessage(undefined, arg ? [arg] : []);
    else if (kind === "reply") { const id = Number(arg); if (id) actions.reply(id, "all"); }
    else if (kind === "wizard") app.openDialog("accountWizard");
    else if (kind === "filters") app.openDialog("filters");
    else if (kind === "shortcuts") openSettings("shortcuts");
    else if (kind === "search") app.openTab({ kind: "search", title: `Search: ${arg || ""}`, params: { text: arg || "" } });
    else if (kind === "today") app.setSetting("view.todayPane", true);
    else if (kind === "message" && arg) app.openTab({ kind: "message", title: "Message", params: { id: Number(arg) } });
  }, [app.boot, app.accounts]);

  // the page the person wants to begin with
  const begun = useRef(false);
  useEffect(() => {
    if (!app.boot || begun.current) return;
    begun.current = true;
    if (!app.boot.screenshot && app.setting("app.startOn") === "today" && app.active === "mail") openSpace("today");
  }, [app.boot]); // eslint-disable-line react-hooks/exhaustive-deps

  // one time: the bar of a phone that was arranged before Notes existed gets it, if there is room
  useEffect(() => {
    if (!app.boot || app.boot.screenshot || app.setting<boolean>("phone.hasNotes")) return;
    const bar = app.boot.settings["phone.tabs"] as string[] | undefined;
    if (bar && !bar.includes("notes") && bar.length < 5) app.setSetting("phone.tabs", [...bar, "notes"]);
    app.setSetting("phone.hasNotes", true);
  }, [app.boot]);
  // the same for the Today page: it takes the place of Contacts when the bar is full
  useEffect(() => {
    if (!app.boot || app.boot.screenshot || app.setting<boolean>("phone.hasToday")) return;
    const bar = app.boot.settings["phone.tabs"] as string[] | undefined;
    if (bar && !bar.includes("today")) { const rest = bar.length < 5 ? bar : bar.filter((k) => k !== "addressbook"); if (rest.length < 5) app.setSetting("phone.tabs", [rest[0], "today", ...rest.slice(1)]); }
    app.setSetting("phone.hasToday", true);
  }, [app.boot]);

  // one time: move existing installs to the Outlook-style list (list on the left, message on the right)
  useEffect(() => {
    if (!app.boot || app.boot.screenshot || app.setting<boolean>("view.outlookList")) return;
    app.setSetting("view.listMode", "cards");
    app.setSetting("view.layout", "vertical");
    app.setSetting("view.outlookList", true);
  }, [app.boot]);

  // updates from GitHub releases: shortly after start, then every 6 hours
  const openSettings = (section: string) => app.openTab({ id: "settings", kind: "settings", title: "Settings", params: { section, n: Date.now() } });
  const autoUpdate = app.setting<boolean>("app.autoUpdate");
  useEffect(() => {
    if (!app.boot || app.boot.screenshot || !autoUpdate || isAndroid || app.boot.store) return;
    const first = setTimeout(() => checkForUpdate(), 8_000);
    const every = setInterval(() => checkForUpdate(), 6 * 60 * 60 * 1000);
    return () => { clearTimeout(first); clearInterval(every); };
  }, [app.boot, autoUpdate]);

  // screenshot: tell the backend after the first data has been drawn for ~120 frames
  useEffect(() => {
    if (!app.boot) return;
    let frames = 0;
    let raf = 0;
    const tick = () => {
      frames++;
      if (frames >= 120) { api.ready().catch(() => {}); return; }
      raf = requestAnimationFrame(tick);
    };
    const t = setTimeout(() => { raf = requestAnimationFrame(tick); }, 300);
    return () => { clearTimeout(t); cancelAnimationFrame(raf); };
  }, [app.boot]);

  useSurvey(phone);

  const importEml = async () => {
    const files = await pickFile(".eml,message/rfc822", true);
    const folderId = current.folderIds[0] || app.folders.find((f) => f.role === "inbox")?.id;
    if (!folderId) return;
    for (const f of files) {
      try { await api.importEml(folderId, await fileToB64(f)); } catch (e) { app.toast(errText(e), "error"); }
    }
    if (files.length) { app.toast(`Imported ${files.length} message(s) into ${app.folderName(folderId)}`, "ok"); app.invalidate(); }
  };

  const sendUnsent = async () => {
    try { const r = await api.sendOutbox(); r.errors.forEach((e) => app.toast(e, "error")); app.toast(r.sent ? `${r.sent} message(s) sent` : "No unsent messages", r.sent ? "ok" : "info"); app.invalidate(); }
    catch (e) { app.toast(errText(e), "error"); }
  };

  const sel = () => current.headers;
  const one = () => (current.headers.length === 1 ? current.headers[0] : null);

  const menus: [string, () => MenuItem[]][] = [
    ["File", () => [
      { label: "New", submenu: [
        { label: "Message", shortcut: "Ctrl+N", onClick: () => actions.newMessage() },
        { label: "Event", shortcut: "Ctrl+I", onClick: () => app.openDialog("event", { event: { id: 0, kind: "event", parentId: 0, data: {} } }) },
        { label: "Task", shortcut: "Ctrl+D", onClick: () => app.openDialog("task", { task: { id: 0, kind: "task", parentId: 0, data: {} } }) },
        { label: "Note", shortcut: "Ctrl+Alt+N", onClick: () => newNoteTab(app) },
        { label: "Address Book Contact", onClick: () => openSpace("addressbook") },
        { separator: true },
        { label: "Existing Mail Account...", onClick: () => app.openDialog("accountWizard") },
        { label: "Folder...", onClick: () => { const acc = current.headers[0]?.accountId ?? app.accounts[0]?.id; app.openDialog("prompt", { title: "New Folder", label: "Name", okLabel: "Create Folder", onOk: async (n: string) => { try { await api.createFolder(acc, null, n); app.invalidate(); } catch (e) { app.toast(errText(e), "error"); } } }); } },
      ] },
      { label: "Open Saved Message...", onClick: importEml },
      { separator: true },
      { label: "Get New Messages", submenu: [
        { label: "All Accounts", shortcut: "Shift+F5", onClick: () => app.getNewMail(null) },
        { separator: true },
        ...app.accounts.filter((a) => a.kind !== "local").map((a) => ({ label: a.name, onClick: () => app.getNewMail(a.id) })),
      ] },
      { label: "Send Unsent Messages", onClick: sendUnsent },
      { separator: true },
      { label: "Save As...", disabled: !one(), shortcut: "Ctrl+S", onClick: () => one() && actions.saveAs(one()!) },
      { label: "Print...", disabled: !one(), shortcut: "Ctrl+P", onClick: () => one() && actions.print(one()!) },
      { separator: true },
      { label: "Offline", submenu: [{ label: "Work Offline", checked: offline, shortcut: "Ctrl+Shift+O", onClick: () => app.setSetting("app.offline", !offline) }] },
    ]],
    ["Edit", () => [
      { label: "Undo", shortcut: "Ctrl+Z", onClick: () => app.undo() },
      { separator: true },
      { label: "Cut", shortcut: "Ctrl+X", onClick: () => document.execCommand("cut") },
      { label: "Copy", shortcut: "Ctrl+C", onClick: () => document.execCommand("copy") },
      { label: "Paste", shortcut: "Ctrl+V", onClick: () => document.execCommand("paste") },
      { label: "Delete", shortcut: "Del", disabled: !sel().length, onClick: () => actions.del(sel()) },
      { separator: true },
      { label: "Find", submenu: [
        { label: "Find in This Message...", shortcut: "Ctrl+F", onClick: () => window.dispatchEvent(new Event("tamurt-find")) },
        { label: "Search Messages...", shortcut: "Ctrl+Shift+F", onClick: () => app.openDialog("advancedSearch") },
        { label: "Quick Filter", shortcut: "Ctrl+Shift+K", onClick: () => doKey("quickFilter") },
      ] },
      { separator: true },
      { label: "Settings", onClick: () => openSpace("settings") },
    ]],
    ["View", () => [
      { label: "Toolbars", submenu: [
        { label: "Menu Bar", checked: app.setting("view.menuBar"), onClick: () => app.setSetting("view.menuBar", !app.setting("view.menuBar")) },
        { label: "Spaces Toolbar", checked: app.setting("view.spaces"), onClick: () => app.setSetting("view.spaces", !app.setting("view.spaces")) },
        { label: "Status Bar", checked: app.setting("view.statusBar"), onClick: () => app.setSetting("view.statusBar", !app.setting("view.statusBar")) },
      ] },
      { label: "Layout", submenu: [
        ...[["vertical", "Email on the Right"], ["classic", "Email Below"], ["wide", "Email Below, Full Width"]].map(([k, l]) => ({ label: l, radio: true, checked: app.setting("view.layout") === k, onClick: () => app.setSetting("view.layout", k) })),
        { separator: true },
        { label: "Folder Pane", checked: app.setting("view.folderPane"), onClick: () => app.setSetting("view.folderPane", !app.setting("view.folderPane")) },
        { label: "Message Pane", shortcut: "F8", checked: app.setting("view.messagePane"), onClick: () => app.setSetting("view.messagePane", !app.setting("view.messagePane")) },
        { label: "Side Pane", shortcut: "F9", checked: app.setting("view.todayPane"), onClick: () => app.setSetting("view.todayPane", !app.setting("view.todayPane")) },
      ] },
      { label: "Folders", submenu: [["all", "All Folders"], ["unified", "Unified Folders"], ["unread", "Unread Folders"], ["favorite", "Favorite Folders"]].map(([k, l]) => ({ label: l, radio: true, checked: app.setting("view.folderMode") === k, onClick: () => app.setSetting("view.folderMode", k) })) },
      { label: "Sort by", submenu: [["date", "Date"], ["received", "Received"], ["subject", "Subject"], ["from", "From"], ["size", "Size"], ["starred", "Star"], ["unread", "Read status"], ["tags", "Tags"]].map(([k, l]) => ({ label: l, radio: true, checked: app.setting("view.sortKey") === k, onClick: () => app.setSetting("view.sortKey", k) })) },
      { label: "Threads", submenu: [
        { label: "Threaded", radio: true, checked: app.setting("view.threaded"), onClick: () => app.setSetting("view.threaded", true) },
        { label: "Unthreaded", radio: true, checked: !app.setting("view.threaded"), onClick: () => app.setSetting("view.threaded", false) },
      ] },
      { label: "Message List", submenu: [
        { label: "Table View", radio: true, checked: app.setting("view.listMode") === "table", onClick: () => app.setSetting("view.listMode", "table") },
        { label: "Cards View", radio: true, checked: app.setting("view.listMode") === "cards", onClick: () => app.setSetting("view.listMode", "cards") },
      ] },
      { label: "Headers", submenu: [["normal", "Normal"], ["all", "All"]].map(([k, l]) => ({ label: l, radio: true, checked: app.setting("view.headers") === k, onClick: () => app.setSetting("view.headers", k) })) },
      { label: "Message Body As", submenu: [["html", "Original HTML"], ["simple", "Simple HTML"], ["plain", "Plain Text"]].map(([k, l]) => ({ label: l, radio: true, checked: app.setting("view.bodyAs") === k, onClick: () => app.setSetting("view.bodyAs", k) })) },
      { label: "Zoom", submenu: [
        { label: "Zoom In", shortcut: "Ctrl++", onClick: () => app.setSetting("view.zoom", Math.min(200, app.setting<number>("view.zoom") + 10)) },
        { label: "Zoom Out", shortcut: "Ctrl+-", onClick: () => app.setSetting("view.zoom", Math.max(60, app.setting<number>("view.zoom") - 10)) },
        { label: "Reset", shortcut: "Ctrl+0", onClick: () => app.setSetting("view.zoom", 100) },
      ] },
      { label: "Theme", submenu: [["light", "Light"], ["dark", "Dark"], ["system", "System"]].map(([k, l]) => ({ label: l, radio: true, checked: theme === k, onClick: () => app.setSetting("app.theme", k) })) },
      { separator: true },
      { label: "Message Source", shortcut: "Ctrl+U", disabled: !one(), onClick: () => one() && actions.viewSource(one()!) },
    ]],
    ["Go", () => [
      { label: "Mail", shortcut: "Ctrl+1", onClick: () => openSpace("mail") },
      { label: "Today", shortcut: "Ctrl+7", onClick: () => openSpace("today") },
      { label: "Address Book", shortcut: "Ctrl+2", onClick: () => openSpace("addressbook") },
      { label: "Calendar", shortcut: "Ctrl+3", onClick: () => openSpace("calendar") },
      { label: "Tasks", shortcut: "Ctrl+4", onClick: () => openSpace("tasks") },
      { label: "Notes", shortcut: "Ctrl+6", onClick: () => openSpace("notes") },
      { label: "Settings", shortcut: "Ctrl+5", onClick: () => openSpace("settings") },
      { separator: true },
      { label: "Next Message", shortcut: "F", onClick: () => doKey("next") },
      { label: "Next Unread Message", shortcut: "N", onClick: () => doKey("nextUnread") },
      { label: "Previous Message", shortcut: "B", onClick: () => doKey("prev") },
      { label: "Previous Unread Message", shortcut: "P", onClick: () => doKey("prevUnread") },
    ]],
    ["Message", () => [
      { label: "New Message", shortcut: "Ctrl+N", onClick: () => actions.newMessage() },
      { label: "Reply", shortcut: "Ctrl+R", disabled: !one(), onClick: () => one() && actions.reply(one()!.id) },
      { label: "Reply to All", shortcut: "Ctrl+Shift+R", disabled: !one(), onClick: () => one() && actions.reply(one()!.id, "all") },
      { label: "Forward", shortcut: "Ctrl+L", disabled: !one(), onClick: () => one() && actions.forward(one()!.id) },
      { label: "Forward As", disabled: !one(), submenu: [{ label: "Inline", onClick: () => one() && actions.forward(one()!.id, "inline") }, { label: "Attachment", onClick: () => one() && actions.forward(one()!.id, "attachment") }] },
      { label: "Edit As New Message", shortcut: "Ctrl+E", disabled: !one(), onClick: () => one() && actions.editAsNew(one()!.id) },
      { separator: true },
      { label: "Open Message in New Tab", disabled: !one(), onClick: () => one() && actions.openInTab(one()!) },
      { separator: true },
      { label: "Tag", disabled: !sel().length, submenu: () => [{ label: "Remove All Tags", onClick: () => actions.tag(sel(), null, "clear") }, { separator: true }, ...app.tags.map((t, i) => ({ label: t.name, color: t.color, shortcut: i < 9 ? String(i + 1) : undefined, onClick: () => actions.tag(sel(), t.key) }))] },
      { label: "Mark", disabled: !sel().length, submenu: [
        { label: "As Read", onClick: () => actions.read(sel(), true) }, { label: "As Unread", onClick: () => actions.read(sel(), false) },
        { label: "As Starred", onClick: () => actions.star(sel(), true) }, { label: "As Junk", onClick: () => actions.junk(sel(), true) }, { label: "As Not Junk", onClick: () => actions.junk(sel(), false) },
      ] },
      { label: "Archive", shortcut: "A", disabled: !sel().length, onClick: () => actions.archive(sel()) },
      { label: "Delete Message", shortcut: "Del", disabled: !sel().length, onClick: () => actions.del(sel()) },
      { separator: true },
      { label: "New rule from this email...", disabled: !one(), onClick: () => one() && actions.createFilterFrom(one()!) },
    ]],
    ["Events and Tasks", () => [
      { label: "New Event...", shortcut: "Ctrl+I", onClick: () => app.openDialog("event", { event: { id: 0, kind: "event", parentId: 0, data: {} } }) },
      { label: "New Task...", shortcut: "Ctrl+D", onClick: () => app.openDialog("task", { task: { id: 0, kind: "task", parentId: 0, data: {} } }) },
      { separator: true },
      { label: "Calendar", shortcut: "Ctrl+Shift+C", onClick: () => openSpace("calendar") },
      { label: "Tasks", shortcut: "Ctrl+Shift+D", onClick: () => openSpace("tasks") },
      { label: "Side Pane", shortcut: "F9", checked: app.setting("view.todayPane"), onClick: () => app.setSetting("view.todayPane", !app.setting("view.todayPane")) },
    ]],
    ["Tools", () => [
      { label: "Command Palette...", shortcut: "Ctrl+K", onClick: () => setPalette(true) },
      { label: "Snoozed", onClick: () => openView("snoozed") },
      { label: "Waiting for a Reply", onClick: () => openView("waiting") },
      { label: "Subscriptions", onClick: () => openView("subscriptions") },
      { label: "Free Up Space", onClick: () => app.openTab({ id: "space", kind: "space", title: "Free up space" }) },
      { label: "Files", onClick: () => openView("files") },
      ...(app.setting<boolean>("lock.enabled") ? [{ label: "Lock Tamurt", onClick: () => window.dispatchEvent(new Event("tamurt-lock")) }] : []),
      { separator: true },
      { label: "Address Book", shortcut: "Ctrl+Shift+B", onClick: () => openSpace("addressbook") },
      { label: "Rules...", onClick: () => app.openDialog("filters", { accountId: sel()[0]?.accountId }) },
      { label: "Run rules on this folder", disabled: !current.folderIds.length, onClick: async () => { let n = 0; for (const f of current.folderIds) n += await api.runFilters(f, null); app.toast(`${n} email${n === 1 ? "" : "s"} matched a rule`); app.invalidate(); } },
      { label: "Run Junk Mail Controls on Folder", disabled: !current.folderIds.length, onClick: async () => { let n = 0; for (const f of current.folderIds) n += await api.runJunk(f); app.toast(`${n} junk message(s) found`); app.invalidate(); } },
      { label: "Delete Mail Marked as Junk in Folder", disabled: !current.folderIds.length, onClick: async () => {
        const list = (await api.messages(current.folderIds)).filter((m) => m.junk);
        if (list.length) { await api.del(list.map((m) => m.id)); app.invalidate(); }
        app.toast(`${list.length} junk message(s) deleted`);
      } },
      { separator: true },
      { label: "Import files (Outlook, .mbox, .eml, .ics, .vcf)...", onClick: () => app.openDialog("bringIn") },
      { label: "Import from Thunderbird...", onClick: () => app.openDialog("thunderbirdImport") },
      { label: "Import Messages (.eml)...", onClick: importEml },
      { separator: true },
      { label: "Settings", onClick: () => openSpace("settings") },
    ]],
    ["Help", () => [
      { label: "Keyboard Shortcuts", shortcut: "F1", onClick: () => openSettings("shortcuts") },
      { label: "Troubleshooting Information", onClick: () => app.toast(`Tamurt ${app.boot?.version} · data folder: ${app.boot?.dataDir}`) },
      { separator: true },
      { label: "About Tamurt", onClick: () => app.openDialog("about") },
    ]],
  ];

  // global shortcuts
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (e.key === "Alt" && !e.repeat) { e.preventDefault(); setAltMenu((m) => !m); return; }
      if (document.querySelector('.modal-backdrop:not([style*="pointer-events: none"])')) return;
      const typing = !!(e.target as HTMLElement)?.closest?.("input, textarea, select, [contenteditable=true], [contenteditable='']");
      const act = hit(e, "General");
      // while typing, a shortcut without Ctrl or a function key is just a letter
      if (!act || (typing && !/^(Ctrl|Alt|F\d)/.test(comboOf(e))) || (typing && act === "undo")) return;
      const blank = { id: 0, parentId: 0, data: {} };
      const zoom = (by: number) => app.setSetting("view.zoom", Math.max(60, Math.min(200, app.setting<number>("view.zoom") + by)));
      const step = (by: number) => { const i = app.tabs.findIndex((t) => t.id === app.active); app.selectTab(app.tabs[(i + by + app.tabs.length) % app.tabs.length].id); };
      const does: Record<string, () => void> = {
        new: () => actions.newMessage(), check: () => app.getNewMail(null), palette: () => setPalette((v) => !v), search: () => searchRef.current?.focus(), advanced: () => app.openDialog("advancedSearch"),
        nextTab: () => step(1), prevTab: () => step(-1), closeTab: () => app.closeTab(app.active), undo: () => app.undo(),
        mail: () => openSpace("mail"), day: () => openSpace("today"), contacts: () => openSpace("addressbook"), calendar: () => openSpace("calendar"), tasks: () => openSpace("tasks"), notes: () => openSpace("notes"), newNote: () => newNoteTab(app), settings: () => openSpace("settings"),
        event: () => app.openDialog("event", { event: { ...blank, kind: "event" } }), task: () => app.openDialog("task", { task: { ...blank, kind: "task" } }),
        zoomIn: () => zoom(10), zoomOut: () => zoom(-10), zoomReset: () => app.setSetting("view.zoom", 100),
        today: () => app.setSetting("view.todayPane", !app.setting("view.todayPane")), offline: () => app.setSetting("app.offline", !offline), help: () => openSettings("shortcuts"),
      };
      if (act !== "new" && document.querySelector(".compose-win:not(.minimized)")) return;
      if (!does[act]) return;
      does[act](); e.preventDefault(); e.stopPropagation();
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  });

  const showMenuBar = app.setting<boolean>("view.menuBar") || altMenu;
  const sideW = Math.max(190, app.setting<number>("view.folderPaneWidth"));
  const fontSize = app.setting<number>("app.fontSize");
  // counts of the folder on screen (adding all folders up counted Gmail's copies in All Mail twice)
  const [counts, setCounts] = useState<{ name: string; unread: number; total: number } | null>(null);
  useEffect(() => {
    const h = (e: Event) => setCounts((e as CustomEvent).detail);
    window.addEventListener("tamurt-folder-counts", h);
    return () => window.removeEventListener("tamurt-folder-counts", h);
  }, []);
  const activeKind = app.tabs.find((t) => t.id === app.active)?.kind;
  // the Mail badge: unread emails in your Inboxes (other folders hold copies, like Gmail's All Mail)
  const inboxUnread = app.folders.reduce((n, f) => n + (f.role === "inbox" ? f.unread : 0), 0);
  // the tray icon's tooltip says how much is unread
  useEffect(() => { api.setTrayUnread(inboxUnread).catch(() => {}); }, [inboxUnread]);
  // the tray menu: write a new email, check for mail
  useEffect(() => {
    if (!app.boot || app.boot.screenshot) return;
    const offs = [
      listen("tray-write", () => actions.newMessage()),
      listen("tray-check", () => app.getNewMail(null)),
      listen("open-waiting", () => app.openTab({ id: "waiting", kind: "waiting", title: "Waiting for a reply" })),
      // a click on Windows' notification of a new email, or its Reply button
      listen<{ id: number; folderId: number; reply: boolean }>("notification-open", (e) => {
        app.focusMessage(e.payload.folderId, e.payload.id);
        if (e.payload.reply) api.message(e.payload.id).then((m) => app.openCompose(buildReply(app, m, "reply"))).catch((x) => app.toast(errText(x), "error"));
      }),
    ];
    return () => offs.forEach((p) => p.then((f) => f()));
  }, [app.boot]); // eslint-disable-line react-hooks/exhaustive-deps
  // Tamurt starts with Windows (in the notification area) unless you turn it off: switched on once
  useEffect(() => {
    if (!app.boot || app.boot.screenshot || app.setting("app.autostartSet") || isAndroid || app.boot.store) return;
    import("@tauri-apps/plugin-autostart").then(({ enable }) => enable()).then(() => app.setSetting("app.autostartSet", true)).catch(() => {});
  }, [app.boot]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!app.boot) {
    return <div className="splash"><Logo size={64} /><p>Tamurt</p>{app.status && <p className="muted">{app.status}</p>}</div>;
  }

  function openView(kind: "snoozed" | "waiting" | "subscriptions" | "files") {
    app.openTab({ id: kind, kind, title: { snoozed: "Snoozed", waiting: "Waiting for a reply", subscriptions: "Subscriptions", files: "Files" }[kind] });
  }
  function paletteCommands() {
    const ic = (n: React.ReactNode) => n;
    const c = (id: string, group: string, label: string, run: () => void, icon?: React.ReactNode, hint?: string) => ({ id, group, label, run, icon, hint });
    const list = [
      c("new", "Actions", "Write a new email", () => actions.newMessage(), ic(<PenSquare size={14} />), "Ctrl+N"),
      c("check", "Actions", "Check for new mail", () => app.getNewMail(null), ic(<RefreshCw size={14} />), "F5"),
      c("snoozed", "Go to", "Snoozed", () => openView("snoozed"), ic(<AlarmClock size={14} />)),
      c("waiting", "Go to", "Waiting for a reply", () => openView("waiting"), ic(<Hourglass size={14} />)),
      c("subs", "Go to", "Subscriptions (unsubscribe)", () => openView("subscriptions"), ic(<MailMinus size={14} />)),
      c("space", "Go to", "Free up space (large emails, old copies)", () => app.openTab({ id: "space", kind: "space", title: "Free up space" }), ic(<HardDrive size={14} />)),
      c("files", "Go to", "Files (all attachments)", () => openView("files"), ic(<Paperclip size={14} />)),
      c("mail", "Go to", "Mail", () => openSpace("mail"), ic(<Mail size={14} />), "Ctrl+1"),
      c("today", "Go to", "Today", () => openSpace("today"), ic(<Sun size={14} />), "Ctrl+7"),
      c("ab", "Go to", "Address Book", () => openSpace("addressbook"), ic(<BookUser size={14} />), "Ctrl+2"),
      c("cal", "Go to", "Calendar", () => openSpace("calendar"), ic(<CalendarDays size={14} />), "Ctrl+3"),
      c("tasks", "Go to", "Tasks", () => openSpace("tasks"), ic(<ListTodo size={14} />), "Ctrl+4"),
      c("notes", "Go to", "Notes", () => openSpace("notes"), ic(<StickyNote size={14} />), "Ctrl+6"),
      c("newNote", "Actions", "Write a new note", () => newNoteTab(app), ic(<StickyNote size={14} />), "Ctrl+Alt+N"),
      c("settings", "Go to", "Settings", () => openSpace("settings"), ic(<Gear size={14} />), "Ctrl+5"),
      c("adv", "Actions", "Advanced search", () => app.openDialog("advancedSearch"), ic(<Search size={14} />), "Ctrl+Shift+F"),
      c("offline", "Actions", offline ? "Go online" : "Work offline", () => app.setSetting("app.offline", !offline), ic(offline ? <Wifi size={14} /> : <WifiOff size={14} />)),
      c("outbox", "Actions", "Send unsent messages", async () => { try { const r = await api.sendOutbox(); app.toast(`${r.sent} message(s) sent`, r.errors.length ? "error" : "ok"); app.invalidate(); } catch (e) { app.toast(errText(e), "error"); } }, ic(<Upload size={14} />)),
      c("theme", "Actions", "Switch light / dark", () => app.setSetting("app.theme", resolvedTheme === "dark" ? "light" : "dark"), ic(<Moon size={14} />)),
      c("account", "Actions", "Add a mail account", () => app.openDialog("accountWizard"), ic(<UserCog size={14} />)),
      c("bring", "Actions", "Import files from Outlook and other apps", () => app.openDialog("bringIn"), ic(<Upload size={14} />)),
      c("tb", "Actions", "Import from Thunderbird", () => app.openDialog("thunderbirdImport"), ic(<Upload size={14} />)),
      c("today", "Actions", "Show / hide the side pane", () => app.setSetting("view.todayPane", !app.setting("view.todayPane")), ic(<PanelRight size={14} />), "F9"),
      c("backup", "Actions", "Make a backup", () => app.openDialog("backup"), ic(<DatabaseBackup size={14} />)),
      c("snippets", "Actions", "Snippets", () => app.openDialog("snippets"), ic(<TextQuote size={14} />)),
      c("rules", "Actions", "Rules (filters for new mail)", () => app.openDialog("filters"), ic(<ListTodo size={14} />)),
      c("quick", "Actions", "Quick steps", () => app.openDialog("quickSteps"), ic(<Zap size={14} />)),
      c("keys", "Help", "Keyboard shortcuts", () => openSettings("shortcuts"), ic(<Info size={14} />), "F1"),
    ];
    if (app.setting<boolean>("lock.enabled")) list.push(c("lock", "Actions", "Lock Tamurt", () => window.dispatchEvent(new Event("tamurt-lock")), ic(<Lock size={14} />)));
    return list;
  }

  const appMenu: MenuItem[] = [
    { label: "New", submenu: [
      { label: "Message", shortcut: "Ctrl+N", onClick: () => actions.newMessage() },
      { label: "Event", onClick: () => app.openDialog("event", { event: { id: 0, kind: "event", parentId: 0, data: {} } }) },
      { label: "Task", onClick: () => app.openDialog("task", { task: { id: 0, kind: "task", parentId: 0, data: {} } }) },
      { label: "Note", shortcut: "Ctrl+Alt+N", onClick: () => newNoteTab(app) },
      { label: "Mail Account...", onClick: () => app.openDialog("accountWizard") },
    ] },
    { separator: true },
    ...menus.map(([l, f]) => ({ label: l, submenu: f })),
    { separator: true },
    { label: "Settings", onClick: () => openSpace("settings") },
    { label: "Rules...", onClick: () => app.openDialog("filters") },
    { label: "Command Palette...", shortcut: "Ctrl+K", onClick: () => setPalette(true) },
    { separator: true },
    { label: "Keyboard Shortcuts", shortcut: "F1", onClick: () => openSettings("shortcuts") },
    { label: "About Tamurt", onClick: () => app.openDialog("about") },
  ];

  if (phone) {
    // Android and narrow windows: one screen at a time, Android's bottom navigation bar.
    // Holding the bar opens "Arrange tabs"; screens left out stay in the side panel.
    const allTabs = PHONE_TABS;
    const picked = (app.setting<string[]>("phone.tabs") || []).filter((k) => allTabs.some((t) => t.key === k));
    const barKeys = picked.length >= 3 && picked.includes("mail") ? picked : PHONE_BAR;
    const tabs = barKeys.map((k) => { const t = allTabs.find((x) => x.key === k)!; return [t.key, t.label, t.icon] as [string, string, React.ReactNode]; });
    const goTab = (k: string) => (k === "files" || k === "snoozed" || k === "waiting" || k === "subscriptions" ? openView(k) : openSpace(k));
    const has = (k: string) => barKeys.includes(k);
    const pr = press.current;
    const pressStart = () => { pr.held = false; clearTimeout(pr.t); pr.t = setTimeout(() => { pr.held = true; try { navigator.vibrate?.(16); } catch {} setArranging(true); }, 480); };
    const pressEnd = () => clearTimeout(pr.t);
    // what has no place of its own on the bar belongs to Mail
    const isOn = (k: string) => space === k || (k === "mail" && !has(space));
    return (
      <MotionConfig reducedMotion={calm() ? "always" : "never"}>
      <div ref={phoneRoot} className={`app phone-ui${wide ? " wide" : ""} theme-${resolvedTheme} density-${app.setting("app.density")}${app.setting("phone.hideBar") !== false && !wide ? " hide-bar" : ""}${keyboard ? " keyboard" : ""}`} style={{ fontSize, ...accentVars(app.setting("app.accent"), resolvedTheme === "dark") }}>
        <AwayNote />
        <div className="m3-content" ref={phoneContent}>
          {app.tabs.map((t) => (
            <div key={t.id} data-tab={t.id} className="tab-panel" style={{ display: t.id === app.active ? "flex" : "none" }}>
              <OnScreen.Provider value={t.id === app.active}><TabContent tab={t} active={t.id === app.active} /></OnScreen.Provider>
            </div>
          ))}
        </div>
        <nav className="m3-navbar" title="Hold to arrange tabs" onPointerDown={pressStart} onPointerUp={pressEnd} onPointerCancel={pressEnd} onPointerLeave={pressEnd} onContextMenu={(e) => { e.preventDefault(); setArranging(true); }}>
          {wide && <><button className="m3-icon rail-menu" title="Folders" aria-label="Folders" onClick={() => { if (space !== "mail" || app.active !== "mail") app.selectTab("mail"); window.dispatchEvent(new Event("tamurt-folders")); }}><MenuIcon size={23} /></button><div className="rail-act" id="rail-act" /></>}
          {tabs.map(([k, l, ic]) => (
            <button key={k} className={"m3-nav-item" + (isOn(k) ? " on" : "")} onClick={() => { if (pr.held) { pr.held = false; return; } if (!isOn(k)) { try { navigator.vibrate?.(6); } catch {} } goTab(k); }}>
              <span className="m3-nav-pill">
                {isOn(k) && <motion.span layoutId="m3-nav-ind" className="m3-nav-ind" transition={SPRING} />}
                <motion.span className="m3-nav-ic" animate={isOn(k) ? { scale: [0.82, 1.08, 1], y: [2, -1, 0] } : { scale: 1, y: 0 }} transition={{ duration: 0.36, ease: [0.2, 0, 0, 1] }}>{ic}</motion.span>
                <AnimatePresence>
                  {k === "mail" && inboxUnread > 0 && (
                    <motion.span key={inboxUnread} className="m3-badge" initial={{ scale: 0.3, opacity: 0 }} animate={{ scale: 1, opacity: 1 }} exit={{ scale: 0.3, opacity: 0 }} transition={SPRING}>
                      {inboxUnread > 99 ? "99+" : inboxUnread}
                    </motion.span>
                  )}
                </AnimatePresence>
              </span>
              <span className="m3-nav-label">{l}</span>
            </button>
          ))}
        </nav>
        <AnimatePresence>
          {arranging && <ArrangeTabs all={allTabs} bar={barKeys} onChange={(b) => app.setSetting("phone.tabs", b)} onClose={() => setArranging(false)} />}
        </AnimatePresence>
        <ComposeHost />
        <DialogHost />
        <TimedEvents />
        <StartNews />
        <ViewerHost />
        <Toasts />
        <UpdateNotice />
        {app.boot && !app.boot.screenshot && !app.boot.openOnStart && !app.setting<boolean>("app.onboarded") && <Welcome />}
        <MenuHost />
        <AppLock />
      </div>
      </MotionConfig>
    );
  }

  // Mail, Calendar, Contacts, Tasks and Notes sit under the sidebar of these screens; other screens have them on top
  const sided = SPACES.includes(space) || (space === "mail" && app.setting<boolean>("view.folderPane") && app.setting("view.layout") !== "wide");
  const mailOn = !SPACES.includes(space);
  const spaces = app.setting("view.spaces") ? (
    <nav className={"spaces" + (sided ? "" : " on-top")} aria-label="Parts of Tamurt" style={sided ? { width: sideW - 12 } : undefined}>
      {([["mail", "Mail", <Mail size={19} />, "mail"], ["today", "Today", <Sun size={19} />, "day"], ["calendar", "Calendar", <CalendarDays size={19} />, "calendar"], ["addressbook", "Address Book", <BookUser size={19} />, "contacts"], ["tasks", "Tasks", <ListTodo size={19} />, "tasks"], ["notes", "Notes", <StickyNote size={19} />, "notes"]] as [string, string, React.ReactNode, string][]).map(([k, l, ic, key]) => {
        const on = k === "mail" ? mailOn : space === k;
        return (
          <button key={k} className={"space-btn" + (on ? " on" : "")} title={l + hint(key)} data-space={k} aria-label={l} aria-current={on ? "page" : undefined} onClick={() => openSpace(k)}>
            {on && <motion.span layoutId="space-ind" className="space-ind" transition={SNAP} />}
            <span className="space-ic">{ic}</span>
            {k === "mail" && !on && inboxUnread > 0 && <span className="space-badge">{inboxUnread > 99 ? "99+" : inboxUnread}</span>}
          </button>
        );
      })}
    </nav>
  ) : null;
  // an account that could not be reached says so on top, with its reason
  const trouble = app.accounts.some((a) => a.name && app.status.startsWith(`${a.name}: `));
  // open emails, searches and tools are tabs; Mail comes first. Calendar, Contacts, Tasks, Notes and Settings are not tabs.
  const strip = app.tabs.filter((t) => !SPACES.includes(t.kind));

  return (
    <MotionConfig reducedMotion={calm() ? "always" : "never"}>
    <div className={`app theme-${resolvedTheme} density-${app.setting("app.density")}`} style={{ "--side": `${sideW}px`, fontSize, ...accentVars(app.setting("app.accent"), resolvedTheme === "dark") } as React.CSSProperties} onContextMenu={(e) => { if (!(e.target as HTMLElement).closest("input,textarea,[contenteditable]")) e.preventDefault(); }}>
      {showMenuBar && (
        <div className="menubar" onMouseLeave={() => undefined}>
          {menus.map(([label, items]) => (
            <button key={label} className="menubar-item" onClick={(e) => { menuAt(e.currentTarget, items()); if (!app.setting("view.menuBar")) setAltMenu(false); }}>{label}</button>
          ))}
        </div>
      )}
      <header className="topbar">
        <div className="brand"><Logo size={30} /><span>Tamurt</span></div>
        <GlobalSearch inputRef={searchRef} />
        <span className="grow" />
        {!sided && spaces}
        <button className={"icon-btn top-btn" + (app.checking ? " busy" : "")} aria-label="Get new messages" title={(app.checking ? app.status || "Checking for new messages" : "Get new messages") + (app.checking ? "" : hint("check"))} disabled={offline} onClick={() => app.getNewMail(null)}><RefreshCw size={18} className={app.checking ? "spin" : ""} /></button>
        <button className={"icon-btn top-btn" + (app.setting("view.todayPane") ? " on" : "")} aria-label="Side pane" title={"Side pane: events and tasks" + hint("today")} onClick={() => app.setSetting("view.todayPane", !app.setting("view.todayPane"))}><PanelRight size={18} /></button>
        <button className={"icon-btn top-btn" + (space === "settings" ? " on" : "")} aria-label="Settings" title={"Settings" + hint("settings")} onClick={() => openSpace("settings")}><SlidersHorizontal size={18} /></button>
        <button className="icon-btn top-btn app-menu-btn" title="Tamurt menu" aria-label="Tamurt menu" onClick={(e) => menuAt(e.currentTarget, appMenu)}><MenuIcon size={19} /></button>
      </header>
      {strip.length > 1 && (
        <div className="tabs" role="tablist">
          <AnimatePresence initial={false}>
          {strip.map((t) => (
            <motion.div key={t.id} role="tab" initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: 8, transition: { duration: 0.1 } }} transition={SNAP} aria-selected={t.id === app.active} className={"tab" + (t.id === app.active ? " active" : "")} onClick={() => app.selectTab(t.id)}
              onMouseDown={(e) => { if (e.button === 1) { e.preventDefault(); app.closeTab(t.id); } }}
              onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, [
                { label: "Close Tab", shortcut: "Ctrl+W", disabled: t.id === "mail", onClick: () => app.closeTab(t.id) },
                { label: "Close Other Tabs", onClick: () => app.tabs.filter((x) => x.id !== t.id).forEach((x) => app.closeTab(x.id)) },
              ]); }}
              title={t.title}>
              {TAB_ICON[t.kind]}
              <span className="tab-title">{t.title}</span>
              {t.id !== "mail" && <button className="tab-close" aria-label={`Close ${t.title}`} onClick={(e) => { e.stopPropagation(); app.closeTab(t.id); }}><X size={13} /></button>}
            </motion.div>
          ))}
          </AnimatePresence>
        </div>
      )}
      <AwayNote />
      {!app.setting("view.statusBar") && (offline || trouble) && (
        <div className={"top-note" + (offline ? "" : " bad")} role="status">{offline ? <WifiOff size={14} /> : <AlertCircle size={14} />}<span>{offline ? "You are working offline. Emails you send wait in the Outbox." : app.status}</span>
          <button className="link-btn" onClick={() => (offline ? app.setSetting("app.offline", false) : app.getNewMail(null))}>{offline ? "Go online" : "Try again"}</button>
          {!offline && <button className="icon-btn tiny" title="Hide" onClick={() => app.setStatus("")}><X size={13} /></button>}</div>
      )}
      <div className={"main" + (sided && spaces ? " has-bar" : "")}>
        {sided && spaces}
        <div className="content">
          {app.tabs.map((t) => (
            <div key={t.id} data-tab={t.id} className="tab-panel" style={{ display: t.id === app.active ? "flex" : "none" }}>
              <TabContent tab={t} active={t.id === app.active} />
            </div>
          ))}
        </div>
        {app.setting("view.todayPane") && <TodayPane />}
      </div>
      {app.setting("view.statusBar") && (
        <div className="statusbar">
          <button className={"status-btn" + (offline ? " off" : "")} title={offline ? "Working offline - click to go online" : "Online - click to work offline"} onClick={() => app.setSetting("app.offline", !offline)}>
            {offline ? <WifiOff size={13} /> : <Wifi size={13} />}
          </button>
          {app.checking && <Loader2 size={13} className="spin" />}
          <span className="status-text">{app.status || "Ready"}</span>
          <div className="grow" />
          {counts && (activeKind === "mail" || activeKind === "search") && (
            <span className="muted" title={`Emails in ${counts.name}`}>{counts.name}: {counts.unread.toLocaleString()} unread · {counts.total.toLocaleString()} in total</span>
          )}
          <button className={"status-btn" + (app.setting("view.todayPane") ? " on" : "")} title="Side Pane (F9)" onClick={() => app.setSetting("view.todayPane", !app.setting("view.todayPane"))}><PanelRight size={13} /> Side Pane</button>
        </div>
      )}
      <ComposeHost />
      <DialogHost />
      <TimedEvents />
        <StartNews />
      {palette && <CommandPalette commands={paletteCommands()} onClose={() => setPalette(false)} />}
      <ViewerHost />
      <Toasts />
      <UpdateNotice />
      {app.boot && !app.boot.screenshot && !app.boot.openOnStart && !app.setting<boolean>("app.onboarded") && <Welcome />}
      <MenuHost />
      <AppLock />
    </div>
    </MotionConfig>
  );
}

const PHONE_BAR = ["mail", "today", "calendar", "tasks", "notes"];
const PHONE_TABS = [
  { key: "mail", label: "Mail", icon: <Mail size={22} /> }, { key: "today", label: "Today", icon: <Sun size={22} /> }, { key: "addressbook", label: "Contacts", icon: <BookUser size={22} /> },
  { key: "calendar", label: "Calendar", icon: <CalendarDays size={22} /> }, { key: "tasks", label: "Tasks", icon: <ListTodo size={22} /> },
  { key: "notes", label: "Notes", icon: <StickyNote size={22} /> },
  { key: "settings", label: "Settings", icon: <Gear size={22} /> }, { key: "files", label: "Files", icon: <Paperclip size={22} /> },
  { key: "snoozed", label: "Snoozed", icon: <AlarmClock size={22} /> }, { key: "subscriptions", label: "Newsletters", icon: <MailMinus size={22} /> },
  { key: "waiting", label: "Waiting", icon: <Hourglass size={22} /> },
];

export { DEFAULTS, Bell };
