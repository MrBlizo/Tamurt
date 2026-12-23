import soft from "./sounds/soft.ogg";
import chime from "./sounds/chime.ogg";
import bell from "./sounds/bell.ogg";
import drop from "./sounds/drop.ogg";

/** The sounds an account can have for new mail; the same ones Android's notifications play. */
export const SOUNDS: [string, string][] = [["default", "Default"], ["soft", "Soft"], ["chime", "Chime"], ["bell", "Bell"], ["drop", "Drop"], ["none", "No sound"]];
const FILES: Record<string, string> = { default: soft, soft, chime, bell, drop };

export function playSound(name = "default") {
  const src = name === "none" ? "" : FILES[name] || FILES.default;
  if (src) new Audio(src).play().catch(() => { /* no sound output, or none allowed yet */ });
}

/** What the person chose for one account: paused, its sound, its alerts. */
export interface AccountPref { paused?: boolean; sound?: string; alerts?: boolean }
export interface Quiet { on: boolean; from: string; to: string; days?: number[]; favorites?: boolean }
export const QUIET: Quiet = { on: false, from: "22:00", to: "07:00", days: [0, 1, 2, 3, 4, 5, 6], favorites: true };
