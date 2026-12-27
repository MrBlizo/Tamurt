import React, { useEffect } from "react";
import { motion } from "motion/react";
import { X } from "lucide-react";
import { SNAP, SPRING } from "../motion";
import { HoldButton } from "./Phone";
import { LEVEL, useBack } from "../back";
import { isAndroid, isNarrow } from "../util";

export function Dialog({
  title, onClose, children, footer, width = 520, className = "",
}: { title: string; onClose: () => void; children: React.ReactNode; footer?: React.ReactNode; width?: number; className?: string }) {
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (e.key === "Escape") { e.stopPropagation(); onClose(); }
    };
    window.addEventListener("keydown", k, true);
    return () => window.removeEventListener("keydown", k, true);
  }, [onClose]);
  useBack(true, onClose, LEVEL.dialog);
  return (
    <motion.div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}
      initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0, pointerEvents: "none" }} transition={{ duration: 0.14 }}>
      <motion.div className={"dialog " + className} style={{ width }} role="dialog" aria-label={title}
        initial={{ scale: 0.95, y: 10 }} animate={{ scale: 1, y: 0 }} exit={{ scale: 0.97, y: 4 }} transition={className.includes("sheet") ? SPRING : SNAP}>
        <div className="dialog-title">
          <span>{title}</span>
          <button className="icon-btn" onClick={onClose} title="Close"><X size={16} /></button>
        </div>
        <div className="dialog-body">{children}</div>
        {footer && <div className="dialog-footer">{footer}</div>}
      </motion.div>
    </motion.div>
  );
}

export function Field({ label, children, hint }: { label: string; children: React.ReactNode; hint?: string }) {
  return (
    <label className="field">
      <span className="field-label">{label}</span>
      <span className="field-input">{children}</span>
      {hint && <span className="field-hint">{hint}</span>}
    </label>
  );
}

export function Toggle({ checked, onChange, label }: { checked: boolean; onChange: (v: boolean) => void; label: React.ReactNode }) {
  return (
    <label className="check">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} />
      <span>{label}</span>
    </label>
  );
}

/** Simple prompt dialog used for folder names etc. */
export function PromptDialog({ title, label, initial, okLabel = "OK", onOk, onClose }: { title: string; label: string; initial?: string; okLabel?: string; onOk: (v: string) => void; onClose: () => void }) {
  const [v, setV] = React.useState(initial || "");
  return (
    <Dialog title={title} onClose={onClose} width={420}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={!v.trim()} onClick={() => { onOk(v.trim()); onClose(); }}>{okLabel}</button></>}>
      <Field label={label}>
        <input autoFocus value={v} onChange={(e) => setV(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && v.trim()) { onOk(v.trim()); onClose(); } }} />
      </Field>
    </Dialog>
  );
}

const isPhone = () => isNarrow() || isAndroid;

export function ConfirmDialog({ title, text, okLabel = "OK", danger, onOk, onClose }: { title: string; text: string; okLabel?: string; danger?: boolean; onOk: () => void; onClose: () => void }) {
  // on a phone, a bottom card; things that can't be undone need the button held, not tapped
  if (isPhone()) return (
    <Dialog title={title} onClose={onClose} className="sheet confirm" width={440}
      footer={<><button className="btn" onClick={onClose}>Cancel</button>{danger
        ? <HoldButton label={`Hold to ${okLabel.toLowerCase()}`} className="danger" onDone={() => { onOk(); onClose(); }} />
        : <button autoFocus className="btn primary" onClick={() => { onOk(); onClose(); }}>{okLabel}</button>}</>}>
      <p className="confirm-text">{text}</p>
      {danger && <p className="muted small">Hold the button until it fills. Letting go early cancels.</p>}
    </Dialog>
  );
  return (
    <Dialog title={title} onClose={onClose} width={440}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button autoFocus className={"btn " + (danger ? "danger" : "primary")} onClick={() => { onOk(); onClose(); }}>{okLabel}</button></>}>
      <p className="confirm-text">{text}</p>
    </Dialog>
  );
}
