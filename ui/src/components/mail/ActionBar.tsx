import React, { useState } from "react";
import {
  Archive, AlarmClock, ArrowDown, CalendarPlus, ListTodo, ArrowUp, BellOff, Check, ChevronDown, FileDown, Flame, Forward, FolderInput, GripVertical, Mail, MoreHorizontal, Pencil, Pin, Printer,
  Reply, ReplyAll, Star, StickyNote, Tag as TagIcon, Trash2, X, Zap, type LucideIcon } from "lucide-react";
import { Reorder, useDragControls } from "motion/react";
import { MsgHeader } from "../../api";
import { DEFAULTS, useApp } from "../../store";
import { useMailActions } from "../../mailActions";
import { useSnooze } from "../Productivity";
import { editNote, useQuickSteps } from "../Everyday";
import { MenuItem, menuAt, showMenu } from "../Menu";
import { Dialog, Toggle } from "../Dialog";
import { hint, keysOf } from "../../shortcuts";

export function folderMenuItems(app: ReturnType<typeof useApp>, pick: (id: number) => void): MenuItem[] {
  return app.accounts.map((a) => ({
    label: a.name,
    submenu: () => {
      const out: MenuItem[] = [];
      const walk = (parent: number | null, depth: number) => {
        app.folders.filter((f) => f.accountId === a.id && (f.parentId ?? null) === parent).forEach((f) => {
          out.push({ label: `${"   ".repeat(depth)}${f.name}`, onClick: () => pick(f.id) });
          walk(f.id, depth + 1);
        });
      };
      walk(null, 0);
      return out;
    },
  }));
}

/** What the bar can hold. `one`: works on a single email; the others also on several. */
const ACTIONS: { key: string; label: string; icon: LucideIcon; one?: boolean; key2?: string }[] = [
  { key: "reply", label: "Reply", icon: Reply, one: true }, { key: "replyAll", label: "Reply all", icon: ReplyAll, one: true }, { key: "forward", label: "Forward", icon: Forward, one: true },
  { key: "archive", label: "Archive", icon: Archive }, { key: "delete", label: "Delete", icon: Trash2 }, { key: "snooze", label: "Snooze", icon: AlarmClock }, { key: "tag", label: "Tag", icon: TagIcon },
  { key: "junk", label: "Junk", icon: Flame }, { key: "move", label: "Move to", icon: FolderInput }, { key: "read", label: "Mark read or unread", icon: Mail }, { key: "star", label: "Star", icon: Star },
  { key: "pin", label: "Pin to top", icon: Pin }, { key: "mute", label: "Mute conversation", icon: BellOff }, { key: "note", label: "Note", icon: StickyNote, one: true },
  { key: "event", label: "New event from this email", icon: CalendarPlus, one: true }, { key: "task", label: "New task from this email", icon: ListTodo, one: true },
  { key: "quick", label: "Quick steps", icon: Zap }, { key: "print", label: "Print", icon: Printer, one: true }, { key: "pdf", label: "Save as PDF", icon: FileDown, one: true },
];
const ANSWERS = ["reply", "replyAll", "forward"];

/** What each action does, and its menu when it has one. */
function useBarActions(targets: MsgHeader[], single: MsgHeader | null) {
  const app = useApp();
  const actions = useMailActions();
  const snoozer = useSnooze();
  const quick = useQuickSteps();
  const first = targets[0];
  const menus: Record<string, () => MenuItem[]> = {
    snooze: () => snoozer.menu(targets),
    quick: () => quick.menu(targets),
    move: () => folderMenuItems(app, (id) => actions.move(targets, id)),
    tag: () => [
      { label: "Remove All Tags", onClick: () => actions.tag(targets, null, "clear"), shortcut: "0" }, { separator: true },
      ...app.tags.map((t, i) => ({ label: t.name, color: t.color, checked: targets.length > 0 && targets.every((h) => h.tags.includes(t.key)), shortcut: i < 9 ? String(i + 1) : undefined, onClick: () => actions.tag(targets, t.key) })),
      { separator: true }, { label: "New Tag...", onClick: () => app.openDialog("tagEdit", { applyTo: targets }) },
    ],
  };
  const run: Record<string, () => void> = {
    reply: () => single && actions.reply(single.id), replyAll: () => single && actions.reply(single.id, "all"), forward: () => single && actions.forward(single.id),
    archive: () => actions.archive(targets), delete: () => actions.del(targets), junk: () => actions.junk(targets, !first?.junk), read: () => actions.read(targets), star: () => actions.star(targets),
    pin: () => actions.pin(targets), mute: () => actions.mute(targets), note: () => single && editNote(single.id), event: () => { if (single) actions.plan("event", single.id); }, task: () => { if (single) actions.plan("task", single.id); }, print: () => single && actions.print(single), pdf: () => single && actions.savePdf(single),
  };
  const name = (k: string, label: string) => k === "junk" && first?.junk ? "Not junk" : k === "star" && first?.starred ? "Remove star" : k === "pin" && first?.pinned ? "Unpin" : k === "mute" && first?.muted ? "Unmute conversation"
    : k === "read" ? (targets.length && targets.every((h) => h.read) ? "Mark as unread" : "Mark as read") : label;
  return { menus, run, name, actions };
}

/** The one bar of actions for the open email, or for all the picked ones. */
export function ActionBar({ targets, single, role = "", more, onClose }: { targets: MsgHeader[]; single: MsgHeader | null; role?: string; more?: () => MenuItem[]; onClose?: () => void }) {
  const app = useApp();
  const { menus, run, name, actions } = useBarActions(targets, single);
  const words = app.setting<boolean>("view.actionWords");
  const picked = (app.setting<string[]>("view.actions") || []).map((k) => ACTIONS.find((a) => a.key === k)!).filter(Boolean);
  // a draft or a template is not answered: it is edited or used
  const own = single && (role === "drafts" || role === "outbox") ? { label: "Edit", run: () => actions.openDraft(single.id) } : single && role === "templates" ? { label: "Use Template", run: () => actions.editAsNew(single.id) } : null;
  const bar = own ? picked.filter((a) => !ANSWERS.includes(a.key)) : picked;
  const rest = ACTIONS.filter((a) => !bar.includes(a) && !(own && ANSWERS.includes(a.key)) && (!a.one || single) && a.key !== "print" && a.key !== "pdf");
  const moreItems = (): MenuItem[] => [
    ...rest.map((a) => ({ label: name(a.key, a.label), icon: <a.icon size={14} />, shortcut: a.key === "event" || a.key === "task" ? undefined : keysOf(a.key)[0], ...(menus[a.key] ? { submenu: menus[a.key] } : { onClick: run[a.key] }) })),
    ...(rest.length ? [{ separator: true }] : []),
    ...(more ? [...more(), { separator: true }] : []),
    { label: "Arrange this bar...", onClick: () => app.openDialog("arrangeBar") },
  ];
  return (
    <div className="action-bar" role="toolbar" aria-label="Email actions" onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, [{ label: "Arrange this bar...", onClick: () => app.openDialog("arrangeBar") }]); }}>
      <div className="ab-fit">
        {own && <button className="act words main" onClick={own.run}><Pencil size={16} /><span>{own.label}</span></button>}
        {bar.map((a, i) => {
          const wordy = words || ANSWERS.includes(a.key), label = name(a.key, a.label);
          const gap = i > 0 && ANSWERS.includes(a.key) !== ANSWERS.includes(bar[i - 1].key);
          return (
            <React.Fragment key={a.key}>
              {(gap || (own && i === 0)) && <span className="act-sep" />}
              <button data-act={a.key} className={"act" + (wordy ? " words" : "") + (a.key === "reply" ? " main" : "") + (a.key === "junk" && targets[0]?.junk ? " on" : "")} aria-label={label}
                title={label + (a.key === "event" || a.key === "task" ? "" : hint(a.key))} disabled={!targets.length || (a.one && !single)} onClick={(e) => (menus[a.key] ? menuAt(e.currentTarget, menus[a.key]()) : run[a.key]())}>
                <a.icon size={17} />{wordy && <span>{label}</span>}{wordy && menus[a.key] && <ChevronDown size={12} />}
              </button>
            </React.Fragment>
          );
        })}
      </div>
      <button className="act" title="More" aria-label="More actions" onClick={(e) => menuAt(e.currentTarget, moreItems())}><MoreHorizontal size={18} /></button>
      {onClose && <button className="act" title="Close" aria-label="Close" onClick={onClose}><X size={17} /></button>}
    </div>
  );
}

function ArrangeRow({ k, i, n, move, off }: { k: string; i: number; n: number; move: (d: number) => void; off: () => void }) {
  const a = ACTIONS.find((x) => x.key === k)!;
  const grip = useDragControls();
  return (
    <Reorder.Item value={k} className="arrange-row" dragListener={false} dragControls={grip}>
      <span className="arrange-grip" onPointerDown={(e) => grip.start(e)}><GripVertical size={16} /></span>
      <a.icon size={17} /><span className="grow">{a.label}</span>
      <button className="icon-btn" title={`Move ${a.label} up`} disabled={i === 0} onClick={() => move(-1)}><ArrowUp size={15} /></button>
      <button className="icon-btn" title={`Move ${a.label} down`} disabled={i === n - 1} onClick={() => move(1)}><ArrowDown size={15} /></button>
      <button className="icon-btn" title={`Take ${a.label} off the bar`} onClick={off}><X size={15} /></button>
    </Reorder.Item>
  );
}

/** Choose what the action bar shows and in which order. */
export function ArrangeBarDialog({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const [on, setOn] = useState<string[]>((app.setting<string[]>("view.actions") || []).filter((k) => ACTIONS.some((a) => a.key === k)));
  const save = (v: string[]) => { setOn(v); app.setSetting("view.actions", v); };
  const move = (i: number, by: number) => { const v = [...on]; [v[i], v[i + by]] = [v[i + by], v[i]]; save(v); };
  return (
    <Dialog title="Arrange the action bar" onClose={onClose} width={460}
      footer={<><button className="btn" onClick={() => { save(DEFAULTS["view.actions"]); app.setSetting("view.actionWords", false); }}>Reset</button><span className="grow" /><button className="btn primary" onClick={onClose}><Check size={15} /> Done</button></>}>
      <p className="muted">Drag to change the order. What you take off stays in the More menu, and its shortcut keeps working.</p>
      <Reorder.Group axis="y" values={on} onReorder={save} className="arrange-list">
        {on.map((k, i) => <ArrangeRow key={k} k={k} i={i} n={on.length} move={(d) => move(i, d)} off={() => save(on.filter((x) => x !== k))} />)}
      </Reorder.Group>
      {on.length < ACTIONS.length && <div className="arrange-more">{ACTIONS.filter((a) => !on.includes(a.key)).map((a) => <button key={a.key} className="btn small" onClick={() => save([...on, a.key])}><a.icon size={14} /> {a.label}</button>)}</div>}
      <Toggle checked={app.setting("view.actionWords")} onChange={(v) => app.setSetting("view.actionWords", v)} label="Show the name on every button" />
    </Dialog>
  );
}
