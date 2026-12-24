"""Takes the pictures for tamurt.app: every scene on the PC and the phone, light and dark.

Run after `npx vite build`:  python3 tools/screenshots/site.py [scene ...]
Same invented people as take.py. Pictures are written to docs/img/ as WebP.
"""
import base64
import io
import json
import sys

from PIL import Image
from playwright.sync_api import sync_playwright

import take

OUT = take.ROOT / "docs" / "img"
FILES = take.ROOT / "tests" / "files"
# (name shown, file, email it hangs on, words the sample search finds in it)
SAMPLE = [
    ("roadmap-2027.pdf", "roadmap.pdf", 2, "february roadmap"),
    ("household-budget.xlsx", "budget.xlsx", 2, "budget february"),
    ("roadmap.pptx", "roadmap.pptx", 2, "roadmap"),
    ("contract.docx", "rental-contract.docx", 13, "contract february"),
]


def files():
    out = []
    for i, (name, src, mail, words) in enumerate(SAMPLE):
        data = (FILES / src).read_bytes()
        out.append({"id": 900 + i, "filename": name, "mime": "application/octet-stream", "size": len(data),
                    "b64": base64.b64encode(data).decode(), "mail": mail, "words": words})
    return "window.__files = " + json.dumps(out)


def pause(g, ms):
    g.wait_for_timeout(ms)


def type_reply(g):
    pause(g, 1000)
    for line in ["Hi Lina,", "I'm in! The roof terrace decided it. I'll bring the camera for the walk up to the mosque.", "Sara"]:
        g.keyboard.type(line)
        g.keyboard.press("Enter")


def mail(g, phone):
    if phone:
        return
    g.locator(".card-row", has_text="Chefchaouen").first.click()


def read(g, phone):
    g.locator(".card-row", has_text="Chefchaouen").first.click()


def calendar(g, phone):
    if phone:
        g.locator(".m3-nav-item", has_text="Calendar").click()
        pause(g, 600)
        g.get_by_text("Roadmap review").first.click()
    else:
        g.locator(".space-btn[data-space=calendar]").first.click()


def event(g, phone):
    calendar(g, phone)
    if not phone:
        pause(g, 600)
        g.get_by_text("Roadmap review").first.click()


def tasks(g, phone):
    (g.locator(".m3-nav-item", has_text="Tasks") if phone else g.locator(".space-btn[data-space=tasks]")).first.click()


def view(g, phone):
    g.locator(".card-row", has_text="roadmap").first.click()
    pause(g, 500)
    g.locator(".attach-item", has_text="budget").first.click()
    g.wait_for_selector(".vw-pill", timeout=20000)
    pause(g, 1000)


def search(g, phone):
    if phone:
        g.locator(".m3-pill-search").click()
        pause(g, 400)
        g.locator(".m3-pill-search input").fill("february")
    else:
        g.locator(".global-search input").fill("february")
        pause(g, 300)
        g.keyboard.press("Enter")


def write(g, phone):
    g.locator(".card-row", has_text="Chefchaouen").first.click()
    pause(g, 500)
    if phone:
        g.get_by_text("Reply", exact=True).first.click()
    else:
        g.keyboard.press("Control+r")
    type_reply(g)
    if not phone:
        g.locator(".compose-toolbar .split-arrow").first.click()


def privacy(g, phone):
    if phone:
        g.locator(".m3-headrow > .m3-me").click()
        pause(g, 400)
        g.get_by_text("Settings", exact=True).first.click()
        pause(g, 500)
        g.get_by_text("Privacy", exact=False).first.click()
    else:
        g.keyboard.press("Control+5")
        g.wait_for_selector(".settings-nav")
        g.locator(".settings-nav").get_by_text("Privacy", exact=False).first.click()


SCENES = {f.__name__: f for f in (mail, read, calendar, event, tasks, view, search, write, privacy)}


def main():
    want = sys.argv[1:] or list(SCENES)
    OUT.mkdir(parents=True, exist_ok=True)
    httpd = take.serve()
    base = f"http://127.0.0.1:{httpd.server_address[1]}/index.html"
    sample = files()
    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path=take.CHROME, args=["--no-sandbox"])
        for theme in ("light", "dark"):
            for phone in (False, True):
                opts = {"viewport": {"width": 412, "height": 892}, "device_scale_factor": 2, "user_agent": take.ANDROID} if phone else {"viewport": {"width": 1440, "height": 860}, "device_scale_factor": 1.5}
                for name in want:
                    ctx = browser.new_context(color_scheme=theme, **opts)
                    ctx.add_init_script(take.MOCK)
                    ctx.add_init_script(sample)
                    g = ctx.new_page()
                    g.goto(f"{base}?theme={theme}")
                    g.wait_for_selector(".card-row", timeout=15000)
                    pause(g, 500)
                    try:
                        SCENES[name](g, phone)
                    except Exception as e:  # noqa: BLE001 - say which scene failed and go on
                        print("FAILED", name, "phone" if phone else "pc", str(e)[:160])
                    if not phone:
                        g.mouse.move(1430, 850)
                    pause(g, 900)
                    to = OUT / f"{'phone' if phone else 'pc'}-{name}-{theme}.webp"
                    pic = Image.open(io.BytesIO(g.screenshot())).convert("RGB")
                    if phone:
                        pic = pic.resize((660, round(660 * pic.height / pic.width)), Image.LANCZOS)
                    pic.save(to, quality=82, method=6)
                    ctx.close()
        browser.close()
    httpd.shutdown()
    print(sum(f.stat().st_size for f in OUT.glob("*.webp")) // 1024, "KB in", len(list(OUT.glob("*.webp"))), "pictures")


if __name__ == "__main__":
    main()
