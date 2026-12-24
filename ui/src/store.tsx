import { flushSync } from "react-dom";
import { calm } from "./motion";
import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import { emit, listen, UnlistenFn } from "@tauri-apps/api/event";
import { isAndroid } from "./util";
import { playSound, QUIET } from "./sounds";
import { api, Account, Boot, Compose, errText, Folder, Identity, NewMailItem, Rec, Tag } from "./api";

export const DEFAULTS: Record<string, any> = {
  "app.theme": "light",
  "app.density": "normal",
  "app.fontSize": 14,
  "app.accent": "green",
  "keys.custom": {},
  "app.offline": false,
  "view.menuBar": false,
  "view.spaces": true,
  "view.statusBar": false,
  "view.previewLines": 0,
  "view.showAddress": false,
  "view.newestFirst": true,
  "view.actions": ["reply", "replyAll", "forward", "archive", "delete", "snooze", "tag"],
  "view.actionWords": false,
  "read.plainMono": false,
  "phone.hideBar": true,
  "view.todayPane": false,
  "view.folderPane": true,
  "view.messagePane": true,
  "view.layout": "vertical",
  "view.listMode": "cards",
  "view.threaded": true,
  "view.sortKey": "date",
  "view.sortDir": "desc",
  "view.folderMode": "all",
  "view.columns": ["thread", "star", "attachment", "subject", "unread", "correspondent", "junk", "date"],
  "view.colWidths": {},
  "view.bodyAs": "html",
  "view.headers": "normal",
  "view.zoom": 100,
  "view.folderPaneWidth": 244,
  "view.listHeight": 42,
  "view.listWidth": 37,
  "read.markRead": "immediately",
  "read.markReadDelay": 3,
  "read.openIn": "tab",
  "read.closeOnMove": false,
  "notify.alert": true,
  "notify.sound": false,
  "notify.seconds": 6,
  "notify.showPreview": true,
  "compose.html": true,
  "compose.font": "Segoe UI",
  "compose.fontSize": "medium",
  "compose.color": "#1d2330",
  "compose.replyPosition": "above",
  "compose.sigBelowQuote": false,
  "compose.forwardAs": "inline",
  "compose.autocomplete": true,
  "compose.collectAddresses": true,
  "compose.spellcheck": true,
  "compose.attachReminder": true,
  "compose.attachKeywords": "attached, attachment, enclosed, attaching, pièce jointe, pièces jointes, ci-joint, ci-jointe, ci-joints, anbei, anhang, angehängt, beigefügt, adjunto, adjunta, allegato, in allegato, anexo, em anexo, مرفق, المرفق, مرفقة, المرفقات",
  "compose.autosaveMinutes": 5,
  "privacy.remoteContent": false,
  "privacy.remoteAllowed": [],
  "privacy.scamDetect": true,
  "privacy.trackers": true,
  "junk.trustContacts": true,
  "cal.weekStart": 1,
  "cal.weekNumbers": true,
  "cal.dayStart": 8,
  "cal.dayEnd": 19,
  "cal.defaultLength": 60,
  "cal.defaultReminder": 15,
  "cal.alarmPopups": true,
  "cal.reminderSound": true,
  "cal.view": "week",
  "tasks.filter": "notCompleted",
  "app.checkOnStart": false,
  "app.autoUpdate": true,
  "app.onboarded": false,
  "compose.undoSeconds": 10,
  "compose.ownWindow": false,
  "notify.primaryOnly": true,
  "notify.quiet": QUIET,
  "cal.phoneView": "day",
  "account.prefs": {},
  "lock.enabled": false,
  "lock.minutes": 10,
  "app.closeToTray": true,
  "app.motion": "full",
  "phone.tabs": ["mail", "calendar", "addressbook", "tasks"],
};

export type TabKind = "mail" | "message" | "search" | "addressbook" | "calendar" | "tasks" | "settings" | "accountSettings" | "source" | "snoozed" | "subscriptions" | "files" | "person" | "space";
export interface Tab { id: string; kind: TabKind; title: string; params?: any }
export interface Toast { id: number; text: string; kind?: "info" | "error" | "ok"; action?: { label: string; run: () => void } }
export interface Dialog { kind: string; props?: any }
export interface ComposeWin { id: number; init: Partial<Compose> & { quoteHtml?: string; sigAdded?: boolean }; minimized: boolean; dirty?: boolean }
export interface UndoEntry { label: string; run: () => Promise<void> }
export interface Alert { id: number; items: NewMailItem[] }

interface Ctx {
  /** this is an email or a draft in a window of its own */
  own: boolean;
  /** closes a window of its own; in the main window nothing happens */
  leave: () => void;
  boot: Boot | null;
  accounts: Account[]; davAccounts: Account[];
  folders: Folder[];
  tags: Tag[];
  tagRecs: Rec<Tag>[];
  identities: Rec<Identity>[];
  settings: Record<string, any>;
  dataVersion: number;
  setting: <T = any>(key: string) => T;
  setSetting: (key: string, value: any) => void;
  refresh: () => Promise<void>;
  invalidate: () => void;
  tabs: Tab[];
  active: string;
  openTab: (t: Omit<Tab, "id"> & { id?: string }, focus?: boolean) => void;
  closeTab: (id: string) => void;
  selectTab: (id: string) => void;
  updateTab: (id: string, patch: Partial<Tab>) => void;
  toasts: Toast[];
  toast: (text: string, kind?: Toast["kind"], action?: Toast["action"], ms?: number) => void;
  dismissToast: (id: number) => void;
  dialog: Dialog | null;
  openDialog: (kind: string, props?: any) => void;
  closeDialog: () => void;
  composes: ComposeWin[];
  openCompose: (init: ComposeWin["init"], dirty?: boolean) => void;
  /** says that many personal emails are on their way, with an Undo for those that haven't gone */
  personalSent: (text: string, p: { group: string; count: number; init: Compose }) => void;
  closeCompose: (id: number) => void;
  setComposeMin: (id: number, min: boolean) => void;
  getNewMail: (accountId?: number | null) => Promise<void>;
  checking: boolean;
  status: string;
  setStatus: (s: string) => void;
  pushUndo: (u: UndoEntry) => void;
  undo: () => void;
  alerts: Alert[];
  dismissAlert: (id: number) => void;
  focusMessage: (folderId: number, msgId: number) => void;
  focusRequest: { folderId: number; msgId: number; n: number } | null;
  folderName: (id: number) => string;
  accountOf: (id: number) => Account | undefined;
  identitiesFor: (accountId: number) => Rec<Identity>[];
  space: () => string;
}

const C = createContext<Ctx>(null as any);
export const useApp = () => useContext(C);

/** Where the mouse or finger last pressed: the theme change opens from there. */
const lastPoint = { x: 0, y: 0 };
if (typeof window !== "undefined") window.addEventListener("pointerdown", (e) => { lastPoint.x = e.clientX; lastPoint.y = e.clientY; }, { capture: true, passive: true });
let toastSeq = 1;
let composeSeq = 1;

/** Tells windows apart when one tells the others what changed. */
const me = Math.random().toString(36).slice(2);
export const tell = (event: string, value?: any) => { emit("tamurt-" + event, { from: me, value }).catch(() => {}); };

export function AppProvider({ children, own = false }: { children: React.ReactNode; own?: boolean }) {
  const [boot, setBoot] = useState<Boot | null>(null);
  const [accounts, setAccounts] = useState<Account[]>([]);
  // calendar servers are accounts too, but have no mail: the mail screens never see them
  const [davAccounts, setDav] = useState<Account[]>([]);
  const keepAccounts = (l: Account[]) => { setAccounts(l.filter((a) => a.kind !== "dav")); setDav(l.filter((a) => a.kind === "dav")); };
  const [folders, setFolders] = useState<Folder[]>([]);
  const [tagRecs, setTagRecs] = useState<Rec<Tag>[]>([]);
  const [identities, setIdentities] = useState<Rec<Identity>[]>([]);
  const [settings, setSettings] = useState<Record<string, any>>({});
  const [dataVersion, setDataVersion] = useState(0);
  const [tabs, setTabs] = useState<Tab[]>([{ id: "mail", kind: "mail", title: "Mail" }]);
  const [active, setActive] = useState("mail");
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [composes, setComposes] = useState<ComposeWin[]>([]);
  const [checking, setChecking] = useState(false);
  const [status, setStatus] = useState("");
  const accountsRef = useRef<Account[]>([]);
  accountsRef.current = accounts;
  const [alerts, setAlerts] = useState<Alert[]>([]);
  const [focusRequest, setFocusRequest] = useState<Ctx["focusRequest"]>(null);
  const undoStack = useRef<UndoEntry[]>([]);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;

  const refresh = useCallback(async () => {
    const [a, f, t, i] = await Promise.all([api.accounts(), api.folders(), api.records<Tag>("tag"), api.records<Identity>("identity")]);
    keepAccounts(a);
    setFolders(f);
    setTagRecs(t);
    setIdentities(i);
  }, []);

  useEffect(() => {
    api.bootstrap().then((b) => {
      setBoot(b);
      keepAccounts(b.accounts);
      setFolders(b.folders);
      setTagRecs(b.tags);
      setIdentities(b.identities);
      setSettings(b.settings);
    }).catch((e) => setStatus(errText(e)));
  }, []);

  const setting = useCallback(<T,>(key: string): T => (key in settingsRef.current ? settingsRef.current[key] : DEFAULTS[key]) as T, []);
  const setSetting = useCallback((key: string, value: any) => {
    const apply = () => setSettings((s) => ({ ...s, [key]: value }));
    // light and dark swap as a circle that opens from where you clicked
    const doc = document as any;
    if (key === "app.theme" && doc.startViewTransition && !calm()) {
      const { x, y } = lastPoint;
      const r = Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y));
      doc.startViewTransition(() => flushSync(apply)).ready.then(() =>
        document.documentElement.animate({ clipPath: [`circle(0 at ${x}px ${y}px)`, `circle(${r}px at ${x}px ${y}px)`] },
          { duration: 420, easing: "cubic-bezier(.3,0,.1,1)", pseudoElement: "::view-transition-new(root)" })).catch(() => {});
    } else apply();
    api.setSetting(key, value).catch(() => {});
    tell("setting", { key, value });
  }, []);

  const reload = useCallback(() => {
    setDataVersion((v) => v + 1);
    api.folders().then(setFolders).catch(() => {});
  }, []);
  // something changed here: this window reloads, and so do the others
  const invalidate = useCallback(() => { reload(); tell("changed"); }, [reload]);

  const toast = useCallback((text: string, kind: Toast["kind"] = "info", action?: Toast["action"], ms?: number) => {
    const id = toastSeq++;
    setToasts((t) => [...t.slice(-3), { id, text, kind, action }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), ms ?? (kind === "error" ? 9000 : 5000));
  }, []);
  const dismissToast = useCallback((id: number) => setToasts((t) => t.filter((x) => x.id !== id)), []);

  const openTab = useCallback((t: Omit<Tab, "id"> & { id?: string }, focus = true) => {
    // tabs live in the main window
    if (own) { tell("open-tab", t); api.showMain().catch(() => {}); return; }
    // accounts have their place in Settings
    if (t.kind === "accountSettings") t = { id: "settings", kind: "settings", title: "Settings", params: { ...t.params, section: "accounts", n: Date.now() } };
    const id = t.id || `${t.kind}-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
    setTabs((tabs) => {
      if (tabs.some((x) => x.id === id)) return tabs.map((x) => (x.id === id ? { ...x, ...t, id } : x));
      return [...tabs, { ...t, id } as Tab];
    });
    if (focus) setActive(id);
  }, []);
  const visited = useRef<string[]>([]);
  useEffect(() => { visited.current = [...visited.current.filter((v) => v !== active), active].slice(-30); }, [active]);
  const closeTab = useCallback((id: string) => {
    if (id === "mail") return;
    setTabs((tabs) => {
      const next = tabs.filter((t) => t.id !== id);
      // back to the page that was open before, not to the neighbour in the row
      setActive((a) => (a === id ? visited.current.filter((v) => v !== id && next.some((t) => t.id === v)).pop() || "mail" : a));
      return next;
    });
  }, []);
  const updateTab = useCallback((id: string, patch: Partial<Tab>) => setTabs((tabs) => tabs.map((t) => (t.id === id ? { ...t, ...patch } : t))), []);

  const openCompose = useCallback((init: ComposeWin["init"], dirty?: boolean) => {
    const apart = !isAndroid && !window.matchMedia("(max-width: 700px)").matches && (own || settingsRef.current["compose.ownWindow"]);
    if (apart) { api.openOwnWindow(`Write: ${init.subject || "(no subject)"}`, { kind: "compose", init: init as any, dirty }).catch((e) => toast(errText(e), "error")); return; }
    const id = composeSeq++;
    setComposes((c) => [...c.map((x) => ({ ...x, minimized: true })), { id, init, minimized: false, dirty }]);
  }, []);
  const leave = useCallback(() => { if (own) api.closeOwn().catch(() => {}); }, []);
  const closeCompose = useCallback((id: number) => { if (own) leave(); else setComposes((c) => c.filter((x) => x.id !== id)); }, []);
  const setComposeMin = useCallback((id: number, min: boolean) => setComposes((c) => c.map((x) => (x.id === id ? { ...x, minimized: min } : min ? x : { ...x, minimized: true }))), []);

  const dismissAlert = useCallback((id: number) => setAlerts((a) => a.filter((x) => x.id !== id)), []);

  // coming back to Tamurt after a while (or after the computer slept): check mail now
  useEffect(() => {
    if (own) return;
    let hiddenSince = document.hidden ? Date.now() : 0;
    let lastBeat = Date.now();
    const back = () => {
      if (Date.now() - (hiddenSince || Date.now()) > 180_000) api.wakeMail().catch(() => {});
      hiddenSince = 0;
    };
    const onVis = () => { if (document.hidden) hiddenSince = Date.now(); else back(); };
    const onFocus = () => back();
    const onBlur = () => { hiddenSince = Date.now(); };
    // a timer that suddenly runs late means the computer was asleep
    const beat = setInterval(() => { const now = Date.now(); if (now - lastBeat > 30_000) api.wakeMail().catch(() => {}); lastBeat = now; }, 5000);
    document.addEventListener("visibilitychange", onVis);
    window.addEventListener("focus", onFocus);
    window.addEventListener("blur", onBlur);
    return () => { clearInterval(beat); document.removeEventListener("visibilitychange", onVis); window.removeEventListener("focus", onFocus); window.removeEventListener("blur", onBlur); };
  }, []);

  /** The window's own alert, and each account's sound once. */
  const announce = useCallback((fresh: NewMailItem[]) => {
    if (!fresh.length) return;
    if (settingsRef.current["notify.alert"] !== false) {
      const id = toastSeq++;
      setAlerts((a) => [...a, { id, items: fresh }]);
      const secs = settingsRef.current["notify.seconds"] ?? DEFAULTS["notify.seconds"];
      setTimeout(() => setAlerts((a) => a.filter((x) => x.id !== id)), secs * 1000);
    }
    // out of sight, the notification of Windows or Android plays the sound instead
    if (settingsRef.current["notify.sound"] && !isAndroid && document.hasFocus()) playSound(fresh.find((m) => m.sound && m.sound !== "none")?.sound || fresh[0].sound);
  }, []);

  const getNewMail = useCallback(async (accountId: number | null = null) => {
    setChecking(true);
    setStatus("Checking for new messages...");
    try {
      const r = await api.getNewMail(accountId ?? null);
      r.errors.forEach((e) => toast(e, "error"));
      const got = r.newMail.filter((m) => !m.junk);
      setStatus(got.length ? `${got.length} new message${got.length > 1 ? "s" : ""} received` : "No new messages");
      announce(got.filter((m) => !m.silent));
      invalidate();
    } catch (e) {
      toast(errText(e), "error");
      setStatus("");
    } finally {
      setChecking(false);
    }
  }, [invalidate, toast, announce]);

  const pushUndo = useCallback((u: UndoEntry) => {
    undoStack.current.push(u);
    if (undoStack.current.length > 20) undoStack.current.shift();
  }, []);
  const undo = useCallback(() => {
    const u = undoStack.current.pop();
    if (!u) { toast("Nothing to undo"); return; }
    u.run().then(() => { invalidate(); toast(`Undone: ${u.label}`); }).catch((e) => toast(errText(e), "error"));
  }, [invalidate, toast]);

  const personalSent = useCallback((text: string, p: { group: string; count: number; init: Compose }) => {
    toast(text, "ok", { label: "Undo", run: async () => {
      const n = await api.cancelPersonal(p.group).catch(() => 0);
      toast(n === p.count ? "Nothing was sent. The email is back in the editor." : n ? `${n} of ${p.count} were stopped. The others had already gone.` : "They had already gone.");
      if (n === p.count) openCompose(p.init, true);
      invalidate();
    } }, 12_000);
  }, [toast, openCompose, invalidate]);

  const focusMessage = useCallback((folderId: number, msgId: number) => {
    if (own) return;
    setActive("mail");
    setFocusRequest((r) => ({ folderId, msgId, n: (r?.n || 0) + 1 }));
  }, []);

  const tags = useMemo(() => tagRecs.map((r) => r.data).sort((a, b) => (a.order ?? 0) - (b.order ?? 0)), [tagRecs]);
  const folderName = useCallback((id: number) => folders.find((f) => f.id === id)?.name || "", [folders]);
  const accountOf = useCallback((id: number) => accounts.find((a) => a.id === id), [accounts]);
  const identitiesFor = useCallback((accountId: number) => identities.filter((i) => i.parentId === accountId), [identities]);
  const space = useCallback(() => tabs.find((t) => t.id === active)?.kind || "mail", [tabs, active]);

  // the background engine syncs IMAP accounts by itself and tells us what changed
  const showNewMail = useCallback((items: NewMailItem[]) => {
    const notJunk = items.filter((m) => !m.junk);
    if (!notJunk.length) return;
    setStatus(`${notJunk.length} new message${notJunk.length > 1 ? "s" : ""} received`);
    // by default only real mail pops up; promotions, social, updates and forums arrive quietly
    const primaryOnly = settingsRef.current["notify.primaryOnly"] ?? DEFAULTS["notify.primaryOnly"];
    const heard = notJunk.filter((m) => !m.muted && !m.silent);
    const fresh = primaryOnly ? heard.filter((m) => !m.category || m.category === "primary" || m.category === "focused") : heard;
    announce(fresh);
  }, [announce]);
  useEffect(() => {
    if (!boot || boot.screenshot) return;
    let pending: ReturnType<typeof setTimeout> | null = null;
    // many folders can report at once: reload once, a moment later
    const soon = () => { if (!pending) pending = setTimeout(() => { pending = null; reload(); }, 400); };
    const offs: Promise<UnlistenFn>[] = [
      listen("mail-changed", soon),
      listen<NewMailItem[]>("mail-new", (e) => { if (!own) showNewMail(e.payload); soon(); }),
      listen<{ from: string }>("tamurt-changed", (e) => { if (e.payload.from !== me) soon(); }),
      listen<{ from: string; value: { key: string; value: any } }>("tamurt-setting", (e) => { if (e.payload.from !== me) setSettings((s) => ({ ...s, [e.payload.value.key]: e.payload.value.value })); }),
      ...(own ? [] : [
        listen<{ value: any }>("tamurt-open-tab", (e) => openTab(e.payload.value)),
        // a window of its own closed after sending or moving: its message shows here, with Undo
        listen<{ value: { text: string; sentId?: number; personal?: { group: string; count: number; init: Compose }; group?: string; ms?: number; back?: { id: number; folderId: number }[] } }>("tamurt-toast", (e) => {
          const v = e.payload.value;
          if (v.personal) { personalSent(v.text, v.personal); return; }
          const undo = v.sentId ? async () => { try { const m = await api.cancelSend(v.sentId!); openCompose(m, true); invalidate(); } catch (x) { toast(errText(x), "error"); } }
            : v.back ? async () => { for (const b of v.back!) await api.move([b.id], b.folderId).catch(() => {}); invalidate(); } : null;
          toast(v.text, "info", undo ? { label: "Undo", run: undo } : undefined, v.ms);
        }),
      ]),
      // another device changed tags, filters, signatures or settings
      listen("settings-synced", () => { api.allSettings().then((v) => setSettings((s) => ({ ...s, ...v }))).catch(() => {}); refresh().catch(() => {}); soon(); }),
      // the computer woke up: lists reload as the accounts catch up
      listen("system-woke", () => { setStatus("Checking for new messages..."); soon(); }),
      listen<{ accountId: number; state: string; detail: string }>("mail-sync", (e) => {
        const name = accountsRef.current.find((a) => a.id === e.payload.accountId)?.name || "";
        if (e.payload.state === "syncing") setStatus(`Checking ${name}...`);
        else if (e.payload.state === "idle") setStatus((s) => (s.startsWith("Checking") ? "Up to date" : s));
        else if (e.payload.state === "error") setStatus(`${name}: ${e.payload.detail}`);
      }),
    ];
    return () => { if (pending) clearTimeout(pending); offs.forEach((p) => p.then((f) => f())); };
  }, [boot, invalidate, reload, showNewMail]);

  // periodic mail check for POP3 accounts (IMAP ones are kept up to date by the engine)
  useEffect(() => {
    if (!boot || boot.screenshot || own) return;
    const real = accounts.filter((a) => a.kind === "pop3" && a.checkEvery > 0 && !settings["account.prefs"]?.[a.id]?.paused);
    const timers = real.map((a) => setInterval(() => getNewMail(a.id), a.checkEvery * 60_000));
    return () => timers.forEach(clearInterval);
  }, [boot, accounts, getNewMail, settings["account.prefs"]]);

  // check on start
  const started = useRef(false);
  useEffect(() => {
    if (!boot || started.current || boot.screenshot || own) return;
    started.current = true;
    accounts.filter((a) => a.checkOnStart && a.kind === "pop3" && !settings["account.prefs"]?.[a.id]?.paused).forEach((a) => getNewMail(a.id));
  }, [boot, accounts, getNewMail]);

  const value: Ctx = {
    own, leave,
    boot, accounts, davAccounts, folders, tags, tagRecs, identities, settings, dataVersion, setting, setSetting, refresh, invalidate,
    tabs, active, openTab, closeTab, selectTab: setActive, updateTab, toasts, toast, dismissToast, dialog,
    openDialog: (kind, props) => setDialog({ kind, props }), closeDialog: () => setDialog(null),
    composes, openCompose, personalSent, closeCompose, setComposeMin, getNewMail, checking, status, setStatus, pushUndo, undo,
    alerts, dismissAlert, focusMessage, focusRequest, folderName, accountOf, identitiesFor, space,
  };
  return <C.Provider value={value}>{children}</C.Provider>;
}
