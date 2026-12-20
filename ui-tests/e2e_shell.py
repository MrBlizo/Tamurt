#!/usr/bin/env python3
"""Keeps a set-up test instance of Tamurt running, for looking into failures by hand.
   python3 ui-tests/e2e_shell.py &   then   python3 ui-tests/e2e_js.py "return T.text()"   """
import sys, time
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
import e2e, sections, tempfile
e2e.ensure_dovecot(); e2e.seed(); smtp = e2e.start_smtp()
home = Path(tempfile.mkdtemp(prefix="tamurt-shell-")); app = e2e.App(home); app.start()
ctx = {"user": e2e.USER, "me": e2e.ME, "imap": e2e.imap, "sent_by_smtp": e2e.sent_by_smtp, "check": e2e.check, "skip": e2e.skip, "home": home, "imap_port": e2e.IMAP_PORT, "smtp_port": e2e.SMTP_PORT}
sections.first_run(app, ctx); sections.account_setup(app, ctx)
Path("/tmp/e2e-port").write_text(f"{e2e.BRIDGE_PORT} {e2e.USER}")
print("ready", e2e.BRIDGE_PORT, e2e.USER, flush=True)
while True: time.sleep(5)
