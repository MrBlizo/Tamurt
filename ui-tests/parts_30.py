"""Interface tests for 3.0: the Today page, adding in plain words, Microsoft 365 without IMAP,
shared mailboxes, importing files, the order of accounts, waiting for somebody's next email and
offering free times; called from run.py."""
from parts_22 import CLOCK, TABLET

PHONE = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Mobile Safari/537.36"

# every command with what it was given, and answers of the engine that the plain mock doesn't have
MORE = """(() => { const T = window.__TAURI_INTERNALS__, was = T.invoke; window.__log = [];
  window.__detect = (email) => ({ source: "microsoft365", incoming: [{ protocol: "imap", host: "outlook.office365.com", port: 993, security: "ssl", username: email, auth: "oauth2" }], outgoing: { protocol: "smtp", host: "smtp.office365.com", port: 587, security: "starttls", username: email, auth: "oauth2" }, oauthProvider: "microsoft", log: [] });
  window.__office = [{ name: "Claire Dubois", email: "claire.dubois@company.example", what: "Finance" }, { name: "Clément, Paul", email: "paul@company.example", what: "" }];
  T.invoke = async (cmd, args = {}) => { window.__log.push([cmd, JSON.parse(JSON.stringify(args || {}))]);
    if (cmd === "save_account") { window.__acc = args.a; return 55; }
    if (cmd === "oauth_sign_in" && window.__refuse) { const e = window.__refuse; window.__refuse = ""; throw e; }
    if (cmd === "add_shared_mailbox") { if (!args.email.startsWith("info")) throw "Tamurt can't open that mailbox."; return 56; }
    return was(cmd, args); };
  window.__given = (cmd) => window.__log.filter((x) => x[0] === cmd).map((x) => x[1]); })();"""

SEED = """window.addEventListener('DOMContentLoaded', () => { const I = window.__TAURI_INTERNALS__.invoke, at = (d, h, m = 0) => new Date(2027, 0, d, h, m).getTime();
  window.__waiting = [{ key: '1|followup:1', mail: 3, folderId: 2, messageId: '<a>', subject: 'Contract for the flat', to: 'Karim Benali', sent: at(4, 10), due: at(7, 9), theirs: false }, { key: '2|followup:2', mail: 4, folderId: 2, messageId: '<b>', subject: 'Numbers for February', to: 'Tom Keller', sent: at(5, 15), due: at(9, 9), theirs: true }];
  (async () => {
    const rec = (kind, data) => I('save_record', { rec: { id: 0, kind, parentId: 1, data } });
    const ev = (title, d, h, m, e, f, more = {}) => rec('event', { title, start: at(d, h, m), end: at(d, e, f), allDay: false, repeat: 'none', reminder: null, location: '', description: '', ...more });
    await ev('Seminar', 7, 10, 30, 11, 30, { location: 'Room 204' }); await ev('Roadmap review', 7, 14, 0, 15, 30, { location: 'https://meet.google.com/abc-defg-hij' }); await ev('Dinner', 8, 19, 0, 21, 0);
    await ev('Nadia visits', 7, 0, 0, 24, 0, { allDay: true });
    const task = (title, due, more = {}) => rec('task', { title, due, start: null, priority: 5, percent: 0, completed: false, description: '', uid: 'u-' + title, ...more });
    await task('Send the draft', at(7, 17)); await task('Pay the rent', at(5, 17), { priority: 1 }); await task('Book the train', at(8, 17)); await task('Buy shoes', null); await task('Second part', null, { parentUid: 'u-Send the draft' });
    await I('snooze', { ids: [6], until: at(7, 16) });
  })();
});"""

RECS = "(k) => window.__TAURI_INTERNALS__.invoke('list_records', { kind: k })"


def page(browser, url, mock, errors, extra="", **kw):
    p = browser.new_context(timezone_id="Europe/Zurich", **{"locale": "en-GB", "viewport": {"width": 1440, "height": 860}, **kw}).new_page()
    p.on("pageerror", lambda e: errors.append(str(e)[:300]))
    for i in (CLOCK, mock, MORE, SEED, extra):
        if i:
            p.add_init_script(i)
    p.goto(url.replace("n=20000", "n=40"))
    p.wait_for_selector(".card-row", timeout=15000, state="attached")
    p.wait_for_timeout(600)
    return p


def today(browser, url, mock, check, shot, errors):
    p = page(browser, url, mock, errors)
    p.keyboard.press("Control+7")
    p.wait_for_selector(".td-head", timeout=5000)
    p.wait_for_timeout(500)
    text = lambda sel: p.locator(sel).first.inner_text()
    check("Thursday" in text(".td-date h1") and "7" in text(".td-date h1"), f"the page opens with Ctrl+7 on today: {text('.td-date h1')}")
    check("Seminar in 40 minutes. 2 tasks to do." in text(".td-date p"), f"one line says what comes next: {text('.td-date p')}")
    check(p.locator(".td-allday button").inner_text() == "Nadia visits" and p.locator(".td-ev").count() == 2, "what lasts all day stands on top, the rest on the hours")
    names = [t.split("\n")[0] for t in p.locator(".td-lists section").first.locator(".td-list").first.locator(".td-name").all_inner_texts()]
    check(names == ["!Pay the rent", "Send the draft"], f"late tasks come first, then today's: {names}")
    check("Late" in p.locator(".td-task", has_text="Pay the rent").inner_text() and "0 of 1" in p.locator(".td-task", has_text="Send the draft").inner_text(), "a late task says so, and one with parts shows how many are done")
    check("Buy shoes" in text(".td-lists") and "Book the train" not in text(".td-lists") and "Second part" not in text(".td-lists"), "tasks without a day stand apart, tomorrow's are not here, parts are inside their task")
    check("Karim Benali" in text("[aria-labelledby=td-wait]") and "Tom Keller" in text("[aria-labelledby=td-wait]") and p.locator("[aria-labelledby=td-wait] .btn", has_text="Follow up").count() == 1, "emails that wait for a reply are here, with Follow up only for the ones I sent")
    check("Message number 6" in text("[aria-labelledby=td-back]") and "16:00" in text("[aria-labelledby=td-back]"), "snoozed emails that come back today are here with their time")
    shot(p, "90-today")

    # ---- adding in plain words
    box = p.locator(".td-lists .quick-add input")
    box.fill("Call Tom Friday 14:00")
    p.wait_for_timeout(200)
    check("Tomorrow, 14:00" in text(".qa-when") and p.locator(".qa-read .seg .on").inner_text() == "Task", f"what it understood stands below the words: {text('.qa-when')}")
    box.press("Enter"); p.wait_for_timeout(400)
    t = [x for x in p.evaluate(RECS, "task") if x["data"]["title"] == "Call Tom"]
    check(len(t) == 1 and p.evaluate("(t) => new Date(t).toLocaleString('sv')", t[0]["data"]["due"]) == "2027-01-08 14:00:00", "the task has that day and time")
    box.fill("Lunch with Lina 12-13:30")
    check(p.locator(".qa-read .seg .on").inner_text() == "Event", "a time from-to makes it an event")
    box.press("Enter"); p.wait_for_timeout(400)
    check(p.locator(".td-ev", has_text="Lunch with Lina").count() == 1 and "12:00 - 13:30" in p.locator(".td-ev", has_text="Lunch with Lina").inner_text(), "it is on the hours at once")
    box.fill("Read Friday magazine")
    p.locator(".qa-when").click()
    box.press("Enter"); p.wait_for_timeout(400)
    check(any(x["data"]["title"] == "Read Friday magazine" and x["data"]["due"] for x in p.evaluate(RECS, "task")), "the words stay in the title when you say so, and the task is for this day")

    # ---- a time for a task
    p.locator(".td-task", has_text="Pay the rent").hover()
    p.locator(".td-task", has_text="Pay the rent").get_by_label("Plan a time for").click()
    p.wait_for_timeout(250)
    first = p.locator(".menu .menu-item, .menu-item").first.inner_text().split("\n")[0]
    check(first == "15:30 - 16:30", f"the first free hour is offered, around the meetings: {first}")
    p.keyboard.press("Enter") if p.locator(".menu-item.hi, .menu-item:focus").count() else p.locator(".menu-item").first.click()
    p.wait_for_timeout(400)
    block = p.locator(".td-ev.plan", has_text="Pay the rent")
    check(block.count() == 1 and "15:30 - 16:30" in p.locator(".td-task", has_text="Pay the rent").inner_text(), "the task stands on the hours, and its row says when")
    # moved with the mouse: the same place on the day, not a second one
    b, g = block.bounding_box(), p.locator(".td-grid").bounding_box()
    y = lambda h: g["y"] + (h - 8) * 52
    p.locator(".td-task", has_text="Send the draft").locator(".td-name").hover()
    p.evaluate("""([sel, x, y]) => { const row = [...document.querySelectorAll('.td-task')].find((e) => e.innerText.includes(sel)), grid = document.querySelector('.td-grid'), dt = new DataTransfer(), ev = (t, el, o = {}) => el.dispatchEvent(new DragEvent(t, { bubbles: true, cancelable: true, dataTransfer: dt, ...o }));
      ev('dragstart', row); ev('dragover', grid, { clientX: x, clientY: y }); ev('drop', grid, { clientX: x, clientY: y }); ev('dragend', row); }""", ["Send the draft", g["x"] + 90, y(8.5) + 2])
    p.wait_for_timeout(400)
    check("08:30 - 09:30" in p.locator(".td-ev.plan", has_text="Send the draft").inner_text(), "a task that is dropped on an hour is planned there")
    n = len(p.evaluate(RECS, "event"))
    p.evaluate("""([x, y]) => { const b = [...document.querySelectorAll('.td-ev.plan')].find((e) => e.innerText.includes('Pay the rent')), grid = document.querySelector('.td-grid'), dt = new DataTransfer(), ev = (t, el, o = {}) => el.dispatchEvent(new DragEvent(t, { bubbles: true, cancelable: true, dataTransfer: dt, ...o }));
      ev('dragstart', b); ev('dragover', grid, { clientX: x, clientY: y }); ev('drop', grid, { clientX: x, clientY: y }); }""", [g["x"] + 90, y(17) + 2])
    p.wait_for_timeout(400)
    check(len(p.evaluate(RECS, "event")) == n and "17:00 - 18:00" in p.locator(".td-ev.plan", has_text="Pay the rent").inner_text(), "dragging it further moves it")

    # ---- done
    p.locator(".td-task", has_text="Send the draft").locator(".tick").click(); p.wait_for_timeout(500)
    parts = [x["data"]["completed"] for x in p.evaluate(RECS, "task") if "ent" not in x["data"]["title"] and x["data"]["title"] in ("Second part", "Send the draft")] + [x["data"]["completed"] for x in p.evaluate(RECS, "task") if x["data"]["title"] == "Send the draft"]
    check(all(parts) and p.locator(".td-task.done", has_text="Send the draft").count() == 1 and p.locator(".td-ev.plan.done").count() == 1, "ticking a task ticks its parts, and its place on the hours")
    check(p.locator(".td-task .tick[role=checkbox][aria-checked=true]").count() == 1, "screen readers hear which task is done")
    # another day
    p.get_by_label("The next day").click(); p.wait_for_timeout(400)
    check("Friday" in text(".td-date h1") and "Dinner" in text(".td-hours") and "Book the train" in text(".td-lists") and "Karim" not in text(".td-lists"), "the next day can be planned, too")
    p.locator(".td-go .btn", has_text="Today").click(); p.wait_for_timeout(300)
    check(p.evaluate("document.querySelector('.today-page').scrollWidth - document.querySelector('.today-page').clientWidth") <= 0, "nothing runs out of the page")
    # by keyboard alone
    box.focus(); p.keyboard.press("Tab"); p.keyboard.press("Tab")
    check(p.evaluate("document.activeElement.className") == "td-name", "Tab goes from the box to the first task")
    # the morning
    p.locator(".td-morning input[type=checkbox]").check(); p.wait_for_timeout(200)
    p.locator(".td-morning input[type=time]").fill("07:30"); p.wait_for_timeout(200)
    said = [a["value"] for a in p.evaluate("window.__given('set_setting')") if a["key"] == "today.brief"]
    check(said == ["08:00", "07:30"], f"the overview in the morning has its time: {said}")
    # the same words work in Tasks
    p.keyboard.press("Control+4"); p.wait_for_timeout(500)
    q = p.locator(".quick-add.in-tasks input"); q.fill("Water the plants tomorrow every Sunday !")
    check(p.locator(".qa-read .seg").count() == 0 and "Tomorrow, important" in text(".quick-add.in-tasks .qa-when"), "in Tasks everything is a task")
    q.press("Enter"); p.wait_for_timeout(300)
    check(any(x["data"]["title"] == "Water the plants every Sunday" and x["data"]["priority"] == 1 for x in p.evaluate(RECS, "task")), "a task cannot repeat, so those words stay in its title")
    p.context.close()


def phone(browser, url, mock, check, shot, errors):
    f = page(browser, url, mock, errors, viewport={"width": 390, "height": 844}, has_touch=True, user_agent=PHONE)
    bar = f.locator(".m3-nav-item").all_inner_texts()
    check([b.split("\n")[-1] for b in bar] == ["Mail", "Today", "Calendar", "Tasks", "Notes"], f"Today is in the bar of the phone: {bar}")
    f.locator(".m3-nav-item", has_text="Today").click()
    f.wait_for_selector(".td-agenda", timeout=4000)
    f.wait_for_timeout(500)
    rows = f.locator(".td-agenda li").all_inner_texts()
    check(len(rows) == 3 and "Seminar" in rows[0] and rows[1] == "2 h 30 min free" and "Video call" in rows[2], f"the day is a list with the free time between: {rows}")
    check(f.evaluate("document.documentElement.scrollWidth") <= 390 and f.evaluate("[...document.querySelectorAll('.today-page button')].filter((b) => { const r = b.getBoundingClientRect(); return r.width && (r.right > 391 || r.height < 36) && !b.matches('.tick, .td-allday button, .link-btn'); }).length") == 0, "everything fits, and is large enough for a finger")
    shot(f, "91-today-phone")
    wide = f.add_style_tag(content="* { font-family: 'DejaVu Sans', serif !important }"); f.wait_for_timeout(200)
    check(f.evaluate("[...document.querySelectorAll('.today-page button')].filter((b) => b.getBoundingClientRect().right > 391).length") == 0, "also with a wide font of the phone's own")
    wide.evaluate("(e) => e.remove()")
    f.locator(".td-task", has_text="Send the draft").get_by_label("More for").click(); f.wait_for_timeout(300)
    f.get_by_text("Due tomorrow").click(); f.wait_for_timeout(400)
    t = next(x for x in f.evaluate(RECS, "task") if x["data"]["title"] == "Send the draft")
    check(f.evaluate("(t) => new Date(t).toLocaleString('sv')", t["data"]["due"]) == "2027-01-08 17:00:00" and f.locator(".td-task", has_text="Send the draft").count() == 0, "a task moves to tomorrow from its menu")
    f.locator(".toast button", has_text="Undo").click(); f.wait_for_timeout(400)
    check(f.locator(".td-task", has_text="Send the draft").count() == 1, "Undo brings it back")
    f.context.close()
    # a phone whose bar was arranged before
    old = """(() => { const T = window.__TAURI_INTERNALS__, was = T.invoke; T.invoke = async (c, a) => { const r = await was(c, a); if (c === 'bootstrap') r.settings = { ...r.settings, 'phone.tabs': ['mail', 'calendar', 'addressbook', 'tasks', 'notes'], 'app.startOn': 'today' }; return r; }; })();"""
    g = page(browser, url, mock, errors, old, viewport={"width": 390, "height": 844}, has_touch=True, user_agent=PHONE)
    check([b.split("\n")[-1] for b in g.locator(".m3-nav-item").all_inner_texts()] == ["Mail", "Today", "Calendar", "Tasks", "Notes"], "a bar from before gets Today in place of Contacts")
    check(g.locator(".today-page").count() == 1 and g.locator(".m3-nav-item.on").inner_text() == "Today", "Tamurt opens on Today when that is chosen")
    check(g.evaluate("window.__given('set_flag').length") == 0, "a phone that starts marks no email as read")
    g.context.close()
    w = page(browser, url, mock, errors, viewport={"width": 1280, "height": 800}, has_touch=True, user_agent=TABLET)
    w.locator(".m3-nav-item", has_text="Today").click(); w.wait_for_timeout(700)
    check(w.locator(".td-hours").count() == 1 and w.locator(".td-lists").bounding_box()["x"] > w.locator(".td-hours").bounding_box()["x"] + 200, "a tablet shows the hours beside the lists")
    shot(w, "92-today-tablet")
    w.context.close()


def accounts(browser, url, mock, check, shot, errors):
    p = page(browser, url, mock, errors)
    def wizard():
        p.keyboard.press("Control+k"); p.wait_for_timeout(300); p.keyboard.type("Add a mail account"); p.wait_for_timeout(300); p.keyboard.press("Enter")
        p.wait_for_selector(".wizard", timeout=5000)
        p.locator(".wizard input").nth(0).fill("Sara"); p.locator(".wizard input").nth(1).fill("sara@company.example")
        p.locator(".dialog .btn.primary").click(); p.wait_for_selector(".wizard-found", timeout=5000)
    wizard()
    cards = p.locator(".proto-card")
    check(cards.count() == 2 and "on" in cards.first.get_attribute("class") and "IMAP is switched off" in cards.first.inner_text() and p.locator(".found-table").count() == 0, "a work address is offered Microsoft's own way in, and IMAP")
    shot(p, "93-microsoft-365")
    p.locator(".dialog .btn.primary").click(); p.wait_for_selector(".wizard-done", timeout=5000)
    a = p.evaluate("window.__acc"); s = p.evaluate("window.__given('oauth_sign_in')")[-1]
    check((a["kind"], a["inHost"], a["oauthProvider"], s["provider"]) == ("imap", "graph.microsoft.com", "microsoft", "microsoft-mail"), f"it signs in for Microsoft 365: {a['kind'], a['inHost'], s}")
    p.locator(".dialog .btn.primary").click(); p.wait_for_timeout(300)
    wizard()
    p.locator(".proto-card").nth(1).click(); p.evaluate("window.__refuse = 'Outlook did not accept the sign-in.'")
    p.locator(".dialog .btn.primary").click(); p.wait_for_selector(".notice.error", timeout=5000)
    check("If IMAP is switched off" in p.locator(".notice.error").inner_text() and p.evaluate("window.__given('delete_account').length") == 1, "a refused IMAP sign-in points to the other way, and leaves no half account behind")
    p.locator(".proto-card").first.click(); p.locator(".dialog .btn.primary").click(); p.wait_for_selector(".wizard-done", timeout=5000)
    check(p.evaluate("window.__acc.inHost") == "graph.microsoft.com", "from there one click changes to it")
    p.context.close()

    # ---- an account that is Microsoft 365 already
    g = page(browser, url, mock, errors, """(() => { const T = window.__TAURI_INTERNALS__, was = T.invoke; window.__work = { id: 21, name: 'sara@company.example', email: 'sara@company.example', fullName: 'Sara', kind: 'imap', inHost: 'graph.microsoft.com', inPort: 443, inSecurity: 'ssl', outHost: 'graph.microsoft.com', outPort: 443, outSecurity: 'ssl', username: 'sara@company.example', outUsername: '', hasPassword: false, auth: 'oauth2', oauthProvider: 'microsoft', oauthSignedIn: true, checkOnStart: true, checkEvery: 10, leaveOnServer: true, junkEnabled: true, junkMove: true, junkMarkRead: false, sortOrder: 5 };
      let order = null; T.invoke = async (c, a) => { const r = await was(c, a); if (c === 'reorder_accounts') order = a.ids; const put = (l) => { const all = [...l.filter((x) => x.id !== 21), window.__work]; return order ? all.map((x) => ({ ...x, sortOrder: order.indexOf(x.id) })).sort((x, y) => x.sortOrder - y.sortOrder) : all; };
        if (c === 'bootstrap') return { ...r, accounts: put(r.accounts) }; if (c === 'list_accounts') return put(r); return r; }; })();""")
    g.keyboard.press("Control+5"); g.wait_for_timeout(400)
    g.locator(".settings-nav .nav-item", has_text="Accounts").first.click(); g.wait_for_timeout(300)
    lines = lambda: [t.split("\n")[0] for t in g.locator(".account-line b").all_inner_texts()]
    check(lines()[2] == "sara@company.example" and "Microsoft 365" in g.locator(".account-line").nth(2).inner_text(), f"the account says what it is: {lines()}")
    colour = g.evaluate("getComputedStyle(document.querySelectorAll('.account-line .avatar')[2]).backgroundColor")
    g.get_by_label("Move sara@company.example up").click(); g.wait_for_timeout(500)
    g.get_by_label("Move sara@company.example up").click(); g.wait_for_timeout(500)
    check(lines()[0] == "sara@company.example" and g.evaluate("window.__given('reorder_accounts').at(-1).ids")[0] == 21, f"accounts stand in the order you give them: {lines()}")
    check(g.evaluate("getComputedStyle(document.querySelectorAll('.account-line .avatar')[0]).backgroundColor") == colour, "each keeps its colour")
    g.locator(".account-line .account-card").first.click(); g.wait_for_timeout(300)
    tabs = g.locator(".account-tabs button").all_inner_texts()
    g.locator(".account-tabs button", has_text="Server").click(); g.wait_for_timeout(200)
    body = g.locator(".account-page").inner_text()
    check("Sending" not in tabs and "Server name" not in body and "no server to set up" in body, "no server fields where there is no server")
    shot(g, "94-work-account")
    g.locator(".btn", has_text="Add a shared mailbox").click()
    g.locator(".shared-add input").nth(0).fill("info@company.example"); g.locator(".shared-add input").nth(1).fill("Customer support")
    g.locator(".shared-add .btn.primary").click(); g.wait_for_timeout(500)
    check(g.evaluate("window.__given('add_shared_mailbox')") == [{"accountId": 21, "email": "info@company.example", "name": "Customer support"}] and g.locator(".shared-add").count() == 0, "a shared mailbox is added with my own sign-in")
    # people of the organization while a name is typed
    g.keyboard.press("Control+1"); g.wait_for_timeout(300); g.keyboard.press("Control+n"); g.wait_for_selector(".compose-win", timeout=4000)
    to = g.locator(".addr-field input").first; to.fill("cl"); g.wait_for_timeout(600)
    items = g.locator(".ac-item").all_inner_texts()
    check(items == ["Claire Dubois <claire.dubois@company.example>, Finance", "Clément, Paul <paul@company.example>"], f"people of the organization are suggested: {items}")
    to.press("ArrowDown"); to.press("Enter"); g.wait_for_timeout(200)
    check(g.locator(".addr-field .pill:not(.invalid)").count() == 1 and "paul@company.example" in g.locator(".addr-field .pill").first.get_attribute("title"), "a name with a comma stays one person")
    g.context.close()


def bring(browser, url, mock, check, shot, errors):
    files = """window.__nearby = [{ path: 'C:/Users/sara/Documents/Outlook Files/sara.pst', name: 'sara.pst', kind: 'outlook', size: 84000000, folders: [], emails: 0, contacts: 0, events: 0, tasks: 0, notes: 0, error: '' }];
      const none = { folders: [], emails: 0, contacts: 0, events: 0, tasks: 0, notes: 0, error: '' };
      window.__files_in = { 'C:/Users/sara/Documents/Outlook Files/sara.pst': { ...none, path: 'C:/Users/sara/Documents/Outlook Files/sara.pst', name: 'sara', kind: 'outlook', size: 84000000, folders: [['Inbox', 1200], ['Inbox/Travel', 40], ['Junk Email', 300]], emails: 1540, contacts: 86, events: 210, tasks: 3 },
        'C:/a/broken.pst': { ...none, path: 'C:/a/broken.pst', name: 'broken', kind: 'outlook', size: 10, error: 'This is not an Outlook file.' } };
      window.__picked = { files: ['C:/a/broken.pst'] };
      window.__runMove = (paths, choice) => new Promise((ok) => { window.__choice = [paths, choice]; window.__mock.emit('movein-progress', { emails: 600, folders: 1, contacts: 0, events: 0, tasks: 0, notes: 0, known: 0, broken: 0, stopped: false, problems: [] }); window.__finish = () => ok({ emails: 1230, folders: 2, contacts: 0, events: 210, tasks: 3, notes: 0, known: 10, broken: 0, stopped: false, problems: [] }); });"""
    p = page(browser, url, mock, errors, files)
    p.keyboard.press("Control+k"); p.wait_for_timeout(300); p.keyboard.type("Import files"); p.wait_for_timeout(300); p.keyboard.press("Enter")
    p.wait_for_selector(".move-near", timeout=5000)
    check("sara.pst" in p.locator(".move-near").inner_text(), "Outlook's own file on this computer is offered")
    p.locator(".move-near").click(); p.wait_for_selector(".move-file", timeout=4000)
    p.locator(".btn", has_text="Choose files").click(); p.wait_for_timeout(300)
    check(p.locator(".move-file.bad").inner_text().endswith("This is not an Outlook file."), "a file that can't be read says why")
    check("Import 1,839 items" in p.locator(".dialog-footer").inner_text(), f"everything is counted before anything happens: {p.locator('.dialog-footer').inner_text()}")
    p.locator(".link-btn", has_text="Choose from 3 folders").click()
    p.locator(".move-folders label", has_text="Junk Email").locator("input").uncheck()
    p.locator(".move-parts .check, .move-parts label", has_text="Contacts").first.click(); p.wait_for_timeout(200)
    check("Emails (1,240)" in p.locator(".move-parts").inner_text() and "Import 1,453 items" in p.locator(".dialog-footer").inner_text(), f"folders and parts can stay out: {p.locator('.dialog-footer').inner_text()}")
    shot(p, "95-import")
    p.locator(".dialog-footer .btn.primary").click(); p.wait_for_selector(".move-run", timeout=3000); p.wait_for_timeout(300)
    check("600 of 1,453" in p.locator(".move-run").inner_text(), "it shows how far it is")
    paths, choice = p.evaluate("window.__choice")
    check(len(paths) == 1 and choice == {"mail": True, "contacts": False, "calendar": True, "notes": True, "without": ["sara|Junk Email"]}, f"the engine gets the choice: {choice}")
    p.evaluate("window.__finish()"); p.wait_for_selector(".move-done", timeout=3000)
    check("1,230 emails in 2 folders, 210 events, 3 tasks" in p.locator(".move-done").inner_text() and "10 items were in Tamurt already" in p.locator(".move-done").inner_text(), "at the end it says what came in, and what was here already")
    p.context.close()


def waiting(browser, url, mock, check, shot, errors):
    p = page(browser, url, mock, errors)
    p.evaluate("window.__waiting = []")
    p.locator(".card-row").nth(4).click(button="right"); p.wait_for_timeout(300)
    check(p.get_by_text("Remind Me if They Don't Write Again").count() == 1 and p.get_by_text("Remind Me if Nobody Replies").count() == 0, "an email from somebody can wait for their next one")
    p.keyboard.press("Escape")
    # times to offer
    p.keyboard.press("Control+n"); p.wait_for_selector(".compose-win", timeout=4000); p.wait_for_timeout(300)
    p.locator(".compose-win [contenteditable=true]").first.click(); p.keyboard.type("Hi Tom,")
    p.locator(".compose-toolbar button[title='Insert text you write often']").click(); p.wait_for_timeout(250)
    p.get_by_text("Offer times from your calendar...").click(); p.wait_for_selector(".offer-list", timeout=4000); p.wait_for_timeout(300)
    slots = p.locator(".offer-list label, .offer-list .check").all_inner_texts()
    check(len([s for s in slots if s.strip()]) >= 6 and "Thursday 7 January, 11:30 - 12:30" in slots[0], f"the free times go around the events: {slots[:3]}")
    p.locator(".offer-list input").nth(1).uncheck()
    shot(p, "96-offer-times")
    p.locator(".dialog-footer .btn.primary", has_text="Insert 5 times").click(); p.wait_for_timeout(400)
    body = p.locator(".compose-win [contenteditable=true]").first
    check(body.locator("li").count() == 5 and "I'm free at these times (Europe/Zurich time):" in body.inner_text() and "Hi Tom," in body.inner_text(), "they stand in the email as a list")
    p.context.close()


def run(browser, url, mock, check, shot):
    errors = []
    for part in (today, phone, accounts, bring, waiting):
        part(browser, url, mock, check, shot, errors)
    check(not errors, f"no errors in 3.0: {errors[:3]}")
