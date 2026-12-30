import { LEVEL, useBack } from "../back";
import { HelpButtons } from "./Survey";
import { allZones } from "../meet";
import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ArrowLeft, BadgeCheck, Check, Palette, PenLine, Lock, CalendarDays, Search, Play, Tag as TagIcon, Keyboard, Info, Plus, Trash2, Mail, Bell, BookOpen, RefreshCw, RotateCcw, Users, DatabaseBackup, Filter, Zap, X, ChevronRight } from "lucide-react";
import { checkForUpdate, installAndRestart, useUpdate } from "../updater";
import { disable as autostartOff, enable as autostartOn, isEnabled as autostartIsOn } from "@tauri-apps/plugin-autostart";
import { LockSettings } from "./Productivity";
import { RunInBackground } from "./Background";
import { invoke } from "@tauri-apps/api/core";
import { api, Cert, errText, PgpKey, Tag } from "../api";
import { useApp } from "../store";
import { Morning } from "./Today";
import { accountColor, ACCOUNT_COLORS, ACCOUNT_COLOR_NAMES, fileToB64, isAndroid, pickColour, usePhone, useWide } from "../util";
import { ACCENTS } from "../theme";
import { AccountPref, playSound, Quiet, QUIET, SOUNDS } from "../sounds";
import { comboOf, FIXED, isChanged, KEYS, keysOf, KeyGroup, reserved, usedBy } from "../shortcuts";
import { ListRow, PhoneTopBar } from "./Phone";
import { CalendarSyncPanel } from "./Calendar";
import { AccountsSettings } from "./AccountTools";
import { Field, Toggle } from "./Dialog";
import { menuAt } from "./Menu";
import { Logo } from "./Logo";
import { checkApkUpdate, installApkUpdate, useApkUpdate } from "./UpdateBanner";
import { BlockedSettings } from "./Everyday";
import { SafetySettings } from "./Safety";
import { DENSITIES, useDensity } from "./mail/MailTab";

type Sec = "look" | "accounts" | "notifications" | "reading" | "writing" | "calendar" | "tags" | "shortcuts" | "privacy" | "safety" | "about";
const NAV: { key: Sec; label: string; icon: React.ReactNode; phone: string; more?: boolean; words: string }[] = [
  { key: "look", label: "Look and layout", icon: <Palette size={17} />, phone: "Theme, colours, list", words: "appearance dark light density compact font size animations columns" },
  { key: "accounts", label: "Accounts", icon: <Users size={17} />, phone: "Sign-in, servers, signatures", words: "account settings identity signature server password imap smtp pop remove add focused inbox" },
  { key: "notifications", label: "Notifications", icon: <Bell size={17} />, phone: "New mail, sounds", words: "alert startup start windows default mail app offline background quiet hours do not disturb silent" },
  { key: "reading", label: "Reading", icon: <BookOpen size={17} />, phone: "Opening and marking mail", words: "mark read conversations threads zoom" },
  { key: "writing", label: "Writing", icon: <PenLine size={17} />, phone: "Font, replies, undo send", words: "composition compose reply forward spelling autosave" },
  { key: "calendar", label: "Calendar and tasks", icon: <CalendarDays size={17} />, phone: "Sync, week start, reminders", more: true, words: "sync google outlook contacts" },
  { key: "tags", label: "Tags, rules and quick steps", icon: <TagIcon size={17} />, phone: "Sort mail by itself", more: true, words: "filters labels colors" },
  { key: "shortcuts", label: "Shortcuts", icon: <Keyboard size={17} />, phone: "", more: true, words: "keyboard keys hotkeys" },
  { key: "privacy", label: "Privacy and security", icon: <Lock size={17} />, phone: "Pictures, junk, lock, encryption", more: true, words: "remote content openpgp pgp gpg pin blocked" },
  { key: "safety", label: "Backup and storage", icon: <DatabaseBackup size={17} />, phone: "Sync settings, backup, restore", more: true, words: "restore encrypt export database free space sync same settings devices phone code" },
  { key: "about", label: "About and updates", icon: <Info size={17} />, phone: "Version and updates", more: true, words: "version help" },
];
// names used before 1.6, still sent by links elsewhere
const OLD: Record<string, Sec> = { general: "look", composition: "writing" };

const Seg = ({ value, options, onPick, label }: { value: any; options: (string | number)[][]; onPick: (v: any) => void; label: string }) => (
  <div className="seg" role="group" aria-label={label}>{options.map(([v, l]) => <button key={v} className={value === v ? "on" : ""} aria-pressed={value === v} onClick={() => onPick(v)}>{l}</button>)}</div>
);
/** A setting: its name on the left, the choice on the right. */
const Row = ({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) => (
  <div className="set-row"><div className="set-label"><span>{label}</span>{hint && <small>{hint}</small>}</div><div className="set-value">{children}</div></div>
);

function Accents() {
  const app = useApp();
  const theme = app.setting<string>("app.theme"), now = app.setting<string>("app.accent") || "green";
  const dark = theme === "dark" || (theme === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  return <div className="accents" role="group" aria-label="Accent colour">{ACCENTS.map((a) => { const c = dark ? a.dark : a.light; return <button key={a.key} title={a.name} aria-label={a.name} aria-pressed={now === a.key} className={now === a.key ? "on" : ""} style={{ background: c, "--ring": c } as React.CSSProperties} onClick={() => app.setSetting("app.accent", a.key)}>{now === a.key && <Check size={17} />}</button>; })}</div>;
}

/** Small drawings of the list, so the choice can be seen before it is made. */
function DensityCards() {
  const [now, pick] = useDensity();
  const draw: Record<string, [number, number, number[]]> = { compact: [6, 5, [88]], normal: [4, 13, [55, 82]], relaxed: [2, 17, [55, 70, 92, 80]] };
  return (
    <div className="density-cards">
      {DENSITIES.map(([k, l]) => {
        const [n, dot, lines] = draw[k];
        return (
          <button key={k} className={"density-card" + (now === k ? " on" : "")} aria-pressed={now === k} onClick={() => pick(k)}>
            <span className={"density-draw " + k} aria-hidden>{Array.from({ length: n }, (_, i) => <span key={i}><i style={{ width: dot, height: dot }} /><span>{lines.map((w, j) => <b key={j} className={j ? "soft" : ""} style={{ width: `${w}%` }} />)}</span></span>)}</span>
            <span className="density-name"><b>{l}</b><small>{{ compact: "one line", normal: "two lines", relaxed: "with preview" }[k]}</small></span>
          </button>
        );
      })}
    </div>
  );
}

export function AccountColours() {
  const app = useApp();
  const picked = app.setting<Record<string, string>>("accounts.colors") || {};
  const set = (id: number, c: string | null) => { const { [id]: _, ...rest } = picked; app.setSetting("accounts.colors", c ? { ...rest, [id]: c } : rest); };
  return <>{app.accounts.filter((a) => a.kind !== "local").map((a) => {
    const now = accountColor(a.sortOrder, a.id);
    return (
      <div key={a.id} className="set-row">
        <div className="set-label acc-line"><i className="acc-mark" style={{ background: now }} /><span className="ellipsis">{a.name}</span></div>
        <div className="set-value"><button className="btn" onClick={(e) => menuAt(e.currentTarget, [
          ...ACCOUNT_COLORS.map((c, i) => ({ label: ACCOUNT_COLOR_NAMES[i], color: c, checked: now === c, radio: true, onClick: () => set(a.id, c) })),
          { label: "Another colour...", checked: !!picked[a.id] && !ACCOUNT_COLORS.includes(now), radio: true, onClick: () => pickColour(now, (c) => set(a.id, c)) },
          { separator: true }, { label: "Automatic", checked: !picked[a.id], radio: true, onClick: () => set(a.id, null) },
        ])}>Choose colour</button></div>
      </div>
    );
  })}</>;
}

/** The sound of each account's new mail. */
function AccountSounds() {
  const app = useApp();
  const prefs = app.setting<Record<string, AccountPref>>("account.prefs") || {};
  if (!isAndroid && !app.setting("notify.sound")) return null;
  return <>{app.accounts.filter((a) => a.kind !== "local").map((a) => {
    const now = prefs[a.id]?.sound || "default";
    return (
      <Row key={a.id} label={`Sound for ${a.name}`}>
        <select aria-label={`Sound for ${a.name}`} value={now} onChange={(e) => { app.setSetting("account.prefs", { ...prefs, [a.id]: { ...prefs[a.id], sound: e.target.value } }); playSound(e.target.value); }}>
          {SOUNDS.map(([k, l]) => <option key={k} value={k}>{l}</option>)}
        </select>
        <button className="icon-btn" title="Hear it" aria-label={`Hear the sound for ${a.name}`} disabled={now === "none"} onClick={() => playSound(now)}><Play size={15} /></button>
      </Row>
    );
  })}</>;
}

const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/** One reminder now, so you see and hear what it is like; or the way to switch notifications on. */
function TestNotification() {
  const app = useApp();
  const [blocked, setBlocked] = useState(false);
  const fail = (e: unknown) => app.toast(errText(e), "error");
  const test = () => api.notificationTest().then(() => setBlocked(false)).catch((e) => (errText(e) === "blocked" ? setBlocked(true) : fail(e)));
  return <>
    <button className="btn" onClick={test}><Bell size={15} /> Show a test notification</button>
    {blocked && <p className="error-text" role="alert">{isAndroid ? "Your phone" : "Windows"} hides Tamurt's notifications. <button className="link-btn" onClick={() => api.openNotificationSettings().catch(fail)}>Turn them on</button></p>}
  </>;
}

/** Hours without alerts and sounds; mail still arrives. */
function QuietHours() {
  const app = useApp();
  const q: Quiet = { ...QUIET, ...(app.setting<Quiet>("notify.quiet") || {}) };
  const set = (p: Partial<Quiet>) => app.setSetting("notify.quiet", { ...q, ...p });
  const days = q.days || QUIET.days!;
  const first = Number(app.setting("cal.weekStart") ?? 1);
  return (
    <>
      <h3>Quiet hours</h3>
      <Toggle checked={q.on} onChange={(v) => set({ on: v })} label="No alerts and no sounds at set times (new mail still arrives)" />
      {q.on && <>
        <Row label="From"><input type="time" aria-label="Quiet from" value={q.from} onChange={(e) => e.target.value && set({ from: e.target.value })} /><span className="muted">to</span><input type="time" aria-label="Quiet until" value={q.to} onChange={(e) => e.target.value && set({ to: e.target.value })} /></Row>
        <Row label="Starting on"><div className="day-picks" role="group" aria-label="Days">{DAYS.map((_, i) => (i + first) % 7).map((d) => (
          <button key={d} className={"day-pick" + (days.includes(d) ? " on" : "")} aria-pressed={days.includes(d)} title={DAYS[d]} aria-label={DAYS[d]} onClick={() => set({ days: days.includes(d) ? days.filter((x) => x !== d) : [...days, d].sort() })}>{DAYS[d].slice(0, 2)}</button>
        ))}</div></Row>
        <Toggle checked={q.favorites !== false} onChange={(v) => set({ favorites: v })} label="Favorite contacts still come through" />
      </>}
    </>
  );
}

/** Every shortcut, each one changeable by pressing the new keys. */
function ShortcutSettings() {
  const app = useApp();
  const [at, setAt] = useState("");
  const [note, setNote] = useState("");
  const own = app.setting<Record<string, string[]>>("keys.custom") || {};
  const save = (v: Record<string, string[]>) => { app.setSetting("keys.custom", v); setAt(""); };
  const reset = (id: string) => { const { [id]: _, ...rest } = own; save(rest); setNote(""); };
  const name = (id: string) => KEYS.find((k) => k.id === id)!.label;
  useEffect(() => {
    if (!at) return;
    const k = (e: KeyboardEvent) => {
      e.preventDefault(); e.stopImmediatePropagation();
      if (e.key === "Escape") { setAt(""); setNote(""); return; }
      const combo = comboOf(e);
      if (!combo) return;
      if (reserved(combo)) { setNote(`${combo} always keeps its own meaning. Press other keys, or Esc to stop.`); return; }
      const other = usedBy(combo, at);
      save({ ...own, [at]: [combo], ...(other ? { [other.id]: keysOf(other.id).filter((x) => x !== combo) } : {}) });
      setNote(other ? `${combo} now means “${name(at)}”. “${other.label}” had it before${keysOf(other.id).length > 1 ? " and keeps its other keys" : " and has no shortcut now"}.` : `${combo} now means “${name(at)}”.`);
    };
    const away = () => setAt("");
    window.addEventListener("keydown", k, true);
    window.addEventListener("blur", away);
    return () => { window.removeEventListener("keydown", k, true); window.removeEventListener("blur", away); };
  });
  return (
    <section>
      <h2>Shortcuts</h2>
      <div className="keys-top"><p className="muted" role="status">{note || "Click a shortcut, then press the keys you want instead."}</p>
        {Object.keys(own).length > 0 && <button className="btn" onClick={() => { save({}); setNote("All shortcuts are back to normal."); }}><RotateCcw size={14} /> Reset all</button>}</div>
      {(["General", "Reading mail", "Writing"] as KeyGroup[]).map((g) => (
        <React.Fragment key={g}>
          <h3>{g}</h3>
          {KEYS.filter((k) => k.group === g).map((k) => (
            <div key={k.id} className="key-row" data-key={k.id}>
              <span className="grow">{k.label}</span>
              {isChanged(k.id) && <button className="icon-btn" title={`Back to ${k.keys.join(" or ")}`} aria-label={`Reset ${k.label}`} onClick={() => reset(k.id)}><RotateCcw size={14} /></button>}
              {at === k.id && <button className="icon-btn" title="No shortcut" aria-label={`Take away the shortcut of ${k.label}`} onClick={() => { save({ ...own, [k.id]: [] }); setNote(`“${k.label}” has no shortcut now.`); }}><Trash2 size={14} /></button>}
              <button className={"key-btn" + (at === k.id ? " wait" : "")} aria-label={`Change the shortcut of ${k.label}`} onClick={() => { setAt(at === k.id ? "" : k.id); setNote(""); }}>
                {at === k.id ? "Press the new keys" : keysOf(k.id).length ? keysOf(k.id).map((x) => <kbd key={x}>{x}</kbd>) : <span className="muted">None</span>}
              </button>
            </div>
          ))}
        </React.Fragment>
      ))}
      <h3>Always the same</h3>
      {FIXED.map(([k, l]) => <div key={k} className="key-row fixed"><span className="grow">{l}</span><kbd>{k}</kbd></div>)}
    </section>
  );
}

/** While searching, all pages stand under each other and only what matches stays visible. */
function useFind(ref: React.RefObject<HTMLElement>, q: string) {
  const [none, setNone] = useState(false);
  useLayoutEffect(() => {
    const root = ref.current;
    if (!root) return;
    const words = q.toLowerCase().split(/\s+/).filter(Boolean);
    const run = () => {
      let any = false;
      for (const sec of root.querySelectorAll<HTMLElement>(":scope > div > section")) {
        const kids = [...sec.children] as HTMLElement[], more = (sec.parentElement!.dataset.words || "").toLowerCase();
        const has = (el: HTMLElement) => { const s = (el.textContent || "").toLowerCase(); return words.every((w) => s.includes(w)); };
        const h2 = kids.find((k) => k.tagName === "H2"), whole = !!h2 && has(h2);
        let head: HTMLElement | null = null, headHit = false, some = false;
        for (const k of kids) {
          if (k.tagName === "H2") continue;
          if (k.tagName === "H3") { head = k; headHit = has(k); k.hidden = !(whole || headHit); some = some || !k.hidden; continue; }
          const show = whole || headHit || has(k);
          k.hidden = !show;
          if (show) { some = true; if (head) head.hidden = false; }
        }
        // nothing by name, but the page is about it ("dark", "hotkeys")
        if (!some && words.length && words.every((w) => more.includes(w))) { some = true; kids.forEach((k) => { k.hidden = false; }); }
        sec.parentElement!.hidden = !some;
        any = any || some;
      }
      setNone(!any);
    };
    if (!words.length) { setNone(false); return; }
    run();
    const mo = new MutationObserver(run);
    mo.observe(root, { childList: true, subtree: true });
    return () => mo.disconnect();
  }, [q]);
  return none;
}

export function SettingsTab({ params }: { params?: any }) {
  const app = useApp();
  const phone = usePhone();
  const wide = useWide();
  const asked = params?.section ? ((OLD[params.section] || params.section) as Sec) : null;
  const [sec, setSec] = useState<Sec | null>(asked || (phone && !wide ? null : "look"));
  const [q, setQ] = useState("");
  const s = (k: string) => app.setting<any>(k);
  const set = app.setSetting;
  const main = useRef<HTMLElement>(null);
  const find = q.trim();
  const none = useFind(main, find);
  const [keys, setKeys] = useState<Record<string, string>>({});
  useEffect(() => { if (asked) { setSec(asked); setQ(""); } }, [asked, params?.n]);
  useEffect(() => { main.current?.scrollTo(0, 0); }, [sec]);
  const nav = NAV.filter((n) => !(phone && n.key === "shortcuts"));
  useBack(phone && !wide && app.active === "settings" && (!!sec || !!q), () => { setSec(null); setQ(""); }, LEVEL.pane);

  const quickLook = <>
    <Row label="Accent colour"><Accents /></Row>
    {phone && <Row label="Message list"><Density /></Row>}
  </>;
  const page: Record<Sec, () => React.ReactNode> = {
    look: () => (
      <section>
        <h2>Look and layout</h2>
        <Row label="Theme"><Seg label="Theme" value={s("app.theme")} onPick={(v) => set("app.theme", v)} options={[["light", "Light"], ["dark", "Dark"], ["system", isAndroid ? wide ? "Same as Android" : "Same as the phone" : "Same as Windows"]]} /></Row>
        {quickLook}
        {!phone && <Row label="Message list"><DensityCards /></Row>}
        {s("app.density") !== "compact" && <Row label="Preview of the text"><Seg label="Preview lines" value={Number(s("view.previewLines")) || 0} onPick={(v) => set("view.previewLines", v)} options={[[0, "None"], [1, "1 line"], [2, "2 lines"]]} /></Row>}
        <Toggle checked={s("view.showAddress")} onChange={(v) => set("view.showAddress", v)} label="Show the sender's address in the list" />
        <Toggle checked={s("view.newestFirst") !== false} onChange={(v) => set("view.newestFirst", v)} label="Newest reply first in conversations" />
        <Toggle checked={s("view.inboxTabs") !== false} onChange={(v) => set("view.inboxTabs", v)} label="Show Promotions, Social and Updates as tabs" />
        {phone && !wide && <Toggle checked={s("phone.hideBar") !== false} onChange={(v) => set("phone.hideBar", v)} label="Hide the bottom bar while reading" />}
        {isAndroid && <>
          <h3>Home screen widgets</h3>
          <div className="widget-picks">{([["next", "Next up", "The date, your events and today's tasks"], ["mail", "Newest email", "Who wrote, and about what"], ["unread", "Unread", "How many, and from whom"], ["tasks", "Tasks", "What you have to do, to tick off right there"], ["note", "Note", "Your pinned note, and a button for a new one"]] as const).map(([k, l, t]) => (
            <button key={k} onClick={() => addWidget(app, k)}><b>{l}</b><span>{t}</span><Plus size={20} /></button>))}</div>
          <p className="muted small">With the app lock on, widgets show only the date and how many emails are unread.</p>
        </>}
        <h3>Account colours</h3>
        <AccountColours />
        <h3>Text and movement</h3>
        {!phone && <Row label="Text size of the app"><input type="range" min={11} max={18} value={s("app.fontSize")} aria-label="Text size of the app" onChange={(e) => set("app.fontSize", Number(e.target.value))} /><span className="muted">{s("app.fontSize")} px</span></Row>}
        <Row label="Text size of emails"><input type="range" min={70} max={200} step={10} value={s("view.zoom")} aria-label="Text size of emails" onChange={(e) => set("view.zoom", Number(e.target.value))} /><span className="muted">{s("view.zoom")}%</span></Row>
        <Row label="Animations" hint={`${isAndroid ? "Android" : "Windows"} can also ask for less motion; Tamurt follows that.`}><Seg label="Animations" value={s("app.motion")} onPick={(v) => set("app.motion", v)} options={[["full", "Full"], ["reduced", "Reduced"]]} /></Row>
        {!phone && <>
          <h3>Layout</h3>
          <Row label="An open email shows"><Seg label="Layout" value={s("view.layout")} onPick={(v) => set("view.layout", v)} options={[["vertical", "On the right"], ["classic", "Below"], ["wide", "Below, full width"]]} /></Row>
          <Row label="Emails are listed as"><Seg label="List" value={s("view.listMode")} onPick={(v) => set("view.listMode", v)} options={[["cards", "Rows"], ["table", "Table with columns"]]} /></Row>
          <Row label="Buttons above an email"><button className="btn" onClick={() => app.openDialog("arrangeBar")}>Arrange the action bar</button></Row>
          <Toggle checked={s("view.folderPane")} onChange={(v) => set("view.folderPane", v)} label="Show the folders" />
          <Toggle checked={s("view.messagePane")} onChange={(v) => set("view.messagePane", v)} label="Show the open email beside the list" />
          <Toggle checked={s("view.spaces")} onChange={(v) => set("view.spaces", v)} label="Show the buttons for Mail, Calendar, Contacts and Tasks" />
          <Toggle checked={s("view.todayPane")} onChange={(v) => set("view.todayPane", v)} label="Show the side pane (events and tasks)" />
          <Toggle checked={s("view.statusBar")} onChange={(v) => set("view.statusBar", v)} label="Show the status bar" />
          <Toggle checked={s("view.menuBar")} onChange={(v) => set("view.menuBar", v)} label="Always show the menu bar (Alt shows it for a moment)" />
        </>}
      </section>
    ),
    accounts: () => <AccountsSettings accountId={params?.accountId} n={params?.n} list={!!find} />,
    notifications: () => (
      <section>
        <h2>Notifications</h2>
        <h3>New mail</h3>
        {isAndroid && <><InstantMail /><BackgroundToggle /></>}
        <Toggle checked={s("notify.alert")} onChange={(v) => set("notify.alert", v)} label="Show a notification when new mail arrives" />
        <Toggle checked={s("notify.showPreview")} onChange={(v) => set("notify.showPreview", v)} label="Show sender, subject and a preview in the notification" />
        {!isAndroid && <Toggle checked={s("notify.sound")} onChange={(v) => set("notify.sound", v)} label="Play a sound" />}
        <AccountSounds />
        <Toggle checked={s("notify.primaryOnly")} onChange={(v) => set("notify.primaryOnly", v)} label="Promotions, social and forums arrive quietly" />
        <QuietHours />
        <h3>Reminders</h3>
        <p className="muted small">For events that are about to start, and emails you sent that nobody has answered. {isAndroid ? "" : "They stay on the screen until you answer them. "}Choose when in Settings &gt; Calendar and tasks.</p>
        <Toggle checked={s("cal.reminderSound") !== false} onChange={(v) => set("cal.reminderSound", v)} label="Play a sound with a reminder" />
        <TestNotification />
        {!isAndroid && <><h3>Starting Tamurt</h3><AutostartToggle /><DefaultMail /></>}
        <h3>Network</h3>
        <Toggle checked={s("app.offline")} onChange={(v) => set("app.offline", v)} label="Work offline (messages you send wait in the Outbox)" />
      </section>
    ),
    reading: () => (
      <section>
        <h2>Reading</h2>
        <Row label="Mark an email as read">
          <select value={s("read.markRead")} onChange={(e) => set("read.markRead", e.target.value)}><option value="immediately">As soon as it is open</option><option value="delay">After a moment</option><option value="never">Only by hand</option></select>
        </Row>
        {s("read.markRead") === "delay" && <Row label="After"><input type="number" className="tiny-input" min={1} value={s("read.markReadDelay")} onChange={(e) => set("read.markReadDelay", Number(e.target.value))} /><span className="muted">seconds</span></Row>}
        {!isAndroid && <Row label="Double-click or Enter opens an email in"><select value={s("read.openIn")} onChange={(e) => set("read.openIn", e.target.value)}><option value="tab">A new tab</option><option value="window">A window of its own</option></select></Row>}
        <Toggle checked={s("view.threaded")} onChange={(v) => set("view.threaded", v)} label="Group messages into conversations" />
        <Row label="Show emails as"><select value={s("view.bodyAs")} onChange={(e) => set("view.bodyAs", e.target.value)}><option value="html">They were designed</option><option value="simple">Simple text with formatting</option><option value="plain">Plain text</option></select></Row>
        <Toggle checked={s("read.plainMono")} onChange={(v) => set("read.plainMono", v)} label="Plain-text emails in typewriter letters (keeps tables made of spaces in line)" />
      </section>
    ),
    writing: () => (
      <section>
        <h2>Writing</h2>
        <Toggle checked={s("compose.html")} onChange={(v) => set("compose.html", v)} label="Write with formatting (bold, colours, pictures)" />
        {!isAndroid && <Toggle checked={s("compose.ownWindow")} onChange={(v) => set("compose.ownWindow", v)} label="Write emails in a window of their own" />}
        <Row label="Font"><select value={s("compose.font")} onChange={(e) => set("compose.font", e.target.value)}>{["Segoe UI", "Arial", "Georgia", "Verdana", "Times New Roman", "Consolas"].map((f) => <option key={f}>{f}</option>)}</select></Row>
        <Row label="Text colour"><input type="color" value={s("compose.color")} onChange={(e) => set("compose.color", e.target.value)} /></Row>
        <Row label="Save a draft every" hint="0 turns this off."><input type="number" min={0} className="tiny-input" value={s("compose.autosaveMinutes")} onChange={(e) => set("compose.autosaveMinutes", Number(e.target.value))} /><span className="muted">minutes</span></Row>
        <h3>Snippets</h3>
        <p className="muted small">Text you write often, with fields to fill in. Insert it from the Snippets button while writing, or type its shortcut and press Tab.</p>
        <button className="btn" onClick={() => app.openDialog("snippets")}>Edit snippets...</button>
        <h3>Sending</h3>
        <Row label="Undo send" hint="After you press Send, the email waits this long, so you can take it back."><select value={s("compose.undoSeconds")} onChange={(e) => set("compose.undoSeconds", Number(e.target.value))}>{[[0, "Off (send right away)"], [5, "5 seconds"], [10, "10 seconds"], [20, "20 seconds"], [30, "30 seconds"]].map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></Row>
        <Toggle checked={s("compose.attachReminder")} onChange={(v) => set("compose.attachReminder", v)} label="Remind me about missing attachments" />
        <Field label="Words that mean an attachment"><input value={s("compose.attachKeywords")} onChange={(e) => set("compose.attachKeywords", e.target.value)} /></Field>
        <h3>Replying and forwarding</h3>
        <Row label="Start my reply"><select value={s("compose.replyPosition")} onChange={(e) => set("compose.replyPosition", e.target.value)}><option value="above">Above the quote</option><option value="below">Below the quote</option></select></Row>
        <Toggle checked={s("compose.sigBelowQuote")} onChange={(v) => set("compose.sigBelowQuote", v)} label="Place my signature below the quote" />
        <Row label="Forward messages"><select value={s("compose.forwardAs")} onChange={(e) => set("compose.forwardAs", e.target.value)}><option value="inline">In the text</option><option value="attachment">As an attachment</option></select></Row>
        <h3>Addresses and spelling</h3>
        <Toggle checked={s("compose.autocomplete")} onChange={(v) => set("compose.autocomplete", v)} label="Suggest addresses from my address books while typing" />
        <Toggle checked={s("compose.collectAddresses")} onChange={(v) => set("compose.collectAddresses", v)} label='Add people I write to into "Collected Addresses"' />
        <Toggle checked={s("compose.spellcheck")} onChange={(v) => set("compose.spellcheck", v)} label="Check spelling as I type" />
      </section>
    ),
    privacy: () => (
          <section>
            <h2>Privacy and security</h2>
            <h3>Mail content</h3>
            <Toggle checked={s("privacy.remoteContent")} onChange={(v) => set("privacy.remoteContent", v)} label="Allow remote content (images, fonts) in messages" />
            <div className="indent">
              <div className="muted small">Always allowed for these senders:</div>
              {(s("privacy.remoteAllowed") as string[]).length === 0 && <div className="muted small">None</div>}
              {(s("privacy.remoteAllowed") as string[]).map((a) => (
                <div key={a} className="chip-row">{a} <button className="icon-btn tiny" onClick={() => set("privacy.remoteAllowed", (s("privacy.remoteAllowed") as string[]).filter((x) => x !== a))}><Trash2 size={12} /></button></div>
              ))}
            </div>
            <Toggle checked={s("privacy.trackers")} onChange={(v) => set("privacy.trackers", v)} label="Remove trackers: hidden pictures that report when you read, and words in links that say who you are" />
            <Toggle checked={s("privacy.scamDetect")} onChange={(v) => set("privacy.scamDetect", v)} label="Tell me if a message looks like a scam" />
            <h3>Junk</h3>
            <Toggle checked={s("junk.trustContacts")} onChange={(v) => set("junk.trustContacts", v)} label="Never mark mail from people in my address books as junk" />
            <p className="muted small">Each account has its own junk settings under Accounts &gt; Junk mail.</p>
            <button className="btn" onClick={() => app.openDialog("confirm", { title: "Reset Training Data", text: "Forget everything the junk filter has learned?", okLabel: "Reset", danger: true, onOk: async () => { await api.resetJunk(); app.toast("Junk training data was reset", "ok"); } })}>Reset Training Data</button>
            <BlockedSettings />
            <SmimeSettings />
            <PgpSettings />
            <LockSettings />
            <h3>Saved passwords</h3>
            <table className="simple-table">
              <thead><tr><th>Account</th><th>Server</th><th>Saved</th><th /></tr></thead>
              <tbody>
                {app.accounts.filter((a) => a.kind === "imap" || a.kind === "pop3").map((a) => (
                  <tr key={a.id}><td>{a.name}</td><td>{a.inHost}</td><td>{a.auth === "oauth2" ? (a.oauthSignedIn ? "Sign-in token" : "No") : a.hasPassword ? "Password" : "No"}</td>
                    <td><button className="btn small" disabled={!a.hasPassword} onClick={async () => { await api.saveAccount({ ...a, password: "" }); await app.refresh(); app.toast("Password removed", "ok"); }}>Remove</button></td></tr>
                ))}
                {!app.accounts.some((a) => a.kind === "imap" || a.kind === "pop3") && <tr><td colSpan={4} className="muted">No real mail accounts yet.</td></tr>}
              </tbody>
            </table>
            <h3>Sign-in app keys (OAuth2)</h3>
            <p className="muted small">Tamurt has its own Google and Microsoft sign-in keys built in. Only set your own here if you want to use an app you registered yourself (a desktop app with a loopback redirect).</p>
            {(["google", "microsoft"] as const).map((p) => (
              <div key={p} className="row2">
                <Field label={`${p === "google" ? "Google" : "Microsoft"} client ID`}><input value={keys[`${p}Id`] ?? s(`oauth.${p}.clientId`) ?? ""} onChange={(e) => setKeys({ ...keys, [`${p}Id`]: e.target.value })} /></Field>
                <Field label="Client secret (if required)"><input type="password" value={keys[`${p}Secret`] ?? ""} placeholder={s(`oauth.${p}.clientId`) ? "unchanged" : ""} onChange={(e) => setKeys({ ...keys, [`${p}Secret`]: e.target.value })} /></Field>
              </div>
            ))}
            <button className="btn" onClick={() => {
              (["google", "microsoft"] as const).forEach((p) => {
                if (keys[`${p}Id`] !== undefined) set(`oauth.${p}.clientId`, keys[`${p}Id`]);
                if (keys[`${p}Secret`]) api.setSetting(`oauth.${p}.clientSecret`, keys[`${p}Secret`]);
              });
              app.toast("Sign-in keys saved", "ok");
            }}>Save keys</button>
          </section>
    ),
    calendar: () => (
          <section>
            <h2>Calendar and tasks</h2>
            <h3>Sync with your accounts</h3>
            <p className="muted small">Keep the calendar, contacts and tasks of a Gmail or Outlook account the same in Tamurt, on your phone and on the web (Google Calendar, Contacts and Tasks; Outlook calendar, contacts and To Do). Changes go both ways.</p>
            <CalendarSyncPanel />
            <h3>Today</h3>
            <Field label="Open Tamurt on"><select value={s("app.startOn") || "mail"} onChange={(e) => set("app.startOn", e.target.value)}><option value="mail">Mail</option><option value="today">Today</option></select></Field>
            <Morning />
            <h3>Display</h3>
            <Field label="Start the week on"><select value={s("cal.weekStart")} onChange={(e) => set("cal.weekStart", Number(e.target.value))}>{[0, 1, 6].map((d) => <option key={d} value={d}>{new Date(2023, 0, 1 + d).toLocaleDateString(undefined, { weekday: "long" })}</option>)}</select></Field>
            <Toggle checked={s("cal.weekNumbers")} onChange={(v) => set("cal.weekNumbers", v)} label="Show week numbers" />
            <div className="row2">
              <Field label="Day starts at"><select value={s("cal.dayStart")} onChange={(e) => set("cal.dayStart", Number(e.target.value))}>{Array.from({ length: 13 }, (_, h) => <option key={h} value={h}>{h}:00</option>)}</select></Field>
              <Field label="Day ends at"><select value={s("cal.dayEnd")} onChange={(e) => set("cal.dayEnd", Number(e.target.value))}>{Array.from({ length: 12 }, (_, h) => h + 13).map((h) => <option key={h} value={h}>{h}:00</option>)}</select></Field>
            </div>
            <Field label="Second time zone" hint="Its hours stand beside yours in the day and week, and on each event."><select value={s("cal.zone2") || ""} onChange={(e) => set("cal.zone2", e.target.value)}><option value="">None</option>{allZones().map((z) => <option key={z} value={z}>{z.replace(/_/g, " ")}</option>)}</select></Field>
            <Toggle checked={s("cal.birthdays") !== false} onChange={(v) => set("cal.birthdays", v)} label="Show the birthdays of your contacts" />
            <Field label="Default event length (minutes)"><input type="number" min={5} step={5} className="tiny-input" value={s("cal.defaultLength")} onChange={(e) => set("cal.defaultLength", Number(e.target.value))} /></Field>
            <h3>Reminders</h3>
            <Toggle checked={s("cal.alarmPopups")} onChange={(v) => set("cal.alarmPopups", v)} label="Remind me of events" />
            <Field label="Default reminder"><select value={s("cal.defaultReminder")} onChange={(e) => set("cal.defaultReminder", Number(e.target.value))}>{[[0, "At start"], [5, "5 minutes"], [15, "15 minutes"], [30, "30 minutes"], [60, "1 hour"], [1440, "1 day"]].map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></Field>
          </section>
    ),
    tags: () => <TagsSettings />,
    shortcuts: () => <ShortcutSettings />,
    safety: () => <SafetySettings />,
    about: () => <About />,
  };
  const shownPages = (find ? nav : nav.filter((n) => n.key === sec)).map((n) => (
    <div key={n.key} data-words={n.words} className="settings-page-in">
      {find && <button className="found-in" onClick={() => { setSec(n.key); setQ(""); }}>{n.icon} {n.label} <ChevronRight size={14} /></button>}
      {page[n.key]()}
    </div>
  ));
  const nothing = find && none && <div className="empty-state"><Search size={30} /><p>No setting matches “{find}”.</p></div>;

  if (wide) return (
    <div className="m3-two-pages">
      <div className="m3-page">
        <PhoneTopBar title="Settings" onBack={() => app.selectTab("mail")} />
        <label className="m3-pill-search slim"><Search size={20} /><input value={q} placeholder="Search settings" aria-label="Search settings" onChange={(e) => setQ(e.target.value)} />{q && <button className="m3-icon" title="Clear" onClick={() => setQ("")}><X size={19} /></button>}</label>
        <div className="m3-list settings-home">{nav.map((n) => <div key={n.key} className={!find && (sec || "look") === n.key ? "on" : undefined}><ListRow icon={n.icon} title={n.label} text={n.phone} onClick={() => { setSec(n.key); setQ(""); }} /></div>)}</div>
      </div>
      <main className={"settings-main" + (find ? " finding" : "")} ref={main}>{shownPages}{nothing}</main>
    </div>
  );

  if (phone) {
    const label = nav.find((n) => n.key === sec)?.label;
    return (
      <div className={"m3-page" + (sec ? " m3-enter" : "")} key={sec || "home"}>
        <PhoneTopBar title={label || "Settings"} onBack={sec ? () => setSec(null) : () => app.selectTab("mail")} />
        {!sec && (
          <label className="m3-pill-search slim"><Search size={20} /><input value={q} placeholder="Search settings" aria-label="Search settings" onChange={(e) => setQ(e.target.value)} />
            {q && <button className="m3-icon" title="Clear" onClick={() => setQ("")}><X size={19} /></button>}</label>
        )}
        {sec || find ? <main className={"settings-main" + (find ? " finding" : "")} ref={main}>{shownPages}{nothing}</main> : (
          <div className="m3-list settings-home">
            <div className="m3-card"><h2>Look and layout</h2>{quickLook}
              <Toggle checked={s("view.newestFirst") !== false} onChange={(v) => set("view.newestFirst", v)} label="Newest reply first" />
              <Toggle checked={s("phone.hideBar") !== false} onChange={(v) => set("phone.hideBar", v)} label="Hide the bottom bar while reading" />
              <button className="link-btn" onClick={() => setSec("look")}>All look and layout settings</button>
            </div>
            {nav.filter((n) => n.key !== "look").map((n) => <ListRow key={n.key} icon={n.icon} title={n.label} text={n.phone} onClick={() => setSec(n.key)} />)}
          </div>
        )}
      </div>
    );
  }

  return (
    <div className="settings-page">
      <nav className="settings-nav" aria-label="Settings">
        <button className="back-btn" onClick={() => app.selectTab("mail")}><ArrowLeft size={17} /> Back to mail</button>
        <label className="settings-search"><Search size={15} /><input placeholder="Search settings" aria-label="Search settings" value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") setQ(""); }} />{q && <button className="icon-btn tiny" title="Clear" onClick={() => setQ("")}><X size={14} /></button>}</label>
        <div className="settings-list">
          {nav.map((n, i) => (
            <React.Fragment key={n.key}>
              {(i === 0 || (n.more && !nav[i - 1].more)) && <span className="nav-group">{n.more ? "More" : "Basics"}</span>}
              <button className={"nav-item" + (!find && sec === n.key ? " on" : "")} aria-current={!find && sec === n.key ? "page" : undefined} onClick={() => { setSec(n.key); setQ(""); }}>{n.icon} {n.label}</button>
            </React.Fragment>
          ))}
        </div>
      </nav>
      <main className={"settings-main" + (find ? " finding" : "")} ref={main}>{shownPages}{nothing}</main>
    </div>
  );
}

function Density() {
  const [now, pick] = useDensity();
  return <Seg label="Message list" value={now} onPick={pick} options={DENSITIES} />;
}

/** Android: look for a newer APK on GitHub, download it and open the installer. */
function ApkUpdatePanel() {
  const u = useApkUpdate();
  const busy = u.phase === "checking" || u.phase === "downloading";
  const note = u.phase === "checking" ? "Looking for a new version..."
    : u.phase === "none" ? "You have the latest version."
    : u.phase === "found" ? `Tamurt ${u.update?.version} is available.`
    : u.phase === "downloading" ? `Downloading Tamurt ${u.update?.version}... ${u.pct ?? 0}%`
    : u.phase === "ready" ? `Tamurt ${u.update?.version} is downloading in your browser. When it's done, tap the download to install it.`
    : u.phase === "error" ? u.error : "";
  return (
    <div className="update-panel">
      {u.phase === "found" || u.phase === "ready"
        ? <button className="btn primary" onClick={installApkUpdate}>{u.phase === "ready" ? "Download again" : "Get the update"}</button>
        : <button className="btn" disabled={busy} onClick={() => checkApkUpdate(false)}><RefreshCw size={14} className={busy ? "spin" : ""} /> Check for updates</button>}
      <span className="muted small">{note}</span>
    </div>
  );
}

export function About() {
  const app = useApp();
  return (
    <section className="about">
      <Logo size={72} />
      <h2>Tamurt</h2>
      <p>Version {app.boot?.version} · Published by MrBlizo</p>
      <p className="muted">Mail, contacts, calendar, tasks and notes in one window.</p>
      <div className="btn-row about-help"><HelpButtons small /><button className="btn" onClick={() => app.openDialog("survey")}>Answer a short survey</button></div>
      <p className="muted small">Help and feedback: <a href="mailto:welcome.tamurt@proton.me" onClick={(e) => { e.preventDefault(); api.openExternal("mailto:welcome.tamurt@proton.me"); }}>welcome.tamurt@proton.me</a></p>
      {isAndroid ? <ApkUpdatePanel /> : app.boot?.store ? <p className="muted small">Tamurt from the Microsoft Store is updated by the Store.</p> : <UpdatePanel />}
      <p className="muted small">Your data is stored in: {app.boot?.dataDir}</p>
      <p className="muted small">Free for personal and other noncommercial use (PolyForm Strict License 1.0.0). Copyright 2026 MrBlizo.</p>
      <p className="muted small">Built with Tauri, React, SQLite and the Lucide icon set (ISC licence).</p>
    </section>
  );
}

/** OpenPGP: your keys and the keys of people you write to. */
/** Certificates for S/MIME: your own from a file, other people's from their signed emails. */
function SmimeSettings() {
  const app = useApp();
  const [list, setList] = useState<Cert[]>([]);
  const [file, setFile] = useState<File | null>(null);
  const [pass, setPass] = useState("");
  const [why, setWhy] = useState("");
  const load = () => { api.smimeList().then((l) => setList(l || [])).catch(() => {}); };
  useEffect(load, []);
  const own = list.filter((c) => c.own), others = list.filter((c) => !c.own);
  const day = (t: number) => new Date(t).toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" });
  const add = async () => {
    if (!file) return;
    try { const c = await api.smimeImport(await fileToB64(file), pass); setFile(null); setPass(""); setWhy(""); load(); app.toast(`You can now sign and encrypt as ${c.email}`, "ok"); } catch (e) { setWhy(errText(e)); }
  };
  const remove = (c: Cert) => app.openDialog("confirm", {
    title: c.own ? "Delete your certificate?" : "Remove this certificate?", okLabel: c.own ? "Delete" : "Remove", danger: true,
    text: c.own ? `Without it you can no longer read emails that were encrypted to ${c.email}. Delete it only if you still have the file.` : `You can't send encrypted emails to ${c.email} until they send you a signed one again.`,
    onOk: async () => { await api.smimeDelete(c.id); load(); },
  });
  const row = (c: Cert) => (
    <div key={c.id} className="pgp-key">
      {c.own && <BadgeCheck size={16} />}
      <div className="grow"><div><b>{c.email}</b> {c.name && c.name !== c.email && <span className="muted small">{c.name}</span>}</div>
        <div className={"small " + (c.until < Date.now() ? "danger-text" : "muted")}>Issued by {c.issuer || "unknown"}, {c.until < Date.now() ? `ran out on ${day(c.until)}` : `valid until ${day(c.until)}`}</div></div>
      <button className="icon-btn tiny" title={c.own ? "Delete" : "Remove"} onClick={() => remove(c)}><Trash2 size={13} /></button>
    </div>
  );
  return <>
    <h3>Certificates (S/MIME)</h3>
    <p className="muted small">Many companies and universities sign and encrypt email with certificates. It works with Outlook, Apple Mail and Thunderbird. Your certificate is a .p12 or .pfx file from your employer or a certificate authority.</p>
    <div className="pgp-keys">{own.map(row)}{!own.length && <div className="muted small">You have no certificate in Tamurt.</div>}</div>
    {file ? (
      <form className="pgp-import" onSubmit={(e) => { e.preventDefault(); add(); }}>
        <Field label={`Password of ${file.name}`}><input type="password" autoFocus value={pass} onChange={(e) => setPass(e.target.value)} /></Field>
        {why && <div className="error-text" role="alert">{why}</div>}
        <div className="row-btns"><button type="submit" className="btn primary">Add certificate</button><button type="button" className="btn" onClick={() => { setFile(null); setPass(""); setWhy(""); }}>Cancel</button></div>
      </form>
    ) : <div className="row-btns"><button className="btn" onClick={() => { const i = document.createElement("input"); i.type = "file"; i.accept = isAndroid ? "" : ".p12,.pfx"; i.onchange = () => setFile(i.files?.[0] || null); i.click(); }}>Add my certificate...</button></div>}
    <h4 className="small">Other people's certificates ({others.length})</h4>
    <div className="pgp-keys">{others.map(row)}{!others.length && <div className="muted small">None yet. They come with signed emails.</div>}</div>
  </>;
}

function PgpSettings() {
  const app = useApp();
  const [keys, setKeys] = useState<PgpKey[]>([]);
  const [paste, setPaste] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const load = () => api.pgpList().then(setKeys).catch(() => {});
  useEffect(() => { load(); }, []);
  const own = keys.filter((k) => k.own);
  const others = keys.filter((k) => !k.own);
  const mailAccounts = app.accounts.filter((a) => a.kind === "imap" || a.kind === "pop3");
  const withoutKey = mailAccounts.filter((a) => !own.some((k) => k.email === a.email.toLowerCase()));
  const fp = (f: string) => f.replace(/(.{4})/g, "$1 ").trim();
  const copyPublic = async (k: PgpKey) => {
    const armored = await api.pgpExport(k.id);
    await navigator.clipboard.writeText(armored);
    app.toast("Public key copied. Paste it into an email or give it to the person who wants to write to you.", "ok");
  };
  const savePublic = async (k: PgpKey) => {
    const p = await api.writeTextFile(`${k.email || "key"}-public.asc`, await api.pgpExport(k.id));
    app.toast(`Saved to ${p}`, "ok");
  };
  const remove = (k: PgpKey) => app.openDialog("confirm", {
    title: k.own ? "Delete your key?" : "Remove this key?",
    text: k.own ? `Without this key you can no longer read emails that were encrypted to ${k.email}. Delete it only if you have a copy elsewhere.` : `Remove ${k.email}'s key? You will no longer be able to send them encrypted email.`,
    okLabel: k.own ? "Delete key" : "Remove", danger: true,
    onOk: async () => { await api.pgpDelete(k.id); load(); },
  });
  return (
    <>
      <h3>Encryption (OpenPGP)</h3>
      <p className="muted small">With a key, you can encrypt emails so only the recipients can read them, and sign emails so people can check they came from you. It works with Thunderbird, Proton Mail, GnuPG and other OpenPGP apps. Your public key is sent along with your emails automatically (Autocrypt), so others can write back encrypted.</p>
      <div className="pgp-keys">
        {own.map((k) => (
          <div key={k.id} className="pgp-key">
            <Lock size={16} />
            <div className="grow"><div><b>{k.userIds[0] || k.email}</b> <span className="muted small">your key</span></div><div className="fp">{fp(k.fingerprint)}</div></div>
            <button className="btn small" onClick={() => copyPublic(k)}>Copy public key</button>
            <button className="btn small" onClick={() => savePublic(k)}>Save...</button>
            <button className="icon-btn tiny" title="Delete" onClick={() => remove(k)}><Trash2 size={13} /></button>
          </div>
        ))}
        {own.length === 0 && <div className="muted small">You have no key yet.</div>}
      </div>
      <div className="row-btns">
        {withoutKey.map((a) => (
          <button key={a.id} className="btn" disabled={busy} onClick={async () => {
            setBusy(true);
            try { await api.pgpGenerate(a.id); app.toast(`Key made for ${a.email}`, "ok"); load(); } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(false); }
          }}>Make a key for {a.email}</button>
        ))}
        <button className="btn" onClick={() => setPaste("")}>Import a key...</button>
      </div>
      {paste !== null && (
        <div className="pgp-import">
          <textarea rows={6} placeholder="Paste a key here (it starts with -----BEGIN PGP PUBLIC KEY BLOCK----- or -----BEGIN PGP PRIVATE KEY BLOCK-----)" value={paste} onChange={(e) => setPaste(e.target.value)} />
          <div className="row-btns">
            <button className="btn primary" disabled={!paste.trim()} onClick={async () => {
              try { const n = await api.pgpImport(paste); app.toast(n ? `${n} key${n > 1 ? "s" : ""} imported` : "That key is already in Tamurt", "ok"); setPaste(null); load(); } catch (e) { app.toast(errText(e), "error"); }
            }}>Import</button>
            <button className="btn" onClick={() => setPaste(null)}>Cancel</button>
          </div>
          <p className="muted small">A secret key you import is locked {isAndroid ? "with this phone's secure storage" : "with your Windows account"}, like your passwords. Tamurt never sends it anywhere.</p>
        </div>
      )}
      <h4 className="small">Other people's keys ({others.length})</h4>
      <div className="pgp-keys">
        {others.length === 0 && <div className="muted small">None yet. Keys arrive with emails from people who use OpenPGP, or import one above.</div>}
        {others.map((k) => (
          <div key={k.id} className="pgp-key">
            <div className="grow"><div><b>{k.email}</b> <span className="muted small">{k.source === "autocrypt" ? "came with their email" : "imported"}</span></div><div className="fp">{fp(k.fingerprint)}</div></div>
            <button className="icon-btn tiny" title="Remove" onClick={() => remove(k)}><Trash2 size={13} /></button>
          </div>
        ))}
      </div>
    </>
  );
}

/** Android: scheduled checks with Tamurt closed (WorkManager). */
function BackgroundToggle() {
  const app = useApp();
  const on = app.setting<boolean>("android.background") !== false;
  const change = async (v: boolean) => {
    try { await invoke("set_background_checks", { on: v }); app.setSetting("android.background", v); }
    catch (e) { app.toast(errText(e), "error"); }
  };
  return <Toggle checked={on} onChange={change} label="Also check every 15 minutes or so while Tamurt is closed" />;
}

/** Asks the home screen for a widget. Xiaomi's says nothing at all when Tamurt may not ask. */
async function addWidget(app: ReturnType<typeof useApp>, kind: string) {
  let asked = false;
  const seen = () => { asked = true; };
  window.addEventListener("blur", seen);
  document.addEventListener("visibilitychange", seen);
  try {
    await api.addWidget(kind);
    await new Promise((r) => setTimeout(r, 1800));
    if (asked) return;
    const p = await api.phoneState().catch(() => null);
    app.openDialog("confirm", p?.xiaomi
      ? { title: "Is the widget there?", text: "If your home screen has no new widget, this phone doesn't let Tamurt add one yet: allow \"Home screen shortcuts\" and try again. Or hold an empty place on the home screen, tap Widgets, and choose Tamurt.", okLabel: "Open permissions", onOk: () => invoke("open_android_settings", { which: "shortcuts" }) }
      : { title: "Is the widget there?", text: "If your home screen has no new widget, hold an empty place on it, tap Widgets, and choose Tamurt.", okLabel: "OK", onOk: () => {} });
  } catch (e) { app.toast(errText(e), "info"); } finally {
    window.removeEventListener("blur", seen);
    document.removeEventListener("visibilitychange", seen);
  }
}

/** Android: keep the connection open so new mail arrives within seconds, like Gmail. */
function InstantMail() {
  const app = useApp();
  const on = app.setting<boolean>("android.instant") !== false;
  const change = async (v: boolean) => {
    try { await invoke("set_instant_mail", { on: v }); app.setSetting("android.instant", v); }
    catch (e) { app.toast(String(e), "error"); }
  };
  const open = (which: string) => invoke("open_android_settings", { which }).catch((e) => app.toast(String(e), "error"));
  return (
    <>
      <Toggle checked={on} onChange={change} label="Instant new mail, like Gmail (keeps Tamurt's mail connection open)" />
      {on && (
        <p className="muted small">
          Android shows a silent notice while the connection is open. You can hide it and new mail still comes instantly.{" "}
          <button className="link-btn" onClick={() => open("notice")}>Hide the notice</button>
        </p>
      )}
      <RunInBackground />
    </>
  );
}

function AutostartToggle() {
  const app = useApp();
  const [on, setOn] = useState(false);
  useEffect(() => { if (!app.boot?.store) autostartIsOn().then(setOn).catch(() => {}); }, []);
  const change = async (v: boolean) => {
    try { await (v ? autostartOn() : autostartOff()); setOn(v); }
    catch (e) { app.toast(`Couldn't change the Windows startup setting: ${e}`, "error"); }
  };
  return (
    <>
      {app.boot?.store
        ? <p className="muted small">To start Tamurt when you sign in, turn it on in Windows Settings &gt; Apps &gt; Startup.</p>
        : <Toggle checked={on} onChange={change} label="Start Tamurt when I sign in to Windows (in the notification area)" />}
      <Toggle checked={app.setting<boolean>("app.closeToTray")} onChange={(v) => app.setSetting("app.closeToTray", v)}
        label="Keep Tamurt running in the notification area when I close the window, so new mail still arrives" />
    </>
  );
}

/** Windows only lets you pick a default app in its own settings: this shows the state and opens that page. */
function DefaultMail() {
  const app = useApp();
  const [is, setIs] = useState("");
  useEffect(() => {
    const ask = () => api.defaultMailApp().then((v) => setIs(v || "")).catch(() => {});
    ask();
    window.addEventListener("focus", ask); // back from Windows Settings
    return () => window.removeEventListener("focus", ask);
  }, []);
  if (!is) return null;
  return is === "yes"
    ? <p className="default-mail"><Check size={15} className="ok-icon" /> Tamurt is your default mail app: email links open here.</p>
    : <p className="default-mail"><button className="btn" onClick={() => api.openDefaultApps().catch((e) => app.toast(errText(e), "error"))}><Mail size={15} /> Make Tamurt the default mail app</button>
        <span className="muted small">Opens Windows Settings. Next to MAILTO, choose Tamurt.</span></p>;
}

function UpdatePanel() {
  const app = useApp();
  const u = useUpdate();
  const busy = u.phase === "checking" || u.phase === "downloading" || u.phase === "installing";
  const status =
    u.phase === "checking" ? "Checking GitHub for a new version…"
    : u.phase === "downloading" ? `Downloading Tamurt ${u.version}… ${u.percent}%`
    : u.phase === "ready" ? `Tamurt ${u.version} is downloaded and ready to install.`
    : u.phase === "installing" ? `Installing Tamurt ${u.version}…`
    : u.phase === "upToDate" ? "You have the latest version."
    : u.phase === "error" ? u.message
    : "";
  return (
    <div className="update-panel">
      <div className="row">
        {u.phase === "ready"
          ? <button className="btn primary" onClick={() => installAndRestart()}>Restart to update</button>
          : <button className="btn" disabled={busy} onClick={() => checkForUpdate(true)}><RefreshCw size={14} /> Check for updates</button>}
        {status && <span className={u.phase === "error" ? "danger-text small" : "muted small"}>{status}</span>}
      </div>
      <Toggle checked={app.setting<boolean>("app.autoUpdate")} onChange={(v) => app.setSetting("app.autoUpdate", v)} label="Check for updates automatically and download them in the background" />
      {u.phase === "ready" && u.notes && <pre className="update-notes">{u.notes}</pre>}
    </div>
  );
}

function TagsSettings() {
  const app = useApp();
  const [editing, setEditing] = useState<{ id: number; data: Tag } | null>(null);
  const recs = [...app.tagRecs].sort((a, b) => (a.data.order ?? 0) - (b.data.order ?? 0));
  const save = async () => {
    if (!editing || !editing.data.name.trim()) return;
    const key = editing.data.key || editing.data.name.toLowerCase().replace(/[^a-z0-9]+/g, "") + Date.now().toString(36).slice(-3);
    await api.saveRecord({ id: editing.id, kind: "tag", parentId: 0, data: { ...editing.data, key, order: editing.data.order ?? recs.length } });
    setEditing(null);
    await app.refresh();
  };
  return (
    <section>
      <h2>Tags, rules and quick steps</h2>
      <h3>Rules</h3>
      <p className="muted small">Rules sort, tag and clean up new mail by themselves.</p>
      <button className="btn" onClick={() => app.openDialog("filters")}><Filter size={14} /> Open the rules</button>
      <h3>Quick steps</h3>
      <p className="muted small">Several actions in one click, such as tag, reply and archive.</p>
      <button className="btn" onClick={() => app.openDialog("quickSteps")}><Zap size={14} /> Open the quick steps</button>
      <h3>Tags</h3>
      <p className="muted small">Tags color and group messages. Press 1-9 on a message to toggle the tag in that position, 0 to remove all.</p>
      <div className="tag-list">
        {recs.map((r, i) => (
          <div key={r.id} className="tag-row">
            <span className="tag-num">{i < 9 ? i + 1 : ""}</span>
            <span className="tag-chip" style={{ background: r.data.color }}>{r.data.name}</span>
            <div className="grow" />
            <button className="btn small" onClick={() => setEditing({ id: r.id, data: r.data })}>Edit</button>
            <button className="btn small" disabled={i === 0} onClick={async () => { const prev = recs[i - 1]; await api.saveRecord({ ...r, data: { ...r.data, order: i - 1 } }); await api.saveRecord({ ...prev, data: { ...prev.data, order: i } }); app.refresh(); }}>Up</button>
            <button className="btn small danger" onClick={async () => { await api.deleteRecord(r.id); app.refresh(); }}><Trash2 size={12} /></button>
          </div>
        ))}
      </div>
      {editing ? (
        <div className="tag-edit">
          <Field label="Tag name"><input autoFocus value={editing.data.name} onChange={(e) => setEditing({ ...editing, data: { ...editing.data, name: e.target.value } })} onKeyDown={(e) => e.key === "Enter" && save()} /></Field>
          <Field label="Color"><input type="color" value={editing.data.color} onChange={(e) => setEditing({ ...editing, data: { ...editing.data, color: e.target.value } })} /></Field>
          <div className="form-actions"><button className="btn" onClick={() => setEditing(null)}>Cancel</button><button className="btn primary" onClick={save}>Save</button></div>
        </div>
      ) : (
        <button className="btn" onClick={() => setEditing({ id: 0, data: { key: "", name: "", color: "#0e9f9a" } })}><Plus size={14} /> Add Tag</button>
      )}
    </section>
  );
}

export function TagEditDialogBody({ onDone }: { onDone: (t: Tag) => void }) {
  const [name, setName] = useState("");
  const [color, setColor] = useState("#2f6fd6");
  return (
    <>
      <Field label="Tag name"><input autoFocus value={name} onChange={(e) => setName(e.target.value)} /></Field>
      <Field label="Color"><input type="color" value={color} onChange={(e) => setColor(e.target.value)} /></Field>
      <div className="form-actions"><button className="btn primary" disabled={!name.trim()} onClick={() => onDone({ key: name.toLowerCase().replace(/[^a-z0-9]+/g, "") + Date.now().toString(36).slice(-3), name: name.trim(), color })}>Create Tag</button></div>
    </>
  );
}

