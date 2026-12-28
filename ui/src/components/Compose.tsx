import { LEVEL, useBack } from "../back";
import { hint, hit, keysOf } from "../shortcuts";
import React, { useEffect, useMemo, useRef, useState } from "react";
import { AppWindow, Lock, LockOpen, PenLine } from "lucide-react";
import {
  MoreHorizontal, Send, ChevronDown, AlarmClock, Paperclip, Save, BookUser, Bold, Italic, Underline, List, ListOrdered, Indent, Outdent,
  AlignLeft, AlignCenter, AlignRight, Link, Image as ImageIcon, Minus, RemoveFormatting, X, Minimize2, Maximize2, Square, Settings2, Quote, Type, Palette, PilcrowLeft, PilcrowRight, TextQuote,
} from "lucide-react";
import { cleanHtml, restoreRemote } from "../cleanHtml";
import { api, Compose as ComposeData, ComposeAttachment, errText, isGraph, isShared, Rec, Snippet } from "../api";
import { timeChoices, useReplyDays, whenText } from "./Productivity";
import { PhoneTopBar } from "./Phone";
import { usePhone } from "../util";
import { listen } from "@tauri-apps/api/event";
import { ComposeWin, tell, useApp } from "../store";
import { addrOf, fileToB64, fmtSize, nameOf, splitAddrs, validEmail, escapeHtml, fillTemplate, htmlToText } from "../util";
import { menuAt } from "./Menu";
import { signatureHtml, signatureText } from "../mailActions";
import { fieldsIn, fillFields } from "../fields";
import { turnSelection, turnWhileWriting } from "../direction";
import { exec, OnTop, PictureBar } from "./RichText";
import { FillDialog, MergeDialog, OfferTimes, SnippetsDialog, useSnippets, writingMenu } from "./Writing";

/** What the person wrote, without the email they answer. */
function htmlOwn(html: string) {
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("blockquote[type=cite],.pw-quote-header,.pw-fwd-header,.pw-fwd").forEach((e) => e.remove());
  return doc.body.innerHTML;
}

export interface Suggest { label: string; value: string; isList?: boolean; members?: string[] }

export function useAddressSuggestions() {
  const [items, setItems] = useState<Suggest[]>([]);
  useEffect(() => {
    Promise.all([api.records("contact"), api.records("list")]).then(([cs, ls]) => {
      const byId = new Map(cs.map((c) => [c.id, c]));
      const out: Suggest[] = [];
      cs.forEach((c) => {
        const d = c.data;
        const name = d.displayName || `${d.firstName || ""} ${d.lastName || ""}`.trim();
        if (d.email) out.push({ label: `${name} <${d.email}>`, value: name && name !== d.email ? `${name} <${d.email}>` : d.email });
        if (d.email2) out.push({ label: `${name} <${d.email2}>`, value: `${name} <${d.email2}>` });
      });
      ls.forEach((l) => {
        const members = (l.data.members || []).map((id: number) => byId.get(id)).filter(Boolean).map((c: Rec) => `${c.data.displayName} <${c.data.email}>`);
        out.push({ label: `${l.data.name} (list, ${members.length})`, value: l.data.name, isList: true, members });
      });
      setItems(out);
    });
  }, []);
  return items;
}

function AddressField({ label, value, onChange, suggestions, autoFocus, onRemoveRow }: { label: string; value: string[]; onChange: (v: string[]) => void; suggestions: Suggest[]; autoFocus?: boolean; onRemoveRow?: () => void }) {
  const app = useApp();
  const [text, setText] = useState("");
  const [hi, setHi] = useState(0);
  const auto = app.setting<boolean>("compose.autocomplete");
  // people of the organization, when an account is Microsoft 365: asked for while the name is typed
  const work = auto && app.accounts.some((a) => isGraph(a) && !isShared(a));
  const [office, setOffice] = useState<{ for: string; list: Suggest[] }>({ for: "", list: [] });
  useEffect(() => {
    const t = text.trim();
    if (!work || t.length < 2) return;
    let on = true;
    const wait = setTimeout(() => api.companyPeople(t).then((l) => { if (on) setOffice({ for: t.toLowerCase(), list: l.map((p) => ({ label: `${p.name || p.email} <${p.email}>${p.what ? `, ${p.what}` : ""}`, value: p.name && p.name !== p.email ? `${p.name.includes(",") ? `"${p.name}"` : p.name} <${p.email}>` : p.email })) }); }).catch(() => {}), 250);
    return () => { on = false; clearTimeout(wait); };
  }, [text, work]);
  const matches = useMemo(() => {
    const t = text.trim().toLowerCase();
    if (!t || !auto) return [];
    const mine = suggestions.filter((s) => s.label.toLowerCase().includes(t) && !value.includes(s.value)).slice(0, 8);
    const more = office.for && t.startsWith(office.for) ? office.list.filter((s) => s.label.toLowerCase().includes(t) && !value.includes(s.value) && !mine.some((m) => addrOf(m.value).toLowerCase() === addrOf(s.value).toLowerCase())) : [];
    return [...mine, ...more].slice(0, 9);
  }, [text, suggestions, value, auto, office]);
  const commit = (raw?: string) => {
    const pick = raw ?? text;
    const parts = splitAddrs(pick);
    if (!parts.length) return;
    const expanded: string[] = [];
    for (const p of parts) {
      const list = suggestions.find((s) => s.isList && s.value.toLowerCase() === p.toLowerCase());
      if (list) expanded.push(...(list.members || []));
      else expanded.push(p);
    }
    onChange([...value, ...expanded.filter((x) => !value.includes(x))]);
    setText("");
    setHi(0);
  };
  return (
    <div className="addr-field">
      <span className="addr-label">{label}</span>
      <div className="pill-box" onClick={(e) => (e.currentTarget.querySelector("input") as HTMLInputElement)?.focus()}>
        {value.map((v, i) => (
          <span key={i} className={"pill" + (validEmail(v) ? "" : " invalid")} title={v}>
            {nameOf(v)}
            <button className="pill-x" onClick={() => onChange(value.filter((_, j) => j !== i))}><X size={11} /></button>
          </span>
        ))}
        <input
          autoFocus={autoFocus}
          value={text}
          onChange={(e) => { setText(e.target.value); setHi(0); }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" && matches.length) { e.preventDefault(); setHi((h) => Math.min(matches.length - 1, h + 1)); }
            else if (e.key === "ArrowUp" && matches.length) { e.preventDefault(); setHi((h) => Math.max(0, h - 1)); }
            else if ((e.key === "Enter" || e.key === "Tab") && matches.length && text.trim()) { e.preventDefault(); commit(matches[hi].value); }
            else if ((e.key === "Enter" || e.key === "," || e.key === ";") && text.trim()) { e.preventDefault(); commit(); }
            else if (e.key === "Backspace" && !text && value.length) onChange(value.slice(0, -1));
          }}
          onBlur={() => setTimeout(() => text.trim() && commit(), 150)}
        />
        {matches.length > 0 && (
          <div className="autocomplete">
            {matches.map((m, i) => (
              <div key={m.label} className={"ac-item" + (i === hi ? " hi" : "")} onMouseDown={(e) => { e.preventDefault(); commit(m.value); }}>
                {m.isList ? <b>{m.label}</b> : m.label}
              </div>
            ))}
          </div>
        )}
      </div>
      {onRemoveRow && <button className="icon-btn tiny" title="Remove field" onClick={onRemoveRow}><X size={12} /></button>}
    </div>
  );
}

function ContactsSidebar({ onAdd }: { onAdd: (field: "to" | "cc" | "bcc", v: string[]) => void }) {
  const [books, setBooks] = useState<Rec[]>([]);
  const [contacts, setContacts] = useState<Rec[]>([]);
  const [book, setBook] = useState(0);
  const [q, setQ] = useState("");
  const [sel, setSel] = useState<Set<number>>(new Set());
  useEffect(() => { api.records("book").then(setBooks); api.records("contact").then(setContacts); }, []);
  const list = contacts.filter((c) => (!book || c.parentId === book) && c.data.email && `${c.data.displayName} ${c.data.email}`.toLowerCase().includes(q.toLowerCase()));
  const vals = () => list.filter((c) => sel.has(c.id)).map((c) => `${c.data.displayName} <${c.data.email}>`);
  return (
    <div className="contacts-sidebar">
      <div className="cs-title">Contacts</div>
      <select value={book} onChange={(e) => setBook(Number(e.target.value))}>
        <option value={0}>All Address Books</option>
        {books.map((b) => <option key={b.id} value={b.id}>{b.data.name}</option>)}
      </select>
      <input placeholder="Search contacts" value={q} onChange={(e) => setQ(e.target.value)} />
      <div className="cs-list">
        {list.map((c) => (
          <div key={c.id} className={"cs-item" + (sel.has(c.id) ? " selected" : "")}
            onClick={(e) => setSel((s) => { const n = new Set(e.ctrlKey ? s : []); if (s.has(c.id) && e.ctrlKey) n.delete(c.id); else n.add(c.id); return n; })}
            onDoubleClick={() => onAdd("to", [`${c.data.displayName} <${c.data.email}>`])}>
            <div className="cs-name">{c.data.displayName}</div>
            <div className="cs-email">{c.data.email}</div>
          </div>
        ))}
      </div>
      <div className="cs-buttons">
        <button className="btn small" onClick={() => onAdd("to", vals())}>Add to To</button>
        <button className="btn small" onClick={() => onAdd("cc", vals())}>Cc</button>
        <button className="btn small" onClick={() => onAdd("bcc", vals())}>Bcc</button>
      </div>
    </div>
  );
}

export function ComposeWindow({ win, index }: { win: ComposeWin; index: number }) {
  const app = useApp();
  const init = win.init as ComposeData;
  const [data, setData] = useState<ComposeData>(() => ({ ...init }));
  const [showCc, setShowCc] = useState((init.cc || []).length > 0);
  const [showBcc, setShowBcc] = useState((init.bcc || []).length > 0);
  const [showReplyTo, setShowReplyTo] = useState(!!init.replyTo);
  const [sidebar, setSidebar] = useState(false);
  const [spell, setSpell] = useState(app.setting<boolean>("compose.spellcheck"));
  const [busy, setBusy] = useState(false);
  const [dirty, setDirty] = useState(!!win.dirty);
  const [maximized, setMaximized] = useState(false);
  const phone = usePhone();
  const [confirmClose, setConfirmClose] = useState(false);
  const [reminder, setReminder] = useState<string | null>(null);
  const [reminderOff, setReminderOff] = useState(false);
  const [dragOver, setDragOver] = useState(false);
  const editor = useRef<HTMLDivElement>(null);
  const plainBox = useRef<HTMLTextAreaElement>(null);
  const snippets = useSnippets();
  const [asking, setAsking] = useState<Snippet | null>(null);
  const [offering, setOffering] = useState(false);
  const [merge, setMerge] = useState<ComposeData | null>(null);
  const [managing, setManaging] = useState(false);
  const suggestions = useAddressSuggestions();
  const dataRef = useRef(data);
  dataRef.current = data;

  useEffect(() => {
    if (editor.current && data.isHtml) {
      editor.current.innerHTML = cleanHtml(init.bodyHtml, { remote: app.setting<boolean>("privacy.remoteContent") }) || "<p><br></p>";
      const f = app.setting<string>("compose.font");
      editor.current.style.fontFamily = f;
      // the usual dark ink belongs to the light theme: without a colour of one's own, the theme decides
      const ink = app.setting<string>("compose.color");
      editor.current.style.color = ink === "#1d2330" ? "" : ink;
    }
  }, [data.isHtml]);

  // an answer starts in the text, above the quoted email (or under it, where the person writes there)
  useEffect(() => {
    if (win.minimized || !data.to.length || !data.subject) return;
    const t = setTimeout(() => {
      const el = editor.current;
      if (!el) { const b = plainBox.current; b?.focus(); if (b && app.setting<string>("compose.replyPosition") !== "below") b.setSelectionRange(0, 0); return; }
      const quoted = ".pw-quote-header,blockquote,.pw-signature,.pw-fwd-header,.pw-fwd";
      const line = [...el.children].find((e) => !e.matches(quoted) && !e.textContent!.trim()) || el.firstElementChild;
      el.focus({ preventScroll: false });
      if (!line) return;
      const r = document.createRange(), s = window.getSelection();
      r.setStart(line, 0); r.collapse(true);
      s?.removeAllRanges(); s?.addRange(r);
    }, phone ? 260 : 30);
    return () => clearTimeout(t);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const update = (patch: Partial<ComposeData>) => { setData((d) => ({ ...d, ...patch })); setDirty(true); };
  // "remind me if nobody replies"; drafts from before 2.0.1 have a number of days
  const replyDays = useReplyDays();
  const remindAt = data.followUpAt || (data.followUpDays ? Date.now() + data.followUpDays * 86_400_000 : 0);
  const setRemind = (t: number) => update({ followUpAt: t || null, followUpDays: 0 });
  const shortDay = (t: number) => new Date(t).toLocaleDateString(undefined, t - Date.now() < 6.5 * 86_400_000 ? { weekday: "short" } : { day: "numeric", month: "short" });

  const allIdentities = app.identities
    .map((r) => ({ r, acc: app.accountOf(r.parentId) }))
    .filter((x) => x.acc && x.acc.kind !== "local");
  const currentIdentity = allIdentities.find((x) => x.r.parentId === data.accountId && x.r.data.email === data.fromAddr) || allIdentities.find((x) => x.r.parentId === data.accountId);

  const changeIdentity = (key: string) => {
    const x = allIdentities.find((i) => String(i.r.id) === key);
    if (!x) return;
    // swap the signature
    if (editor.current && data.isHtml) {
      const sig = editor.current.querySelector(".pw-signature");
      const html = cleanHtml(signatureHtml(x.r.data), { remote: true });
      if (sig) { if (html) sig.outerHTML = html; else sig.remove(); }
      else if (html) editor.current.insertAdjacentHTML("beforeend", html);
    } else if (!data.isHtml) {
      const old = currentIdentity && signatureText(currentIdentity.r.data), now = signatureText(x.r.data);
      if (old && data.bodyText.includes(old)) update({ bodyText: data.bodyText.replace(old, () => now) });
      else if (!old && now) update({ bodyText: data.bodyText + now });
    }
    update({ accountId: x.r.parentId, fromName: x.r.data.name, fromAddr: x.r.data.email, replyTo: x.r.data.replyTo || data.replyTo });
  };

  // OpenPGP: is there a key for the sender, and for each recipient?
  const [pgp, setPgp] = useState<{ ownKey: boolean; haveKeys: boolean[]; smime?: boolean }>({ ownKey: false, haveKeys: [] });
  const pgpRecipients = [...data.to, ...data.cc, ...data.bcc];
  useEffect(() => {
    let alive = true;
    api.pgpStatus(data.fromAddr, pgpRecipients).then((r) => alive && setPgp(r)).catch(() => {});
    return () => { alive = false; };
  }, [data.fromAddr, pgpRecipients.join(",")]);
  const pgpCount = pgpRecipients.length;
  const pgpAllKeys = pgp.haveKeys.length > 0 && pgp.haveKeys.every(Boolean);

  const collect = (): ComposeData => {
    const d = dataRef.current;
    const html = d.isHtml && editor.current ? restoreRemote(editor.current.innerHTML) : d.bodyHtml;
    return { ...d, bodyHtml: html, bodyText: d.isHtml ? "" : d.bodyText };
  };

  const saveDraft = async (quiet = false) => {
    try {
      const id = await api.saveDraft(collect());
      setData((d) => ({ ...d, draftId: id }));
      setDirty(false);
      if (!quiet) app.toast("Draft saved", "ok");
      app.invalidate();
      return true;
    } catch (e) { app.toast(errText(e), "error"); return false; }
  };

  // autosave
  useEffect(() => {
    const mins = app.setting<number>("compose.autosaveMinutes");
    if (!mins) return;
    const t = setInterval(() => { if (dirty) saveDraft(true); }, mins * 60_000);
    return () => clearInterval(t);
  }, [dirty]);

  const keywordsFound = () => {
    if (!app.setting<boolean>("compose.attachReminder") || data.attachments.length) return null;
    const words = app.setting<string>("compose.attachKeywords").split(",").map((w) => w.trim().toLowerCase()).filter(Boolean);
    const body = (data.isHtml ? editor.current?.innerText || "" : data.bodyText).toLowerCase().split(/\n(on .* wrote:|----- forwarded)/)[0];
    // like Thunderbird: only the text you wrote counts, not the subject or the quoted message
    // whole words, in any alphabet
    return words.find((w) => new RegExp(`(?<![\\p{L}\\p{N}])${w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(?![\\p{L}\\p{N}])`, "u").test(body)) || null;
  };

  const checkReminder = () => { if (!reminderOff) setReminder(keywordsFound()); };

  // ---- snippets: from the menu, or a shortcut and Tab
  const place = useRef<Range | null>(null);
  const keepPlace = () => { const s = window.getSelection(); if (s?.rangeCount && editor.current?.contains(s.anchorNode)) place.current = s.getRangeAt(0).cloneRange(); };
  const insertHtml = (html: string) => {
    const clean = cleanHtml(html, { remote: true });
    if (!data.isHtml) {
      const t = plainBox.current, d = dataRef.current, text = htmlToText(clean);
      const a = t?.selectionStart ?? d.bodyText.length, b = t?.selectionEnd ?? a;
      update({ bodyText: d.bodyText.slice(0, a) + text + d.bodyText.slice(b) });
      requestAnimationFrame(() => { t?.focus(); t?.setSelectionRange(a + text.length, a + text.length); });
      return;
    }
    const el = editor.current;
    if (!el) return;
    el.focus();
    const s = window.getSelection()!;
    if (place.current && el.contains(place.current.startContainer)) { s.removeAllRanges(); s.addRange(place.current); }
    else if (!s.rangeCount || !el.contains(s.anchorNode)) { const r = document.createRange(); r.setStart(el.firstElementChild && !el.firstElementChild.matches("blockquote,.pw-signature") ? el.firstElementChild : el, 0); r.collapse(true); s.removeAllRanges(); s.addRange(r); }
    // one line goes into the sentence; more keep their paragraphs
    const box = document.createElement("div");
    box.innerHTML = clean;
    const only = box.children.length === 1 && box.childNodes.length === 1 && /^(DIV|P)$/.test(box.firstElementChild!.tagName) && !box.firstElementChild!.querySelector("div,p,ul,ol,table") ? box.firstElementChild! : null;
    exec("insertHTML", only ? only.innerHTML : clean);
    place.current = null;
    setDirty(true);
  };
  const known = (k: string): string | undefined => {
    const d = dataRef.current, to = d.to[0] || "", name = to && nameOf(to) !== addrOf(to) ? nameOf(to) : undefined;
    const v = fillTemplate(`{{${k}}}`, { name, myName: d.fromName, myEmail: d.fromAddr });
    return v.startsWith("{{") ? undefined : v;
  };
  const putSnippet = (s: Snippet) => {
    if (fieldsIn(s.html).some((f) => known(f.key) === undefined && !["name", "first name"].includes(f.key))) setAsking(s);
    else insertHtml(fillFields(s.html, known, true));
  };
  const expand = (): boolean => {
    const word = (before: string) => { const w = before.match(/(\S+)$/)?.[1].toLowerCase(); return w ? snippets.find((s) => s.data.short && s.data.short.toLowerCase() === w) : undefined; };
    if (!data.isHtml) {
      const t = plainBox.current;
      if (!t || t.selectionStart !== t.selectionEnd) return false;
      const s = word(t.value.slice(0, t.selectionStart));
      if (!s) return false;
      t.setSelectionRange(t.selectionStart - s.data.short.length, t.selectionStart);
      putSnippet(s.data);
      return true;
    }
    const s = window.getSelection();
    if (!s?.isCollapsed || !s.anchorNode || s.anchorNode.nodeType !== 3 || !editor.current?.contains(s.anchorNode)) return false;
    const hitOne = word((s.anchorNode.textContent || "").slice(0, s.anchorOffset));
    if (!hitOne) return false;
    const r = document.createRange();
    r.setStart(s.anchorNode, s.anchorOffset - hitOne.data.short.length); r.setEnd(s.anchorNode, s.anchorOffset);
    s.removeAllRanges(); s.addRange(r);
    place.current = r.cloneRange();
    putSnippet(hitOne.data);
    return true;
  };
  const snippetItems = () => writingMenu(snippets, (s) => putSnippet(s), (f) => insertHtml(`{{${f}}}`), () => setManaging(true), () => setOffering(true));

  /** One email to each person, instead of one email to all of them. */
  const startMerge = () => setMerge(collect());
  const mergeSent = (group: string, count: number, first: number) => {
    const c = merge!;
    const text = first - Date.now() > 60_000 ? `${count} emails start ${whenText(first)}. Until then they wait in the Outbox.` : `Sending ${count} emails, one after the other...`;
    setMerge(null);
    const personal = { group, count, init: { ...c, draftId: null } };
    if (app.own) tell("toast", { text, personal }); else app.personalSent(text, personal);
    app.invalidate(); app.refresh(); app.closeCompose(win.id);
  };

  const send = async (later: boolean, sendAt?: number) => {
    const c = collect();
    c.sendAt = sendAt ?? null;
    if (!c.to.length && !c.cc.length && !c.bcc.length) { app.toast("Please add at least one recipient.", "error"); return; }
    const bad = [...c.to, ...c.cc, ...c.bcc].find((a) => !validEmail(a));
    if (bad) { app.toast(`"${bad}" is not a valid email address.`, "error"); return; }
    const ask = (title: string, text: string, okLabel: string) => new Promise<boolean>((resolve) => {
      let answered = false;
      app.openDialog("confirm", { title, text, okLabel, onOk: () => { answered = true; resolve(true); }, onClose: () => { if (!answered) resolve(false); } });
    });
    if (!c.subject.trim() && !(await ask("No subject", "This message has no subject. Send it anyway?", "Send anyway"))) return;
    const kw = keywordsFound();
    if (kw && !reminderOff && !(await ask("Attachment missing?", `You wrote "${kw}" but nothing is attached. Send it anyway?`, "Send anyway"))) return;
    // template fields that depend on who the email goes to
    const firstTo = c.to[0] || "";
    const who = firstTo ? (nameOf(firstTo) === addrOf(firstTo) ? "" : nameOf(firstTo)) : "";
    const fill = (x: string, html = false) => fillTemplate(x, { name: who, myName: c.fromName, myEmail: c.fromAddr }, html);
    const own = data.isHtml ? htmlOwn(c.bodyHtml) : c.bodyText.split("\n").filter((l) => !l.startsWith(">")).join("\n");
    const names = fieldsIn(c.subject, own).filter((f) => f.key === "name" || f.key === "first name");
    if (names.length && c.to.length + c.cc.length + c.bcc.length > 1 && !(await ask("Send to everyone with one name?", `This email uses {{${names[0].name}}}, and it goes to several people at once. Everyone would see the name of ${who || firstTo}. For a personal email to each, choose "One email to each person" in the Send menu.`, "Send anyway"))) return;
    c.subject = fill(c.subject);
    c.bodyHtml = fill(c.bodyHtml, true);
    c.bodyText = fill(c.bodyText);
    const left = fieldsIn(c.subject, fill(own, data.isHtml));
    if (left.length && !(await ask("A field is still empty", `Nothing was put in for ${left.map((f) => `{{${f.name}}}`).join(", ")}. Send it like this?`, "Send anyway"))) return;
    setBusy(true);
    try {
      const r = await api.send(c, later);
      if (app.own) {
        // this window closes: the main one shows what happened, with Undo while there is time
        tell("toast", r.undo ? { text: "Sending...", sentId: r.sentId, ms: Math.max(1500, r.sendAt - Date.now()) } : { text: r.sendAt ? `Scheduled: it will be sent ${whenText(r.sendAt)}. Until then it waits in the Outbox.` : r.note || "Message sent" });
      } else if (r.undo) {
        // undo send: it waits a few seconds in the Outbox before it goes
        const ms = Math.max(1500, r.sendAt - Date.now());
        app.toast("Sending...", "info", { label: "Undo", run: async () => {
          try { const back = await api.cancelSend(r.sentId); app.openCompose(back); app.invalidate(); app.toast("Not sent. The email is back in the editor."); }
          catch (e) { app.toast(errText(e), "error"); }
        } }, ms);
      } else if (r.sendAt) {
        app.toast(`Scheduled: it will be sent ${whenText(r.sendAt)}. Until then it waits in the Outbox.`, "ok");
      } else app.toast(r.queued ? r.note : r.deliveredLocally ? `Message sent (delivered to ${r.deliveredLocally} sample inbox${r.deliveredLocally > 1 ? "es" : ""}).` : r.note, "ok");
      app.invalidate();
      app.refresh();
      app.closeCompose(win.id);
    } catch (e) {
      const msg = errText(e);
      app.toast(msg, "error", { label: "Send Later", run: () => send(true) });
    } finally { setBusy(false); }
  };

  const addFiles = async (files: File[]) => {
    const atts: ComposeAttachment[] = [];
    for (const f of files) {
      if (f.size > 25 * 1024 * 1024) { app.toast(`${f.name} is larger than 25 MB`, "error"); continue; }
      atts.push({ filename: f.name, mime: f.type || "application/octet-stream", dataB64: await fileToB64(f), size: f.size });
    }
    update({ attachments: [...dataRef.current.attachments, ...atts] });
    setReminder(null);
  };
  const attach = () => {
    const i = document.createElement("input");
    i.type = "file"; i.multiple = true;
    i.onchange = () => addFiles(Array.from(i.files || []));
    i.click();
  };

  const insertImage = () => {
    const i = document.createElement("input");
    i.type = "file"; i.accept = "image/*";
    i.onchange = async () => {
      const f = i.files?.[0];
      if (!f) return;
      editor.current?.focus();
      exec("insertImage", `data:${f.type};base64,${await fileToB64(f)}`);
      setDirty(true);
    };
    i.click();
  };

  const tryClose = () => { if (dirty) setConfirmClose(true); else app.closeCompose(win.id); };
  // in a window of its own, the window's close button asks here first
  const closing = useRef(tryClose); closing.current = tryClose;
  useBack(!win.minimized, tryClose, LEVEL.compose);
  useBack(confirmClose, () => setConfirmClose(false), LEVEL.dialog);
  const addLink = () => {
    keepPlace();
    const at = place.current;
    app.openDialog("prompt", { title: "Add a link", label: "Web address", initial: "https://", okLabel: "Add", onOk: (u: string) => setTimeout(() => {
      const el = editor.current, url = /^[a-z][\w+.-]*:/i.test(u) ? u : `https://${u}`;
      if (!el || url === "https://") return;
      el.focus();
      const s = window.getSelection();
      if (at && s) { s.removeAllRanges(); s.addRange(at); }
      // without marked words the address itself is written
      if (s?.isCollapsed) exec("insertHTML", `<a href="${escapeHtml(url)}">${escapeHtml(url)}</a>&nbsp;`); else exec("createLink", url);
      setDirty(true);
    }, 60) });
  };
  useEffect(() => {
    if (!app.own) return;
    const off = listen("own-close", () => closing.current());
    return () => { off.then((f) => f()); };
  }, []);
  useEffect(() => { if (app.own) api.titleOwn(`Write: ${data.subject || "(no subject)"}`).catch(() => {}); }, [data.subject]);
  const popOut = async () => {
    try { await api.openOwnWindow(`Write: ${data.subject || "(no subject)"}`, { kind: "compose", init: collect(), dirty }); app.closeCompose(win.id); }
    catch (e) { app.toast(errText(e), "error"); }
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === "Tab" && !e.shiftKey && !e.ctrlKey && !e.altKey && (e.target === editor.current || e.target === plainBox.current) && expand()) { e.preventDefault(); e.stopPropagation(); return; }
    const does: Record<string, () => void> = {
      send: () => send(false), sendLater: () => send(true), saveDraft: () => saveDraft(), attach: () => attach(), closeDraft: () => tryClose(), sidebar: () => setSidebar((s) => !s),
      ...(data.isHtml ? { link: addLink } : {}),
    };
    const run = does[hit(e.nativeEvent, "Writing")];
    if (run) { e.preventDefault(); run(); }
    e.stopPropagation();
  };

  const toPlain = () => {
    if (!data.isHtml) {
      const html = data.bodyText.split("\n").map((l) => escapeHtml(l) || "<br>").map((l) => `<div>${l}</div>`).join("");
      setData((d) => ({ ...d, isHtml: true, bodyHtml: html }));
      (win.init as ComposeData).bodyHtml = html;
    } else {
      const text = editor.current?.innerText || "";
      setData((d) => ({ ...d, isHtml: false, bodyText: text }));
    }
    setDirty(true);
  };

  if (win.minimized) {
    return (
      <div className="compose-chip" style={{ right: 16 + index * 236 }} onClick={() => app.setComposeMin(win.id, false)}>
        <Send size={13} /> <span className="ellipsis">{data.subject || "New Message"}</span>
        <button className="icon-btn tiny" onClick={(e) => { e.stopPropagation(); tryClose(); }}><X size={12} /></button>
      </div>
    );
  }

  const tbtn = (icon: React.ReactNode, title: string, run: () => void) => (
    <button className="fmt-btn" title={title} onMouseDown={(e) => { e.preventDefault(); run(); setDirty(true); }}>{icon}</button>
  );

  return (
    <div className={"compose-win" + (maximized || app.own ? " maximized" : "") + (app.own ? " own" : "")} onKeyDown={onKey}
      onDragOver={(e) => { if (e.dataTransfer.types.includes("Files")) { e.preventDefault(); setDragOver(true); } }}
      onDragLeave={() => setDragOver(false)}
      onDrop={(e) => { if (e.dataTransfer.files.length) { e.preventDefault(); setDragOver(false); addFiles(Array.from(e.dataTransfer.files)); } }}>
      {phone && (
        <PhoneTopBar
          title={data.subject || "Compose"}
          lead={<button className="m3-icon" title="Close" onClick={tryClose}><X size={22} /></button>}
          actions={<>
            <button className="m3-icon" title="Attach files" onClick={attach}><Paperclip size={21} /></button>
            <button className="m3-icon m3-send" title="Send" disabled={busy} onClick={() => send(false)}><Send size={21} /></button>
            <button className="m3-icon" title="More" onPointerDown={keepPlace} onClick={(e) => menuAt(e.currentTarget, [
              { label: "Send later (to Outbox)", onClick: () => send(true) },
              ...timeChoices().map((t) => ({ label: `Schedule: ${t.label}`, onClick: () => send(false, t.at) })),
              { label: "Schedule: pick a date and time...", onClick: () => app.openDialog("pickTime", { title: "Send at", okLabel: "Schedule", onPick: (t: number) => send(false, t) }) },
              { separator: true },
              { label: "Snippets and fields", submenu: snippetItems },
              { label: "One email to each person...", onClick: startMerge },
              { label: "Save draft", onClick: () => saveDraft() },
              { label: remindAt ? `Reminder: ${whenText(remindAt)}` : "Remind me if nobody replies", submenu: () => replyDays(remindAt, setRemind) },
              ...(pgp.ownKey ? [{ label: data.pgpEncrypt ? "Don't encrypt" : "Encrypt", onClick: () => update({ pgpEncrypt: !data.pgpEncrypt }) }] : []),
            ])}><MoreHorizontal size={21} /></button>
          </>}
        />
      )}
      {!phone && !app.own && <div className="compose-titlebar" onDoubleClick={() => setMaximized((m) => !m)}>
        <span className="ellipsis">Write: {data.subject || "(no subject)"} - Tamurt</span>
        <div className="win-btns">
          <button className="icon-btn tiny" title="Open in a window of its own" onClick={popOut}><AppWindow size={13} /></button>
          <button className="icon-btn tiny" title="Minimize" onClick={() => app.setComposeMin(win.id, true)}><Minimize2 size={13} /></button>
          <button className="icon-btn tiny" title={maximized ? "Restore" : "Maximize"} onClick={() => setMaximized((m) => !m)}>{maximized ? <Square size={12} /> : <Maximize2 size={13} />}</button>
          <button className="icon-btn tiny" title="Close" onClick={tryClose}><X size={14} /></button>
        </div>
      </div>}
      <div className="compose-toolbar">
        <div className="split-btn">
          <button className="btn primary" disabled={busy} onClick={() => send(false)} title={"Send" + hint("send")}><Send size={15} /> {busy ? "Sending..." : "Send"}</button>
          <button className="btn primary split-arrow" disabled={busy} onClick={(e) => menuAt(e.currentTarget, [
            { label: "Send Now", shortcut: keysOf("send")[0], onClick: () => send(false) },
            { label: "Send Later (to Outbox)", shortcut: keysOf("sendLater")[0], onClick: () => send(true) },
            { separator: true },
            ...timeChoices().map((t) => ({ label: `Schedule: ${t.label}`, shortcut: new Date(t.at).toLocaleString(undefined, { weekday: "short", hour: "numeric", minute: "2-digit" }), onClick: () => send(false, t.at) })),
            { label: "Schedule: pick a date and time...", onClick: () => app.openDialog("pickTime", { title: "Send at", okLabel: "Schedule", onPick: (t: number) => send(false, t) }) },
            { separator: true },
            { label: "One email to each person...", onClick: startMerge },
          ])}><ChevronDown size={13} /></button>
        </div>
        <button className={"tb-btn" + (remindAt ? " on" : "")} title={remindAt ? `You'll be reminded ${whenText(remindAt)} if nobody replies` : "Remind me if nobody replies"}
          onClick={(e) => menuAt(e.currentTarget, [{ header: true, label: "Remind me if nobody replies by" }, ...replyDays(remindAt, setRemind)])}><AlarmClock size={16} /> {remindAt ? `Remind: ${shortDay(remindAt)}` : "Remind"}</button>
        {pgp.ownKey && (
          <>
            <button className={"tb-btn" + (data.pgpEncrypt ? " on" : "")} onClick={() => update({ pgpEncrypt: !data.pgpEncrypt })}
              title={data.pgpEncrypt ? "Encrypted: only the recipients can read it" : pgpAllKeys ? "Encrypt this email (every recipient has a key)" : "Encrypt this email (some recipients have no key yet)"}>
              {data.pgpEncrypt ? <Lock size={16} /> : <LockOpen size={16} />} Encrypt{!data.pgpEncrypt && pgpAllKeys && pgpCount > 0 ? <span className="pgp-ready" title="Every recipient has a key" /> : null}
            </button>
            <button className={"tb-btn" + (data.pgpSign ? " on" : "")} onClick={() => update({ pgpSign: !data.pgpSign })} title="Sign: recipients can check it really comes from you">
              <PenLine size={16} /> Sign
            </button>
          </>
        )}
        <button className="tb-btn" onClick={attach} title={"Attach files" + hint("attach")}><Paperclip size={16} /> Attach</button>
        <div className="split-btn">
          <button className="tb-btn" onClick={() => saveDraft()} title={"Save as draft" + hint("saveDraft")}><Save size={16} /> Save</button>
          <button className="tb-btn split-arrow" onClick={(e) => menuAt(e.currentTarget, [
            { label: "Save as Draft", shortcut: keysOf("saveDraft")[0], onClick: () => saveDraft() },
            { label: "Save as Template", onClick: async () => { await api.saveTemplate(collect()); app.toast("Template saved", "ok"); app.invalidate(); } },
          ])}><ChevronDown size={13} /></button>
        </div>
        <button className="tb-btn" onMouseDown={(e) => { e.preventDefault(); keepPlace(); }} onClick={(e) => menuAt(e.currentTarget, snippetItems())} title="Insert text you write often"><TextQuote size={16} /> Snippets</button>
        <button className={"tb-btn" + (sidebar ? " on" : "")} onClick={() => setSidebar(!sidebar)} title="Contacts sidebar (F9)"><BookUser size={16} /> Contacts</button>
        <div className="tb-spacer" />
        <button className="tb-btn" onClick={(e) => menuAt(e.currentTarget, [
          { header: true, label: "Format" },
          { label: "Rich text (HTML)", checked: data.isHtml, radio: true, onClick: () => !data.isHtml && toPlain() },
          { label: "Plain text only", checked: !data.isHtml, radio: true, onClick: () => data.isHtml && toPlain() },
          { separator: true },
          { header: true, label: "Priority" },
          ...[[1, "Highest"], [2, "High"], [3, "Normal"], [4, "Low"], [5, "Lowest"]].map(([p, l]) => ({ label: String(l), checked: data.priority === p, radio: true, onClick: () => update({ priority: Number(p) }) })),
          { separator: true },
          { label: "Check spelling as I type", checked: spell, onClick: () => setSpell(!spell) },
          { label: "Return Receipt", checked: data.receipt, onClick: () => update({ receipt: !data.receipt }) },
        ])}><Settings2 size={16} /> Options <ChevronDown size={12} /></button>
      </div>
      <div className="compose-main">
        {sidebar && <ContactsSidebar onAdd={(f, v) => { update({ [f]: [...data[f], ...v.filter((x) => !data[f].includes(x))] } as any); if (f === "cc") setShowCc(true); if (f === "bcc") setShowBcc(true); }} />}
        <div className="compose-form">
          <div className="addr-field">
            <span className="addr-label">From</span>
            <select className="from-select" value={currentIdentity ? String(currentIdentity.r.id) : ""} onChange={(e) => changeIdentity(e.target.value)}>
              {allIdentities.map(({ r, acc }) => (
                <option key={r.id} value={r.id}>{r.data.name} &lt;{r.data.email}&gt; - {acc!.name}</option>
              ))}
            </select>
            <div className="addr-extra">
              {!showCc && <button className="link-btn" onClick={() => setShowCc(true)}>Cc</button>}
              {!showBcc && <button className="link-btn" onClick={() => setShowBcc(true)}>Bcc</button>}
              {!showReplyTo && <button className="link-btn" onClick={() => setShowReplyTo(true)}>Reply-To</button>}
            </div>
          </div>
          <AddressField label="To" value={data.to} onChange={(v) => update({ to: v })} suggestions={suggestions} autoFocus={!data.to.length} />
          {showCc && <AddressField label="Cc" value={data.cc} onChange={(v) => update({ cc: v })} suggestions={suggestions} onRemoveRow={() => { update({ cc: [] }); setShowCc(false); }} />}
          {showBcc && <AddressField label="Bcc" value={data.bcc} onChange={(v) => update({ bcc: v })} suggestions={suggestions} onRemoveRow={() => { update({ bcc: [] }); setShowBcc(false); }} />}
          {showReplyTo && (
            <div className="addr-field">
              <span className="addr-label">Reply-To</span>
              <input className="subject-input" value={data.replyTo} onChange={(e) => update({ replyTo: e.target.value })} />
              <button className="icon-btn tiny" onClick={() => { update({ replyTo: "" }); setShowReplyTo(false); }}><X size={12} /></button>
            </div>
          )}
          <div className="addr-field">
            <span className="addr-label">Subject</span>
            <input className="subject-input" dir="auto" value={data.subject} onChange={(e) => update({ subject: e.target.value })} autoFocus={data.to.length > 0 && !data.subject} onBlur={checkReminder} />
            {data.priority < 3 && <span className="prio-chip">High priority</span>}
          </div>
          {data.isHtml && (
            <div className="format-bar">
              <select title="Paragraph format" onChange={(e) => { exec("formatBlock", e.target.value); e.target.selectedIndex = 0; editor.current?.focus(); }}>
                <option value="">Paragraph style</option>
                <option value="p">Paragraph</option>
                <option value="h1">Heading 1</option>
                <option value="h2">Heading 2</option>
                <option value="h3">Heading 3</option>
                <option value="pre">Preformatted</option>
              </select>
              <select title="Font" onChange={(e) => { exec("fontName", e.target.value); e.target.selectedIndex = 0; editor.current?.focus(); }}>
                <option value="">Font</option>
                {["Segoe UI", "Arial", "Georgia", "Times New Roman", "Verdana", "Consolas", "Trebuchet MS"].map((f) => <option key={f} value={f} style={{ fontFamily: f }}>{f}</option>)}
              </select>
              <select title="Size" onChange={(e) => { exec("fontSize", e.target.value); e.target.selectedIndex = 0; editor.current?.focus(); }}>
                <option value="">Size</option>
                <option value="1">Tiny</option><option value="2">Small</option><option value="3">Medium</option><option value="4">Large</option><option value="5">Extra large</option><option value="6">Huge</option>
              </select>
              <label className="fmt-btn color-pick" title="Text color"><Palette size={15} /><input type="color" onChange={(e) => exec("foreColor", e.target.value)} /></label>
              <span className="fmt-sep" />
              {tbtn(<Bold size={15} />, "Bold (Ctrl+B)", () => exec("bold"))}
              {tbtn(<Italic size={15} />, "Italic (Ctrl+I)", () => exec("italic"))}
              {tbtn(<Underline size={15} />, "Underline (Ctrl+U)", () => exec("underline"))}
              {tbtn(<Type size={15} />, "Strikethrough", () => exec("strikeThrough"))}
              <span className="fmt-sep" />
              {tbtn(<List size={15} />, "Bulleted list", () => exec("insertUnorderedList"))}
              {tbtn(<ListOrdered size={15} />, "Numbered list", () => exec("insertOrderedList"))}
              {tbtn(<Outdent size={15} />, "Decrease indent", () => exec("outdent"))}
              {tbtn(<Indent size={15} />, "Increase indent", () => exec("indent"))}
              {tbtn(<Quote size={15} />, "Quote", () => exec("formatBlock", "blockquote"))}
              <span className="fmt-sep" />
              {tbtn(<AlignLeft size={15} />, "Align left", () => exec("justifyLeft"))}
              {tbtn(<AlignCenter size={15} />, "Center", () => exec("justifyCenter"))}
              {tbtn(<AlignRight size={15} />, "Align right", () => exec("justifyRight"))}
              {tbtn(<PilcrowRight size={15} />, "Left to right", () => editor.current && turnSelection(editor.current, "ltr"))}
              {tbtn(<PilcrowLeft size={15} />, "Right to left", () => editor.current && turnSelection(editor.current, "rtl"))}
              <span className="fmt-sep" />
              {tbtn(<Link size={15} />, "Insert link" + hint("link"), addLink)}
              {tbtn(<ImageIcon size={15} />, "Insert image", insertImage)}
              {tbtn(<Minus size={15} />, "Horizontal line", () => exec("insertHorizontalRule"))}
              {tbtn(<RemoveFormatting size={15} />, "Remove formatting", () => exec("removeFormat"))}
            </div>
          )}
          {data.isHtml ? (
            <div ref={editor} className={"compose-editor" + (dragOver ? " drag" : "")} contentEditable suppressContentEditableWarning spellCheck={spell}
              onFocus={() => exec("defaultParagraphSeparator", "p")} onInput={() => { if (editor.current) turnWhileWriting(editor.current); setDirty(true); }} onBlur={() => { keepPlace(); checkReminder(); }} />
          ) : (
            <textarea ref={plainBox} dir="auto" className={"compose-editor plain" + (dragOver ? " drag" : "")} spellCheck={spell} value={data.bodyText} onChange={(e) => update({ bodyText: e.target.value })} onBlur={checkReminder} />
          )}
          {reminder && (
            <div className="notice reminder">
              <Paperclip size={15} /> Found an attachment keyword: <b>{reminder}</b>
              <button className="btn small" onClick={attach}>Attach...</button>
              <button className="btn small" onClick={() => { setReminder(null); setReminderOff(true); }}>Don't remind me</button>
            </div>
          )}
          {data.attachments.length > 0 && (
            <div className="compose-attach">
              <div className="attach-head"><Paperclip size={14} /> {data.attachments.length} attachment{data.attachments.length > 1 ? "s" : ""} · {fmtSize(data.attachments.reduce((s, a) => s + (a.size || 0), 0))}</div>
              <div className="attach-list">
                {data.attachments.map((a, i) => (
                  <div key={i} className="attach-item">
                    <Paperclip size={14} />
                    <span className="attach-name">{a.filename}</span>
                    <span className="attach-size">{a.size ? fmtSize(a.size) : ""}</span>
                    <button className="icon-btn tiny" title="Remove" onClick={() => update({ attachments: data.attachments.filter((_, j) => j !== i) })}><X size={12} /></button>
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>
      </div>
      <PictureBar editor={editor} onChange={() => setDirty(true)} />
      {managing && <OnTop><SnippetsDialog onClose={() => setManaging(false)} /></OnTop>}
      {offering && <OnTop><OfferTimes onInsert={insertHtml} onClose={() => setOffering(false)} /></OnTop>}
      {asking && <OnTop><FillDialog snippet={asking} known={known} onInsert={insertHtml} onClose={() => setAsking(null)} /></OnTop>}
      {merge && <OnTop><MergeDialog compose={merge} onClose={() => setMerge(null)} onSent={mergeSent} /></OnTop>}
      {confirmClose && (
        <div className="compose-confirm">
          <div className="dialog small sheet">
            <div className="dialog-title"><span>Keep this email?</span></div>
            <div className="dialog-body"><p>It can wait in your Drafts folder until you finish it.</p></div>
            <div className="dialog-footer">
              <button className="btn" onClick={() => setConfirmClose(false)}>Cancel</button>
              <button className="btn danger" onClick={() => app.closeCompose(win.id)}>Don't Save</button>
              <button className="btn primary" autoFocus onClick={async () => { if (await saveDraft()) app.closeCompose(win.id); }}>Save</button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

export function ComposeHost() {
  const app = useApp();
  let chip = 0;
  return (
    <>
      {app.composes.map((w) => <ComposeWindow key={w.id} win={w} index={w.minimized ? chip++ : 0} />)}
    </>
  );
}

export { addrOf };
