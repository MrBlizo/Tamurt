import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Check, ChevronRight } from "lucide-react";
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

export function MenuHost() {
  const [m, setM] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  useEffect(() => {
    listener = setM;
    const close = () => setM(null);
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
  if (!m) return null;
  return <MenuList items={m.items} x={m.x} y={m.y} onDone={() => setM(null)} />;
}
