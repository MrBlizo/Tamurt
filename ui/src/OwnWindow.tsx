import { useEffect, useState } from "react";
import { MotionConfig } from "motion/react";
import { api, errText, OwnWhat } from "./api";
import { useApp } from "./store";
import { useMailActions } from "./mailActions";
import { calm } from "./motion";
import { setAccountColors } from "./util";
import { DialogHost, Toasts } from "./App";
import { ComposeWindow } from "./components/Compose";
import { MenuHost } from "./components/Menu";
import { AppLock } from "./components/Productivity";
import { ViewerHost } from "./components/Viewer";
import { MessageView } from "./components/mail/MessageView";
import { editNote, useBlock, useQuickSteps } from "./components/Everyday";

/** One email, or one draft, in a window of its own. */
export default function OwnWindow() {
  const app = useApp();
  const [what, setWhat] = useState<OwnWhat | null>(null);
  const [error, setError] = useState("");
  useEffect(() => { api.ownContent().then(setWhat).catch((e) => setError(errText(e))); }, []);
  setAccountColors(app.accounts, app.setting<Record<string, string>>("accounts.colors"));
  const theme = app.setting<string>("app.theme");
  const shown = theme === "system" ? (window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light") : theme;
  return (
    <MotionConfig reducedMotion={calm() ? "always" : "never"}>
      <div className={`app own-window theme-${shown} density-${app.setting("app.density")}`} style={{ fontSize: app.setting<number>("app.fontSize") }}
        onContextMenu={(e) => { if (!(e.target as HTMLElement).closest("input,textarea,[contenteditable]")) e.preventDefault(); }}>
        {error && <div className="msg-pane empty"><p className="muted">{error}</p></div>}
        {app.boot && what?.kind === "message" && <OwnMessage id={what.id} />}
        {app.boot && what?.kind === "compose" && <ComposeWindow win={{ id: 1, init: what.init, minimized: false, dirty: what.dirty }} index={0} />}
        <DialogHost />
        <ViewerHost />
        <Toasts />
        <MenuHost />
        {app.boot && <AppLock />}
      </div>
    </MotionConfig>
  );
}

function OwnMessage({ id }: { id: number }) {
  const app = useApp();
  const actions = useMailActions();
  const quick = useQuickSteps();
  const blocker = useBlock();
  useEffect(() => {
    const mode = app.setting<string>("read.markRead");
    if (mode !== "never") api.setFlag([id], "read", true).then(() => app.invalidate()).catch(() => {});
  }, [id]);
  useEffect(() => {
    // the keys of the reading pane
    const k = async (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (t?.closest?.("input, textarea, select, [contenteditable=true]") || document.querySelector('.modal-backdrop:not([style*="pointer-events: none"]), .vw')) return;
      const ctrl = e.ctrlKey || e.metaKey, key = e.key.toLowerCase();
      const run = (f: () => void) => { e.preventDefault(); e.stopPropagation(); f(); };
      if (ctrl && e.shiftKey && /^Digit[1-9]$/.test(e.code)) { const q = quick.list[Number(e.code[5]) - 1]; if (q) run(async () => quick.run(q.data, [await api.message(id)])); return; }
      if (ctrl && key === "w" || !ctrl && key === "escape") return run(() => app.leave());
      if (ctrl && key === "r") return run(() => actions.reply(id, e.shiftKey ? "all" : "reply"));
      if (ctrl && key === "l") return run(() => actions.forward(id));
      const later = (f: (m: Awaited<ReturnType<typeof api.message>>) => void) => run(() => { api.message(id).then(f).catch((x) => app.toast(errText(x), "error")); });
      if (ctrl && key === "p") return later((m) => (e.shiftKey ? actions.savePdf(m) : actions.print(m)));
      if (ctrl && key === "s") return later((m) => actions.saveAs(m));
      if (ctrl || e.altKey) return;
      if (key === "delete") return later((m) => actions.del([m], e.shiftKey));
      if (key === "a") return later((m) => actions.archive([m]));
      if (key === "j") return later((m) => actions.junk([m], !e.shiftKey));
      if (key === "s") return later((m) => actions.star([m]));
      if (key === "i") return later((m) => actions.pin([m]));
      if (key === "m") return later((m) => (e.shiftKey ? actions.mute([m]) : actions.read([m])));
      if (key === "b" && e.shiftKey) return later((m) => blocker.block(m.fromAddr));
      if (key === "e") return run(() => editNote(id));
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  });
  return <MessageView id={id} inTab onClose={app.leave} />;
}
