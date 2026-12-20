import React from "react";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Download, X } from "lucide-react";
import { useApp } from "../store";
import { hideBanner, installAndRestart, useBannerHidden, useUpdate } from "../updater";

/** Shown once a new version has finished downloading in the background. */
export function UpdateBanner() {
  const u = useUpdate();
  const hidden = useBannerHidden();
  if (hidden || (u.phase !== "ready" && u.phase !== "installing")) return null;
  return (
    <div className="update-banner" role="status">
      <Download size={16} />
      <span>{u.phase === "installing" ? `Installing Tamurt ${u.version}…` : `Tamurt ${u.version} is ready to install.`}</span>
      {u.phase === "ready" && (
        <>
          <button className="btn primary small" onClick={() => installAndRestart()}>Restart now</button>
          <button className="icon-btn tiny" title="Later (it installs when you choose Restart now, or from Settings > About)" onClick={hideBanner}><X size={13} /></button>
        </>
      )}
    </div>
  );
}

// ---------------------------------------------------------------- Android: updates from GitHub releases

type ApkUpdate = { version: string; url: string; size: number; notes: string };
type ApkState = { phase: "idle" | "checking" | "none" | "found" | "downloading" | "ready" | "error"; update?: ApkUpdate; pct?: number; error?: string };

let apk: ApkState = { phase: "idle" };
const apkSubs = new Set<() => void>();
const setApk = (s: ApkState) => { apk = s; apkSubs.forEach((f) => f()); };

export function useApkUpdate(): ApkState {
  const [, force] = useState(0);
  useEffect(() => { const f = () => force((n) => n + 1); apkSubs.add(f); return () => { apkSubs.delete(f); }; }, []);
  return apk;
}

/** Looks for a newer Tamurt APK; with `download` it fetches it straight away. */
export async function checkApkUpdate(download: boolean) {
  if (apk.phase === "checking" || apk.phase === "downloading") return;
  setApk({ phase: "checking" });
  try {
    const u = await invoke<ApkUpdate | null>("apk_update_check");
    if (!u) { setApk({ phase: "none" }); return; }
    setApk({ phase: "found", update: u });
    if (download) await installApkUpdate();
  } catch (e) {
    setApk({ phase: "error", error: String(e) });
  }
}

/** Opens the new APK in the browser, which downloads it; tapping the download installs it. */
export async function installApkUpdate() {
  const u = apk.update;
  if (!u) return;
  try {
    await invoke("apk_update_install", { url: u.url });
    setApk({ phase: "ready", update: u });
  } catch (e) {
    setApk({ phase: "error", update: u, error: String(e) });
  }
}

/** Android: checks at start and twice a day; shows progress and the Install button. */
export function ApkUpdateBanner() {
  const app = useApp();
  const s = useApkUpdate();
  const auto = app.setting<boolean>("app.autoUpdate") !== false;
  useEffect(() => {
    if (!auto) return;
    const t = setTimeout(() => checkApkUpdate(false), 8000);
    const i = setInterval(() => checkApkUpdate(false), 12 * 3600_000);
    return () => { clearTimeout(t); clearInterval(i); };
  }, [auto]);
  const [hidden, setHidden] = React.useState("");
  if (!s.update || s.phase !== "found" || hidden === s.update.version) return null;
  return (
    <div className="update-banner android" role="status">
      <Download size={18} />
      <span>Tamurt {s.update.version} is out</span>
      <button className="btn small" onClick={() => setHidden(s.update!.version)}>Later</button>
      <button className="btn primary small" onClick={installApkUpdate}>Get it</button>
    </div>
  );
}
