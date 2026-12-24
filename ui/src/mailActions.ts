import { api, Account, Compose, errText, FullMessage, Identity, MsgHeader, Rec } from "./api";
import { tell, useApp } from "./store";
import { buildDoc } from "./mailDoc";
import { withoutTrackers } from "./trackers";
import { htmlToText, isAndroid, escapeHtml, fmtDate, normSubject, splitAddrs, addrOf, textToHtml, fillTemplate } from "./util";

type App = ReturnType<typeof useApp>;

/** Stops checking an account, or starts again. What it has stays, and it can still send. */
export async function pauseAccount(app: App, a: Account, paused: boolean) {
  try {
    app.setSetting("account.prefs", await api.pauseAccount(a.id, paused));
    app.toast(paused ? `${a.name} is paused. Its mail stays here, and you can still send from it.` : `${a.name} is checked again.`, "ok", { label: paused ? "Resume" : "Pause", run: () => { pauseAccount(app, a, !paused); } });
  } catch (e) { app.toast(errText(e), "error"); }
}

/** What the main mail view has selected; used by the menu bar. */
export const current: { headers: MsgHeader[]; folderIds: number[] } = { headers: [], folderIds: [] };

export function defaultIdentity(app: App, accountId: number): { accountId: number; id: Rec<Identity> | null } {
  let acc = app.accounts.find((a) => a.id === accountId && a.kind !== "local");
  if (!acc) acc = app.accounts.find((a) => a.kind !== "local");
  if (!acc) return { accountId, id: null };
  const ids = app.identitiesFor(acc.id);
  return { accountId: acc.id, id: ids.find((i) => i.data.isDefault) || ids[0] || null };
}

export function signatureHtml(id: Identity | undefined | null) {
  if (!id || !id.signature) return "";
  const body = id.signatureHtml ? id.signature : escapeHtml(id.signature).replace(/\n/g, "<br>");
  return `<div class="pw-signature">-- <br>${body}</div>`;
}

/** The signature of a plain-text email. */
export function signatureText(id: Identity | undefined | null) {
  const text = !id?.signature ? "" : id.signatureHtml ? htmlToText(id.signature) : id.signature;
  return text ? `\n\n-- \n${text}` : "";
}

/** Pictures inside a stored email ("cid:...") as part of its text, so an answer, a forward or an
 *  opened draft shows and sends them again instead of listing them as attachments. */
export async function withPictures(m: FullMessage): Promise<FullMessage> {
  const html = m.bodyHtml.toLowerCase();
  const inside = m.attachments.filter((a) => a.contentId && a.mime.startsWith("image/") && a.size < 5_000_000 && html.includes(`cid:${a.contentId.toLowerCase()}`));
  if (!inside.length) return m;
  const got: Record<string, string> = {};
  const done = new Set<number>();
  for (const a of inside) {
    const d = await api.attachment(a.id).catch(() => null);
    if (d?.dataB64) { got[a.contentId!.toLowerCase()] = `data:${d.mime};base64,${d.dataB64}`; done.add(a.id); }
  }
  const bodyHtml = m.bodyHtml.replace(/cid:([^"'()\s>]+)/gi, (all, id: string) => { let k = id; try { k = decodeURIComponent(id); } catch { /* as it is */ } return got[k.toLowerCase()] || got[id.toLowerCase()] || all; });
  return { ...m, bodyHtml, attachments: m.attachments.filter((a) => !done.has(a.id)) };
}

export function blankCompose(app: App, accountId?: number): Compose & { quoteHtml?: string } {
  const { accountId: acc, id } = defaultIdentity(app, accountId ?? app.accounts[0]?.id ?? 0);
  const html = id?.data.composeHtml ?? app.setting<boolean>("compose.html");
  return {
    accountId: acc, fromName: id?.data.name || "", fromAddr: id?.data.email || "", to: [], cc: [], bcc: [], replyTo: id?.data.replyTo || "",
    subject: "", bodyHtml: `<p><br></p>${signatureHtml(id?.data)}`, bodyText: signatureText(id?.data),
    isHtml: html, attachments: [], inReplyTo: "", references: "", priority: 3, receipt: false,
  };
}

function quoteBlock(m: FullMessage) {
  const who = m.fromName || m.fromAddr;
  const header = `On ${fmtDate(m.date, "full")}, ${escapeHtml(who)} wrote:`;
  const inner = m.bodyHtml ? m.bodyHtml : textToHtml(m.bodyText);
  return `<div class="pw-quote-header">${header}</div><blockquote type="cite">${inner}</blockquote>`;
}

export function buildReply(app: App, m: FullMessage, mode: "reply" | "all" | "sender"): Compose & { quoteHtml?: string } {
  const base = blankCompose(app, m.accountId);
  const me = app.accounts.map((a) => a.email.toLowerCase());
  const own = me.includes(m.fromAddr.toLowerCase());
  const replyTarget = m.replyTo && mode !== "sender" ? splitAddrs(m.replyTo) : [m.fromName ? `${m.fromName} <${m.fromAddr}>` : m.fromAddr];
  let to = own ? splitAddrs(m.to) : replyTarget;
  let cc: string[] = [];
  if (mode === "all") {
    const others = [...splitAddrs(m.to), ...splitAddrs(m.cc)].filter((a) => !me.includes(addrOf(a)) && !to.some((t) => addrOf(t) === addrOf(a)));
    cc = others;
  }
  const subject = "Re: " + normSubject(m.subject);
  const refs = [m.refs, m.messageId].filter(Boolean).join(" ").trim();
  const id = defaultIdentity(app, m.accountId).id;
  const sig = signatureHtml(id?.data);
  const above = app.setting<string>("compose.replyPosition") === "above";
  const sigBelow = app.setting<boolean>("compose.sigBelowQuote");
  const quote = quoteBlock(m);
  const bodyHtml = above
    ? `<p><br></p>${sigBelow ? "" : sig}${quote}${sigBelow ? sig : ""}`
    : `${quote}<p><br></p>${sig}`;
  const qText = (m.bodyText || "").split("\n").map((l) => "> " + l).join("\n");
  return {
    ...base, to, cc, subject, bodyHtml,
    bodyText: above ? `\n\nOn ${fmtDate(m.date, "full")}, ${m.fromName || m.fromAddr} wrote:\n${qText}` : `On ${fmtDate(m.date, "full")}, ${m.fromName || m.fromAddr} wrote:\n${qText}\n\n`,
    inReplyTo: m.messageId, references: refs, replyOfId: m.id,
  };
}

function utf8ToB64(s: string) {
  const bytes = new TextEncoder().encode(s);
  let bin = "";
  bytes.forEach((b) => (bin += String.fromCharCode(b)));
  return btoa(bin);
}

export async function buildForward(app: App, m: FullMessage, how: "inline" | "attachment"): Promise<Compose> {
  const base = blankCompose(app, m.accountId);
  const subject = "Fwd: " + normSubject(m.subject);
  if (how === "attachment") {
    const raw = await api.raw(m.id);
    return {
      ...base, subject, forwardOfId: m.id,
      attachments: [{ filename: (normSubject(m.subject) || "message").replace(/[\\/:*?"<>|]/g, "_") + ".eml", mime: "message/rfc822", dataB64: utf8ToB64(raw), size: raw.length }],
    };
  }
  const rows = [
    ["Subject", m.subject], ["Date", fmtDate(m.date, "full")], ["From", m.fromName ? `${m.fromName} <${m.fromAddr}>` : m.fromAddr], ["To", m.to],
    ...(m.cc ? [["Cc", m.cc]] : []),
  ];
  const table = `<table class="pw-fwd">${rows.map(([k, v]) => `<tr><th>${k}:</th><td>${escapeHtml(v)}</td></tr>`).join("")}</table>`;
  const inner = m.bodyHtml ? m.bodyHtml : textToHtml(m.bodyText);
  return {
    ...base, subject, forwardOfId: m.id,
    bodyHtml: `<p><br></p>${signatureHtml(defaultIdentity(app, m.accountId).id?.data)}<div class="pw-fwd-header">----- Forwarded message -----</div>${table}<br>${inner}`,
    bodyText: `\n\n----- Forwarded message -----\n${rows.map(([k, v]) => `${k}: ${v}`).join("\n")}\n\n${m.bodyText}`,
    attachments: m.attachments.map((a) => ({ existingId: a.id, filename: a.filename, mime: a.mime, size: a.size })),
  };
}

export function composeFromStored(app: App, m: FullMessage, asDraft: boolean): Compose {
  let meta: Partial<Compose> = {};
  try { meta = m.composeMeta ? JSON.parse(m.composeMeta) : {}; } catch { /* ignore */ }
  const base = blankCompose(app, m.accountId);
  return {
    ...base,
    ...meta,
    draftId: asDraft ? m.id : null,
    accountId: m.accountId,
    fromName: meta.fromName || m.fromName || base.fromName,
    fromAddr: meta.fromAddr || m.fromAddr || base.fromAddr,
    to: meta.to || splitAddrs(m.to),
    cc: meta.cc || splitAddrs(m.cc),
    bcc: meta.bcc || splitAddrs(m.bcc),
    subject: m.subject,
    bodyHtml: m.bodyHtml || textToHtml(m.bodyText),
    bodyText: m.bodyText,
    isHtml: meta.isHtml ?? !!m.bodyHtml,
    attachments: m.attachments.map((a) => ({ existingId: a.id, filename: a.filename, mime: a.mime, size: a.size })),
    inReplyTo: asDraft ? m.inReplyTo : "",
    references: asDraft ? m.refs : "",
  };
}

/** A page for the printer: who, when, what, then the email as it is shown. */
export async function printDoc(app: App, m: FullMessage): Promise<string> {
  const from = m.fromAddr.toLowerCase();
  const remote = app.setting<boolean>("privacy.remoteContent") || (app.setting<string[]>("privacy.remoteAllowed") || []).some((a) => from === a || (a.startsWith("@") && from.endsWith(a)));
  const cids: Record<string, string> = {};
  for (const a of m.attachments.filter((x) => x.contentId && x.mime.startsWith("image/") && x.size < 5_000_000)) {
    const d = await api.attachment(a.id).catch(() => null);
    if (d) cids[a.contentId!.toLowerCase()] = `data:${d.mime};base64,${d.dataB64}`;
  }
  const row = (k: string, v: string) => (v ? `<tr><th>${k}:</th><td>${escapeHtml(v)}</td></tr>` : "");
  const head = `<title>${escapeHtml(m.subject)}</title><style>.pw-print th{text-align:right;vertical-align:top;padding-right:8px;color:#555;font-weight:500}.pw-print{margin-bottom:10px;font-size:13px}@media print{body{margin:0!important}}</style></head>`;
  const table = `<table class="pw-print">${row("Subject", m.subject)}${row("From", m.fromName ? `${m.fromName} <${m.fromAddr}>` : m.fromAddr)}${row("Date", fmtDate(m.date, "full"))}${row("To", m.to)}${row("Cc", m.cc)}</table><hr>`;
  return buildDoc(app.setting<boolean>("privacy.trackers") ? { ...m, bodyHtml: withoutTrackers(m.bodyHtml).html } : m, { remote, bodyAs: "html", dark: false, zoom: 100, cids }).replace("</head>", () => head).replace(/<body[^>]*>/, (b) => `${b}<div dir="ltr">${table}</div>`);
}

/** Undo for moved emails: each goes back to the folder it was in. */
async function putBack(prev: { id: number; folderId: number }[]) {
  const by = new Map<number, number[]>();
  for (const p of prev) by.set(p.folderId, [...(by.get(p.folderId) || []), p.id]);
  for (const [folder, ids] of by) await api.move(ids, folder);
}

export function useMailActions() {
  const app = useApp();
  const withErr = async (f: () => Promise<any>) => {
    try { await f(); } catch (e) { app.toast(errText(e), "error"); }
  };

  const open = async (id: number) => api.message(id);
  // trackers aren't passed on to the next person
  const clean = (m: FullMessage) => (app.setting<boolean>("privacy.trackers") ? { ...m, bodyHtml: withoutTrackers(m.bodyHtml).html } : m);
  // the emails left their folder: an email's own window closes, and the main one says so
  const moved = (text: string, prev?: { id: number; folderId: number }[]) => {
    if (app.own) { tell("toast", { text, back: prev }); app.leave(); }
    else app.toast(text, "info", prev ? { label: "Undo", run: () => app.undo() } : undefined);
  };

  return {
    newMessage(accountId?: number, to?: string[]) {
      const c = blankCompose(app, accountId);
      app.openCompose({ ...c, to: to || [] });
    },
    /** A new email from something shared by another app (Android's Share > Tamurt, mailto: links). */
    newMessageWith(extra: { to?: string[]; cc?: string[]; bcc?: string[]; subject?: string; text?: string; attachments?: { filename: string; mime: string; dataB64: string; size: number }[] }) {
      const c = blankCompose(app);
      const esc = (t: string) => t.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/\n/g, "<br>");
      app.openCompose({
        ...c, to: extra.to || [], cc: extra.cc || [], bcc: extra.bcc || [], subject: extra.subject || c.subject,
        bodyHtml: extra.text ? `<p>${esc(extra.text)}</p>${c.bodyHtml || ""}` : c.bodyHtml,
        attachments: [...(c.attachments || []), ...(extra.attachments || [])],
      });
    },
    async reply(id: number, mode: "reply" | "all" | "sender" = "reply", text?: string) {
      await withErr(async () => {
        const c = buildReply(app, clean(await withPictures(await open(id))), mode);
        app.openCompose(text ? { ...c, bodyHtml: textToHtml(text) + c.bodyHtml, bodyText: text + c.bodyText } : c);
      });
    },
    async forward(id: number, how?: "inline" | "attachment", to?: string) {
      await withErr(async () => {
        const as = how || app.setting<"inline" | "attachment">("compose.forwardAs");
        const c = await buildForward(app, as === "inline" ? clean(await withPictures(await open(id))) : await open(id), as);
        app.openCompose(to ? { ...c, to: splitAddrs(to) } : c);
      });
    },
    async newFromTemplate(id: number) {
      await withErr(async () => {
        const c = composeFromStored(app, await withPictures(await open(id)), false);
        const me = { myName: c.fromName, myEmail: c.fromAddr };
        app.openCompose({ ...c, subject: fillTemplate(c.subject, me), bodyHtml: fillTemplate(c.bodyHtml, me, true), bodyText: fillTemplate(c.bodyText, me) });
      });
    },
    async editAsNew(id: number) {
      await withErr(async () => app.openCompose(composeFromStored(app, await withPictures(await open(id)), false)));
    },
    async openDraft(id: number) {
      await withErr(async () => app.openCompose(composeFromStored(app, await withPictures(await open(id)), true)));
    },
    /** An event or a task that starts from an email, and leads back to it. */
    async plan(kind: "event" | "task", id: number) {
      await withErr(async () => {
        const m = await open(id);
        const text = (m.bodyText || htmlToText(m.bodyHtml)).split(/\n(?:On .* wrote:|-{3,} ?(?:Original|Forwarded))/i)[0].trim().slice(0, 1500);
        const from = `From ${m.fromName ? `${m.fromName} <${m.fromAddr}>` : m.fromAddr}, ${fmtDate(m.date, "full")}`;
        const data: Record<string, any> = { title: normSubject(m.subject) || `Email from ${m.fromName || m.fromAddr}`, description: `${from}\n\n${text}`, mail: { mid: m.messageId, subject: m.subject } };
        if (kind === "event") {
          // the next full hour, tomorrow when the day is nearly over
          const d = new Date(); d.setMinutes(0, 0, 0); d.setHours(d.getHours() + 1);
          if (d.getHours() < 7 || d.getHours() > 20) { d.setDate(d.getDate() + (d.getHours() > 20 ? 1 : 0)); d.setHours(9); }
          Object.assign(data, { start: d.getTime(), end: d.getTime() + 3_600_000 });
        }
        app.openDialog(kind, { [kind]: { id: 0, kind, parentId: 0, data } });
      });
    },
    openInTab(h: MsgHeader) {
      app.openTab({ kind: "message", title: h.subject || "(no subject)", params: { id: h.id } });
    },
    person(address: string, name = "") {
      app.openTab({ id: `person-${address.toLowerCase()}`, kind: "person", title: name || address, params: { address } });
    },
    openInWindow(h: MsgHeader) {
      withErr(() => api.openOwnWindow(h.subject || "(no subject)", { kind: "message", id: h.id }));
    },
    /** The email as a PDF file in Downloads (on a phone: Android's print page, "Save as PDF"). */
    async savePdf(h: MsgHeader) {
      await withErr(async () => {
        const m = await open(h.id);
        const name = (normSubject(m.subject) || "email").replace(/[\\/:*?"<>|]/g, "_").slice(0, 90);
        const html = await printDoc(app, m);
        const p = await api.savePdf(name, html);
        if (p) app.toast(`Saved to ${p}`, "ok");
      });
    },
    async del(headers: MsgHeader[], permanent = false) {
      if (!headers.length) return;
      const prev = headers.map((h) => ({ id: h.id, folderId: h.folderId }));
      const inTrash = headers.every((h) => app.folders.find((f) => f.id === h.folderId)?.role === "trash");
      await withErr(async () => {
        await api.del(headers.map((h) => h.id), permanent);
        if (!permanent && !inTrash) {
          app.pushUndo({ label: `Delete ${headers.length} message(s)`, run: () => putBack(prev) });
          moved(`${headers.length} message${headers.length > 1 ? "s" : ""} moved to Trash`, prev);
        } else moved(`${headers.length} message${headers.length > 1 ? "s" : ""} deleted`);
        app.invalidate();
      });
    },
    async archive(headers: MsgHeader[]) {
      if (!headers.length) return;
      const prev = headers.map((h) => ({ id: h.id, folderId: h.folderId }));
      await withErr(async () => {
        await api.archive(headers.map((h) => h.id));
        app.pushUndo({ label: "Archive", run: () => putBack(prev) });
        moved(`${headers.length} message${headers.length > 1 ? "s" : ""} archived`, prev);
        app.invalidate();
      });
    },
    async move(headers: MsgHeader[], folderId: number, copy = false) {
      if (!headers.length) return;
      const prev = headers.map((h) => ({ id: h.id, folderId: h.folderId }));
      await withErr(async () => {
        const ids = await api.move(headers.map((h) => h.id), folderId, copy);
        if (!copy) app.pushUndo({ label: "Move", run: () => putBack(prev) });
        else app.pushUndo({ label: "Copy", run: async () => { await api.del(ids, true); } });
        app.toast(`${copy ? "Copied" : "Moved"} ${headers.length} message${headers.length > 1 ? "s" : ""} to ${app.folderName(folderId)}`, "info", { label: "Undo", run: () => app.undo() });
        app.invalidate();
      });
    },
    async junk(headers: MsgHeader[], junk: boolean) {
      if (!headers.length) return;
      await withErr(async () => {
        await api.markJunk(headers.map((h) => h.id), junk, true);
        moved(junk ? `Marked ${headers.length} as junk` : `Marked ${headers.length} as not junk`);
        app.invalidate();
      });
    },
    async read(headers: MsgHeader[], value?: boolean) {
      if (!headers.length) return;
      const v = value ?? !headers.every((h) => h.read);
      await withErr(async () => { await api.setFlag(headers.map((h) => h.id), "read", v); app.invalidate(); });
    },
    async star(headers: MsgHeader[], value?: boolean) {
      if (!headers.length) return;
      const v = value ?? !headers.every((h) => h.starred);
      await withErr(async () => { await api.setFlag(headers.map((h) => h.id), "starred", v); app.invalidate(); });
    },
    async pin(headers: MsgHeader[], value?: boolean) {
      if (!headers.length) return;
      const v = value ?? !headers.some((h) => h.pinned);
      await withErr(async () => { await api.setPinned(headers.map((h) => h.id), v); app.toast(v ? "Pinned to the top" : "No longer pinned", "ok"); app.invalidate(); });
    },
    async mute(headers: MsgHeader[], value?: boolean) {
      if (!headers.length) return;
      const v = value ?? !headers.some((h) => h.muted);
      await withErr(async () => {
        await api.setMuted(headers.map((h) => h.id), v);
        app.toast(v ? "Muted: new replies come in quietly" : "You'll be told about new replies again", "ok", { label: "Undo", run: async () => { await api.setMuted(headers.map((h) => h.id), !v); app.invalidate(); } });
        app.invalidate();
      });
    },
    async tag(headers: MsgHeader[], key: string | null, mode: "toggle" | "clear" | "add" | "remove" = "toggle") {
      if (!headers.length) return;
      await withErr(async () => { await api.setTags(headers.map((h) => h.id), key, mode); app.invalidate(); });
    },
    async priority(headers: MsgHeader[], p: number) {
      await withErr(async () => { await api.setPriority(headers.map((h) => h.id), p); app.invalidate(); });
    },
    async saveAs(h: MsgHeader) {
      await withErr(async () => {
        const raw = await api.raw(h.id);
        const p = await api.writeTextFile((normSubject(h.subject) || "message").replace(/[\\/:*?"<>|]/g, "_").slice(0, 80) + ".eml", raw);
        app.toast(`Saved to ${p}`, "ok");
      });
    },
    viewSource(h: MsgHeader) {
      app.openTab({ kind: "source", title: `Source of: ${h.subject}`, params: { id: h.id } });
    },
    async print(h: MsgHeader) {
      await withErr(async () => {
        const m = await open(h.id);
        if (isAndroid) { await api.savePdf(normSubject(m.subject) || "Email", await printDoc(app, m)); return; }
        const w = document.createElement("iframe");
        // the email is only printed: its scripts can't run, and nothing loads that the open email doesn't show
        w.setAttribute("sandbox", "allow-same-origin allow-modals");
        w.style.cssText = "position:fixed;right:0;bottom:0;width:0;height:0;border:0";
        w.srcdoc = await printDoc(app, m);
        w.onload = () => { w.contentWindow?.focus(); w.contentWindow?.print(); setTimeout(() => w.remove(), 60_000); };
        document.body.appendChild(w);
      });
    },
    createFilterFrom(h: MsgHeader) {
      app.openDialog("filterEdit", {
        accountId: h.accountId,
        filter: {
          name: `From ${h.fromName || h.fromAddr}`, enabled: true, matchAll: true, onNewMail: true, manual: true, afterSend: false,
          conditions: [{ field: "from", op: "contains", value: h.fromAddr }], actions: [{ kind: "addTag", value: "followup" }],
        },
      });
    },
  };
}
