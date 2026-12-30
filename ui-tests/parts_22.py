"""Interface tests for 2.2: inviting people beside the week, telling them about changes, answers,
finding a time on a phone, a second time zone and birthdays; called from run.py."""

CLOCK = """(() => { const Real = Date, by = new Real(2027, 0, 7, 9, 50).getTime() - Real.now();
window.Date = class extends Real { constructor(...a) { if (a.length) super(...a); else super(Real.now() + by); } static now() { return Real.now() + by; } }; })()"""

SEED = """window.__guestBusy = { 'tom.keller@example.com': [[new Date(2027, 0, 8, 11).getTime(), new Date(2027, 0, 8, 12, 30).getTime()], [new Date(2027, 0, 7, 16).getTime(), new Date(2027, 0, 7, 18).getTime()]], 'elena.rossi@example.com': [[new Date(2027, 0, 8, 11).getTime(), new Date(2027, 0, 8, 12).getTime()], [new Date(2027, 0, 8, 15, 30).getTime(), new Date(2027, 0, 8, 17).getTime()]] };
window.addEventListener('DOMContentLoaded', () => { const I = window.__TAURI_INTERNALS__.invoke, at = (d, h, m = 0) => new Date(2027, 0, d, h, m).getTime();
  I('set_setting', { key: 'cal.zone2', value: 'Africa/Casablanca' }); I('set_setting', { key: 'cal.dayStart', value: 9 });
  (async () => {
    const cal = await I('save_record', { rec: { id: 0, kind: 'calendar', parentId: 0, data: { name: 'test@gmail.com', color: '#1a6fe0', visible: true, sync: { accountId: 1, provider: 'google-calendar' } } } });
    const own = await I('save_record', { rec: { id: 0, kind: 'calendar', parentId: 0, data: { name: 'Personal', color: '#0b7a41', visible: true } } });
    const ev = (parentId, title, d, h, e, more = {}) => I('save_record', { rec: { id: 0, kind: 'event', parentId, data: { title, start: at(d, h), end: at(d, e), allDay: false, repeat: 'none', reminder: null, location: '', description: '', ...more } } });
    for (const d of [4, 6, 8]) await ev(cal, 'Team meeting', d, 9, 10);
    await ev(cal, '1:1 with Tom', 5, 11, 12); await ev(cal, 'Seminar', 7, 11, 12, { location: 'Room 204' }); await ev(cal, 'Design sync', 8, 13, 14); await ev(own, 'Yoga', 6, 18, 19);
    window.__meeting = await ev(cal, 'Release planning', 7, 14, 15, { mine: true, organizer: { name: 'Sara', email: 'test@gmail.com' }, location: 'https://meet.google.com/abc-defg-hij', guests: [{ name: 'Tom Keller', email: 'tom.keller@example.com', status: 'accepted' }, { name: 'Elena Rossi', email: 'elena.rossi@example.com', status: 'accepted' }, { name: 'Omar Saidi', email: 'omar@example.org', status: 'tentative' }, { name: '', email: 'youssef@example.net', status: '' }] });
    window.__guest = await ev(cal, 'Board dinner', 9, 19, 21, { organizer: { name: 'Claire Dubois', email: 'claire@example.org' }, guests: [{ name: 'Test', email: 'test@gmail.com', status: 'accepted' }] });
    const c = (displayName, email, birthday = '') => I('save_record', { rec: { id: 0, kind: 'contact', parentId: 1, data: { displayName, firstName: displayName.split(' ')[0], email, birthday } } });
    await c('Tom Keller', 'tom.keller@example.com'); await c('Elena Rossi', 'elena.rossi@example.com'); window.__nadia = await c('Nadia Haddad', 'nadia@example.org', '1997-01-08'); await c('Youssef Amrani', 'youssef@example.net', '1904-01-06'); await c('Nadia Haddad', 'nadia2@example.org', '1997-01-08');
  })();
});"""


TABLET = "Mozilla/5.0 (Linux; Android 14; SM-X710) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36"


def tablet(browser, url, mock, check, shot):
    """A tablet and a phone on its side: a bar at the side, the list and the email beside each other."""
    errors = []
    p = browser.new_context(viewport={"width": 1280, "height": 800}, has_touch=True, user_agent=TABLET, locale="en-GB", timezone_id="Europe/Zurich").new_page()
    p.on("pageerror", lambda e: errors.append(str(e)[:300]))
    for i in (CLOCK, mock, SEED):
        p.add_init_script(i)
    p.goto(url.replace("n=20000", "n=40"))
    p.wait_for_selector(".card-row", timeout=15000)
    p.wait_for_timeout(700)
    box = lambda sel: p.locator(sel).first.bounding_box()
    wider = lambda: p.evaluate("document.documentElement.scrollWidth - innerWidth")
    check(p.locator(".app.phone-ui.wide").count() == 1 and p.locator(".menubar, .titlebar").count() == 0, "a tablet gets Android's look, not the Windows one")
    rail = box(".m3-navbar")
    check(rail["x"] == 0 and rail["width"] == 92 and rail["height"] == 800, f"the bar stands at the side: {rail}")
    p.locator(".card-row").nth(2).click()
    p.wait_for_timeout(700)
    name = p.locator(".card-row.selected .subject-text").first.inner_text()
    l, e = box(".card-row.selected"), box(".m3-pane")
    check(l["x"] + l["width"] <= e["x"] and name in p.locator(".m3-pane").inner_text(), f"the list stays beside the open email: {name}")
    check(p.locator(".m3-sheet").count() == 0 and p.locator(".m3-pane [title=Back]").count() == 0, "nothing slides over the list, and there is no way back to need")
    shot(p, "80-tablet-mail")
    p.locator(".rail-menu").click()
    p.wait_for_timeout(600)
    check(p.locator(".m3-drawer").count() == 1, "the folders open from the bar")
    check(p.evaluate("window.tamurtBack()") is True, "Android's Back closes them")
    p.wait_for_timeout(500)
    check(p.locator(".m3-drawer").count() == 0 and p.evaluate("window.tamurtBack()") is False, "a second Back is left to Android")
    p.locator(".m3-fab.in-rail").click()
    p.wait_for_selector(".compose-win", timeout=3000)
    c = box(".compose-win")
    check(700 < c["width"] < 900, f"an email is written in the middle of the screen: {c['width']}")
    p.locator(".compose-win .m3-icon").first.click()
    p.wait_for_timeout(500)
    # turning the tablet or folding the phone keeps the email open
    p.set_viewport_size({"width": 390, "height": 844})
    p.wait_for_timeout(700)
    check(p.locator(".app.wide").count() == 0 and name in p.locator(".m3-sheet").inner_text(), "on a narrow screen the same email is still open")
    p.set_viewport_size({"width": 844, "height": 390})
    p.wait_for_timeout(700)
    check(box(".m3-navbar")["width"] == 68 and p.locator(".m3-nav-label").first.is_visible() is False and name in p.locator(".m3-pane").inner_text(), "a phone on its side has a small bar and both panes")
    last = p.locator(".m3-nav-item").last.bounding_box()
    check(last["y"] + last["height"] <= 390 and wider() == 0, f"all five parts fit on it: {last}")
    shot(p, "81-phone-side")
    p.locator(".m3-nav-item", has_text="Calendar").click(force=True)
    p.wait_for_timeout(600)
    check(p.locator(".wv-head .wv-day-head, .wv-head > div").count() >= 7, "the calendar shows the week")
    shot(p, "82-phone-side-week")
    p.set_viewport_size({"width": 1280, "height": 800})
    p.wait_for_timeout(600)
    # the day's tasks beside the week
    p.locator(".dt-add input").fill("Book the guesthouse")
    p.keyboard.press("Enter")
    p.wait_for_selector(".dt-row", timeout=2000)
    t = p.evaluate("window.__TAURI_INTERNALS__.invoke('list_records', { kind: 'task' }).then((l) => l.map((r) => [r.data.title, new Date(r.data.due).getDate()]))")
    check(t == [["Book the guesthouse", 7]], f"a task added beside the week is for that day: {t}")
    shot(p, "83-tablet-week")
    p.locator(".dt-row .m3-icon").click()
    p.wait_for_timeout(400)
    check(p.locator(".dt-row.done").count() == 1, "and it can be ticked off there")
    p.locator(".m3-fab.in-rail").click()
    p.wait_for_selector(".event-panel", timeout=2000)
    check(p.locator(".day-tasks").count() == 0 and p.evaluate("window.tamurtBack()") is True, "a new event opens beside the week; Back closes it")
    p.wait_for_timeout(400)
    check(p.locator(".event-panel").count() == 0 and p.locator(".day-tasks").count() == 1, "then the tasks are back")
    # contacts, notes and settings: two panes too
    p.locator(".rail-menu").click(); p.wait_for_timeout(500); p.locator(".m3-drawer-more .m3-row", has_text="Contacts").click()
    p.locator(".ab-card", has_text="Elena Rossi").click()
    p.wait_for_timeout(500)
    a, d = box("[data-tab=addressbook] .ab-list"), box("[data-tab=addressbook] .ab-detail")
    check(a["x"] + a["width"] <= d["x"] and "elena.rossi@example.com" in p.locator(".ab-detail").inner_text(), "a person opens beside the list of contacts")
    shot(p, "84-tablet-contacts")
    p.locator(".m3-nav-item", has_text="Notes").click()
    p.locator(".m3-fab.in-rail").click()
    p.wait_for_timeout(400)
    p.keyboard.type("Packing list")
    p.wait_for_timeout(700)
    check(p.locator(".note-tile").is_visible() and p.locator(".m3-pane .note-title").is_visible(), "a note is written beside the board")
    shot(p, "85-tablet-notes")
    p.evaluate("window.dispatchEvent(new CustomEvent('noop'))")
    p.locator(".m3-nav-item").first.click()
    p.locator(".m3-me").click()
    p.wait_for_timeout(500)
    p.locator(".m3-acc-row", has_text="Settings").click()
    p.wait_for_timeout(600)
    p.locator(".settings-home .m3-row", has_text="Writing").click()
    p.wait_for_timeout(300)
    check(p.locator(".m3-two-pages .settings-home").is_visible() and "Undo" in p.locator(".m3-two-pages > .settings-main").inner_text(), "a settings page opens beside the list of pages")
    shot(p, "86-tablet-settings")
    check(wider() == 0, "nothing is wider than the tablet")
    # the home screen widgets are offered in Settings
    p.locator(".settings-home .m3-row", has_text="Look and layout").click()
    p.locator(".widget-picks button", has_text="Unread").click()
    p.wait_for_timeout(200)
    check(p.locator(".widget-picks button").count() == 5 and p.evaluate("window.__widgets") == ["unread"], "five widgets can be put on the home screen")
    # shortcuts of the icon and the widgets' buttons (Widgets.kt)
    def go(what):
        p.evaluate("(w) => { window.__go = w; window.dispatchEvent(new Event('focus')); }", what)
        p.wait_for_timeout(900)
    p.set_viewport_size({"width": 390, "height": 844})
    go("search")
    check(p.locator(".mail-tab .m3-pill-search.typing input").is_visible(), "the shortcut Search opens the search")
    go("inbox")
    check(p.locator(".mail-tab .m3-pill-search.typing").count() == 0 and p.locator(".m3-folder-label").first.inner_text() in ("All inboxes", "All Inboxes") and p.locator("[data-tab=mail] .m3-sheet").count() == 0, f"the unread widget opens every Inbox: {p.locator('.m3-folder-label').first.inner_text()}")
    go("event")
    check(p.locator(".dialog.event-edit").count() == 1, "New event opens the editor")
    p.evaluate("window.tamurtBack()")
    p.wait_for_timeout(400)
    go("note")
    check(p.locator(".m3-sheet .note-title").is_visible(), "New note opens an empty note")
    p.evaluate("window.tamurtBack()")
    p.wait_for_timeout(400)
    go("tasks")
    check(p.locator(".tasks-tab").is_visible(), "the tasks line opens the tasks")
    go("write")
    check(p.locator(".compose-win").count() == 1, "Write an email starts one")
    p.context.close()
    check(not errors, f"no errors on the tablet: {errors[:3]}")


def run(browser, url, mock, check, shot):
    errors = []
    tablet(browser, url, mock, check, shot)

    def window(*init, w=1440, h=900, phone=False, more=""):
        ctx = browser.new_context(viewport={"width": w, "height": h}, has_touch=phone, locale="en-GB", timezone_id="Europe/Zurich")
        p = ctx.new_page()
        p.on("pageerror", lambda e: errors.append(str(e)[:300]))
        for i in (CLOCK, mock, *init):
            p.add_init_script(i)
        p.goto(url.replace("n=20000", "n=40") + more)
        p.wait_for_selector(".card-row", timeout=15000)
        p.wait_for_timeout(500)
        return p

    told = "(window.__told || [])"

    # ---- the week: birthdays and a second time zone
    w = window(SEED)
    w.locator("[data-space=calendar]").click()
    w.wait_for_selector(".ev-block", timeout=4000)
    w.wait_for_timeout(500)
    shot(w, "70-week")
    chips = w.locator(".wv-allday .ev-chip").all_inner_texts()
    check([c.strip() for c in chips] == ["Youssef's birthday", "Nadia turns 30"], f"birthdays stand on their day, once for a person in two address books: {chips}")
    z = w.locator(".wv-gutter.two.hours")
    check(z.locator(".hour-label:not(.z2)").nth(14).inner_text() == "14:00" and z.locator(".hour-label.z2").nth(14).inner_text() == "13:00", f"14:00 in Zurich is 13:00 in Casablanca: {z.locator('.hour-label.z2').nth(14).inner_text()}")
    check("Zurich" in w.locator(".wv-head .wv-gutter").inner_text() and "Casablanca" in w.locator(".wv-head .wv-gutter").inner_text(), "both places are named")
    w.locator(".cal-item", has_text="Birthdays").locator("input").click()
    w.wait_for_timeout(200)
    check(w.locator(".wv-allday .ev-chip").count() == 0, "birthdays can be hidden")
    w.locator(".cal-item", has_text="Birthdays").locator("input").click()
    w.wait_for_timeout(200)

    # ---- a new event opens beside the week
    w.locator(".cal-toolbar button", has_text="New Event").click()
    w.wait_for_selector(".event-panel", timeout=2000)
    P = w.locator(".event-panel")
    P.locator(".ev-name-in").fill("Roadmap")
    check(w.locator(".modal-backdrop").count() == 0 and "Roadmap" in w.locator(".ev-draft").inner_text(), "the editor stands beside the week, and the week shows the new event")
    G = P.locator(".guest-add input")
    G.fill("tom")
    w.wait_for_timeout(250)
    check(P.locator(".ac-item").count() == 1, "contacts are suggested")
    G.press("Enter")
    G.fill("elena"); w.wait_for_timeout(250); G.press("Enter")
    G.fill("new.person@example.net"); G.press("Enter")
    G.fill("nonsense"); G.press("Enter")
    w.wait_for_timeout(400)
    rows = P.locator(".guest-row").all_inner_texts()
    check(len(rows) == 3 and "Tom Keller" in rows[0] and "Does not share free times" in rows[2], f"guests are added by name or address, and who doesn't share free times is named: {rows}")
    check(w.locator(".toast", has_text="not an email address").count() == 1, "something else is not a guest")
    busy = [b.strip() for b in w.locator(".ev-busy").all_inner_texts()]
    check("Tom, Elena busy" in busy and "Tom busy" in busy and "Elena busy" in busy, f"their busy times stand in the week: {busy}")
    offers = P.locator(".offers button").all_inner_texts()
    check(offers[:3] == ["Thu 10:00", "Thu 12:00", "Fri 10:00"], f"the next times that suit everybody are offered: {offers}")
    P.locator(".offers button", has_text="Fri 10:00").click()
    check("10:00 to 11:00" in w.locator(".ev-draft").inner_text() and "Free" in P.locator(".guest-row").nth(0).inner_text(), "one click takes a time")
    w.locator(".wv-col").nth(4).locator(".ev-draft").wait_for(timeout=4000)
    # drag it to the day before and back, an hour later: Tom and Elena are busy then
    w.evaluate("() => { window.__drag = []; for (const t of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'dragstart', 'scroll', 'resize']) window.addEventListener(t, (e) => window.__drag.push([t, Math.round(e.clientY || 0), e.target.className || '', document.querySelector('.ev-draft')?.innerText.slice(-14)]), true); }")
    b = w.locator(".ev-draft").bounding_box()
    w.mouse.move(b["x"] + 20, b["y"] + 10); w.mouse.down(); w.mouse.move(b["x"] - 80, b["y"] + 40, steps=4)
    w.locator(".wv-col").nth(3).locator(".ev-draft").wait_for(timeout=4000)
    w.mouse.move(b["x"] + 22, b["y"] + 40, steps=4); w.mouse.move(b["x"] + 22, b["y"] + 58, steps=4); w.mouse.up()
    w.wait_for_timeout(200)
    try:
        w.locator(".ev-draft", has_text="11:00 to 12:00").wait_for(timeout=3000)  # a slow test machine
    except Exception:
        pass
    check("11:00 to 12:00" in w.locator(".ev-draft").inner_text() and "Busy at this time" in P.locator(".guest-row").nth(0).inner_text(), f"dragging it in the week moves it, and says who is busy then: {w.locator('.ev-draft').inner_text()} {P.locator('.guest-row').nth(0).inner_text()}" + ("" if "11:00 to 12:00" in w.locator(".ev-draft").inner_text() else f" from {b}: {w.evaluate('window.__drag')}"))
    P.locator(".offers button", has_text="Fri 10:00").click()
    w.wait_for_timeout(700)
    shot(w, "71-invite")
    main = P.locator(".ep-foot .btn.primary")
    check(main.inner_text().strip() == "Send 3 invitations", f"the button says what will happen: {main.inner_text()}")
    main.click()
    w.wait_for_timeout(500)
    t = w.evaluate(told)
    d = t[0]["rec"]["data"]
    check(len(t) == 1 and t[0]["what"] == "save" and [g["email"] for g in d["guests"]] == ["tom.keller@example.com", "elena.rossi@example.com", "new.person@example.net"] and d["organizer"]["email"] == "test@gmail.com", f"the invitations go out from the calendar's account: {t}")
    check(w.locator(".event-panel").count() == 0 and w.locator(".ev-draft").count() == 0 and w.locator(".toast", has_text="3 invitations sent").count() == 1, "the panel closes and says so")

    # ---- a meeting with answers
    w.locator(".ev-block", has_text="Release planning").click()
    w.wait_for_selector(".event-view .guests", timeout=2000)
    w.wait_for_timeout(400)
    V = w.locator(".event-view")
    txt = V.inner_text()
    check("4 guests, 2 are coming" in txt and "Maybe" in txt and "No answer yet" in txt and "in Casablanca" in txt and "13:00" in txt, f"who is coming, and the time in the second place: {txt}")
    shot(w, "72-answers")
    # an answer comes in while it is open
    w.evaluate("(async () => { const I = window.__TAURI_INTERNALS__.invoke, r = (await I('list_records', { kind: 'event' })).find((x) => x.id === window.__meeting); r.data = { ...r.data, guests: r.data.guests.map((g) => ({ ...g, status: 'accepted' })) }; await I('save_record', { rec: r }); window.__mock.emit('mail-changed', {}); })()")
    w.wait_for_timeout(900)
    check("4 are coming" in V.inner_text(), "an answer shows on the open event")

    # ---- a reminder of mine tells nobody; a new time asks first
    V.locator("button", has_text="Edit").click()
    w.wait_for_selector(".event-panel", timeout=2000)
    check(P.locator(".ep-foot .btn.primary").inner_text().strip() == "Save" and P.locator(".guest-row").count() == 4, "it opens beside the week")
    P.locator("select").last.select_option("60")
    P.locator(".ep-foot .btn.primary").click()
    w.wait_for_timeout(400)
    check(len(w.evaluate(told)) == 1 and w.locator(".event-panel").count() == 0, "changing only my reminder tells nobody")
    w.locator(".ev-block", has_text="Release planning").click()
    w.locator(".event-view button", has_text="Edit").click()
    w.wait_for_selector(".event-panel", timeout=2000)
    P.locator("input[type=datetime-local]").first.fill("2027-01-08T16:00")
    P.locator(".ep-foot .btn.primary").click()
    w.wait_for_selector(".dialog.tell", timeout=2000)
    w.wait_for_timeout(300)
    T = w.locator(".dialog.tell")
    check("Send the new time to 4 guests?" in T.inner_text() and "16:00 to 17:00" in T.inner_text() and "14:00 to 15:00" in T.inner_text(), f"a new time asks before it goes out: {T.inner_text()}")
    shot(w, "73-change")
    T.locator("button", has_text="Back").click()
    w.wait_for_timeout(250)
    check(w.locator(".event-panel").count() == 1 and len(w.evaluate(told)) == 1, "Back goes back to the event, and nothing was sent")
    P.locator(".ep-foot .btn.primary").click()
    T.locator("textarea").fill("The room is taken at two.")
    T.locator("button", has_text="Send the change").click()
    w.wait_for_timeout(500)
    t = w.evaluate(told)
    check(len(t) == 2 and t[1]["words"] == "The room is taken at two." and w.locator(".event-panel").count() == 0, f"the change goes out with the message: {t[1:]}")

    # ---- leaving something unsaved
    w.locator(".cal-toolbar button", has_text="New Event").click()
    P.locator(".ev-name-in").fill("Half done")
    w.locator(".ev-block", has_text="Seminar").click()
    w.locator(".event-view button", has_text="Edit").click()
    w.wait_for_timeout(300)
    check(w.locator(".dialog", has_text="Leave this event?").count() == 1 and P.locator(".ev-name-in").input_value() == "Half done", "another event asks before it replaces an unsaved one")
    w.locator(".dialog-footer button", has_text="Cancel").click()
    w.wait_for_timeout(250)
    P.locator("button[title=Close]").click()
    w.wait_for_timeout(250)

    # ---- calling it off
    w.locator(".ev-block", has_text="Release planning").click()
    w.locator(".event-view button", has_text="Cancel the meeting").click()
    w.wait_for_timeout(300)
    check("Cancel it for all 4 guests?" in T.inner_text() and w.locator(".ev-block", has_text="Release planning").count() == 1, "cancelling asks first")
    T.locator("button", has_text="Cancel the meeting").click()
    w.wait_for_timeout(500)
    t = w.evaluate(told)
    check(t[-1]["what"] == "change" and t[-1]["scope"] == "" and t[-1]["data"] is None and w.locator(".ev-block", has_text="Release planning").count() == 0, f"the meeting is cancelled for everybody: {t[-1]}")

    # ---- somebody else's meeting, and a birthday
    w.locator(".ev-block", has_text="Board dinner").click()
    w.wait_for_timeout(300)
    check("Organizer" in V.inner_text() and "Cancel the meeting" not in V.inner_text(), "somebody else's meeting can't be cancelled for everybody")
    V.locator("button[title=Close]").click()
    w.wait_for_timeout(250)
    w.locator(".ev-chip", has_text="Nadia turns 30").click()
    w.wait_for_timeout(500)
    check("nadia@example.org" in w.locator(".tab-pane.on, [data-tab=addressbook]").last.inner_text(), "a birthday opens the person")
    w.context.close()

    # ---- the window from another part of Tamurt has the guests too, and offline says why it waits
    m = window(SEED, "window.__toldWaits = \"Couldn't reach the calendar\";")
    m.keyboard.press("Control+i")
    m.wait_for_selector(".dialog.event-edit", timeout=3000)
    m.locator(".dialog.event-edit .ev-name-in").fill("Lunch")
    m.locator(".guest-add input").fill("tom.keller@example.com")
    m.locator(".guest-add input").press("Enter")
    m.locator(".dialog-footer .btn.primary").click()
    m.wait_for_timeout(500)
    check(m.locator(".toast", has_text="when Tamurt reaches the calendar").count() == 1, "without a connection it says that the invitation waits")
    m.context.close()

    # ---- dark
    k = window(SEED, more="&theme=dark")
    k.locator("[data-space=calendar]").click()
    k.wait_for_selector(".ev-block", timeout=4000)
    k.locator(".cal-toolbar button", has_text="New Event").click()
    for who in ("tom", "elena"):
        k.locator(".guest-add input").fill(who); k.wait_for_timeout(250); k.locator(".guest-add input").press("Enter")
    k.wait_for_timeout(700)
    shot(k, "74-invite-dark")
    k.context.close()

    # ---- the phone: a page with guests, and finding a time
    f = window(SEED, w=390, h=844, phone=True)
    f.locator(".m3-nav-item", has_text="Calendar").click()
    f.wait_for_selector(".ev-block", timeout=4000)
    f.locator(".m3-fab").last.click()
    f.wait_for_selector(".dialog.event-edit", timeout=3000)
    f.locator(".ev-name-in").fill("Roadmap")
    for who in ("tom", "elena", "youssef"):
        f.locator(".guest-add input").fill(who); f.wait_for_timeout(300); f.locator(".guest-add input").press("Enter")
    f.wait_for_timeout(500)
    f.locator(".find-time").scroll_into_view_if_needed()
    f.wait_for_timeout(300)
    shot(f, "75-phone-guests")
    f.locator(".find-time").click()
    f.wait_for_selector(".ft-item", timeout=2000)
    f.wait_for_timeout(500)
    shot(f, "76-phone-times")
    heads = f.locator(".ft-list h3").all_inner_texts()
    check(heads[0] == "Thursday 7 January" and f.locator(".ft-item").count() == 8 and "Youssef Amrani does not share free times" in f.locator(".ft-list").inner_text(), f"free times stand by day, and who doesn't share theirs is named: {heads}")
    f.locator(".m3-chip", has_text="2 hours").click()
    f.wait_for_timeout(250)
    f.locator(".ft-item").nth(1).click()
    want = f.locator(".ft-item").nth(1).locator("b").inner_text()
    f.locator(".dialog-footer .btn").click()
    f.wait_for_timeout(400)
    got = f.locator("input[type=datetime-local]").first.input_value()
    check(want.split(" to ")[0] in got and f.locator(".guest-row").count() == 3 and f.locator(".ev-name-in").input_value() == "Roadmap", f"the chosen time is taken over, and nothing typed is lost: {want}, {got}")
    over = f.evaluate("[...document.querySelectorAll('.dialog.event-edit *')].filter((e) => e.getBoundingClientRect().right > 391).length")
    check(over == 0, f"nothing is wider than the phone ({over})")
    f.locator(".dialog-footer .btn.primary").click()
    f.wait_for_timeout(500)
    check(len(f.evaluate(told)) == 1 and f.locator(".dialog").count() == 0, "the invitations go out from the phone")
    f.locator(".ev-block", has_text="Release planning").click()
    f.wait_for_timeout(600)
    shot(f, "77-phone-answers")
    f.context.close()
    check(not errors, f"no errors in the 2.2 meetings: {errors[:3]}")
