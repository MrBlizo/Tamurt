import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Copy, HardDrive, Loader2, Mails, Trash2, Users } from "lucide-react";
import { api, Copies, errText, MsgHeader, SenderSpace, Space } from "../api";
import { useApp } from "../store";
import { useMailActions } from "../mailActions";
import { accountColor, fmtDate, fmtSize, usePhone } from "../util";
import { SOFT } from "../motion";
import { menuAt } from "./Menu";
import { PhoneTopBar } from "./Phone";
import { useUnsubscribe } from "./Productivity";

const AGE: Record<number, string> = { 90: "3 months", 365: "a year", 1095: "3 years" };

/** What takes space, and a safe way to get it back: nothing here deletes for good without asking. */
export function SpaceTab({ tabId }: { tabId: string }) {
  const app = useApp();
  const phone = usePhone();
  const actions = useMailActions();
  const unsubscribe = useUnsubscribe();
  const [s, setS] = useState<Space | null>(null);
  const [error, setError] = useState("");
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [freeing, setFreeing] = useState(false);
  const [more, setMore] = useState(false);
  useEffect(() => {
    let alive = true;
    api.spaceReport(null).then((x) => { if (alive) { setS(x); setPicked((p) => new Set([...p].filter((id) => x.large.some((m) => m.id === id)))); } }).catch((e) => alive && setError(errText(e)));
    return () => { alive = false; };
  }, [app.dataVersion]);
  const mails = (n: number) => `${n.toLocaleString()} email${n === 1 ? "" : "s"}`;

  const cleanSender = async (x: SenderSpace, keep: number, days: number, what: string) => {
    try {
      const list = await api.senderEmails(x.address, keep, days);
      if (!list.length) { app.toast("Nothing to delete: starred and pinned emails stay."); return; }
      app.openDialog("confirm", {
        title: `Move ${mails(list.length)} to the Trash?`, okLabel: "Move to Trash",
        text: `${what} from ${x.name || x.address}. Starred and pinned emails stay. You can get them back from the Trash until it is emptied.`,
        onOk: () => actions.del(list.map(([id, folderId]) => ({ id, folderId }) as MsgHeader)),
      });
    } catch (e) { app.toast(errText(e), "error"); }
  };
  const free = async (days: number) => {
    setFreeing(true);
    try { const [n, bytes] = await api.freeSpace(days); app.toast(n || bytes ? `${fmtSize(bytes)} freed on this ${phone ? "phone" : "computer"}` : "There was nothing to free", "ok"); app.invalidate(); }
    catch (e) { app.toast(errText(e), "error"); }
    finally { setFreeing(false); }
  };
  const emptyBin = (id: number, label: string, n: number) => app.openDialog("confirm", {
    title: `Empty ${label}`, text: `Delete ${mails(n)} for good? They can't be brought back.`, okLabel: "Delete for good", danger: true,
    onOk: async () => { try { await api.emptyFolder(id); app.invalidate(); app.toast(`${label} emptied`, "ok"); } catch (e) { app.toast(errText(e), "error"); } },
  });

  const chosen = (s?.large || []).filter((m) => picked.has(m.id));
  const share = Math.max(1, ...(s?.senders || []).map((x) => x.size));
  return (
    <div className="tool-page space-page">
      {phone ? <PhoneTopBar title="Free up space" onBack={() => app.closeTab(tabId)} /> : <div className="tool-head"><HardDrive size={20} /><h2>Free up space</h2><span className="muted">What takes the most room in your mail, and a safe way to clear it.</span></div>}
      {error && <div className="empty-state"><div>{error}</div></div>}
      {!s && !error && <div className="muted pad"><Loader2 size={14} className="spin" /> Adding it up…</div>}
      {s && <>
        <section className="space-top">
          <div><b className="space-big">{fmtSize(s.mail)}</b><span className="muted">{mails(s.count)}</span></div>
          <div className="space-bar">{s.accounts.map(([id, , size]) => <motion.i key={id} title={`${app.accountOf(id)?.name}: ${fmtSize(size)}`} style={{ background: accountColor(0, id) }} initial={{ width: 0 }} animate={{ width: `${(size / Math.max(1, s.mail)) * 100}%` }} transition={SOFT} />)}</div>
          <div className="space-legend">{s.accounts.map(([id, n, size]) => <span key={id}><i style={{ background: accountColor(0, id) }} />{app.accountOf(id)?.name} <span className="muted small">{fmtSize(size)}, {mails(n)}</span></span>)}</div>
        </section>

        {s.bins.some((b) => b.count > 0) && <section>
          <h3><Trash2 size={16} /> Trash and Junk</h3>
          {s.bins.filter((b) => b.count > 0).map((b) => { const f = app.folders.find((x) => x.id === b.folderId); const label = `${f?.name || b.role} (${app.accountOf(f?.accountId || 0)?.name || ""})`; return (
            <div key={b.folderId} className="tool-row"><div className="grow ellipsis">{label}<div className="muted small">{mails(b.count)}, {fmtSize(b.size)}</div></div><button className="btn small" onClick={() => emptyBin(b.folderId, label, b.count)}>Empty</button></div>); })}
        </section>}

        <section>
          <h3><Mails size={16} /> Large emails {chosen.length > 0 && <button className="btn small primary" onClick={() => { actions.del(chosen); setPicked(new Set()); }}><Trash2 size={13} /> Move {chosen.length} to Trash ({fmtSize(chosen.reduce((n, m) => n + m.size, 0))})</button>}</h3>
          {!s.large.length && <p className="muted small">No email is bigger than 3 MB.</p>}
          <AnimatePresence initial={false}>
            {s.large.slice(0, more ? 150 : 8).map((m) => (
              <motion.label key={m.id} layout className="tool-row space-mail" exit={{ opacity: 0, x: 40 }} transition={SOFT}>
                <input type="checkbox" checked={picked.has(m.id)} onChange={(e) => setPicked((p) => { const n = new Set(p); if (e.target.checked) n.add(m.id); else n.delete(m.id); return n; })} />
                <div className="grow ellipsis"><div className="ellipsis"><b>{m.subject || "(no subject)"}</b></div><div className="muted small ellipsis">{m.fromName || m.fromAddr} · {fmtDate(m.date, "short")}{m.starred ? " · starred" : ""}</div></div>
                <span className="space-size">{fmtSize(m.size)}</span>
                <button className="btn small" onClick={(e) => { e.preventDefault(); actions.openInTab(m); }}>Open</button>
              </motion.label>
            ))}
          </AnimatePresence>
          {s.large.length > 8 && <button className="link-btn" onClick={() => setMore(!more)}>{more ? "Show fewer" : `Show all ${s.large.length}`}</button>}
        </section>

        <Duplicates />

        <section>
          <h3><Users size={16} /> Who takes the most space</h3>
          {s.senders.slice(0, 25).map((x) => (
            <div key={x.address} className="tool-row space-sender">
              <div className="grow ellipsis"><div className="ellipsis"><b>{x.name || x.address}</b> <span className="muted small">{x.address}</span></div>
                <div className="space-line"><motion.i initial={{ width: 0 }} animate={{ width: `${(x.size / share) * 100}%` }} transition={SOFT} /></div>
                <div className="muted small">{mails(x.count)}{x.unread ? `, ${x.unread.toLocaleString()} never read` : ""} · last {fmtDate(x.last, "short")}</div></div>
              <span className="space-size">{fmtSize(x.size)}</span>
              <button className="btn small" onClick={(e) => menuAt(e.currentTarget, [
                { label: "Keep only the newest 10", onClick: () => cleanSender(x, 10, 0, "All but the newest 10") },
                { label: "Delete older than 6 months", onClick: () => cleanSender(x, 0, 182, "Everything older than 6 months") },
                { label: "Delete older than a year", onClick: () => cleanSender(x, 0, 365, "Everything older than a year") },
                { label: "Delete all", onClick: () => cleanSender(x, 0, 0, "All emails") },
                { separator: true },
                { label: "Show the emails", onClick: () => app.openTab({ kind: "person", title: x.name || x.address, params: { address: x.address } }) },
                ...(x.list ? [{ label: "Unsubscribe", onClick: async () => { const h = (await api.messagesFrom(x.address)).find((m) => m.unsub); if (h) unsubscribe(h.id, x.name || x.address); else app.toast("Their emails have no unsubscribe link."); } }] : []),
              ])}>Clean up</button>
            </div>
          ))}
        </section>

        <section>
          <h3><HardDrive size={16} /> On this {phone ? "phone" : "computer"}: {fmtSize(s.onDisk)}</h3>
          {s.copies.filter((c) => c[1] > 0).map(([days, n, bytes]) => (
            <div key={days} className="tool-row"><div className="grow">Downloaded copies older than {AGE[days]}<div className="muted small">{mails(n)}, about {fmtSize(bytes)}</div></div>
              <button className="btn small" disabled={freeing} onClick={() => app.openDialog("confirm", { title: "Remove downloaded copies?", okLabel: "Remove copies", text: `The emails stay in your mailbox and in Tamurt's list, and search still finds them. Opening one downloads it again, which needs the internet. Starred and pinned emails keep their copy.`, onOk: () => free(days) })}>Remove copies</button></div>
          ))}
          <div className="tool-row"><div className="grow">Tidy up the mail file<div className="muted small">Gives back the room that deleted emails left behind.</div></div><button className="btn small" disabled={freeing} onClick={() => free(0)}>{freeing ? <><Loader2 size={13} className="spin" /> Working…</> : "Tidy up"}</button></div>
        </section>
      </>}
    </div>
  );
}

/** The same email twice in the same folder, left behind by imports and other mail programs. */
function Duplicates() {
  const app = useApp();
  const actions = useMailActions();
  const [list, setList] = useState<Copies[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [more, setMore] = useState(false);
  const look = async () => { setBusy(true); try { setList(await api.duplicates()); } catch (e) { app.toast(errText(e), "error"); } setBusy(false); };
  useEffect(() => { if (list) look(); }, [app.dataVersion]);
  const n = (list || []).reduce((t, c) => t + c.extra.length, 0), size = (list || []).reduce((t, c) => t + c.size, 0);
  return (
    <section>
      <h3><Copy size={16} /> Emails that are there twice {n > 0 && <button className="btn small primary" onClick={() => app.openDialog("confirm", {
        title: `Move ${n.toLocaleString()} cop${n === 1 ? "y" : "ies"} to the Trash?`, okLabel: "Move to Trash", text: "One of each email stays where it is: the starred, tagged or answered one, if there is one.",
        onOk: () => actions.del((list || []).flatMap((c) => c.extra.map((id) => ({ id, folderId: c.folderId }) as MsgHeader))),
      })}><Trash2 size={13} /> Move {n.toLocaleString()} to Trash ({fmtSize(size)})</button>}</h3>
      {!list ? <div className="tool-row"><div className="grow">Find the same email more than once in a folder<div className="muted small">Happens after an import or when two programs move the same mail.</div></div><button className="btn small" disabled={busy} onClick={look}>{busy ? "Looking..." : "Look for them"}</button></div>
        : !list.length ? <p className="muted small">None found.</p> : <>
          {list.slice(0, more ? 200 : 6).map((c) => (
            <div key={c.keep} className="tool-row"><div className="grow ellipsis"><div className="ellipsis"><b>{c.subject || "(no subject)"}</b></div><div className="muted small ellipsis">{c.from} · {fmtDate(c.date, "short")} · {app.folderName(c.folderId)}</div></div>
              <span className="space-size">{c.extra.length + 1} times</span><button className="btn small" onClick={() => actions.openInTab({ id: c.keep, subject: c.subject } as MsgHeader)}>Open</button></div>
          ))}
          {list.length > 6 && <button className="link-btn" onClick={() => setMore(!more)}>{more ? "Show fewer" : `Show all ${list.length.toLocaleString()}`}</button>}
        </>}
    </section>
  );
}
