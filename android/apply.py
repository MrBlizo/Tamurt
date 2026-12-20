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
    "android.permission.FOREGROUND_SERVICE",
    "android.permission.FOREGROUND_SERVICE_SPECIAL_USE",
    "android.permission.VIBRATE",
]
lines = "".join(f'    <uses-permission android:name="{p}" />\n' for p in perms if p not in m)
if lines:
    m = re.sub(r"(<manifest[^>]*>\n)", lambda x: x.group(1) + lines, m, count=1)
service = """        <service
            android:name=".MailService"
            android:exported="false"
            android:foregroundServiceType="specialUse">
            <property
                android:name="android.app.PROPERTY_SPECIAL_USE_FGS_SUBTYPE"
                android:value="Keeps the email app's own mail connection open so new email arrives and is announced while the app is closed; the person can turn it off in the app's settings." />
        </service>
"""
# Updates are shared with Android's installer through the FileProvider Tauri's
# template already declares (authority <app id>.fileprovider, cache folder included).
if "${applicationId}.fileprovider" not in m:
    fail("the Android template has no FileProvider any more; Tamurt's updates need one.")
if ".MailService" not in m:
    if "</application>" not in m:
        fail("AndroidManifest.xml has no </application>.")
    m = m.replace("</application>", service + "    </application>", 1)
manifest.write_text(m)
print(f"patched {manifest.relative_to(ROOT)}")

gradle = GEN / "app" / "build.gradle.kts"
g = gradle.read_text()
if "androidx.core:core-ktx" not in g:
    g2 = re.sub(r"(dependencies\s*\{\n)", r'\1    implementation("androidx.core:core-ktx:1.13.1")\n', g, count=1)
    if g2 == g:
        fail("app/build.gradle.kts has no dependencies block.")
    gradle.write_text(g2)
    print(f"patched {gradle.relative_to(ROOT)}")
