import React from "react";
import { ArrowLeft } from "lucide-react";

/** Android-style top app bar: a back arrow or a leading button, the title, then actions. */
export function PhoneTopBar({ title, onBack, lead, actions }: { title: React.ReactNode; onBack?: () => void; lead?: React.ReactNode; actions?: React.ReactNode }) {
  return (
    <header className="m3-topbar">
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
