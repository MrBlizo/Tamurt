// Updates from GitHub releases (MrBlizo/postwell). Each release carries a signed
// installer and latest.json; Postwell only installs files signed with its own key.
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { useSyncExternalStore } from "react";

export type UpdateState =
  | { phase: "idle" }
  | { phase: "checking" }
  | { phase: "upToDate"; at: number }
  | { phase: "downloading"; version: string; percent: number }
  | { phase: "ready"; version: string; notes: string }
  | { phase: "installing"; version: string }
  | { phase: "error"; message: string };

let state: UpdateState = { phase: "idle" };
let pending: Update | null = null;
let bannerHidden = false;
const listeners = new Set<() => void>();

function setState(next: UpdateState) {
  state = next;
  listeners.forEach((f) => f());
}

function subscribe(f: () => void) {
  listeners.add(f);
  return () => listeners.delete(f);
}

export function useUpdate(): UpdateState {
  return useSyncExternalStore(subscribe, () => state);
}

export function useBannerHidden(): boolean {
  return useSyncExternalStore(subscribe, () => bannerHidden);
}

export function hideBanner() {
  bannerHidden = true;
  listeners.forEach((f) => f());
}

/** Looks for a newer release and downloads it in the background. */
export async function checkForUpdate(manual = false) {
  if (state.phase === "checking" || state.phase === "downloading" || state.phase === "ready" || state.phase === "installing") return;
  setState({ phase: "checking" });
  try {
    const update = await check({ timeout: 30_000 });
    if (!update) {
      setState({ phase: "upToDate", at: Date.now() });
      return;
    }
    pending = update;
    let total = 0;
    let done = 0;
    setState({ phase: "downloading", version: update.version, percent: 0 });
    await update.download((ev) => {
      if (ev.event === "Started") total = ev.data.contentLength ?? 0;
      else if (ev.event === "Progress") {
        done += ev.data.chunkLength;
        const percent = total ? Math.min(99, Math.floor((done / total) * 100)) : 0;
        if (state.phase === "downloading" && percent !== state.percent) setState({ phase: "downloading", version: update.version, percent });
      }
    });
    bannerHidden = false;
    setState({ phase: "ready", version: update.version, notes: update.body ?? "" });
  } catch (e) {
    pending = null;
    // Automatic checks fail quietly (offline, GitHub unreachable); Settings > About shows the reason.
    setState(manual ? { phase: "error", message: describe(e) } : { phase: "idle" });
  }
}

/** Runs the downloaded installer; Postwell closes, updates and starts again. */
export async function installAndRestart() {
  if (!pending || state.phase !== "ready") return;
  const version = state.version;
  setState({ phase: "installing", version });
  try {
    await pending.install();
    await relaunch();
  } catch (e) {
    setState({ phase: "error", message: describe(e) });
  }
}

function describe(e: unknown): string {
  const text = String((e as any)?.message ?? e);
  if (/network|connect|dns|timed? ?out|offline/i.test(text)) return "Couldn't reach GitHub. Check your internet connection and try again.";
  if (/signature/i.test(text)) return "The update was rejected because its signature didn't match. Postwell will try again with the next release.";
  return `Update failed: ${text}`;
}
