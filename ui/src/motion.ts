/** One feel for every movement in Tamurt, and the switch that calms it. */

export const SPRING = { type: "spring", stiffness: 520, damping: 42, mass: 0.9 } as const;
export const SOFT = { type: "spring", stiffness: 300, damping: 34 } as const;
/** Desktop: quick and quiet, a mouse needs less than a finger. */
export const SNAP = { type: "spring", stiffness: 700, damping: 48, mass: 0.8 } as const;
export const EASE = [0.2, 0, 0, 1] as const;

let level: "full" | "reduced" = "full";
const media = typeof window !== "undefined" ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;

export function setMotion(v: string) {
  level = v === "reduced" ? "reduced" : "full";
  document.documentElement.classList.toggle("calm", calm());
}
/** True when the person (in Tamurt or in the system's settings) asked for less movement. */
export const calm = () => level === "reduced" || !!media?.matches;

/** When a swiped row last folded itself away, so the list does not slide the gap shut twice. */
export const folded = { at: 0 };
/** Where the last tapped row was: the email opens out of it. */
export const origin: { rect: DOMRect | null } = { rect: null };
