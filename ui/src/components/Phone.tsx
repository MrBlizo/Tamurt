import React, { useEffect, useRef, useState } from "react";
import { animate, AnimatePresence, motion, useMotionValue, useTransform } from "motion/react";
import { ArrowLeft, Archive, Trash2, RefreshCw } from "lucide-react";

// One feel for every movement on the phone: Material's emphasized spring.
export const SPRING = { type: "spring", stiffness: 520, damping: 42, mass: 0.9 } as const;
export const SOFT = { type: "spring", stiffness: 300, damping: 34 } as const;

const buzz = (ms = 8) => { try { navigator.vibrate?.(ms); } catch { /* no vibrator */ } };

/** Android-style top app bar: a back arrow or a leading button, the title, then actions. */
export function PhoneTopBar({ title, onBack, lead, actions, className }: { title: React.ReactNode; onBack?: () => void; lead?: React.ReactNode; actions?: React.ReactNode; className?: string }) {
  return (
    <header className={"m3-topbar" + (className ? " " + className : "")}>
      {onBack ? <button className="m3-icon" title="Back" onClick={onBack}><ArrowLeft size={22} /></button> : lead}
      <h1 className="m3-title">{title}</h1>
      <span className="grow" />
      {actions}
    </header>
  );
}

/** A row of an Android list: icon, title, a line of supporting text, and what's at the end. */
export function ListRow({ icon, title, text, end, onClick }: { icon?: React.ReactNode; title: React.ReactNode; text?: React.ReactNode; end?: React.ReactNode; onClick?: () => void }) {
  return (
    <button className="m3-row" onClick={onClick}>
      {icon && <span className="m3-row-icon">{icon}</span>}
      <span className="m3-row-text"><span className="m3-row-title">{title}</span>{text && <span className="m3-row-sub">{text}</span>}</span>
      {end}
    </button>
  );
}

const RIPPLE_ON = ".m3-icon, .m3-row, .card-row, .m3-nav-item, .m3-fab, .btn, .m3-chip, .ab-card, .task-row, .folder-row, .m3-pill-search, .cat-tab, .ol-chip, .ol-sort, .theme-card";

/** Material touch ripple: a circle grows from where the finger lands. */
export function useRipple(root: React.RefObject<HTMLElement>, on: unknown = true) {
  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const down = (e: PointerEvent) => {
      const host = (e.target as HTMLElement).closest(RIPPLE_ON) as HTMLElement | null;
      if (!host || host.hasAttribute("disabled")) return;
      const r = host.getBoundingClientRect();
      const size = Math.hypot(Math.max(e.clientX - r.left, r.right - e.clientX), Math.max(e.clientY - r.top, r.bottom - e.clientY)) * 2;
      const dot = document.createElement("span");
      dot.className = "m3-ripple";
      Object.assign(dot.style, { width: `${size}px`, height: `${size}px`, left: `${e.clientX - r.left - size / 2}px`, top: `${e.clientY - r.top - size / 2}px` });
      host.appendChild(dot);
      const grow = dot.animate([{ transform: "scale(0)", opacity: 0.22 }, { transform: "scale(1)", opacity: 0.16 }], { duration: 420, easing: "cubic-bezier(.2,0,0,1)", fill: "forwards" });
      const done = () => {
        window.removeEventListener("pointerup", done); window.removeEventListener("pointercancel", done);
        grow.finished.catch(() => {}).finally(() => dot.animate([{ opacity: 0.16 }, { opacity: 0 }], { duration: 260, fill: "forwards" }).finished.then(() => dot.remove()).catch(() => dot.remove()));
      };
      window.addEventListener("pointerup", done); window.addEventListener("pointercancel", done);
    };
    el.addEventListener("pointerdown", down, { passive: true });
    return () => el.removeEventListener("pointerdown", down);
  }, [root, on]);
}

/** Plays a short entrance on an element whenever `key` changes (screen switches keep their state). */
export function useEntrance(ref: React.RefObject<HTMLElement>, key: unknown, from: Keyframe = { opacity: 0, transform: "translateY(14px) scale(.995)" }) {
  const first = useRef(true);
  useEffect(() => {
    if (first.current) { first.current = false; return; }
    ref.current?.animate([from, { opacity: 1, transform: "none" }], { duration: 340, easing: "cubic-bezier(.2,0,0,1)" });
  }, [key]);
}

/**
 * A list row you can swipe: right to archive, left to delete (Gmail's gestures).
 * Long-press picks it for selection. Vertical scrolling is left to the list.
 */
export function SwipeRow({ children, onArchive, onDelete, onLongPress, disabled }: {
  children: React.ReactNode; onArchive?: () => void; onDelete?: () => void; onLongPress?: () => void; disabled?: boolean;
}) {
  const x = useMotionValue(0);
  const wrap = useRef<HTMLDivElement>(null);
  const st = useRef({ x0: 0, y0: 0, dir: "" as "" | "h" | "v", armed: false, id: -1, press: 0 as any, long: false });
  const [side, setSide] = useState<"" | "l" | "r">("");
  const [armed, setArmed] = useState(false);
  const iconScale = useTransform(x, (v) => Math.min(1.15, 0.6 + Math.abs(v) / 220));
  const reset = () => animate(x, 0, SPRING);

  const down = (e: React.PointerEvent) => {
    if (disabled || e.pointerType === "mouse" && e.button !== 0) return;
    const s = st.current;
    Object.assign(s, { x0: e.clientX, y0: e.clientY, dir: "", armed: false, id: e.pointerId, long: false });
    clearTimeout(s.press);
    if (onLongPress) s.press = setTimeout(() => { if (!s.dir) { s.long = true; buzz(14); onLongPress(); } }, 460);
  };
  const move = (e: React.PointerEvent) => {
    const s = st.current;
    if (s.id !== e.pointerId || disabled) return;
    const dx = e.clientX - s.x0, dy = e.clientY - s.y0;
    if (!s.dir && Math.hypot(dx, dy) > 9) {
      clearTimeout(s.press);
      s.dir = Math.abs(dx) > Math.abs(dy) * 1.2 && (dx > 0 ? !!onArchive : !!onDelete) ? "h" : "v";
      if (s.dir === "h") (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    }
    if (s.dir !== "h") return;
    const w = wrap.current?.offsetWidth || 360;
    const v = dx > 0 && !onArchive ? 0 : dx < 0 && !onDelete ? 0 : dx;
    x.set(v);
    setSide(v > 0 ? "l" : v < 0 ? "r" : "");
    const on = Math.abs(v) > w * 0.3;
    if (on !== s.armed) { s.armed = on; setArmed(on); buzz(on ? 10 : 4); }
  };
  const up = (e: React.PointerEvent) => {
    const s = st.current;
    clearTimeout(s.press);
    if (s.id !== e.pointerId) return;
    s.id = -1;
    if (s.dir !== "h") return;
    const w = wrap.current?.offsetWidth || 360;
    if (s.armed) {
      const right = x.get() > 0;
      animate(x, right ? w : -w, { type: "tween", duration: 0.18, ease: [0.3, 0, 0.8, 0.15] }).then(() => {
        (right ? onArchive : onDelete)?.();
        setTimeout(() => { x.set(0); setArmed(false); setSide(""); }, 400);
      });
    } else { reset(); setArmed(false); }
  };
  // a swipe or long-press must not also count as a tap
  const clickCapture = (e: React.MouseEvent) => { const s = st.current; if (s.dir === "h" || s.long) { e.stopPropagation(); e.preventDefault(); s.long = false; s.dir = ""; } };

  return (
    <div ref={wrap} className={"swipe" + (side ? " side-" + side : "") + (armed ? " armed" : "")}>
      <div className="swipe-bg left"><motion.span style={{ scale: iconScale }}><Archive size={22} /></motion.span><b>Archive</b></div>
      <div className="swipe-bg right"><b>Delete</b><motion.span style={{ scale: iconScale }}><Trash2 size={22} /></motion.span></div>
      <motion.div className="swipe-fg" style={{ x }} onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up} onClickCapture={clickCapture}
        onContextMenu={(e) => { if (onLongPress) e.preventDefault(); }}>
        {children}
      </motion.div>
    </div>
  );
}

/** Pull down at the top of the list to check for mail, with Android's spinning disc. */
export function PullToRefresh({ busy, onRefresh, children }: { busy: boolean; onRefresh: () => void; children: React.ReactNode }) {
  const host = useRef<HTMLDivElement>(null);
  const pull = useMotionValue(0);
  const rot = useTransform(pull, (v) => v * 3.2);
  const opacity = useTransform(pull, [0, 40, 70], [0, 0.6, 1]);
  const [spinning, setSpinning] = useState(false);
  useEffect(() => { if (!busy && spinning) { setSpinning(false); animate(pull, 0, SPRING); } }, [busy]);
  useEffect(() => {
    const el = host.current;
    if (!el) return;
    let y0 = -1, active = false, fired = false;
    const scroller = () => el.querySelector(".msg-list") as HTMLElement | null;
    const start = (e: TouchEvent) => { const s = scroller(); y0 = s && s.scrollTop <= 0 ? e.touches[0].clientY : -1; active = false; fired = false; };
    const mv = (e: TouchEvent) => {
      if (y0 < 0 || spinning) return;
      const dy = e.touches[0].clientY - y0;
      if (dy <= 0) { if (active) pull.set(0); return; }
      active = true;
      const v = Math.min(110, dy * 0.45);
      pull.set(v);
      if (v > 70 && !fired) { fired = true; buzz(10); }
      if (v < 70) fired = false;
      if (e.cancelable) e.preventDefault();
    };
    const end = () => {
      if (!active) return;
      active = false;
      if (pull.get() > 70) { setSpinning(true); animate(pull, 64, SPRING); onRefresh(); setTimeout(() => setSpinning((s) => { if (s) animate(pull, 0, SPRING); return false; }), 12000); }
      else animate(pull, 0, SPRING);
    };
    el.addEventListener("touchstart", start, { passive: true });
    el.addEventListener("touchmove", mv, { passive: false });
    el.addEventListener("touchend", end);
    el.addEventListener("touchcancel", end);
    return () => { el.removeEventListener("touchstart", start); el.removeEventListener("touchmove", mv); el.removeEventListener("touchend", end); el.removeEventListener("touchcancel", end); };
  }, [spinning, onRefresh]);
  return (
    <div className="ptr" ref={host}>
      <motion.div className="ptr-disc" style={{ y: useTransform(pull, (v) => v - 48), opacity }}>
        <motion.span style={{ rotate: spinning ? undefined : rot }} className={spinning ? "spin" : ""}><RefreshCw size={20} /></motion.span>
      </motion.div>
      <motion.div className="ptr-body" style={{ y: useTransform(pull, (v) => v * 0.35) }}>{children}</motion.div>
    </div>
  );
}

/** Watches a scrolling element inside `root`: true while the person scrolls down (bars tuck away). */
export function useScrollingDown(root: React.RefObject<HTMLElement>, selector: string, resetKey?: unknown) {
  const [down, setDown] = useState(false);
  useEffect(() => {
    setDown(false);
    const el = root.current?.querySelector(selector) as HTMLElement | null;
    if (!el) return;
    let last = el.scrollTop;
    const on = () => {
      const t = el.scrollTop;
      if (t < 24) setDown(false);
      else if (t > last + 6) setDown(true);
      else if (t < last - 6) setDown(false);
      last = t;
    };
    el.addEventListener("scroll", on, { passive: true });
    return () => el.removeEventListener("scroll", on);
  }, [root, selector, resetKey]);
  return down;
}

/** Extended floating action button; shrinks to its icon while the list scrolls down. */
export function Fab({ icon, label, onClick, small, title }: { icon: React.ReactNode; label: string; onClick: () => void; small?: boolean; title?: string }) {
  return (
    <motion.button className="m3-fab" title={title || label} onClick={onClick} layout transition={SPRING}
      initial={{ scale: 0.4, opacity: 0, y: 24 }} animate={{ scale: 1, opacity: 1, y: 0 }} whileTap={{ scale: 0.94 }}>
      {icon}
      <AnimatePresence initial={false}>
        {!small && <motion.span key="l" initial={{ opacity: 0, width: 0 }} animate={{ opacity: 1, width: "auto" }} exit={{ opacity: 0, width: 0 }} transition={SPRING} className="m3-fab-label">{label}</motion.span>}
      </AnimatePresence>
    </motion.button>
  );
}

/** Navigation drawer that springs in from the left; drag it back to close. */
export function Drawer({ open, onClose, children }: { open: boolean; onClose: () => void; children: React.ReactNode }) {
  return (
    <AnimatePresence>
      {open && (
        <>
          <motion.div key="scrim" className="m3-scrim on" onClick={onClose} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.25 }} />
          <motion.aside key="drawer" className="m3-drawer on" initial={{ x: "-104%" }} animate={{ x: 0 }} exit={{ x: "-104%" }} transition={SPRING}
            drag="x" dragConstraints={{ left: -400, right: 0 }} dragElastic={{ left: 0.2, right: 0 }} dragMomentum={false}
            onDragEnd={(_, i) => { if (i.offset.x < -70 || i.velocity.x < -400) onClose(); }}>
            {children}
          </motion.aside>
        </>
      )}
    </AnimatePresence>
  );
}

/** A full screen that slides in over the one below it (the list keeps its place underneath). */
export function Sheet({ show, children, id }: { show: boolean; children: React.ReactNode; id: string | number }) {
  return (
    <AnimatePresence>
      {show && (
        <motion.div key={id} className="m3-sheet" initial={{ x: "100%", boxShadow: "0 0 0 rgba(0,0,0,0)" }} animate={{ x: 0, boxShadow: "-12px 0 32px rgba(0,0,0,.18)" }}
          exit={{ x: "100%", transition: { type: "tween", duration: 0.22, ease: [0.3, 0, 0.8, 0.15] } }} transition={SPRING}>
          {children}
        </motion.div>
      )}
    </AnimatePresence>
  );
}

/** What an empty list shows: the Tamurt mountains, a line, and maybe a hint. */
export function EmptyState({ title, text }: { title: string; text?: string }) {
  return (
    <motion.div className="m3-empty" initial={{ opacity: 0, y: 16 }} animate={{ opacity: 1, y: 0 }} transition={SOFT}>
      <svg viewBox="0 0 120 84" className="m3-empty-art" aria-hidden>
        <path d="M6 30 L34 8 L48 20 L84 2 L114 28 V74 Q114 80 108 80 H12 Q6 80 6 74 Z" fill="var(--m3-container-high)" />
        <path d="M6 30 L34 8 L48 20 L84 2 L114 28 L60 56 Z" fill="color-mix(in srgb, var(--accent) 55%, transparent)" />
        <path d="M6 74 Q50 40 114 46 V74 Q114 80 108 80 H12 Q6 80 6 74 Z" fill="color-mix(in srgb, #e8892f 70%, transparent)" />
      </svg>
      <div className="m3-empty-title">{title}</div>
      {text && <div className="m3-empty-text">{text}</div>}
    </motion.div>
  );
}

/** Material chip (filters and choices). */
export function Chip({ on, onClick, children, icon }: { on?: boolean; onClick: () => void; children: React.ReactNode; icon?: React.ReactNode }) {
  return (
    <motion.button layout className={"m3-chip" + (on ? " on" : "")} onClick={onClick} transition={SPRING} whileTap={{ scale: 0.95 }}>
      {icon}{children}
    </motion.button>
  );
}
