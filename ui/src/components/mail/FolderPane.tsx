import React, { useMemo, useState } from "react";
import {
  Archive, ChevronDown, ChevronRight, FileText, Folder as FolderIcon, Inbox, MoreHorizontal, Pencil, Send, ShieldAlert,
  CirclePause, Star, Trash2, Upload, HardDrive, Mail, LayoutTemplate, Layers, AlarmClock, Hourglass, MailMinus, Paperclip,
  type LucideIcon,
} from "lucide-react";
import { api, errText, Folder } from "../../api";
import { useApp } from "../../store";
import { MenuItem, menuAt, showMenu } from "../Menu";
import { pauseAccount, useMailActions } from "../../mailActions";
import { AccountPref } from "../../sounds";
import { hint } from "../../shortcuts";
import { useWaiting } from "../Productivity";
import { isAndroid, accountColor, ACCOUNT_COLORS, ACCOUNT_COLOR_NAMES, pickColour } from "../../util";

export const ROLE_ICON: Record<string, LucideIcon> = {
  inbox: Inbox, drafts: Pencil, sent: Send, archive: Archive, junk: ShieldAlert, trash: Trash2, outbox: Upload, templates: LayoutTemplate,
};
const UNIFIED: [string, string][] = [["inbox", "All Inboxes"], ["drafts", "Drafts"], ["templates", "Templates"], ["sent", "Sent"], ["archive", "Archives"], ["junk", "Junk"], ["trash", "Trash"]];

export function folderIdsForKey(key: string, folders: Folder[]): number[] {
  if (key.startsWith("f:")) return [Number(key.slice(2))];
  if (key.startsWith("u:")) {
    const role = key.slice(2);
    return folders.filter((f) => f.role === role).map((f) => f.id);
  }
  return [];
}

export function folderKeyLabel(key: string, folders: Folder[]) {
  if (key.startsWith("u:")) return UNIFIED.find(([r]) => r === key.slice(2))?.[1] || "Unified";
  return folders.find((f) => f.id === Number(key.slice(2)))?.name || "";
}

/** The one button that starts an email; its arrow starts from a template. */
export function NewMessage({ accountId, onManage }: { accountId?: number; onManage: (folderId: number) => void }) {
  const app = useApp();
  const actions = useMailActions();
  const templates = async (target: HTMLElement) => {
    const tf = app.folders.filter((f) => f.role === "templates").map((f) => f.id);
    const list = tf.length ? await api.messages(tf) : [];
    menuAt(target, list.length
      ? [{ header: true, label: "New from template" }, ...list.slice(0, 30).map((t) => ({ label: t.subject || "(no subject)", onClick: () => actions.newFromTemplate(t.id) })),
         { separator: true }, { label: "Manage templates", onClick: () => onManage(tf[0]) }]
      : [{ header: true, label: "No templates yet" }, { label: "To make one, write an email and choose Save as Template.", disabled: true },
         { label: "Fields you can use: {{name}}, {{first name}}, {{date}}, {{my name}}", disabled: true }]);
  };
  return (
    <div className="split-btn new-msg">
      <button className="btn primary new-msg-btn" title={"Write a new message" + hint("new")} onClick={() => actions.newMessage(accountId)}><Pencil size={16} /> New message</button>
      <button className="btn primary split-arrow" title="Start from a template" aria-label="Start from a template" onClick={(e) => templates(e.currentTarget)}><ChevronDown size={14} /></button>
    </div>
  );
}

/** The number beside a folder is what waits to be read: not in the Trash, nor copies of what was sent or is in the Inbox. */
const news = (f: Folder) => (["trash", "sent", "allmail"].includes(f.role) || (f.role === "archive" && /^\[(Gmail|Google Mail)\]/.test(f.remotePath || "")) ? 0 : f.unread);

export function FolderPane({ current, onSelect }: { current: string; onSelect: (key: string) => void }) {
  const app = useApp();
  const actions = useMailActions();
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const [dropOn, setDropOn] = useState<string | null>(null);
  const mode = app.setting<string>("view.folderMode");
  const { list: waiting } = useWaiting();

  const byParent = useMemo(() => {
    const m = new Map<string, Folder[]>();
    for (const f of app.folders) {
      const k = `${f.accountId}:${f.parentId ?? 0}`;
      if (!m.has(k)) m.set(k, []);
      m.get(k)!.push(f);
    }
    return m;
  }, [app.folders]);

  const toggle = (k: string) => setCollapsed((c) => ({ ...c, [k]: !c[k] }));

  const onDrop = async (e: React.DragEvent, folder: Folder) => {
    e.preventDefault();
    setDropOn(null);
    const ids = e.dataTransfer.getData("application/x-tamurt-msgs");
    const fid = e.dataTransfer.getData("application/x-tamurt-folder");
    if (ids) {
      const headers = JSON.parse(ids);
      await actions.move(headers, folder.id, e.ctrlKey);
    } else if (fid) {
      try {
        await api.moveFolder(Number(fid), folder.id);
        app.invalidate();
      } catch (err) { app.toast(errText(err), "error"); }
    }
  };

  const folderMenu = (f: Folder): MenuItem[] => {
    const acc = app.accountOf(f.accountId);
    return [
      { label: "Get Messages", onClick: () => app.getNewMail(f.accountId), disabled: acc?.kind === "local" },
      { label: "Open in New Tab", onClick: () => app.openTab({ kind: "mail", title: f.name, params: { folderKey: `f:${f.id}` } }) },
      { separator: true },
      { label: "New Subfolder...", onClick: () => app.openDialog("prompt", { title: "New Folder", label: "Name", okLabel: "Create Folder", onOk: async (n: string) => { try { await api.createFolder(f.accountId, f.id, n); app.invalidate(); } catch (e) { app.toast(errText(e), "error"); } } }) },
      { label: "Rename...", disabled: !!f.role, onClick: () => app.openDialog("prompt", { title: "Rename Folder", label: "New name", initial: f.name, okLabel: "Rename", onOk: async (n: string) => { try { await api.renameFolder(f.id, n); app.invalidate(); } catch (e) { app.toast(errText(e), "error"); } } }) },
      { label: "Delete Folder", disabled: !!f.role, onClick: () => app.openDialog("confirm", { title: "Delete Folder", text: `Move "${f.name}" and everything in it to the Trash?`, okLabel: "Delete", danger: true, onOk: async () => { try { await api.deleteFolder(f.id); app.invalidate(); onSelect(`f:${app.folders.find((x) => x.accountId === f.accountId && x.role === "inbox")?.id}`); } catch (e) { app.toast(errText(e), "error"); } } }) },
      { separator: true },
      { label: "Mark Folder Read", onClick: async () => { await api.markFolderRead([f.id]); app.invalidate(); }, shortcut: "Shift+C" },
      ...(f.role === "trash" || f.role === "junk"
        ? [{ label: f.role === "trash" ? "Empty Trash" : "Empty Junk", onClick: () => app.openDialog("confirm", { title: f.role === "trash" ? "Empty Trash" : "Empty Junk", text: `Permanently delete all ${f.total} messages in ${f.name}?`, okLabel: "Delete All", danger: true, onOk: async () => { await api.emptyFolder(f.id); app.invalidate(); } }) }]
        : []),
      { label: "Run rules on this folder", onClick: async () => { const n = await api.runFilters(f.id, null); app.toast(`${n} email${n === 1 ? "" : "s"} matched a rule`); app.invalidate(); } },
      { label: "Run Junk Mail Controls", onClick: async () => { const n = await api.runJunk(f.id); app.toast(`${n} message${n === 1 ? "" : "s"} detected as junk`); app.invalidate(); } },
      { separator: true },
      { label: f.favorite ? "Remove from Favorites" : "Add to Favorites", icon: <Star size={14} />, onClick: async () => { await api.favoriteFolder(f.id, !f.favorite); app.invalidate(); } },
      { label: "Save as a file...", onClick: () => app.openDialog("exportFolders", { folderIds: [f.id] }) },
      { label: "Properties...", onClick: () => app.openDialog("folderProps", { folder: f }) },
    ];
  };

  const paused = (id: number) => !!app.setting<Record<string, AccountPref>>("account.prefs")?.[id]?.paused;

  const accountMenu = (accountId: number): MenuItem[] => {
    const acc = app.accountOf(accountId);
    return [
      { label: "Get Messages", onClick: () => app.getNewMail(accountId), disabled: acc?.kind === "local" },
      { label: "New Folder...", onClick: () => app.openDialog("prompt", { title: "New Folder", label: "Name", okLabel: "Create Folder", onOk: async (n: string) => { try { await api.createFolder(accountId, null, n); app.invalidate(); } catch (e) { app.toast(errText(e), "error"); } } }) },
      { label: "Search Messages...", onClick: () => app.openDialog("advancedSearch", { accountId }) },
      { label: "Rules...", onClick: () => app.openDialog("filters", { accountId }) },
      { separator: true },
      ...(acc && acc.kind !== "local" ? [{ label: "Colour", submenu: () => {
        const picked = app.setting<Record<string, string>>("accounts.colors") || {};
        const now = accountColor(acc.sortOrder, acc.id);
        return [
          ...ACCOUNT_COLORS.map((c, i) => ({ label: ACCOUNT_COLOR_NAMES[i], color: c, checked: now === c, radio: true,
            onClick: () => app.setSetting("accounts.colors", { ...picked, [acc.id]: c }) })),
          { label: "Another colour...", checked: !!picked[acc.id] && !ACCOUNT_COLORS.includes(now), radio: true, onClick: () => pickColour(now, (c) => app.setSetting("accounts.colors", { ...picked, [acc.id]: c })) },
          { separator: true },
          { label: "Automatic", checked: !picked[acc.id], radio: true, onClick: () => { const { [acc.id]: _, ...rest } = picked; app.setSetting("accounts.colors", rest); } },
        ];
      } }] : []),
      ...(acc && acc.kind !== "local" ? [{ label: paused(acc.id) ? "Resume This Account" : "Pause This Account", onClick: () => pauseAccount(app, acc, !paused(acc.id)) }] : []),
      { label: "Account Settings", onClick: () => app.openTab({ id: "accountSettings", kind: "accountSettings", title: "Account Settings", params: { accountId } }) },
    ];
  };

  const renderFolder = (f: Folder, depth: number): React.ReactNode => {
    const kids = byParent.get(`${f.accountId}:${f.id}`) || [];
    const key = `f:${f.id}`;
    const Icon = ROLE_ICON[f.role] || FolderIcon;
    const isCollapsed = collapsed[key];
    return (
      <React.Fragment key={f.id}>
        <div
          className={"folder-row" + (current === key ? " selected" : "") + (dropOn === key ? " drop" : "") + (news(f) ? " has-unread" : "")}
          style={{ paddingLeft: 10 + depth * 16 }}
          onClick={() => onSelect(key)}
          onContextMenu={(e) => { e.preventDefault(); onSelect(key); showMenu(e.clientX, e.clientY, folderMenu(f)); }}
          onDragOver={(e) => { e.preventDefault(); e.dataTransfer.dropEffect = e.ctrlKey ? "copy" : "move"; setDropOn(key); }}
          onDragLeave={() => setDropOn((d) => (d === key ? null : d))}
          onDrop={(e) => onDrop(e, f)}
          draggable={!f.role}
          onDragStart={(e) => e.dataTransfer.setData("application/x-tamurt-folder", String(f.id))}
          title={f.name}
        >
          <span className="twisty" onClick={(e) => { e.stopPropagation(); if (kids.length) toggle(key); }}>
            {kids.length ? isCollapsed ? <ChevronRight size={13} /> : <ChevronDown size={13} /> : null}
          </span>
          <Icon size={16} className={"folder-icon role-" + (f.role || "plain")} />
          <span className="folder-name">{f.name}</span>
          {f.favorite && mode !== "favorite" && <Star size={11} className="fav-mark" />}
          {news(f) > 0 && <span className="badge">{news(f)}</span>}
        </div>
        {!isCollapsed && kids.map((k) => renderFolder(k, depth + 1))}
      </React.Fragment>
    );
  };

  const accounts = app.accounts;
  let body: React.ReactNode;
  if (mode === "unified") {
    body = (
      <>
        <div className="folder-section">Unified Folders</div>
        {UNIFIED.map(([role, label]) => {
          const fl = app.folders.filter((f) => f.role === role);
          if (!fl.length) return null;
          const unread = fl.reduce((s, f) => s + f.unread, 0);
          const Icon = ROLE_ICON[role];
          const key = `u:${role}`;
          return (
            <div key={role} className={"folder-row" + (current === key ? " selected" : "") + (unread ? " has-unread" : "")} style={{ paddingLeft: 10 }} onClick={() => onSelect(key)}>
              <span className="twisty" />
              <Icon size={16} className={"folder-icon role-" + role} />
              <span className="folder-name">{label}</span>
              {unread > 0 && <span className="badge">{unread}</span>}
            </div>
          );
        })}
        <div className="folder-section">Accounts</div>
        {accounts.map((a) => (
          <div key={a.id} className="folder-row account-row" style={{ paddingLeft: 10 }} onClick={() => { const inbox = app.folders.find((f) => f.accountId === a.id && (f.role === "inbox" || a.kind === "local")); if (inbox) onSelect(`f:${inbox.id}`); }}
            onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, accountMenu(a.id)); }}>
            <span className="twisty" />
            {a.kind === "local" ? <HardDrive size={16} /> : <Mail size={16} />}
            <span className="folder-name">{a.name}</span>
          </div>
        ))}
      </>
    );
  } else if (mode === "unread" || mode === "favorite") {
    const list = app.folders.filter((f) => (mode === "unread" ? f.unread > 0 : f.favorite));
    body = (
      <>
        <div className="folder-section">{mode === "unread" ? "Unread Folders" : "Favorite Folders"}</div>
        {list.length === 0 && <div className="empty-note">{mode === "unread" ? "No folders with unread messages." : "No favorite folders yet. Right-click a folder to add it."}</div>}
        {list.map((f) => (
          <div key={f.id}>
            {renderFolderFlat(f)}
          </div>
        ))}
      </>
    );
  } else {
    // with two or more mail accounts, one Inbox for all of them sits on top
    const mailAccounts = accounts.filter((a) => a.kind !== "local");
    const allInboxes = app.folders.filter((f) => f.role === "inbox");
    const allUnread = allInboxes.reduce((s, f) => s + f.unread, 0);
    const unifiedTop = mailAccounts.length > 1 && app.setting<boolean>("view.allInboxes") !== false ? (
      <div className="account-block unified-top">
        <div className={"folder-row" + (current === "u:inbox" ? " selected" : "") + (allUnread ? " has-unread" : "")} style={{ paddingLeft: 10 }} onClick={() => onSelect("u:inbox")}
          onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, [{ label: "Hide All Inboxes", onClick: () => app.setSetting("view.allInboxes", false) }]); }}>
          <span className="twisty" />
          <Inbox size={16} className="folder-icon role-inbox" />
          <span className="folder-name">All Inboxes</span>
          <span className="acc-dots">{mailAccounts.map((a) => <i key={a.id} style={{ background: accountColor(a.sortOrder, a.id) }} title={a.name} />)}</span>
          {allUnread > 0 && <span className="badge">{allUnread}</span>}
        </div>
      </div>
    ) : null;
    const view = (k: "snoozed" | "waiting" | "subscriptions" | "files" | "space", l: string, ic: React.ReactNode) => (
      <div key={k} className="folder-row view-row" style={{ paddingLeft: 10 }} onClick={() => app.openTab({ id: k, kind: k, title: l })}><span className="twisty" />{ic}<span className="folder-name">{l}</span></div>
    );
    const tops = mailAccounts.length ? <div key="tops" className="account-block">{view("snoozed", "Snoozed", <AlarmClock size={16} className="folder-icon" />)}{!!waiting?.length && view("waiting", "Waiting for a reply", <Hourglass size={16} className="folder-icon" />)}{view("files", "Files", <Paperclip size={16} className="folder-icon" />)}</div> : null;
    const views = mailAccounts.length ? <div key="views" className="account-block views-block">{view("subscriptions", "Subscriptions", <MailMinus size={16} className="folder-icon" />)}{view("space", "Free up space", <HardDrive size={16} className="folder-icon" />)}</div> : null;
    body = [unifiedTop, tops, ...accounts.map((a) => {
      const k = `a:${a.id}`;
      const roots = byParent.get(`${a.id}:0`) || [];
      const unread = app.folders.filter((f) => f.accountId === a.id).reduce((s, f) => s + f.unread, 0);
      return (
        <div key={a.id} className="account-block">
          <div className={"folder-row account-row" + (dropOn === k ? " drop" : "")} onClick={() => toggle(k)}
            onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, accountMenu(a.id)); }}
            title={a.email || a.name}>
            <span className="twisty">{collapsed[k] ? <ChevronRight size={13} /> : <ChevronDown size={13} />}</span>
            {a.kind === "local" ? <HardDrive size={15} className="folder-icon" /> : <i className="acc-mark" style={{ background: accountColor(a.sortOrder, a.id) }} />}
            <span className="folder-name">{a.name}</span>
            {paused(a.id) && <CirclePause size={14} className="paused-ic" aria-label="Paused" />}
            {collapsed[k] && unread > 0 && <span className="badge">{unread}</span>}
          </div>
          {!collapsed[k] && roots.map((f) => renderFolder(f, 1))}
        </div>
      );
    }), views];
  }

  function renderFolderFlat(f: Folder) {
    const key = `f:${f.id}`;
    const Icon = ROLE_ICON[f.role] || FolderIcon;
    const acc = app.accountOf(f.accountId);
    return (
      <div className={"folder-row" + (current === key ? " selected" : "") + (news(f) ? " has-unread" : "")} style={{ paddingLeft: 10 }} onClick={() => onSelect(key)}
        onContextMenu={(e) => { e.preventDefault(); showMenu(e.clientX, e.clientY, folderMenu(f)); }}
        onDragOver={(e) => { e.preventDefault(); setDropOn(key); }} onDrop={(e) => onDrop(e, f)}>
        <span className="twisty" />
        <Icon size={16} className={"folder-icon role-" + (f.role || "plain")} />
        <span className="folder-name">{f.name} <span className="muted small">- {acc?.name}</span></span>
        {news(f) > 0 && <span className="badge">{news(f)}</span>}
      </div>
    );
  }

  const modes: [string, string][] = [["all", "All Folders"], ["unified", "Unified Folders"], ["unread", "Unread Folders"], ["favorite", "Favorite Folders"]];

  return (
    <div className="folder-pane">
      <div className="folder-pane-header">
        <NewMessage accountId={current.startsWith("f:") ? app.folders.find((f) => f.id === Number(current.slice(2)))?.accountId : undefined} onManage={(id) => onSelect(`f:${id}`)} />
        <button className="icon-btn" title="Folder pane options" onClick={(e) => menuAt(e.currentTarget, [
          { header: true, label: "Folder modes" },
          ...modes.map(([m, l]) => ({ label: l, checked: mode === m, radio: true, onClick: () => app.setSetting("view.folderMode", m) })),
          { separator: true },
          { label: "New Folder...", onClick: () => { const accId = current.startsWith("f:") ? app.folders.find((f) => f.id === Number(current.slice(2)))?.accountId : accounts[0]?.id; if (accId) app.openDialog("prompt", { title: "New Folder", label: "Name", okLabel: "Create Folder", onOk: async (n: string) => { try { await api.createFolder(accId, null, n); app.invalidate(); } catch (e) { app.toast(errText(e), "error"); } } }); } },
          { label: "Add Mail Account...", onClick: () => app.openDialog("accountWizard") },
          { label: "Import files...", onClick: () => app.openDialog("bringIn") },
          ...(isAndroid ? [] : [{ label: "Import from Thunderbird...", onClick: () => app.openDialog("thunderbirdImport") }]),
          { label: "Compact All Folders", onClick: async () => { await api.compact(); app.toast("Folders compacted"); } },
        ])}>
          <MoreHorizontal size={16} />
        </button>
      </div>
      <div className="folder-tree" role="tree">
        {body}
        {!accounts.some((a) => a.kind !== "local") && <div className="folder-tree-foot">
          <button className="link-btn" onClick={() => app.openDialog("accountWizard")}><Layers size={13} /> Add an email account</button>
        </div>}
      </div>
    </div>
  );
}

export function FolderPicker({ value, onChange, accountId, allowNone }: { value: number | null; onChange: (id: number) => void; accountId?: number; allowNone?: boolean }) {
  const app = useApp();
  const opts: { id: number; label: string }[] = [];
  const walk = (accId: number, parent: number | null, depth: number) => {
    app.folders.filter((f) => f.accountId === accId && (f.parentId ?? null) === parent).forEach((f) => {
      opts.push({ id: f.id, label: `${"  ".repeat(depth)}${f.name}` });
      walk(accId, f.id, depth + 1);
    });
  };
  app.accounts.filter((a) => !accountId || a.id === accountId || a.kind === "local").forEach((a) => {
    opts.push({ id: -a.id, label: `[${a.name}]` });
    walk(a.id, null, 1);
  });
  return (
    <select value={value ?? ""} onChange={(e) => { const v = Number(e.target.value); if (v > 0) onChange(v); }}>
      {allowNone && <option value="">Choose a folder...</option>}
      {opts.map((o) => <option key={o.id} value={o.id} disabled={o.id < 0}>{o.label}</option>)}
    </select>
  );
}

export function FileTextIcon() { return <FileText size={14} />; }
