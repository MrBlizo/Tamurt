"""Puts Tamurt's four widgets on the emulator's home screen, as Settings > Home screen widgets
does, and checks that Android draws them and lists the icon's shortcuts (android.yml)."""
import base64
import re
import subprocess
import sys
import time

APP = sys.argv[1]


def adb(*a, raw=False):
    out = subprocess.run(["adb", *a], capture_output=True, timeout=90).stdout
    return out if raw else out.decode("utf-8", "replace")


def tap(words):
    """Taps the first button with one of these words; Android's question names it differently by version."""
    adb("shell", "uiautomator", "dump", "/sdcard/ui.xml")
    page = adb("shell", "cat", "/sdcard/ui.xml")
    for node in re.findall(r"<node [^>]*>", page):
        text = re.search(r' text="([^"]*)"', node).group(1)
        if text.lower() in words:
            x1, y1, x2, y2 = map(int, re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', node).groups())
            adb("shell", "input", "tap", str((x1 + x2) // 2), str((y1 + y2) // 2))
            return True
    print("no button to add it; the screen says:", re.findall(r' text="([^"]+)"', page)[:20])
    return False


def picture(name):
    from io import BytesIO
    from PIL import Image
    im = Image.open(BytesIO(adb("exec-out", "screencap", "-p", raw=True))).convert("RGB")
    im.thumbnail((480, 1000))
    b = BytesIO()
    im.save(b, "JPEG", quality=70)
    print(f"== {name} (base64 jpeg):", base64.b64encode(b.getvalue()).decode())


adb("logcat", "-c")
for kind in ("next", "unread", "note", "mail"):
    adb("shell", "am", "start", "-W", "-n", f"{APP}/com.mrblizo.tamurt.MainActivity", "--es", "widget", kind)
    time.sleep(5)
    print(kind, "added" if tap({"add to home screen", "add automatically", "add"}) else "NOT added")
    time.sleep(3)
adb("shell", "input", "keyevent", "KEYCODE_HOME")
time.sleep(6)
picture("home screen")
adb("shell", "input", "swipe", "900", "1200", "100", "1200", "200")
time.sleep(2)
picture("home screen, second page")
there = adb("shell", "dumpsys", "appwidget")
mine = set(re.findall(APP.replace(".", r"\.") + r"/com\.mrblizo\.tamurt\.(\w+Widget)", there))
print("Android knows the widgets:", sorted(mine))
short = adb("shell", "dumpsys", "shortcut")
labels = [w for w in ("Write an email", "New event", "New note") if w in short]
print("shortcuts:", labels)
print(adb("logcat", "-d", "-s", "Tamurt:*", "AndroidRuntime:*", "RustStdoutStderr:*")[-3000:])
crash = adb("logcat", "-d", "-b", "crash")
sys.exit("The app crashed:\n" + crash if APP in crash else 0 if len(mine) == 4 and len(labels) == 3 else "A widget or a shortcut is missing.")
