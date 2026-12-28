// Bringing in files from other apps: Outlook files, mail archives, single emails, contacts and
// calendars (src/movein.rs). First a look at what is in them, then a choice, then the work.
import React, { useEffect, useRef, useState } from "react";
import { AlertCircle, CheckCircle2, ChevronRight, FileArchive, FolderOpen, HardDrive, Loader2, X } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { api, errText, MoveDone, MoveFound } from "../api";
import { useApp } from "../store";
import { fmtSize, isAndroid } from "../util";
import { Dialog, Toggle } from "./Dialog";

const KIND: Record<string, string> = { outlook: "Outlook file", mbox: "Mail archive", email: "Email", archive: "Archive", calendar: "Calendar", contacts: "Contacts", folder: "Folder" };
const num = (n: number) => n.toLocaleString();
const many = (n: number, one: string, more = `${one}s`) => `${num(n)} ${n === 1 ? one : more}`;
const base = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() || p;

export function MoveInFiles({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const [near, setNear] = useState<MoveFound[]>([]);
  const [found, setFound] = useState<MoveFound[]>([]);
  const [looking, setLooking] = useState(false);
  const [parts, setParts] = useState({ mail: true, contacts: true, calendar: true, notes: true });
  const [without, setWithout] = useState<Set<string>>(new Set());
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const [now, setNow] = useState<MoveDone | null>(null);
  const [busy, setBusy] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [done, setDone] = useState<MoveDone | null>(null);
  const [error, setError] = useState("");
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  useEffect(() => { api.moveinNearby().then((l) => alive.current && setNear(l || [])).catch(() => {}); }, []);
  useEffect(() => { const off = listen<MoveDone>("movein-progress", (e) => setNow(e.payload)); return () => { off.then((f) => f()).catch(() => {}); }; }, []);

  const look = async (paths: string[]) => {
    const fresh = paths.filter((p) => !found.some((f) => f.path === p));
    if (!fresh.length) return;
    setLooking(true); setError("");
    try { const l = await api.moveinLook(fresh); if (alive.current) setFound((x) => [...x, ...l.filter((n) => !x.some((o) => o.path === n.path))]); }
    catch (e) { setError(errText(e)); } finally { setLooking(false); }
  };
  const pick = async (folder: boolean) => { try { await look(await api.moveinPick(folder)); } catch (e) { setError(errText(e)); } };

  const good = found.filter((f) => !f.error);
  /** as the engine names a folder that is left out */
  const key = (f: MoveFound, folder: string) => `${f.name}|${folder}`;
  const sum = (k: "contacts" | "events" | "tasks" | "notes") => good.reduce((s, f) => s + f[k], 0);
  const emails = good.reduce((s, f) => s + (f.folders.length ? f.folders.reduce((n, [name, c]) => n + (without.has(key(f, name)) ? 0 : c), 0) : f.emails), 0);
  const allEmails = good.reduce((s, f) => s + f.emails, 0);
  const total = (parts.mail ? emails : 0) + (parts.contacts ? sum("contacts") : 0) + (parts.calendar ? sum("events") + sum("tasks") : 0) + (parts.notes ? sum("notes") : 0);
  const flip = (k: string, on: boolean) => setWithout((s) => { const n = new Set(s); if (on) n.delete(k); else n.add(k); return n; });

  const run = async () => {
    setBusy(true); setError(""); setNow(null); setStopping(false);
    try {
      const r = await api.moveinRun(good.map((f) => f.path), { ...parts, without: [...without] });
      app.invalidate(); app.refresh();
      if (alive.current) setDone(r);
      else app.toast(r.stopped ? `Import stopped: ${sentence(r)}` : `Import finished: ${sentence(r)}`, "ok");
    } catch (e) { if (alive.current) setError(errText(e)); else app.toast(errText(e), "error"); } finally { setBusy(false); }
  };
  const sentence = (r: MoveDone) => [r.emails && `${many(r.emails, "email")} in ${many(r.folders, "folder")}`, r.contacts && many(r.contacts, "contact"), r.events && many(r.events, "event"), r.tasks && many(r.tasks, "task"), r.notes && many(r.notes, "note")].filter(Boolean).join(", ") || "nothing new";
  const doing = now ? now.emails + now.contacts + now.events + now.tasks + now.notes + now.known + now.broken : 0;

  const footer = done ? (
    <><button className="btn" onClick={() => { setDone(null); setFound([]); setWithout(new Set()); setNow(null); }}>Import more</button><button className="btn primary" onClick={onClose}>Done</button></>
  ) : busy ? (
    <><button className="btn" disabled={stopping} onClick={() => { setStopping(true); api.moveinStop().catch(() => {}); }}>{stopping ? "Stopping..." : "Stop"}</button><button className="btn primary" onClick={onClose}>Go on in the background</button></>
  ) : (
    <><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={!total || looking} onClick={run}>{total ? `Import ${many(total, "item")}` : "Import"}</button></>
  );

  return (
    <Dialog title="Import files" onClose={onClose} width={620} footer={footer}>
      <div className="move-in">
        {error && <div className="notice error"><AlertCircle size={16} /> <span>{error}</span></div>}
        {done ? (
          <div className="move-done">
            <CheckCircle2 size={34} className="ok-icon" />
            <h3>{done.stopped ? "Stopped. This much is in Tamurt:" : "It is all in Tamurt"}</h3>
            <p>{sentence(done)[0].toUpperCase() + sentence(done).slice(1)}.</p>
            {done.emails > 0 && <p className="muted">The emails are in "On This {isAndroid ? "Phone" : "Computer"}". From there you can move them to any account.</p>}
            {done.known > 0 && <p className="muted">{many(done.known, "item was", "items were")} in Tamurt already and came in only once.</p>}
            {done.stopped && <p className="muted">Import the same file again to go on. What is here already won't come twice.</p>}
            {done.broken > 0 && <p className="danger-text">{many(done.broken, "item")} could not be read.</p>}
            {done.problems.map((p) => <p key={p} className="wizard-tip">{p}</p>)}
          </div>
        ) : busy ? (
          <div className="move-run" aria-live="polite">
            <div className="move-bar"><i style={{ width: `${total ? Math.min(100, (doing / total) * 100) : 0}%` }} /></div>
            <p>{num(Math.min(doing, total))} of {num(total)}</p>
            <p className="muted">{now ? sentence(now) : "Reading the files"}</p>
          </div>
        ) : (
          <>
            <p className="muted">Outlook files (.pst, .ost), mail archives (.mbox and Google Takeout), single emails (.eml, .msg), calendars (.ics) and contacts (.vcf, .csv). Tamurt only reads your files and never changes them.</p>
            {near.filter((p) => !found.some((f) => f.path === p.path)).map((p) => (
              <button key={p.path} className="move-near" disabled={looking} title={p.path} onClick={() => look([p.path])}><HardDrive size={18} /><span className="grow"><b className="ellipsis">{base(p.path)}</b><small>Outlook's own file on this computer, {fmtSize(p.size)}</small></span><ChevronRight size={17} /></button>
            ))}
            <div className="btn-row">
              <button className="btn" disabled={looking} onClick={() => pick(false)}><FileArchive size={16} /> Choose files...</button>
              {!isAndroid && <button className="btn" disabled={looking} onClick={() => pick(true)}><FolderOpen size={16} /> Choose a folder...</button>}
            </div>
            {looking && <p className="detecting"><Loader2 size={17} className="spin" /> Looking what is in there. A large Outlook file takes a moment.</p>}
            {found.map((f) => (
              <div key={f.path} className={"move-file" + (f.error ? " bad" : "")}>
                <div className="move-top"><span className="grow"><b className="ellipsis">{f.name}</b><small>{f.error || [`${KIND[f.kind] || "File"}${f.size ? `, ${fmtSize(f.size)}` : ""}`, f.emails && many(f.emails, "email"), f.contacts && many(f.contacts, "contact"), f.events && many(f.events, "event"), f.tasks && many(f.tasks, "task"), f.notes && many(f.notes, "note")].filter(Boolean).join(", ")}</small></span>
                  <button className="icon-btn" title="Leave it out" aria-label={`Leave ${f.name} out`} onClick={() => setFound((x) => x.filter((o) => o.path !== f.path))}><X size={16} /></button></div>
                {!f.error && f.folders.length > 1 && <>
                  <button className="link-btn" aria-expanded={!!open[f.path]} onClick={() => setOpen({ ...open, [f.path]: !open[f.path] })}>{open[f.path] ? "Hide the folders" : `Choose from ${f.folders.length} folders`}</button>
                  {open[f.path] && <div className="move-folders">{f.folders.map(([name, n]) => <label key={name}><input type="checkbox" checked={!without.has(key(f, name))} onChange={(e) => flip(key(f, name), e.target.checked)} /> <span className="grow ellipsis">{name}</span><span className="muted">{num(n)}</span></label>)}</div>}
                </>}
              </div>
            ))}
            {good.length > 0 && <div className="move-parts">
              {allEmails > 0 && <Toggle checked={parts.mail} onChange={(v) => setParts({ ...parts, mail: v })} label={`Emails (${num(emails)})`} />}
              {sum("contacts") > 0 && <Toggle checked={parts.contacts} onChange={(v) => setParts({ ...parts, contacts: v })} label={`Contacts (${num(sum("contacts"))})`} />}
              {sum("events") + sum("tasks") > 0 && <Toggle checked={parts.calendar} onChange={(v) => setParts({ ...parts, calendar: v })} label={`Calendar and tasks (${num(sum("events") + sum("tasks"))})`} />}
              {sum("notes") > 0 && <Toggle checked={parts.notes} onChange={(v) => setParts({ ...parts, notes: v })} label={`Notes (${num(sum("notes"))})`} />}
            </div>}
          </>
        )}
      </div>
    </Dialog>
  );
}
