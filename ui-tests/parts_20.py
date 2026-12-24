"""Interface tests for 2.0 (what the inspection of 1.9 found); called from run.py."""

EVENTS = """window.addEventListener('load', () => { const I = window.__TAURI_INTERNALS__.invoke, H = 36e5, D = 24 * H; const t = new Date(); t.setHours(0, 0, 0, 0); const T = t.getTime();
  const add = (d) => I('save_record', { rec: { id: 0, kind: 'event', parentId: 1, data: { allDay: false, repeat: 'none', reminder: 15, location: '', description: '', ...d } } });
  add({ title: 'Group call', start: T + 13 * H, end: T + 14 * H, repeat: 'weekly', location: 'Zoom', description: 'https://uni.zoom.us/j/662?pwd=a.1\\n\\nNotes: https://x.org/notes.' });
  add({ title: 'Hotel stay', start: T + D + 15 * H, end: T + 3 * D + 10 * H }); });"""


def run(browser, url, mock, check, shot):
    errors = []

    def window(*init, w=1300, h=860, n=60):
        p = browser.new_page(viewport={"width": w, "height": h})
        p.on("pageerror", lambda e: errors.append(str(e)[:300]))
        p.add_init_script(mock)
        for i in init:
            p.add_init_script(i)
        p.goto(url.replace("n=20000", f"n={n}"))
        p.wait_for_selector(".card-row", timeout=15000)
        p.wait_for_timeout(400)
        return p

    # ---- an event is read first; its links work, and Join opens the meeting
    w = window(EVENTS)
    w.keyboard.press("Control+3")
    w.wait_for_timeout(300)
    w.locator(".seg button", has_text="Agenda").click()
    w.wait_for_timeout(400)
    times = w.locator(".ag-event", has_text="Hotel stay").locator(".ag-time").all_inner_texts()
    check(len(times) == 3 and times[1] == "All day" and times[2].startswith("until") and "10:00" in times[2], f"an event over several days shows its start, then all day, then its end: {times}")
    w.locator(".ag-event", has_text="Group call").first.click()
    w.wait_for_selector(".event-view", timeout=3000)
    shot(w, "50-event")
    w.locator(".event-view .text-link", has_text="x.org/notes").click()
    w.locator(".event-view button", has_text="Join").click()
    check(w.evaluate("window.__opened") == ["https://x.org/notes", "https://uni.zoom.us/j/662?pwd=a.1"], f"links in an event open, without the full stop, and so does the meeting: {w.evaluate('window.__opened')}")
    w.locator(".event-view .dialog-footer button", has_text="Edit").click()
    w.wait_for_selector(".dialog input", timeout=3000)
    gap = w.evaluate("(() => { const f = [...document.querySelectorAll('.dialog .plain-set > .field')].map((e) => e.getBoundingClientRect()); return f[1].top - f[0].bottom; })()")
    check(gap >= 8, f"the fields of the event window have space between them ({gap} px)")
    w.keyboard.press("Escape")

    # ---- reminders: the engine says what is due; the window answers it
    w.evaluate("window.__reminders = [{ key: 'a', title: 'Group call', start: Date.now() + 9e5, end: Date.now() + 45e5, allDay: false, location: 'Zoom', join: 'https://uni.zoom.us/j/662' }]; window.__mock.emit('reminders', 1)")
    w.wait_for_selector(".alarm-row", timeout=3000)
    shot(w, "51-reminder")
    w.locator(".alarm-row button", has_text="Snooze").click()
    w.locator(".menu-item", has_text="15 minutes").click()
    w.wait_for_timeout(300)
    keys, until = w.evaluate("window.__answered.pop()")
    check(keys == ["a"] and 14 * 60_000 < until - w.evaluate("Date.now()") <= 15 * 60_000 and w.locator(".alarm-row").count() == 0, "a reminder can wait 15 minutes")
    w.evaluate("window.__reminders = [{ key: 'b', title: 'Lab', start: Date.now(), end: Date.now() + 36e5, allDay: false, location: '', join: '' }]; window.__mock.emit('reminders', 1)")
    w.wait_for_selector(".alarm-row", timeout=3000)
    w.evaluate("window.__reminders = []; window.__mock.emit('reminders', 0)")
    w.wait_for_selector(".alarm-row", state="detached", timeout=3000)
    check(True, "a reminder answered in its Windows notification leaves the window too")

    # ---- tasks: Enter saves, Undo brings a deleted one back
    w.keyboard.press("Control+4")
    w.wait_for_timeout(300)
    w.locator(".cal-toolbar .btn:visible", has_text="New Task").first.click()
    w.locator(".dialog input").first.fill("Pack the bags")
    w.keyboard.press("Enter")
    w.wait_for_selector(".dialog", state="detached", timeout=3000)
    w.locator(".task-row", has_text="Pack the bags").click(button="right")
    w.locator(".menu-item", has_text="Delete").click()
    w.wait_for_timeout(300)
    gone = w.locator(".task-row", has_text="Pack the bags").count()
    w.locator(".toast button", has_text="Undo").first.click()
    w.wait_for_timeout(500)
    check(gone == 0 and w.locator(".task-row", has_text="Pack the bags").count() == 1, "Enter saves a task, and Undo brings a deleted one back")

    # ---- closing a tab goes back to where it was opened
    w.keyboard.press("Control+1")
    w.wait_for_timeout(300)
    w.locator(".card-row").nth(1).dblclick()
    w.wait_for_selector(".tab.active .tab-close", timeout=3000)
    w.keyboard.press("Control+w")
    w.wait_for_timeout(300)
    check(w.locator(".space-btn.on").get_attribute("data-space") == "mail" and w.locator(".mail-tab").first.is_visible(), "closing an email's tab leads back to Mail")

    # ---- an answer starts in the text
    w.locator(".card-row").nth(1).click()
    w.keyboard.press("Control+r")
    w.wait_for_selector(".compose-editor", timeout=3000)
    w.wait_for_timeout(250)
    w.keyboard.type("Thank you")
    first = w.locator(".compose-editor > *").first.inner_text()
    check(first == "Thank you", f"a reply can be typed at once, above the quoted email: {first!r}")
    w.close()

    # ---- the folder list ends above the bar with Mail, Calendar, Contacts and Tasks
    s = window(h=430)
    low = s.evaluate("[document.querySelector('.folder-tree').getBoundingClientRect().bottom, document.querySelector('.spaces').getBoundingClientRect().top]")
    check(low[0] <= low[1], f"the folders don't run behind the bar: {low}")
    s.keyboard.press("Control+k")
    s.locator(".cp-input input").fill("filters")
    s.wait_for_timeout(300)
    check(s.locator(".cp-item", has_text="Rules").count() == 1, "the command palette finds the rules as filters")
    s.close()

    # ---- links and direction inside an email
    html = "<p>See https://tamurt.app/privacy.html. <a href='https://www.google.com/url?q=https://tamurt.app/&sa=D'>https://tamurt.app/</a></p>"
    m = window(f"window.__html = {html!r}")
    m.locator(".card-row").first.click()
    m.wait_for_timeout(900)
    frame = m.locator(".msg-pane iframe").first.content_frame
    check(frame.locator("a[href='https://tamurt.app/privacy.html']").count() == 1, "an address written without a link can be clicked")
    check(m.locator(".notice.warn").count() == 0, "a link that Gmail wrapped in its own address isn't called a scam")
    m.close()
    m = window("window.__html = '<p>مرحبا، هذا اختبار</p>'")
    m.locator(".card-row").first.click()
    m.wait_for_timeout(900)
    check(m.locator(".msg-pane iframe").first.content_frame.locator("body[dir=rtl]").count() == 1, "an Arabic email without a direction runs from right to left")
    m.close()

    # ---- the phone
    ph = window(EVENTS, w=390, h=844)
    back = lambda: ph.evaluate("window.tamurtBack()")
    check(back() is False, "Back with nothing open is left to Android")
    ph.locator(".card-row").first.click()
    ph.wait_for_timeout(500)
    ph.locator(".m3-sheet button[title=More]").click()
    ph.wait_for_selector(".menu-sheet", timeout=3000)
    ph.wait_for_timeout(350)
    small = ph.evaluate("Math.min(...[...document.querySelectorAll('.menu-sheet .menu-item')].map((e) => e.getBoundingClientRect().height))")
    check(small >= 48 and ph.locator(".menu-sheet", has_text="Ctrl").count() == 0, f"menus come from the bottom with rows a finger can hit ({small} px)")
    ph.locator(".menu-sheet .menu-item", has_text="Snooze").click()
    ph.wait_for_timeout(400)
    check(ph.locator(".menu-sheet .menu-item", has_text="Tomorrow").count() == 1 and not ph.evaluate("window.__mock.msgs.some((m) => m.snoozeUntil > 0)"), "one tap on Snooze shows the times and snoozes nothing yet")
    shot(ph, "52-phone-menu")
    steps = [back() and ph.wait_for_timeout(300) is None and ph.locator(".menu-sheet .menu-item", has_text="Junk").count() == 1]
    back(); ph.wait_for_timeout(400)
    steps.append(ph.locator(".menu-sheet").count() == 0 and ph.locator(".m3-sheet").count() == 1)
    back(); ph.wait_for_timeout(500)
    steps.append(ph.locator(".m3-sheet").count() == 0)
    check(all(steps), f"Back closes the times, the menu and then the email: {steps}")
    row = ph.locator(".swipe-fg").first.bounding_box()
    ph.mouse.move(row["x"] + 100, row["y"] + 30); ph.mouse.down(); ph.wait_for_timeout(700)
    ph.locator(".card-row").first.dispatch_event("contextmenu")
    ph.mouse.up(); ph.wait_for_timeout(400)
    check(ph.locator(".m3-pickbar").count() == 1 and ph.locator(".menu-sheet, .menu").count() == 0, "holding an email only picks it")
    back()
    try: ph.wait_for_selector(".m3-pickbar", state="detached", timeout=4000)
    except Exception: pass
    check(ph.locator(".m3-pickbar").count() == 0, "Back ends picking")
    ph.locator(".card-row").first.click(); ph.wait_for_timeout(500)
    ph.locator(".m3-reply.main").click()
    ph.wait_for_selector(".compose-editor", timeout=3000); ph.wait_for_timeout(500)
    ph.keyboard.type("Hi")
    check(ph.locator(".compose-win .format-bar .fmt-btn").first.is_visible(), "writing on the phone has formatting buttons")
    shot(ph, "53-phone-write")
    back(); ph.wait_for_timeout(300)
    asked = ph.locator(".compose-confirm").count()
    back(); ph.wait_for_timeout(300)
    check(asked == 1 and ph.locator(".compose-confirm").count() == 0 and ph.locator(".compose-win").count() == 1, "Back while writing asks first, and Back again keeps writing")
    ph.locator(".compose-win button[title=Close]").click()
    ph.locator(".compose-confirm button", has_text="Don't Save").click(); ph.wait_for_timeout(400)
    back(); ph.wait_for_timeout(500)
    ph.evaluate("(async () => { await window.__TAURI_INTERNALS__.invoke('snooze', { ids: [window.__mock.msgs[0].id], until: Date.now() + 9e6 }); })()")
    ph.locator("button[title=Folders]").click(); ph.wait_for_timeout(400)
    ph.locator(".m3-drawer .folder-row, .m3-drawer .view-row", has_text="Snoozed").first.click(); ph.wait_for_timeout(500)
    name = ph.locator(".snoozed-row b").first
    check(name.is_visible() and name.bounding_box()["width"] > 60, "the Snoozed list says who the email is from")
    back(); ph.wait_for_timeout(400)
    check(ph.locator(".mail-tab.phone .card-row").first.is_visible() and ph.locator(".m3-drawer").count() == 0, "Back from there shows the mail, with the side panel closed")
    ph.locator("button[title=Folders]").click(); ph.wait_for_timeout(400)
    ph.locator(".m3-drawer .folder-row, .m3-drawer .view-row", has_text="Files").first.click(); ph.wait_for_timeout(500)
    cut = ph.evaluate("(() => { const b = document.querySelector('.file-row b'); return b.scrollWidth - b.clientWidth; })()")
    check(cut <= 0, "file names have room on the phone")
    shot(ph, "54-phone-files")
    ph.locator(".m3-nav-item", has_text="Calendar").click(); ph.wait_for_timeout(400)
    ph.locator(".m3-month").click(); ph.wait_for_timeout(500)
    shot(ph, "55-phone-month")
    lines = ph.evaluate("[...document.querySelectorAll('.mv-head div')].map((h, i) => { const c = document.querySelectorAll('.mv-cell')[i].getBoundingClientRect(), r = h.getBoundingClientRect(); return Math.abs(c.left - r.left); })")
    check(max(lines) < 2 and ph.locator(".mv-cell .ev-chip", has_text="Group call").count() >= 1 and ph.locator(".mv-cell .ev-time").count() == 0, f"the month shows titles, under the right weekdays: {lines}")
    ph.close()
    check(not errors, f"no page errors in the 2.0 parts {errors[:2]}")
