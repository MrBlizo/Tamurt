import { isAndroid } from "../util";
import React, { useState } from "react";
import { CheckCircle2, Eye, EyeOff, Loader2, Mail, Server, ShieldCheck, AlertCircle } from "lucide-react";
import { api, DetectResult, errText, ServerCfg } from "../api";
import { useApp } from "../store";
import { Dialog, Field, Toggle } from "./Dialog";
import { Logo } from "./Logo";

type Step = "identity" | "detecting" | "found" | "manual" | "creating" | "done";

const SEC_LABEL: Record<string, string> = { ssl: "SSL/TLS", starttls: "STARTTLS", none: "None" };
const defaultPort = (proto: string, sec: string) =>
  proto === "imap" ? (sec === "ssl" ? 993 : 143) : proto === "pop3" ? (sec === "ssl" ? 995 : 110) : sec === "ssl" ? 465 : 587;

export function AccountWizard({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const [step, setStep] = useState<Step>("identity");
  const [name, setName] = useState(app.accounts.find((a) => a.fullName)?.fullName || "");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [showPw, setShowPw] = useState(false);
  const [remember, setRemember] = useState(true);
  const [detect, setDetect] = useState<DetectResult | null>(null);
  const [protocol, setProtocol] = useState<"imap" | "pop3">("imap");
  const [incoming, setIncoming] = useState<ServerCfg>({ protocol: "imap", host: "", port: 993, security: "ssl", username: "", auth: "password" });
  const [outgoing, setOutgoing] = useState<ServerCfg>({ protocol: "smtp", host: "", port: 465, security: "ssl", username: "", auth: "password" });
  const [error, setError] = useState("");
  const [log, setLog] = useState<string[]>([]);
  const [testing, setTesting] = useState(false);
  /** both ways into Microsoft 365 are offered */
  const [microsoft, setMicrosoft] = useState(false);

  const emailOk = /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim());

  const runDetect = async () => {
    setError("");
    setStep("detecting");
    try {
      const r = await api.autodetect(email.trim());
      setDetect(r);
      setLog(r.log);
      if (r.source === "bridgeComputer") {
        setError("Proton only lets mail apps in through Proton Mail Bridge, which runs on computers. Add this address in Tamurt on your computer; on this phone, use Proton's own app.");
        setStep("identity");
      } else if (r.incoming.length) {
        const imap = r.incoming.find((i) => i.protocol === "imap");
        let first = imap || r.incoming[0];
        let out = r.outgoing;
        // Browser sign-in needs an app key; without one, Gmail and others take an app password.
        const hasKey = !!r.oauthProvider && (!!app.boot?.oauthBuiltIn?.[r.oauthProvider] || !!String(app.setting(`oauth.${r.oauthProvider}.clientId`) || "").trim());
        if (first.auth === "oauth2" && !hasKey) {
          first = { ...first, auth: "password" };
          if (out) out = { ...out, auth: "password" };
        }
        setProtocol(first.protocol as any);
        setIncoming(first);
        if (out) setOutgoing(out);
        setMicrosoft(r.source === "microsoft365" && first.auth === "oauth2");
        if (r.source === "microsoft365" && first.auth === "oauth2") chooseGraph();
        setStep("found");
      } else {
        const domain = email.split("@")[1] || "";
        setIncoming({ protocol: "imap", host: `imap.${domain}`, port: 993, security: "ssl", username: email.trim(), auth: "password" });
        setOutgoing({ protocol: "smtp", host: `smtp.${domain}`, port: 465, security: "ssl", username: email.trim(), auth: "password" });
        setError("Tamurt couldn't find settings for this address. Please enter them below.");
        setStep("manual");
      }
    } catch (e) {
      setError(errText(e));
      setStep("identity");
    }
  };

  const chooseProtocol = (p: "imap" | "pop3") => {
    setProtocol(p);
    const c = detect?.incoming.find((i) => i.protocol === p);
    if (c) setIncoming(c);
  };

  const accountInput = () => ({
    id: 0, name: email.trim(), email: email.trim(), fullName: name.trim(), kind: graph ? "imap" : incoming.protocol,
    inHost: incoming.host, inPort: Number(incoming.port), inSecurity: incoming.security,
    outHost: outgoing.host, outPort: Number(outgoing.port), outSecurity: outgoing.security,
    username: incoming.username || email.trim(), outUsername: outgoing.username || incoming.username || email.trim(),
    password: remember || incoming.auth !== "oauth2" ? password : "", auth: incoming.auth,
    oauthProvider: incoming.auth === "oauth2" ? detect?.oauthProvider || (incoming.host.includes("gmail") ? "google" : "microsoft") : "",
    checkOnStart: true, checkEvery: 10, leaveOnServer: true, junkEnabled: true, junkMove: true, junkMarkRead: false,
  });

  const retest = async () => {
    setTesting(true);
    setError("");
    try {
      const l = await api.testAccount(accountInput());
      setLog(l);
    } catch (e) { setError(errText(e)); } finally { setTesting(false); }
  };

  /** Microsoft's own way in: for work and school addresses, whose organization often switches IMAP off */
  const graph = incoming.protocol === "graph";
  const imapWay = detect?.incoming.find((i) => i.protocol === "imap");
  const chooseGraph = () => { setIncoming({ protocol: "graph", host: "graph.microsoft.com", port: 443, security: "ssl", username: email.trim(), auth: "oauth2" }); setOutgoing({ protocol: "smtp", host: "graph.microsoft.com", port: 443, security: "ssl", username: email.trim(), auth: "oauth2" }); };
  const chooseImap = () => { if (imapWay) { setIncoming(imapWay); setProtocol("imap"); } if (detect?.outgoing) setOutgoing(detect.outgoing); };

  const providerName = detect?.oauthProvider === "microsoft" ? "Microsoft" : "Google";

  const finish = async () => {
    setError("");
    if (incoming.auth !== "oauth2" && !password) { setError("Please enter your password (or an app password from your provider)."); return; }
    setStep("creating");
    const input = accountInput();
    try {
      if (input.auth !== "oauth2") {
        const l = await api.testAccount(input);
        setLog(l);
      }
      const id = await api.saveAccount(input);
      if (input.auth === "oauth2") {
        try {
          await api.oauthSignIn(id, graph ? "microsoft-mail" : input.oauthProvider, input.email);
        } catch (e) {
          // don't keep an account that can't sign in
          await api.deleteAccount(id).catch(() => {});
          await app.refresh();
          const own = input.oauthProvider === "microsoft";
          if (own) setMicrosoft(true);
          setError(`Sign-in didn't finish: ${errText(e)} ${!own ? "You can try again, or use an app password instead." : graph ? "Your organization may have to allow Tamurt first: ask its IT support." : "If IMAP is switched off for this address, choose Microsoft 365 below and sign in again."}`);
          setStep("found");
          return;
        }
      }
      await app.refresh();
      app.invalidate();
      setStep("done");
      app.getNewMail(id);
    } catch (e) {
      setError(errText(e));
      setStep(detect?.incoming.length ? "found" : "manual");
    }
  };

  const serverRow = (label: string, cfg: ServerCfg, set: (c: ServerCfg) => void, outgoingRow = false) => (
    <tr>
      <th>{label}</th>
      <td data-label="Protocol">
        {outgoingRow ? <span className="proto">SMTP</span> : (
          <select value={cfg.protocol} onChange={(e) => set({ ...cfg, protocol: e.target.value, port: defaultPort(e.target.value, cfg.security) })}>
            <option value="imap">IMAP</option><option value="pop3">POP3</option>
          </select>
        )}
      </td>
      <td data-label="Server"><input value={cfg.host} onChange={(e) => set({ ...cfg, host: e.target.value })} placeholder={outgoingRow ? "smtp.example.com" : "imap.example.com"} /></td>
      <td data-label="Port"><input className="port" type="number" value={cfg.port} onChange={(e) => set({ ...cfg, port: Number(e.target.value) })} /></td>
      <td data-label="Security">
        <select value={cfg.security} onChange={(e) => set({ ...cfg, security: e.target.value, port: defaultPort(outgoingRow ? "smtp" : cfg.protocol, e.target.value) })}>
          <option value="ssl">SSL/TLS</option><option value="starttls">STARTTLS</option><option value="none">None</option>
        </select>
      </td>
      <td data-label="Authentication">
        <select value={cfg.auth} onChange={(e) => set({ ...cfg, auth: e.target.value })}>
          <option value="password">Normal password</option><option value="oauth2">OAuth2 sign-in</option>
        </select>
      </td>
      <td data-label="Username"><input value={cfg.username} onChange={(e) => set({ ...cfg, username: e.target.value })} placeholder={email} /></td>
    </tr>
  );

  const footer = (() => {
    switch (step) {
      case "identity":
        return <>
          <button className="btn wiz-alt" onClick={() => { const d = emailOk ? email.split("@")[1] : ""; setIncoming({ protocol: "imap", host: d ? `imap.${d}` : "", port: 993, security: "ssl", username: email, auth: "password" }); setOutgoing({ protocol: "smtp", host: d ? `smtp.${d}` : "", port: 465, security: "ssl", username: email, auth: "password" }); setStep("manual"); }}>Configure manually</button>
          <div className="grow" />
          <button className="btn" onClick={onClose}>Cancel</button>
          <button className="btn primary" disabled={!emailOk || !name.trim()} onClick={runDetect}>Continue</button>
        </>;
      case "found":
        return <>
          <button className="btn wiz-alt" onClick={() => { if (graph) chooseImap(); setStep("manual"); }}>Configure manually</button>
          <div className="grow" />
          <button className="btn" onClick={onClose}>Cancel</button>
          {detect?.source === "bridgeOff" && <button className="btn" onClick={runDetect}>Check again</button>}
          <button className="btn primary" disabled={detect?.source === "bridgeOff"} onClick={finish}>{incoming.auth === "oauth2" ? `Sign in with ${providerName}` : "Done"}</button>
        </>;
      case "manual":
        return <>
          <button className="btn wiz-alt" onClick={retest} disabled={testing}>{testing ? "Testing..." : "Re-test"}</button>
          <div className="grow" />
          <button className="btn" onClick={() => setStep(detect?.incoming.length ? "found" : "identity")}>Back</button>
          <button className="btn primary" onClick={finish} disabled={!incoming.host || !outgoing.host}>Done</button>
        </>;
      case "done":
        return <><div className="grow" /><button className="btn primary" onClick={onClose}>Finish</button></>;
      default:
        return <><div className="grow" /><button className="btn" onClick={onClose}>Cancel</button></>;
    }
  })();

  return (
    <Dialog title="Account Setup" onClose={onClose} width={step === "manual" ? 900 : 620} footer={footer} className="wizard">
      <div className="wizard-head">
        <Logo size={40} />
        <div>
          <h2>Set up your existing email address</h2>
          <p className="muted">Tamurt finds your server settings automatically. Your password stays on this {isAndroid ? "phone" : "computer"}.</p>
        </div>
      </div>
      {error && <div className="notice error"><AlertCircle size={16} /> {error}</div>}
      {(step === "identity" || step === "detecting") && (
        <div className="wizard-form">
          <Field label="Your full name" hint="Your name, as shown to others">
            <input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="Jane Doe" />
          </Field>
          <Field label="Email address" hint="Your existing email address">
            <input value={email} onChange={(e) => setEmail(e.target.value)} placeholder="jane@example.com" onKeyDown={(e) => e.key === "Enter" && emailOk && name && runDetect()} />
          </Field>
          <Field label="Password" hint="Some providers need an app password or a browser sign-in">
            <span className="pw-wrap">
              <input type={showPw ? "text" : "password"} value={password} onChange={(e) => setPassword(e.target.value)} />
              <button className="icon-btn tiny" onClick={() => setShowPw(!showPw)} title={showPw ? "Hide" : "Show"}>{showPw ? <EyeOff size={14} /> : <Eye size={14} />}</button>
            </span>
          </Field>
          <Toggle checked={remember} onChange={setRemember} label="Remember password" />
          {step === "detecting" && <div className="detecting"><Loader2 size={18} className="spin" /> Looking up configuration for {email.split("@")[1]}...</div>}
        </div>
      )}
      {step === "found" && detect && (
        <div className="wizard-found">
          {detect.source === "bridgeOff" ? <div className="notice warn"><AlertCircle size={16} /> Proton Mail Bridge isn't running on this computer. It needs a paid Proton plan.</div> : <div className="notice ok"><CheckCircle2 size={16} /> {({
            provider: "Configuration found in Tamurt's provider list",
            autoconfig: "Configuration found at your email provider",
            ispdb: "Configuration found in Thunderbird's provider database",
            mx: "Found who hosts this address's mail",
            microsoft365: "This work or school address uses Microsoft 365",
            bridge: "Proton Mail Bridge is running on this computer",
          } as Record<string, string>)[detect.source] ?? "Configuration found by trying common server names"}</div>}
          {/* without Bridge there is nothing to choose or check yet */}
          {detect.source !== "bridgeOff" && <><div className="proto-choice">
            {microsoft ? <>
              <label className={"proto-card" + (graph ? " on" : "")}>
                <input type="radio" checked={graph} onChange={chooseGraph} />
                <div><b>Microsoft 365</b><div className="muted small">Microsoft's own way in. It works where IMAP is switched off, with shared mailboxes and the people of your organization.</div></div>
              </label>
              <label className={"proto-card" + (!graph ? " on" : "")}>
                <input type="radio" checked={!graph} onChange={chooseImap} />
                <div><b>IMAP</b><div className="muted small">The way every mail app knows, if your organization allows it.</div></div>
              </label>
            </> : <>
            {detect.incoming.some((i) => i.protocol === "imap") && (
              <label className={"proto-card" + (protocol === "imap" ? " on" : "")}>
                <input type="radio" checked={protocol === "imap"} onChange={() => chooseProtocol("imap")} />
                <div><b>IMAP (remote folders)</b><div className="muted small">Keep your folders and email in sync on the server.</div></div>
              </label>
            )}
            {detect.incoming.some((i) => i.protocol === "pop3") && (
              <label className={"proto-card" + (protocol === "pop3" ? " on" : "")}>
                <input type="radio" checked={protocol === "pop3"} onChange={() => chooseProtocol("pop3")} />
                <div><b>POP3 (keep mail on your {isAndroid ? "phone" : "computer"})</b><div className="muted small">Download messages to this {isAndroid ? "phone" : "computer"}.</div></div>
              </label>
            )}</>}
          </div>
          {!graph && <table className="found-table">
            <tbody>
              <tr><th><Mail size={14} /> Incoming</th><td>{incoming.protocol.toUpperCase()}</td><td>{incoming.host}:{incoming.port}</td><td>{SEC_LABEL[incoming.security]}</td></tr>
              {outgoing.host && <tr><th><Server size={14} /> Outgoing</th><td>SMTP</td><td>{outgoing.host}:{outgoing.port}</td><td>{SEC_LABEL[outgoing.security]}</td></tr>}
              <tr><th>Username</th><td colSpan={3}>{incoming.username || email}</td></tr>
              <tr><th><ShieldCheck size={14} /> Sign-in</th><td colSpan={3}>{incoming.auth === "oauth2" ? `Browser sign-in with ${detect.oauthProvider === "google" ? "Google" : "Microsoft"} (OAuth2)` : "Password"}</td></tr>
            </tbody>
          </table>}</>}
          {incoming.auth !== "oauth2" && detect.help && (
            <div className="wizard-tip">
              <b>{detect.help.title}</b>
              <ol>{detect.help.steps.map((t) => <li key={t}>{t}</li>)}</ol>
              <button className="link-btn" onClick={() => api.openExternal(detect.help!.link)}>{detect.help.linkLabel}</button>
              {detect.source !== "bridgeOff" && <Field label={detect.help.passwordLabel}><input type="password" value={password} onChange={(e) => setPassword(e.target.value)} /></Field>}
            </div>
          )}
          {incoming.auth !== "oauth2" && detect.oauthProvider === "google" && (
            <div className="wizard-tip">
              <b>Gmail needs an app password.</b> Your normal Google password won't work here. In your Google Account turn on 2-Step Verification, create an app password, and paste it below.
              <button className="link-btn" onClick={() => api.openExternal("https://myaccount.google.com/apppasswords")}>Open Google app passwords</button>
              {(!!app.boot?.oauthBuiltIn?.google || !!String(app.setting("oauth.google.clientId") || "").trim()) && (
                <button className="link-btn" onClick={() => { setIncoming({ ...incoming, auth: "oauth2" }); setOutgoing({ ...outgoing, auth: "oauth2" }); }}>Sign in with Google instead</button>
              )}
              <Field label="App password"><input type="password" value={password} placeholder="16 letters, spaces are fine" onChange={(e) => setPassword(e.target.value.replace(/\s+/g, ""))} /></Field>
            </div>
          )}
          {incoming.auth !== "oauth2" && detect.oauthProvider === "microsoft" && (
            <div className="wizard-tip">
              <b>Outlook.com and Hotmail only allow browser sign-in.</b> Add a Microsoft app key in Settings &gt; Privacy and security &gt; Sign-in app keys first; a password will be refused.
            </div>
          )}
          {incoming.auth === "oauth2" && (
            <div className="wizard-tip">
              <b>Sign in with {providerName}.</b> Your browser opens {providerName}'s own sign-in page. Choose your account and allow Tamurt to read and send your mail, then come back here. Tamurt never sees your {providerName} password.{graph && " If Microsoft says that an administrator has to approve Tamurt, only the IT support of your organization can do that."}
              {!microsoft && <button className="link-btn" onClick={() => { setIncoming({ ...incoming, auth: "password" }); setOutgoing({ ...outgoing, auth: "password" }); }}>Use an app password instead</button>}
            </div>
          )}
          {log.length > 0 && <details className="log"><summary>Details</summary>{log.map((l, i) => <div key={i}>{l}</div>)}</details>}
        </div>
      )}
      {step === "manual" && (
        <div className="wizard-manual">
          <table className="manual-table">
            <thead><tr><th /><th>Protocol</th><th>Server</th><th>Port</th><th>Security</th><th>Authentication</th><th>Username</th></tr></thead>
            <tbody>
              {serverRow("Incoming", incoming, setIncoming)}
              {serverRow("Outgoing", outgoing, setOutgoing, true)}
            </tbody>
          </table>
          <Field label="Password"><input type="password" value={password} onChange={(e) => setPassword(e.target.value)} /></Field>
          {log.length > 0 && <div className="log">{log.map((l, i) => <div key={i}>{l}</div>)}</div>}
        </div>
      )}
      {step === "creating" && (
        <div className="detecting">
          <Loader2 size={18} className="spin" />
          {incoming.auth === "oauth2"
            ? <span>Waiting for you to sign in with {providerName} in your browser. Choose <b>{email.trim()}</b> in the account list, then come back here.</span>
            : <span>Checking your password and creating the account...</span>}
        </div>
      )}
      {step === "done" && (
        <div className="wizard-done">
          <CheckCircle2 size={40} className="ok-icon" />
          <h3>Account successfully created</h3>
          <p className="muted">{email} is ready. Tamurt is downloading your messages.</p>
          {error && <p className="muted small">{error}</p>}
        </div>
      )}
    </Dialog>
  );
}
