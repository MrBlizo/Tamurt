import React, { useEffect, useMemo, useState } from "react";
import { Check, Settings as Gear, PenLine, Lock, CalendarDays, Search, Tag as TagIcon, Keyboard, Info, Plus, Trash2, Mail, Bell, RefreshCw, UserCog, UserPlus, ShieldCheck } from "lucide-react";
import { checkForUpdate, installAndRestart, useUpdate } from "../updater";
import { disable as autostartOff, enable as autostartOn, isEnabled as autostartIsOn } from "@tauri-apps/plugin-autostart";
import { LockSettings } from "./Productivity";
import { invoke } from "@tauri-apps/api/core";
import { api, errText, PgpKey, Tag } from "../api";
import { useApp } from "../store";
import { isAndroid, usePhone } from "../util";
import { ListRow, PhoneTopBar } from "./Phone";
import { CalendarSyncPanel } from "./Calendar";
import { Field, Toggle } from "./Dialog";
import { Logo } from "./Logo";
import { checkApkUpdate, installApkUpdate, useApkUpdate } from "./UpdateBanner";

import { BlockedSettings } from "./Everyday";
import { SafetySettings } from "./Safety";
export const SHORTCUTS: [string, [string, string][]][] = [
  ["General", [
    ["Ctrl+N", "Write a new message"], ["F5", "Get new messages"], ["Ctrl+K", "Command palette: actions, folders and emails"], ["/", "Search everywhere"], ["Ctrl+Shift+K", "Quick filter"],
    ["Ctrl+Tab / Ctrl+Shift+Tab", "Next / previous tab"], ["Ctrl+W", "Close tab"], ["Ctrl+Z", "Undo move or delete"], ["Alt", "Show the menu bar"],
    ["Ctrl+1 ... Ctrl+5", "Mail, Address Book, Calendar, Tasks, Settings"], ["Ctrl+Shift+B", "Address Book"], ["Ctrl+Shift+C", "Calendar"], ["Ctrl+Shift+D", "Tasks"],
    ["F8", "Show / hide the message pane"], ["F9", "Show / hide the Today pane (contacts sidebar in compose)"], ["Ctrl+Shift+O", "Toggle offline mode"], ["F1", "Keyboard shortcuts"],
  ]],
  ["Reading mail", [
    ["Up / Down", "Previous / next message"], ["F / B", "Next / previous message"], ["N / P", "Next / previous unread message"], ["T", "Next unread thread"],
    ["Enter", "Open message in a new tab"], ["Shift+Enter", "Open message in a new window"], ["M", "Mark read / unread"], ["R", "Mark thread as read"], ["Shift+C", "Mark folder as read"], ["S", "Star / unstar"], ["Z", "Snooze"],
    ["I", "Pin / unpin"], ["Shift+M", "Mute / unmute the conversation"], ["E", "Write a note"], ["Shift+B", "Block the sender"], ["Ctrl+Shift+1 ... 9", "Run a quick step"], ["1 ... 9", "Toggle tag"], ["0", "Remove all tags"], ["J / Shift+J", "Mark as junk / not junk"], ["A", "Archive"], ["Delete", "Delete (Shift+Delete: permanently)"],
    ["* / \\", "Expand / collapse all threads"], ["Left / Right", "Collapse / expand thread"], ["Ctrl+A", "Select all"], ["Ctrl+F", "Find in this message"],
    ["Ctrl+U", "View message source"], ["Ctrl+S", "Save message as file"], ["Ctrl+P", "Print"], ["Ctrl+Shift+P", "Save as PDF"], ["Ctrl+E", "Edit as new message"],
  ]],
  ["Replying", [["Ctrl+R", "Reply"], ["Ctrl+Shift+R", "Reply to all"], ["Ctrl+L", "Forward"]]],
  ["Writing", [
    ["Ctrl+Enter", "Send now"], ["Ctrl+Shift+Enter", "Send later (Outbox)"], ["Ctrl+S", "Save draft"], ["Ctrl+Shift+A", "Attach files"],
    ["Ctrl+B / I / U", "Bold / italic / underline"], ["Ctrl+K", "Insert link"], ["F9", "Contacts sidebar"], ["Ctrl+W", "Close the message"],
  ]],
];

const PHONE_HINT: Record<string, string> = {
  general: "Theme, text size, new mail",
  reading: "Opening and marking mail",
  composition: "Writing, replies, signature",
  privacy: "Pictures, junk, lock, encryption",
  safety: "Backup, restore, accounts from your computer, encryption",
  calendar: "Sync calendar, contacts and tasks; week start, reminders",
  tags: "Names and colours",
  about: "Version and updates",
};

type Sec = "general" | "reading" | "composition" | "privacy" | "safety" | "calendar" | "tags" | "shortcuts" | "about";

export function SettingsTab({ params }: { params?: any }) {
  const app = useApp();
  const phone = usePhone();
  const [sec, setSec] = useState<Sec | null>(params?.section || (phone ? null : "general"));
  const [q, setQ] = useState("");
  const s = (k: string) => app.setting<any>(k);
  const set = app.setSetting;
  const [keys, setKeys] = useState<Record<string, string>>({});
  useEffect(() => { if (params?.section) setSec(params.section); }, [params?.section]);

  const nav: [Sec, string, React.ReactNode, string][] = [
    ["general", "General", <Gear size={16} />, "theme density font size startup notifications sound alert offline language"],
    ["reading", "Reading & Display", <Mail size={16} />, "mark read open messages tab layout cards table threads"],
    ["composition", "Composition", <PenLine size={16} />, "html font reply quote signature forward attachment reminder spelling autocomplete collect addresses autosave"],
    ["privacy", "Privacy & Security", <Lock size={16} />, "remote content junk scam passwords oauth sign-in keys encryption openpgp pgp gpg sign"],
    ["safety", "Backup & Safety", <ShieldCheck size={16} />, "backup restore encrypt encryption move phone qr code export database"],
    ["calendar", "Calendar", <CalendarDays size={16} />, "week start day starts ends reminder alarm length week numbers today"],
    ["tags", "Tags", <TagIcon size={16} />, "tags colors labels"],
    ["shortcuts", "Keyboard Shortcuts", <Keyboard size={16} />, "keys keyboard shortcuts"],
    ["about", "About Tamurt", <Info size={16} />, "version about data folder"],
  ];
  if (phone) nav.splice(nav.findIndex(([k]) => k === "shortcuts"), 1);
  const matches = q ? nav.filter(([, l, , kw]) => `${l} ${kw}`.toLowerCase().includes(q.toLowerCase())) : nav;

  const sections = (
    <>
        {sec === "general" && (
          <section>
            <h2>General</h2>
            <h3>Appearance</h3>
            <Field label="Theme">
              <div className="seg">{[["light", "Light"], ["dark", "Dark"], ["system", "System"]].map(([v, l]) => <button key={v} className={s("app.theme") === v ? "on" : ""} onClick={() => set("app.theme", v)}>{l}</button>)}</div>
            </Field>
            <Field label="Density">
              <div className="seg">{[["compact", "Compact"], ["normal", "Normal"], ["relaxed", "Relaxed"]].map(([v, l]) => <button key={v} className={s("app.density") === v ? "on" : ""} onClick={() => set("app.density", v)}>{l}</button>)}</div>
            </Field>
            <Field label="Animations" hint="Windows and Android can also ask for less motion in their own settings; Tamurt follows that.">
              <div className="seg">{[["full", "Full"], ["reduced", "Reduced"]].map(([v, l]) => <button key={v} className={s("app.motion") === v ? "on" : ""} onClick={() => set("app.motion", v)}>{l}</button>)}</div>
            </Field>
            <Field label="Font size"><input type="range" min={11} max={17} value={s("app.fontSize")} onChange={(e) => set("app.fontSize", Number(e.target.value))} /> <span className="muted">{s("app.fontSize")} px</span></Field>
            <h3>{isAndroid ? "New mail" : "Startup"}</h3>
            {isAndroid ? <><InstantMail /><BackgroundToggle /></> : <><AutostartToggle /><DefaultMail /></>}
            {!phone && (
              <>
                <h3>Layout</h3>
                <Toggle checked={s("view.menuBar")} onChange={(v) => set("view.menuBar", v)} label="Always show the menu bar (Alt shows it temporarily)" />
                <Toggle checked={s("view.spaces")} onChange={(v) => set("view.spaces", v)} label="Show the spaces toolbar" />
                <Toggle checked={s("view.statusBar")} onChange={(v) => set("view.statusBar", v)} label="Show the status bar" />
                <Toggle checked={s("view.todayPane")} onChange={(v) => set("view.todayPane", v)} label="Show the Today pane" />
              </>
            )}
            <h3><Bell size={15} /> Incoming mail</h3>
            <Toggle checked={s("notify.alert")} onChange={(v) => set("notify.alert", v)} label="Show an alert when new messages arrive" />
            <div className="inline-field indent">Show the alert for <input type="number" className="tiny-input" min={2} max={60} value={s("notify.seconds")} onChange={(e) => set("notify.seconds", Number(e.target.value))} /> seconds</div>
            <Toggle checked={s("notify.showPreview")} onChange={(v) => set("notify.showPreview", v)} label="Show sender, subject and a preview in the alert" />
            <Toggle checked={s("notify.sound")} onChange={(v) => set("notify.sound", v)} label="Play a sound" />
            <Toggle checked={s("notify.primaryOnly")} onChange={(v) => set("notify.primaryOnly", v)} label="Only for real mail: promotions, social, updates and forums arrive quietly" />
            <button className="btn small indent" onClick={() => app.openTab({ id: "mail", kind: "mail", title: "Mail" })} style={{ display: "none" }} />
            <h3>Network</h3>
            <Toggle checked={s("app.offline")} onChange={(v) => set("app.offline", v)} label="Work offline (messages you send wait in the Outbox)" />
          </section>
        )}
        {sec === "reading" && (
          <section>
            <h2>Reading & Display</h2>
            <Field label="Mark messages as read">
              <select value={s("read.markRead")} onChange={(e) => set("read.markRead", e.target.value)}>
                <option value="immediately">Immediately on display</option><option value="delay">After a delay</option><option value="never">Never (only by hand)</option>
              </select>
            </Field>
            {s("read.markRead") === "delay" && <div className="inline-field indent">After <input type="number" className="tiny-input" min={1} value={s("read.markReadDelay")} onChange={(e) => set("read.markReadDelay", Number(e.target.value))} /> seconds</div>}
            <Field label="Mail layout">
              <div className="seg">{[["classic", "Classic"], ["wide", "Wide"], ["vertical", "Vertical"]].map(([v, l]) => <button key={v} className={s("view.layout") === v ? "on" : ""} onClick={() => set("view.layout", v)}>{l}</button>)}</div>
            </Field>
            <Field label="Message list">
              <div className="seg">{[["table", "Table"], ["cards", "Cards"]].map(([v, l]) => <button key={v} className={s("view.listMode") === v ? "on" : ""} onClick={() => set("view.listMode", v)}>{l}</button>)}</div>
            </Field>
            {!isAndroid && <Field label="Double-click or Enter opens an email in"><select value={s("read.openIn")} onChange={(e) => set("read.openIn", e.target.value)}><option value="tab">A new tab</option><option value="window">A window of its own</option></select></Field>}
            <Toggle checked={s("view.threaded")} onChange={(v) => set("view.threaded", v)} label="Group messages into conversations (threads)" />
            <Field label="Display message body as">
              <select value={s("view.bodyAs")} onChange={(e) => set("view.bodyAs", e.target.value)}><option value="html">Original HTML</option><option value="simple">Simple HTML</option><option value="plain">Plain text</option></select>
            </Field>
            <Field label="Message zoom"><input type="range" min={70} max={200} step={10} value={s("view.zoom")} onChange={(e) => set("view.zoom", Number(e.target.value))} /> <span className="muted">{s("view.zoom")}%</span></Field>
          </section>
        )}
        {sec === "composition" && (
          <section>
            <h2>Composition</h2>
            <h3>Composing</h3>
            <Toggle checked={s("compose.html")} onChange={(v) => set("compose.html", v)} label="Compose new messages in rich text (HTML)" />
            {!isAndroid && <Toggle checked={s("compose.ownWindow")} onChange={(v) => set("compose.ownWindow", v)} label="Write emails in a window of their own" />}
            <div className="row2">
              <Field label="Default font"><select value={s("compose.font")} onChange={(e) => set("compose.font", e.target.value)}>{["Segoe UI", "Arial", "Georgia", "Verdana", "Times New Roman", "Consolas"].map((f) => <option key={f}>{f}</option>)}</select></Field>
              <Field label="Text color"><input type="color" value={s("compose.color")} onChange={(e) => set("compose.color", e.target.value)} /></Field>
            </div>
            <Field label="Auto-save every (minutes, 0 = off)"><input type="number" min={0} className="tiny-input" value={s("compose.autosaveMinutes")} onChange={(e) => set("compose.autosaveMinutes", Number(e.target.value))} /></Field>
            <h3>Replying</h3>
            <Field label="When replying, start my reply">
              <select value={s("compose.replyPosition")} onChange={(e) => set("compose.replyPosition", e.target.value)}><option value="above">Above the quote</option><option value="below">Below the quote</option></select>
            </Field>
            <Toggle checked={s("compose.sigBelowQuote")} onChange={(v) => set("compose.sigBelowQuote", v)} label="Place my signature below the quote" />
            <Field label="Forward messages">
              <select value={s("compose.forwardAs")} onChange={(e) => set("compose.forwardAs", e.target.value)}><option value="inline">Inline</option><option value="attachment">As attachment</option></select>
            </Field>
            <h3>Addressing</h3>
            <Toggle checked={s("compose.autocomplete")} onChange={(v) => set("compose.autocomplete", v)} label="Suggest addresses from my address books while typing" />
            <Toggle checked={s("compose.collectAddresses")} onChange={(v) => set("compose.collectAddresses", v)} label='Add people I write to into "Collected Addresses"' />
            <h3>Spelling & attachments</h3>
            <Toggle checked={s("compose.spellcheck")} onChange={(v) => set("compose.spellcheck", v)} label="Check spelling as I type" />
            <Toggle checked={s("compose.attachReminder")} onChange={(v) => set("compose.attachReminder", v)} label="Remind me about missing attachments" />
            <Field label="Attachment words"><input value={s("compose.attachKeywords")} onChange={(e) => set("compose.attachKeywords", e.target.value)} /></Field>
            <h3>Sending</h3>
            <Field label="Undo send" hint="After you press Send, the email waits this long, so you can take it back.">
              <select value={s("compose.undoSeconds")} onChange={(e) => set("compose.undoSeconds", Number(e.target.value))}>
                {[[0, "Off (send right away)"], [5, "5 seconds"], [10, "10 seconds"], [20, "20 seconds"], [30, "30 seconds"]].map(([v, l]) => <option key={v} value={v}>{l}</option>)}
              </select>
            </Field>
          </section>
        )}
        {sec === "privacy" && (
          <section>
            <h2>Privacy & Security</h2>
            <h3>Mail content</h3>
            <Toggle checked={s("privacy.remoteContent")} onChange={(v) => set("privacy.remoteContent", v)} label="Allow remote content (images, fonts) in messages" />
            <div className="indent">
              <div className="muted small">Always allowed for these senders:</div>
              {(s("privacy.remoteAllowed") as string[]).length === 0 && <div className="muted small">None</div>}
              {(s("privacy.remoteAllowed") as string[]).map((a) => (
                <div key={a} className="chip-row">{a} <button className="icon-btn tiny" onClick={() => set("privacy.remoteAllowed", (s("privacy.remoteAllowed") as string[]).filter((x) => x !== a))}><Trash2 size={12} /></button></div>
              ))}
            </div>
            <Toggle checked={s("privacy.scamDetect")} onChange={(v) => set("privacy.scamDetect", v)} label="Tell me if a message looks like a scam" />
            <h3>Junk</h3>
            <Toggle checked={s("junk.trustContacts")} onChange={(v) => set("junk.trustContacts", v)} label="Never mark mail from people in my address books as junk" />
            <p className="muted small">Per-account junk settings are in Account Settings &gt; Junk Settings.</p>
            <button className="btn" onClick={() => app.openDialog("confirm", { title: "Reset Training Data", text: "Forget everything the junk filter has learned?", okLabel: "Reset", danger: true, onOk: async () => { await api.resetJunk(); app.toast("Junk training data was reset", "ok"); } })}>Reset Training Data</button>
            <BlockedSettings />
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
        )}
        {sec === "calendar" && (
          <section>
            <h2>Calendar</h2>
            <h3>Sync with your accounts</h3>
            <p className="muted small">Keep the calendar, contacts and tasks of a Gmail or Outlook account the same in Tamurt, on your phone and on the web (Google Calendar, Contacts and Tasks; Outlook calendar, contacts and To Do). Changes go both ways.</p>
            <CalendarSyncPanel />
            <h3>Display</h3>
            <Field label="Start the week on"><select value={s("cal.weekStart")} onChange={(e) => set("cal.weekStart", Number(e.target.value))}>{[0, 1, 6].map((d) => <option key={d} value={d}>{new Date(2023, 0, 1 + d).toLocaleDateString(undefined, { weekday: "long" })}</option>)}</select></Field>
            <Toggle checked={s("cal.weekNumbers")} onChange={(v) => set("cal.weekNumbers", v)} label="Show week numbers" />
            <div className="row2">
              <Field label="Day starts at"><select value={s("cal.dayStart")} onChange={(e) => set("cal.dayStart", Number(e.target.value))}>{Array.from({ length: 13 }, (_, h) => <option key={h} value={h}>{h}:00</option>)}</select></Field>
              <Field label="Day ends at"><select value={s("cal.dayEnd")} onChange={(e) => set("cal.dayEnd", Number(e.target.value))}>{Array.from({ length: 12 }, (_, h) => h + 13).map((h) => <option key={h} value={h}>{h}:00</option>)}</select></Field>
            </div>
            <Field label="Default event length (minutes)"><input type="number" min={5} step={5} className="tiny-input" value={s("cal.defaultLength")} onChange={(e) => set("cal.defaultLength", Number(e.target.value))} /></Field>
            <h3>Reminders</h3>
            <Toggle checked={s("cal.alarmPopups")} onChange={(v) => set("cal.alarmPopups", v)} label="Show reminder pop-ups" />
            <Field label="Default reminder"><select value={s("cal.defaultReminder")} onChange={(e) => set("cal.defaultReminder", Number(e.target.value))}>{[[0, "At start"], [5, "5 minutes"], [15, "15 minutes"], [30, "30 minutes"], [60, "1 hour"], [1440, "1 day"]].map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></Field>
          </section>
        )}
        {sec === "tags" && <TagsSettings />}
        {sec === "shortcuts" && (
          <section>
            <h2>Keyboard Shortcuts</h2>
            {SHORTCUTS.map(([group, list]) => (
              <div key={group}>
                <h3>{group}</h3>
                <table className="simple-table keys">
                  <tbody>{list.map(([k, d]) => <tr key={k}><td><kbd>{k}</kbd></td><td>{d}</td></tr>)}</tbody>
                </table>
              </div>
            ))}
          </section>
        )}
        {sec === "safety" && <SafetySettings />}
        {sec === "about" && <About />}
    </>
  );

  if (phone) {
    if (!sec) {
      return (
        <div className="m3-page">
          <PhoneTopBar title="Settings" />
          <div className="m3-list">
            {nav.map(([k, l, ic]) => <ListRow key={k} icon={ic} title={l} text={PHONE_HINT[k]} onClick={() => setSec(k)} />)}
            <ListRow icon={<UserCog size={20} />} title="Email accounts" text="Server settings, sign-in, Focused Inbox" onClick={() => app.openTab({ id: "accountSettings", kind: "accountSettings", title: "Account Settings" })} />
            <ListRow icon={<UserPlus size={20} />} title="Add an email account" onClick={() => app.openDialog("accountWizard")} />
          </div>
        </div>
      );
    }
    const label = nav.find(([k]) => k === sec)?.[1] ?? "Settings";
    return (
      <div className="m3-page m3-enter" key={sec}>
        <PhoneTopBar title={label} onBack={() => setSec(null)} />
        <main className="settings-main">{sections}</main>
      </div>
    );
  }

  return (
    <div className="settings-page">
      <aside className="settings-nav">
        <div className="settings-search"><Search size={14} /><input placeholder="Find in Settings" value={q} onChange={(e) => setQ(e.target.value)} /></div>
        {matches.map(([k, l, ic]) => <div key={k} className={"nav-item" + (sec === k ? " on" : "")} onClick={() => setSec(k)}>{ic} {l}</div>)}
        <div className="nav-actions">
          <button className="btn" onClick={() => app.openTab({ id: "accountSettings", kind: "accountSettings", title: "Account Settings" })}>Account Settings</button>
        </div>
      </aside>
      <main className="settings-main">
        {sections}
      </main>
    </div>
  );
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
      <p className="muted">Mail, contacts, calendar and tasks in one window.</p>
      <p className="muted small">Help and feedback: <a href="mailto:welcome.tamurt@proton.me" onClick={(e) => { e.preventDefault(); api.openExternal("mailto:welcome.tamurt@proton.me"); }}>welcome.tamurt@proton.me</a></p>
      {isAndroid ? <ApkUpdatePanel /> : app.boot?.store ? <p className="muted small">Tamurt from the Microsoft Store is updated by the Store.</p> : <UpdatePanel />}
      <p className="muted small">Your data is stored in: {app.boot?.dataDir}</p>
      <p className="muted small">Built with Tauri, React, SQLite and the Lucide icon set (ISC licence).</p>
    </section>
  );
}

/** OpenPGP: your keys and the keys of people you write to. */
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
      <p className="muted small">
        If notifications still come late, let Tamurt run in the background (phones like Xiaomi pause apps to save battery).{" "}
        <button className="link-btn" onClick={() => open("battery")}>Battery settings</button>
      </p>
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
      <h2>Tags</h2>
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

export const _unused = { useMemo, errText };
