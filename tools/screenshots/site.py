"""Takes the pictures for tamurt.app: every scene on the PC and the phone, light and dark.

Run after `npx vite build`:  python3 tools/screenshots/site.py [scene ...]
Same invented people as take.py. Pictures are written to docs/img/ as WebP.
"""
import base64
import io
import json
import sys

from PIL import Image, ImageDraw, ImageFont
from playwright.sync_api import sync_playwright

import take

ROBOTO = "/usr/share/fonts/truetype/google-fonts/ofl/roboto/Roboto[wdth,wght].ttf"
OUT = take.ROOT / "docs" / "img"
FILES = take.ROOT / "tests" / "files"
# (name shown, file, email it hangs on, words the sample search finds in it)
SAMPLE = [
    ("roadmap-2027.pdf", "roadmap.pdf", 2, "february roadmap"),
    ("household-budget.xlsx", "budget.xlsx", 2, "budget february"),
    ("roadmap.pptx", "roadmap.pptx", 2, "roadmap"),
    ("contract.docx", "rental-contract.docx", 13, "contract february"),
]


# A Thursday morning, whenever the pictures are taken: the week is full and the day has a meeting.
CLOCK = """(() => { const Real = Date, by = new Real(2027, 0, 7, 9, 50).getTime() - Real.now();
window.Date = class extends Real { constructor(...a) { if (a.length) super(...a); else super(Real.now() + by); } static now() { return Real.now() + by; } }; })()"""


# What the Today page shows beside the meetings: a planned task, a late one, emails that wait and one that comes back.
DAY = """window.addEventListener('DOMContentLoaded', () => { const I = window.__TAURI_INTERNALS__.invoke, at = (d, h, m = 0) => new Date(2027, 0, d, h, m).getTime();
window.__waiting = [{ key: '1|followup:1', mail: 3, folderId: 1, messageId: '<a>', subject: 'Contract for the flat', to: 'Karim Benali', sent: at(4, 10), due: at(7, 9), theirs: false }, { key: '2|followup:2', mail: 4, folderId: 1, messageId: '<b>', subject: 'Numbers for February', to: 'Tom Keller', sent: at(5, 15), due: at(9, 9), theirs: true }];
(async () => { const own = (await I('list_records', { kind: 'calendar' }))[1].id, rec = (kind, data) => I('save_record', { rec: { id: 0, kind, parentId: own, data } });
  const t = await rec('task', { title: 'Write the agenda', due: at(7, 17), priority: 5, percent: 0, completed: false, uid: 'uu1' });
  await rec('event', { title: 'Write the agenda', start: at(7, 12), end: at(7, 13), allDay: false, repeat: 'none', taskId: typeof t === 'object' ? t.id : t, taskUid: 'uu1' });
  await rec('task', { title: 'Pay the electricity bill', due: at(5, 17), priority: 1, percent: 0, completed: false, uid: 'uu2' });
  await I('snooze', { ids: [5], until: at(7, 16) }); })(); });"""
# the pictures of the GitHub page (docs/shots), taken from the same screens
SHOTS = {"pc-mail-light": "desktop-mail-light", "pc-mail-dark": "desktop-mail-dark", "pc-invite-light": "desktop-meeting", "pc-event-light": "desktop-answers", "pc-calendar-light": "desktop-calendar", "pc-today-light": "desktop-today",
         "phone-mail-light": "phone-inbox-light", "phone-mail-dark": "phone-inbox-dark", "phone-read-light": "phone-email", "phone-calendar-light": "phone-calendar", "phone-today-light": "phone-today", "tablet-mail-light": "tablet-mail", "tablet-calendar-dark": "tablet-calendar"}


def keep(pic, name):
    pic.save(OUT / f"{name}.webp", quality=82, method=6)
    if name in SHOTS:
        w = 1440 if name.startswith("pc") else 1280 if name.startswith("tablet") else 660
        pic.resize((w, round(w * pic.height / pic.width)), Image.LANCZOS).quantize(256, dither=Image.Dither.FLOYDSTEINBERG).save(take.OUT / f"{SHOTS[name]}.png", optimize=True)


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
    else:
        g.locator(".space-btn[data-space=calendar]").first.click()


def event(g, phone):
    calendar(g, phone)
    pause(g, 600)
    g.get_by_text("Roadmap review").first.click()


def invite(g, phone):
    if phone:
        g.locator(".m3-nav-item", has_text="Calendar").click()
        pause(g, 500)
        g.locator(".m3-fab:visible").click()
    else:
        calendar(g, phone)
        pause(g, 500)
        g.locator(".cal-toolbar button", has_text="New Event").click()
    pause(g, 500)
    g.locator(".ev-name-in").fill("Plan the spring trip")
    when = g.locator("input[type=datetime-local]")
    when.nth(0).fill("2027-01-08T10:30")
    when.nth(1).fill("2027-01-08T11:30")
    for who in ("lina", "youssef", "claire"):
        g.locator(".guest-add input").fill(who)
        pause(g, 300)
        g.keyboard.press("Enter")
    g.locator(".ev-form input:not([type]), .event-panel input:not([type])").last.scroll_into_view_if_needed()
    g.locator(".ev-name-in").scroll_into_view_if_needed()


def tablet_mail(g, phone):
    g.locator(".card-row", has_text="Chefchaouen").first.click()


def tablet_calendar(g, phone):
    g.locator(".m3-nav-item", has_text="Calendar").click()


def today(g, phone):
    (g.locator(".m3-nav-item", has_text="Today") if phone else g.locator(".space-btn[data-space=today]")).first.click()


def tablet_today(g, phone):
    today(g, True)


def tasks(g, phone):
    (g.locator(".m3-nav-item", has_text="Tasks") if phone else g.locator(".space-btn[data-space=tasks]")).first.click()


def notes(g, phone):
    (g.locator(".m3-nav-item", has_text="Notes") if phone else g.locator(".space-btn[data-space=notes]")).first.click()


def note(g, phone):
    notes(g, phone)
    if phone:
        pause(g, 600)
        g.locator(".note-tile", has_text="Chefchaouen").click()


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


def as_on_a_phone(pic):
    """The screen with the status bar above and the gesture bar below that Android draws around an app."""
    w, k = pic.width, pic.width / 412
    top, low = round(30 * k), round(20 * k)
    sky, floor = pic.getpixel((3, 3)), pic.getpixel((3, pic.height - 3))
    out = Image.new("RGB", (w, pic.height + top + low), sky)
    out.paste(floor, (0, top + pic.height, w, out.height))
    out.paste(pic, (0, top))
    big = 4
    for area, back in (((0, 0, w, top), sky), ((0, out.height - low, w, out.height), floor)):
        ink = (238, 243, 241) if sum(back) < 384 else (22, 36, 34)
        bar = Image.new("RGB", (w * big, (area[3] - area[1]) * big), back)
        d, u = ImageDraw.Draw(bar), k * big
        if area[1] == 0:
            y = 17 * u
            font = ImageFont.truetype(ROBOTO, round(13.5 * u))
            font.set_variation_by_axes([500, 100])
            d.text((26 * u, y), "09:42", font=font, fill=ink, anchor="lm")
            d.ellipse((206 * u - 6.5 * u, y - 6.5 * u, 206 * u + 6.5 * u, y + 6.5 * u), fill=(8, 14, 14))
            d.polygon([(352 * u, y + 5 * u), (363 * u, y + 5 * u), (363 * u, y - 6 * u)], fill=ink)
            d.rounded_rectangle((371 * u, y - 5.5 * u, 379 * u, y + 5.5 * u), radius=1.6 * u, fill=ink)
            d.rectangle((373.4 * u, y - 7 * u, 376.6 * u, y - 5 * u), fill=ink)
        else:
            y = 9 * u
            d.rounded_rectangle((146 * u, y - 2 * u, 266 * u, y + 2 * u), radius=2 * u, fill=ink)
        out.paste(bar.resize((w, area[3] - area[1]), Image.LANCZOS), area[:2])
    return out


TABLET = {"tablet_mail": tablet_mail, "tablet_calendar": tablet_calendar, "tablet_today": tablet_today}
SCENES = {f.__name__: f for f in (mail, read, today, calendar, event, invite, tasks, notes, note, view, search, write, privacy)}


def main():
    want = sys.argv[1:] or [*SCENES, *TABLET]
    OUT.mkdir(parents=True, exist_ok=True)
    httpd = take.serve()
    base = f"http://127.0.0.1:{httpd.server_address[1]}/index.html"
    sample = files()
    with sync_playwright() as p:
        browser = p.chromium.launch(executable_path=take.CHROME, args=["--no-sandbox"])
        for theme in ("light", "dark"):
            for name in (n for n in want if n in TABLET):
                ctx = browser.new_context(color_scheme=theme, viewport={"width": 1280, "height": 800}, device_scale_factor=1.5, user_agent=take.ANDROID.replace(" Mobile", ""))
                for s in (CLOCK, take.MOCK, sample, DAY if name == "tablet_today" else ""):
                    ctx.add_init_script(s)
                g = ctx.new_page()
                g.goto(f"{base}?theme={theme}")
                g.wait_for_selector(".card-row", timeout=15000)
                pause(g, 500)
                TABLET[name](g, True)
                pause(g, 900)
                keep(Image.open(io.BytesIO(g.screenshot())).convert("RGB"), f"{name.replace('_', '-')}-{theme}")
                ctx.close()
            for phone in (False, True):
                opts = {"viewport": {"width": 412, "height": 892}, "device_scale_factor": 2, "user_agent": take.ANDROID} if phone else {"viewport": {"width": 1440, "height": 860}, "device_scale_factor": 1.5}
                for name in (n for n in want if n in SCENES):
                    ctx = browser.new_context(color_scheme=theme, **opts)
                    ctx.add_init_script(CLOCK)
                    ctx.add_init_script(take.MOCK)
                    ctx.add_init_script(sample)
                    ctx.add_init_script(DAY if name == "today" else "")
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
                    pic = Image.open(io.BytesIO(g.screenshot())).convert("RGB")
                    if phone:
                        pic = as_on_a_phone(pic.resize((660, round(660 * pic.height / pic.width)), Image.LANCZOS))
                    keep(pic, f"{'phone' if phone else 'pc'}-{name}-{theme}")
                    ctx.close()
        browser.close()
    httpd.shutdown()
    print(sum(f.stat().st_size for f in OUT.glob("*.webp")) // 1024, "KB in", len(list(OUT.glob("*.webp"))), "pictures")


if __name__ == "__main__":
    main()
