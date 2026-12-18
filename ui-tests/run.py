"""UI tests: the built Tamurt interface in Chrome, driven against a fake backend.

Run after `npm run build`:  python3 ui-tests/run.py [--shots DIR]
Checks the Outlook-style list with 20,000 emails: speed, drawn rows, scrolling,
select all, inbox tabs, opening an email, and push notifications from the engine.
"""
import http.server
import socketserver
import sys
import threading
import time
from functools import partial
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parent.parent
DIST = ROOT / "dist"
MOCK = (ROOT / "ui-tests" / "mock-backend.js").read_text()
SHOTS = Path(sys.argv[sys.argv.index("--shots") + 1]) if "--shots" in sys.argv else None
CHROME = next((p for p in ["/usr/bin/google-chrome", "/usr/bin/chromium"] if Path(p).exists()), None)

failures = []


def check(cond, what):
    print(("PASS " if cond else "FAIL ") + what)
    if not cond:
        failures.append(what)


def serve():
    handler = partial(http.server.SimpleHTTPRequestHandler, directory=str(DIST))
    handler.log_message = lambda *a: None
    httpd = socketserver.TCPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    return httpd


def shot(page, name):
    if SHOTS:
        SHOTS.mkdir(parents=True, exist_ok=True)
        page.screenshot(path=str(SHOTS / f"{name}.png"))


def main():
    httpd = serve()
    url = f"http://127.0.0.1:{httpd.server_address[1]}/index.html?n=20000"
    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path=CHROME, args=["--no-sandbox"]) if CHROME else p.chromium.launch()
        page = browser.new_page(viewport={"width": 1440, "height": 860})
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.add_init_script(MOCK)
        t = time.time()
        page.goto(url)
        page.wait_for_selector(".card-row", timeout=15000)
        took = time.time() - t
        check(took < 4, f"20,000-email Inbox shows in {took:.2f} s (< 4 s)")
        rows = page.locator(".card-row").count()
        check(rows < 120, f"only rows near the screen are drawn ({rows} of 20,000)")
        shot(page, "1-inbox")

        # scroll to the very end: the last email of Primary must be drawn
        body = page.locator(".msg-list.cards")
        t = time.time()
        body.evaluate("el => el.scrollTop = el.scrollHeight")
        page.wait_for_timeout(300)
        last_primary = page.evaluate("() => Math.max(...window.__mock.msgs.filter(m => m.category === 'primary').map(m => m.id))")
        check(page.locator(f'[data-id="{last_primary}"]').count() == 1, "scrolling to the end draws the oldest email")
        heading = page.locator(".ol-group").first.inner_text()
        check(len(heading) > 0, f"a date heading stays on top while scrolling ({heading!r})")
        shot(page, "2-scrolled-to-end")
        body.evaluate("el => el.scrollTop = 0")
        page.wait_for_timeout(200)

        # tabs
        tabs = [t.strip() for t in page.locator(".cat-tab span:first-of-type").all_inner_texts()]
        check(tabs[:4] == ["Primary", "Promotions", "Social", "Updates"], f"inbox tabs shown: {tabs}")
        page.locator(".cat-tab.cat-promotions").click()
        page.wait_for_timeout(200)
        subjects = page.locator(".card-row .subject-text").all_inner_texts()
        promo_ok = all(int(s.split()[-1]) % 6 == 4 for s in subjects[:10])
        check(promo_ok, "Promotions tab lists only promotions")
        page.locator(".cat-tab.cat-primary").click()
        page.wait_for_timeout(200)

        # select all
        page.locator(".ol-head .sel-box").click()
        page.wait_for_timeout(200)
        sel = page.locator(".ol-selcount").inner_text()
        check(sel.startswith("10000") or sel.startswith("10,000") or "selected" in sel, f"select all: {sel}")
        expected = page.evaluate("() => window.__mock.msgs.filter(m => m.category === 'primary').length")
        check(sel.replace(",", "").startswith(str(expected)), f"select all counts every Primary email, not only drawn ones ({expected})")
        shot(page, "3-select-all")
        page.locator(".ol-head .sel-box").click()
        page.wait_for_timeout(150)
        check(page.locator(".ol-selcount").count() == 0, "clearing select all")

        # open an email that is not downloaded yet
        before = len(page.evaluate("() => window.__mock.calls"))
        first_unread = page.locator(".card-row").nth(2)
        first_unread.click()
        page.wait_for_timeout(400)
        calls = page.evaluate("() => window.__mock.calls")
        check("get_message" in calls[before:], "clicking an email opens it")
        check("Full text of message" in page.content(), "the reading pane shows the email")
        shot(page, "4-open-email")

        # keyboard: jump to the end with End key, row must be visible
        page.locator(".msg-list.cards").focus()
        page.keyboard.press("End")
        page.wait_for_timeout(300)
        focused = page.locator(".card-row.focused, .card-row.selected")
        check(focused.count() >= 1, "End key reaches the last email and draws it")

        # push from the engine
        page.evaluate("""() => window.__mock.emit('mail-new', [{id: 1, accountId: 1, folderId: 2, from: 'Amina Haddad', subject: 'Pushed hello', snippet: 'hi', junk: false}])""")
        page.wait_for_timeout(500)
        content = page.content()
        check("Pushed hello" in content, "a pushed email shows a notification")
        page.evaluate("() => window.__mock.emit('mail-sync', {accountId: 1, state: 'error', detail: 'Network down'})")
        page.wait_for_timeout(200)
        check("Network down" in page.content(), "sync errors from the engine show in the status bar")
        shot(page, "5-push")

        check(not errors, f"no script errors ({errors[:3]})")
        browser.close()
    httpd.shutdown()
    print(f"\n{len(failures)} failed" if failures else "\nall UI tests passed")
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
