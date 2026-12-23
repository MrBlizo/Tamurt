import React, { useState } from "react";
import { ExternalLink } from "lucide-react";
import { api, errText } from "../api";
import { useApp } from "../store";
import { Dialog, Field } from "./Dialog";

interface Provider { key: string; name: string; calendars: string; contacts?: string; user: string; note: string; link?: string; own?: boolean }
const PROVIDERS: Provider[] = [
  { key: "icloud", name: "iCloud", calendars: "https://caldav.icloud.com", contacts: "https://contacts.icloud.com", user: "Apple Account email", note: "Apple wants an app-specific password here, not your normal one. Make one at account.apple.com, under Sign-In and Security.", link: "https://account.apple.com" },
  { key: "nextcloud", name: "Nextcloud", calendars: "", user: "User name", own: true, note: "With two-step sign-in, make an app password in Nextcloud: Settings, Security, Devices and sessions." },
  { key: "fastmail", name: "Fastmail", calendars: "https://caldav.fastmail.com", contacts: "https://carddav.fastmail.com", user: "Fastmail address", note: "Fastmail wants an app password. Make one in Fastmail: Settings, Privacy and Security." },
  { key: "mailbox", name: "mailbox.org", calendars: "https://dav.mailbox.org", user: "mailbox.org address", note: "Use your mailbox.org password." },
  { key: "gmx", name: "GMX", calendars: "https://caldav.gmx.net", contacts: "https://carddav.gmx.net", user: "GMX address", note: "With two-step sign-in, make an app password in your GMX account." },
  { key: "webde", name: "WEB.DE", calendars: "https://caldav.web.de", contacts: "https://carddav.web.de", user: "WEB.DE address", note: "With two-step sign-in, make an app password in your WEB.DE account." },
  { key: "other", name: "Another server", calendars: "", user: "User name", own: true, note: "Your provider calls this address CalDAV. Often the server's name is enough, such as cloud.example.com." },
];

/** Adds the calendars, tasks and contacts of a CalDAV server. */
export function DavDialog({ onClose, provider }: { onClose: () => void; provider?: string }) {
  const app = useApp();
  const [p, setP] = useState(PROVIDERS.find((x) => x.key === provider) || PROVIDERS[0]);
  const [f, setF] = useState({ server: "", contacts: "", user: "", password: "", name: "" });
  const [busy, setBusy] = useState(false);
  const [why, setWhy] = useState("");
  const set = (k: keyof typeof f) => (e: React.ChangeEvent<HTMLInputElement>) => setF({ ...f, [k]: e.target.value });
  const add = async () => {
    setBusy(true); setWhy("");
    try {
      const msg = await api.davAdd({ name: f.name.trim() || (p.own ? "" : `${p.name} (${f.user.trim()})`), calendars: p.own ? f.server : p.calendars, contacts: p.own ? f.contacts : p.contacts || "", username: f.user, password: f.password });
      app.toast(msg, "ok");
      await app.refresh(); app.invalidate(); onClose();
    } catch (e) { setWhy(errText(e)); } finally { setBusy(false); }
  };
  return (
    <Dialog title="Add calendars and contacts" onClose={onClose} width={520}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={busy || !f.user.trim() || !f.password || (p.own && !f.server.trim())} onClick={add}>{busy ? "Signing in..." : "Add"}</button></>}>
      <div className="provider-picks" role="radiogroup" aria-label="Where your calendar is">
        {PROVIDERS.map((x) => <button key={x.key} role="radio" aria-checked={x.key === p.key} className={"provider-pick" + (x.key === p.key ? " on" : "")} onClick={() => { setP(x); setWhy(""); }}>{x.name}</button>)}
      </div>
      <p className="muted small">{p.note}{p.link && <> <button className="link-btn" onClick={() => api.openExternal(p.link!)}>Open the page <ExternalLink size={12} /></button></>}</p>
      <form onSubmit={(e) => { e.preventDefault(); add(); }}>
        {p.own && <Field label="Server address"><input autoFocus value={f.server} onChange={set("server")} placeholder="cloud.example.com" autoCapitalize="none" spellCheck={false} /></Field>}
        <Field label={p.user}><input value={f.user} onChange={set("user")} autoCapitalize="none" spellCheck={false} autoComplete="username" /></Field>
        <Field label="Password"><input type="password" value={f.password} onChange={set("password")} autoComplete="current-password" /></Field>
        {p.own && <Field label="Name in Tamurt (optional)"><input value={f.name} onChange={set("name")} placeholder="Work" /></Field>}
        <button type="submit" hidden />
      </form>
      {why && <p className="error-text" role="alert">{why}</p>}
      <p className="muted small">Events, tasks and contacts then stay the same here and there. The password is kept encrypted on this device.</p>
    </Dialog>
  );
}

/** Subscribes to a calendar on the web: holidays, a club, a colleague's shared link. */
export function WebCalendarDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const [url, setUrl] = useState("");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [why, setWhy] = useState("");
  const add = async () => {
    setBusy(true); setWhy("");
    try {
      const n = await api.webCalendarAdd(url, name);
      app.toast(`Subscribed. The calendar has ${n} event${n === 1 ? "" : "s"}, and Tamurt looks for changes a few times a day.`, "ok");
      app.invalidate(); onClose();
    } catch (e) { setWhy(errText(e)); } finally { setBusy(false); }
  };
  return (
    <Dialog title="Subscribe to a web calendar" onClose={onClose} width={480}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={busy || !url.trim()} onClick={add}>{busy ? "Looking..." : "Subscribe"}</button></>}>
      <Field label="Address of the calendar" hint="Starts with https:// or webcal:// and often ends with .ics"><input autoFocus value={url} onChange={(e) => setUrl(e.target.value)} onKeyDown={(e) => e.key === "Enter" && url.trim() && add()} autoCapitalize="none" spellCheck={false} /></Field>
      <Field label="Name (optional)"><input value={name} onChange={(e) => setName(e.target.value)} placeholder="Holidays" /></Field>
      {why && <p className="error-text" role="alert">{why}</p>}
      <p className="muted small">You can read a web calendar but not change it, and it rings no reminders.</p>
    </Dialog>
  );
}
