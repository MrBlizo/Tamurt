import { Download, X } from "lucide-react";
import { hideBanner, installAndRestart, useBannerHidden, useUpdate } from "../updater";

/** Shown once a new version has finished downloading in the background. */
export function UpdateBanner() {
  const u = useUpdate();
  const hidden = useBannerHidden();
  if (hidden || (u.phase !== "ready" && u.phase !== "installing")) return null;
  return (
    <div className="update-banner" role="status">
      <Download size={16} />
      <span>{u.phase === "installing" ? `Installing Postwell ${u.version}…` : `Postwell ${u.version} is ready to install.`}</span>
      {u.phase === "ready" && (
        <>
          <button className="btn primary small" onClick={() => installAndRestart()}>Restart now</button>
          <button className="icon-btn tiny" title="Later (it installs when you choose Restart now, or from Settings > About)" onClick={hideBanner}><X size={13} /></button>
        </>
      )}
    </div>
  );
}
