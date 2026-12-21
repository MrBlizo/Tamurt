"""Puts Tamurt's own Android parts into the project `tauri android init` made.

Run from the repository root after `npx tauri android init --ci`:
    python3 android/apply.py

- copies android/overlay/ over gen/android/ (Tamurt's Kotlin: Keystore key,
  notifications, the background mail service, MainActivity);
- adds the permissions and the service to AndroidManifest.xml;
- adds androidx.core for notifications and the foreground service.
"""
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GEN = ROOT / "gen" / "android"
OVERLAY = ROOT / "android" / "overlay"


def fail(msg):
    print(f"android/apply.py: {msg}", file=sys.stderr)
    sys.exit(1)


if not GEN.is_dir():
    fail("gen/android is missing; run `npx tauri android init --ci` first.")

for src in OVERLAY.rglob("*"):
    if src.is_file():
        dst = GEN / src.relative_to(OVERLAY)
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, dst)
        print(f"copied {dst.relative_to(ROOT)}")

# The launcher icon is the Tamurt logo as it is, with nothing behind it. An adaptive
# icon always sits on a layer (white by default; launchers like HyperOS paint a
# transparent one black), so the template's adaptive icon is taken out and Android
# uses the plain PNGs from mipmap-*/ic_launcher.png.
RES = GEN / "app" / "src" / "main" / "res"
shutil.rmtree(RES / "mipmap-anydpi-v26", ignore_errors=True)
for f in RES.glob("mipmap-*/ic_launcher_foreground.png"):
    f.unlink()
print("removed the adaptive launcher icon")

manifest = GEN / "app" / "src" / "main" / "AndroidManifest.xml"
m = manifest.read_text()
perms = [
    "android.permission.POST_NOTIFICATIONS",
    "android.permission.VIBRATE",
]
lines = "".join(f'    <uses-permission android:name="{p}" />\n' for p in perms if p not in m)
if lines:
    m = re.sub(r"(<manifest[^>]*>\n)", lambda x: x.group(1) + lines, m, count=1)
# Background mail checks run as scheduled work (MailWorker.kt via WorkManager), so there is
# no always-on service and no lasting notification. Earlier builds declared one: make sure
# a template or overlay doesn't bring it back.
if ".MailService" in m:
    fail("AndroidManifest.xml still declares MailService; the background check is MailWorker now.")

# Share > Tamurt (files, photos, text) and mailto: links open a new email in Tamurt.
SHARE = """            <intent-filter>
                <action android:name="android.intent.action.SEND" />
                <category android:name="android.intent.category.DEFAULT" />
                <data android:mimeType="*/*" />
            </intent-filter>
            <intent-filter>
                <action android:name="android.intent.action.SEND_MULTIPLE" />
                <category android:name="android.intent.category.DEFAULT" />
                <data android:mimeType="*/*" />
            </intent-filter>
            <intent-filter>
                <action android:name="android.intent.action.SENDTO" />
                <category android:name="android.intent.category.DEFAULT" />
                <data android:scheme="mailto" />
            </intent-filter>
            <intent-filter>
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <category android:name="android.intent.category.BROWSABLE" />
                <data android:scheme="mailto" />
            </intent-filter>
"""
if "android.intent.action.SEND_MULTIPLE" not in m:
    main = re.search(r'<activity[^>]*android:name="\.MainActivity"[^>]*>', m, re.S)
    if not main:
        fail("AndroidManifest.xml has no .MainActivity.")
    end = m.index("</activity>", main.end())
    m = m[:end] + SHARE + "        " + m[end:]
manifest.write_text(m)
print(f"patched {manifest.relative_to(ROOT)}")

gradle = GEN / "app" / "build.gradle.kts"
g = gradle.read_text()
for dep in ("androidx.core:core-ktx:1.13.1", "androidx.work:work-runtime-ktx:2.9.1", "androidx.biometric:biometric:1.1.0"):
    if dep.rsplit(":", 1)[0] not in g:
        g2 = re.sub(r"(dependencies\s*\{\n)", lambda x: x.group(1) + f'    implementation("{dep}")\n', g, count=1)
        if g2 == g:
            fail("app/build.gradle.kts has no dependencies block.")
        g = g2
        gradle.write_text(g)
        print(f"patched {gradle.relative_to(ROOT)}: {dep}")
