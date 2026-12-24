import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ArrowLeft, Check, ChevronRight } from "lucide-react";
import { LEVEL, useBack } from "../back";
import { SPRING } from "../motion";
import { usePhone } from "../util";
import { shown } from "../shortcuts";

export interface MenuItem {
  label?: string;
  shortcut?: string;
  icon?: React.ReactNode;
  onClick?: () => void;
  checked?: boolean;
  radio?: boolean;
  disabled?: boolean;
  submenu?: MenuItem[] | (() => MenuItem[]);
  separator?: boolean;
  color?: string;
  header?: boolean;
}

type Listener = (m: { x: number; y: number; items: MenuItem[] } | null) => void;
let listener: Listener | null = null;

export function showMenu(x: number, y: number, items: MenuItem[]) {
  listener?.({ x, y, items });
}
export function hideMenu() {
  listener?.(null);
}
export function menuAt(el: HTMLElement, items: MenuItem[]) {
  const r = el.getBoundingClientRect();
  showMenu(r.left, r.bottom + 2, items);
}

function MenuList({ items, x, y, onDone, level = 0 }: { items: MenuItem[]; x: number; y: number; onDone: () => void; level?: number }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ x, y });
  const [sub, setSub] = useState<{ i: number; x: number; y: number } | null>(null);
  const [hi, setHi] = useState(-1);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    // its full size: while it opens, it is drawn a little smaller
    const r = { width: el.offsetWidth, height: el.offsetHeight };
    let nx = x, ny = y;
    if (nx + r.width > window.innerWidth - 4) nx = level > 0 ? x - r.width - 200 : window.innerWidth - r.width - 4;
    if (ny + r.height > window.innerHeight - 4) ny = Math.max(4, window.innerHeight - r.height - 4);
    setPos({ x: Math.max(4, nx), y: ny });
  }, [x, y, level]);
  const openSub = (i: number, el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    setSub({ i, x: r.right - 2, y: r.top - 4 });
  };
  return (
    <>
      <div className="menu" ref={ref} style={{ left: pos.x, top: pos.y }} onMouseDown={(e) => e.stopPropagation()} onContextMenu={(e) => e.preventDefault()}>
        {items.map((it, i) =>
          it.separator ? (
            <div key={i} className="menu-sep" />
          ) : it.header ? (
            <div key={i} className="menu-header">{it.label}</div>
          ) : (
            <div
              key={i}
              className={"menu-item" + (it.disabled ? " disabled" : "") + (hi === i ? " hi" : "")}
              onMouseEnter={(e) => {
                setHi(i);
                if (it.submenu && !it.disabled) openSub(i, e.currentTarget);
                else setSub(null);
              }}
              onClick={(e) => {
                if (it.disabled) return;
                if (it.submenu) { openSub(i, e.currentTarget); return; }
                onDone();
                it.onClick?.();
              }}
            >
              <span className="menu-check">{it.checked ? (it.radio ? <span className="radio-dot" /> : <Check size={14} />) : it.icon ?? null}</span>
              {it.color && <span className="tag-dot" style={{ background: it.color }} />}
              <span className="menu-label">{it.label}</span>
              {it.shortcut && <span className="menu-shortcut">{shown(it.shortcut)}</span>}
              {it.submenu && <ChevronRight size={14} className="menu-arrow" />}
            </div>
          )
        )}
      </div>
      {sub && items[sub.i]?.submenu && (
        <MenuList
          items={typeof items[sub.i].submenu === "function" ? (items[sub.i].submenu as () => MenuItem[])() : (items[sub.i].submenu as MenuItem[])}
          x={sub.x}
          y={sub.y}
          onDone={onDone}
          level={level + 1}
        />
      )}
    </>
  );
}

const subOf = (it: MenuItem) => (typeof it.submenu === "function" ? it.submenu() : it.submenu || []);

/** A phone's menu: a sheet from the bottom with rows a finger can hit. A submenu takes the sheet's place. */
function MenuSheet({ items, onClose }: { items: MenuItem[]; onClose: () => void }) {
  const [path, setPath] = useState<{ title: string; items: MenuItem[] }[]>([]);
  const up = () => (path.length ? setPath((p) => p.slice(0, -1)) : onClose());
  useBack(true, up, LEVEL.menu);
  // the keyboard would cover the sheet
  useEffect(() => { (document.activeElement as HTMLElement | null)?.blur?.(); }, []);
  const at = path[path.length - 1], list = at?.items || items;
  // no lines at the edges, nor two in a row
  const rows = list.filter((it, i) => !it.separator || (i > 0 && i < list.length - 1 && !list[i - 1].separator));
  return (
    <>
      <motion.div className="m3-scrim menu-scrim on" onClick={onClose} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} />
      <motion.div className="menu-sheet" role="menu" initial={{ y: "100%" }} animate={{ y: 0 }} exit={{ y: "100%", transition: { duration: 0.18 } }} transition={SPRING}>
        {at ? <button className="menu-up" onClick={up}><ArrowLeft size={21} /><span>{at.title}</span></button> : <div className="m3-handle" />}
        <div className="menu-rows" key={path.length + (at?.title || "")}>
          {rows.map((it, i) => it.separator ? <div key={i} className="menu-sep" /> : it.header ? <div key={i} className="menu-header">{it.label}</div> : (
            <button key={i} role="menuitem" className={"menu-item" + (it.checked ? " checked" : "")} disabled={it.disabled} onClick={() => {
              if (it.submenu) { setPath((p) => [...p, { title: (it.label || "").replace(/\.\.\.$/, ""), items: subOf(it) }]); return; }
              onClose();
              it.onClick?.();
            }}>
              {it.color && <span className="tag-dot" style={{ background: it.color }} />}
              <span className="menu-label">{(it.label || "").replace(/\.\.\.$/, "")}</span>
              {/* a time is worth showing; keyboard shortcuts are not */}
              {it.shortcut && /\d:\d\d/.test(it.shortcut) && <span className="menu-shortcut">{it.shortcut}</span>}
              {it.checked && <Check size={20} />}
              {it.submenu && <ChevronRight size={19} className="menu-arrow" />}
            </button>
          ))}
        </div>
      </motion.div>
    </>
  );
}

export function MenuHost() {
  const phone = usePhone();
  const [m, setM] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  useEffect(() => {
    listener = setM;
    // on a phone the closing keyboard resizes the page: that is no reason to close
    const close = () => { if (!window.matchMedia("(max-width: 700px)").matches) setM(null); };
    const key = (e: KeyboardEvent) => e.key === "Escape" && setM(null);
    window.addEventListener("mousedown", close);
    window.addEventListener("blur", close);
    window.addEventListener("keydown", key);
    window.addEventListener("resize", close);
    return () => {
      listener = null;
      window.removeEventListener("mousedown", close);
      window.removeEventListener("blur", close);
      window.removeEventListener("keydown", key);
      window.removeEventListener("resize", close);
    };
  }, []);
  if (phone) return <AnimatePresence>{m && <MenuSheet key="menu" items={m.items} onClose={() => setM(null)} />}</AnimatePresence>;
  if (!m) return null;
  return <MenuList items={m.items} x={m.x} y={m.y} onDone={() => setM(null)} />;
}
