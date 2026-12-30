"""The steps of the end-to-end test, one function per part of Tamurt (see e2e.py).

Each step drives the real window; where an action should reach the mail server,
the test then looks at the server itself (IMAP) or at what the SMTP server received.
"""
import email
import email.policy
from email.message import EmailMessage
from email.utils import formatdate, make_msgid
import time


# ---------------------------------------------------------------- server-side checks

def on_server(ctx, folder, subject, flag=None, want=True, wait=20):
    """Whether an email with this subject is in the folder on the server (with the flag, if given)."""
    end = time.time() + wait
    while True:
        c = ctx["imap"]()
        found = False
        try:
            typ, _ = c.select(f'"{folder}"')
            if typ == "OK":
                _, data = c.uid("SEARCH", None, "SUBJECT", f'"{subject}"')
                uids = data[0].split()
                # the server's SUBJECT search matches parts ("Lab notes 1" finds "Lab notes 12"): keep exact ones
                exact = []
                for u in uids:
                    _, fl = c.uid("FETCH", u, "(FLAGS BODY.PEEK[HEADER.FIELDS (SUBJECT)])")
                    head = fl[0][1].decode(errors="ignore").split(":", 1)[-1].strip()
                    # the whole subject, or its beginning followed by a word break ("Lab notes 1" is not "Lab notes 12")
                    if head == subject or (head.startswith(subject) and not head[len(subject)].isalnum()):
                        exact.append(fl[0][0])
                found = any(flag.encode() in f for f in exact) if flag else bool(exact)
        finally:
            c.logout()
        if found == want or time.time() > end:
            return found == want
        time.sleep(0.7)


def smtp_got(ctx, pred, wait=40):
    end = time.time() + wait
    while time.time() < end:
        for frm, to, raw in list(ctx["sent_by_smtp"]):
            m = email.message_from_bytes(raw, policy=email.policy.default)
            if pred(m, to):
                return m
        time.sleep(0.5)
    return None


def go_folder(name):
    """Selects a folder of the test account (first match in the folder pane)."""
    return f"""{{ if (!T.all('.folder-row').length) {{ T.key('1', {{ctrlKey: true}}, document.body); await T.sleep(500); }}
      const rows = T.all('.folder-row').filter((r) => r.innerText.trim().split('\\n')[0].trim() === '{name}');
      T.click(rows[0] || T.one('.folder-row', '{name}')); await T.sleep(600); }} """


def card(subject):
    return f"T.all('.card-row', {subject!r})[0]"


def NAV(label):
    return f"T.all('.settings-nav *').find((e) => e.childElementCount <= 2 && (e.innerText || '').trim() === {label!r})"


CLOSE_COMPOSE = """T.click(T.all('.compose-win .icon-btn[title=Close], .compose-win button[title=Close]')[0]); await T.sleep(400);
  if (T.all('.dialog').length) { const b = T.all('.dialog-footer button').find((x) => /don.t save|discard/i.test(x.innerText)); if (b) T.click(b); } await T.sleep(300);"""


# ---------------------------------------------------------------- 1. first run

def first_run(app, ctx):
    app.ok("return T.text().includes('Welcome to Tamurt')", "a new user sees the welcome page")
    app.ok("T.click('button', 'Get started'); await T.sleep(300); return T.text().includes('Light') || T.text().includes('Dark')", "Get started shows the look choices")
    app.ok("T.click('.theme-card.dark'); await T.sleep(200); T.click('.theme-card.light'); return true", "the theme cards switch the look")
    app.ok("T.click('button', 'Continue'); await T.sleep(300); return !!T.all('button.big').length", "Continue reaches the account step")


# ---------------------------------------------------------------- 2. account

def account_setup(app, ctx):
    u, me = ctx["user"], ctx["me"]
    app.ok("T.click('button.big'); await T.wait('.dialog', 'Account Setup'); return true", "the account button opens Account Setup")
    app.ok(f"""
      T.set('.dialog input[placeholder="Jane Doe"]', 'E2E Tester');
      T.set('.dialog input[placeholder="jane@example.com"]', '{me}');
      const pw = T.all('.dialog input[type=password]')[0]; if (pw) T.set(pw, 'secret');
      T.click('.dialog button', 'Configure manually'); await T.wait('.manual-table'); return true""", "manual server settings can be opened")
    app.ok(f"""
      const rows = T.all('.manual-table tbody tr');
      const fill = (row, host, port, user) => {{
        const inputs = row.querySelectorAll('input'); const selects = row.querySelectorAll('select');
        const sec = [...selects].find((s) => [...s.options].some((o) => o.value === 'none'));
        T.set(sec, 'none'); T.set(inputs[0], host); T.set(inputs[1], String(port)); T.set(inputs[2], user);
      }};
      fill(rows[0], '127.0.0.1', {ctx['imap_port']}, '{u}');
      fill(rows[1], '127.0.0.1', {ctx['smtp_port']}, '{u}');
      T.set(T.all('.wizard-manual input[type=password]')[0], 'secret');
      T.click('.dialog-footer button', 'Done');
      await T.wait('.wizard-done', 'Account successfully created', 30000);
      T.click('.dialog-footer button', 'Finish'); await T.gone('.dialog', 'Account Setup'); return true""", "the account is created with the entered servers", timeout=40)
    app.ok(f"await T.wait('.folder-row', 'Inbox', 20000); return T.text().includes('{me}')", "the new account shows in the folder pane")
    app.ok("await T.wait('.card-row', 'Hello from Fatima', 30000); return true", "the Inbox syncs from the server", timeout=40)
    app.ok("return ['Sent', 'Archive', 'Junk', 'Trash', 'Drafts', 'Projects'].every((f) => T.all('.folder-row', f).length)", "all server folders are listed")
    app.ok("for (let i = 0; i < 100; i++) { if (T.all('.card-row').length >= 10) return true; await T.sleep(300); } return false", "the message list fills")


# ---------------------------------------------------------------- 3. reading

def reading(app, ctx):
    app.ok(go_folder("Inbox") + "T.click(" + card("Hello from Fatima") + "); await T.sleep(1000); const f = document.querySelector('.msg-frame'); return !!f && f.contentDocument.body.innerText.includes('How is Bern')",
           "clicking an email shows it in the reading pane")
    app.ok("return T.text().includes('Fatima Zahra')", "the reading pane shows the sender")
    app.ok("T.dbl('.card-row', 'Hello from Fatima'); await T.wait('.tab', 'Hello from Fatima'); return true", "double-clicking opens the email in its own tab")
    app.ok("T.key('w', {ctrlKey: true}, document.body); await T.sleep(400); T.key('1', {ctrlKey: true}, document.body); await T.sleep(300); return !T.all('.tab', 'Hello from Fatima').length", "Ctrl+W closes that tab")
    app.ok("T.click('.cat-tab', 'Promotions'); await T.sleep(500); T.click(" + card("Big winter sale") + "); await T.wait('.remote-bar'); await T.sleep(800); const d = document.querySelector('.msg-frame').contentDocument; return d.querySelector('#logo').src.startsWith('blob:') && d.querySelector('#remote').src.startsWith('data:')",
           "an email's own pictures show; pictures from the internet are held back")
    app.ok("T.click('.remote-bar button', 'Show pictures'); await T.sleep(600); return document.querySelector('.msg-frame').contentDocument.querySelector('#remote').src.includes('cdn.shop.example')", "Show pictures loads them")
    app.ok("T.click('.cat-tab', 'Primary'); await T.sleep(500); T.click(" + card("Your rental contract") + "); await T.sleep(1000); return T.text().includes('contract.pdf')", "attachments are listed under the email")
    app.ok("T.click(" + card("Invitation: Group meeting") + "); await T.sleep(1000); return !!T.all('button', 'Add to Calendar').length", "an invitation offers Add to Calendar")
    app.ok("T.click('button', 'Add to Calendar'); await T.sleep(1500); const ev = await T.invoke('list_records', {kind: 'event'}); return ev.some((e) => (e.data.title || '').includes('Group meeting'))", "Add to Calendar creates the event")
    app.ok("T.rclick('.card-row', 'Hello from Fatima'); await T.menu('View Source'); await T.sleep(1000); const ok = /message-id/i.test(T.text()); T.key('w', {ctrlKey: true}, document.body); await T.sleep(300); T.key('1', {ctrlKey: true}, document.body); return ok", "View Source shows the raw email")


# ---------------------------------------------------------------- 4. conversations

def conversations(app, ctx):
    app.ok(go_folder("Inbox") + "await T.sleep(500); return !!T.all('.card-row', 'Studentlodge, me').length", "a conversation shows its people like Gmail (Studentlodge, me)")
    app.ok("const r = T.all('.card-row', 'Studentlodge, me')[0]; return (r.querySelector('.thread-count') || {}).innerText.trim()",
           "it has a count")
    app.ok("const r = T.all('.card-row', 'Studentlodge, me')[0]; return r.querySelector('.thread-count').innerText.trim() === '3'",
           "the count is 3: both of their emails (one without a reference, grouped by subject) and my reply from Sent")


# ---------------------------------------------------------------- 5. mail actions (checked on the server)

def mail_actions(app, ctx):
    check = ctx["check"]
    app.ok(go_folder("Inbox") + "T.click(" + card("Lab notes 1") + "); await T.sleep(400); T.click(T.all('.star-toggle[title=Star]')[0]); await T.sleep(600); return true", "Star")
    check(on_server(ctx, "INBOX", "Lab notes 1", "\\Flagged"), "the star reaches the server")
    app.ok("T.rclick('.card-row', 'Lab notes 1'); await T.menu('Mark'); await T.menu('As Unread'); await T.sleep(600); return true", "Mark As Unread")
    check(on_server(ctx, "INBOX", "Lab notes 1", "\\Seen", want=False), "unread reaches the server")
    app.ok("T.click(" + card("Lab notes 2") + "); await T.sleep(300); T.click('.act[data-act=archive]'); await T.sleep(1000); return !T.all('.card-row .subject-text').some((e) => e.innerText.trim() === 'Lab notes 2')", "Archive takes the email out of the Inbox")
    check(on_server(ctx, "Archive", "Lab notes 2"), "it is in Archive on the server")
    app.ok("T.click(" + card("Lab notes 3") + "); await T.sleep(300); T.click('.act[data-act=delete]'); await T.sleep(1000); return !T.all('.card-row', 'Lab notes 3').length", "Delete takes the email out of the Inbox")
    check(on_server(ctx, "Trash", "Lab notes 3"), "it is in Trash on the server")
    app.ok("T.key('z', {ctrlKey: true}, document.body); await T.sleep(1500); return !!T.all('.card-row', 'Lab notes 3').length", "Ctrl+Z brings it back")
    check(on_server(ctx, "INBOX", "Lab notes 3"), "and it is back in the Inbox on the server")
    app.ok("T.click(" + card("URGENT you won") + "); await T.sleep(300); T.click('.action-bar .act[title=More]'); await T.menu('Junk'); await T.sleep(1000); return !T.all('.card-row', 'URGENT you won').length", "Junk moves spam out of the Inbox")
    check(on_server(ctx, "Junk", "URGENT you won"), "it is in Junk on the server")
    app.ok(go_folder("Junk") + "await T.wait('.card-row', 'URGENT you won'); T.click(" + card("URGENT you won") + "); await T.sleep(500); T.click('.notice.junk button', 'Not Junk'); await T.sleep(1000); return true", "Not Junk")
    check(on_server(ctx, "INBOX", "URGENT you won"), "Not Junk puts it back in the Inbox on the server")
    app.ok(go_folder("Inbox") + "T.rclick('.card-row', 'Lab notes 4'); await T.menu('Move To'); await T.menu('@test.example'); await T.menu('Projects'); await T.sleep(1000); return !T.all('.card-row', 'Lab notes 4').length", "Move To another folder")
    check(on_server(ctx, "Projects", "Lab notes 4"), "it is in Projects on the server")
    app.ok("T.rclick('.card-row', 'Lab notes 5'); await T.menu('Copy To'); await T.menu('@test.example'); await T.menu('Projects'); await T.sleep(1000); return !!T.all('.card-row', 'Lab notes 5').length", "Copy To keeps the original")
    check(on_server(ctx, "Projects", "Lab notes 5"), "the copy is in Projects on the server")
    app.ok("T.click(" + card("Lab notes 6") + "); await T.sleep(300); T.click('.act[data-act=tag]'); await T.menu('Important'); await T.sleep(600); return !!" + card("Lab notes 6") + ".querySelector('.tag, .tag-dot, .msg-tag') || T.all('.card-row', 'Lab notes 6')[0].innerHTML.includes('Important')", "Tag an email")
    app.ok("T.click(" + card("Lab notes 7") + "); await T.sleep(200); T.key('a', {ctrlKey: true}, T.one('.msg-list')); await T.sleep(400); return T.all('.card-row.selected, .card-row.sel, .card-row[aria-selected=true]').length > 5", "Ctrl+A selects all")
    app.ok("T.click(" + card("Lab notes 7") + "); await T.sleep(200); return true", "click selects one again")


# ---------------------------------------------------------------- 6. folders

def server_folders(ctx):
    c = ctx["imap"]()
    names = " ".join(x.decode(errors="ignore") for x in c.list()[1])
    c.logout()
    return names


def folders(app, ctx):
    app.ok("""T.rclick('.folder-row', 'Inbox'); await T.menu('New Subfolder'); await T.wait('.dialog');
              T.set(T.all('.dialog input')[0], 'Bern Housing'); T.click('.dialog-footer .btn.primary'); await T.sleep(2000);
              return !!T.all('.folder-row', 'Bern Housing').length""", "New Subfolder")
    names = server_folders(ctx)
    ctx["check"]("Bern Housing" in names, "the folder exists on the server", names[:300])
    app.ok("""T.rclick('.folder-row', 'Bern Housing'); await T.menu('Rename'); await T.wait('.dialog');
              T.set(T.all('.dialog input')[0], 'Bern Flat'); T.click('.dialog-footer .btn.primary'); await T.sleep(2000);
              return !!T.all('.folder-row', 'Bern Flat').length""", "Rename a folder")
    app.ok("""T.rclick('.folder-row', 'Bern Flat'); await T.menu('Delete Folder'); await T.sleep(400);
              if (T.all('.dialog').length) T.click(T.all('.dialog-footer .btn.primary, .dialog-footer .btn.danger').pop()); await T.sleep(2000);
              return !T.all('.folder-row', 'Bern Flat').length""", "Delete a folder")
    names = server_folders(ctx)
    ctx["check"]("Bern Flat" not in names and "Bern Housing" not in names, "rename and delete reach the server", names[:300])
    app.ok("T.rclick('.folder-row', 'Projects'); await T.menu('Mark Folder Read'); await T.sleep(500); return true", "Mark Folder Read")
    app.ok("T.rclick('.folder-row', 'Projects'); await T.menu('Properties'); await T.wait('.dialog'); return true", "folder Properties open")


# ---------------------------------------------------------------- 7. finding mail

def finding(app, ctx):
    app.ok(go_folder("Inbox") + "T.key('K', {ctrlKey: true, shiftKey: true}, document.body); await T.sleep(300); const i = T.one('.quick-filter input'); T.set(i, 'Fatima'); await T.sleep(600); const rows = T.all('.card-row'); return rows.length >= 1 && rows.every((r) => r.innerText.includes('Fatima'))",
           "Quick Filter narrows the list")
    app.ok("T.set(T.one('.quick-filter input'), ''); T.key('Escape', {}, T.one('.quick-filter input')); await T.sleep(300); return T.all('.card-row').length > 3", "Quick Filter clears")
    app.ok("T.click('.unread-only'); await T.sleep(400); const n = T.all('.card-row').length; T.click('.unread-only'); await T.sleep(300); return n >= 1", "the Unread chip")
    app.ok("""const s = T.one('input[placeholder^="Search"]'); T.set(s, 'Lab notes 9'); T.key('Enter', {}, s); await T.wait('.tab', 'Lab notes 9');
              await T.sleep(1000); return T.text().includes('Lab notes 9')""", "searching from the search box opens results")
    app.ok("T.key('w', {ctrlKey: true}, document.body); await T.sleep(300); T.key('1', {ctrlKey: true}, document.body); return true", "close the results")
    app.ok("""T.key('F', {ctrlKey: true, shiftKey: true}, document.body); await T.wait('.dialog'); const ok = T.text().includes('Search'); T.key('Escape', {}, T.one('.dialog')); await T.sleep(200); return ok""", "Advanced Search opens (Ctrl+Shift+F)")
    app.ok("""T.key('k', {ctrlKey: true}, document.body); await T.wait('.command-palette'); T.set('.cp-input input', 'Fatima'); await T.wait('.cp-item', 'Hello from Fatima');
              T.key('Escape', {}, T.one('.cp-input input')); await T.sleep(200); return true""", "the Ctrl+K palette finds emails")


# ---------------------------------------------------------------- 8. writing and sending

def write_compose(to, subject, body):
    return f"""
      await T.wait('.compose-win');
      const a = T.one('.compose-win .addr-field input'); T.set(a, {to!r}); T.key('Enter', {{}}, a); await T.sleep(150);
      T.set('.compose-win .subject-input', {subject!r});
      T.set('.compose-win .compose-editor', {('<p>' + body + '</p>')!r}); await T.sleep(300);"""


def text_of(m):
    try:
        b = m.get_body(("plain", "html"))
        return b.get_content() if b else ""
    except Exception:  # noqa: BLE001
        return ""


def sending(app, ctx):
    me = ctx["me"]
    check = ctx["check"]
    app.ok("T.key('n', {ctrlKey: true}, document.body); " + write_compose(me, "E2E plain send", "Sent by the end-to-end test.") +
           "T.click('.compose-win .btn.primary', 'Send'); await T.wait('.toast', 'Sending'); return true", "Send shows the Undo toast")
    m = smtp_got(ctx, lambda m, to: m["Subject"] == "E2E plain send")
    check(m is not None, "after the undo wait, the SMTP server receives the email")
    check(m is not None and "Sent by the end-to-end test" in text_of(m), "with its text")
    app.ok(go_folder("Inbox") + "await T.wait('.card-row', 'E2E plain send', 60000); return true", "it arrives back in the Inbox", timeout=70)
    check(on_server(ctx, "Sent", "E2E plain send", wait=45), "a copy is kept in Sent on the server")

    app.ok("T.key('n', {ctrlKey: true}, document.body); " + write_compose(me, "E2E taken back", "This must never arrive.") +
           "T.click('.compose-win .btn.primary', 'Send'); await T.wait('.toast', 'Sending'); T.click(T.all('.toast .link-btn', 'Undo')[0]); await T.wait('.compose-win'); return true", "Undo brings the email back into the editor")
    app.ok(CLOSE_COMPOSE + "return !T.all('.compose-win').length", "the editor can be closed without saving")
    time.sleep(14)
    check(smtp_got(ctx, lambda m, to: m["Subject"] == "E2E taken back", wait=1) is None, "the email taken back never reached the server")

    app.ok(go_folder("Inbox") + "T.click(" + card("Hello from Fatima") + "); await T.sleep(600); T.click('.act[data-act=reply]'); await T.wait('.compose-win'); await T.sleep(400); return T.one('.compose-win .subject-input').value.startsWith('Re:')", "Reply fills in Re: and the sender")
    app.ok("const ed = T.one('.compose-win .compose-editor'); T.set(ed, '<p>Bern is cold but nice.</p>' + ed.innerHTML); T.click('.compose-win .btn.primary', 'Send'); await T.wait('.toast', 'Sending'); return true", "send the reply")
    m = smtp_got(ctx, lambda m, to: (m["Subject"] or "").startswith("Re: Hello from Fatima"))
    check(m is not None and "fatima@family.example" in str(m["To"]), "the reply goes to Fatima", str(m and m["To"]))
    check(m is not None and bool(m["In-Reply-To"]), "the reply is linked to her email (In-Reply-To)")

    app.ok("T.click(" + card("Your rental contract") + "); await T.sleep(600); T.click('.act[data-act=forward]'); await T.wait('.compose-win'); await T.sleep(600); return T.one('.compose-win .subject-input').value.toLowerCase().startsWith('fw') && T.text().includes('contract.pdf')", "Forward keeps the attachment")
    app.ok("const a = T.one('.compose-win .addr-field input'); T.set(a, 'ahmad@unibe.example'); T.key('Enter', {}, a); await T.sleep(150); T.click('.compose-win .btn.primary', 'Send'); await T.wait('.toast', 'Sending'); return true", "send the forward")
    m = smtp_got(ctx, lambda m, to: "rental contract" in (m["Subject"] or "").lower() and (m["Subject"] or "").lower().startswith("fw"))
    check(m is not None and any(p.get_filename() == "contract.pdf" for p in m.walk()), "the forward carries contract.pdf")

    app.ok("T.key('n', {ctrlKey: true}, document.body); " + write_compose("prof@unibe.example", "E2E draft to keep", "Unfinished.") +
           "T.click(T.all('.compose-win .tb-btn', 'Save')[0]); await T.sleep(2000); " + CLOSE_COMPOSE + "return !T.all('.compose-win').length", "Save keeps a draft")
    check(on_server(ctx, "Drafts", "E2E draft to keep"), "the draft is in Drafts on the server")
    app.ok(go_folder("Drafts") + "await T.wait('.card-row', 'E2E draft to keep'); T.dbl('.card-row', 'E2E draft to keep'); await T.wait('.compose-win'); await T.sleep(400); const ok = T.one('.compose-win .subject-input').value === 'E2E draft to keep'; " + CLOSE_COMPOSE + "return ok", "a draft opens again in the editor")

    app.ok("T.key('n', {ctrlKey: true}, document.body); " + write_compose(me, "E2E from the Outbox", "Queued first.") +
           "T.click(T.all('.compose-win .split-arrow')[0]); await T.menu('Send Later'); await T.sleep(1000); return !T.all('.compose-win').length", "Send Later puts the email in the Outbox")
    app.ok(go_folder("Outbox") + "await T.wait('.card-row', 'E2E from the Outbox'); T.click('button', 'Send now'); await T.sleep(2000); return true", "Send now in the Outbox")
    check(smtp_got(ctx, lambda m, to: m["Subject"] == "E2E from the Outbox") is not None, "the Outbox email is sent")

    app.ok("T.key('n', {ctrlKey: true}, document.body); " + write_compose(me, "E2E scheduled", "Sent at a set time.") + """
      T.click(T.all('.compose-win .tb-btn', 'Remind')[0]); await T.menu('In a week');
      T.click(T.all('.compose-win .split-arrow')[0]); await T.menu('pick a date and time'); await T.wait('.pick-time');
      const t = new Date(Date.now() + 75000); const p = (n) => String(n).padStart(2, '0');
      T.set('.pick-time input', `${t.getFullYear()}-${p(t.getMonth() + 1)}-${p(t.getDate())}T${p(t.getHours())}:${p(t.getMinutes())}`);
      await T.sleep(200); T.click('.pick-time .btn.primary'); await T.wait('.toast', 'Scheduled'); return true""", "Schedule an email for a minute from now, with a reminder")
    app.ok(go_folder("Outbox") + "await T.sleep(600); return T.all('.card-row', 'E2E scheduled').some((r) => /today at|Goes out/.test(r.innerText))", "the Outbox shows when it goes out")
    check(smtp_got(ctx, lambda m, to: m["Subject"] == "E2E scheduled", wait=160) is not None, "the scheduled email goes out at its time")
    app.ok("let r = []; for (let i = 0; i < 20 && !r.length; i++) { await T.sleep(300); r = await T.invoke('waiting_list', {}); } return r.some((x) => x.subject === 'E2E scheduled' && x.due > Date.now()) || JSON.stringify([r, await T.invoke('list_records', {kind: 'followup'})])", "its reminder waits for a reply, and my own copy of the email is no reply")
    app.ok("T.key('1', {ctrlKey: true}, document.body); await T.sleep(500); T.click('.view-row', 'Waiting for a reply'); await T.wait('.waiting-row', 'E2E scheduled'); return true", "Waiting for a reply lists it")
    sent = smtp_got(ctx, lambda m, to: m["Subject"] == "E2E scheduled", wait=5)
    for auto in (True, False):
        r = EmailMessage()
        r["From"], r["To"], r["Subject"] = "Nadia Benali <nadia@reply.example>", me, "Automatic reply: E2E scheduled" if auto else "Re: E2E scheduled"
        r["Date"], r["Message-ID"], r["In-Reply-To"] = formatdate(), make_msgid(domain="reply.example"), sent["Message-ID"]
        r.set_content("I am away." if auto else "Yes, fine.")
        c = ctx["imap"]()
        c.append("INBOX", "", None, r.as_bytes())
        c.logout()
        if auto:
            app.ok("await T.sleep(5000); return T.all('.waiting-row', 'E2E scheduled').length === 1", "an automatic reply doesn't end the wait")
        else:
            app.ok("for (let i = 0; i < 30 && T.all('.waiting-row', 'E2E scheduled').length; i++) await T.sleep(500); return !T.all('.waiting-row', 'E2E scheduled').length", "a real reply takes the email off the list")


# ---------------------------------------------------------------- 9. snooze, unsubscribe, files

def productivity(app, ctx):
    check = ctx["check"]
    app.ok(go_folder("Inbox") + "T.rclick('.card-row', 'Lab notes 8'); await T.menu('Snooze'); await T.menu('Tomorrow'); await T.sleep(1000); return !T.all('.card-row', 'Lab notes 8').length", "Snooze hides the email")
    app.ok("T.click('.view-row', 'Snoozed'); await T.wait('.tool-row', 'Lab notes 8'); return true", "Snoozed lists it")
    app.ok("T.click(T.all('.tool-row', 'Lab notes 8')[0].querySelector('button:last-child')); await T.sleep(1000); return !T.all('.tool-row', 'Lab notes 8').length", "Back now returns it")
    app.ok("T.key('1', {ctrlKey: true}, document.body); await T.sleep(400); " + go_folder("Inbox") + "return !!T.all('.card-row', 'Lab notes 8').length", "and it is in the Inbox again")

    app.ok(go_folder("Inbox") + "T.click('.inbox-tabs button, .cat-tabs button, .tab-chip', 'Promotions'); await T.sleep(500); T.click(" + card("Big winter sale") + "); await T.wait('.unsub-bar'); T.click('.unsub-bar button', 'Unsubscribe'); await T.wait('.dialog', 'Unsubscribe'); T.click('.dialog-footer .btn.primary'); await T.sleep(2000); return true", "Unsubscribe from a newsletter (by email)")
    check(smtp_got(ctx, lambda m, to: any("leave@shop.example" in t for t in to)) is not None, "the unsubscribe email went out")
    app.ok("T.key('1', {ctrlKey: true}, document.body); await T.sleep(400); T.click('.view-row', 'Subscriptions'); await T.wait('.tool-row', 'Shop News'); await T.sleep(600); return T.all('.tool-row', 'Shop News')[0].innerText.includes('unsubscribed')", "Subscriptions shows it as unsubscribed")
    app.ok("T.key('1', {ctrlKey: true}, document.body); await T.sleep(400); T.click('.view-row', 'Files'); await T.wait('.file-row', 'contract.pdf'); T.click('.seg button', 'Documents'); await T.sleep(400); return T.all('.file-row').length >= 1 && T.all('.file-row').every((r) => !r.innerText.includes('.png'))", "Files lists attachments and filters them")


# ---------------------------------------------------------------- 10. address book

FIELD = "const f = (label, v) => T.set(T.all('.dialog .field, .ab-detail .field, .event-panel .field').find((x) => x.innerText.trim().startsWith(label)).querySelector('input, textarea'), v);"


def address_book(app, ctx):
    app.ok("T.key('2', {ctrlKey: true}, document.body); await T.wait('.ab-list'); return true", "Ctrl+2 opens the Address Book")
    app.ok("T.click('.ab-books button', 'New contact'); await T.wait('.ab-detail .field'); " + FIELD + """
              f('First name', 'Matthias'); f('Last name', 'Arenz'); f('Primary email', 'arenz@unibe.example');
              T.click('.ab-detail button', 'Save'); await T.sleep(1000); return !!T.all('.ab-card', 'Arenz').length""", "New Contact")
    app.ok("T.set('.ab-search input', 'arenz'); await T.sleep(400); const n = T.all('.ab-card').length; T.set('.ab-search input', ''); await T.sleep(300); return n === 1", "searching contacts")
    app.ok("T.dbl('.ab-card', 'Arenz'); await T.wait('.ab-detail .field'); " + FIELD + """ f('Organization', 'University of Bern');
              T.click('.ab-detail button', 'Save'); await T.sleep(1000); T.click('.ab-card', 'Arenz'); await T.sleep(400); return T.text().includes('University of Bern')""", "editing a contact")
    app.ok("T.rclick('.ab-card', 'Arenz'); await T.menu('Add to Favorites'); await T.sleep(600); return !!T.all('.ab-card', 'Arenz')[0].querySelector('.fav-mark')", "Add to Favorites")
    app.ok("T.click('.ab-list .list-head .icon-btn'); await T.menu('New list'); await T.wait('.ab-detail .field'); " + FIELD + """ f('List name', 'PhD group');
              T.click('.ab-detail button', 'Save'); await T.sleep(1000); return T.text().includes('PhD group')""", "New List")
    app.ok("T.rclick('.ab-card', 'Arenz'); await T.menu('Add to List'); await T.menu('PhD group'); await T.sleep(600); return true", "Add to List")
    app.ok("""T.click('.ab-list .list-head .icon-btn'); await T.menu('New address book'); await T.wait('.dialog'); T.set(T.all('.dialog input')[0], 'Work');
              T.click('.dialog-footer .btn.primary'); await T.sleep(1000); return T.all('.ab-books', 'Work').length > 0""", "New Address Book")
    app.ok("T.click('.ab-card', 'Arenz'); await T.sleep(300); T.click('.ab-detail button', 'Write'); await T.wait('.compose-win'); await T.sleep(300); const ok = T.all('.compose-win', 'Arenz').length > 0; " + CLOSE_COMPOSE + "return ok", "Write from a contact")
    app.ok("T.click('.ab-books button', 'New contact'); await T.wait('.ab-detail .field'); " + FIELD + """
              f('First name', 'Temp'); f('Primary email', 'temp@example.org'); T.click('.ab-detail button', 'Save'); await T.sleep(800);
              T.rclick('.ab-card', 'Temp'); await T.menu('Delete'); await T.wait('.dialog'); T.click(T.all('.dialog-footer .btn', 'Delete')[0]); await T.sleep(800);
              return !T.all('.ab-card', 'Temp').length""", "Delete a contact")
    app.ok("const r = await T.invoke('list_records', {kind: 'contact'}); return r.some((c) => (c.data.email || '').includes('fatima@family.example'))", "people you wrote to are collected as contacts")


# ---------------------------------------------------------------- 11. calendar

def calendar(app, ctx):
    app.ok("T.key('3', {ctrlKey: true}, document.body); await T.wait('.cal-toolbar'); return true", "Ctrl+3 opens the Calendar")
    for v in ["Day", "Week", "Multiweek", "Month"]:
        app.ok(f"T.click('.cal-toolbar .seg button', '{v}'); await T.sleep(400); return T.all('.cal-toolbar .seg button.on', '{v}').length === 1", f"{v} view")
    app.ok("T.click('.cal-toolbar button', 'New Event'); await T.wait('.event-panel', 'New Event'); " + FIELD + """ f('Title', 'Visit StudentLodge office');
              T.click('.event-panel button', 'Save'); await T.sleep(1000); return !!T.all('.ev-chip', 'Visit StudentLodge').length""", "New Event")
    app.ok("T.click('.ev-chip', 'Visit StudentLodge'); await T.wait('.dialog.event-view', 'Visit StudentLodge'); T.click('.dialog-footer button', 'Edit'); await T.wait('.event-panel', 'Edit Event'); " + FIELD + """ f('Place or video link', 'Bolligen');
              T.click('.event-panel button', 'Save'); await T.sleep(800); return T.all('.ev-chip', 'Visit StudentLodge')[0].title.includes('Bolligen')""", "editing an event")
    app.ok("T.click('.cal-toolbar button[title=Next]'); await T.sleep(300); T.click('.cal-toolbar button[title=Previous]'); await T.sleep(300); T.click('.cal-toolbar button', 'Today'); return true", "Previous / Next / Today")
    app.ok("""for (let i = 0; i < 3 && !T.all('.ev-chip', 'Group meeting').length; i++) { T.click('.cal-toolbar button[title=Next]'); await T.sleep(400); }
              const ok = !!T.all('.ev-chip', 'Group meeting').length; T.click('.cal-toolbar button', 'Today'); return ok""", "the invitation added from the email is in the calendar (January 2027)")
    app.ok("T.set('.cal-toolbar input[placeholder=\"Search events\"]', 'StudentLodge'); await T.sleep(500); const ok = T.text().includes('Visit StudentLodge'); T.set('.cal-toolbar input[placeholder=\"Search events\"]', ''); return ok", "searching events")
    app.ok("""const n = Date.now(); await T.invoke('save_record', { rec: { id: 0, kind: 'event', parentId: 1, data: { title: 'Call Beatrice', start: n + 9 * 60000, end: n + 40 * 60000, allDay: false, repeat: 'none', reminder: 15, location: 'Zoom', description: 'https://uni.zoom.us/j/1' } } });
              for (let i = 0; i < 80; i++) { await T.sleep(1000); const due = (await T.invoke('reminders_due', {})).filter((x) => x.title === 'Call Beatrice'); if (due.length) { await T.sleep(3000); return due[0].join.includes('zoom.us') && !T.all('.dialog').length; } } return 'no reminder'""", "the engine finds a reminder with its meeting link, and nothing opens in the window")
    app.ok("""T.rclick('.ev-chip', 'Visit StudentLodge'); await T.menu('Delete'); await T.sleep(400); if (T.all('.dialog').length) T.click(T.all('.dialog-footer .btn', 'Delete')[0]); await T.sleep(800);
              return !T.all('.ev-chip', 'Visit StudentLodge').length""", "deleting an event")
    app.ok("""T.click('.cal-side button[title="New Calendar"]'); await T.menu('New calendar'); await T.wait('.dialog'); T.set(T.all('.dialog input')[0], 'PhD'); T.click('.dialog-footer .btn.primary'); await T.sleep(800); return T.all('.cal-side', 'PhD').length > 0""", "New Calendar")


# ---------------------------------------------------------------- 12. tasks

def tasks(app, ctx):
    q = "T.all('.quick-add.in-tasks input')[0]"
    app.ok("T.key('4', {ctrlKey: true}, document.body); await T.sleep(500); return !!" + q, "Ctrl+4 opens Tasks")
    app.ok(f"const i = {q}; T.set(i, 'Buy bed sheets for the room'); T.key('Enter', {{}}, i); await T.sleep(800); return T.text().includes('Buy bed sheets')", "adding a task")
    app.ok("""const row = T.all('.task-row', 'Buy bed sheets')[0]; T.click(row.querySelector('.tc-done')); await T.sleep(800);
              const r = await T.invoke('list_records', {kind: 'task'}); const t = r.find((t) => (t.data.title || '').includes('Buy bed sheets')); return t && (t.data.done || t.data.completed || t.data.percent === 100 || t.data.status === 'done') ? true : JSON.stringify(t && t.data)""", "completing a task")
    app.ok("T.click(T.all('.btn', 'New Task')[0]); await T.wait('.dialog', 'New Task'); " + FIELD + """ f('Title', 'Register at Bern residents office');
              T.click('.dialog-footer button', 'Save and Close'); await T.sleep(800); return T.text().includes('Register at Bern')""", "New Task with the dialog")
    app.ok("""T.rclick('.task-row', 'Register at Bern'); await T.menu('Delete'); await T.sleep(400); if (T.all('.dialog').length) T.click(T.all('.dialog-footer .btn', 'Delete')[0]); await T.sleep(800); return !T.text().includes('Register at Bern')""", "deleting a task")


# ---------------------------------------------------------------- 13. settings

def settings(app, ctx):
    app.ok("T.key('5', {ctrlKey: true}, document.body); await T.wait('.settings-nav'); return true", "Ctrl+5 opens Settings")
    for sec in ["Look and layout", "Accounts", "Notifications", "Reading", "Writing", "Calendar and tasks", "Tags, rules and quick steps", "Shortcuts", "Privacy and security", "Backup and storage", "About and updates"]:
        head = "Tamurt" if sec == "About and updates" else sec.split(" ")[0]
        app.ok(f"T.click({NAV(sec)}); await T.sleep(400); return T.all('h1, h2', {head!r}).length > 0", f"Settings: {sec}")
    app.ok("T.click(" + NAV('Look and layout') + "); await T.sleep(300); T.click('.density-card', 'Compact'); await T.sleep(400); return document.documentElement.outerHTML.includes('compact')", "density Compact applies")
    app.ok("T.click('.density-card', 'Normal'); return true", "density back to Normal")
    app.ok("T.click(" + NAV('About and updates') + "); await T.sleep(300); return /Version \\d+\\.\\d+\\.\\d+/.test(T.text())", "About shows the version")
    app.ok("T.click(" + NAV('Shortcuts') + "); await T.sleep(300); return T.text().includes('Command palette')", "the shortcuts list is up to date")
    app.ok("T.click(" + NAV('Tags, rules and quick steps') + "); await T.sleep(300); return T.text().includes('Important')", "Tags list")
    app.ok("T.click(" + NAV('Privacy and security') + "); await T.sleep(400);" + """
              const b = [...T.all('button', 'Make a key'), ...T.all('button', 'Generate')][0]; if (!b) return 'no key button'; T.click(b); await T.sleep(5000);
              const keys = await T.invoke('pgp_list'); return keys.some((k) => k.own)""", "OpenPGP: make my own key", timeout=60)
    app.ok("""const inputs = T.all('.settings-group input[type=password]'); T.set(inputs[0], '1234'); T.set(inputs[1], '1234'); await T.sleep(200);
              T.click('.settings-group button', 'Turn on app lock'); await T.sleep(3000); return T.text().includes('Lock now')""", "turning on the PIN lock", timeout=40)
    app.ok("T.click('.settings-group button', 'Lock now'); await T.wait('.app-lock'); return true", "Lock now shows the lock screen")
    app.ok("T.set('.app-lock input', '9999'); T.click('.app-lock button'); await T.wait('.app-lock .error-text', null, 20000); return true", "a wrong PIN is refused", timeout=40)
    app.ok("T.set('.app-lock input', '1234'); T.click('.app-lock button'); await T.gone('.app-lock', null, 20000); return true", "the right PIN unlocks", timeout=40)
    app.ok("""const cur = T.all('.settings-group input[type=password]')[0]; T.set(cur, '1234'); await T.sleep(200); T.click('.settings-group button', 'Turn off'); await T.sleep(3000); return T.text().includes('Turn on app lock')""", "turning the lock off", timeout=40)


# ---------------------------------------------------------------- 14. account tools

def account_tools(app, ctx):
    check = ctx["check"]
    app.ok("T.key('1', {ctrlKey: true}, document.body); await T.sleep(400); T.rclick('.folder-row.account-row', '@test.example'); await T.menu('Rules'); await T.wait('.dialog', 'Rules'); return true", "the rules open")
    app.ok("""T.click(T.all('.dialog button', 'New')[0]); await T.sleep(500); const dlg = T.all('.dialog').pop();
              const inputs = () => [...dlg.querySelectorAll('input')]; T.set(inputs()[0], 'Ahmad to Projects');
              const selects = () => [...dlg.querySelectorAll('select')];
              T.set(selects()[0], 'from'); await T.sleep(150);
              const texts = inputs().filter((i) => i.type === 'text'); T.set(texts[texts.length - 1], 'ahmad@unibe.example');
              const actSel = selects().find((s) => [...s.options].some((o) => o.value === 'moveTo')); T.set(actSel, 'moveTo'); await T.sleep(200);
              const folderSel = selects().find((s) => [...s.options].some((o) => o.text.includes('Projects')));
              T.set(folderSel, [...folderSel.options].find((o) => o.text.includes('Projects')).value); await T.sleep(150);
              T.click(dlg.querySelector('.dialog-footer .btn.primary')); await T.sleep(800); return T.text().includes('Ahmad to Projects')""", "creating a filter")
    app.ok("T.click(T.all('.dialog-footer button', 'Close')[0]); await T.sleep(400); T.rclick('.folder-row', 'Inbox'); await T.menu('Run rules on this folder'); await T.sleep(5000); return !T.all('.card-row', 'Lab notes 20').length", "Run rules on this folder moves Ahmad's emails")
    check(on_server(ctx, "Projects", "Lab notes 20"), "the filter's moves reach the server")
    app.ok("T.rclick('.folder-row.account-row', '@test.example'); await T.menu('Account Settings'); await T.sleep(800); T.click(" + "T.all('.account-tabs button', 'Server and sign-in')[0]" + "); await T.sleep(600); return T.all('input').some((i) => i.value === '127.0.0.1')", "Account Settings show the server")
    app.ok("T.key('1', {ctrlKey: true}, document.body); await T.sleep(300); T.key('k', {ctrlKey: true}, document.body); await T.wait('.command-palette'); T.set('.cp-input input', 'Thunderbird'); await T.wait('.cp-item', 'Import from Thunderbird'); T.key('Enter', {}, T.one('.cp-input input')); await T.wait('.dialog'); await T.sleep(1500); return /thunderbird/i.test(T.all('.dialog')[0].innerText)", "Import from Thunderbird opens")


# ---------------------------------------------------------------- 15. encryption end to end

def encryption(app, ctx):
    check = ctx["check"]
    app.ok("T.key('1', {ctrlKey: true}, document.body); await T.sleep(300); T.key('n', {ctrlKey: true}, document.body); " + write_compose(ctx["me"], "E2E secret", "Only for me.") +
           "await T.sleep(1000); const enc = T.all('.compose-win .tb-btn', 'Encrypt')[0]; if (!enc) return 'no Encrypt button'; T.click(enc); await T.sleep(400); T.click('.compose-win .btn.primary', 'Send'); await T.wait('.toast', 'Sending'); return true", "sending an encrypted email to myself")
    m = smtp_got(ctx, lambda m, to: m.get_content_type() == "multipart/encrypted", wait=40)
    check(m is not None and b"Only for me" not in m.as_bytes(), "it leaves encrypted (the text is not readable on the way)")
    app.ok(go_folder("Inbox") + "T.click('.cat-tab', 'Primary'); await T.wait('.card-row', 'E2E secret', 90000); T.click(" + card("E2E secret") + "); await T.wait('.sec-banner'); await T.sleep(600); return document.querySelector('.msg-frame').contentDocument.body.innerText.includes('Only for me')", "it arrives and opens decrypted with the security bar", timeout=110)


# ---------------------------------------------------------------- 16. keyboard, offline, menu

def keyboard_offline(app, ctx):
    app.ok("T.key('F1', {}, document.body); await T.wait('.key-row'); const ok = T.text().includes('Ctrl'); T.key('1', {ctrlKey: true}, document.body); await T.sleep(300); return ok", "F1 shows the keyboard shortcuts")
    app.ok("T.key('O', {ctrlKey: true, shiftKey: true}, document.body); await T.sleep(500); return !!T.all('.top-note', 'working offline').length", "working offline")
    app.ok("T.key('n', {ctrlKey: true}, document.body); " + write_compose(ctx["me"], "E2E written offline", "Queued while offline.") +
           "T.click('.compose-win .btn.primary', 'Send'); await T.sleep(2000); return !T.all('.compose-win').length", "sending while offline")
    app.ok("T.click('.top-note button', 'Go online'); await T.sleep(500); return !T.all('.top-note').length", "going online again")
    app.ok(go_folder("Outbox") + "await T.sleep(600); if (T.all('.card-row', 'E2E written offline').length) { T.click('button', 'Send now'); await T.sleep(2000); } return true", "the offline email can be sent now")
    ctx["check"](smtp_got(ctx, lambda m, to: m["Subject"] == "E2E written offline", wait=60) is not None, "the email written offline goes out once online")
    app.ok("T.click('button[title=\"Tamurt menu\"]'); await T.sleep(400); const ok = T.all('.menu-item').length > 5; document.body.dispatchEvent(new MouseEvent('mousedown', {bubbles: true})); await T.sleep(200); return ok", "the main menu opens")


# ---------------------------------------------------------------- 1.5: search, everyday tools, windows, backup

def everyday(app, ctx):
    sel = go_folder("Inbox") + "T.click('.cat-tab', 'Primary'); await T.wait('.card-row', 'Hello from Fatima'); T.click(" + card("Hello from Fatima") + "); await T.wait('.hdr-subject', 'Hello from Fatima'); await T.sleep(400); "
    app.ok("const r = await T.invoke('search_messages', {q: {text: 'from:fatima hello'}}); return r.length >= 1 && r[0].subject.includes('Fatima')", "search with from:")
    app.ok("const r = await T.invoke('search_messages', {q: {text: 'in:nowhere from:nobody'}}); return r.length === 0", "search finds nothing where nothing is")
    app.ok(sel + "T.key('i', {}, document.body); await T.wait('.ol-group', 'Pinned'); await T.sleep(800); if (T.all('.mark-chip').length !== 1) throw new Error(T.one('.hdr-subject').innerText + ' | ' + T.all('.mark-chip').map((x) => x.innerText).join() + ' | ' + T.all('.msg-pane').length); return true", "I pins an email")
    app.ok("T.key('M', {shiftKey: true}, document.body); await T.sleep(900); return T.all('.mark-chip').length === 2", "Shift+M mutes it")
    app.ok("T.key('e', {}, document.body); const t = await T.wait('.note-card textarea'); T.set(t, 'E2E bring umbrella'); T.key('Enter', {ctrlKey: true}, t); await T.wait('.note-text', 'umbrella'); const r = await T.invoke('search_messages', {q: {text: 'umbrella'}}); return r.length >= 1", "E writes a note, and search finds the email by it")
    app.ok("await T.invoke('save_record', {rec: {id: 0, kind: 'quickstep', parentId: 0, data: {name: 'E2E star', order: 0, steps: [{do: 'star'}, {do: 'unread'}]}}}); return true", "a quick step is saved")
    app.ok("const p = await T.invoke('person_card', {address: 'nobody@example.org'}); return p.received === 0", "a person's page for a stranger is empty")
    app.ok("const s = await T.invoke('space_report', {accountId: null}); return s.count > 3 && s.onDisk > 100000", "the space cleaner adds up the mail")
    app.ok("const m = await T.invoke('block_sender', {address: 'pest@spam.example'}); await T.invoke('unblock_sender', {address: 'pest@spam.example', back: m}); return true", "block and unblock a sender")
    # an email in a window of its own
    app.ok(sel + "T.key('Enter', {shiftKey: true}, document.body); await T.sleep(3500); return true", "Shift+Enter opens a window")
    app.ok("return !!document.querySelector('.own-window .hdr-subject') && document.querySelector('.hdr-subject').innerText.includes('Hello from Fatima')", "the window shows the email", window="own-1")
    app.ok("window.dispatchEvent(new KeyboardEvent('keydown', {key: 'r', ctrlKey: true})); await new Promise(r => setTimeout(r, 3500)); return true", "Ctrl+R there answers", window="own-1")
    app.ok("const e = document.querySelector('.compose-win.own .compose-editor'); return !!e && e.innerText.includes('Fatima')", "the answer opens in its own window", window="own-2")
    app.ok("return await T.invoke('drafts_open', {})", "Tamurt knows that a draft is open")
    app.ok("document.querySelector('.compose-win .tb-btn[title^=\"Save as draft\"]').click(); await new Promise(r => setTimeout(r, 2500)); window.dispatchEvent(new Event('x')); return true", "saving the draft there", window="own-2")
    app.ok("const f = await T.invoke('list_folders', {}); const d = f.filter((x) => x.role === 'drafts').map((x) => x.id); const m = await T.invoke('list_messages', {folderIds: d}); return m.some((x) => x.subject.includes('Hello from Fatima'))", "the main window has the draft")
    app.ok("setTimeout(() => window.__TAURI_INTERNALS__.invoke('close_own_window'), 300); return true", "closing the draft's window", window="own-2")
    app.ok("setTimeout(() => window.__TAURI_INTERNALS__.invoke('close_own_window'), 300); return true", "closing the email's window", window="own-1")
    app.ok("await T.sleep(1500); return !(await T.invoke('drafts_open', {}))", "both are closed")
    # accounts on their way to a phone: the code holds what is needed, and reading it here adds nothing twice
    app.ok("const a = (await T.invoke('list_accounts', {})).filter((x) => x.kind === 'imap'); const c = await T.invoke('move_code', {ids: a.map((x) => x.id)}); const r = await T.invoke('move_read', {pieces: c}); return c.length >= 1 && r[0].length === 0 && r[1].length === a.length", "the moving code is complete")
    app.ok("const v = await T.invoke('vault_state', {}); return v.encrypted === false && v.size > 0", "Backup & Safety knows the mail file")


# ---------------------------------------------------------------- 2.1: notes

def notes(app, ctx):
    app.ok("T.key('6', {ctrlKey: true}, document.body); await T.wait('.note-row', 'E2E bring umbrella'); return true", "Ctrl+6 opens Notes, and the note of the email is there")
    app.ok("""T.click('.note-new'); await T.sleep(400); const t = await T.wait('.note-title'); T.set(t, 'E2E packing'); const b = T.one('.note-body'); b.focus(); document.execCommand('insertHTML', false, '<div>For the train</div><ul class="pw-check"><li>Tickets</li><li class="pw-done">Water</li></ul>');
              await T.sleep(1500); const l = await T.invoke('notes_list', {}); const n = l.find((x) => x.title === 'E2E packing'); if (!n) throw new Error(JSON.stringify(l)); return n.text === 'For the train\\nTickets\\nWater' && n.rev > 0 && T.one('.note-state').innerText === 'Saved'""", "a note saves by itself")
    app.ok("""const c = document.createElement('canvas'); c.width = 2400; c.height = 1200; c.getContext('2d').fillRect(10, 10, 800, 800); const f = await new Promise((r) => c.toBlob(r, 'image/png')); const d = new DataTransfer(); d.items.add(new File([f], 'plan.png', { type: 'image/png' }));
              T.one('.note-body').focus(); T.one('.note-body').dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); await T.sleep(2500);
              const n = (await T.invoke('notes_list', {})).find((x) => x.title === 'E2E packing'); const h = (n.html.match(/data-pic="([0-9a-f]{32})"/) || [])[1]; if (!h || n.html.includes('base64')) throw new Error(n.html.slice(0, 300)); const s = await T.invoke('note_pic', { hash: h }); const i = new Image(); i.src = s; await i.decode(); return i.naturalWidth === 1600""", "a pasted picture is kept once, no larger than needed")
    app.ok("""const n = (await T.invoke('notes_list', {})).find((x) => x.title === 'E2E packing'); await T.invoke('note_save', { note: { ...n, remind: Date.now() - 1000 }, base: n.rev }); const d = await T.invoke('reminders_due', {}); const r = d.find((x) => x.kind === 'note'); return !!r && r.title === 'E2E packing' && r.note === n.sid""", "its reminder rings")
    app.ok("await T.invoke('open_own_window', { title: 'Quick note', what: { kind: 'note' } }); await T.sleep(3500); return true", "the quick note window opens")
    app.ok("const t = document.querySelector('.quick-note textarea'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, 'E2E quick one'); t.dispatchEvent(new Event('input', { bubbles: true })); await new Promise((r) => setTimeout(r, 300)); setTimeout(() => t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true })), 200); return true", "writing there", window="own-1")
    app.ok("await T.wait('.note-row', 'E2E quick one', 8000); return true", "the main window has it at once")
    app.ok("const f = await T.invoke('search_messages', {q: {text: 'has:note'}}); return f.length === 1", "has:note finds the emails with a note")


# ---------------------------------------------------------------- 3.0: Today, importing files

def today(app, ctx):
    app.ok("T.key('7', {ctrlKey: true}, document.body); await T.wait('.td-date h1'); return !!T.one('.td-grid')", "Ctrl+7 opens Today")
    app.ok("""const i = T.one('.td-lists .quick-add input'); T.set(i, 'E2E call the landlord today 23:30'); await T.sleep(200); T.key('Enter', {}, i); await T.wait('.td-task', 'E2E call the landlord');
              const t = (await T.invoke('list_records', {kind: 'task'})).find((x) => x.data.title === 'E2E call the landlord'); const d = new Date(t.data.due); return d.getHours() === 23 && d.getMinutes() === 30 && d.getDate() === new Date().getDate()""", "a task in plain words gets its day and time")
    app.ok("""const i = T.one('.td-lists .quick-add input'); T.set(i, 'E2E lab meeting today 6:00-7:00'); await T.sleep(200); T.key('Enter', {}, i); await T.wait('.td-ev', 'E2E lab meeting'); return true""", "a time from-to becomes an event on the hours")
    app.ok("""const g = T.one('.td-grid').getBoundingClientRect(), row = T.all('.td-task', 'E2E call the landlord')[0], grid = T.one('.td-grid'), dt = new DataTransfer(), ev = (t, el, o = {}) => el.dispatchEvent(new DragEvent(t, { bubbles: true, cancelable: true, dataTransfer: dt, ...o }));
              ev('dragstart', row); ev('dragover', grid, { clientX: g.x + 80, clientY: g.y + 4 }); ev('drop', grid, { clientX: g.x + 80, clientY: g.y + 4 }); ev('dragend', row); await T.wait('.td-ev.plan', 'E2E call the landlord');
              const t = (await T.invoke('list_records', {kind: 'task'})).find((x) => x.data.title === 'E2E call the landlord'), e = (await T.invoke('list_records', {kind: 'event'})).find((x) => x.data.title === 'E2E call the landlord'); return e.data.taskId === t.id""", "a task dropped on an hour has its place there")
    app.ok("""T.click(T.all('.td-task', 'E2E call the landlord')[0].querySelector('.tick')); await T.sleep(900); return (await T.invoke('list_records', {kind: 'task'})).find((x) => x.data.title === 'E2E call the landlord').data.completed === true && !!T.one('.td-ev.plan.done')""", "ticking it off")
    app.ok("""await T.invoke('set_setting', {key: 'today.brief', value: new Date(Date.now() - 60000).toTimeString().slice(0, 5)}); const d = await T.invoke('reminders_due', {}); const m = d.find((x) => x.kind === 'morning'); await T.invoke('set_setting', {key: 'today.brief', value: ''}); return m && /event/.test(m.location) ? true : JSON.stringify(d)""", "the overview of the day comes at its time")


def move_in(app, ctx):
    import json
    import tempfile
    from pathlib import Path
    d = Path(tempfile.mkdtemp())
    (d / "Old mail.mbox").write_text("From a@x Mon Jan  4 10:00:00 2027\nFrom: Ada <ada@x.example>\nTo: me@x.example\nSubject: E2E from an archive\nDate: Mon, 4 Jan 2027 10:00:00 +0000\nMessage-ID: <arch1@x>\n\nHello from long ago\n\nFrom b@x Mon Jan  4 11:00:00 2027\nFrom: Bo <bo@x.example>\nSubject: E2E second one\nDate: Mon, 4 Jan 2027 11:00:00 +0000\nMessage-ID: <arch2@x>\n\nAnd another\n")
    (d / "team.vcf").write_text("BEGIN:VCARD\nVERSION:3.0\nFN:E2E Moved Person\nEMAIL:moved@x.example\nEND:VCARD\n")
    (d / "trips.ics").write_text("BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:t1@x\nSUMMARY:E2E old trip\nDTSTART:20270201T100000Z\nDTEND:20270201T110000Z\nEND:VEVENT\nEND:VCALENDAR\n")
    paths = json.dumps([str(p) for p in sorted(d.iterdir())])
    app.ok(f"const f = await T.invoke('movein_look', {{paths: {paths}}}); window.__f = f; return f.length === 3 && f.reduce((s, x) => s + x.emails, 0) === 2 && f.some((x) => x.contacts === 1) && f.some((x) => x.events === 1) ? true : JSON.stringify(f)", "a look tells what is in the files")
    go = f"await T.invoke('movein_run', {{paths: {paths}, choice: {{mail: true, contacts: true, calendar: true, notes: true, without: []}}}})"
    app.ok(f"const r = {go}; return r.emails === 2 && r.contacts === 1 && r.events === 1 && !r.problems.length ? true : JSON.stringify(r)", "emails, a contact and an event come in")
    app.ok(f"const r = {go}; return r.emails === 0 && r.contacts === 0 && r.events === 0 ? true : JSON.stringify(r)", "importing the same files again adds nothing")
    app.ok("const f = await T.invoke('search_messages', {q: {text: 'from an archive'}}); return f.length === 1 && f[0].fromAddr === 'ada@x.example'", "search finds an imported email")
    app.ok("T.key('k', {ctrlKey: true}, document.body); await T.wait('.command-palette'); const i = T.one('.cp-input input'); T.set(i, 'Import files from Outlook'); await T.wait('.cp-item', 'Import files'); T.key('Enter', {}, i); await T.wait('.dialog', 'Outlook files (.pst, .ost)'); T.click('.dialog-footer button', 'Cancel'); return true", "the import page opens")


# ---------------------------------------------------------------- 17. restart

def new_mail(app, ctx):
    """How long an email needs from the server to the list, and that it is announced once."""
    app.ok(go_folder("Inbox") + "T.click('.cat-tab', 'Primary'); return true", "the Inbox is open")
    took = []
    for i in range(6):
        subject = f"Speed {i}"
        app.ok(f"""window.__at = 0; const look = () => {{ if (T.all('.card-row', '{subject}').length) window.__at = Date.now(); else setTimeout(look, 15); }}; look(); return true""", f"watching for email {i + 1}")
        # every other time the app is going through all its folders at the same moment
        if i % 2:
            app.ok("T.invoke('get_new_mail', { accountId: null }); return true", "with a round through all folders at the same time")
        m = EmailMessage()
        m["From"], m["To"], m["Subject"], m["Message-ID"] = "Speed <speed@seed.example>", ctx["me"], subject, make_msgid(domain="seed.example")
        m["Date"] = formatdate(time.time(), localtime=True)
        m.set_content("Is this one here yet?")
        c = ctx["imap"]()
        t = time.time() * 1000
        c.append("INBOX", None, None, m.as_bytes())
        at = app.js("for (let i = 0; i < 1500; i++) { if (window.__at) return window.__at; await T.sleep(20); } return 0", timeout=40)
        took.append((at - t) / 1000 if at else 99)
        time.sleep(1.2)
    ctx["check"](max(took) < 4, f"new mail is in the list after {', '.join(f'{x:.1f}' for x in took)} s")
    app.ok("await T.sleep(1500); const l = await T.invoke('list_messages', { folderIds: [(await T.invoke('list_folders')).find((f) => f.role === 'inbox').id] }); return [0,1,2,3,4,5].every((i) => l.filter((m) => m.subject === `Speed ${i}`).length === 1)", "each of them is there once")
    # read on another device
    c = ctx["imap"]()
    c.select("INBOX")
    _, ids = c.search(None, '(SUBJECT "Speed 0")')
    t = time.time()
    c.store(ids[0].split()[0], "+FLAGS", r"(\Deleted)")
    c.expunge()
    app.ok("await T.gone('.card-row', 'Speed 0', 90000); return true", "an email deleted on another device goes away here", timeout=100)
    ctx["check"](time.time() - t < 15, f"after {time.time() - t:.1f} s")


def restart(app, ctx):
    app.stop()
    app.start()
    app.ok("await T.sleep(2000); return !T.text().includes('Welcome to Tamurt')", "after a restart the welcome page does not come back")
    app.ok(f"await T.wait('.folder-row', 'Inbox', 20000); return T.text().includes({ctx['me']!r})", "the account is still there")
    app.ok("const c = await T.invoke('list_records', {kind: 'contact'}); return c.some((x) => x.data.email === 'arenz@unibe.example' && x.data.org === 'University of Bern')", "contacts are kept")
    app.ok("const e = await T.invoke('list_records', {kind: 'event'}); return e.some((x) => (x.data.title || '').includes('Group meeting'))", "events are kept")
    app.ok(go_folder("Inbox") + "await T.wait('.card-row', 'Hello from Fatima', 20000); return true", "the mail is there after the restart")
    app.ok("const n = await T.invoke('notes_list', {}); return n.some((x) => x.title === 'E2E packing') && n.some((x) => x.title === 'E2E quick one')", "notes are kept")


SECTIONS = [
    ("first run", first_run),
    ("account setup", account_setup),
    ("reading", reading),
    ("conversations", conversations),
    ("mail actions", mail_actions),
    ("folders", folders),
    ("finding mail", finding),
    ("sending", sending),
    ("snooze unsubscribe files", productivity),
    ("address book", address_book),
    ("calendar", calendar),
    ("tasks", tasks),
    ("settings", settings),
    ("account tools", account_tools),
    ("encryption", encryption),
    ("keyboard offline menu", keyboard_offline),
    ("everyday tools and windows", everyday),
    ("notes", notes),
    ("today", today),
    ("import files", move_in),
    ("new mail speed", new_mail),
    ("restart", restart),
]
