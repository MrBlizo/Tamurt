import { useEffect, useState } from "react";
import { MotionConfig } from "motion/react";
import { api, errText, OwnWhat } from "./api";
import { useApp } from "./store";
import { useMailActions } from "./mailActions";
import { calm } from "./motion";
import { setAccountColors } from "./util";
import { hit, setKeys } from "./shortcuts";
import { accentVars } from "./theme";
import { DialogHost, Toasts } from "./App";
import { ComposeWindow } from "./components/Compose";
import { MenuHost } from "./components/Menu";
import { AppLock } from "./components/Productivity";
import { ViewerHost } from "./components/Viewer";
import { QuickNote } from "./components/Notes";
import { MessageView } from "./components/mail/MessageView";
import { editNote, useBlock, useQuickSteps } from "./components/Everyday";

/** One email, or one draft, in a window of its own. */
export default function OwnWindow() {
  const app = useApp();
  const [what, setWhat] = useState<OwnWhat | null>(null);
  const [error, setError] = useState("");
  useEffect(() => { api.ownContent().then(setWhat).catch((e) => setError(errText(e))); }, []);
  setAccountColors(app.accounts, app.setting<Record<string, string>>("accounts.colors"));
  setKeys(app.setting("keys.custom"));
  const theme = app.setting<string>("app.theme");
  const shown = theme === "system" ? (window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light") : theme;
  return (
    <MotionConfig reducedMotion={calm() ? "always" : "never"}>
      <div className={`app own-window theme-${shown} density-${app.setting("app.density")}`} style={{ fontSize: app.setting<number>("app.fontSize"), ...accentVars(app.setting("app.accent"), shown === "dark") }}
        onContextMenu={(e) => { if (!(e.target as HTMLElement).closest("input,textarea,[contenteditable]")) e.preventDefault(); }}>
        {error && <div className="msg-pane empty"><p className="muted">{error}</p></div>}
        {app.boot && what?.kind === "message" && <OwnMessage id={what.id} />}
        {app.boot && what?.kind === "compose" && <ComposeWindow win={{ id: 1, init: what.init, minimized: false, dirty: what.dirty }} index={0} />}
        {app.boot && what?.kind === "note" && <QuickNote />}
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
      const ctrl = e.ctrlKey || e.metaKey, act = hit(e, "Reading mail") || hit(e, "General");
      const run = (f: () => void) => { e.preventDefault(); e.stopPropagation(); f(); };
      if (ctrl && e.shiftKey && /^Digit[1-9]$/.test(e.code)) { const q = quick.list[Number(e.code[5]) - 1]; if (q) run(async () => quick.run(q.data, [await api.message(id)])); return; }
      if (act === "closeTab" || e.key === "Escape") return run(() => app.leave());
      if (act === "reply" || act === "replyAll") return run(() => actions.reply(id, act === "replyAll" ? "all" : "reply"));
      if (act === "forward") return run(() => actions.forward(id));
      const later = (f: (m: Awaited<ReturnType<typeof api.message>>) => void) => run(() => { api.message(id).then(f).catch((x) => app.toast(errText(x), "error")); });
      switch (act) {
        case "print": return later((m) => actions.print(m));
        case "pdf": return later((m) => actions.savePdf(m));
        case "save": return later((m) => actions.saveAs(m));
        case "delete": case "deleteForever": return later((m) => actions.del([m], act === "deleteForever"));
        case "archive": return later((m) => actions.archive([m]));
        case "junk": case "notJunk": return later((m) => actions.junk([m], act === "junk"));
        case "star": return later((m) => actions.star([m]));
        case "pin": return later((m) => actions.pin([m]));
        case "mute": return later((m) => actions.mute([m]));
        case "read": return later((m) => actions.read([m]));
        case "block": return later((m) => blocker.block(m.fromAddr));
        case "note": return run(() => editNote(id));
      }
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  });
  return <MessageView id={id} inTab onClose={app.leave} />;
}
