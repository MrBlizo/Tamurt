"""Puts Tamurt's widgets on the emulator's home screen, as Settings > Home screen widgets
does, and checks that Android draws them and lists the icon's shortcuts (android.yml)."""
import base64
import json
import re
import subprocess
import sys
import time

APP = sys.argv[1]


def adb(*a, raw=False):
    out = subprocess.run(["adb", *a], capture_output=True, timeout=240).stdout
    return out if raw else out.decode("utf-8", "replace")


def tap(words):
    """Taps the first button with one of these words; Android's question names it differently by version."""
    adb("shell", "uiautomator", "dump", "/sdcard/ui.xml")
    page = adb("shell", "cat", "/sdcard/ui.xml")
    # a slow emulator: its own launcher stops answering for a while
    if "isn't responding" in page.replace("&apos;", "'") and words != {"wait"}:
        tap({"wait"})
        time.sleep(20)
        return tap(words)
    for node in re.findall(r"<node [^>]*>", page):
        text = re.search(r' text="([^"]*)"', node).group(1)
        if text.lower() in words:
            x1, y1, x2, y2 = map(int, re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', node).groups())
            adb("shell", "input", "tap", str((x1 + x2) // 2), str((y1 + y2) // 2))
            return True
    print("no button to add it; the screen says:", re.findall(r' text="([^"]+)"', page)[:20])
    return False


def picture(name, full=False):
    from io import BytesIO
    from PIL import Image
    im = Image.open(BytesIO(adb("exec-out", "screencap", "-p", raw=True))).convert("RGB")
    b = BytesIO()
    if full:  # for the website
        im.save(b, "WEBP", quality=92)
    else:
        im.thumbnail((480, 1000))
        im.save(b, "JPEG", quality=70)
    text = base64.b64encode(b.getvalue()).decode()
    print(f"== {name} (base64 {'webp' if full else 'jpeg'}):")
    for k in range(0, len(text), 4000):  # GitHub's log loses longer lines
        print("  |" + text[k:k + 4000])


W, H = map(int, re.findall(r"(\d+)x(\d+)", adb("shell", "wm", "size"))[-1])
adb("logcat", "-c")
for kind in ("next", "mail", "unread", "note", "tasks"):
    adb("shell", "am", "start", "-W", "-n", f"{APP}/com.mrblizo.tamurt.MainActivity", "--es", "widget", kind)
    time.sleep(5)
    print(kind, "added" if tap({"add to home screen", "add automatically", "add"}) else "NOT added")
    time.sleep(3)
adb("shell", "input", "keyevent", "KEYCODE_HOME")
time.sleep(5)
picture("empty widgets")
# the same with something in them, by day and by night
now = int(time.time() * 1000)
hour = (now // 3_600_000 + 1) * 3_600_000
sample = {"unread": 3, "names": "Tom, Lina and one more", "tasks": 2, "open": 4,
          "todo": [{"id": 1, "title": "Send the draft", "due": now}, {"id": 2, "title": "Book the train", "due": now}, {"id": 3, "title": "Pay the rent", "due": now + 3 * 86_400_000}, {"id": 4, "title": "Call Lina", "due": 0}],
          "events": [{"at": hour, "title": "Seminar", "place": "Room 204"}, {"at": hour + 5_400_000, "title": "Roadmap review", "place": "Video call"}, {"at": now + 90_000_000, "title": "Flat viewing", "place": "Bern"}],
          "mail": {"id": 1, "face": "#b8267f", "initials": "TK", "name": "Tom Keller", "subject": "Q1 roadmap: draft for Thursday", "at": now},
          "note": {"sid": "x", "title": "Moving in", "text": "Bring the contract and one photo", "pinned": True}}
adb("shell", "am", "start", "-W", "-n", f"{APP}/com.mrblizo.tamurt.MainActivity", "--es", "sample", base64.b64encode(json.dumps(sample).encode()).decode())
time.sleep(3)
# a tidy status bar, and times such as 14:00
for c in ("settings put system time_12_24 24", "settings put global sysui_demo_allowed 1", "am broadcast -a com.android.systemui.demo -e command enter", "am broadcast -a com.android.systemui.demo -e command clock -e hhmm 0942",
          "am broadcast -a com.android.systemui.demo -e command notifications -e visible false", "am broadcast -a com.android.systemui.demo -e command battery -e level 100 -e plugged false", "am broadcast -a com.android.systemui.demo -e command network -e wifi show -e level 4 -e mobile hide"):
    adb("shell", *c.split())
for night in ("no", "yes"):
    adb("shell", "cmd", "uimode", "night", night)
    time.sleep(3)
    adb("shell", "input", "keyevent", "KEYCODE_HOME")
    time.sleep(4)
    adb("shell", "input", "keyevent", "KEYCODE_HOME")  # the first page
    time.sleep(3)
    picture(f"home screen, night {night}")
    adb("shell", "input", "swipe", str(int(W * .9)), str(int(H * .3)), str(int(W * .1)), str(int(H * .3)), "250")
    time.sleep(3)
    picture(f"second page, night {night}", True)
    adb("shell", "input", "swipe", str(int(W * .9)), str(int(H * .3)), str(int(W * .1)), str(int(H * .3)), "250")
    time.sleep(3)
    picture(f"third page, night {night}", True)
# a circle in the tasks widget ticks its task without opening Tamurt
adb("shell", "uiautomator", "dump", "/sdcard/ui.xml")
circle = re.search(r'content-desc="Done: Send the draft"[^>]*bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', adb("shell", "cat", "/sdcard/ui.xml"))
if circle:
    x1, y1, x2, y2 = map(int, circle.groups())
    adb("shell", "input", "tap", str((x1 + x2) // 2), str((y1 + y2) // 2))
    time.sleep(6)
ticked = "ticked in the widget" in adb("logcat", "-d", "-s", "Tamurt:*")
print("a tap on a circle:", "ticked" if ticked else "nothing happened" if circle else "no circle found")
there = adb("shell", "dumpsys", "appwidget")
mine = set(re.findall(APP.replace(".", r"\.") + r"/com\.mrblizo\.tamurt\.(\w+Widget)", there))
print("Android knows the widgets:", sorted(mine))
short = adb("shell", "dumpsys", "shortcut")
labels = [w for w in ("Write an email", "New event", "New note") if w in short]
print("shortcuts:", labels)
print(adb("logcat", "-d", "-s", "Tamurt:*", "AndroidRuntime:*", "RustStdoutStderr:*")[-3000:])
crash = adb("logcat", "-d", "-b", "crash")
sys.exit("The app crashed:\n" + crash if APP in crash else 0 if len(mine) == 5 and len(labels) == 3 and ticked else "A widget, a shortcut or the tick is missing.")
