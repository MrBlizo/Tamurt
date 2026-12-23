import React, { useEffect, useLayoutEffect, useRef } from "react";
import { api } from "../../api";
import { useMailActions } from "../../mailActions";

/**
 * An email's text in its sealed frame, as tall as the text itself, so the whole page scrolls as one.
 * A wide email is made a little smaller to fit; what still doesn't fit scrolls sideways.
 */
export function MailFrame({ doc, zoom, frame, smallest = 0.7 }: { doc: string; zoom: number; frame?: React.RefObject<HTMLIFrameElement>; smallest?: number }) {
  const actions = useMailActions();
  const mine = useRef<HTMLIFrameElement>(null);
  const ref = frame || mine;
  const box = useRef<HTMLDivElement>(null);
  const width = useRef(0);
  const watch = useRef<ResizeObserver | null>(null);

  const fit = () => {
    const f = ref.current, wrap = box.current, d = f?.contentDocument, b = d?.body;
    if (!f || !wrap || !d || !b || !wrap.clientWidth) return;
    // measured in a frame without height: an email that asks for "the whole window" can't grow for ever
    f.style.height = "0px";
    (b.style as any).zoom = `${zoom}%`;
    const root = d.documentElement, room = root.clientWidth;
    if (root.scrollWidth > room + 2) (b.style as any).zoom = `${zoom * Math.max(smallest, (room / root.scrollWidth) * 0.995)}%`;
    const bar = root.scrollWidth > room + 2 ? 14 : 0;
    const h = Math.min(400_000, Math.ceil(root.scrollHeight) + bar);
    f.style.height = "100%";
    if (wrap.style.height !== `${h}px`) wrap.style.height = `${h}px`;
    // parts sized by the frame itself can still need more: once, never in circles
    if (root.scrollHeight > h + 2) wrap.style.height = `${Math.min(400_000, root.scrollHeight + bar)}px`;
  };

  const onLoad = () => {
    const d = ref.current?.contentDocument;
    if (!d?.body) return;
    d.addEventListener("click", (e) => {
      const a = (e.target as HTMLElement).closest("a");
      if (!a?.getAttribute("href")) return;
      e.preventDefault();
      const href = a.getAttribute("href")!;
      if (href.startsWith("mailto:")) actions.newMessage(undefined, [decodeURIComponent(href.slice(7).split("?")[0])]);
      else if (/^https?:/.test(href)) api.openExternal(href).catch(() => {});
    });
    // let shortcuts work while the email's text has focus
    d.addEventListener("keydown", (e) => { window.dispatchEvent(new KeyboardEvent("keydown", { key: e.key, code: e.code, ctrlKey: e.ctrlKey, shiftKey: e.shiftKey, altKey: e.altKey, bubbles: true })); });
    // pictures arrive later and change the height
    d.addEventListener("load", fit, true);
    fit();
    watch.current?.disconnect();
    watch.current = new ResizeObserver(() => fit());
    watch.current.observe(d.body);
  };

  useLayoutEffect(() => { if (box.current) width.current = box.current.clientWidth; }, []);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => { if (el.clientWidth !== width.current) { width.current = el.clientWidth; fit(); } });
    ro.observe(el);
    return () => { ro.disconnect(); watch.current?.disconnect(); };
  }, [doc, zoom]);

  return <div className="msg-frame-box" ref={box}><iframe ref={ref} className="msg-frame" title="Message body" sandbox="allow-same-origin" srcDoc={doc} onLoad={onLoad} /></div>;
}
