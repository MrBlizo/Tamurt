import { useEffect, useState } from "react";
import { Copy } from "lucide-react";
import { api, Folder, MsgHeader, Rec } from "../api";
import { useApp } from "../store";
import { fmtDate, fmtSize, DAY, expandEvents, EventData } from "../util";
import { MessageView } from "./mail/MessageView";
import { Dialog, Field } from "./Dialog";
import { SHORTCUTS, TagEditDialogBody } from "./Settings";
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

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  return (
    <Dialog title="Keyboard Shortcuts" onClose={onClose} width={640} footer={<button className="btn primary" onClick={onClose}>Close</button>}>
      <div className="shortcut-cols">
        {SHORTCUTS.map(([group, list]) => (
          <div key={group}>
            <h4>{group}</h4>
            <table className="simple-table keys"><tbody>{list.map(([k, d]) => <tr key={k}><td><kbd>{k}</kbd></td><td>{d}</td></tr>)}</tbody></table>
          </div>
        ))}
      </div>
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
