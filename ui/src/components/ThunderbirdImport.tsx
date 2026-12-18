import React, { useEffect, useState } from "react";
import { api, errText, TbImported, TbScan } from "../api";
import { useApp } from "../store";
import { Dialog, Toggle } from "./Dialog";

/** Brings accounts, contacts, calendars and saved mail over from Thunderbird. */
export function ThunderbirdImport({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const [scan, setScan] = useState<TbScan | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<TbImported | null>(null);
  const [parts, setParts] = useState({ accounts: true, contacts: true, calendar: true, localFolders: true });

  const load = (profile?: string) => {
    setError("");
    setScan(null);
    api.thunderbirdScan(profile).then(setScan).catch((e) => setError(errText(e)));
  };
  useEffect(() => load(), []);

  const newAccounts = scan?.accounts.filter((a) => !a.exists) ?? [];
  const mailCount = scan?.localFolders.reduce((s, [, n]) => s + n, 0) ?? 0;
  const nothing = scan && !newAccounts.length && !scan.contacts && !scan.events && !mailCount;

  const run = async () => {
    if (!scan) return;
    setBusy(true);
    try {
      const r = await api.thunderbirdImport(scan.profile, {
        accounts: parts.accounts && newAccounts.length > 0, contacts: parts.contacts && scan.contacts > 0,
        calendar: parts.calendar && scan.events > 0, localFolders: parts.localFolders && mailCount > 0,
      });
      setDone(r);
      app.invalidate();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const footer = done ? (
    <button className="btn primary" onClick={onClose}>Done</button>
  ) : (
    <>
      <button className="btn" onClick={onClose}>Cancel</button>
      <button className="btn primary" disabled={!scan || busy || !!nothing} onClick={run}>{busy ? "Importing..." : "Import"}</button>
    </>
  );

  return (
    <Dialog title="Import from Thunderbird" onClose={onClose} width={560} footer={footer}>
      {error && <p className="danger-text">{error}</p>}
      {!scan && !error && <p className="muted">Looking for Thunderbird on this computer...</p>}
      {scan && !done && (
        <div className="tb-import">
          <p className="muted small">Tamurt only reads Thunderbird's files and never changes them. You can keep using Thunderbird.</p>
          {scan.profiles.length > 1 && (
            <label className="field">
              <span className="field-label">Profile</span>
              <select value={scan.profile} onChange={(e) => load(e.target.value)}>
                {scan.profiles.map((p) => <option key={p} value={p}>{p.split(/[\\/]/).pop()}</option>)}
              </select>
            </label>
          )}
          <Toggle checked={parts.accounts && newAccounts.length > 0} onChange={(v) => setParts({ ...parts, accounts: v })}
            label={<span><b>Email accounts</b> <span className="muted">({newAccounts.length} new{scan.accounts.length > newAccounts.length ? `, ${scan.accounts.length - newAccounts.length} already in Tamurt` : ""})</span></span>} />
          {newAccounts.length > 0 && (
            <ul className="tb-list">
              {newAccounts.map((a) => <li key={a.email}>{a.email} <span className="muted small">{a.kind.toUpperCase()} · {a.inHost}{a.oauthProvider ? " · one-click sign-in" : " · password needed"}</span></li>)}
            </ul>
          )}
          <Toggle checked={parts.contacts && scan.contacts > 0} onChange={(v) => setParts({ ...parts, contacts: v })}
            label={<span><b>Contacts</b> <span className="muted">({scan.contacts}, without duplicates)</span></span>} />
          <Toggle checked={parts.calendar && scan.events > 0} onChange={(v) => setParts({ ...parts, calendar: v })}
            label={<span><b>Calendar events</b> <span className="muted">({scan.events})</span></span>} />
          <Toggle checked={parts.localFolders && mailCount > 0} onChange={(v) => setParts({ ...parts, localFolders: v })}
            label={<span><b>Emails saved in Local Folders</b> <span className="muted">({mailCount} in {scan.localFolders.length} folders, into "On This Computer › Thunderbird")</span></span>} />
          <p className="muted small">Mail in your Gmail, Outlook and other online accounts is not copied: Tamurt downloads it from the server after the account signs in. Passwords stay in Thunderbird.</p>
          {nothing && <p className="muted">There is nothing new to import from this profile.</p>}
        </div>
      )}
      {done && (
        <div className="tb-import">
          <p><b>Imported:</b> {done.accounts} accounts, {done.contacts} contacts, {done.events} events, {done.messages} emails in {done.folders} folders.</p>
          {done.notes.map((n) => <p key={n} className="wizard-tip">{n}</p>)}
        </div>
      )}
    </Dialog>
  );
}
