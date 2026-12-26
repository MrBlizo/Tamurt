import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { api, errText } from "../api";
import { useApp } from "../store";
import { isAndroid } from "../util";
import { installAndRestart, useUpdate } from "../updater";

/** A new version is announced by a notification of the system (src/apk_update.rs `update_notice`).
 *  Its buttons end up here. */
export function UpdateNotice() {
  const app = useApp();
  const win = useUpdate(), apk = useApkUpdate();
  const auto = app.setting<boolean>("app.autoUpdate") !== false;
  // Android looks here, at start and twice a day; Windows in App.tsx
  useEffect(() => {
    if (!isAndroid || !auto) return;
    const t = setTimeout(() => checkApkUpdate(false), 8000);
    const i = setInterval(() => checkApkUpdate(false), 12 * 3600_000);
    return () => { clearTimeout(t); clearInterval(i); };
  }, [auto]);
  const version = isAndroid ? (apk.phase === "found" ? apk.update!.version : "") : win.phase === "ready" ? win.version : "";
  const install = async () => {
    if (app.composes.length || await api.draftsOpen().catch(() => false)) { app.toast("You are writing an email. Send it, or save and close it, then update in Settings > About and updates.", "error"); return; }
    app.toast("Installing the new version. Tamurt starts again by itself.", "info");
    const why = await installAndRestart();
    if (why) app.toast(why, "error");
  };
  const page = () => app.openTab({ id: "settings", kind: "settings", title: "Settings", params: { section: "about", n: Date.now() } });
  const act = useRef({ install, page });
  act.current = { install, page };
  useEffect(() => {
    if (!version) return;
    api.updateNotice(version, (isAndroid && apk.update?.url) || "").catch((e) => {
      // notifications are off: say it here, or nobody would know
      if (errText(e) === "blocked") app.toast(`Tamurt ${version} is ${isAndroid ? "out" : "ready"}.`, "info", { label: isAndroid ? "Download" : "Restart now", run: () => (isAndroid ? installApkUpdate() : act.current.install()) }, 60_000);
    });
  }, [version]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const offs = [listen("update-install", () => act.current.install()), listen("open-updates", () => act.current.page())];
    return () => offs.forEach((p) => p.then((f) => f()).catch(() => {}));
  }, []);
  return null;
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
