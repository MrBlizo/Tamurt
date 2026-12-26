import React, { useEffect, useRef, useState } from "react";
import { motion } from "motion/react";
import { Check } from "lucide-react";
import { api, errText } from "../api";
import { useApp } from "../store";
import { blankCompose } from "../mailActions";
import { isAndroid, usePhone } from "../util";
import { SNAP, SPRING } from "../motion";
import { LEVEL, useBack } from "../back";

// One short survey, asked once after a week. The answers go as an ordinary email from the
// person's own account to Tamurt's support address, and they read it before it goes. Nothing
// else leaves the device: no counting, no page that is visited.

const SUPPORT = "welcome.tamurt@proton.me";
const DAY = 86_400_000;
export const GITHUB = "https://github.com/MrBlizo/Tamurt";

const Q: { ask: string; hint: string; max: number; o: string[] }[] = [
  { ask: "What do you use Tamurt for?", hint: "Choose all that fit", max: 9, o: ["Personal mail", "Work", "Study"] },
  { ask: "What did you use before?", hint: "Choose one", max: 1, o: ["Gmail", "Outlook or Windows Mail", "Thunderbird", "Another app"] },
  { ask: "What should come next?", hint: "Choose up to two", max: 2, o: ["Android widgets and tablets", "Inviting people to meetings", "Microsoft 365 work accounts", "Import from Outlook"] },
  { ask: "What bothers you most today?", hint: "Choose one", max: 1, o: ["Nothing", "Something is missing", "Something doesn't work", "It is slow", "Things are hard to find"] },
];
const WORDS = "What do you want in Tamurt?";

/** Asks once, in a quiet moment: nothing open, nothing being written, Tamurt in front for a while. */
export function useSurvey(phone: boolean) {
  const app = useApp();
  const now = useRef(app); now.current = app;
  const last = useRef(Date.now());
  useEffect(() => {
    if (!app.boot || app.boot.screenshot) return;
    // Tamurt starts to count here; who has had it for longer is asked tomorrow
    if (!app.setting("app.since")) app.setSetting("app.since", Date.now() - (app.boot.accounts.some((a) => a.kind !== "local") ? 6 * DAY : 0));
    const busy = () => { last.current = Date.now(); };
    window.addEventListener("keydown", busy, true);
    window.addEventListener("pointerdown", busy, true);
    const born = Date.now();
    const t = setInterval(() => {
      const a = now.current, quiet = (window as any).__quiet ?? 20_000;
      if (a.setting("survey.done") || !a.setting("app.onboarded") || Date.now() - a.setting<number>("app.since") < 7 * DAY) return;
      if (Date.now() - born < quiet * 4 || Date.now() - last.current < quiet || Date.now() - last.current > quiet * 30) return;
      if (a.dialog || a.composes.length || a.setting("app.offline") || document.visibilityState !== "visible" || !document.hasFocus() || !a.accounts.some((x) => x.kind !== "local")) return;
      if (document.querySelector(".note-page:focus-within, .modal-backdrop, .vw, .lock-screen, .menu, .menu-sheet") || (document.activeElement as HTMLElement)?.closest?.("input,textarea,[contenteditable=true]")) return;
      if (phone && document.querySelector(".tab-panel:not([style*='none']) .m3-sheet")) return;
      a.setSetting("survey.done", Date.now());
      a.openDialog("survey");
    }, Math.min(5000, (window as any).__quiet ?? 5000));
    return () => { clearInterval(t); window.removeEventListener("keydown", busy, true); window.removeEventListener("pointerdown", busy, true); };
  }, [!!app.boot, phone]);
}

/** The buttons to help Tamurt along: the same for everybody, whatever they answered. */
export function HelpButtons({ small }: { small?: boolean }) {
  const app = useApp();
  const go = (f: () => Promise<unknown>) => f().catch((e) => app.toast(errText(e), "error"));
  return <>
    {app.boot?.store && !isAndroid && <button className={"btn" + (small ? "" : " primary")} onClick={() => go(() => api.rate())}>Rate in the Microsoft Store</button>}
    <button className={"btn" + (small ? "" : app.boot?.store && !isAndroid ? " soft" : " primary")} onClick={() => go(() => api.openExternal(GITHUB))}>Star on GitHub</button>
  </>;
}

export function Survey({ onClose }: { onClose: () => void }) {
  const app = useApp();
  const phone = usePhone();
  const [step, setStep] = useState(0);
  const [picked, setPicked] = useState<Record<number, number[]>>({});
  const [words, setWords] = useState("");
  const [busy, setBusy] = useState(false);
  const [sent, setSent] = useState(false);
  const last = Q.length, check = last + 1, thanks = last + 2;
  const blank = blankCompose(app), c = { ...blank, fromAddr: blank.fromAddr || app.accountOf(blank.accountId)?.email || "" };
  useBack(true, () => (step > 0 && step <= check ? setStep(step - 1) : onClose()), LEVEL.dialog);
  useEffect(() => {
    const k = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); onClose(); } };
    window.addEventListener("keydown", k, true);
    return () => window.removeEventListener("keydown", k, true);
  }, [onClose]);
  const lines: [string, string][] = [
    ...Q.map((q, i): [string, string] => [q.ask, (picked[i] || []).map((n) => q.o[n]).join(", ") || "Skipped"]),
    [WORDS, words.trim() || "Skipped"], ["Tamurt", `${app.boot?.version}, ${isAndroid ? "Android" : "Windows"}`],
  ];
  const nothing = !words.trim() && !Object.values(picked).some((x) => x.length);
  const pick = (i: number) => setPicked((p) => {
    const have = p[step] || [], next = have.includes(i) ? have.filter((x) => x !== i) : [...have, i];
    return { ...p, [step]: next.slice(-Q[step].max).sort() };
  });
  const send = async () => {
    setBusy(true);
    try {
      await api.send({ ...c, to: [SUPPORT], subject: "Tamurt survey", bodyHtml: "", bodyText: lines.map(([k, v]) => `${k}\n${v}`).join("\n\n"), isHtml: false, attachments: [], replyTo: "", sendAt: Date.now() }, false);
      setSent(true); setStep(thanks); app.invalidate();
    } catch (e) { app.toast(`Your answers could not be sent: ${errText(e)}`, "error"); }
    setBusy(false);
  };
  // nothing was answered: there is nothing to send
  const next = () => setStep((s) => (s === last && nothing ? thanks : s + 1));
  const q = Q[step];
  return (
    <motion.div className={"modal-backdrop survey-back" + (phone ? " on-phone" : "")} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0, pointerEvents: "none" }} transition={{ duration: 0.14 }}>
      <motion.div className="survey" role="dialog" aria-label="A short survey" initial={phone ? { y: 40 } : { scale: 0.95, y: 10 }} animate={{ scale: 1, y: 0 }} exit={{ y: 10 }} transition={phone ? SPRING : SNAP}>
        {step <= last && <>
          <div className="survey-top"><div aria-hidden>{[...Q, 0].map((_, i) => <i key={i} className={i <= step ? "on" : ""} />)}</div><span>{step + 1} of {last + 1}</span></div>
          {step === 0 && <p>Your answers decide what Tamurt gets next. You will only be asked once.</p>}
          <h1>{q ? q.ask : WORDS}</h1>
          <p className="survey-hint">{q ? q.hint : "In your own words, if you like"}</p>
          {q ? <div className="survey-options" role="group" aria-label={q.ask}>{q.o.map((o, i) => { const on = (picked[step] || []).includes(i); return (
            <button key={o} className={(on ? "on" : "") + (q.max === 1 ? " one" : "")} aria-pressed={on} onClick={() => pick(i)}><span aria-hidden>{on && <Check size={14} strokeWidth={3.4} />}</span>{o}</button>); })}</div>
            : <textarea autoFocus={!phone} dir="auto" value={words} maxLength={4000} placeholder="A feature, a problem, anything" aria-label={WORDS} onChange={(e) => setWords(e.target.value)} />}
          <div className="survey-gap" />
          <div className="survey-foot"><button className="btn quiet" onClick={() => (step === 0 ? setStep(thanks) : next())}>{step === 0 ? "No thanks" : "Skip"}</button><span className="grow" />
            {step > 0 && <button className="btn quiet" onClick={() => setStep(step - 1)}>Back</button>}<button className="btn primary" onClick={next}>{step === last ? (nothing ? "Done" : "See what we send") : "Next"}</button></div>
        </>}
        {step === check && <>
          <h1>This is what we send</h1>
          <p>It goes as an email from your own account, so we see your address and can write back. It goes to Tamurt, not to the Microsoft Store.</p>
          <div className="survey-mail"><dl><dt>From</dt><dd>{c.fromAddr}</dd><dt>To</dt><dd>{SUPPORT}</dd></dl>{lines.map(([k, v]) => <div key={k}><span>{k}</span><b dir="auto">{v}</b></div>)}</div>
          <div className="survey-gap" />
          <div className="survey-foot"><button className="btn quiet" disabled={busy} onClick={() => setStep(thanks)}>Don't send</button><span className="grow" /><button className="btn quiet" disabled={busy} onClick={() => setStep(last)}>Back</button><button className="btn primary" disabled={busy} onClick={send}>{busy ? "Sending" : "Send"}</button></div>
        </>}
        {step === thanks && <div className="survey-end">
          <svg aria-hidden="true" viewBox="0 0 560 190" preserveAspectRatio="xMidYMax slice"><rect width="560" height="190" fill="#17686a" /><circle cx="392" cy="70" r="34" fill="#f8a94a" /><path d="M0 190V128l90-62 74 58 92-90 120 104 74-44 110 66v30z" fill="#0f4a4b" /><path d="m256 34 48 42-24 6-14-10-20 16-22-8z" fill="#f2efe6" /><path d="M0 190v-32c90-34 170-4 262-10s190-40 298-6v48z" fill="#e2701f" /><path d="M0 190v-10c130-26 240 8 560-12v22z" fill="#f8a94a" /></svg>
          <h1>{sent ? "Thank you for your answers" : "That's fine, we won't ask again"}</h1>
          <p>One more thing, if you have a minute: {app.boot?.store && !isAndroid ? "rate Tamurt in the Store or give it a star on GitHub" : "give Tamurt a star on GitHub"}. It is how other people find a small app like this one.</p>
          <div className="survey-gap" />
          <div className="survey-foot"><HelpButtons /><span className="grow" /><button className="btn quiet" onClick={onClose}>{phone ? "Not now" : "Close"}</button></div>
        </div>}
      </motion.div>
    </motion.div>
  );
}
