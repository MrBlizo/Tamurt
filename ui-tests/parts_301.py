"""Interface tests for 3.0.1: tasks with a day but no time, events longer than a day, the clock of
Windows and the phone, deleting a planned task, where a phone starts, and being allowed to run in
the background; called from run.py."""
from parts_30 import PHONE, RECS, page

ADD = """window.addEventListener('DOMContentLoaded', () => { const I = window.__TAURI_INTERNALS__.invoke, at = (d, h, m = 0) => new Date(2027, 0, d, h, m).getTime();
  (async () => {
    const task = (title, due, more = {}) => I('save_record', { rec: { id: 0, kind: 'task', parentId: 1, data: { title, due, start: null, priority: 5, percent: 0, completed: false, description: '', uid: 'g-' + title, ...more } } });
    await task('11:00 - Gate', at(7, 0)); await task('9:00 - Check in', at(7, 0)); await task('Ring the bank', at(7, 9, 15)); await task('Yesterday only', at(6, 0));
    await I('save_record', { rec: { id: 0, kind: 'event', parentId: 1, data: { title: 'Hostel', start: at(6, 15), end: at(9, 10), allDay: false, repeat: 'none', reminder: null, location: '', description: '' } } });
  })();
});"""


def boot(more):
    return "(() => { const T = window.__TAURI_INTERNALS__, was = T.invoke; T.invoke = async (c, a) => { const r = await was(c, a); if (c === 'bootstrap') Object.assign(r, %s); return r; }; })();" % more


def tasks(browser, url, mock, check, shot, errors):
    p = page(browser, url, mock, errors, ADD)
    p.keyboard.press("Control+7")
    p.wait_for_selector(".td-head")
    p.wait_for_timeout(500)
    row = lambda t: p.locator(".td-task", has_text=t).inner_text()
    check("by" not in row("Gate") and "00:00" not in row("Gate"), f"a task with a day alone shows no midnight: {row('Gate')!r}")
    check("by 09:15" in row("Ring the bank") and "Late" in row("Yesterday only"), "one with a time says it, yesterday's is late")
    names = p.locator(".td-lists section").first.locator(".td-list").first.locator(".td-name").all_inner_texts()
    names = [n.split("\n")[0] for n in names]
    check(names.index("Ring the bank") < names.index("9:00 - Check in") < names.index("11:00 - Gate"), f"tasks of one day stand in order: {names}")
    check(p.locator(".td-allday button", has_text="Hostel").count() == 1 and p.locator(".td-ev", has_text="Hostel").count() == 0 and "Seminar in" in p.locator(".td-date p").inner_text(), "an event of several days stands above the hours and isn't what comes next")
    shot(p, "95-tasks-without-a-time")
    # the week: the same
    p.keyboard.press("Control+3")
    p.locator("button", has_text="Week").first.click()
    p.wait_for_timeout(400)
    check(p.locator(".wv-allday-cell", has_text="Hostel").count() >= 3 and p.locator(".ev-block", has_text="Hostel").count() == 0, "in the week it is in the top row on each of its days")
    shot(p, "96-week-long-event")
    # a planned task goes with its hours, and Undo brings both back
    p.keyboard.press("Control+7")
    p.wait_for_timeout(300)
    t = p.locator(".td-task", has_text="Gate")
    t.drag_to(p.locator(".td-grid"), target_position={"x": 200, "y": 300})
    p.wait_for_timeout(500)
    planned = lambda: p.evaluate(f"({RECS})('event').then((l) => l.filter((e) => e.data.title === '11:00 - Gate').length)")
    check(planned() == 1, "a task dragged onto the hours gets a place there")
    t.hover()
    t.locator("button[aria-label*='More'], button[title*='More']").first.click()
    p.locator(".menu-item", has_text="Delete").click()
    p.wait_for_timeout(500)
    check(planned() == 0 and p.locator(".td-task", has_text="Gate").count() == 0, "deleting the task takes it away from the hours too")
    p.locator(".toast button", has_text="Undo").click()
    p.wait_for_timeout(600)
    check(planned() == 1 and p.locator(".td-task", has_text="Gate").count() == 1, f"Undo brings both back: {planned()} {p.locator('.td-task', has_text='Gate').count()}")
    p.locator("[title^='Tasks'], [aria-label^='Tasks']").first.click()
    p.wait_for_timeout(500)
    late = [x.split("\n")[0] for x in p.locator(".task-row.overdue .tc-title").all_inner_texts()]
    check("Yesterday only" in late and "9:00 - Check in" not in late, f"today's tasks aren't late yet: {late}")
    check("00:00" not in p.locator(".task-table").inner_text(), "no midnight in the list of tasks")
    # the small trash button on the Tasks page does the same as the menu
    p.locator(".task-row", has_text="Gate").click()
    p.locator(".task-detail button[title='Delete']").click()
    p.wait_for_timeout(500)
    check(planned() == 0 and p.locator(".task-row", has_text="Gate").count() == 0, "the trash button takes a planned task away from the hours too")
    p.locator(".toast button", has_text="Undo").last.click()
    p.wait_for_timeout(600)
    check(planned() == 1, "and Undo brings both back")
    # an event has its menu in the week as well
    p.keyboard.press("Control+3")
    p.locator("button", has_text="Week").first.click()
    p.locator(".ev-block", has_text="Gate").click(button="right")
    check(p.locator(".menu-item", has_text="Duplicate").count() == 1, "right-click on an event in the week opens its menu")
    p.locator(".menu-item", has_text="Delete").click()
    p.wait_for_timeout(500)
    check(planned() == 0, "and Delete there works")
    p.context.close()


def clock(browser, url, mock, check, shot, errors):
    for locale, more, want, never in (("en-US", "{ clock24: true }", "14:00", "PM"), ("en-US", "{}", "2:00 PM", "14:00"), ("en-GB", "{ clock24: false }", "2:00", "14:00")):
        p = page(browser, url, mock, errors, boot(more), locale=locale)
        p.keyboard.press("Control+7")
        p.wait_for_selector(".td-ev")
        p.wait_for_timeout(300)
        text = p.locator(".today-page").inner_text()
        check(want in text and never not in text, f"{locale} {more}: the time is written as {want}")
        p.context.close()


def phone(browser, url, mock, check, shot, errors):
    kw = dict(user_agent=PHONE, viewport={"width": 390, "height": 844}, has_touch=True, is_mobile=True)
    left = boot("{ phone: { free: false, xiaomi: true }, settings: { ...r.settings, 'view.lastFolder': 'f:3' } }")
    state = "(() => { const T = window.__TAURI_INTERNALS__, was = T.invoke; T.invoke = async (c, a) => (c === 'phone_state' ? { free: false, xiaomi: true } : was(c, a)); })();"
    p = page(browser, url, mock, errors, left + state, **kw)
    title = p.locator(".m3-title, .phone-title, h1").first.inner_text()
    check("Inbox" in title, f"a phone starts with the Inbox, not where it was left: {title!r}")
    card = p.locator(".late-card")
    check(card.count() == 1, "a phone that may put Tamurt to sleep is told about it above the mail")
    shot(p, "97-phone-background")
    card.locator("button", has_text="Allow").click()
    p.wait_for_timeout(300)
    check(card.count() == 0 and [a["which"] for a in p.evaluate("window.__given('open_android_settings')")] == ["allow"], "Allow opens Android's question, and the card is gone")
    check(any(a["key"] == "android.askedBackground" for a in p.evaluate("window.__given('set_setting')")), "it is asked once")
    p.context.close()


def run(browser, url, mock, check, shot):
    errors = []
    for part in (tasks, clock, phone):
        part(browser, url, mock, check, shot, errors)
    check(not errors, f"no script errors in the 3.0.1 parts: {errors[:3]}")
