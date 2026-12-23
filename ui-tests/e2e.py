#!/usr/bin/env python3
"""End-to-end test of the whole of Tamurt: the real app, real mail servers, every tab.

The app is built with `cargo build --features e2e` and started on a virtual screen
(Xvfb). Its test-only bridge runs each step as JavaScript inside the real window, so
every click goes through the real interface, the real Rust code and the real database.
Mail comes from a real IMAP server (Dovecot, tests/dovecot/start.sh) and goes out
through a local SMTP server that delivers it back into Dovecot, so sending to yourself
arrives like real mail.

    cargo build --features e2e && python3 ui-tests/e2e.py [--shots DIR]

Native file pickers and printing open system windows the test cannot drive; those
are reported as skipped.
"""
import imaplib
import json
import os
import random
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from email.message import EmailMessage
from email.utils import formatdate, make_msgid
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
APP = ROOT / "target" / "debug" / "tamurt"
IMAP_PORT = 10143
SMTP_PORT = 10025
BRIDGE_PORT = 17400 + random.randint(0, 500)
SHOTS = Path(sys.argv[sys.argv.index("--shots") + 1]) if "--shots" in sys.argv else None
ONLY = sys.argv[sys.argv.index("--only") + 1].split(",") if "--only" in sys.argv else None

USER = f"e2e{random.randint(100000, 999999)}"
ME = f"{USER}@test.example"
results = []  # (section, name, ok, detail)
section = "setup"


def check(cond, name, detail=""):
    results.append((section, name, bool(cond), detail))
    print(("  PASS " if cond else "  FAIL ") + name + (f"  [{detail}]" if detail and not cond else ""), flush=True)
    return bool(cond)


def skip(name, why):
    results.append((section, name, None, why))
    print(f"  SKIP {name}  ({why})", flush=True)


# ---------------------------------------------------------------- mail servers

def imap(user=USER):
    c = imaplib.IMAP4("127.0.0.1", IMAP_PORT)
    c.login(user, "secret")
    return c


def ensure_dovecot():
    try:
        socket.create_connection(("127.0.0.1", IMAP_PORT), 2).close()
        return
    except OSError:
        pass
    subprocess.Popen(["bash", str(ROOT / "tests/dovecot/start.sh")], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).wait()
    for _ in range(50):
        try:
            socket.create_connection(("127.0.0.1", IMAP_PORT), 2).close()
            return
        except OSError:
            time.sleep(0.2)
    raise SystemExit("Dovecot did not start")


sent_by_smtp = []  # (from, [to], raw bytes)


def start_smtp():
    """An SMTP server that accepts any sign-in and delivers mail for test users into Dovecot."""
    from aiosmtpd.controller import Controller
    from aiosmtpd.smtp import AuthResult, LoginPassword

    class Handler:
        async def handle_DATA(self, server, session, envelope):
            raw = envelope.original_content or envelope.content
            sent_by_smtp.append((envelope.mail_from, list(envelope.rcpt_tos), raw))
            for rcpt in envelope.rcpt_tos:
                if rcpt.lower().endswith("@test.example"):
                    c = imap(rcpt.split("@")[0])
                    c.append("INBOX", None, None, raw)
                    c.logout()
            return "250 OK"

    def auth(server, session, envelope, mechanism, auth_data):
        return AuthResult(success=isinstance(auth_data, LoginPassword))

    ctl = Controller(Handler(), hostname="127.0.0.1", port=SMTP_PORT, authenticator=auth, auth_require_tls=False, auth_exclude_mechanism=["CRAM-MD5"])
    ctl.start()
    return ctl


def seed():
    """The test user's mailbox: conversations, a newsletter, pictures, an invitation, attachments, plenty of mail."""
    c = imap()
    for f in ["Sent", "Archive", "Junk", "Trash", "Drafts", "Projects"]:
        c.create(f)
    now = time.time()

    def msg(subject, frm, to=ME, body="Hello", when=0.0, mid=None, irt=None, refs=None, html=None, extra=None, attach=None, related=None):
        m = EmailMessage()
        m["From"], m["To"], m["Subject"] = frm, to, subject
        m["Date"] = formatdate(now - when, localtime=True)
        m["Message-ID"] = mid or make_msgid(domain="seed.example")
        if irt:
            m["In-Reply-To"] = irt
        if refs:
            m["References"] = refs
        for k, v in (extra or {}).items():
            m[k] = v
        m.set_content(body)
        if html:
            m.add_alternative(html, subtype="html")
            if related:
                m.get_payload()[1].add_related(related[0], maintype="image", subtype="png", cid=related[1])
        for name, mime, data in attach or []:
            mt, st = mime.split("/")
            m.add_attachment(data, maintype=mt, subtype=st, filename=name)
        return m.as_bytes()

    def put(folder, raw, flags=""):
        c.append(folder, flags or None, None, raw)

    day = 86400
    lodge = "Studentlodge Bolligen <welcome@lodge.example>"
    put("INBOX", msg("Welcome to Studentlodge Bolligen", lodge, body="Welcome! Your room is ready on January 4.", when=10 * day, mid="<w1@lodge.example>"))
    put("Sent", msg("Re: Welcome to Studentlodge Bolligen", f"Me <{ME}>", to="welcome@lodge.example", body="Thank you!", when=9 * day,
                    mid="<r1@me.example>", irt="<w1@lodge.example>", refs="<w1@lodge.example>"), "\\Seen")
    # their next email has no reference: Tamurt must still put it in the same conversation (AW:/WG: like Gmail)
    put("INBOX", msg("AW: WG: Welcome to Studentlodge Bolligen", lodge, body="See you on Monday at 2 pm.", when=8 * day))
    png = bytes.fromhex("89504e470d0a1a0a0000000d4948445200000001000000010806000000"
                        "1f15c4890000000d49444154789c63f8cfc0f01f0005000201c9a2bd400000000049454e44ae426082")
    put("INBOX", msg("Your rental contract", "Aushilfe <office@lodge.example>", body="The contract is attached.", when=5 * day,
                     attach=[("contract.pdf", "application/pdf", b"%PDF-1.4 test contract\n%%EOF")]))
    put("INBOX", msg("Big winter sale", "Shop News <news@shop.example>", body="50% off everything", when=4 * day,
                     html='<p>Sale!</p><img id="logo" src="cid:logo@shop"><img id="remote" src="https://cdn.shop.example/banner.png" width="300" height="60">',
                     related=(png, "<logo@shop>"),
                     extra={"List-Unsubscribe": "<mailto:leave@shop.example?subject=unsubscribe>"}))
    ics = ("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//e2e//EN\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:e2e-meeting@test\r\n"
           "DTSTART:20270112T090000Z\r\nDTEND:20270112T100000Z\r\nSUMMARY:Group meeting with Prof. Arenz\r\nLOCATION:Bern\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
    put("INBOX", msg("Invitation: Group meeting", "Lab Office <lab@unibe.example>", body="Please join.", when=3 * day,
                     attach=[("invite.ics", "text/calendar", ics.encode())]))
    put("INBOX", msg("URGENT you won a prize, claim now", "Prize Team <winner@spam.example>", body="Click here to claim your $1000000 prize now", when=2 * day))
    for i in range(60):
        put("INBOX", msg(f"Lab notes {i + 1}", "Ahmad Tirmidzi <ahmad@unibe.example>", body=f"Notes number {i + 1}", when=(30 + i) * day), "\\Seen")
    put("INBOX", msg("Hello from Fatima", "Fatima Zahra <fatima@family.example>", body="How is Bern?", when=3600))
    c.logout()


# ---------------------------------------------------------------- the app

HELPERS = r"""
if (!window.T) window.T = (() => {
  const vis = (e) => !!e && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== "hidden";
  const all = (sel, text) => [...document.querySelectorAll(sel)].filter((e) => vis(e) && (text == null || (e.innerText || e.value || e.title || e.getAttribute("aria-label") || "").toLowerCase().includes(text.toLowerCase())));
  const one = (sel, text) => { const e = all(sel, text)[0]; if (!e) throw new Error(`not found: ${sel} ${text ?? ""}`); return e; };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const wait = async (sel, text, ms = 10000) => { const t = Date.now(); while (Date.now() - t < ms) { const e = all(sel, text)[0]; if (e) return e; await sleep(100); } throw new Error(`timed out waiting for ${sel} ${text ?? ""}`); };
  const gone = async (sel, text, ms = 10000) => { const t = Date.now(); while (Date.now() - t < ms) { if (!all(sel, text).length) return true; await sleep(100); } throw new Error(`still there: ${sel} ${text ?? ""}`); };
  const mouse = (e, type, extra = {}) => { const r = e.getBoundingClientRect(); e.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, clientX: r.x + r.width / 2, clientY: r.y + r.height / 2, button: type === "contextmenu" ? 2 : 0, ...extra })); };
  const click = (sel, text, extra) => { const e = typeof sel === "string" ? one(sel, text) : sel; e.scrollIntoView({ block: "nearest" }); for (const t of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) mouse(e, t, extra); return true; };
  const dbl = (sel, text) => { const e = one(sel, text); click(e); mouse(e, "dblclick"); return true; };
  const rclick = (sel, text) => { const e = one(sel, text); mouse(e, "mousedown", { button: 2 }); mouse(e, "contextmenu"); return true; };
  const set = (sel, value, text) => {
    const e = typeof sel === "string" ? one(sel, text) : sel;
    e.focus();
    if (e.isContentEditable) { e.innerHTML = value; e.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; }
    const proto = e.tagName === "SELECT" ? HTMLSelectElement.prototype : e.tagName === "TEXTAREA" ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, "value").set.call(e, value);
    e.dispatchEvent(new Event("input", { bubbles: true }));
    e.dispatchEvent(new Event("change", { bubbles: true }));
    return true;
  };
  const key = (k, mods = {}, target) => { const t = target || document.activeElement || document.body; const o = { key: k, code: k.length === 1 ? "Key" + k.toUpperCase() : k, bubbles: true, cancelable: true, ...mods }; t.dispatchEvent(new KeyboardEvent("keydown", o)); t.dispatchEvent(new KeyboardEvent("keyup", o)); return true; };
  const menu = async (text) => { await sleep(150); click(await wait(".menu-item", text, 4000)); await sleep(150); return true; };
  const text = () => document.body.innerText;
  const invoke = (cmd, args = {}) => window.__TAURI_INTERNALS__.invoke(cmd, args);
  const errors = window.__e2eErrors = window.__e2eErrors || [];
  if (!window.__e2eHooked) { window.__e2eHooked = true; window.addEventListener("error", (e) => errors.push(String(e.message))); window.addEventListener("unhandledrejection", (e) => errors.push("promise: " + String(e.reason && (e.reason.message || e.reason)))); }
  return { all, one, wait, gone, sleep, click, dbl, rclick, set, key, menu, text, invoke, errors, vis };
})();
"""


class App:
    def __init__(self, home):
        self.home = home
        self.proc = None
        self.sock = None

    def start(self):
        env = dict(os.environ, HOME=str(self.home), TAMURT_E2E_PORT=str(BRIDGE_PORT), WEBKIT_DISABLE_COMPOSITING_MODE="1",
                   XDG_DATA_HOME=str(self.home / ".local/share"), XDG_CONFIG_HOME=str(self.home / ".config"))
        self.proc = subprocess.Popen(["xvfb-run", "-a", "-s", "-screen 0 1440x900x24", str(APP)], env=env,
                                     stdout=open(self.home / "app.log", "ab"), stderr=subprocess.STDOUT, start_new_session=True)
        for _ in range(120):
            try:
                self.sock = socket.create_connection(("127.0.0.1", BRIDGE_PORT), 2)
                self.sock.settimeout(None)
                self.f = self.sock.makefile("rw")
                if self.js("return !!document.querySelector('#root > *')", timeout=5) is True:
                    # WebKitGTK on a virtual screen ends the app during a view transition (the round
                    # theme change); Windows and Android draw it with Chromium
                    self.js("document.startViewTransition = undefined; return true")
                    return
                self.f.close()
                self.sock.close()
            except (OSError, RuntimeError):
                try:
                    self.f.close()
                    self.sock.close()
                except Exception:  # noqa: BLE001
                    pass
            time.sleep(0.5)
        raise SystemExit("the app did not start; see " + str(self.home / "app.log"))

    def stop(self):
        if self.proc:
            try:
                os.killpg(self.proc.pid, 15)
            except ProcessLookupError:
                pass
            self.proc.wait(timeout=20)
            self.proc = None

    def js(self, code, timeout=30, window="main"):
        self.f.write(json.dumps({"window": window, "js": HELPERS + code, "timeoutMs": int(timeout * 1000)}) + "\n")
        self.f.flush()
        line = self.f.readline()
        if not line:
            raise RuntimeError("the app closed the connection")
        r = json.loads(line)
        if not r["ok"]:
            raise RuntimeError(r["value"].splitlines()[0][:300])
        return json.loads(r["value"])

    def ok(self, code, name, timeout=30, window="main"):
        """Runs a step; it passes when it returns something truthy without an error."""
        try:
            v = self.js(code, timeout, window)
            return check(v, name, repr(v)[:200])
        except Exception as e:  # noqa: BLE001
            return check(False, name, str(e)[:300])

    def shot(self, name):
        if not SHOTS:
            return
        SHOTS.mkdir(parents=True, exist_ok=True)
        xauth = next(Path("/tmp").glob("xvfb-run.*/Xauthority"), None)
        disp = None
        for p in Path("/proc").glob("[0-9]*/environ"):
            try:
                env = p.read_bytes().split(b"\0")
            except OSError:
                continue
            if any(e.startswith(b"TAMURT_E2E_PORT=" + str(BRIDGE_PORT).encode()) for e in env):
                disp = next((e.split(b"=", 1)[1].decode() for e in env if e.startswith(b"DISPLAY=")), None)
                xauth = next((e.split(b"=", 1)[1].decode() for e in env if e.startswith(b"XAUTHORITY=")), xauth)
                break
        if disp:
            subprocess.run(["import", "-window", "root", str(SHOTS / f"{name}.png")], env=dict(os.environ, DISPLAY=disp, XAUTHORITY=str(xauth)), check=False)


def run_section(name, fn, app):
    global section
    if ONLY and name not in ONLY:
        return
    section = name
    print(f"\n== {name}", flush=True)
    try:
        app.js("window.__e2eErrors && (window.__e2eErrors.length = 0); return true")
        fn(app)
    except Exception as e:  # noqa: BLE001
        check(False, f"{name}: section finished", "".join(traceback.format_exception_only(type(e), e)).strip()[:400])
    try:
        # close whatever the section left open
        app.js("for (let i = 0; i < 4; i++) { if (!T.all('.modal-backdrop').length && !T.all('.menu').length && !T.all('.command-palette').length) break; T.key('Escape', {}, document.activeElement || document.body); document.body.dispatchEvent(new MouseEvent('mousedown', {bubbles: true})); await T.sleep(150); } return true")
    except Exception:  # noqa: BLE001
        pass
    try:
        errs = app.js("return (window.__e2eErrors || []).slice(0, 5)")
        check(not errs, f"{name}: no script errors", "; ".join(errs))
    except Exception as e:  # noqa: BLE001
        check(False, f"{name}: app still answers", str(e)[:200])
    app.shot(name.replace(" ", "-").lower())


def main():
    from sections import SECTIONS  # noqa: E402  (ui-tests/sections.py)

    if not APP.exists():
        raise SystemExit("build the test app first: cargo build --features e2e")
    ensure_dovecot()
    seed()
    smtp = start_smtp()
    home = Path(tempfile.mkdtemp(prefix="tamurt-e2e-"))
    app = App(home)
    ctx = {"user": USER, "me": ME, "imap": imap, "sent_by_smtp": sent_by_smtp, "check": check, "skip": skip, "home": home,
           "imap_port": IMAP_PORT, "smtp_port": SMTP_PORT}
    try:
        app.start()
        for name, fn in SECTIONS:
            run_section(name, lambda a, fn=fn: fn(a, ctx), app)
    finally:
        app.stop()
        smtp.stop()
    total = [r for r in results if r[2] is not None]
    failed = [r for r in total if not r[2]]
    skipped = [r for r in results if r[2] is None]
    print(f"\n{len(total) - len(failed)} passed, {len(failed)} failed, {len(skipped)} skipped")
    for s, n, _, d in failed:
        print(f"  FAILED [{s}] {n}  {d}")
    (home / "results.json").write_text(json.dumps(results, indent=1))
    if not failed:
        shutil.rmtree(home, ignore_errors=True)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).parent))
    main()
