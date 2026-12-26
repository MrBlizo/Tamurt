import { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { listen } from "@tauri-apps/api/event";
import qrcode from "qrcode-generator";
import { HardDrive, ArchiveRestore, Check, DatabaseBackup, FolderOpen, KeyRound, Loader2, RefreshCw, ScanLine, Smartphone } from "lucide-react";
import { api, BackupInfo, errText, VaultState } from "../api";
import { useApp } from "../store";
import { SOFT, SPRING } from "../motion";
import { accountColor, fmtSize, initials, isAndroid } from "../util";
import { Dialog, Field, Toggle } from "./Dialog";

const DEVICE = isAndroid ? "phone" : "computer";
const count = (n: number, w: string) => `${n.toLocaleString()} ${w}${n === 1 ? "" : "s"}`;

/** Tamurt has to start again; an email that is being written must not get lost on the way. */
async function restart(app: ReturnType<typeof useApp>): Promise<boolean> {
  if (app.composes.length || await api.draftsOpen().catch(() => false)) {
    app.toast("You are writing an email. Send it, or save and close it, then try again.", "error");
    return false;
  }
  await api.restartApp();
  return true;
}

/** What the start had to say: encrypted, restored, or why not. */
export function StartNews() {
  const app = useApp();
  useEffect(() => {
    if (!app.boot) return;
    api.vaultNews().then((n) => {
      if (!n) return;
      if (n.ok) app.toast(n.text, "ok", undefined, 9000);
      else app.openDialog("confirm", { title: "About your mail on this " + DEVICE, text: n.text, okLabel: "OK", onOk: () => {} });
    }).catch(() => {});
  }, [!app.boot]);
  return null;
}

export function SafetySettings() {
  const app = useApp();
  const [v, setV] = useState<VaultState | null>(null);
  const [busy, setBusy] = useState(false);
  const load = () => api.vaultState().then(setV).catch(() => {});
  useEffect(() => { load(); }, []);
  const mail = app.accounts.filter((a) => a.kind !== "local");
  const change = (on: boolean) => app.openDialog("confirm", {
    title: on ? "Encrypt the mail on this " + DEVICE + "?" : "Stop encrypting?",
    okLabel: on ? "Encrypt and restart" : "Decrypt and restart",
    text: on
      ? `Tamurt restarts and writes your mail (${fmtSize(v?.size || 0)}) again, encrypted. A copy is made and checked first, so nothing can get lost. The key stays with your ${isAndroid ? "phone" : "Windows account"}: if you ${isAndroid ? "reset the phone" : "reinstall Windows"}, only a backup brings back what the mail servers don't have.`
      : `Tamurt restarts and writes your mail again without encryption. Anyone who can copy files from this ${DEVICE} could then read it.`,
    onOk: async () => {
      setBusy(true);
      try { await api.vaultSet(on); if (!await restart(app)) await api.vaultCancel(); } catch (e) { app.toast(errText(e), "error"); }
      setBusy(false);
    },
  });
  return (
    <section>
      <h2>Backup and storage</h2>
      <DeviceSync />
      <h3>Backup</h3>
      <p className="muted small">One encrypted file with your accounts, settings, contacts, calendar, notes and mail. It opens with your password on any {isAndroid ? "phone or computer" : "computer or phone"} with Tamurt.</p>
      <div className="btn-row">
        <button className="btn primary" onClick={() => app.openDialog("backup")}><DatabaseBackup size={15} /> Make a backup...</button>
        <button className="btn" onClick={() => app.openDialog("restore")}><ArchiveRestore size={15} /> Restore...</button>
      </div>
      <h3>Emails as files</h3>
      <p className="muted small">Saves folders in a form that other mail programs open.</p>
      <button className="btn" onClick={() => app.openDialog("exportFolders")}><FolderOpen size={15} /> Save folders as files...</button>
      {isAndroid ? <>
        <h3>Accounts from your computer</h3>
        <p className="muted small">On the computer open Settings &gt; Backup and storage &gt; Move accounts to a phone, then scan the code there.</p>
        <button className="btn" onClick={() => app.openDialog("moveIn")}><ScanLine size={15} /> Scan the code</button>
      </> : <>
        <h3>Move accounts to a phone</h3>
        <p className="muted small">Shows a moving code for Tamurt on Android. Your accounts and sign-ins go straight from this screen to the phone's camera, never over the internet. If your settings are kept the same, the phone joins by itself.</p>
        <button className="btn" disabled={!mail.length} onClick={() => app.openDialog("moveOut")}><Smartphone size={15} /> Show the code...</button>
      </>}
      {v?.can && <>
        <h3>Encryption</h3>
        <Toggle checked={v.encrypted} onChange={(on) => !busy && change(on)} label={`Encrypt all mail on this ${DEVICE}`} />
        <p className="muted small">{v.encrypted ? "On. Your mail can only be read here, by you." : `Off. Passwords are always encrypted; this protects the emails too, for example if the ${DEVICE} is stolen.`}</p>
      </>}
      <h3>Storage</h3>
      <p className="muted small">See what takes the most space and clear old or large emails.</p>
      <button className="btn" onClick={() => app.openTab({ id: "space", kind: "space", title: "Free up space" })}><HardDrive size={15} /> Free up space</button>
      {!!v?.kept.length && <>
        <h3>Kept copies</h3>
        <p className="muted small">Your mail as it was before a restore. Delete a copy once you are sure that nothing is missing.</p>
        {v.kept.map(([name, size]) => (
          <div key={name} className="chip-row blocked-row"><span className="ellipsis">{name.replace(/^tamurt-|\.sqlite$/g, "")} <span className="muted small">{fmtSize(size)}</span></span>
            <button className="btn small" onClick={() => app.openDialog("confirm", { title: "Delete this copy?", text: "It can't be brought back.", okLabel: "Delete", danger: true, onOk: async () => { try { await api.vaultForget(name); } catch (e) { app.toast(errText(e), "error"); } load(); } })}>Delete</button></div>
        ))}
      </>}
    </section>
  );
}

/** Tags, filters, signatures, snippets and settings, the same on every device. */
function DeviceSync() {
  const app = useApp();
  const [s, setS] = useState<{ on: boolean; joining: boolean; accountId: number; last: number } | null>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const [picked, setPicked] = useState(0);
  const [asking, setAsking] = useState(false);
  const [code, setCode] = useState("");
  const load = () => { api.syncState().then(setS).catch(() => {}); };
  useEffect(() => {
    load();
    const off = listen<string>("sync-state", (e) => { setProblem(e.payload || ""); load(); });
    return () => { off.then((f) => f()).catch(() => {}); };
  }, []);
  const mail = app.accounts.filter((a) => a.kind === "imap");
  const account = picked || mail[0]?.id || 0;
  if (!s) return null;
  const begin = async (withCode: string | null, fresh = false) => {
    setBusy(true); setProblem("");
    try {
      await api.syncBegin(account, withCode, fresh);
      setAsking(false); setCode(""); load();
      if (withCode) app.toast("This device now has the same notes and settings as the others.", "ok"); else app.openDialog("syncCode");
    } catch (e) {
      const why = errText(e);
      if (why === "exists") { setAsking(true); setProblem("Another device already keeps its settings in this mailbox. Enter its code to join it."); } else setProblem(why);
    }
    setBusy(false);
  };
  const fresh = () => app.openDialog("confirm", { title: "Start again?", okLabel: "Start again", danger: true, text: "The settings that are kept in this mailbox now are deleted and replaced with the ones of this device. Your other devices stop until you give them the new code.", onOk: () => begin(null, true) });
  const stop = (erase: boolean) => async () => { try { await api.syncEnd(erase); setProblem(""); load(); } catch (e) { app.toast(errText(e), "error"); } };
  const ago = s.last ? Math.round((Date.now() - s.last) / 60_000) : -1;
  return <>
    <h3>Same on all my devices</h3>
    <p className="muted small">Notes, tags, filters, signatures, snippets, quick steps, snoozed emails, blocked senders and most settings stay the same on your computer and phone. They are kept encrypted in your own mailbox, and only your devices can open them. Passwords are never included.</p>
    {s.on ? <>
      <div className="sync-now" role="status">{problem ? <span className="danger-text">{problem}</span> : <span><Check size={14} /> On, kept in {app.accountOf(s.accountId)?.name || "a removed account"}{ago >= 0 && `. Last checked ${ago < 1 ? "just now" : `${count(ago, "minute")} ago`}`}</span>}</div>
      <div className="btn-row">
        <button className="btn" onClick={() => app.openDialog("syncCode")}><KeyRound size={15} /> Add another device...</button>
        <button className="btn" disabled={busy} onClick={async () => { setBusy(true); try { await api.syncNow(); setProblem(""); load(); } catch (e) { setProblem(errText(e)); } setBusy(false); }}><RefreshCw size={15} className={busy ? "spin" : ""} /> Check now</button>
        <button className="btn" onClick={() => app.openDialog("syncOff", { onStop: stop })}>Turn off...</button>
      </div>
    </> : s.joining ? <p className="muted"><Loader2 size={14} className="spin" /> Joining your other devices...{problem && <><br /><span className="danger-text">{problem}</span></>}</p>
      : !mail.length ? <p className="muted small">Add an email account first.</p> : <>
        {mail.length > 1 && <Field label="Keep them in"><select value={account} onChange={(e) => setPicked(Number(e.target.value))}>{mail.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}</select></Field>}
        {problem && <p className="danger-text small" role="alert">{problem}</p>}
        {asking ? <>
          <Field label="Code from your other device" hint="There: Settings, Backup and storage, Add another device."><input autoFocus className="sync-code-in" autoCapitalize="characters" autoComplete="off" spellCheck={false} placeholder="XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX" value={code} onChange={(e) => setCode(e.target.value.toUpperCase())} onKeyDown={(e) => { if (e.key === "Enter" && code.trim()) begin(code.trim()); }} /></Field>
          <div className="btn-row"><button className="btn primary" disabled={busy || !code.trim()} onClick={() => begin(code.trim())}>{busy ? "Joining..." : "Join"}</button><button className="btn" onClick={() => { setAsking(false); setProblem(""); }}>Back</button><button className="link-btn" onClick={fresh}>I lost the code: start again</button></div>
        </> : <div className="btn-row">
          <button className="btn primary" disabled={busy} onClick={() => begin(null)}>{busy ? "Turning on..." : "Turn on"}</button>
          <button className="btn" onClick={() => setAsking(true)}>I have a code from another device</button>
        </div>}
      </>}
  </>;
}

export function SyncCodeDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  return (
    <Dialog title="Add another device" onClose={onClose} width={480} footer={<button className="btn primary" onClick={onClose}>Done</button>}>
      <PinFirst><SyncCode copy={(c) => navigator.clipboard.writeText(c).then(() => app.toast("Code copied", "ok")).catch(() => {})} /></PinFirst>
    </Dialog>
  );
}
function SyncCode({ copy }: { copy: (c: string) => void }) {
  const [code, setCode] = useState("");
  const [err, setErr] = useState("");
  useEffect(() => { api.syncCode().then(setCode).catch((e) => setErr(errText(e))); }, []);
  return <div className="sync-code">
    <ol><li>Open Tamurt on the other device. It needs the same email account.</li><li>Go to Settings, Backup and storage, and choose <b>I have a code from another device</b>.</li><li>Type this code:</li></ol>
    <button className="sync-code-out" title="Copy" onClick={() => copy(code)}>{code || "..."}</button>
    {err && <div className="error-text">{err}</div>}
    <p className="muted small">Keep it like a password: with this code and access to your mailbox, someone could read these settings. {isAndroid ? "" : "A phone that you set up with \"Move accounts to a phone\" gets it by itself."}</p>
  </div>;
}
export function SyncOffDialog({ onStop, onClose }: { onStop: (erase: boolean) => () => Promise<void>; onClose: () => void }) {
  const [erase, setErase] = useState(false);
  const [busy, setBusy] = useState(false);
  return (
    <Dialog title="Turn off?" onClose={onClose} width={440}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={busy} onClick={async () => { setBusy(true); await onStop(erase)(); onClose(); }}>{busy ? "Turning off..." : "Turn off"}</button></>}>
      <p>This device keeps the settings it has now, and no longer follows the others.</p>
      <Toggle checked={erase} onChange={setErase} label="Also delete the copy in my mailbox. It stops for all my devices." />
    </Dialog>
  );
}

/** With app lock on, whatever gives your sign-ins away asks for the PIN again. */
function PinFirst({ children }: { children: React.ReactNode }) {
  const app = useApp();
  const [ok, setOk] = useState(!app.setting<boolean>("lock.enabled"));
  const [pin, setPin] = useState("");
  const [err, setErr] = useState("");
  if (ok) return <>{children}</>;
  const check = async () => { try { if (await api.checkAppPin(pin)) setOk(true); else { setErr("That PIN is not right."); setPin(""); } } catch (e) { setErr(errText(e)); } };
  return (
    <div className="pin-first">
      <p>This holds your sign-ins, so Tamurt asks for your PIN first.</p>
      <div className="chip-row"><input type="password" inputMode="numeric" autoFocus value={pin} aria-label="PIN" onChange={(e) => setPin(e.target.value.replace(/\D/g, ""))} onKeyDown={(e) => { if (e.key === "Enter") check(); }} />
        <button className="btn primary" disabled={pin.length < 4} onClick={check}>Continue</button></div>
      {err && <div className="error-text">{err}</div>}
    </div>
  );
}

export function BackupDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const [whole, setWhole] = useState(true);
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const [done, setDone] = useState<{ place: string; info: BackupInfo; size: number } | null>(null);
  const ok = pw.length >= 8 && pw === pw2;
  const make = async () => {
    setBusy(true); setErr("");
    try { const r = await api.backupMake(pw, whole); if (r) { setDone({ place: r[0], info: r[1], size: r[2] }); setPw(""); setPw2(""); } } catch (e) { setErr(errText(e)); }
    setBusy(false);
  };
  return (
    <Dialog title="Make a backup" onClose={() => !busy && onClose()} width={500}
      footer={done ? <button className="btn primary" onClick={onClose}>Done</button> : <><button className="btn" disabled={busy} onClick={onClose}>Cancel</button><button className="btn primary" disabled={!ok || busy} onClick={make}>{busy ? <><Loader2 size={14} className="spin" /> Writing and checking…</> : "Make backup"}</button></>}>
      <PinFirst>
        {done ? (
          <motion.div className="safe-done" initial={{ opacity: 0, scale: 0.96 }} animate={{ opacity: 1, scale: 1 }} transition={SPRING}>
            <Check size={26} /><div><b>Your backup is ready and checked</b>
              <p>{count(done.info.accounts.length, "account")}, {count(done.info.emails, "email")}, {count(done.info.contacts, "contact")}, {fmtSize(done.size)}</p>
              <p className="muted small">{done.place}</p><p className="muted small">Keep it somewhere else too, such as a USB stick. Without the password nobody can open it, not even you.</p></div>
          </motion.div>
        ) : <>
          <div className="proto-choice">
            <label className={"proto-card" + (whole ? " on" : "")}><input type="radio" checked={whole} onChange={() => setWhole(true)} /><div><b>Everything</b><div className="muted small">All mail and files on this {DEVICE} too.</div></div></label>
            <label className={"proto-card" + (whole ? "" : " on")}><input type="radio" checked={!whole} onChange={() => setWhole(false)} /><div><b>Small</b><div className="muted small">Without the mail that your mail servers keep. It downloads again after a restore.</div></div></label>
          </div>
          <Field label="Password for the file" hint="At least 8 characters. A few random words are easy to keep and hard to guess."><input type="password" autoComplete="new-password" autoFocus value={pw} onChange={(e) => setPw(e.target.value)} /></Field>
          <Field label="The same password again"><input type="password" autoComplete="new-password" value={pw2} onChange={(e) => setPw2(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && ok && !busy) make(); }} /></Field>
          {pw2 && pw !== pw2 && <div className="muted small">The two are not the same yet.</div>}
          {err && <div className="error-text" role="alert">{err}</div>}
        </>}
      </PinFirst>
    </Dialog>
  );
}

export function RestoreDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const [path, setPath] = useState("");
  const [pw, setPw] = useState("");
  const [info, setInfo] = useState<BackupInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const run = async (f: () => Promise<void>) => { setBusy(true); setErr(""); try { await f(); } catch (e) { setErr(errText(e)); } setBusy(false); };
  const pick = () => run(async () => { const p = await api.backupPick(); if (p) { setPath(p); setInfo(null); } });
  const read = () => run(async () => setInfo(await api.backupRead(path, pw)));
  const go = () => run(async () => { await api.backupRestore(path, pw); if (!await restart(app)) await api.vaultCancel(); });
  const here = app.accounts.some((a) => a.kind !== "local");
  return (
    <Dialog title="Restore a backup" onClose={() => !busy && onClose()} width={500}
      footer={<><button className="btn" disabled={busy} onClick={onClose}>Cancel</button>
        {info ? <button className="btn primary" disabled={busy} onClick={go}>{busy ? <><Loader2 size={14} className="spin" /> Getting ready…</> : "Restore and restart"}</button>
          : <button className="btn primary" disabled={!path || !pw || busy} onClick={read}>{busy ? <><Loader2 size={14} className="spin" /> Opening…</> : "Open"}</button>}</>}>
      <button className="btn" disabled={busy} onClick={pick}><FolderOpen size={15} /> {path ? "Choose another file" : "Choose the backup file"}</button>
      {path && <p className="muted small ellipsis" title={path}>{isAndroid ? "File chosen" : path}</p>}
      {path && !info && <Field label="Password of the file"><input type="password" autoFocus value={pw} onChange={(e) => setPw(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && pw && !busy) read(); }} /></Field>}
      {info && <motion.div initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} transition={SOFT}>
        <div className="safe-info"><KeyRound size={18} /><div><b>Backup of {new Date(info.made).toLocaleString(undefined, { dateStyle: "long", timeStyle: "short" })}</b>
          <div>{info.accounts.join(", ") || "No mail accounts"}</div>
          <div className="muted small">{count(info.emails, "email")}, {count(info.contacts, "contact")}, {count(info.events, "event")}{info.whole ? "" : ". The other mail downloads from your mail servers."}</div></div></div>
        {here && <p>This takes the place of what is in Tamurt on this {DEVICE} now. A copy of the current state is kept until you delete it here in Settings.</p>}
      </motion.div>}
      {err && <div className="error-text" role="alert">{err}</div>}
    </Dialog>
  );
}

// ---------------------------------------------------------------- the moving code

const STEP = 190;

function MovingCode({ codes }: { codes: string[] }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [at, setAt] = useState(0);
  const pictures = useMemo(() => {
    const make = (t: string, type: any) => { const q = qrcode(type, "L"); q.addData(t, "Byte"); q.make(); return q; };
    // all the same size, so the picture doesn't jump
    const longest = codes.reduce((a, b) => (b.length > a.length ? b : a), "");
    const type = (make(longest, 0).getModuleCount() - 17) / 4;
    return codes.map((c) => make(c, type));
  }, [codes]);
  useEffect(() => { if (codes.length < 2) return; const t = setInterval(() => setAt((x) => (x + 1) % codes.length), STEP); return () => clearInterval(t); }, [codes]);
  useEffect(() => {
    const c = canvas.current, q = pictures[at % pictures.length];
    if (!c || !q) return;
    const n = q.getModuleCount(), side = n + 8, px = Math.max(4, Math.floor(720 / side));
    c.width = c.height = side * px;
    const g = c.getContext("2d")!;
    // black on white in every theme: that is what cameras read
    g.fillStyle = "#fff"; g.fillRect(0, 0, c.width, c.height); g.fillStyle = "#000";
    for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (q.isDark(y, x)) g.fillRect((x + 4) * px, (y + 4) * px, px, px);
  }, [at, pictures]);
  return <canvas ref={canvas} className="move-code" aria-label="Moving code" data-codes={codes.length} />;
}

export function MoveOutDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const mail = app.accounts.filter((a) => a.kind !== "local");
  const [on, setOn] = useState<Set<number>>(new Set(mail.map((a) => a.id)));
  const [codes, setCodes] = useState<string[] | null>(null);
  const [err, setErr] = useState("");
  // nobody should find it on the screen later
  useEffect(() => { if (!codes) return; const t = setTimeout(onClose, 180_000); return () => clearTimeout(t); }, [codes]);
  const show = async () => { try { setErr(""); setCodes(await api.moveCode([...on])); } catch (e) { setErr(errText(e)); } };
  return (
    <Dialog title="Move accounts to a phone" onClose={onClose} width={codes ? 480 : 460}
      footer={codes ? <button className="btn primary" onClick={onClose}>Done</button> : <><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={!on.size} onClick={show}>Show the code</button></>}>
      <PinFirst>
        {!codes ? <>
          {mail.map((a) => <label key={a.id} className="check move-acc"><input type="checkbox" checked={on.has(a.id)} onChange={(e) => setOn((s) => { const n = new Set(s); if (e.target.checked) n.add(a.id); else n.delete(a.id); return n; })} /><span className="avatar tiny" style={{ background: accountColor(a.sortOrder, a.id) }}>{initials(a.fullName || a.email)}</span> {a.email || a.name}</label>)}
          <p className="muted small">The code holds the sign-ins of these accounts. Show it only to your own phone: whoever films it could read your mail.</p>
          {err && <div className="error-text" role="alert">{err}</div>}
        </> : <div className="move-out">
          <ol><li>Open Tamurt on your phone.</li><li>Tap <b>Move from my computer</b> on the first screen, or Settings &gt; Backup and storage &gt; Scan the code.</li><li>Hold the phone still in front of this picture until the ring on the phone is full.</li></ol>
          <MovingCode codes={codes} />
          <p className="muted small">It closes by itself after 3 minutes. The accounts stay on this computer too.</p>
        </div>}
      </PinFirst>
    </Dialog>
  );
}

export function MoveInDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const video = useRef<HTMLVideoElement>(null);
  const [got, setGot] = useState(0);
  const [of, setOf] = useState(0);
  const [err, setErr] = useState("");
  const [done, setDone] = useState<[string[], string[]] | null>(null);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let alive = true, stream: MediaStream | null = null, timer = 0;
    const pieces = new Map<string, string>();
    let id = "";
    (async () => {
      const read = (await import("jsqr")).default;
      if (!navigator.mediaDevices?.getUserMedia) throw new Error("This device has no camera that Tamurt can use. Restore a backup file instead.");
      try { stream = await navigator.mediaDevices.getUserMedia({ audio: false, video: { facingMode: "environment", width: { ideal: 1280 }, height: { ideal: 960 } } }); }
      catch (e: any) { throw new Error(e?.name === "NotAllowedError" ? "Tamurt may not use the camera. Allow it in Android's settings for Tamurt, then try again." : "The camera could not start. Close other apps that use it, then try again."); }
      if (!alive || !video.current) { stream.getTracks().forEach((t) => t.stop()); return; }
      video.current.srcObject = stream;
      await video.current.play().catch(() => {});
      const cv = document.createElement("canvas"), g = cv.getContext("2d", { willReadFrequently: true })!;
      const look = async () => {
        const v = video.current;
        if (!alive || !v) return;
        const side = Math.min(v.videoWidth, v.videoHeight);
        if (side > 0) {
          const size = Math.min(640, side);
          cv.width = cv.height = size;
          g.drawImage(v, (v.videoWidth - side) / 2, (v.videoHeight - side) / 2, side, side, 0, 0, size, size);
          const text = read(g.getImageData(0, 0, size, size).data, size, size, { inversionAttempts: "dontInvert" })?.data || "";
          const m = /^TMRT1:(\w+):(\d+):(\d+):/.exec(text);
          if (m) {
            // another code (made again on the computer): start over with that one
            if (m[1] !== id) { id = m[1]; pieces.clear(); }
            if (!pieces.has(m[2])) { pieces.set(m[2], text); try { navigator.vibrate?.(6); } catch { /* no vibrator */ } setOf(Number(m[3])); setGot(pieces.size); }
            if (pieces.size === Number(m[3])) {
              stream?.getTracks().forEach((t) => t.stop());
              const r = await api.moveRead([...pieces.values()]);
              if (alive) { setDone(r); await app.refresh(); app.invalidate(); app.setSetting("app.onboarded", true); }
              return;
            }
          }
        }
        timer = window.setTimeout(() => look().catch(fail), 40);
      };
      await look();
    })().catch(fail);
    function fail(e: unknown) { if (alive) setErr(errText(e)); stream?.getTracks().forEach((t) => t.stop()); }
    return () => { alive = false; clearTimeout(timer); stream?.getTracks().forEach((t) => t.stop()); };
  }, [round]);
  const part = of ? got / of : 0;
  return (
    <Dialog title="Move from my computer" onClose={onClose} width={440}
      footer={done ? <button className="btn primary" onClick={onClose}>Done</button> : err ? <><button className="btn" onClick={onClose}>Close</button><button className="btn primary" onClick={() => { setErr(""); setGot(0); setOf(0); setRound((r) => r + 1); }}>Try again</button></> : <button className="btn" onClick={onClose}>Cancel</button>}>
      {done ? (
        <motion.div className="safe-done" initial={{ opacity: 0, scale: 0.94 }} animate={{ opacity: 1, scale: 1 }} transition={SPRING}><Check size={26} />
          <div><b>{done[0].length ? `${count(done[0].length, "account")} added` : "Nothing new to add"}</b>{done[0].map((e) => <p key={e}>{e}</p>)}
            {done[1].length > 0 && <p className="muted small">Already here: {done[1].join(", ")}</p>}{done[0].length > 0 && <p className="muted small">Your mail is on its way from the mail servers.</p>}</div></motion.div>
      ) : err ? <div className="error-text" role="alert">{err}</div> : <>
        <p className="muted small">On the computer: Settings &gt; Backup and storage &gt; Show the code. Then hold the phone still in front of it.</p>
        <div className="scan-box">
          <video ref={video} muted playsInline />
          <svg viewBox="0 0 100 100" aria-hidden><rect x="6" y="6" width="88" height="88" rx="9" pathLength={1} className="scan-track" /><motion.rect x="6" y="6" width="88" height="88" rx="9" className="scan-got" initial={{ pathLength: 0 }} animate={{ pathLength: part }} transition={SPRING} /></svg>
          <AnimatePresence>{of > 0 && <motion.span className="scan-count" initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }}>{got} of {of}</motion.span>}</AnimatePresence>
        </div>
      </>}
    </Dialog>
  );
}
