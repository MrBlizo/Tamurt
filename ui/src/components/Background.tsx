import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { api, errText, PhoneState } from "../api";
import { useApp } from "../store";
import { isAndroid } from "../util";

/** What this phone still has to allow so that notifications come on time. */
function useBackground() {
  const app = useApp();
  const [state, setState] = useState<PhoneState | null>(app.boot?.phone ?? null);
  useEffect(() => {
    if (!isAndroid) return;
    // back from Android's settings
    const look = () => { if (!document.hidden) api.phoneState().then(setState).catch(() => {}); };
    look();
    document.addEventListener("visibilitychange", look);
    window.addEventListener("focus", look);
    return () => { document.removeEventListener("visibilitychange", look); window.removeEventListener("focus", look); };
  }, []);
  const open = (which: string) => invoke("open_android_settings", { which }).catch((e) => app.toast(errText(e), "error"));
  return { state, open };
}

/** Settings > Notifications. */
export function RunInBackground() {
  const { state, open } = useBackground();
  if (!state) return null;
  return (
    <div className="bg-allow">
      {state.free
        ? <p className="muted small">Your phone lets Tamurt run in the background, so notifications come on time.</p>
        : <><p>Your phone may put Tamurt to sleep to save battery. Notifications are late then, or don't come.</p><button className="btn small primary" onClick={() => open("allow")}>Let Tamurt run in the background</button></>}
      {state.xiaomi && <><p className="muted small">Xiaomi, Redmi and POCO phones have one more switch: turn on Autostart for Tamurt, so new mail comes after a restart too.</p><button className="btn small" onClick={() => open("autostart")}>Open Autostart</button></>}
    </div>
  );
}

/** Phone, above the mail: asks once to be allowed in the background. */
export function LateMailCard() {
  const app = useApp();
  const { state, open } = useBackground();
  if (!isAndroid || !state || state.free || app.setting<boolean>("android.askedBackground") || app.setting<boolean>("android.instant") === false) return null;
  const done = () => app.setSetting("android.askedBackground", true);
  return (
    <div className="late-card" role="note">
      <b>Get new mail on time</b>
      <p>Your phone may put Tamurt to sleep to save battery. Allow it to run in the background and notifications come within seconds.</p>
      <div><button className="btn" onClick={done}>Not now</button><button className="btn primary" onClick={() => { open("allow"); done(); }}>Allow</button></div>
    </div>
  );
}
