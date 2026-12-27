"""Interface tests for 2.1: notes on Windows (a list and the page) and on a phone (a board), the
quick note, links both ways, and the survey that is asked once; called from run.py."""

ROOM = "<svg xmlns='http://www.w3.org/2000/svg' width='600' height='450' viewBox='0 0 300 225'><rect width='300' height='225' fill='#f1f5f4'/><g fill='none' stroke='#1d2330' stroke-width='3'><path d='M40 30h220v150H120M40 30v150h34'/></g><g fill='#fff' stroke='#13695e' stroke-width='2'><rect x='52' y='42' width='62' height='78' rx='5'/><rect x='150' y='44' width='80' height='32' rx='4'/><rect x='222' y='104' width='28' height='64' rx='4'/></g></svg>"

SEED = """window.__tags = [['Home', '#1f6feb'], ['Work', '#c2410c'], ['Travel', '#7a3fc4'], ['Recipes', '#2e8b57']].map(([name, color], i) => ({ id: 900 + i, kind: 'tag', parentId: 0, data: { key: name.toLowerCase(), name, color, order: i } }));
window.addEventListener('DOMContentLoaded', () => { const I = window.__TAURI_INTERNALS__.invoke, H = 36e5, D = 24 * H, T = Date.now(); window.__seeding = true;
  const c = (l) => '<ul class="pw-check">' + l.map(([t, d]) => `<li${d ? ' class="pw-done"' : ''}>${t}</li>`).join('') + '</ul>';
  const fri = new Date(T + 2 * D); fri.setHours(9, 0, 0, 0);
  const put = (sid, title, html, ago, more = {}) => I('note_save', { base: 0, note: { sid, title, html, text: html.replace(/<li[^>]*>|<div>|<h3>/g, '\\n').replace(/<[^>]*>/g, '').trim(), tags: [], pinned: false, links: [], remind: null, deleted: null, created: T - ago, updated: T - ago, ...more } });
  I('note_pic_add', { dataB64: '' }).then((h) => { window.__TAURI_INTERNALS__.invoke; window.__room = h;
  put('moving', 'Moving in', `<div>Bring the contract and one photo. The office closes at 16:00, so take the earlier train.</div><h3>Before Monday</h3>${c([['Sign the contract', 1], ['Pay the deposit', 1], ['Pack the kitchen box'], ['Ask Sofia for the van'], ['Tell the bank the new address']])}<h3>The room</h3><img data-pic="${h}" alt="Picture">`, 1 * H, { pinned: true, tags: ['home'], remind: fri.getTime(), links: [{ kind: 'mail', id: '<m4@x>', title: 'Your room is ready' }, { kind: 'event', id: 'keys', title: 'Pick up the keys', start: fri.getTime() + 3 * D + 5 * H }] });
  put('agenda', 'Agenda for Monday', '<div>Budget first, then the two new members. Ask who can take the summer trip this year.</div>', 26 * H, { pinned: true, tags: ['work'] });
  put('atlas', 'Trip to the Atlas', '<div>Two nights in the lodge. It is cold after sunset, even in May.</div>' + c([['Warm clothes'], ['The early bus, 06:30'], ['Cash for the guide']]), 2 * D, { tags: ['travel'], links: [1, 2, 3].map((n) => ({ kind: 'mail', id: `<m${20 + n}@x>`, title: 'Lodge' })) });
  put('harira', 'Harira, the way Leila makes it', '<div>Soak the chickpeas the evening before. Tomatoes, celery, coriander, a spoon of flour at the end. Lemon on the table, never in the pot.</div>', 3 * D, { tags: ['recipes'] });
  put('karim', 'Call with Karim', '<div>He sends the photos until Sunday.</div>', 4 * D, { links: [{ kind: 'mail', id: '<m5@x>', title: 'Photos' }] });
  put('books', 'Books to return', '<div>City library.</div>' + c([['The one about bridges'], ['The atlas']]), 12 * D, { tags: ['home'] });
  put('dentist', 'Questions for the dentist', '<div>Is the left one urgent? What does the insurance pay?</div>', 15 * D);
  put('gifts', 'Gift ideas', '<div>Tea glasses for Nadia, a warm scarf for Tomas, the record that Youssef played all summer.</div>', 40 * D, { tags: ['home'] }).then(() => { window.__seeding = false; }); });
});"""


def run(browser, url, mock, check, shot):
    errors = []
    import base64
    pic = "data:image/svg+xml;base64," + base64.b64encode(ROOM.encode()).decode()
    mk = mock.replace('note_pic: ({ hash }) => pics.get(hash) || null', 'note_pic: ({ hash }) => (window.__room === hash ? "' + pic + '" : pics.get(hash) || null)')

    def window(*init, w=1440, h=900, n=60, wait=".card-row", more="", phone=False):
        ctx = browser.new_context(viewport={"width": w, "height": h}, has_touch=phone, locale="en-GB")
        p = ctx.new_page()
        p.on("pageerror", lambda e: errors.append(str(e)[:300]))
        p.add_init_script(mk)
        for i in init:
            p.add_init_script(i)
        p.goto(url.replace("n=20000", f"n={n}") + more)
        p.wait_for_selector(wait, timeout=15000)
        p.wait_for_timeout(400)
        return p

    pages = "[...window.__pages.values()]"

    # ---- Windows: the list, and the note beside it
    w = window(SEED)
    w.locator("[data-space=notes]").click()
    w.wait_for_selector(".note-row", timeout=3000)
    w.wait_for_timeout(500)
    shot(w, "60-notes")
    heads = w.locator(".note-rows .ol-group").all_inner_texts()
    check(w.locator(".note-row").count() == 8 and heads[0] == "Pinned" and heads[-1] == "Earlier", f"the notes stand in groups, pinned ones first: {heads}")
    check(w.locator(".note-title").input_value() == "Moving in" and w.locator(".note-body li").count() == 5 and w.locator(".note-link").count() == 2, "the first note is open beside the list, with its checklist and links")
    check(w.evaluate("document.querySelector('.note-body img').src.startsWith('data:')"), "its picture is shown")
    check(w.locator(".tabs .tab", has_text="Notes").count() == 0, "Notes is a place of its own, not a tab")

    # ---- writing: it saves by itself, and only what a note may hold
    w.locator(".note-new").click()
    w.keyboard.type("Shopping")
    w.keyboard.press("Enter")
    w.keyboard.type("For the weekend")
    w.keyboard.press("Enter")
    w.keyboard.type("[] Bread")
    w.keyboard.press("Enter")
    w.keyboard.type("Olives")
    w.wait_for_timeout(1100)
    n = w.evaluate(f"{pages}.find((n) => n.title === 'Shopping')")
    check(n and n["html"] == '<div>For the weekend</div><ul class="pw-check"><li>Bread</li><li>Olives</li></ul>' and n["text"] == "For the weekend\nBread\nOlives", f"a new note saves by itself, and [] starts a checklist: {n and n['html']}")
    check(w.locator(".note-row.on b").inner_text() == "Shopping" and w.locator(".note-state").inner_text() == "Saved", "it stands in the list at once")
    box = w.locator(".note-body li").first.bounding_box()
    w.mouse.click(box["x"] + 9, box["y"] + 14)
    w.wait_for_timeout(1000)
    check(w.evaluate(f"{pages}.find((n) => n.title === 'Shopping').html").count("pw-done") == 1, "a click on the box ticks the point off")
    w.locator(".note-body li").nth(1).click(position={"x": 60, "y": 12})
    w.keyboard.press("End"); w.keyboard.press("Enter"); w.keyboard.press("Enter")
    w.evaluate("""(() => { const d = new DataTransfer(); d.setData('text/html', '<h1 style="color:red">Offer</h1><p onclick="x()">Now <span style="font-size:90px">cheap</span></p><script>window.__bad = 1</script><img src="https://t.example.org/x.png"><a href="javascript:alert(1)">no</a>'); document.activeElement.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); })()""")
    w.wait_for_timeout(1000)
    h = w.evaluate(f"{pages}.find((n) => n.title === 'Shopping').html")
    check("Offer" in h and "cheap" in h and not any(x in h for x in ("style", "script", "onclick", "example.org", "javascript")), f"pasted text comes without its colours, trackers and scripts: {h}")
    w.locator(".note-bar [aria-label=Bold]").click()
    w.keyboard.type("Loud")
    w.wait_for_timeout(1000)
    check(re_bold(w.evaluate(f"{pages}.find((n) => n.title === 'Shopping').html")), "Bold works from the bar")

    # ---- another device changed it: shown at once, and never written over
    w.evaluate("""(() => { const n = window.__pages.get('atlas'); window.__pages.set('atlas', { ...n, title: 'Atlas in May', rev: n.rev + 5 }); window.__mock.emit('settings-synced', true); })()""")
    w.locator(".note-row[data-sid=atlas]").click()
    w.wait_for_timeout(700)
    check(w.locator(".note-title").input_value() == "Atlas in May", "a change from another device is there")
    w.evaluate("""(() => { const n = window.__pages.get('atlas'); window.__pages.set('atlas', { ...n, html: '<div>From the phone</div>', text: 'From the phone', rev: n.rev + 5 }); window.__mock.emit('settings-synced', true); })()""")
    w.wait_for_timeout(800)
    check("From the phone" in w.locator(".note-body").inner_text(), "also in the note that is open")
    w.locator(".note-body").click()
    w.keyboard.type("Mine ")
    w.evaluate("""(() => { const n = window.__pages.get('atlas'); window.__pages.set('atlas', { ...n, html: '<div>Theirs</div>', text: 'Theirs', rev: n.rev + 5 }); })()""")
    w.wait_for_timeout(1300)
    kept = w.evaluate(f"{pages}.filter((n) => n.title.startsWith('Atlas')).map((n) => n.text)")
    check(any("Mine" in x for x in kept) and "Theirs" in kept, f"when both wrote, both are kept: {kept}")

    # ---- pin while writing is no clash with oneself
    w.locator(".note-row", has_text="Gift ideas").click()
    w.locator(".note-body").click()
    w.keyboard.type("one1")
    w.locator(".note-bar [aria-label='Pin to the top']").click()
    w.locator(".note-body").click()
    w.keyboard.type("two2")
    w.wait_for_timeout(1300)
    g = w.evaluate(f"{pages}.filter((n) => n.title.startsWith('Gift')).map((n) => [n.title, n.pinned, n.html.includes('one1') && n.html.includes('two2')])")
    check(g == [["Gift ideas", True, True]], f"pinning a note while writing keeps one note with all of it: {g}")

    # ---- tags, reminder, delete with Undo
    w.locator(".note-tag", has_text="Home").click()
    w.locator(".menu-item", has_text="Travel").click()
    w.wait_for_timeout(300)
    w.locator(".note-nav", has_text="Travel").click()
    w.wait_for_timeout(300)
    check(sorted(w.locator(".note-row b").all_inner_texts())[-1] == "Gift ideas", "a note gets a tag, and the tag shows its notes")
    w.locator(".note-nav", has_text="All notes").click()
    w.locator(".note-row", has_text="Books to return").click()
    w.locator(".note-bar .act.words", has_text="Remind me").click()
    w.locator(".menu-item", has_text="Tomorrow").click()
    w.wait_for_timeout(400)
    check(w.locator(".note-bar .act.main", has_text="Tomorrow, 08:00").count() == 1 and w.evaluate("window.__pages.get('books').remind > Date.now()"), "a note can remind you on a day")
    w.locator(".note-row", has_text="Books to return").focus()
    w.keyboard.press("Delete")
    w.wait_for_timeout(400)
    check(w.locator(".note-row", has_text="Books to return").count() == 0, "Delete takes a note out of the list")
    w.locator(".toast .link-btn", has_text="Undo").click()
    w.wait_for_timeout(400)
    check(w.locator(".note-row", has_text="Books to return").count() == 1, "Undo brings it back")

    # ---- its menu: tasks, an email, a file
    w.locator(".note-row", has_text="Moving in").click()
    w.locator(".note-bar [aria-label=More]").click()
    shot(w, "61-notes-menu")
    w.locator(".menu-item", has_text="Make tasks of the 3 open points").click()
    w.wait_for_timeout(500)
    check(w.evaluate("window.__TAURI_INTERNALS__.invoke('list_records', { kind: 'task' }).then((l) => l.map((t) => t.data.title))") == ["Pack the kitchen box", "Ask Sofia for the van", "Tell the bank the new address"] and w.locator(".note-link").count() == 5, "the open points become tasks, linked to the note")
    w.locator(".note-bar [aria-label=More]").click()
    w.locator(".menu-item", has_text="Save as a text file").click()
    w.wait_for_timeout(300)
    f = w.evaluate("window.__textFile")
    check(f and f["name"] == "Moving in.md" and "## Before Monday\n\n- [x] Sign the contract" in f["content"] and "- [ ] Pack the kitchen box" in f["content"], f"as a text file, headings and points stay readable: {f}")
    w.locator(".note-link button", has_text="Your room is ready").click()
    w.wait_for_selector(".message-tab .note-card", timeout=4000)
    check("Moving in" in w.locator(".message-tab .note-card").inner_text(), "the link opens the email, and the email shows the note")
    w.locator(".message-tab .note-card [aria-label='Open in Notes']").click()
    w.wait_for_timeout(400)
    check(w.locator(".note-title").input_value() == "Moving in", "and from there back to the note")

    # ---- found by the search on top, and linked from an event
    w.locator(".global-search input").fill("chickpeas leila")
    w.wait_for_selector(".gs-item", timeout=3000)
    w.locator(".gs-item", has_text="Harira").click()
    w.wait_for_timeout(500)
    check(w.locator(".note-title").input_value().startswith("Harira"), "the search on top finds notes too")
    w.locator(".note-bar [aria-label^='Link to an email']").click()
    w.wait_for_selector(".link-list button", timeout=3000)
    w.locator(".dialog .note-find input").fill("number 7")
    w.wait_for_timeout(500)
    shot(w, "62-notes-link")
    w.locator(".link-list button").first.click()
    w.wait_for_timeout(400)
    check(w.locator(".note-link", has_text="Message number 7").count() == 1, "a note can be linked to an email that is found by its words")
    check(w.evaluate("(() => { const a = document.querySelector('.note-sheet'); return a.scrollWidth <= a.clientWidth + 1; })()"), "nothing sticks out")

    # ---- a dark theme
    d = window(SEED, more="&theme=dark")
    d.locator("[data-space=notes]").click()
    d.wait_for_timeout(700)
    shot(d, "63-notes-dark")

    # ---- what is written is readable in the dark theme too
    for phone in (False, True):
        e = window(w=412 if phone else 1200, h=860, phone=phone, more="&theme=dark")
        (e.locator(".m3-fab") if phone else e.locator(".btn", has_text="New message")).first.click()
        e.wait_for_timeout(900)
        e.locator(".compose-editor").first.click(position={"x": 20, "y": 12})
        e.keyboard.type("Hello")
        ink = e.evaluate("""(() => { const p = document.querySelector('.compose-editor'); const c = getComputedStyle(p.querySelector('p, div') || p).color.match(/[\\d.]+/g).map(Number); return (c[0] + c[1] + c[2]) / 3; })()""")
        check(ink > 170, f"writing in the dark theme is light on dark ({'phone' if phone else 'PC'}, {ink})")
        e.close()

    # ---- the small window from the tray
    q = window("window.__ownWhat = { kind: 'note' };", w=420, h=360, wait=".quick-note", more="&own=own-1")
    q.locator("textarea").fill("Ask the landlord about the bicycle room\nTomas knows a good plumber")
    shot(q, "64-quick-note")
    q.keyboard.press("Control+Enter")
    q.wait_for_timeout(400)
    one = q.evaluate(pages)
    check(len(one) == 1 and one[0]["title"] == "Ask the landlord about the bicycle room" and one[0]["html"] == "<div>Tomas knows a good plumber</div>" and q.evaluate("window.__closed") is True, f"the quick note is saved and its window closes: {one}")

    # ---- phone: the board
    m = window(SEED, w=390, h=844, phone=True)
    m.locator(".m3-nav-item", has_text="Notes").click()
    m.wait_for_selector(".note-tile", timeout=3000)
    m.wait_for_timeout(600)
    shot(m, "65-phone-notes")
    check(m.locator(".note-colm").count() == 2 and m.locator(".note-tile").count() == 8, "on a phone the notes are cards in two columns")
    m.locator(".m3-chip", has_text="Home").click()
    settle(m, 3)
    check(m.locator(".note-tile").count() == 3, "a tag shows only its notes")
    m.locator(".m3-chip", has_text="All").first.click()
    m.wait_for_timeout(300)
    m.locator(".note-tile", has_text="Moving in").click()
    m.wait_for_selector(".note-page.on-phone", timeout=3000)
    m.wait_for_timeout(600)
    shot(m, "66-phone-note")
    check(m.locator(".note-ring").count() == 1 and m.locator(".note-tools button").count() == 6, "an open note has its reminder, its links and the tools below")
    li = m.locator(".note-body li", has_text="Pack the kitchen").bounding_box()
    m.touchscreen.tap(li["x"] + 10, li["y"] + li["height"] / 2)
    m.wait_for_timeout(1000)
    check(m.evaluate("window.__pages.get('moving').html").count("pw-done") == 3, "a tap ticks a point off")
    m.evaluate("window.tamurtBack()")
    m.wait_for_timeout(600)
    check(m.locator(".note-page").count() == 0 and m.locator(".note-tile").count() == 8, "Back closes the note, not Tamurt")
    m.locator(".notes-tab .m3-fab").click()
    m.wait_for_timeout(600)
    m.evaluate("window.tamurtBack()")
    m.wait_for_timeout(500)
    check(m.evaluate("window.__pages.size") == 8, "a new note with nothing in it is not kept")
    m.locator(".m3-headrow input").fill("chickpeas")
    settle(m, 1)
    check(m.locator(".note-tile").count() == 1, "the search finds words inside notes")
    # Share > Note in Tamurt
    s = window("window.__share = { to: [], subject: 'Good bakery', text: 'https://bakery.example.org/bern', files: [], skipped: [], note: true };", mk_share(), w=390, h=844, phone=True, wait=".note-page")
    s.wait_for_timeout(500)
    check(s.evaluate(pages)[0]["html"] == '<div><a href="https://bakery.example.org/bern">https://bakery.example.org/bern</a></div>' and s.locator(".note-title").input_value() == "Good bakery", f"what is shared to a note becomes one and opens: {s.evaluate(pages)}")

    # ---- the survey: once, in a quiet moment
    late = "window.__quiet = 60; window.__TAMURT_SINCE = 1;"
    set7 = "window.addEventListener('DOMContentLoaded', () => { window.__TAURI_INTERNALS__.invoke('set_setting', { key: 'app.since', value: Date.now() - 8 * 864e5 }); });"
    v = window(late, set7, w=1200, h=820)
    v.bring_to_front()
    v.wait_for_selector(".survey", timeout=6000)
    v.wait_for_timeout(300)
    check(v.locator(".survey h1").inner_text() == "What do you use Tamurt for?", "after a week the survey comes by itself")
    v.locator(".survey-options button", has_text="Work").click()
    shot(v, "67-survey")
    v.locator(".survey-foot button", has_text="Next").click()
    v.locator(".survey-options button", has_text="Gmail").click()
    v.locator(".survey-options button", has_text="Thunderbird").click()
    check(v.locator(".survey-options .on").count() == 1, "one answer where one is asked for")
    v.locator(".survey-foot button", has_text="Next").click()
    for x in ("Android widgets", "Inviting", "Import"):
        v.locator(".survey-options button", has_text=x).click()
    check(v.locator(".survey-options .on").count() == 2, "and no more than two where two are allowed")
    v.locator(".survey-foot button", has_text="Next").click()
    v.locator(".survey-foot button", has_text="Skip").click()
    v.locator(".survey textarea").fill("A small calendar on my home screen would be great.")
    v.locator(".survey-foot button", has_text="See what we send").click()
    v.wait_for_timeout(200)
    shot(v, "68-survey-send")
    told = v.locator(".survey-mail").inner_text()
    v.locator(".survey-foot button", has_text="Send").last.click()
    v.wait_for_timeout(400)
    sent = v.evaluate("window.__lastSent")
    check(sent["to"] == ["welcome.tamurt@proton.me"] and sent["fromAddr"] == "test@gmail.com" and "What did you use before?\nThunderbird" in sent["bodyText"] and "What bothers you most today?\nSkipped" in sent["bodyText"], f"the answers go as an email to Tamurt: {sent['bodyText']}")
    check(all(l in told for l in sent["bodyText"].split("\n") if l), "and it is word for word what was shown before")
    shot(v, "69-survey-thanks")
    check(v.locator(".survey-end h1").inner_text() == "Thank you for your answers" and v.locator(".survey-end button", has_text="Star on GitHub").count() == 1 and v.locator(".survey-end button", has_text="Rate").count() == 0, "then a star is asked for, and a rating only in the Store's own version")
    v.locator(".survey-foot button", has_text="Close").click()
    v.wait_for_timeout(900)
    check(v.locator(".survey").count() == 0, "it doesn't come back")
    u = window(late, w=1200, h=820)
    u.wait_for_timeout(900)
    check(u.locator(".survey").count() == 0, "somebody new is not asked in the first week")
    b = window(late, set7.replace("8 * 864e5 }", "8 * 864e5 }").replace("}); });", "}); });"), "window.__store = true;", w=390, h=844, phone=True)
    b.wait_for_selector(".survey", timeout=6000)
    b.wait_for_timeout(400)
    shot(b, "70-phone-survey")
    b.locator(".survey-foot button", has_text="No thanks").click()
    b.wait_for_timeout(400)
    shot(b, "71-phone-survey-thanks")
    check(b.locator(".survey-end h1").inner_text() == "That's fine, we won't ask again" and b.evaluate("window.__lastSent || null") is None, "No thanks sends nothing")
    check(not errors, f"no page errors in the 2.1 checks: {errors}")


def settle(p, n):
    """Cards that don't fit any more fade out first; a slow machine takes longer."""
    try:
        p.wait_for_function(f"document.querySelectorAll('.note-tile').length === {n}", timeout=5000)
    except Exception:
        pass


def re_bold(h):
    return "<b>Loud</b>" in h or "<strong>Loud</strong>" in h


def mk_share():
    return "window.addEventListener('DOMContentLoaded', () => { const o = window.__TAURI_INTERNALS__.invoke; window.__TAURI_INTERNALS__.invoke = (c, a, x) => { if (c === 'take_shared') { const s = window.__share; window.__share = null; return Promise.resolve(s); } return o(c, a, x); }; });"
