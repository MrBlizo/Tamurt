"""Takes the screenshots for the README and the website from the built interface.

Run after `npx vite build`:  python3 tools/screenshots/take.py
Uses tools/screenshots/showcase-backend.js: invented people and companies only, so no
real mail ever ends up in a public picture. Pictures are written to docs/shots/.
"""
import http.server
import threading
from functools import partial
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
DIST = ROOT / "dist"
OUT = ROOT / "docs" / "shots"
MOCK = (Path(__file__).parent / "showcase-backend.js").read_text()
CHROME = next((p for p in ["/usr/bin/google-chrome", "/usr/bin/chromium"] if Path(p).exists()), None)
ANDROID = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Mobile Safari/537.36"


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a):
        pass


def serve():
    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), partial(Quiet, directory=str(DIST)))
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    return httpd


def desktop(browser, base, theme):
    ctx = browser.new_context(viewport={"width": 1440, "height": 860}, device_scale_factor=1, color_scheme=theme)
    pg = ctx.new_page()
    pg.add_init_script(MOCK)
    pg.goto(f"{base}?theme={theme}")
    pg.wait_for_selector(".card-row", timeout=15000)
    pg.locator(".card-row", has_text="Weekend in Chefchaouen").first.click()
    pg.mouse.move(1100, 700)
    pg.wait_for_timeout(900)
    pg.screenshot(path=str(OUT / f"desktop-mail-{theme}.png"))
    if theme == "light":
        pg.locator(".space-btn[data-space=calendar]").first.click()
        pg.mouse.move(1100, 20)
        pg.wait_for_timeout(1200)
        pg.screenshot(path=str(OUT / "desktop-calendar.png"))
    ctx.close()


def phone(browser, base, theme):
    ctx = browser.new_context(viewport={"width": 412, "height": 892}, device_scale_factor=2, user_agent=ANDROID, color_scheme=theme)
    pg = ctx.new_page()
    pg.add_init_script(MOCK)
    pg.goto(f"{base}?theme={theme}")
    pg.wait_for_selector(".card-row", timeout=15000)
    pg.wait_for_timeout(900)
    pg.screenshot(path=str(OUT / f"phone-inbox-{theme}.png"))
    if theme == "light":
        pg.locator(".card-row", has_text="Weekend in Chefchaouen").first.click()
        pg.wait_for_timeout(900)
        pg.screenshot(path=str(OUT / "phone-email.png"))
        pg.evaluate("window.tamurtBack()")
        pg.wait_for_timeout(700)
        pg.locator(".m3-nav-item", has_text="Calendar").click()
        pg.wait_for_timeout(700)
        # Thursday of this week: the busiest day in the sample calendar
        thursday = __import__("datetime").date.today() + __import__("datetime").timedelta(days=3 - __import__("datetime").date.today().weekday())
        pg.locator(f":text-is('{thursday.day}'):visible").first.click()
        pg.wait_for_timeout(900)
        pg.screenshot(path=str(OUT / "phone-calendar.png"))
    ctx.close()


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    httpd = serve()
    base = f"http://127.0.0.1:{httpd.server_address[1]}/index.html"
    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path=CHROME, args=["--no-sandbox"]) if CHROME else p.chromium.launch()
        for theme in ["light", "dark"]:
            desktop(browser, base, theme)
            phone(browser, base, theme)
        browser.close()
    httpd.shutdown()
    for f in sorted(OUT.glob("*.png")):
        print(f.name, f.stat().st_size // 1024, "KB")


if __name__ == "__main__":
    main()
