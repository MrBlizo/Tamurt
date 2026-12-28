// A stand-in for Tamurt's Rust backend so the real interface can be driven in a browser.
// window.__mock.emit(event, payload) plays an engine event; window.__mock.calls logs every command.
(() => {
  const N = Number(new URLSearchParams(location.search).get("n") || 20000);
  const now = Date.now();
  const cats = ["primary", "primary", "primary", "promotions", "updates", "social"];
  const people = ["Amina Haddad", "Bern Backpackers", "Studentlodge Bolligen", "GitHub", "Shadeform", "University of Bern", "TikTok", "Miles & More"];
  const msgs = Array.from({ length: N }, (_, i) => {
    const who = people[i % people.length];
    return {
      id: i + 1, folderId: 2, accountId: 1, messageId: `<m${i}@x>`, inReplyTo: "", threadId: i + 1,
      fromName: who, fromAddr: who.toLowerCase().replace(/[^a-z]/g, "") + "@example.org", to: "me@example.org", cc: "",
      subject: `Message number ${i + 1}`, date: now - i * 37 * 60 * 1000, received: now, snippet: `Preview text of message ${i + 1}`,
      read: i % 4 !== 0, starred: i % 17 === 0, replied: false, forwarded: false, junk: false, junkScore: 0,
      hasAttachments: i % 9 === 0, size: 4000, priority: 3, tags: [], category: cats[i % cats.length], downloaded: i < 300,
      snoozeUntil: 0, resurfaced: 0, unsub: who === "TikTok" ? JSON.stringify({ http: "https://tiktok.example/u", mailto: "", oneClick: true }) : "",
    };
  });
  const folders = [
    { id: 1, accountId: 1, parentId: null, name: "Inbox", role: "inbox", remotePath: "INBOX", favorite: false, sortOrder: 0, unread: 0, total: 0, size: 0 },
    { id: 3, accountId: 1, parentId: null, name: "Sent", role: "sent", remotePath: "Sent", favorite: false, sortOrder: 1, unread: 0, total: 0, size: 0 },
    { id: 4, accountId: 1, parentId: null, name: "All Mail", role: "archive", remotePath: "[Gmail]/All Mail", favorite: false, sortOrder: 2, unread: 0, total: 0, size: 0 },
  ];
  folders[0].id = 2;
  folders[0].total = N; folders[0].unread = msgs.filter((m) => !m.read).length;
  const account = {
    id: 1, name: "test@gmail.com", email: "test@gmail.com", fullName: "Test", kind: "imap", inHost: "imap.gmail.com", inPort: 993, inSecurity: "ssl",
    outHost: "smtp.gmail.com", outPort: 465, outSecurity: "ssl", username: "test@gmail.com", outUsername: "", hasPassword: false, auth: "oauth2",
    oauthProvider: "google", oauthSignedIn: true, checkOnStart: true, checkEvery: 10, leaveOnServer: true, junkEnabled: true, junkMove: true, junkMarkRead: false, sortOrder: 0,
  };
  // a second account (Outlook) with its own Inbox, for All Inboxes
  const outlook = { ...account, id: 7, name: "me@outlook.com", email: "me@outlook.com", inHost: "outlook.office365.com", oauthProvider: "microsoft", sortOrder: 1 };
  // ?three=1: a third mail account (an id and order that used to land on the Outlook account's colour)
  const third = { ...account, id: 12, name: "other@gmail.com", email: "other@gmail.com", sortOrder: 2 };
  const records = [{ id: 1, kind: "calendar", parentId: 0, data: { name: "My Calendar", color: "#1f5bff", visible: true } }];
  let recSeq = 100;
  const allAccounts = new URLSearchParams(location.search).get("three") ? [account, outlook, third] : [account, outlook];
  if (allAccounts.length === 3) folders.push({ id: 13, accountId: 12, parentId: null, name: "Inbox", role: "inbox", remotePath: "INBOX", favorite: false, sortOrder: 0, unread: 0, total: 0, size: 0 });
  folders.push({ id: 9, accountId: 7, parentId: null, name: "Inbox", role: "inbox", remotePath: "INBOX", favorite: false, sortOrder: 0, unread: 2, total: 3, size: 0 });
  folders.push({ id: 10, accountId: 1, parentId: null, name: "Templates", role: "templates", remotePath: "", favorite: false, sortOrder: 5, unread: 0, total: 1, size: 0 });
  // ?focused=1: Outlook's Focused Inbox is on, and mail 2 is in Other
  const focusedOn = !!new URLSearchParams(location.search).get("focused");
  if (focusedOn) outlook.focused = true;
  for (let i = 0; i < 3; i++) msgs.push({ ...msgs[i], id: N + 1 + i, folderId: 9, accountId: 7, subject: `Outlook mail ${i + 1}`, messageId: `<o${i}@x>`, threadId: N + 1 + i, date: now - i * 1000 - 500, category: focusedOn ? (i === 1 ? "other" : "focused") : msgs[i].category });
  msgs.push({ ...msgs[1], id: N + 11, folderId: 9, accountId: 7, subject: "Encrypted hello", messageId: "<e@x>", threadId: N + 11, date: now + 1000, security: JSON.stringify({ encrypted: true, signature: "good", signer: "amina@example.org", error: "" }) });
  msgs.push({ ...msgs[0], id: N + 10, folderId: 10, subject: "Thanks {{first name}}", messageId: "<t@x>", threadId: N + 10, category: "" });
  // my reply to message 3, kept in Sent: Inbox conversations show it like Gmail
  msgs.push({ ...msgs[2], id: N + 20, folderId: 3, fromName: "Test", fromAddr: "test@gmail.com", to: msgs[2].fromAddr, subject: "Re: Message number 3", messageId: "<r3@me>", inReplyTo: "<m2@x>", threadId: 3, date: now - 60 * 60 * 1000, read: true });
  const themeParam = new URLSearchParams(location.search).get("theme");
  const settings = { ...(themeParam ? { "app.theme": themeParam } : {}), "app.onboarded": !new URLSearchParams(location.search).get("welcome"), "view.outlookList": true, "view.listMode": "cards", "view.layout": "vertical", "app.autoUpdate": false };
  if (new URLSearchParams(location.search).get("lock")) settings["lock.enabled"] = true;
  if (new URLSearchParams(location.search).get("hello")) settings["lock.hello"] = true;
  let lastSent = null;
  const callbacks = new Map();
  const listeners = new Map();
  let cb = 1;
  const calls = [];
  const pages = new Map(), pics = new Map();
  window.__pages = pages;
  const handlers = {
    // notes, as src/notes.rs keeps them
    notes_list: () => [...pages.values()].map((n) => ({ ...n })).sort((a, b) => b.updated - a.updated),
    note_save: ({ note, base }) => {
      if (window.__noteFails) throw "The disk is full.";
      const old = pages.get(note.sid), same = old && old.title === note.title && old.html === note.html;
      if (old && old.rev !== base && !same) { const o = { ...old, sid: "other" + old.sid, title: `${old.title} (other version)`, remind: null, pinned: false }; pages.set(o.sid, o); }
      const n = { created: Date.now(), ...note, rev: Math.max(Date.now(), (old?.rev || 0) + 1), updated: same ? old.updated : note.updated && !old && window.__seeding ? note.updated : Date.now() };
      pages.set(n.sid, n); return { ...n };
    },
    notes_erase: ({ sids }) => { sids.forEach((s) => pages.delete(s)); return null; },
    note_pic_add: ({ dataB64 }) => { const h = (pics.size + 1).toString(16).padStart(32, "a"); pics.set(h, "data:image/png;base64," + dataB64); return h; },
    note_pic: ({ hash }) => pics.get(hash) || null,
    note_mail: ({ messageId }) => { const m = msgs.find((x) => x.messageId === messageId); return m ? [m.folderId, m.id] : [0, 0]; },
    write_text_file: (a) => { window.__textFile = a; return `C:\\Users\\me\\Downloads\\${a.name}`; },
    rate_tamurt: () => { window.__rated = true; return null; },
    bootstrap: () => ({ accounts: allAccounts, folders: handlers.list_folders(), tags: window.__tags || [], identities: window.__identities || [], settings, screenshot: false, version: "0.4.0-test", dataDir: "C:\\test", openOnStart: null, oauthBuiltIn: { google: true, microsoft: true } }),
    // ?trash=1: the first account also has a Trash (some checks count the folders)
    list_folders: () => folders.concat(new URLSearchParams(location.search).get("trash") ? [{ id: 99, accountId: 1, parentId: null, name: "Trash", role: "trash", remotePath: "Trash", favorite: false, sortOrder: 9, unread: 0, total: 0, size: 0 }] : []),
    list_accounts: () => allAccounts,
    list_messages: ({ folderIds }) => msgs.filter((m) => folderIds.includes(m.folderId) && !m.snoozeUntil),
    list_conversations: ({ folderIds }) => {
      const own = msgs.filter((m) => folderIds.includes(m.folderId) && !m.snoozeUntil);
      const threads = new Set(own.map((m) => m.threadId));
      return [...own, ...msgs.filter((m) => m.folderId === 3 && !folderIds.includes(3) && threads.has(m.threadId))];
    },
    search_messages: ({ q }) => {
      const words = q.text.toLowerCase().split(/\s+/).filter(Boolean);
      return msgs.filter((m) => words.every((w) => (w === "has:attachment" ? m.hasAttachments : w === "is:unread" ? !m.read : w === "in:anywhere" ? true : w.startsWith("from:") ? `${m.fromName} ${m.fromAddr}`.toLowerCase().includes(w.slice(5)) : m.subject.toLowerCase().includes(w) || (w === "household" && m.hasAttachments))))
        .slice(0, q.limit || 50).map((m) => ({ ...m, foundIn: words.includes("household") ? ["budget.xlsx"] : [] }));
    },
    search_server: ({ q, accountId }) => (accountId === 1 && /old lease/.test(q.text) ? [{ ...msgs[5], id: 6, subject: "Your room in 2019", date: now - 7 * 365 * 86400000 }] : []),
    search_waiting: () => [0, 0],
    autodetect: ({ email }) => window.__detect(email),
    send_message: ({ m }) => { lastSent = m; window.__lastSent = m; if (m.calendar) return { sentId: 99999, queued: false, deliveredLocally: 0, note: "", sendAt: 0, undo: false }; const scheduled = m.sendAt && m.sendAt > Date.now() + 1000; return { sentId: 99999, queued: true, deliveredLocally: 0, note: "", sendAt: scheduled ? m.sendAt : Date.now() + 10000, undo: !scheduled }; },
    cancel_send: () => ({ ...lastSent, sendAt: null, draftId: null }),
    snooze: ({ ids, until }) => { ids.forEach((id) => { const m = msgs.find((x) => x.id === id); if (m) m.snoozeUntil = until; }); return null; },
    list_snoozed: () => msgs.filter((m) => m.snoozeUntil > 0),
    list_subscriptions: ({ accountId } = {}) => [
      { sender: "tiktok@example.org", name: "TikTok", count: 2500, unread: 600, last: now, latestId: 7, oneClick: true, unsubscribed: 0, acc: 1 },
      { sender: "milesmore@example.org", name: "Miles & More", count: 2500, unread: 620, last: now - 3600000, latestId: 8, oneClick: false, unsubscribed: 0, acc: 7 },
    ].filter((s) => accountId == null || s.acc === accountId),
    unsubscribe: () => ({ kind: "done", url: "", to: "", subject: "", sender: "tiktok@example.org" }),
    messages_from: ({ sender }) => msgs.filter((m) => m.fromAddr === sender).slice(0, 5),
    list_attachments: ({ text }) => [
      { id: 1, filename: "rental-contract.pdf", mime: "application/pdf", size: 240000, messageId: 1, subject: "Your room", from: "Studentlodge Bolligen", date: now, accountId: 1 },
      { id: 2, filename: "photo.jpg", mime: "image/jpeg", size: 1200000, messageId: 10, subject: "Pictures", from: "Amina Haddad", date: now - 86400000, accountId: 7 },
    ].filter((f) => !text || f.filename.includes(text)),
    check_app_pin: ({ pin }) => pin === "1234",
    hello_available: () => !!new URLSearchParams(location.search).get("hello"),
    hello_verify: () => { window.__helloCalls = (window.__helloCalls || 0) + 1; return !!window.__helloOk; },
    set_app_pin: () => null,
    peek_message: ({ id }) => ({ ...msgs.find((x) => x.id === id), size: 22400000, bcc: "", replyTo: "", refs: "", composeMeta: "", bodyText: "", bodyHtml: "", attachments: [] }),
    files_not_here: () => window.__away_files || [],
    download_emails: ({ ids }) => { (window.__got = window.__got || []).push(...ids); return new Promise((r) => setTimeout(r, 60)); },
    get_message: ({ id }) => {
      // window.__slow = { id, ms }: an email that takes a while to come from the server
if (window.__slow?.id === id) { const w = window.__slow; w.until ??= Date.now() + w.ms; if (Date.now() < w.until) return new Promise((r) => setTimeout(() => r(window.__TAURI_INTERNALS__.invoke("get_message", { id })), w.until - Date.now() + 5)); }
      const m = msgs.find((x) => x.id === id); m.downloaded = true;
      if (window.__sender) return { ...m, bcc: "", replyTo: "", refs: "", composeMeta: "", bodyText: "x", bodyHtml: window.__html || "<p>Hello</p>", attachments: [], sender: window.__sender, security: window.__security ? JSON.stringify(window.__security) : "" };
      if (window.__html) return { ...m, bcc: "", replyTo: "", refs: "", composeMeta: "", bodyText: "x", bodyHtml: window.__html, attachments: [] };
      if (window.__pictureMail === id) return { ...m, bcc: "", replyTo: "", refs: "", composeMeta: "", bodyText: "",
        bodyHtml: '<p>News</p><img id="logo" src="cid:logo@shop" alt="Logo"><img id="banner" src="https://cdn.example.org/banner.png" width="300" height="60" alt="Big banner"><img id="pixel" src="https://t.example.org/open.gif" alt="">',
        attachments: [{ id: 501, filename: "logo.png", mime: "image/png", size: 68, contentId: "logo@shop" }, { id: 502, filename: "photo.png", mime: "image/png", size: 68, contentId: "" }] };
      if (window.__invite) return { ...m, bcc: "", replyTo: "", refs: "", composeMeta: "", bodyText: window.__invite.bodyText || "Hi, can you make it?", bodyHtml: "", attachments: [{ id: 950, filename: "invite.ics", mime: "text/calendar", size: 900, contentId: "" }] };
      if (window.__files) return { ...m, bcc: "", replyTo: "", refs: "", composeMeta: "", bodyText: "Files", bodyHtml: "", attachments: window.__files.map(({ b64, ...f }) => f) };
      if (window.__colourMail === id) return { ...m, bcc: "", replyTo: "", refs: "", composeMeta: "", bodyText: "", attachments: [], bodyHtml: '<p id="c" style="color:#222222">Dark text set by the email</p>' };
      if (window.__simpleMail === id) return { ...m, bcc: "", replyTo: "", refs: "", composeMeta: "", bodyText: "", attachments: [], bodyHtml: '<p id="c">Plain HTML without colours</p>' };
      return { ...m, bcc: "", replyTo: "", refs: "", bodyHtml: "", bodyText: m.folderId === 10 ? "Hello {{first name}}, sent on {{date}} by {{my name}}." : `Full text of message ${id}.`, attachments: [], composeMeta: "" };
    },
    read_email_file: () => ({ subject: "Fwd: Table for four", from: "Nadia <nadia@example.com>", to: "sara@example.com", date: 1798000000000, text: "", html: '<p>Booked for <b>8 pm</b>.</p><img src="https://t.example.org/x.png"><script>parent.hacked=1</' + 'script><b onclick="parent.hacked=2" onmouseover="parent.hacked=3">hover</b><svg onload="parent.hacked=4"></svg>' }),
    read_invite: () => window.__invite,
    invite_answer: ({ me, name, status }) => ({ to: window.__invite.organizer.email, subject: `${status}: ${window.__invite.title}`, text: `${name} ${status}`, calendar: `METHOD:REPLY;${me};${status}` }),
    read_sheet: () => [{ name: "Old", rows: [["Month", "Rent"], ["Jan", 780]] }],
    get_attachment: ({ id }) => (window.__files ? ((f) => ({ filename: f.filename, mime: f.mime, dataB64: f.b64 }))(window.__files.find((f) => f.id === id)) : { filename: id === 501 ? "logo.png" : "photo.png", mime: "image/png", dataB64: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==" }),
    set_setting: ({ key, value }) => { settings[key] = value; return null; },
    set_flag: ({ ids, flag, value }) => { ids.forEach((id) => { const m = msgs[id - 1]; if (flag === "read") m.read = value; else m.starred = value; }); return null; },
    set_pinned: ({ ids, on }) => { msgs.forEach((m) => { if (ids.includes(m.id)) m.pinned = on; }); return null; },
    set_muted: ({ ids, on }) => { const t = new Set(msgs.filter((m) => ids.includes(m.id)).map((m) => m.threadId)); msgs.forEach((m) => { if (t.has(m.threadId)) m.muted = on; }); return null; },
    block_sender: ({ address }) => { records.push({ id: ++recSeq, kind: "blocked", parentId: 0, data: { address, since: now } }); const hit = msgs.filter((m) => m.fromAddr === address && m.folderId === 2).slice(0, 3); return hit.map((m) => [m.id, m.folderId]); },
    unblock_sender: ({ address }) => { const i = records.findIndex((r) => r.kind === "blocked" && r.data.address === address); if (i >= 0) records.splice(i, 1); return null; },
    open_own_window: ({ title, what }) => { (window.__own = window.__own || []).push({ title, what }); return null; },
    own_window_content: () => window.__ownWhat || { kind: "message", id: 5 },
    close_own_window: () => { window.__closed = true; return null; },
    save_pdf: ({ name, html }) => { window.__pdf = { name, html }; return `C:\\Users\\me\\Downloads\\${name}.pdf`; },
    person_card: ({ address }) => { const l = msgs.filter((m) => m.fromAddr === address.toLowerCase()); return { address: address.toLowerCase(), name: l[0]?.fromName || "", received: l.length, sent: 3, first: now - 400 * 86400000, last: now, size: 1e6, blocked: false, months: [1, 0, 2, 4, 3, 6, 2, 1, 5, 7, 3, 9], mails: l.slice(0, 200),
      files: [{ id: 1, filename: "rental-contract.pdf", mime: "application/pdf", size: 240000, messageId: 1, subject: "Your room", date: now, mine: false }, { id: 2, filename: "passport.jpg", mime: "image/jpeg", size: 900000, messageId: 2, subject: "Documents", date: now - 86400000, mine: true }] }; },
    space_report: () => ({ onDisk: 734003200, mail: 5368709120, count: 21450, accounts: [[1, 18000, 4e9], [7, 3450, 1.3e9]], large: msgs.slice(0, 14).map((m, i) => ({ ...m, size: 24e6 - i * 1.4e6 })),
      senders: people.map((n, i) => ({ address: n.toLowerCase().replace(/[^a-z]/g, "") + "@example.org", name: n, count: 900 - i * 90, unread: i * 40, size: 8e8 / (i + 1), last: now - i * 86400000, list: n === "TikTok" })),
      bins: [{ folderId: 1, role: "trash", count: 320, size: 9e7 }], copies: [[90, 4000, 3.1e8], [365, 2100, 1.7e8], [1095, 0, 0]] }),
    sender_emails: ({ address, keepNewest }) => msgs.filter((m) => m.fromAddr === address).slice(keepNewest).map((m) => [m.id, m.folderId]),
    free_space: () => [4000, 3.1e8],
    vault_state: () => ({ can: true, encrypted: !!window.__encrypted, size: 734003200, kept: window.__kept || [["tamurt-before-restore-2026-12-20-101500.sqlite", 512000000]] }),
    vault_news: () => { const n = window.__news || null; window.__news = null; return n; },
    vault_set: ({ on }) => { window.__vaultSet = on; return null; },
    vault_cancel: () => { window.__vaultSet = null; return null; },
    vault_forget: ({ name }) => { window.__kept = []; return null; },
    drafts_open: () => false,
    restart_app: () => { window.__restarted = (window.__restarted || 0) + 1; return null; },
    backup_make: ({ password, whole }) => { window.__backup = { n: password.length, whole }; return ["C:\\Users\\me\\Downloads\\Tamurt backup 2026-12-23.tamurt", { made: now, version: "1.5.0", whole, accounts: ["test@gmail.com", "me@outlook.com"], emails: 21450, contacts: 212, events: 96 }, 5.1e8]; },
    backup_pick: () => "C:\\Users\\me\\Downloads\\Tamurt backup 2026-12-23.tamurt",
    backup_read: ({ password }) => { if (password !== "correct horse") throw "The password doesn't open this file, or it is not a Tamurt backup."; return { made: now, version: "1.5.0", whole: true, accounts: ["test@gmail.com"], emails: 21450, contacts: 212, events: 96 }; },
    backup_restore: () => { window.__restored = true; return {}; },
    // pieces as long as real ones, always the same
    move_code: () => { const abc = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"; let x = 7; const r = () => abc[(x = (x * 1103515245 + 12345) % 2147483648) % 64]; return Array.from({ length: 9 }, (_, i) => `TMRT1:beef:${i + 1}:9:${Array.from({ length: i === 8 ? 130 : 420 }, r).join("")}`); },
    move_read: ({ pieces }) => { window.__pieces = pieces; return [["test@gmail.com", "me@outlook.com"], []]; },
    // records kept in memory only for calendars and events (other kinds stay empty, as before)
    list_records: ({ kind }) => (kind === "tag" ? window.__tags || [] : ["calendar", "event", "task", "snippet", "contact", "book", "filter", "invite", "search", "note", "quickstep", "blocked"].includes(kind) && (window.__kinds || kind !== "filter") ? records.filter((r) => r.kind === kind) : []),
    save_record: ({ rec }) => {
      if (!["calendar", "event", "task", "snippet", "contact", "book", "invite", "search", "note", "quickstep", ...(window.__kinds || [])].includes(rec.kind)) return 0;
      if (rec.id) { const i = records.findIndex((r) => r.id === rec.id); if (i >= 0) records[i] = rec; return rec.id; }
      const id = ++recSeq; records.push({ ...rec, id }); return id;
    },
    delete_record: ({ id }) => { const i = records.findIndex((r) => r.id === id); if (i >= 0) records.splice(i, 1); return null; },
    calendar_sync_on: ({ accountId }) => {
      const a = allAccounts.find((x) => x.id === accountId); a.calendarSync = true;
      const cal = ++recSeq;
      records.push({ id: cal, kind: "calendar", parentId: 0, data: { name: a.email, color: "#1a73e8", visible: true, sync: { accountId, provider: "google-calendar" } } });
      const t = new Date(); t.setHours(10, 0, 0, 0);
      records.push({ id: ++recSeq, kind: "event", parentId: cal, data: { title: "Group meeting", start: t.getTime(), end: t.getTime() + 3600000, allDay: false, repeat: "none", reminder: null, location: "", description: "", remoteId: "g1" } });
      return "Calendar, contacts and tasks are synced (1 events).";
    },
    calendar_sync_off: ({ accountId }) => { allAccounts.find((x) => x.id === accountId).calendarSync = false; return null; },
    calendar_sync_now: () => [],
    save_meeting: ({ rec, words }) => { (window.__told = window.__told || []).push({ what: "save", rec: JSON.parse(JSON.stringify(rec)), words }); const id = handlers.save_record({ rec }); return { id, waiting: window.__toldWaits || "" }; },
    change_meeting: (a) => { (window.__told = window.__told || []).push({ what: "change", ...a }); if (!a.scope && !a.data) handlers.delete_record({ id: a.id }); return { id: a.id, waiting: window.__toldWaits || "" }; },
    guest_times: ({ emails, from, to }) => Object.fromEntries(Object.entries(window.__guestBusy || {}).filter(([e]) => emails.includes(e))),
    change_series: (a) => { (window.__series = window.__series || []).push(a); return null; },
    series_master: () => ({ title: "Group meeting", start: now - 86400000 * 28, end: now - 86400000 * 28 + 3600000, repeat: "custom", rrule: "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU", repeatUntil: null }),
    dav_add: (a) => { window.__dav = a; if (a.password === "wrong") throw "The server didn't accept the user name or password."; allAccounts.push({ ...allAccounts[0], id: 77, name: a.name || a.username, email: a.username, kind: "dav", inHost: a.calendars, calendarSync: true, oauthProvider: "" }); return "2 calendars and 1 address book synced (41 items)."; },
    web_calendar_add: (a) => { window.__web = a; if (!/ics/.test(a.url)) throw "That address is a web page, not a calendar."; records.push({ id: ++recSeq, kind: "calendar", parentId: 0, data: { name: a.name || "Holidays", color: "#8a4fd1", visible: true, readOnly: true, sync: { url: a.url, provider: "web" } } }); return 12; },
    import_calendar: (a) => { window.__import = a; return 3; },
    export_calendar: () => "C:\\Users\\me\\Downloads\\Home.ics",
    find_message: ({ messageId }) => { const m = msgs.find((x) => x.messageId === messageId); return m ? [m.folderId, m.id] : null; },
    send_personal: ({ m, people, gap, start }) => { window.__personal = { m, people, gap, start }; return ["g1", start || now + 10000]; },
    cancel_personal: () => (window.__cancelled = window.__personal?.people.length || 0),
    smime_list: () => window.__certs || [],
    smime_import: ({ password }) => { if (password !== "pass") throw "The password doesn't open this certificate file."; const c = { id: 71, own: true, email: "test@gmail.com", name: "Test Person", issuer: "SwissSign AG", until: Date.now() + 300 * 86400000, fingerprint: "AB" }; window.__certs = [c, ...(window.__certs || [])]; return c; },
    smime_delete: ({ id }) => { window.__certs = (window.__certs || []).filter((c) => c.id !== id); },
    find_duplicates: () => window.__copies || [],
    export_folders: (a) => { window.__export = a; return new Promise((r) => setTimeout(() => r(["C:\\Users\\me\\Downloads\\Inbox.mbox", 300]), 120)); },
    export_stop: () => null,
    sync_state: () => ({ on: false, joining: false, accountId: 0, last: 0, ...(window.__sync || {}) }),
    sync_code: () => "7KQ2-M9XT-4HBD-0W3E-RZ6N-VC5J-8GAY",
    sync_begin: ({ accountId, code, fresh }) => {
      if (window.__syncTaken && !code && !fresh) throw "exists";
      if (code && code !== "7KQ2-M9XT-4HBD-0W3E-RZ6N-VC5J-8GAY") throw "This code isn't right. Check it once more on your other device.";
      window.__sync = { on: true, accountId, last: Date.now() }; return "7KQ2-M9XT-4HBD-0W3E-RZ6N-VC5J-8GAY";
    },
    sync_end: ({ erase }) => { window.__sync = { on: false, erased: erase }; },
    sync_now: () => null,
    all_settings: () => ({ "compose.undoSeconds": 20 }),
    autoreply_read: ({ accountId }) => window.__away?.[accountId] || { way: "sieve", reply: { on: false, from: null, to: null, subject: "", text: "", days: 7, contactsOnly: false }, error: "" },
    autoreply_write: ({ accountId, reply }) => { (window.__away = window.__away || {})[accountId] = { way: "sieve", reply, error: "" }; },
    autoreply_running: () => Object.entries(window.__away || {}).filter(([, v]) => v.reply.on).map(([k]) => Number(k)),
    pause_account: ({ id, paused }) => { settings["account.prefs"] = { ...(settings["account.prefs"] || {}), [id]: { ...(settings["account.prefs"]?.[id] || {}), paused } }; return settings["account.prefs"]; },
    waiting_list: () => window.__waiting || [],
    company_people: ({ text }) => (window.__office || []).filter((p) => (p.name + p.email).toLowerCase().includes(text.toLowerCase())),
    movein_nearby: () => window.__nearby || [], movein_pick: ({ folder }) => (window.__picked || {})[folder ? "folder" : "files"] || [],
    movein_look: ({ paths }) => paths.map((p) => window.__files_in[p]),
    movein_run: ({ paths, choice }) => window.__runMove(paths, choice), movein_stop: () => null,
    waiting_set: ({ ids, key, due }) => {
      (window.__waits = window.__waits || []).push([ids, key, due]);
      let w = window.__waiting || [];
      if (key) w = due ? w.map((x) => (x.key === key ? { ...x, due } : x)) : w.filter((x) => x.key !== key);
      else { w = w.filter((x) => !ids.includes(x.mail)); if (due) ids.forEach((id) => { const m = msgs.find((x) => x.id === id); w = [...w, { key: `k${id}`, mail: id, folderId: m.folderId, messageId: m.messageId, subject: m.subject, to: "Nadia Benali", sent: m.date, due }]; }); }
      window.__waiting = w; return null;
    },
    notification_test: () => { window.__tested = (window.__tested || 0) + 1; if (window.__blocked) throw "blocked"; return null; },
    open_notification_settings: () => { window.__openedSettings = true; return null; },
    update_notice: (a) => { window.__update = a; if (window.__blocked) throw "blocked"; return null; },
    open_external: ({ url }) => { (window.__opened = window.__opened || []).push(url); return null; },
    // ?share=1: Android handed Tamurt a photo and a line of text (Share > Tamurt), once
    add_widget: ({ kind }) => { (window.__widgets = window.__widgets || []).push(kind); return null; },
    take_shared: () => {
      if (window.__go) { const go = window.__go; window.__go = ""; return { go, to: [], subject: "", text: "", files: [], skipped: [] }; }
      if (window.__mailLinks?.length) return { to: [], cc: [], bcc: [], subject: "", text: "", files: [], skipped: [], ...window.__mailLinks.shift() };
      if (!new URLSearchParams(location.search).get("share") || window.__shareTaken) return null;
      window.__shareTaken = true;
      return { to: ["amina@example.org"], subject: "Lab photo", text: "Here it is", files: [{ filename: "sample.jpg", mime: "image/jpeg", dataB64: "SlBFR0RBVEE=", size: 8 }], skipped: [] };
    },
    default_mail_app: () => window.__defaultMail || "",
    open_default_apps: () => { window.__defaultMail = "yes"; return null; },
    pgp_status: ({ recipients }) => ({ ownKey: true, haveKeys: recipients.map((r) => !r.includes("nokey")) }),
    pgp_list: () => [{ id: 1, own: true, fingerprint: "ABCD1234ABCD1234ABCD1234ABCD1234ABCD1234", userIds: ["Test <test@gmail.com>"], email: "test@gmail.com", created: 0, source: "own" }],
    "plugin:event|listen": ({ event, handler }) => { if (!listeners.has(event)) listeners.set(event, []); listeners.get(event).push(handler); return handler; },
    "plugin:event|unlisten": () => null,
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
    transformCallback: (fn, once) => { const id = cb++; callbacks.set(id, (x) => { if (once) callbacks.delete(id); fn(x); }); return id; },
    unregisterCallback: (id) => callbacks.delete(id),
    convertFileSrc: (p) => p,
    invoke: async (cmd, args = {}) => {
      calls.push(cmd);
      if (["delete_messages", "set_setting"].includes(cmd)) (window.__args = window.__args || []).push([cmd, JSON.parse(JSON.stringify(args || {}))]);
      const h = handlers[cmd];
      if (h) return h(args);
      if (cmd.startsWith("plugin:")) return null;
      return null;
    },
  };
  window.__mock = {
    calls, msgs,
    emit: (event, payload) => (listeners.get(event) || []).forEach((id) => callbacks.get(id)?.({ event, id: 0, payload })),
  };
})();
