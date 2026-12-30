"""Puts Tamurt's own Android parts into the project `tauri android init` made.

Run from the repository root after `npx tauri android init --ci`:
    python3 android/apply.py

- copies android/overlay/ over gen/android/ (Tamurt's Kotlin: Keystore key,
  notifications, the background mail service, MainActivity);
- adds the permissions and the service to AndroidManifest.xml;
- adds the home screen widgets;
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
    "android.permission.FOREGROUND_SERVICE",
    "android.permission.FOREGROUND_SERVICE_SPECIAL_USE",
    # only for scanning the code that moves accounts from a computer; asked for at that moment
    "android.permission.CAMERA",
    # event reminders ring on the minute, also after a restart of the phone
    "android.permission.USE_EXACT_ALARM",
    "android.permission.RECEIVE_BOOT_COMPLETED",
    # new mail reaches a sleeping phone: awake while it is fetched, and allowed in the background
    "android.permission.WAKE_LOCK",
    "android.permission.REQUEST_IGNORE_BATTERY_OPTIMIZATIONS",
]
lines = "".join(f'    <uses-permission android:name="{p}" />\n' for p in perms if p not in m)
if "android.hardware.camera" not in m:
    # phones and tablets without a camera can still install Tamurt
    lines += '    <uses-feature android:name="android.hardware.camera" android:required="false" />\n'
if lines:
    m = re.sub(r"(<manifest[^>]*>\n)", lambda x: x.group(1) + lines, m, count=1)
# Background mail: scheduled checks (MailWorker.kt, WorkManager) always, and with "Instant
# new mail" on a connection kept open by MailService (silent notice; Android requires one).
SERVICE = """        <service
            android:name=".MailService"
            android:exported="false"
            android:foregroundServiceType="specialUse">
            <property
                android:name="android.app.PROPERTY_SPECIAL_USE_FGS_SUBTYPE"
                android:value="Keeps the email app's own connection to the person's mail servers open (IMAP IDLE) so new email arrives and is announced within seconds; the person can turn it off in the app's settings." />
        </service>
        <receiver
            android:name=".MailAlarm"
            android:exported="false" />
        <receiver
            android:name=".MailActionReceiver"
            android:exported="false" />
        <receiver
            android:name=".ReminderReceiver"
            android:exported="false">
            <intent-filter>
                <action android:name="android.intent.action.BOOT_COMPLETED" />
                <action android:name="android.intent.action.MY_PACKAGE_REPLACED" />
            </intent-filter>
        </receiver>
"""
if ".MailService" not in m:
    if "</application>" not in m:
        fail("AndroidManifest.xml has no </application>.")
    m = m.replace("</application>", SERVICE + "    </application>", 1)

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
# Share > Note in Tamurt: text and pictures become a note (Notifier.receiveShare)
NOTE = """        <activity-alias
            android:name=".NoteShare"
            android:targetActivity=".MainActivity"
            android:label="Note in Tamurt"
            android:exported="true">
            <intent-filter>
                <action android:name="android.intent.action.SEND" />
                <category android:name="android.intent.category.DEFAULT" />
                <data android:mimeType="text/plain" />
                <data android:mimeType="image/*" />
            </intent-filter>
            <intent-filter>
                <action android:name="android.intent.action.SEND_MULTIPLE" />
                <category android:name="android.intent.category.DEFAULT" />
                <data android:mimeType="image/*" />
            </intent-filter>
        </activity-alias>
"""
if ".NoteShare" not in m:
    m = m.replace("</application>", NOTE + "    </application>", 1)
# The home screen widgets (Widgets.kt, res/xml/w_*.xml)
WIDGETS = "".join(f'''        <receiver
            android:name=".{cls}"
            android:exported="false"
            android:label="@string/w_{kind}_name">
            <intent-filter>
                <action android:name="android.appwidget.action.APPWIDGET_UPDATE" />
            </intent-filter>
            <meta-data
                android:name="android.appwidget.provider"
                android:resource="@xml/w_{kind}" />
        </receiver>
''' for kind, cls in (("next", "NextWidget"), ("mail", "MailWidget"), ("unread", "UnreadWidget"), ("note", "NoteWidget"), ("tasks", "TasksWidget")))
if ".NextWidget" not in m:
    m = m.replace("</application>", WIDGETS + "    </application>", 1)
if ".TaskTickReceiver" not in m:
    m = m.replace("</application>", '        <receiver android:name=".TaskTickReceiver" android:exported="false" />\n    </application>', 1)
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
