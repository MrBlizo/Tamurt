import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { Copy } from "lucide-react";
import { api, errText, Folder, MsgHeader, Rec } from "../api";
import { useApp } from "../store";
import { fmtDate, fmtSize, DAY, expandEvents, EventData } from "../util";
import { MessageView } from "./mail/MessageView";
import { Dialog, Field } from "./Dialog";
import { TagEditDialogBody } from "./Settings";
import { useMailActions } from "../mailActions";

export function SourceTab({ params }: { params?: any }) {
  const app = useApp();
  const [raw, setRaw] = useState("Loading...");
  useEffect(() => { api.raw(params.id).then(setRaw).catch((e) => setRaw(String(e))); }, [params?.id]);
  return (
    <div className="source-tab">
      <div className="source-bar"><button className="btn small" onClick={() => { navigator.clipboard.writeText(raw); app.toast("Source copied", "ok"); }}><Copy size={13} /> Copy</button></div>
      <pre className="source">{raw}</pre>
    </div>
  );
}

export function MessageTab({ params, tabId }: { params?: any; tabId: string }) {
  const app = useApp();
  return <div className="message-tab"><MessageView id={params.id} inTab onClose={() => app.closeTab(tabId)} /></div>;
}

/** Folders as files that other mail programs open. */
export function ExportDialog({ folderIds, onClose }: { folderIds?: number[]; onClose: () => void }) {
  const app = useApp();
  const [on, setOn] = useState<Set<number>>(new Set(folderIds || []));
  const [single, setSingle] = useState(false);
  const [at, setAt] = useState<{ done: number; all: number } | null>(null);
  const [done, setDone] = useState<[string, number] | null>(null);
  useEffect(() => { const off = listen<{ done: number; all: number }>("export-progress", (e) => setAt(e.payload)); return () => { off.then((f) => f()).catch(() => {}); }; }, []);
  const rows: { id: number; name: string; depth: number; total: number }[] = [];
  const walk = (acc: number, parent: number | null, depth: number) => app.folders.filter((f) => f.accountId === acc && (f.parentId ?? null) === parent).forEach((f) => { rows.push({ id: f.id, name: f.name, depth, total: f.total }); walk(acc, f.id, depth + 1); });
  const total = app.folders.filter((f) => on.has(f.id)).reduce((s, f) => s + f.total, 0);
  const start = async () => {
    setAt({ done: 0, all: total });
    try { setDone(await api.exportFolders([...on], single)); } catch (e) { if (errText(e) !== "stopped") app.toast(errText(e), "error"); }
    setAt(null);
  };
  const close = () => { if (at) api.exportStop(); onClose(); };
  return (
    <Dialog title="Save folders as files" onClose={close} width={500}
      footer={done ? <button className="btn primary" onClick={onClose}>Done</button> : at ? <button className="btn" onClick={() => api.exportStop()}>Stop</button> : <><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={!total} onClick={start}>Save {total > 0 && `${total.toLocaleString()} email${total === 1 ? "" : "s"}`}</button></>}>
      {done ? <p>{done[1].toLocaleString()} email{done[1] === 1 ? " was" : "s were"} saved to <b className="wrap">{done[0]}</b></p>
        : at ? <div className="arriving" role="status"><span>{at.done.toLocaleString()} of {at.all.toLocaleString()} emails</span><div className="arriving-bar"><i style={{ width: `${at.all ? (at.done / at.all) * 100 : 0}%` }} /></div><span className="small">Older emails are read from the server, which can take a while.</span></div> : <>
          <div className="export-list">
            {app.accounts.map((a) => { rows.length = 0; walk(a.id, null, 0); const mine = [...rows]; return mine.length ? <div key={a.id}><div className="export-acc">{a.name}</div>
              {mine.map((f) => <label key={f.id} className="check" style={{ paddingLeft: 8 + f.depth * 18 }}><input type="checkbox" checked={on.has(f.id)} onChange={() => setOn((s) => { const n = new Set(s); if (!n.delete(f.id)) n.add(f.id); return n; })} /><span className="grow">{f.name}</span><span className="muted small">{f.total.toLocaleString()}</span></label>)}</div> : null; })}
          </div>
          <div className="radio-col">
            <label><input type="radio" checked={!single} onChange={() => setSingle(false)} /> <span>One file for each folder (.mbox)<small className="muted">For Thunderbird, Apple Mail and other mail programs</small></span></label>
            <label><input type="radio" checked={single} onChange={() => setSingle(true)} /> <span>One file for each email (.eml)<small className="muted">In a .zip; Outlook and Windows open them one by one</small></span></label>
          </div>
        </>}
    </Dialog>
  );
}

export function FolderPropsDialog({ folder, onClose }: { folder: Folder; onClose: () => void }) {
  const app = useApp();
  const f = app.folders.find((x) => x.id === folder.id) || folder;
  const acc = app.accountOf(f.accountId);
  return (
    <Dialog title={`${f.name} Properties`} onClose={onClose} width={420} footer={<button className="btn primary" onClick={onClose}>OK</button>}>
      <table className="simple-table">
        <tbody>
          <tr><th>Name</th><td>{f.name}</td></tr>
          <tr><th>Account</th><td>{acc?.name}</td></tr>
          <tr><th>Type</th><td>{f.role ? f.role[0].toUpperCase() + f.role.slice(1) + " folder" : "Folder"}</td></tr>
          {f.remotePath && <tr><th>Server path</th><td>{f.remotePath}</td></tr>}
          <tr><th>Messages</th><td>{f.total} ({f.unread} unread)</td></tr>
          <tr><th>Size</th><td>{fmtSize(f.size)}</td></tr>
          <tr><th>Favorite</th><td>{f.favorite ? "Yes" : "No"}</td></tr>
        </tbody>
      </table>
    </Dialog>
  );
}

export function TagEditDialog({ applyTo, onClose }: { applyTo?: MsgHeader[]; onClose: () => void }) {
  const app = useApp();
  return (
    <Dialog title="New Tag" onClose={onClose} width={380}>
      <TagEditDialogBody onDone={async (t) => {
        await api.saveRecord({ id: 0, kind: "tag", parentId: 0, data: { ...t, order: app.tags.length } });
        if (applyTo?.length) await api.setTags(applyTo.map((h) => h.id), t.key, "add");
        await app.refresh();
        app.invalidate();
        onClose();
      }} />
    </Dialog>
  );
}

export function upcomingCount(events: Rec<EventData>[]) {
  return expandEvents(events, Date.now(), Date.now() + DAY).length;
}
