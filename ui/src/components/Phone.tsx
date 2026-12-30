import React, { createContext, useContext, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { animate, AnimatePresence, motion, useMotionValue, useMotionValueEvent, useTransform } from "motion/react";
import { ArrowLeft, Archive, Check, Trash2 } from "lucide-react";
import { useWide } from "../util";
import { calm, EASE, folded, origin, SOFT, SPRING } from "../motion";
import { sunrise, tileSweep } from "../scene";

export { SOFT, SPRING };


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

const GREEN = ["#0f6b5c", "#1fa77f", "#f2b45a"], RED = ["#8f2230", "#d0453c", "#f0935a"];

/**
 * A list row you can swipe: right to archive, left to delete (Gmail's gestures).
 * Colour spreads behind the row in diamond tiles, a ring closes around the icon when letting go
 * will act, and the row then folds away. Long-press picks it. Vertical scrolling is left to the list.
 */
export function SwipeRow({ children, onArchive, onDelete, onLongPress, disabled }: {
  children: React.ReactNode; onArchive?: () => void; onDelete?: () => void; onLongPress?: () => void; disabled?: boolean;
}) {
  const x = useMotionValue(0);
  const wrap = useRef<HTMLDivElement>(null);
  const cv = useRef<HTMLCanvasElement>(null);
  const st = useRef({ x0: 0, y0: 0, dir: "" as "" | "h" | "v", armed: false, id: -1, press: 0 as any, long: false, w: 360, h: 72 });
  const [side, setSide] = useState<"" | "l" | "r">("");
  const [armed, setArmed] = useState(false);
  const progress = useTransform(x, (v) => Math.min(1, Math.abs(v) / (st.current.w * 0.3)));
  const label = useTransform(progress, [0.45, 1], [0, 1]);
  const labelX = useTransform(x, (v) => (v > 0 ? -1 : 1) * 14 * (1 - Math.min(1, Math.abs(v) / (st.current.w * 0.3))));
  useMotionValueEvent(x, "change", (v) => {
    const c = cv.current, s = st.current;
    if (c) tileSweep(c, s.w, s.h, Math.abs(v), v >= 0 ? "left" : "right", v >= 0 ? GREEN : RED);
  });
  const reset = () => animate(x, 0, SPRING).then(() => setSide(""));

  const down = (e: React.PointerEvent) => {
    if (disabled || e.pointerType === "mouse" && e.button !== 0) return;
    const s = st.current;
    Object.assign(s, { x0: e.clientX, y0: e.clientY, dir: "", armed: false, id: e.pointerId, long: false, w: wrap.current?.offsetWidth || 360, h: wrap.current?.offsetHeight || 72 });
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
    const v = dx > 0 && !onArchive ? 0 : dx < 0 && !onDelete ? 0 : dx;
    x.set(v);
    setSide(v > 0 ? "l" : v < 0 ? "r" : "");
    const on = Math.abs(v) > s.w * 0.3;
    if (on !== s.armed) { s.armed = on; setArmed(on); buzz(on ? 12 : 4); }
  };
  const up = (e: React.PointerEvent) => {
    const s = st.current;
    clearTimeout(s.press);
    if (s.id !== e.pointerId) return;
    s.id = -1;
    if (s.dir !== "h") return;
    if (!s.armed || e.type === "pointercancel") { reset(); setArmed(false); return; }
    const right = x.get() > 0, el = wrap.current;
    // the colour runs across the row, the row folds, and only then does the email leave the list
    animate(x, right ? s.w + 80 : -s.w - 80, { type: "tween", duration: calm() ? 0.01 : 0.24, ease: [0.2, 0, 0, 1] }).then(async () => {
      if (el && !calm()) {
        await new Promise((r) => setTimeout(r, 90));
        await animate(el, { height: 0, opacity: 0.4 }, { duration: 0.22, ease: [0.3, 0, 0, 1] });
      }
      folded.at = Date.now();
      (right ? onArchive : onDelete)?.();
      // still here (the action failed or was refused): put the row back
      setTimeout(() => { x.set(0); setArmed(false); setSide(""); if (el) { el.style.height = ""; el.style.opacity = ""; } }, 700);
    });
  };
  // a swipe or long-press must not also count as a tap
  const clickCapture = (e: React.MouseEvent) => { const s = st.current; if (s.dir === "h" || s.long) { e.stopPropagation(); e.preventDefault(); s.long = false; s.dir = ""; } };

  return (
    <div ref={wrap} className={"swipe" + (side ? " side-" + side : "") + (armed ? " armed" : "")}>
      {side && <canvas ref={cv} className="swipe-tiles" aria-hidden />}
      {side && (
        <div className={"swipe-bg " + (side === "l" ? "left" : "right")}>
          <span className="swipe-icon">
            <svg viewBox="0 0 44 44" aria-hidden><motion.circle cx="22" cy="22" r="19" style={{ pathLength: progress }} transform="rotate(-90 22 22)" /></svg>
            <motion.span key={String(armed)} initial={armed ? { scale: 0.6, rotate: -14 } : false} animate={{ scale: 1, rotate: 0 }} transition={{ type: "spring", stiffness: 700, damping: 16 }}>
              {armed ? <Check size={21} strokeWidth={2.6} /> : side === "l" ? <Archive size={20} /> : <Trash2 size={20} />}
            </motion.span>
          </span>
          <motion.b style={{ opacity: label, x: labelX }}>{side === "l" ? "Archive" : "Delete"}</motion.b>
        </div>
      )}
      <motion.div className="swipe-fg" style={{ x }} onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up} onClickCapture={clickCapture}
        onContextMenu={(e) => { if (onLongPress) e.preventDefault(); }}>
        {children}
      </motion.div>
    </div>
  );
}

const PULL_AT = 84, HOLD_H = 96;

/** Pull down at the top of the list to check for mail: the sun comes up over Tamurt's mountains. */
export function PullToRefresh({ busy, result, onRefresh, children }: { busy: boolean; result?: string; onRefresh: () => void; children: React.ReactNode }) {
  const host = useRef<HTMLDivElement>(null);
  const cv = useRef<HTMLCanvasElement>(null);
  const pull = useMotionValue(0);
  const [phase, setPhase] = useState<"" | "pull" | "ready" | "busy" | "done">("");
  const ph = useRef(phase); ph.current = phase;
  const doneAt = useRef(0);
  const draw = () => {
    const c = cv.current, el = host.current;
    if (!c || !el) return;
    const h = pull.get(), dark = !!el.closest(".theme-dark");
    const done = doneAt.current ? Math.min(1, (performance.now() - doneAt.current) / 420) : 0;
    c.style.height = `${Math.max(0, h)}px`;
    sunrise(c, el.offsetWidth, Math.max(0, h), { pull: h, ready: Math.min(1.15, h / PULL_AT), busy: ph.current === "busy", time: calm() ? 0 : performance.now(), done, dark });
  };
  useMotionValueEvent(pull, "change", draw);
  // the sun shines only while mail is being checked: no frames are drawn at rest
  useEffect(() => {
    if (phase !== "busy" && phase !== "done") return;
    let id = 0;
    const loop = () => { draw(); id = requestAnimationFrame(loop); };
    loop();
    return () => cancelAnimationFrame(id);
  }, [phase]);
  const close = () => animate(pull, 0, { type: "spring", stiffness: 260, damping: 30 }).then(() => { if (ph.current !== "pull") setPhase(""); doneAt.current = 0; });
  const started = useRef(0);
  const finish = () => {
    if (ph.current !== "busy") return;
    doneAt.current = performance.now(); setPhase("done"); buzz(8);
    setTimeout(close, 620);
  };
  useEffect(() => {
    if (busy || phase !== "busy") return;
    // long enough to see that it did check
    const t = setTimeout(finish, Math.max(0, 700 - (Date.now() - started.current)));
    return () => clearTimeout(t);
  }, [busy, phase]);
  useEffect(() => {
    const el = host.current;
    if (!el) return;
    let y0 = -1, active = false, fired = false;
    const scroller = () => el.querySelector(".msg-list") as HTMLElement | null;
    const locked = () => ph.current === "busy" || ph.current === "done";
    const start = (e: TouchEvent) => { const s = scroller(); y0 = s && s.scrollTop <= 0 && !locked() ? e.touches[0].clientY : -1; active = false; fired = false; };
    const mv = (e: TouchEvent) => {
      if (y0 < 0 || locked()) return;
      const dy = e.touches[0].clientY - y0;
      if (dy <= 6) { if (active) pull.set(0); return; }
      if (!active) { active = true; setPhase("pull"); }
      // the further it goes, the harder it pulls back
      const v = 170 * (1 - Math.exp(-(dy - 6) / 210));
      pull.set(v);
      if (v > PULL_AT !== fired) { fired = v > PULL_AT; setPhase(fired ? "ready" : "pull"); buzz(fired ? 14 : 4); }
      if (e.cancelable) e.preventDefault();
    };
    const end = () => {
      if (!active) return;
      active = false;
      if (pull.get() > PULL_AT) {
        started.current = Date.now(); setPhase("busy");
        animate(pull, HOLD_H, { type: "spring", stiffness: 320, damping: 26 });
        onRefresh();
        setTimeout(finish, 15000);
      } else { setPhase(""); close(); }
    };
    el.addEventListener("touchstart", start, { passive: true });
    el.addEventListener("touchmove", mv, { passive: false });
    el.addEventListener("touchend", end);
    el.addEventListener("touchcancel", end);
    return () => { el.removeEventListener("touchstart", start); el.removeEventListener("touchmove", mv); el.removeEventListener("touchend", end); el.removeEventListener("touchcancel", end); };
  }, [onRefresh]);
  const words = { "": "", pull: "Pull to check for mail", ready: "Let go", busy: "Checking for mail", done: result || "Up to date" }[phase];
  return (
    <div className="ptr" ref={host}>
      <canvas ref={cv} className="ptr-scene" aria-hidden />
      <div className="ptr-words" role="status">
        <AnimatePresence mode="popLayout" initial={false}>
          {words && <motion.span key={words} initial={{ y: 10, opacity: 0 }} animate={{ y: 0, opacity: 1 }} exit={{ y: -10, opacity: 0 }} transition={SPRING}>{words}</motion.span>}
        </AnimatePresence>
      </div>
      <motion.div className="ptr-body" style={{ y: pull }}>{children}</motion.div>
    </div>
  );
}

/**
 * A button for things that can't be undone: hold it until it fills. Letting go early cancels.
 * Keyboards and screen readers press it once, since a held key means nothing to them.
 */
export function HoldButton({ label, holding = "Keep holding…", done = "Done", ms = 900, onDone, className = "" }: { label: string; holding?: string; done?: string; ms?: number; onDone: () => void; className?: string }) {
  const fill = useMotionValue(0);
  // a wave front instead of a straight edge
  const clip = useTransform(fill, (v) => {
    const x = v * 116 - 8, bend = 7 * Math.sin(Math.min(1, v) * Math.PI);
    return `polygon(0 0, ${x - bend}% 0, ${x + bend * 0.4}% 25%, ${x + bend}% 50%, ${x + bend * 0.4}% 75%, ${x - bend}% 100%, 0 100%)`;
  });
  const [state, setState] = useState<"" | "hold" | "done">("");
  const run = useRef<{ stop: () => void } | null>(null);
  const ticks = useRef<any>(0);
  const finish = () => { clearInterval(ticks.current); setState("done"); buzz(28); setTimeout(onDone, calm() ? 0 : 260); };
  const start = (e: React.PointerEvent) => {
    if (state === "done" || (e.pointerType === "mouse" && e.button !== 0)) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    setState("hold"); buzz(6);
    ticks.current = setInterval(() => buzz(4), 130);
    run.current = animate(fill, 1, { type: "tween", duration: (ms / 1000) * (1 - fill.get()), ease: "linear", onComplete: finish });
  };
  const stop = () => {
    clearInterval(ticks.current);
    if (state !== "hold" || fill.get() >= 1) return;
    run.current?.stop(); setState("");
    animate(fill, 0, SOFT);
  };
  useEffect(() => () => clearInterval(ticks.current), []);
  const text = state === "done" ? done : state === "hold" ? holding : label;
  return (
    <motion.button className={"hold-btn " + className + (state ? " " + state : "")} onPointerDown={start} onPointerUp={stop} onPointerCancel={stop} onContextMenu={(e) => e.preventDefault()}
      onClick={(e) => { if (e.detail === 0 && state !== "done") { fill.set(1); finish(); } }}
      animate={{ scale: state === "hold" ? 0.97 : state === "done" ? [1.06, 1] : 1 }} transition={state === "done" ? { duration: 0.3 } : SPRING}>
      <span className="hold-text">{text}</span>
      <motion.span className="hold-fill" style={{ clipPath: clip, WebkitClipPath: clip }} aria-hidden><span className="hold-text">{text}</span></motion.span>
    </motion.button>
  );
}

export interface BarTab { key: string; label: string; icon: React.ReactNode }

/** Bottom sheet for the navigation bar: drag tabs to reorder them, up to put away, down to add. */
export function ArrangeTabs({ all, bar, onChange, onClose, min = 3, max = 5, locked = "mail" }: { all: BarTab[]; bar: string[]; onChange: (bar: string[]) => void; onClose: () => void; min?: number; max?: number; locked?: string }) {
  const [order, setOrder] = useState(bar);
  const [drag, setDrag] = useState<{ key: string; dx: number; dy: number; w: number; h: number } | null>(null);
  const [note, setNote] = useState("");
  const px = useMotionValue(0), py = useMotionValue(0);
  const barRef = useRef<HTMLDivElement>(null);
  const cur = useRef(order); cur.current = order;
  const by = (k: string) => all.find((t) => t.key === k)!;
  const place = (k: string, cx: number, cy: number) => {
    const r = barRef.current!.getBoundingClientRect();
    const inBar = cy > r.top - 26;
    const now = cur.current, rest = now.filter((x) => x !== k), was = now.includes(k);
    let next = now;
    if (inBar) {
      if (!was && now.length >= max) { setNote(`The bar holds ${max} tabs. Drag one up first.`); return; }
      const n = rest.length + 1, i = Math.max(0, Math.min(rest.length, Math.floor(((cx - r.left) / r.width) * n)));
      next = [...rest.slice(0, i), k, ...rest.slice(i)];
    } else if (was) {
      if (k === locked) { setNote("Mail always stays in the bar."); return; }
      if (now.length <= min) { setNote(`The bar needs at least ${min} tabs.`); return; }
      next = rest;
    }
    if (next.join() !== now.join()) { setNote(""); setOrder(next); cur.current = next; buzz(6); }
  };
  const down = (k: string) => (e: React.PointerEvent) => {
    if (e.pointerType === "mouse" && e.button !== 0) return;
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const g = { key: k, dx: e.clientX - r.left, dy: e.clientY - r.top, w: r.width, h: r.height };
    const x0 = e.clientX, y0 = e.clientY; let on = false;
    pressed.current = k;
    px.set(r.left); py.set(r.top);
    const mv = (m: PointerEvent) => {
      if (!on) { if (Math.hypot(m.clientX - x0, m.clientY - y0) < 5) return; on = true; pressed.current = ""; buzz(10); setDrag(g); }
      px.set(m.clientX - g.dx); py.set(m.clientY - g.dy);
      place(k, m.clientX, m.clientY);
    };
    const end = () => {
      window.removeEventListener("pointermove", mv); window.removeEventListener("pointerup", end); window.removeEventListener("pointercancel", end);
      if (!on) return;
      const slot = document.querySelector(`[data-arr="${k}"]`)?.getBoundingClientRect();
      if (!slot) { setDrag(null); return; }
      // it flies into its place
      Promise.all([animate(px, slot.left, SPRING), animate(py, slot.top, SPRING)]).then(() => setDrag(null));
    };
    window.addEventListener("pointermove", mv); window.addEventListener("pointerup", end); window.addEventListener("pointercancel", end);
  };
  // without dragging: a tap or Enter moves a tab in or out
  // (letting go of the long press that opened this sheet is not a tap on the tab under the finger)
  const pressed = useRef("");
  const toggle = (k: string) => (e: React.MouseEvent) => {
    if (drag || (e.detail !== 0 && pressed.current !== k)) return;
    pressed.current = "";
    const now = cur.current;
    if (now.includes(k)) { if (k === locked) setNote("Mail always stays in the bar."); else if (now.length <= min) setNote(`The bar needs at least ${min} tabs.`); else { setNote(""); setOrder(now.filter((x) => x !== k)); } }
    else if (now.length >= max) setNote(`The bar holds ${max} tabs. Drag one up first.`);
    else { setNote(""); setOrder([...now, k]); }
  };
  const tile = (k: string, inBar: boolean) => (
    <motion.button key={k} layout layoutId={"arr-" + k} data-arr={k} className={"arr-tile" + (inBar ? " in" : "") + (drag?.key === k ? " ghost" : "")} transition={SPRING}
      onPointerDown={down(k)} onClick={toggle(k)} title={inBar ? `${by(k).label}: in the bar` : `${by(k).label}: not in the bar`}>
      {by(k).icon}<span>{by(k).label}</span>
    </motion.button>
  );
  return (
    <>
      <motion.div className="m3-scrim on" onClick={onClose} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} />
      <motion.div className="m3-accounts arr-sheet" role="dialog" aria-label="Arrange tabs" initial={{ y: "100%" }} animate={{ y: 0 }} exit={{ y: "100%" }} transition={SPRING}>
        <div className="m3-handle" />
        <h2>Arrange tabs</h2>
        <p>Drag tabs to reorder them. Drag one up to put it away, or down to add it.</p>
        <div className="arr-label">Not in the bar</div>
        <div className="arr-tray">{all.filter((t) => !order.includes(t.key)).map((t) => tile(t.key, false))}</div>
        <div className="arr-bar" ref={barRef}>{order.map((k) => tile(k, true))}</div>
        <div className="arr-foot"><span className="arr-note" role="status">{note}</span><button className="btn primary" onClick={() => { onChange(order); onClose(); }}>Done</button></div>
        {drag && createPortal(
          <motion.div className="arr-tile in lifted" style={{ x: px, y: py, width: drag.w, height: drag.h }} initial={{ scale: 1 }} animate={{ scale: 1.12 }} transition={SPRING}>
            {by(drag.key).icon}<span>{by(drag.key).label}</span>
          </motion.div>, document.querySelector(".phone-ui") || document.body)}
      </motion.div>
    </>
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

/** Whether the page around is the one on the screen (all open pages stay in the document). */
export const OnScreen = createContext(true);

/** Extended floating action button; shrinks to its icon while the list scrolls down. On a tablet it stands on top of the bar at the side. */
export function Fab({ icon, label, onClick, small, title }: { icon: React.ReactNode; label: string; onClick: () => void; small?: boolean; title?: string }) {
  const wide = useWide(), shown = useContext(OnScreen);
  const [rail, setRail] = useState<HTMLElement | null>(null);
  useEffect(() => { setRail(wide && shown ? document.getElementById("rail-act") : null); }, [wide, shown]);
  if (wide) return rail && createPortal(<motion.button className="m3-fab in-rail" title={title || label} aria-label={title || label} onClick={onClick} transition={SPRING} initial={{ scale: 0.6, opacity: 0 }} animate={{ scale: 1, opacity: 1 }} whileTap={{ scale: 0.94 }}>{icon}</motion.button>, rail);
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

/** A full screen that opens out of the row that was tapped (or slides in when there is none), and closes back into it. */
export function Sheet({ show, children, id }: { show: boolean; children: React.ReactNode; id: string | number }) {
  const from = () => {
    const r = origin.rect, host = document.querySelector(".m3-content")?.getBoundingClientRect();
    if (!r || !host || calm()) return null;
    const top = Math.max(0, r.top - host.top), bottom = Math.max(0, host.bottom - r.bottom);
    return `inset(${top}px 8px ${bottom}px 8px round 20px)`;
  };
  const clip = show ? from() : null;
  const kept = useRef<string | null>(null);
  if (show && clip) kept.current = clip;
  const c = kept.current;
  return (
    <AnimatePresence>
      {show && (
        <motion.div key={id} className="m3-sheet" transition={{ duration: 0.4, ease: EASE }}
          initial={c ? { clipPath: c } : { x: "100%" }}
          animate={c ? { clipPath: "inset(0px 0px 0px 0px round 0px)" } : { x: 0 }}
          exit={c ? { clipPath: c, opacity: [1, 1, 0], transition: { duration: 0.26, ease: EASE } } : { x: "100%", transition: { duration: 0.22, ease: EASE } }}>
          <motion.div className="m3-sheet-in" initial={c ? { opacity: 0, y: 14 } : false} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.24, ease: EASE }}>{children}</motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

/** What an empty list shows: the Tamurt mountains, a line, and maybe a hint. */
/** Tamurt's envelope with its hills, for places with nothing to show. */
export function EnvelopeArt() {
  return (
    <svg viewBox="0 0 120 84" className="m3-empty-art" aria-hidden>
      <path d="M6 30 L34 8 L48 20 L84 2 L114 28 V74 Q114 80 108 80 H12 Q6 80 6 74 Z" fill="var(--m3-container-high, var(--sunken))" />
      <path d="M6 30 L34 8 L48 20 L84 2 L114 28 L60 56 Z" fill="color-mix(in srgb, var(--accent) 55%, transparent)" />
      <path d="M6 74 Q50 40 114 46 V74 Q114 80 108 80 H12 Q6 80 6 74 Z" fill="color-mix(in srgb, #e8892f 70%, transparent)" />
    </svg>
  );
}

export function EmptyState({ title, text }: { title: string; text?: string }) {
  return (
    <motion.div className="m3-empty" initial={{ opacity: 0, y: 16 }} animate={{ opacity: 1, y: 0 }} transition={SOFT}>
      <EnvelopeArt />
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
