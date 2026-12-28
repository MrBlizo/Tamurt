import React, { useEffect, useMemo, useRef, useState } from "react";
import { Image as ImageIcon,

  BadgeCheck, AlarmClock, ChevronDown, Download, Flame, Pencil, ShieldAlert, Star, X, Search, ArrowUp, ArrowDown, AlertTriangle, Lock, ShieldCheck, ShieldQuestion, ShieldX, MailMinus, Pin, BellOff
} from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { listen } from "@tauri-apps/api/event";
import { api, errText, FullMessage, MsgHeader, Security } from "../../api";
import { useApp } from "../../store";
import { useWaitLabel, useUnsubscribe, useWaiting, whenText } from "../Productivity";
import { useMailActions } from "../../mailActions";
import { isAndroid, avatarColor, b64ToBlob, fmtDate, fmtSize, fmtTime, initials, sameDay, splitAddrs, nameOf, addrOf, usePhone, useWide } from "../../util";
import { MenuItem, menuAt, showMenu } from "../Menu";
import { FileGlyph, openFiles } from "../Viewer";
import { NoteCard, useBlock } from "../Everyday";
import { buildDoc, isDesigned } from "../../mailDoc";
import { cleanLink, withoutTrackers } from "../../trackers";
import { accentVars } from "../../theme";
import { hit } from "../../shortcuts";
import { ActionBar } from "./ActionBar";
import { MailFrame } from "./MailFrame";
import { InviteCard, isInvite } from "./InviteCard";

const REMOTE_RE = /(\b(src|background|poster)\s*=\s*["']?\s*https?:|url\(\s*["']?https?:)/i;

const domainOf = (a: string) => (a.split("@")[1] || "").toLowerCase();

function AddressList({ label, value }: { label: string; value: string }) {
  const app = useApp();
  const actions = useMailActions();
  const list = splitAddrs(value);
  if (!list.length) return null;
  const menu = (a: string): MenuItem[] => [
    { label: "Write a Message", onClick: () => actions.newMessage(undefined, [a]) },
    { label: "All Emails and Files", onClick: () => actions.person(addrOf(a), nameOf(a)) },
    { label: "Add to Address Book", onClick: async () => {
      const books = await api.records("book");
      const personal = books.find((b) => b.data.kind === "personal") || books[0];
      const name = nameOf(a);
      const [first, ...rest] = name.includes("@") ? [""] : name.split(" ");
      await api.saveRecord({ id: 0, kind: "contact", parentId: personal.id, data: { firstName: first, lastName: rest.join(" "), displayName: name, email: addrOf(a), favorite: false } });
      app.toast(`${name} added to ${personal.data.name}`, "ok");
    } },
    { label: "Copy Email Address", onClick: () => navigator.clipboard.writeText(addrOf(a)) },
    { label: "Search for Messages", onClick: () => app.openTab({ kind: "search", title: `Search: ${addrOf(a)}`, params: { text: addrOf(a) } }) },
  ];
  return (
    <div className="hdr-row">
      <span className="hdr-label">{label}</span>
      <span className="hdr-value">
        {list.map((a, i) => (
          <span key={i} className="addr-pill" title={a} onClick={(e) => menuAt(e.currentTarget, menu(a))}>{nameOf(a)}</span>
        ))}
      </span>
    </div>
  );
}

/** What every email's page needs to know: theme, zoom, and whether plain text is shown letter under letter. */
function useDocLook() {
  const app = useApp();
  const phone = usePhone();
  const wide = useWide();
  const theme = app.setting<string>("app.theme");
  const dark = theme === "dark" || (theme === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  const accent = (accentVars(app.setting("app.accent"), dark) as any)["--accent"] as string | undefined;
  return {
    dark, zoom: app.setting<number>("view.zoom"), bodyAs: app.setting<string>("view.bodyAs"), mono: app.setting<boolean>("read.plainMono"),
    // on a tablet the email lies on a tinted sheet (--m3-low)
    page: wide ? (dark ? "#171b1e" : `color-mix(in srgb, ${accent || "#13695e"} 5%, #ffffff)`) : dark ? (phone ? "#111417" : "#1c2028") : undefined, accent,
  };
}

/** "to me and Karim, cc Sofia" */
function toLine(m: FullMessage, own: Set<string>) {
  const names = (v: string) => {
    const l = splitAddrs(v).map((a) => (own.has(addrOf(a).toLowerCase()) ? "me" : nameOf(a)));
    return l.length > 3 ? `${l.slice(0, 2).join(", ")} and ${l.length - 2} more` : l.length > 1 ? `${l.slice(0, -1).join(", ")} and ${l[l.length - 1]}` : l[0] || "";
  };
  const to = names(m.to), cc = names(m.cc);
  return [to && `to ${to}`, cc && `cc ${cc}`].filter(Boolean).join(", ") || "no recipients shown";
}

/** Shown when an email isn't on this device yet: what is known already, and how far the download is. */
export function Arriving({ id, size, small }: { id: number; size: number; small?: boolean }) {
  const [at, setAt] = useState<{ done: number; all: number } | null>(null);
  useEffect(() => {
    const off = listen<{ id: number; done: number; all: number }>("mail-download", (e) => { if (e.payload.id === id) setAt(e.payload); });
    return () => { off.then((f) => f()).catch(() => {}); };
  }, [id]);
  const all = at?.all || size, part = at && all ? Math.min(1, at.done / all) : 0;
  return (
    <div className={"arriving" + (small ? " small" : "")} role="status">
      <span>{part >= 1 ? "Opening..." : `Downloading this email${all > 100_000 ? ` (${at ? `${fmtSize(at.done)} of ` : ""}${fmtSize(all)})` : ""}...`}</span>
      <div className={"arriving-bar" + (part ? "" : " waiting")} role="progressbar" aria-label="Download" aria-valuemin={0} aria-valuemax={100} aria-valuenow={part ? Math.round(part * 100) : undefined}><i style={part ? { width: `${part * 100}%` } : undefined} /></div>
    </div>
  );
}

/** One email of the same conversation: a line that opens into its text. */
function OtherMail({ h, onOpen }: { h: MsgHeader; onOpen?: (id: number) => void }) {
  const app = useApp();
  const look = useDocLook();
  const [m, setM] = useState<FullMessage | null>(null);
  const [open, setOpen] = useState(false);
  const toggle = () => {
    setOpen(!open);
    if (m || open) return;
    api.message(h.id).then(setM).catch((e) => app.toast(errText(e), "error"));
    if (!h.read && app.setting("read.markRead") !== "never") api.setFlag([h.id], "read", true).then(() => app.invalidate()).catch(() => {});
  };
  const who = h.fromName || h.fromAddr;
  return (
    <div className={"other-mail" + (open ? " open" : "") + (h.read ? "" : " unread")}>
      <button className="other-head" aria-expanded={open} onClick={toggle}>
        <span className="avatar small" style={{ background: avatarColor(who) }}>{initials(who)}</span>
        <span className="other-text"><b>{who}</b>{!open && <span className="ellipsis muted">{h.snippet}</span>}</span>
        <span className="other-date">{fmtDate(h.date, "compact")}</span>
      </button>
      {open && !m && <Arriving id={h.id} size={h.size} small />}
      {open && m && <>
        <MailFrame doc={buildDoc(app.setting<boolean>("privacy.trackers") ? { ...m, bodyHtml: withoutTrackers(m.bodyHtml).html } : m, { remote: false, ...look })} zoom={look.zoom} />
        {onOpen && <button className="link-btn" onClick={() => onOpen(h.id)}>Open this email{m.attachments.length ? ` and its ${m.attachments.length === 1 ? "attachment" : `${m.attachments.length} attachments`}` : ""}</button>}
      </>}
    </div>
  );
}

/** The rest of the conversation, folded away until it is asked for. */
function OtherMails({ list, at, onOpen }: { list: MsgHeader[]; at: number; onOpen?: (id: number) => void }) {
  const [open, setOpen] = useState(false);
  const older = list.every((h) => h.date <= at), n = list.length;
  return (
    <div className="other-mails">
      <button className="other-toggle" aria-expanded={open} onClick={() => setOpen(!open)}><ChevronDown size={15} className={open ? "up" : ""} /> {older ? `${n} earlier message${n === 1 ? "" : "s"}` : `${n} more in this conversation`}</button>
      <AnimatePresence initial={false}>
        {open && <motion.div key="l" className="other-list" initial={{ opacity: 0, y: -6 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.16 }}>{list.map((h) => <OtherMail key={h.id} h={h} onOpen={onOpen} />)}</motion.div>}
      </AnimatePresence>
    </div>
  );
}

export function MessageView({ id, inTab, onClose, targets, thread, onOpen }: {
  id: number; inTab?: boolean; onClose?: () => void;
  /** what the action bar acts on: a closed conversation counts as a whole */
  targets?: MsgHeader[];
  /** the other emails of this conversation */
  thread?: MsgHeader[]; onOpen?: (id: number) => void;
}) {
  const app = useApp();
  const actions = useMailActions();
  const unsubscribe = useUnsubscribe();
  const blocker = useBlock();
  const [m, setM] = useState<FullMessage | null>(null);
  const [error, setError] = useState("");
  const [soFar, setSoFar] = useState<FullMessage | null>(null);
  const [allowOnce, setAllowOnce] = useState(false);
  const [images, setImages] = useState<Record<number, string>>({});
  const [findOpen, setFindOpen] = useState(false);
  const [findText, setFindText] = useState("");
  const [inviteShown, setInviteShown] = useState(0);
  const [details, setDetails] = useState(false);
  const [allFiles, setAllFiles] = useState(false);
  const frame = useRef<HTMLIFrameElement>(null);
  const page = useRef<HTMLDivElement>(null);
  const phone = usePhone();
  const look = useDocLook();
  const { bodyAs, zoom } = look;
  const allowedSenders = app.setting<string[]>("privacy.remoteAllowed");

  useEffect(() => {
    let alive = true;
    setAllowOnce(false);
    if (page.current) page.current.scrollTop = 0;
    // a moment's patience, then the page says what is being waited for
    const t = setTimeout(() => { api.peek(id).then((x) => { if (alive) setSoFar(x); }).catch(() => {}); }, 220);
    api.message(id).then((x) => { if (alive) { clearTimeout(t); setSoFar(null); setM(x); setError(""); } }).catch((e) => { clearTimeout(t); if (alive) setError(errText(e)); });
    return () => { alive = false; clearTimeout(t); };
  }, [id, app.dataVersion]);

  useEffect(() => {
    if (!m) return;
    let alive = true;
    const imgs = m.attachments.filter((a) => a.mime.startsWith("image/") && a.size < 5_000_000);
    Promise.all(imgs.map((a) => api.attachment(a.id).then((d) => [a.id, URL.createObjectURL(b64ToBlob(d.dataB64, d.mime))] as const))).then((list) => {
      if (alive) setImages(Object.fromEntries(list));
    });
    return () => { alive = false; };
  }, [m?.id]);

  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (hit(e, "Reading mail") === "find" && !(e.target as HTMLElement)?.closest?.("input,textarea,[contenteditable]")) {
        if (!document.querySelector(".compose-win:not(.minimized)")) { e.preventDefault(); setFindOpen(true); }
      }
    };
    const open = () => setFindOpen(true);
    window.addEventListener("keydown", k);
    window.addEventListener("tamurt-find", open);
    return () => { window.removeEventListener("keydown", k); window.removeEventListener("tamurt-find", open); };
  }, []);

  const [withInside, setWithInside] = useState(0);
  const cleaning = app.setting<boolean>("privacy.trackers");
  const cleaned = useMemo(() => (m?.bodyHtml && cleaning ? withoutTrackers(m.bodyHtml) : null), [m, cleaning]);
  const shown = useMemo(() => (m && cleaned ? { ...m, bodyHtml: cleaned.html } : m), [m, cleaned]);
  // only trackers and no real pictures: nothing to ask about
  const hasRemote = !!shown?.bodyHtml && REMOTE_RE.test(shown.bodyHtml) && bodyAs !== "plain";
  const remoteOk = app.setting<boolean>("privacy.remoteContent") || allowOnce ||
    (m ? allowedSenders.includes(m.fromAddr.toLowerCase()) || allowedSenders.includes("@" + domainOf(m.fromAddr)) : false);
  const cids = useMemo(() => {
    const out: Record<string, string> = {};
    for (const a of m?.attachments || []) if (a.contentId && images[a.id]) out[a.contentId.toLowerCase()] = images[a.id];
    return out;
  }, [m, images]);
  // pictures already shown inside the text are not shown again under it
  const inText = useMemo(() => {
    const html = (m?.bodyHtml || "").toLowerCase();
    return new Set((m?.attachments || []).filter((a) => a.contentId && html.includes(`cid:${a.contentId.toLowerCase()}`)).map((a) => a.id));
  }, [m]);
  const doc = useMemo(() => (shown ? buildDoc(shown, { remote: remoteOk, cids, ...look }) : ""), [shown, remoteOk, cids, look.bodyAs, look.dark, look.zoom, look.mono, look.page, look.accent]);
  const wide = !!m && isDesigned(m, bodyAs);
  const waitLabel = useWaitLabel();
  const canWait = m ? waitLabel([m]) : "";
  const waiting = useWaiting(!!canWait);
  const waits = canWait ? waiting.list?.find((w) => w.mail === m!.id) : undefined;
  const own = useMemo(() => new Set([...app.accounts.map((a) => a.email.toLowerCase()), ...app.identities.map((i) => i.data.email.toLowerCase())]), [app.accounts, app.identities]);

  const scam = useMemo(() => {
    if (!m?.bodyHtml || !app.setting<boolean>("privacy.scamDetect")) return false;
    try {
      const d = new DOMParser().parseFromString(m.bodyHtml, "text/html");
      return [...d.querySelectorAll("a[href]")].some((a) => {
        const text = a.textContent?.trim() || "";
        // Gmail, Outlook and mailing tools wrap links in their own address: the real one counts
        const href = cleanLink(a.getAttribute("href") || "");
        const tm = text.match(/^(https?:\/\/)?([a-z0-9.-]+\.[a-z]{2,})/i);
        const hm = href.match(/^https?:\/\/([^/:?#]+)/i);
        return tm && hm && !hm[1].toLowerCase().endsWith(tm[2].toLowerCase().replace(/^www\./, ""));
      });
    } catch { return false; }
  }, [m, app]);

  const find = (back = false) => {
    const w = frame.current?.contentWindow as any;
    if (w && findText) {
      const ok = w.find(findText, false, back, true, false, false, false);
      if (!ok) app.setStatus(`"${findText}" was not found`);
    }
  };

  if (error) return <div className="msg-pane empty"><p className="muted">{error}</p></div>;
  if (soFar && soFar.id === id && m?.id !== id) {
    const who = soFar.fromName || soFar.fromAddr;
    return (
      <div className={"msg-pane" + (inTab ? " in-tab" : "")}>
        <div className="reader"><div className="reader-col">
          <h2 className="hdr-subject">{soFar.subject || "(no subject)"}</h2>
          <div className="hdr-top">
            <div className="avatar" style={{ background: avatarColor(who) }}>{initials(who)}</div>
            <div className="hdr-from"><div className="hdr-from-name">{who} <span className="hdr-addr">{soFar.fromAddr}</span></div><span className="muted small">{fmtDate(soFar.date, "full")}</span></div>
          </div>
          <Arriving id={id} size={soFar.size} />
        </div></div>
      </div>
    );
  }
  if (!m) return <div className="msg-pane empty" />;

  const folder = app.folders.find((f) => f.id === m.folderId);
  const role = folder?.role || "";
  const tagMap = new Map(app.tags.map((t) => [t.key, t]));
  const sender = m.fromName || m.fromAddr;
  // real files first: pictures that the text already shows (logos, signatures) go last
  // an invitation has its own card, so its calendar file isn't listed again
  const every = m.attachments.filter((a) => inviteShown !== m.id || !isInvite(a)).sort((a, b) => Number(inText.has(a.id)) - Number(inText.has(b.id)));
  // pictures that the text shows are not listed as files, unless they are asked for
  const inside = bodyAs === "plain" ? 0 : every.filter((a) => inText.has(a.id)).length;
  const files = inside && withInside !== m.id ? every.filter((a) => !inText.has(a.id)) : every;
  const totalSize = files.reduce((s, a) => s + a.size, 0);


  const moreMenu = (): MenuItem[] => [
    ...(inTab ? [] : [{ label: "Open in New Tab", onClick: () => actions.openInTab(m) }]),
    ...(app.own || isAndroid ? [] : [{ label: "Open in New Window", onClick: () => actions.openInWindow(m), shortcut: "Shift+Enter" }]),
    { label: "Reply to Sender Only", onClick: () => actions.reply(m.id, "sender") },
    { label: "Forward as Attachment", onClick: () => actions.forward(m.id, "attachment") },
    ...(canWait ? [{ label: canWait, submenu: () => waiting.menu([m]) }] : []),
    { label: "Edit as New Message", onClick: () => actions.editAsNew(m.id), shortcut: "Ctrl+E" },
    { label: "New rule from this email...", onClick: () => actions.createFilterFrom(m) },
    ...(own.has(m.fromAddr.toLowerCase()) ? [] : [blocker.isBlocked(m.fromAddr) ? { label: `Unblock ${m.fromAddr}`, onClick: () => blocker.rulesFor(m.fromAddr).forEach((a) => blocker.unblock(a)) } : { label: `Block ${m.fromAddr}`, onClick: () => blocker.block(m.fromAddr), shortcut: "Shift+B" }]),
    { separator: true },
    { label: "Find in This Message...", onClick: () => setFindOpen(true), shortcut: "Ctrl+F" },
    { label: "Message Body As", submenu: [
      { label: "Original HTML", checked: bodyAs === "html", radio: true, onClick: () => app.setSetting("view.bodyAs", "html") },
      { label: "Simple HTML", checked: bodyAs === "simple", radio: true, onClick: () => app.setSetting("view.bodyAs", "simple") },
      { label: "Plain Text", checked: bodyAs === "plain", radio: true, onClick: () => app.setSetting("view.bodyAs", "plain") },
    ] },
    { label: "Headers", submenu: [
      { label: "Normal", checked: app.setting("view.headers") === "normal", radio: true, onClick: () => app.setSetting("view.headers", "normal") },
      { label: "All", checked: app.setting("view.headers") === "all", radio: true, onClick: () => app.setSetting("view.headers", "all") },
    ] },
    { label: "View Source", onClick: () => actions.viewSource(m), shortcut: "Ctrl+U" },
    { label: "Save As...", onClick: () => actions.saveAs(m), shortcut: "Ctrl+S" },
    { label: "Save as PDF", onClick: () => actions.savePdf(m), shortcut: "Ctrl+Shift+P" },
    { label: "Print...", onClick: () => actions.print(m), shortcut: "Ctrl+P" },
  ];

  // your own emails need no check
  const check = m.sender && !own.has(m.fromAddr.toLowerCase()) && !["sent", "drafts", "outbox", "templates"].includes(role) ? m.sender : null;
  const FEW = phone ? 4 : 6;
  const when = sameDay(m.date, Date.now()) ? fmtTime(m.date) : fmtDate(m.date, "full");
  const others = thread?.length ? <OtherMails key={m.id} list={thread} at={m.date} onOpen={onOpen} /> : null;
  const newestFirst = app.setting<boolean>("view.newestFirst") !== false;

  return (
    <div className={"msg-pane" + (inTab ? " in-tab" : "") + (wide ? " wide" : "")}>
      {!phone && <ActionBar targets={targets?.length ? targets : [m]} single={m} role={role} more={moreMenu} onClose={!app.own && inTab ? onClose : undefined} />}
      {findOpen && (
        <div className="find-bar">
          <Search size={14} />
          <input autoFocus value={findText} placeholder="Find in this message" onChange={(e) => setFindText(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter") find(e.shiftKey); if (e.key === "Escape") { e.stopPropagation(); setFindOpen(false); } }} />
          <button className="icon-btn tiny" onClick={() => find(true)}><ArrowUp size={13} /></button>
          <button className="icon-btn tiny" onClick={() => find(false)}><ArrowDown size={13} /></button>
          <button className="icon-btn tiny" onClick={() => setFindOpen(false)}><X size={13} /></button>
        </div>
      )}
      <div className="reader" ref={page}>
        <div className="reader-col">
          {!newestFirst && others}
          <h2 className="hdr-subject">{m.subject || "(no subject)"}</h2>
          {(m.pinned || m.muted || m.priority <= 2 || m.tags.length > 0) && (
            <div className="hdr-marks">
              {m.pinned && <button className="mark-chip" title="Unpin" onClick={() => actions.pin([m], false)}><Pin size={12} fill="currentColor" /> Pinned</button>}
              {m.muted && <button className="mark-chip" title="Unmute" onClick={() => actions.mute([m], false)}><BellOff size={12} /> Muted</button>}
              {m.priority <= 2 && <span className="prio-chip">High priority</span>}
              {m.tags.map((t) => tagMap.get(t) && <span key={t} className="tag-chip" style={{ background: tagMap.get(t)!.color }}>{tagMap.get(t)!.name}</span>)}
            </div>
          )}
          <div className="hdr-top">
            <div className="avatar" style={{ background: avatarColor(sender) }}>{initials(sender)}</div>
            <div className="hdr-from">
              <div className="hdr-from-name" onClick={(e) => menuAt(e.currentTarget, [
              { label: "Write a Message", onClick: () => actions.newMessage(undefined, [`${m.fromName} <${m.fromAddr}>`]) },
              { label: "All Emails and Files", onClick: () => actions.person(m.fromAddr, m.fromName) },
              { label: "Add to Address Book", onClick: async () => {
                const books = await api.records("book");
                const personal = books.find((b) => b.data.kind === "personal") || books[0];
                const [first, ...rest] = (m.fromName || "").split(" ");
                await api.saveRecord({ id: 0, kind: "contact", parentId: personal.id, data: { firstName: first, lastName: rest.join(" "), displayName: m.fromName || m.fromAddr, email: m.fromAddr, favorite: false } });
                app.toast(`${sender} added to ${personal.data.name}`, "ok");
              } },
              { label: "Copy Email Address", onClick: () => navigator.clipboard.writeText(m.fromAddr) },
              { label: "New rule from this sender...", onClick: () => actions.createFilterFrom(m) },
            ])}>
              {m.fromName || m.fromAddr}{check?.verdict === "good" && !check.nameSays && <span className="sender-ok" title={`${check.by} checked it: this email really comes from ${check.domain}.`}><BadgeCheck size={14} aria-label={`Really from ${check.domain}`} /></span>}{m.fromName && <> <span className="hdr-addr">{m.fromAddr}</span></>}
            </div>
              <button className="hdr-to" aria-expanded={details} title={details ? "Hide the details" : "Show all recipients and the full date"} onClick={() => setDetails(!details)}><span className="ellipsis">{toLine(m, own)}, {when}</span> <ChevronDown size={13} className={details ? "up" : ""} /></button>
            </div>
            <button className={"icon-btn star-toggle" + (m.starred ? " on starred" : "")} onClick={() => actions.star([m])} title={m.starred ? "Remove star" : "Star"} aria-label={m.starred ? "Remove star" : "Star"}><Star size={18} fill={m.starred ? "currentColor" : "none"} /></button>
          </div>
          {(details || app.setting("view.headers") === "all") && (
            <div className="hdr-details">
              <AddressList label="From" value={`${m.fromName} <${m.fromAddr}>`} />
              <AddressList label="To" value={m.to} />
              <AddressList label="Cc" value={m.cc} />
              {m.bcc && <AddressList label="Bcc" value={m.bcc} />}
              {m.replyTo && <AddressList label="Reply-To" value={m.replyTo} />}
              {check?.verdict && <div className="hdr-row"><span className="hdr-label">Sender</span><span className="hdr-value">{check.verdict === "good" ? `Really from ${check.domain} (checked by ${check.by})` : check.verdict === "bad" ? `Failed the check of ${check.domain} (checked by ${check.by})` : `Not confirmed: ${check.domain} gives mail providers no way to check it`}</span></div>}
              {cleaned && cleaned.pictures + cleaned.links > 0 && <div className="hdr-row"><span className="hdr-label">Trackers</span><span className="hdr-value">Removed: {[cleaned.pictures && `${cleaned.pictures} hidden picture${cleaned.pictures > 1 ? "s" : ""}`, cleaned.links && `tracking words in ${cleaned.links} link${cleaned.links > 1 ? "s" : ""}`].filter(Boolean).join(", ")}</span></div>}
              <div className="hdr-row"><span className="hdr-label">Date</span><span className="hdr-value">{fmtDate(m.date, "full")}</span></div>
              {app.setting("view.headers") === "all" && <>
                <div className="hdr-row"><span className="hdr-label">Message-ID</span><span className="hdr-value">{m.messageId}</span></div>
                {m.inReplyTo && <div className="hdr-row"><span className="hdr-label">In-Reply-To</span><span className="hdr-value">{m.inReplyTo}</span></div>}
                <div className="hdr-row"><span className="hdr-label">Folder</span><span className="hdr-value">{folder?.name} ({app.accountOf(m.accountId)?.name})</span></div>
                <div className="hdr-row"><span className="hdr-label">Size</span><span className="hdr-value">{fmtSize(m.size)} · Junk score {m.junkScore}</span></div>
              </>}
            </div>
          )}
          {(files.length > 0 || inside > 0) && (
            <div className="attach-bar">
              <div className="attach-list" style={files.length ? undefined : { display: "none" }}>
            {(allFiles ? files : files.slice(0, FEW)).map((a, i) => (
              <div key={a.id} className="attach-item" title={`Open ${a.filename}`} role="button" tabIndex={0}
                onClick={(e) => { if (!(e.target as HTMLElement).closest("button")) openFiles(files, i, e.currentTarget); }}
                onKeyDown={(e) => { if ((e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) { e.preventDefault(); e.stopPropagation(); openFiles(files, i, e.currentTarget); } }}
                onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, [
                  { label: "Open", onClick: () => openFiles(files, i) },
                  { label: "Open in another app", onClick: () => api.saveAttachment(a.id, true).catch((err) => app.toast(errText(err), "error")) },
                  { label: "Save to Downloads", onClick: () => api.saveAttachment(a.id, false).then((p) => app.toast(`Saved to ${p}`, "ok")) },
                ]); }}>
                <FileGlyph file={a} />
                <span className="attach-text"><span className="attach-name">{a.filename}</span><span className="attach-size">{fmtSize(a.size)}</span></span>
                <button className="icon-btn tiny" title="Save" onClick={() => api.saveAttachment(a.id, false).then((p) => app.toast(`Saved to ${p}`, "ok"))}><Download size={13} /></button>
              </div>
            ))}
              </div>
              {(files.length > 1 || (inside > 0 && withInside !== m.id)) && (
                <div className="attach-foot">
                  {files.length > FEW && <button className="link-btn" onClick={() => setAllFiles(!allFiles)}>{allFiles ? "Show fewer" : `Show all ${files.length}`}</button>}
                  {inside > 0 && withInside !== m.id && <button className="link-btn" onClick={() => setWithInside(m.id)}><ImageIcon size={13} /> {inside === 1 ? "1 picture in the text" : `${inside} pictures in the text`}</button>}
                  {files.length > 1 && <button className="link-btn" onClick={async () => { for (const a of files) await api.saveAttachment(a.id, false); app.toast(`Saved ${files.length} file(s) to your Downloads folder`, "ok"); }}><Download size={13} /> Save all {files.length} ({fmtSize(totalSize)})</button>}
                </div>
              )}
            </div>
          )}
      {(() => {
        // OpenPGP: what Tamurt could check about this email
        let sec: Security | null = null;
        try { sec = m.security ? JSON.parse(m.security) : null; } catch { sec = null; }
        if (!sec) return null;
        const sig = sec.signature;
        const cls = sec.error || sig === "bad" || sig === "other" ? "bad" : sig === "good" ? "good" : "info";
        const parts: React.ReactNode[] = [];
        if (sec.error) parts.push(<span key="e">{sec.error}</span>);
        else if (sec.encrypted) parts.push(<span key="enc"><b>Encrypted.</b> Only you and the other people on this email can read it.</span>);
        if (sig === "good") parts.push(<span key="g"> Signed by <b>{sec.signer}</b>: the signature checks out.</span>);
        if (sig === "bad") parts.push(<span key="b"> <b>The signature does not match.</b> This email was changed after it was signed, or it did not come from {sec.signer}.</span>);
        const by = sec.issuer ? ` ${sec.issuer} vouches for the address.` : "";
        if (sec.kind === "smime") {
          if (sig === "good" && by) parts.push(<span key="i">{by}</span>);
          if (sig === "untrusted") parts.push(<span key="t"> Signed by <b>{sec.signer}</b> and unchanged, but this device doesn't know who issued the certificate{sec.issuer ? ` (${sec.issuer})` : ""}. Check with them that it is theirs.</span>);
          if (sig === "expired") parts.push(<span key="x"> Signed by <b>{sec.signer}</b> and unchanged. The certificate has run out since then.</span>);
          if (sig === "other") parts.push(<span key="o"> <b>Signed by somebody else.</b> The email shows {m.fromAddr}, but the signature belongs to {sec.signer}.</span>);
        }
        if (sig === "unknown" && sec.kind !== "smime") parts.push(<span key="u"> Signed, but Tamurt doesn't have {sec.signer}'s key to check it. Import their public key in Settings &gt; Privacy and security.</span>);
        const Icon = cls === "bad" ? ShieldX : sig === "good" ? ShieldCheck : sec.encrypted ? Lock : ShieldQuestion;
        return <div className={"sec-banner " + cls} role="status"><Icon size={15} /><span>{parts}</span></div>;
      })()}
          <NoteCard key={m.id} m={m} />
      {waits && (
        <div className="notice waiting-bar"><AlarmClock size={16} /> <span>{waits.due <= Date.now() ? (waits.theirs ? `${waits.to} hasn't written again yet.` : "Nobody has replied yet.") : <>You'll be reminded <b>{whenText(waits.due)}</b> if {waits.theirs ? `${waits.to} hasn't written again` : "nobody has replied"}.</>}</span>
          <button className="btn small" onClick={(e) => menuAt(e.currentTarget, waiting.change(waits))}>Change</button>
        </div>
      )}
          {phone && (role === "drafts" || role === "outbox") && <div className="notice"><Pencil size={16} /> This is a draft. <button className="btn small" onClick={() => actions.openDraft(m.id)}>Edit</button></div>}
      {m.unsub && !m.junk && (
        <div className="notice unsub-bar"><MailMinus size={16} /> <span>This is a mailing list from <b>{m.fromName || m.fromAddr}</b>.</span>
          <button className="btn small" onClick={() => unsubscribe(m.id, m.fromName || m.fromAddr)}>Unsubscribe</button>
        </div>
      )}
      {m.junk && (
        <div className="notice junk"><Flame size={16} /> {blocker.isBlocked(m.fromAddr) ? "You blocked this sender." : "Tamurt thinks this message is junk mail."}
          {blocker.isBlocked(m.fromAddr)
            ? <button className="btn small" onClick={async () => { for (const a of blocker.rulesFor(m.fromAddr)) await blocker.unblock(a); actions.junk([m], false); }}>Unblock sender</button>
            : <button className="btn small" onClick={() => actions.junk([m], false)}>Not Junk</button>}
        </div>
      )}
      {check?.verdict === "bad" && <div className="notice warn sender-bad"><ShieldAlert size={16} /> <span><b>This may not be from {check.domain}.</b> {check.domain} lets mail providers check its emails, and this one failed. Don't open its files or links, and don't answer with passwords or money.</span></div>}
      {check?.nameSays && <div className="notice warn sender-bad"><ShieldAlert size={16} /> <span>The name says <b>{check.nameSays}</b>, but the email comes from <b>{m.fromAddr}</b>.</span></div>}
      {scam && <div className="notice warn"><AlertTriangle size={16} /> This message may be a scam: a link's text doesn't match where it goes.</div>}
      {hasRemote && !remoteOk && (
        <div className="notice remote-bar"><ShieldAlert size={16} /> <span>Pictures from the internet are hidden, so the sender can't see when you open this email.</span>
          <span className="split-btn">
            <button className="btn small primary" onClick={() => setAllowOnce(true)}>Show pictures</button>
            <button className="btn small primary split-arrow" aria-label="More choices" onClick={(e) => menuAt(e.currentTarget, [
              { label: "Show pictures this time", onClick: () => setAllowOnce(true) },
              { label: `Always show pictures from ${m.fromAddr}`, onClick: () => app.setSetting("privacy.remoteAllowed", [...allowedSenders, m.fromAddr.toLowerCase()]) },
              ...(domainOf(m.fromAddr) ? [{ label: `Always show pictures from everyone at ${domainOf(m.fromAddr)}`, onClick: () => app.setSetting("privacy.remoteAllowed", [...allowedSenders, "@" + domainOf(m.fromAddr)]) }] : []),
              { separator: true },
              { label: "Always show pictures in all email...", onClick: () => app.openDialog("confirm", { title: "Show pictures in all email?", text: "Senders will be able to see when and where you open their emails. You can change this in Settings > Privacy and security.", okLabel: "Show them", onOk: () => app.setSetting("privacy.remoteContent", true) }) },
            ])}><ChevronDown size={12} /></button>
          </span>
        </div>
      )}
          {m.attachments.some(isInvite) && <InviteCard key={m.id} m={m} onRead={() => setInviteShown(m.id)} />}
        </div>
        <div className="reader-body"><MailFrame doc={doc} zoom={zoom} frame={frame} smallest={phone ? 0.5 : 0.75} /></div>
        <div className="reader-col after">
          {m.attachments.some((a) => images[a.id] && !inText.has(a.id)) && (
            <div className="inline-images">
              {m.attachments.filter((a) => images[a.id] && !inText.has(a.id)).map((a) => (
                <figure key={a.id}><img src={images[a.id]} alt={a.filename} /><figcaption>{a.filename}</figcaption></figure>
              ))}
            </div>
          )}
          {newestFirst && others}
        </div>
      </div>
    </div>
  );
}

export function MultiSummary({ headers }: { headers: { subject: string; fromName: string; fromAddr: string; date: number; read: boolean }[] }) {
  const unread = headers.filter((h) => !h.read).length;
  return (
    <div className="msg-pane summary">
      <div className="summary-card">
        <h2>{headers.length} messages selected</h2>
        <p className="muted">{unread} unread. The buttons above work on all of them.</p>
        <ul className="summary-list">
          {headers.slice(0, 12).map((h, i) => (
            <li key={i}><b>{h.fromName || h.fromAddr}</b> - {h.subject} <span className="muted small">{fmtDate(h.date)}</span></li>
          ))}
          {headers.length > 12 && <li className="muted">and {headers.length - 12} more...</li>}
        </ul>
      </div>
    </div>
  );
}
