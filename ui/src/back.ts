import { useEffect, useRef } from "react";

/**
 * Android's Back key: whatever opened last closes first. A screen, panel, dialog or menu
 * says with useBack that it can be closed; MainActivity.kt asks tamurtBack() on each press
 * and leaves the app only when nothing was open.
 */
interface Layer { level: number; fn: () => void }
const open: Layer[] = [];

export function goBack(): boolean {
  let top: Layer | null = null;
  for (const l of open) if (!top || l.level >= top.level) top = l;
  if (!top) return false;
  top.fn();
  return true;
}
(window as any).tamurtBack = goBack;

/** What closes first when several are open: a page of the app, a pane in it, writing, a panel over it, a dialog, a file, a menu. */
export const LEVEL = { page: 0, pane: 1, compose: 2, panel: 3, dialog: 4, viewer: 5, menu: 6 } as const;

/** While `on`, Back runs `fn`, which closes this. */
export function useBack(on: boolean, fn: () => void, level: number) {
  const now = useRef(fn);
  now.current = fn;
  useEffect(() => {
    if (!on) return;
    const l: Layer = { level, fn: () => now.current() };
    open.push(l);
    return () => { const i = open.indexOf(l); if (i >= 0) open.splice(i, 1); };
  }, [on, level]);
}
