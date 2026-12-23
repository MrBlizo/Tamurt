import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Archive, ChevronDown, Download, ExternalLink, FileText, Flame, Forward, Image as ImageIcon, MoreHorizontal, Paperclip, Pencil,
  Reply, ReplyAll, ShieldAlert, Star, Trash2, X, Search, ArrowUp, ArrowDown, AlertTriangle, Lock, ShieldCheck, ShieldQuestion, ShieldX, AlarmClock, MailMinus, Pin, BellOff } from "lucide-react";
import { api, errText, FullMessage, Rec, Security } from "../../api";
import { useApp } from "../../store";
import { useSnooze, useUnsubscribe } from "../Productivity";
import { useMailActions } from "../../mailActions";
import { avatarColor, b64ToBlob, escapeHtml, fmtDate, fmtSize, initials, splitAddrs, nameOf, addrOf } from "../../util";
import { MenuItem, menuAt, showMenu } from "../Menu";
import { FileGlyph, openFiles } from "../Viewer";
import { editNote, NoteCard, useBlock, useQuickSteps } from "../Everyday";
import { InviteCard, isInvite } from "./InviteCard";

const REMOTE_RE = /(\b(src|background|poster)\s*=\s*["']?\s*https?:|url\(\s*["']?https?:)/i;

function plainToHtml(text: string) {
  return escapeHtml(text)
    .split("\n")
    .map((l) => (/^(&gt;\s?)+/.test(l) ? `<span class="pwq">${l}</span>` : l))
    .join("\n")
    .replace(/(https?:\/\/[^\s<]+)/g, '<a href="$1">$1</a>');
}

function simpleHtml(html: string) {
  return html.replace(/<style[\s\S]*?<\/style>/gi, "").replace(/\sstyle\s*=\s*"[^"]*"/gi, "").replace(/\sstyle\s*=\s*'[^']*'/gi, "").replace(/<\/?(font|center)[^>]*>/gi, "");
}

const BLANK = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
const isRemote = (v: string) => /^\s*(https?:)?\/\//i.test(v);

/** Pictures the email shows inside its text ("cid:...") point to its attached copies. */
export function fillInlineImages(html: string, cids: Record<string, string>) {
  if (!Object.keys(cids).length) return html;
  return html.replace(/cid:([^"'()\s>]+)/gi, (all, id: string) => {
    let key = id;
    try { key = decodeURIComponent(id); } catch { /* keep as is */ }
    return cids[key.replace(/^<|>$/g, "").toLowerCase()] || all;
  });
}

/** Blocked remote pictures become quiet empty space of their size, not broken-image boxes. */
export function blockRemoteImages(html: string) {
  return html
    .replace(/<img\b[^>]*>/gi, (tag) => {
      const src = /\ssrc\s*=\s*("([^"]*)"|'([^']*)'|([^\s>]+))/i.exec(tag);
      const v = src ? (src[2] ?? src[3] ?? src[4] ?? "") : "";
      if (!src || !isRemote(v)) return tag;
      const num = (n: string) => { const m = new RegExp(`\\s${n}\\s*=\\s*["']?(\\d+)`, "i").exec(tag); return m ? Number(m[1]) : 0; };
      const w = num("width"), h = num("height");
      const size = w && h ? `width:${w}px;height:${h}px;` : "width:0;height:0;";
      let t = tag.replace(src[0], ` src="${BLANK}" data-pw-blocked="1"`).replace(/\ssrcset\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, "").replace(/\salt\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, ' alt=""');
      t = /\sstyle\s*=\s*"/i.test(t) ? t.replace(/(\sstyle\s*=\s*")/i, `$1${size}`) : t.replace(/^<img/i, `<img style="${size}"`);
      return t;
    })
    .replace(/\sbackground\s*=\s*("\s*(https?:)?\/\/[^"]*"|'\s*(https?:)?\/\/[^']*')/gi, "");
}

const domainOf = (a: string) => (a.split("@")[1] || "").toLowerCase();

/** colour set by the email itself: a CSS colour or background, or an old-style colour attribute */
const OWN_COLOURS_RE = /(^|[\s;"'{])(color|background(-color)?)\s*:|\s(bgcolor|color|text)\s*=/i;

export function buildDoc(m: { bodyHtml: string; bodyText: string }, opts: { remote: boolean; bodyAs: string; dark: boolean; zoom: number; cids?: Record<string, string> }) {
  let inner: string;
  if (opts.bodyAs === "plain" || !m.bodyHtml) inner = `<pre class="pw-plain">${plainToHtml(m.bodyText || "")}</pre>`;
  else {
    inner = opts.bodyAs === "simple" ? simpleHtml(m.bodyHtml) : m.bodyHtml;
    inner = fillInlineImages(inner, opts.cids || {});
    if (!opts.remote) inner = blockRemoteImages(inner);
  }
  const csp = opts.remote
    ? "default-src 'none'; img-src * data: blob:; style-src 'unsafe-inline' *; font-src * data:; media-src *"
    : "default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; font-src data:";
  // an email that sets its own colours (most designed mail, and Outlook's black text) would
  // be unreadable on a dark page: in dark mode it keeps a light page, as Thunderbird does
  const ownColours = opts.bodyAs !== "plain" && !!m.bodyHtml && OWN_COLOURS_RE.test(inner);
  const dark = opts.dark && !ownColours;
  const fg = dark ? "#e3e6ec" : "#1d2330";
  const bg = dark ? "#1b1f27" : "#ffffff";
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${csp}">
<style>
html{background:${bg}}
body{font:14px/1.55 "Segoe UI",system-ui,sans-serif;color:${fg};margin:14px 22px 30px;word-wrap:break-word;zoom:${opts.zoom}%}
blockquote{border-left:3px solid #0e9f9a;margin:8px 0;padding:2px 0 2px 12px;color:${dark ? "#aab2c0" : "#4b5566"}}
.pw-quote-header{color:${dark ? "#aab2c0" : "#4b5566"};margin-top:12px}
pre.pw-plain{white-space:pre-wrap;font-family:"Cascadia Mono",Consolas,monospace;font-size:13px}
.pwq{color:#0e7c86}
img{max-width:100%;height:auto}
img[data-pw-blocked]{background:${dark ? "#262b34" : "#f1f3f6"};border-radius:3px}
a{color:${dark ? "#6cc7f0" : "#1660c6"}}
table.pw-fwd th{text-align:right;padding-right:6px;color:#667}
.pw-signature{color:${dark ? "#98a1b0" : "#5d6777"}}
::selection{background:#bde4e2}
</style></head><body>${inner}</body></html>`;
}


function AddressList({ label, value }: { label: string; value: string }) {
  const app = useApp();
  const actions = useMailActions();
  const list = splitAddrs(value);
  if (!list.length) return null;
  const menu = (a: string): MenuItem[] => [
    { label: "Write a Message", onClick: () => actions.newMessage(undefined, [a]) },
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

export function MessageView({ id, inTab, onClose }: { id: number; inTab?: boolean; onClose?: () => void }) {
  const app = useApp();
  const actions = useMailActions();
  const snoozer = useSnooze();
  const unsubscribe = useUnsubscribe();
  const quick = useQuickSteps();
  const blocker = useBlock();
  const [m, setM] = useState<FullMessage | null>(null);
  const [error, setError] = useState("");
  const [allowOnce, setAllowOnce] = useState(false);
  const [images, setImages] = useState<Record<number, string>>({});
  const [findOpen, setFindOpen] = useState(false);
  const [findText, setFindText] = useState("");
  const [inviteShown, setInviteShown] = useState(0);
  const frame = useRef<HTMLIFrameElement>(null);
  const bodyAs = app.setting<string>("view.bodyAs");
  const zoom = app.setting<number>("view.zoom");
  const dark = app.setting<string>("app.theme") === "dark";
  const allowedSenders = app.setting<string[]>("privacy.remoteAllowed");

  useEffect(() => {
    let alive = true;
    setAllowOnce(false);
    api.message(id).then((x) => { if (alive) { setM(x); setError(""); } }).catch((e) => alive && setError(errText(e)));
    return () => { alive = false; };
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
      if ((e.ctrlKey && e.key.toLowerCase() === "f") && !(e.target as HTMLElement)?.closest?.("input,textarea,[contenteditable]")) {
        if (!document.querySelector(".compose-win:not(.minimized)")) { e.preventDefault(); setFindOpen(true); }
      }
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, []);

  const hasRemote = !!m?.bodyHtml && REMOTE_RE.test(m.bodyHtml) && bodyAs !== "plain";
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
  const doc = useMemo(() => (m ? buildDoc(m, { remote: remoteOk, bodyAs, dark, zoom, cids }) : ""), [m, remoteOk, bodyAs, dark, zoom, cids]);

  const scam = useMemo(() => {
    if (!m?.bodyHtml || !app.setting<boolean>("privacy.scamDetect")) return false;
    try {
      const d = new DOMParser().parseFromString(m.bodyHtml, "text/html");
      return [...d.querySelectorAll("a[href]")].some((a) => {
        const text = a.textContent?.trim() || "";
        const href = a.getAttribute("href") || "";
        const tm = text.match(/^(https?:\/\/)?([a-z0-9.-]+\.[a-z]{2,})/i);
        const hm = href.match(/^https?:\/\/([^/:?#]+)/i);
        return tm && hm && !hm[1].toLowerCase().endsWith(tm[2].toLowerCase().replace(/^www\./, ""));
      });
    } catch { return false; }
  }, [m, app]);

  const onFrameLoad = () => {
    const d = frame.current?.contentDocument;
    if (!d) return;
    d.addEventListener("click", (e) => {
      const a = (e.target as HTMLElement).closest("a");
      if (a && a.getAttribute("href")) {
        e.preventDefault();
        const href = a.getAttribute("href")!;
        if (href.startsWith("mailto:")) actions.newMessage(undefined, [decodeURIComponent(href.slice(7).split("?")[0])]);
        else if (/^https?:/.test(href)) api.openExternal(href).catch(() => {});
      }
    });
    d.addEventListener("keydown", (e) => {
      // let shortcuts work while the message body has focus
      window.dispatchEvent(new KeyboardEvent("keydown", { key: e.key, ctrlKey: e.ctrlKey, shiftKey: e.shiftKey, altKey: e.altKey, bubbles: true }));
    });
  };

  const find = (back = false) => {
    const w = frame.current?.contentWindow as any;
    if (w && findText) {
      const ok = w.find(findText, false, back, true, false, false, false);
      if (!ok) app.setStatus(`"${findText}" was not found`);
    }
  };

  if (error) return <div className="msg-pane empty"><p className="muted">{error}</p></div>;
  if (!m) return <div className="msg-pane empty" />;

  const folder = app.folders.find((f) => f.id === m.folderId);
  const role = folder?.role || "";
  const tagMap = new Map(app.tags.map((t) => [t.key, t]));
  const sender = m.fromName || m.fromAddr;
  // real files first: pictures that the text already shows (logos, signatures) go last
  // an invitation has its own card, so its calendar file isn't listed again
  const files = m.attachments.filter((a) => inviteShown !== m.id || !isInvite(a)).sort((a, b) => Number(inText.has(a.id)) - Number(inText.has(b.id)));
  const totalSize = files.reduce((s, a) => s + a.size, 0);


  const moreMenu = (): MenuItem[] => [
    ...(inTab ? [] : [{ label: "Open in New Tab", onClick: () => actions.openInTab(m) }]),
    { label: m.read ? "Mark as Unread" : "Mark as Read", onClick: () => actions.read([m], !m.read), shortcut: "M" },
    { label: m.starred ? "Remove Star" : "Add Star", onClick: () => actions.star([m]), shortcut: "S" },
    { label: m.pinned ? "Unpin" : "Pin to Top", onClick: () => actions.pin([m]), shortcut: "I" },
    { label: m.muted ? "Unmute Conversation" : "Mute Conversation", onClick: () => actions.mute([m]), shortcut: "Shift+M" },
    { label: "Note...", onClick: () => editNote(m.id), shortcut: "E" },
    { label: "Quick Steps", submenu: () => quick.menu([m]) },
    { label: "Tag", submenu: () => [
      { label: "Remove All Tags", onClick: () => actions.tag([m], null, "clear"), shortcut: "0" },
      { separator: true },
      ...app.tags.map((t, i) => ({ label: t.name, color: t.color, checked: m.tags.includes(t.key), shortcut: i < 9 ? String(i + 1) : undefined, onClick: () => actions.tag([m], t.key) })),
    ] },
    { separator: true },
    { label: "Forward as Attachment", onClick: () => actions.forward(m.id, "attachment") },
    { label: "Edit as New Message", onClick: () => actions.editAsNew(m.id), shortcut: "Ctrl+E" },
    { label: "Create Filter From Message...", onClick: () => actions.createFilterFrom(m) },
    blocker.isBlocked(m.fromAddr) ? { label: `Unblock ${m.fromAddr}`, onClick: () => blocker.rulesFor(m.fromAddr).forEach((a) => blocker.unblock(a)) } : { label: `Block ${m.fromAddr}`, onClick: () => blocker.block(m.fromAddr), shortcut: "Shift+B" },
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
    { label: "Print...", onClick: () => actions.print(m), shortcut: "Ctrl+P" },
  ];

  return (
    <div className={"msg-pane" + (inTab ? " in-tab" : "")}>
      <div className="msg-header">
        <div className="hdr-top">
          <div className="avatar" style={{ background: avatarColor(sender) }}>{initials(sender)}</div>
          <div className="hdr-from">
            <div className="hdr-from-name" onClick={(e) => menuAt(e.currentTarget, [
              { label: "Write a Message", onClick: () => actions.newMessage(undefined, [`${m.fromName} <${m.fromAddr}>`]) },
              { label: "Add to Address Book", onClick: async () => {
                const books = await api.records("book");
                const personal = books.find((b) => b.data.kind === "personal") || books[0];
                const [first, ...rest] = (m.fromName || "").split(" ");
                await api.saveRecord({ id: 0, kind: "contact", parentId: personal.id, data: { firstName: first, lastName: rest.join(" "), displayName: m.fromName || m.fromAddr, email: m.fromAddr, favorite: false } });
                app.toast(`${sender} added to ${personal.data.name}`, "ok");
              } },
              { label: "Copy Email Address", onClick: () => navigator.clipboard.writeText(m.fromAddr) },
              { label: "Create Filter From...", onClick: () => actions.createFilterFrom(m) },
            ])}>
              {m.fromName || m.fromAddr} <span className="hdr-addr">&lt;{m.fromAddr}&gt;</span>
            </div>
            <div className="hdr-date">{fmtDate(m.date, "full")}</div>
          </div>
          <div className="hdr-actions">
            {role === "drafts" || role === "outbox" ? (
              <button className="btn" onClick={() => actions.openDraft(m.id)}><Pencil size={15} /> Edit</button>
            ) : role === "templates" ? (
              <button className="btn" onClick={() => actions.editAsNew(m.id)}><Pencil size={15} /> Use Template</button>
            ) : (
              <>
                <div className="split-btn">
                  <button className="btn" onClick={() => actions.reply(m.id)} title="Reply (Ctrl+R)"><Reply size={15} /> Reply</button>
                  <button className="btn split-arrow" onClick={(e) => menuAt(e.currentTarget, [
                    { label: "Reply to Sender", onClick: () => actions.reply(m.id, "sender") },
                    { label: "Reply to All", onClick: () => actions.reply(m.id, "all"), shortcut: "Ctrl+Shift+R" },
                  ])}><ChevronDown size={13} /></button>
                </div>
                <button className="btn" onClick={() => actions.reply(m.id, "all")} title="Reply All (Ctrl+Shift+R)"><ReplyAll size={15} /> Reply All</button>
                <div className="split-btn">
                  <button className="btn" onClick={() => actions.forward(m.id)} title="Forward (Ctrl+L)"><Forward size={15} /> Forward</button>
                  <button className="btn split-arrow" onClick={(e) => menuAt(e.currentTarget, [
                    { label: "Forward Inline", onClick: () => actions.forward(m.id, "inline") },
                    { label: "Forward as Attachment", onClick: () => actions.forward(m.id, "attachment") },
                  ])}><ChevronDown size={13} /></button>
                </div>
              </>
            )}
            <button className="icon-btn" title="Snooze (Z)" onClick={(e) => menuAt(e.currentTarget, snoozer.menu([m]))}><AlarmClock size={17} /></button>
            <button className="icon-btn" title="Archive (A)" onClick={() => actions.archive([m])}><Archive size={17} /></button>
            <button className={"icon-btn" + (m.junk ? " active-junk" : "")} title={m.junk ? "Not Junk (Shift+J)" : "Junk (J)"} onClick={() => actions.junk([m], !m.junk)}><Flame size={17} /></button>
            <button className="icon-btn" title="Delete (Del)" onClick={() => actions.del([m])}><Trash2 size={17} /></button>
            <button className="icon-btn" title="More" onClick={(e) => menuAt(e.currentTarget, moreMenu())}><MoreHorizontal size={17} /></button>
            {inTab && onClose && <button className="icon-btn" title="Close" onClick={onClose}><X size={17} /></button>}
          </div>
        </div>
        <div className="hdr-subject">
          <span className={"star-toggle" + (m.starred ? " on" : "")} onClick={() => actions.star([m])} title="Star"><Star size={16} fill={m.starred ? "currentColor" : "none"} /></span>
          <span>{m.subject || "(no subject)"}</span>
          {m.pinned && <button className="mark-chip" title="Unpin" onClick={() => actions.pin([m], false)}><Pin size={12} fill="currentColor" /> Pinned</button>}
          {m.muted && <button className="mark-chip" title="Unmute" onClick={() => actions.mute([m], false)}><BellOff size={12} /> Muted</button>}
          {m.priority <= 2 && <span className="prio-chip">High priority</span>}
          {m.tags.map((t) => tagMap.get(t) && <span key={t} className="tag-chip" style={{ background: tagMap.get(t)!.color }}>{tagMap.get(t)!.name}</span>)}
        </div>
        <AddressList label="To" value={m.to} />
        <AddressList label="Cc" value={m.cc} />
        {m.bcc && <AddressList label="Bcc" value={m.bcc} />}
        {m.replyTo && <AddressList label="Reply-To" value={m.replyTo} />}
        {app.setting("view.headers") === "all" && (
          <div className="hdr-extra">
            <div><span className="hdr-label">Message-ID</span> {m.messageId}</div>
            {m.inReplyTo && <div><span className="hdr-label">In-Reply-To</span> {m.inReplyTo}</div>}
            <div><span className="hdr-label">Folder</span> {folder?.name} ({app.accountOf(m.accountId)?.name})</div>
            <div><span className="hdr-label">Size</span> {fmtSize(m.size)} · Junk score {m.junkScore}</div>
          </div>
        )}
      </div>
      {(() => {
        // OpenPGP: what Tamurt could check about this email
        let sec: Security | null = null;
        try { sec = m.security ? JSON.parse(m.security) : null; } catch { sec = null; }
        if (!sec) return null;
        const sig = sec.signature;
        const cls = sec.error || sig === "bad" ? "bad" : sig === "good" ? "good" : "info";
        const parts: React.ReactNode[] = [];
        if (sec.error) parts.push(<span key="e">{sec.error}</span>);
        else if (sec.encrypted) parts.push(<span key="enc"><b>Encrypted.</b> Only you and the other people on this email can read it.</span>);
        if (sig === "good") parts.push(<span key="g"> Signed by <b>{sec.signer}</b>: the signature checks out.</span>);
        if (sig === "bad") parts.push(<span key="b"> <b>The signature does not match.</b> This email was changed after it was signed, or it did not come from {sec.signer}.</span>);
        if (sig === "unknown") parts.push(<span key="u"> Signed, but Tamurt doesn't have {sec.signer}'s key to check it. Import their public key in Settings &gt; Privacy &amp; Security.</span>);
        const Icon = cls === "bad" ? ShieldX : sig === "good" ? ShieldCheck : sec.encrypted ? Lock : ShieldQuestion;
        return <div className={"sec-banner " + cls} role="status"><Icon size={15} /><span>{parts}</span></div>;
      })()}
      <NoteCard key={m.id} m={m} />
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
              { label: "Always show pictures in all email...", onClick: () => app.openDialog("confirm", { title: "Show pictures in all email?", text: "Senders will be able to see when and where you open their emails. You can change this in Settings > Privacy & Security.", okLabel: "Show them", onOk: () => app.setSetting("privacy.remoteContent", true) }) },
            ])}><ChevronDown size={12} /></button>
          </span>
        </div>
      )}
      {m.attachments.some(isInvite) && <InviteCard key={m.id} m={m} onRead={() => setInviteShown(m.id)} />}
      {role === "drafts" && <div className="notice"><Pencil size={16} /> This is a draft. <button className="btn small" onClick={() => actions.openDraft(m.id)}>Edit</button></div>}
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
      <div className="msg-body-wrap">
        <iframe ref={frame} className="msg-frame" title="Message body" sandbox="allow-same-origin" srcDoc={doc} onLoad={onFrameLoad} />
        {m.attachments.some((a) => images[a.id] && !inText.has(a.id)) && (
          <div className="inline-images">
            {m.attachments.filter((a) => images[a.id] && !inText.has(a.id)).map((a) => (
              <figure key={a.id}><img src={images[a.id]} alt={a.filename} /><figcaption>{a.filename}</figcaption></figure>
            ))}
          </div>
        )}
      </div>
      {files.length > 0 && (
        <div className="attach-bar">
          <div className="attach-head">
            <Paperclip size={14} /> {files.length} attachment{files.length > 1 ? "s" : ""} · {fmtSize(totalSize)}
            <button className="btn small" onClick={async () => { for (const a of files) await api.saveAttachment(a.id, false); app.toast(`Saved ${files.length} file(s) to your Downloads folder`, "ok"); }}><Download size={13} /> Save All</button>
          </div>
          <div className="attach-list">
            {files.map((a, i) => (
              <div key={a.id} className="attach-item" title={`Open ${a.filename}`} role="button" tabIndex={0}
                onClick={(e) => { if (!(e.target as HTMLElement).closest("button")) openFiles(files, i, e.currentTarget); }}
                onKeyDown={(e) => { if ((e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) { e.preventDefault(); e.stopPropagation(); openFiles(files, i, e.currentTarget); } }}
                onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, [
                  { label: "Open", onClick: () => openFiles(files, i) },
                  { label: "Open in another app", onClick: () => api.saveAttachment(a.id, true).catch((err) => app.toast(errText(err), "error")) },
                  { label: "Save to Downloads", onClick: () => api.saveAttachment(a.id, false).then((p) => app.toast(`Saved to ${p}`, "ok")) },
                ]); }}>
                <FileGlyph file={a} />
                <span className="attach-name">{a.filename}</span>
                <span className="attach-size">{fmtSize(a.size)}</span>
                <button className="icon-btn tiny" title="Save" onClick={() => api.saveAttachment(a.id, false).then((p) => app.toast(`Saved to ${p}`, "ok"))}><Download size={13} /></button>
                <button className="icon-btn tiny" title="Open in another app" onClick={() => api.saveAttachment(a.id, true).catch((e) => app.toast(errText(e), "error"))}><ExternalLink size={13} /></button>
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

export function MultiSummary({ headers, onArchive, onDelete }: { headers: { subject: string; fromName: string; fromAddr: string; date: number; read: boolean }[]; onArchive: () => void; onDelete: () => void }) {
  const unread = headers.filter((h) => !h.read).length;
  return (
    <div className="msg-pane summary">
      <div className="summary-card">
        <h2>{headers.length} messages selected</h2>
        <p className="muted">{unread} unread</p>
        <div className="summary-actions">
          <button className="btn" onClick={onArchive}><Archive size={15} /> Archive</button>
          <button className="btn" onClick={onDelete}><Trash2 size={15} /> Delete</button>
        </div>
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
