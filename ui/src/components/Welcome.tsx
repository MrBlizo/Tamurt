import { isAndroid } from "../util";
import { useEffect, useState } from "react";
import { ArrowLeft, ArrowRight, Mail, Monitor, Moon, RefreshCw, ShieldCheck, Sun, ScanLine } from "lucide-react";
import { disable as autostartOff, enable as autostartOn, isEnabled as autostartIsOn } from "@tauri-apps/plugin-autostart";
import { useApp } from "../store";
import { api } from "../api";
import { Logo } from "./Logo";
import { Toggle } from "./Dialog";

/** First-run setup: shown once, then remembered in the "app.onboarded" setting. */
export function Welcome() {
  const app = useApp();
  const [step, setStep] = useState(0);
  const [autostart, setAutostart] = useState(false);
  const hasAccount = app.accounts.some((a) => a.kind !== "local");

  useEffect(() => {
    if (!isAndroid && !app.boot?.store) autostartIsOn().then(setAutostart).catch(() => {});
  }, []);

  const toggleAutostart = async (on: boolean) => {
    try {
      await (on ? autostartOn() : autostartOff());
      setAutostart(on);
    } catch (e) {
      app.toast(`Couldn't change the Windows startup setting: ${e}`, "error");
    }
  };

  const finish = (addAccount: boolean) => {
    app.setSetting("app.onboarded", true);
    if (addAccount) app.openDialog("accountWizard");
  };

  const theme = app.setting<string>("app.theme");
  const themes: [string, string, JSX.Element][] = [
    ["light", "Light", <Sun size={18} />],
    ["dark", "Dark", <Moon size={18} />],
    ["system", isAndroid ? "Same as phone" : "Same as Windows", <Monitor size={18} />],
  ];

  return (
    <div className="welcome" role="dialog" aria-modal="true" aria-label="Welcome to Tamurt">
      <div className="welcome-card">
        {step === 0 && (
          <section className="welcome-step">
            <Logo size={96} />
            <h1>Welcome to Tamurt</h1>
            <p className="lead">Your email, contacts, calendar and tasks, together on your {isAndroid ? "phone" : "PC"}.</p>
            <ul className="welcome-points">
              <li><Mail size={20} /><div><b>All your accounts in one place</b><span>Gmail, Outlook, Microsoft 365, Yahoo and any IMAP or POP3 address.</span></div></li>
              <li><ShieldCheck size={20} /><div><b>Private by design</b><span>Passwords are encrypted on this {isAndroid ? "phone" : "PC"}, remote images are blocked until you allow them, and nothing is tracked.</span></div></li>
              <li><RefreshCw size={20} /><div><b>Always up to date</b><span>{isAndroid ? "New versions download by themselves; you confirm the install." : "New versions download in the background and install when you restart."}</span></div></li>
            </ul>
          </section>
        )}

        {step === 1 && (
          <section className="welcome-step">
            <h1>Make it yours</h1>
            <p className="lead">You can change all of this later in Settings.</p>
            <div className="welcome-themes">
              {themes.map(([v, label, icon]) => (
                <button key={v} className={"theme-card " + v + (theme === v ? " on" : "")} onClick={() => app.setSetting("app.theme", v)}>
                  <span className="theme-preview"><i /><i /><i /></span>
                  <span className="theme-label">{icon}{label}</span>
                </button>
              ))}
            </div>
            <div className="welcome-options">
              {!isAndroid && !app.boot?.store && <Toggle checked={autostart} onChange={toggleAutostart} label="Start Tamurt when I sign in to Windows (in the notification area)" />}
              <Toggle checked={app.setting<boolean>("notify.alert")} onChange={(v) => app.setSetting("notify.alert", v)} label="Show a notification when new mail arrives" />
              <Toggle checked={app.setting<boolean>("app.autoUpdate")} onChange={(v) => app.setSetting("app.autoUpdate", v)} label={isAndroid ? "Check for new versions automatically" : "Download and install updates automatically"} />
            </div>
          </section>
        )}

        {step === 2 && (
          <section className="welcome-step">
            <h1>{hasAccount ? "You're all set" : "Add your email"}</h1>
            <p className="lead">
              {hasAccount
                ? "Your accounts are ready. You can add more any time from the account menu."
                : "Enter your address and password. Tamurt finds the server settings for you."}
            </p>
            <button className="btn primary big" onClick={() => finish(!hasAccount)}>
              {hasAccount ? "Start using Tamurt" : <><Mail size={16} /> Add an email account</>}
            </button>
            {hasAccount && <button className="link-btn" onClick={() => finish(true)}>Add another account</button>}
            {isAndroid && !hasAccount && <button className="btn big" onClick={() => { app.setSetting("app.onboarded", true); app.openDialog("moveIn"); }}><ScanLine size={16} /> Move from my computer</button>}
            {!hasAccount && <button className="link-btn" onClick={() => { app.setSetting("app.onboarded", true); app.openDialog("restore"); }}>I have a Tamurt backup</button>}
            <button className="link-btn" onClick={() => { app.setSetting("app.onboarded", true); app.openDialog("bringIn"); }}>Coming from Outlook or another app? Import its files</button>
            {!isAndroid && <button className="link-btn" onClick={() => { app.setSetting("app.onboarded", true); app.openDialog("thunderbirdImport"); }}>Coming from Thunderbird? Import your accounts, contacts and calendar</button>}
            <div className="welcome-tip">
              <b>Gmail, Yahoo or iCloud?</b> Use an <i>app password</i> instead of your normal password. For Gmail: Google Account → Security → 2-Step Verification → App passwords.
              <button className="link-btn" onClick={() => api.openExternal("https://myaccount.google.com/apppasswords")}>Open Google app passwords</button>
            </div>
          </section>
        )}

        <footer className="welcome-nav">
          <div className="dots" aria-hidden="true">{[0, 1, 2].map((i) => <span key={i} className={i === step ? "on" : ""} />)}</div>
          <div className="spacer" />
          {step > 0 && <button className="btn" onClick={() => setStep(step - 1)}><ArrowLeft size={14} /> Back</button>}
          {step < 2 && <button className="btn primary" onClick={() => setStep(step + 1)}>{step === 0 ? "Get started" : "Continue"} <ArrowRight size={14} /></button>}
          {step === 2 && !hasAccount && <button className="btn" onClick={() => finish(false)}>Skip for now</button>}
        </footer>
      </div>
    </div>
  );
}
