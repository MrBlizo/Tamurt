// Sample data for Tamurt's public screenshots: invented people, places and companies only.
// Built from ui-tests/mock-backend.js (same commands).
// window.__mock.emit(event, payload) plays an engine event; window.__mock.calls logs every command.
(() => {
  const now = Date.now();
  const H = 3600 * 1000, D = 24 * H;
  const today = (h, m) => { const t = new Date(); t.setHours(h, m, 0, 0); return t.getTime(); };
  const day = (d, h, m) => { const t = new Date(); t.setDate(t.getDate() + d); t.setHours(h, m, 0, 0); return t.getTime(); };
  const addr = (n) => n.toLowerCase().replace(/[^a-z ]/g, "").trim().replace(/ +/g, ".") + "@example.com";
  // [from, subject, snippet, when, read, starred, attachment, category, threadCount]
  const list = [
    ["Lina Moreau", "Weekend in Chefchaouen?", "I found a small guesthouse near the blue square. Two nights, breakfast on the roof terrace. Are you in?", today(9, 42), false, false, false, "primary"],
    ["Tom Keller", "Q1 roadmap: draft for Thursday", "Here is the draft we talked about. The big change is moving the mobile release to February.", today(8, 15), false, true, true, "primary"],
    ["Nadia Haddad", "Re: Dinner on Friday", "Perfect, 8 pm then. I'll book a table for four and bring the dessert.", today(7, 3), true, false, false, "primary"],
    ["Youssef Amrani", "Photos from Saturday", "Finally sorted them. My favourite is the one at the lighthouse, you'll see why.", day(-1, 21, 30), true, false, true, "primary"],
    ["City Library", "Your reservation is ready to collect", "\u201cThe Shape of Rivers\u201d is waiting for you at the front desk until Saturday.", day(-1, 16, 5), true, false, false, "updates"],
    ["Elena Rossi", "Seminar moved to Thursday", "Room 204, same time. Slides are in the shared folder; please add yours by Wednesday.", day(-1, 11, 20), true, true, false, "primary"],
    ["Harbor Coworking", "Your December invoice", "Thanks for working with us this month. Your invoice is attached.", day(-2, 9, 0), true, false, true, "updates"],
    ["Alpine Gear Co.", "Winter sale: 30% off jackets", "Our warmest jackets, now 30% off until Sunday. Free returns.", day(-2, 7, 45), true, false, false, "promotions"],
    ["Omar Saidi", "Running club: Sunday route", "We'll do the coast path this week, 12 km. Meet at the old port at 8.", day(-3, 19, 10), true, false, false, "primary"],
    ["Build Bot", "All checks passed on main", "12 checks passed in 6 min 40 s.", day(-3, 14, 2), true, false, false, "updates"],
    ["Claire Dubois", "Translation of the brochure", "Attached is the French version. Two sentences need your eye, I marked them in yellow.", day(-4, 10, 30), true, false, true, "primary"],
    ["Book Circle", "January pick and meeting date", "Next month we're reading a short novel, 180 pages. Vote for the date in the poll.", day(-5, 18, 0), true, false, false, "social"],
    ["Karim Benali", "Flat viewing tomorrow", "The agent can show us the flat at 5:30. It has the balcony you wanted.", day(-6, 12, 40), true, false, false, "primary"],
    ["Green Basket", "Your vegetable box is on its way", "Delivery tomorrow between 9 and 11. This week: squash, kale, oranges.", day(-6, 8, 0), true, false, false, "updates"],
  ];
  const N = list.length;
  const msgs = list.map(([who, subject, snippet, date, read, starred, att, category], i) => ({
    save_meeting: ({ rec }) => ({ id: handlers.save_record({ rec }), waiting: "" }),
    guest_times: () => ({}),
    id: i + 1, folderId: 2, accountId: 1, messageId: `<m${i}@x>`, inReplyTo: "", threadId: i + 1,
    fromName: who, fromAddr: addr(who), to: "sara@example.com", cc: "",
    subject, date, received: date, snippet, read, starred, replied: i === 2, forwarded: false, junk: false, junkScore: 0,
    hasAttachments: att, size: 4000, priority: 3, tags: [], category, downloaded: true,
    snoozeUntil: 0, resurfaced: 0, unsub: category === "promotions" ? JSON.stringify({ http: "https://example.com/u", mailto: "", oneClick: true }) : "",
  }));
  const folders = [
    { id: 2, accountId: 1, parentId: null, name: "Inbox", role: "inbox", remotePath: "INBOX", favorite: false, sortOrder: 0, unread: 0, total: 0, size: 0 },
    { id: 5, accountId: 1, parentId: null, name: "Drafts", role: "drafts", remotePath: "Drafts", favorite: false, sortOrder: 1, unread: 0, total: 0, size: 0 },
    { id: 3, accountId: 1, parentId: null, name: "Sent", role: "sent", remotePath: "Sent", favorite: false, sortOrder: 2, unread: 0, total: 0, size: 0 },
    { id: 4, accountId: 1, parentId: null, name: "All Mail", role: "archive", remotePath: "[Gmail]/All Mail", favorite: false, sortOrder: 3, unread: 0, total: 0, size: 0 },
    { id: 6, accountId: 1, parentId: null, name: "Junk", role: "junk", remotePath: "Junk", favorite: false, sortOrder: 4, unread: 0, total: 0, size: 0 },
    { id: 8, accountId: 1, parentId: null, name: "Trash", role: "trash", remotePath: "Trash", favorite: false, sortOrder: 5, unread: 0, total: 0, size: 0 },
  ];
  folders[0].total = N; folders[0].unread = msgs.filter((m) => !m.read && m.category === "primary").length;
  const account = {
    id: 1, name: "sara@example.com", email: "sara@example.com", fullName: "Sara Idrissi", kind: "imap", inHost: "imap.gmail.com", inPort: 993, inSecurity: "ssl",
    outHost: "smtp.gmail.com", outPort: 465, outSecurity: "ssl", username: "sara@example.com", outUsername: "", hasPassword: false, auth: "oauth2",
    oauthProvider: "google", oauthSignedIn: true, checkOnStart: true, checkEvery: 10, leaveOnServer: true, junkEnabled: true, junkMove: true, junkMarkRead: false, sortOrder: 0, calendarSync: true,
  };
  const outlook = { ...account, id: 7, name: "sara.idrissi@example.net", email: "sara.idrissi@example.net", inHost: "outlook.office365.com", oauthProvider: "microsoft", sortOrder: 1, focused: true };
  const allAccounts = [account, outlook];
  folders.push({ id: 9, accountId: 7, parentId: null, name: "Inbox", role: "inbox", remotePath: "INBOX", favorite: false, sortOrder: 0, unread: 1, total: 2, size: 0 });
  folders.push({ id: 11, accountId: 7, parentId: null, name: "Sent", role: "sent", remotePath: "Sent", favorite: false, sortOrder: 1, unread: 0, total: 0, size: 0 });
  folders.push({ id: 12, accountId: 7, parentId: null, name: "Archive", role: "archive", remotePath: "Archive", favorite: false, sortOrder: 2, unread: 0, total: 0, size: 0 });
  msgs.push({ ...msgs[5], id: 101, folderId: 9, accountId: 7, fromName: "Elena Rossi", subject: "Grant report: final numbers", snippet: "The totals match now. Can you sign off before Friday?", date: today(9, 5), read: false, starred: false, threadId: 101, messageId: "<o1@x>", category: "focused" });
  msgs.push({ ...msgs[6], id: 102, folderId: 9, accountId: 7, fromName: "Facilities Team", subject: "Heating maintenance on Monday", snippet: "The heating will be off from 8 to 10 in building B.", date: day(-1, 13, 0), read: true, threadId: 102, messageId: "<o2@x>", category: "other" });
  // a conversation of three in the Inbox (Nadia), with my reply in Sent
  msgs.push({ ...msgs[2], id: 201, folderId: 3, fromName: "Sara Idrissi", fromAddr: "sara@example.com", to: msgs[2].fromAddr, subject: "Re: Dinner on Friday", snippet: "Friday works! 8 pm?", messageId: "<r1@me>", threadId: 3, date: today(6, 40), read: true });
  msgs.push({ ...msgs[2], id: 202, subject: "Dinner on Friday", snippet: "We should finally try the new place by the harbour. Friday?", messageId: "<n0@x>", threadId: 3, date: day(-1, 20, 15), read: true, folderId: 2 });
  const BODY = {
    1: "Hi Sara,\n\nI found a small guesthouse near the blue square in Chefchaouen. Two nights, 14 to 16 February, breakfast on the roof terrace, and the owner offers a guided walk up to the Spanish mosque at sunset.\n\nIt's 45 euros a night per room. If you're in, I'll book tonight before the weekend fills up.\n\nLina",
    2: "Hi all,\n\nHere is the draft roadmap we talked about. The big change is moving the mobile release to February so the sync work can land first.\n\nPlease leave comments in the document before Thursday's meeting.\n\nThanks,\nTom",
  };
  const records = [
    { id: 1, kind: "calendar", parentId: 0, data: { name: "sara@example.com", color: "#1a73e8", visible: true, sync: { accountId: 1, provider: "google-calendar" } } },
    { id: 2, kind: "calendar", parentId: 0, data: { name: "Personal", color: "#0b8043", visible: true } },
    { id: 3, kind: "book", parentId: 0, data: { name: "Personal Address Book", kind: "personal" } },
  ];
  let recSeq = 100;
  const ev = (cal, title, d, h, m, mins, location) => records.push({ id: ++recSeq, kind: "event", parentId: cal, data: { title, start: day(d, h, m), end: day(d, h, m) + mins * 60000, allDay: false, repeat: "none", reminder: null, location: location || "", description: "", remoteId: "" } });
  const dow = new Date().getDay(), mon = dow === 0 ? -6 : 1 - dow;
  ev(1, "Team meeting", mon, 9, 0, 60); ev(1, "Team meeting", mon + 2, 9, 0, 60); ev(1, "Team meeting", mon + 4, 9, 0, 60);
  ev(1, "Roadmap review", mon + 3, 14, 0, 90, "https://meet.google.com/abc-defg-hij");
  records[records.length - 1].data.description = "We go through the draft and agree on the February release.\nNotes: https://example.com/roadmap";
  Object.assign(records[records.length - 1].data, { mine: true, organizer: { name: "Sara Idrissi", email: "sara@example.com" }, guests: [{ name: "Tom Keller", email: "tom.keller@example.com", status: "accepted" }, { name: "Elena Rossi", email: "elena.rossi@example.com", status: "accepted" }, { name: "Omar Saidi", email: "omar.saidi@example.com", status: "tentative" }, { name: "Claire Dubois", email: "claire.dubois@example.com", status: "" }] });
  ev(2, "Running club", mon + 6, 8, 0, 90, "Old port");
  ev(2, "Dinner with Nadia", mon + 4, 20, 0, 120, "Harbour"); ev(1, "Seminar", mon + 3, 10, 30, 60, "Room 204");
  ev(2, "Flat viewing", mon + 1, 17, 30, 45); ev(1, "1:1 with Tom", mon + 1, 11, 0, 60); ev(2, "Yoga", mon + 2, 18, 30, 60);
  ev(1, "Design sync", mon + 4, 13, 0, 60);
  const people = [["Lina", "Moreau", true, "+212 600 111 222"], ["Tom", "Keller", true, ""], ["Nadia", "Haddad", true, "+33 6 12 34 56 78"], ["Youssef", "Amrani", false, ""], ["Elena", "Rossi", false, ""], ["Claire", "Dubois", false, ""], ["Omar", "Saidi", false, ""], ["Karim", "Benali", false, ""]];
  people.forEach(([f, l, fav, phone]) => records.push({ id: ++recSeq, kind: "contact", parentId: 3, data: { firstName: f, lastName: l, displayName: `${f} ${l}`, email: addr(`${f} ${l}`), birthday: f === "Nadia" ? new Date(day(mon + 4, 12, 0)).toISOString().replace(/^\d+/, (y) => y - 30).slice(0, 10) : "", favorite: fav, phone, phones: phone ? [{ type: "mobile", value: phone }] : [] } }));
  const task = (title, d, pri, done) => records.push({ id: ++recSeq, kind: "task", parentId: 1, data: { title, due: d == null ? null : day(d, 17, 0), priority: pri, percent: done ? 100 : 0, completed: done, completedAt: done ? now - H : null, description: "" } });
  task("Book the guesthouse in Chefchaouen", 0, 1, false); task("Send comments on the roadmap", 2, 3, false);
  task("Renew library card", 5, 5, false); task("Pay the coworking invoice", -1, 5, true); task("Buy running shoes", null, 9, false);
  const themeParam = new URLSearchParams(location.search).get("theme");
  const settings = { ...(themeParam ? { "app.theme": themeParam } : {}), "app.onboarded": !new URLSearchParams(location.search).get("welcome"), "view.outlookList": true, "view.listMode": "cards", "view.layout": "vertical", "app.autoUpdate": false, "app.colorTheme": "default" };
  if (new URLSearchParams(location.search).get("lock")) settings["lock.enabled"] = true;
  if (new URLSearchParams(location.search).get("hello")) settings["lock.hello"] = true;
  let lastSent = null;
  const callbacks = new Map();
  const listeners = new Map();
  let cb = 1;
  const calls = [];
  // notes: the same people as in the mail
  const NOTE_TAGS = [["home", "Home", "#1f6feb"], ["work", "Work", "#c2410c"], ["travel", "Travel", "#7a3fc4"], ["recipes", "Recipes", "#2e8b57"]].map(([key, name, color], order) => ({ id: 900 + order, kind: "tag", parentId: 0, data: { key, name, color, order } }));
  records.push(...NOTE_TAGS);
  const ROOM = "a".repeat(32), ROOM_PIC = "data:image/svg+xml," + encodeURIComponent(`<svg xmlns='http://www.w3.org/2000/svg' width='1040' height='400' viewBox='0 0 520 200'><rect width='520' height='200' fill='#e9f1ef'/><path d='M0 150c70-46 120-20 190-44s120-74 200-60 90 40 130 26v128H0z' fill='#cfe2dc'/><path d='M0 178c90-30 160 2 260-14s170-46 260-26v62H0z' fill='#b4d0c8'/><path d='M0 122c60 18 96-12 150 6s80 40 150 24' fill='none' stroke='#8fc3e6' stroke-width='7' stroke-linecap='round'/><path d='M84 96c40 30 70 4 112 18s64 30 104 6 40-52 96-58' fill='none' stroke='#e2701f' stroke-width='4' stroke-dasharray='2 10' stroke-linecap='round'/><g fill='#ffffff' stroke='#13695e' stroke-width='2.5' stroke-linejoin='round'><path d='M62 92V72l22-14 22 14v20z'/><path d='M382 58V34h16V18l7-8 7 8v16h16v24z'/></g><g fill='#1d2330' font-family='Inter, Roboto, sans-serif' font-size='15' font-weight='600'><text x='42' y='48'>Guesthouse</text><text x='370' y='82'>Spanish mosque</text><text x='206' y='156' font-weight='500' fill='#7a3a0c'>45 min</text></g></svg>`);
  const points = (l) => '<ul class="pw-check">' + l.map(([t, d]) => `<li${d ? ' class="pw-done"' : ""}>${t}</li>`).join("") + "</ul>";
  const about = (n) => ({ kind: "mail", id: `<note${n}@x>`, title: msgs.find((m) => m.id === n)?.subject || "" });
  const note = (sid, title, html, ago, more = {}) => ({ sid, title, html, text: html.replace(/<li[^>]*>|<div>|<h3>/g, "\n").replace(/<[^>]*>/g, "").trim(), tags: [], pinned: false, links: [], remind: null, deleted: null, created: now - ago, updated: now - ago, rev: 1, ...more });
  const pages = new Map([
    note("chefchaouen", "Weekend in Chefchaouen", `<div>Two nights in the guesthouse near the blue square. Lina books tonight.</div><h3>To bring</h3>${points([["Camera for the walk to the mosque", 1], ["Warm jacket, it is cold on the terrace", 1], ["Cash for the guide"], ["Book the 08:30 bus"], ["Send Lina 45 euros"]])}<h3>The walk at sunset</h3><img data-pic="${ROOM}" alt="Picture">`, H, { pinned: true, tags: ["travel"], remind: day(3, 9, 0), links: [about(1), { kind: "event", id: "e1", title: "Dinner with Nadia", start: day(4, 20, 0) }] }),
    note("agenda", "Agenda for Thursday", "<div>Roadmap first, then the two new members. Ask Tom who presents the sync work.</div>", 26 * H, { pinned: true, tags: ["work"], links: [about(2)] }),
    note("harira", "Harira, the way Nadia makes it", "<div>Soak the chickpeas the evening before. Tomatoes, celery, coriander, a spoon of flour at the end. Lemon on the table, never in the pot.</div>", 50 * H, { tags: ["recipes"] }),
    note("flat", "Questions for the flat viewing", points([["Is the heating included?"], ["Where can bicycles stay?"], ["When could we move in?"]]), 74 * H, { tags: ["home"], links: [{ kind: "contact", id: "karim", title: "Karim Benali" }] }),
    note("running", "Running plan", "<div>Easy on Tuesday, hills on Thursday, long on Sunday with Omar.</div>", 9 * 24 * H, {}),
    note("gifts", "Gift ideas", "<div>Tea glasses for Elena, a warm scarf for Tom, the record that Youssef played all summer.</div>", 20 * 24 * H, { tags: ["home"] }),
  ].map((n) => [n.sid, n]));
  const handlers = {
    notes_list: () => [...pages.values()],
    note_save: ({ note }) => { const n = { ...note, rev: note.rev + 1 }; pages.set(n.sid, n); return n; },
    notes_erase: () => null,
    note_pic: ({ hash }) => (hash === ROOM ? ROOM_PIC : null),
    note_mail: () => [0, 0],
    sync_state: () => ({ on: true, joining: false, account: 1, last: now, error: "", mine: true }),
    bootstrap: () => ({ accounts: allAccounts, folders, tags: NOTE_TAGS, identities: allAccounts.map((a, i) => ({ id: 20 + i, kind: "identity", parentId: a.id, data: { name: a.fullName, email: a.email, replyTo: "", organization: "", signature: "", signatureHtml: false, isDefault: true, composeHtml: true } })), settings, screenshot: false, version: "1.0.0", dataDir: "C:\\test", openOnStart: null, oauthBuiltIn: { google: true, microsoft: true } }),
    list_folders: () => folders,
    list_accounts: () => allAccounts,
    list_messages: ({ folderIds }) => msgs.filter((m) => folderIds.includes(m.folderId) && !m.snoozeUntil),
    list_conversations: ({ folderIds }) => {
      const own = msgs.filter((m) => folderIds.includes(m.folderId) && !m.snoozeUntil);
      const threads = new Set(own.map((m) => m.threadId));
      return [...own, ...msgs.filter((m) => m.folderId === 3 && !folderIds.includes(3) && threads.has(m.threadId))];
    },
    search_messages: ({ q }) => {
      const t = q.text.toLowerCase();
      const files = (id) => (window.__files || []).filter((f) => f.mail === id && (f.words || "").includes(t)).map((f) => f.filename);
      return msgs.filter((m) => t && ((m.subject + " " + m.snippet + " " + (BODY[m.id] || "")).toLowerCase().includes(t) || files(m.id).length)).map((m) => ({ ...m, foundIn: files(m.id) })).slice(0, q.limit || 50);
    },
    search_waiting: () => [0, 0],
    search_server: () => [],
    send_message: ({ m }) => { lastSent = m; const scheduled = m.sendAt && m.sendAt > Date.now() + 1000; return { sentId: 99999, queued: true, deliveredLocally: 0, note: "", sendAt: scheduled ? m.sendAt : Date.now() + 10000, undo: !scheduled }; },
    cancel_send: () => ({ ...lastSent, sendAt: null, draftId: null }),
    snooze: ({ ids, until }) => { ids.forEach((id) => { const m = msgs.find((x) => x.id === id); if (m) m.snoozeUntil = until; }); return null; },
    waiting_list: () => window.__waiting || [],
    list_snoozed: () => msgs.filter((m) => m.snoozeUntil > 0),
    list_subscriptions: ({ accountId } = {}) => [
      { sender: "news@alpinegear.example", name: "Alpine Gear Co.", count: 84, unread: 12, last: now, latestId: 8, oneClick: true, unsubscribed: 0, acc: 1 },
      { sender: "hello@greenbasket.example", name: "Green Basket", count: 52, unread: 3, last: now - 3600000, latestId: 14, oneClick: false, unsubscribed: 0, acc: 1 },
    ].filter((s) => accountId == null || s.acc === accountId),
    unsubscribe: () => ({ kind: "done", url: "", to: "", subject: "", sender: "news@alpinegear.example" }),
    messages_from: ({ sender }) => msgs.filter((m) => m.fromAddr === sender).slice(0, 5),
    list_attachments: ({ text }) => [
      { id: 1, filename: "q1-roadmap-draft.pdf", mime: "application/pdf", size: 240000, messageId: 2, subject: "Q1 roadmap: draft for Thursday", from: "Tom Keller", date: today(8, 15), accountId: 1 },
      { id: 2, filename: "lighthouse.jpg", mime: "image/jpeg", size: 1200000, messageId: 4, subject: "Photos from Saturday", from: "Youssef Amrani", date: day(-1, 21, 30), accountId: 1 },
    ].filter((f) => !text || f.filename.includes(text)),
    check_app_pin: ({ pin }) => pin === "1234",
    hello_available: () => !!new URLSearchParams(location.search).get("hello"),
    hello_verify: () => { window.__helloCalls = (window.__helloCalls || 0) + 1; return !!window.__helloOk; },
    set_app_pin: () => null,
    get_message: ({ id }) => {
      const m = msgs.find((x) => x.id === id); m.downloaded = true;
      if (window.__pictureMail === id) return { ...m, bcc: "", replyTo: "", refs: "", composeMeta: "", bodyText: "",
        bodyHtml: '<p>News</p><img id="logo" src="cid:logo@shop" alt="Logo"><img id="banner" src="https://cdn.example.org/banner.png" width="300" height="60" alt="Big banner"><img id="pixel" src="https://t.example.org/open.gif" alt="">',
        attachments: [{ id: 501, filename: "logo.png", mime: "image/png", size: 68, contentId: "logo@shop" }, { id: 502, filename: "photo.png", mime: "image/png", size: 68, contentId: "" }] };
      return { ...m, bcc: "", replyTo: "", refs: "", bodyHtml: BODY[id] ? `<div style="font-family:Segoe UI,Roboto,Arial,sans-serif;font-size:15px;line-height:1.55">${BODY[id].split("\n\n").map((p) => `<p>${p.replace(/\n/g, "<br>")}</p>`).join("")}</div>` : "", bodyText: BODY[id] || m.snippet, attachments: (window.__files || []).filter((f) => f.mail === id).map((f) => ({ id: f.id, filename: f.filename, mime: f.mime, size: f.size, contentId: "" })), composeMeta: "" };
    },
    get_attachment: ({ id }) => (window.__files || []).filter((f) => f.id === id).map((f) => ({ filename: f.filename, mime: f.mime, dataB64: f.b64 }))[0] || ({ filename: id === 501 ? "logo.png" : "photo.png", mime: "image/png", dataB64: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==" }),
    set_setting: ({ key, value }) => { settings[key] = value; return null; },
    set_flag: ({ ids, flag, value }) => { ids.forEach((id) => { const m = msgs[id - 1]; if (flag === "read") m.read = value; else m.starred = value; }); return null; },
    // records kept in memory only for calendars and events (other kinds stay empty, as before)
    list_records: ({ kind }) => records.filter((r) => r.kind === kind),
    save_record: ({ rec }) => {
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
    // ?share=1: Android handed Tamurt a photo and a line of text (Share > Tamurt), once
    take_shared: () => {
      if (!new URLSearchParams(location.search).get("share") || window.__shareTaken) return null;
      window.__shareTaken = true;
      return { to: ["lina.moreau@example.com"], subject: "Photo", text: "Here it is", files: [{ filename: "sample.jpg", mime: "image/jpeg", dataB64: "SlBFR0RBVEE=", size: 8 }], skipped: [] };
    },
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
