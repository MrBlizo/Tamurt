"""Draws the pictures of the widgets that launchers show when a person picks one
(android:previewImage), by day and by night: python3 tools/widgets/shots.py"""
from pathlib import Path
from playwright.sync_api import sync_playwright

RES = Path(__file__).resolve().parents[2] / "android/overlay/app/src/main/res"
DAY = dict(card="#ffffff", ink="#1d2330", soft="#3b4658", mute="#4c5668")
NIGHT = dict(card="#1c2224", ink="#e8edec", soft="#c2ccca", mute="#a3b0ad")
ENV = '<svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="#43210a" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5.5 5h13A2.5 2.5 0 0 1 21 7.500v9a2.500 2.500 0 0 1-2.500 2.500h-13A2.500 2.500 0 0 1 3 16.500v-9A2.500 2.500 0 0 1 5.500 5zM4 7l8 6 8-6"/></svg>'
LIST = '<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="#ffd9a3" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7l2 2 3-4M4 16l2 2 3-4M13 7h7M13 17h7"/></svg>'
PLUS = '<b class="plus"><svg width="22" height="22" viewBox="0 0 24 24" stroke="#fff" stroke-width="2" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg></b>'


def ring(c, done=False):
    if done:
        return '<svg width="22" height="22" viewBox="0 0 24 24" fill="none"><circle cx="12" cy="12" r="10" fill="#13695e"/><path d="M8 12.200l2.800 2.800 5.200-5.600" stroke="#fff" stroke-width="2.200" stroke-linecap="round" stroke-linejoin="round"/></svg>'
    return f'<svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="{c["mute"]}" stroke-width="2"><circle cx="12" cy="12" r="9"/></svg>'


def pages(c):
    ev = "".join(f'<div class="ev"><i>{t}</i><span><b>{n}</b><i>{p}</i></span></div>' for t, n, p in (("10:30", "Seminar", "Room 204"), ("14:00", "Roadmap review", "Video call")))
    todo = "".join(f'<div class="todo{" off" if d == "" else ""}">{ring(c, d == "")}<span>{n}</span><i>{d}</i></div>' for n, d in (("Send the draft", ""), ("Book the train", "Today"), ("Pay the rent", "Fri"), ("Call Lina", "Sat")))
    return {
        "next": (338, 164, f'<div class="w next"><div class="date"><b>7</b><i>Thu, January</i></div><div class="evs">{ev}<div class="t">{LIST}2 tasks today</div></div></div>'),
        "mail": (338, 72, '<div class="w mail"><em>TK</em><span><b>Tom Keller</b><i>Q1 roadmap: draft for Thursday</i></span><u>08:15</u></div>'),
        "unread": (164, 164, f'<div class="w unread"><div>{ENV}<b>Unread</b></div><strong>3</strong><p>Tom, Lina and one more</p></div>'),
        "note": (164, 164, f'<div class="w note"><b>Moving in</b><p>Bring the contract and one photo</p><div><u>Pinned</u>{PLUS}</div></div>'),
        "tasks": (338, 238, f'<div class="w tasks"><div class="top"><b>Tasks</b><u>2 today</u>{PLUS}</div>{todo}</div>'),
    }


def css(c):
    return f"""*{{box-sizing:border-box;margin:0;font-style:normal;text-decoration:none}}body{{background:transparent;font-family:Roboto,Inter,Arial,sans-serif;-webkit-font-smoothing:antialiased}}
.w{{border-radius:26px;overflow:hidden;width:100%;height:100vh;color:{c['ink']};background:{c['card']};display:flex}}i,u{{color:{c['mute']}}}b{{font-weight:500}}
.next{{background:#0f4743;color:#fff;align-items:center;padding:14px 18px 14px 20px}}.next i{{color:#bfe0d9;font-size:14px}}.date{{width:96px}}.date b{{font-size:64px;font-weight:700;line-height:.95;letter-spacing:-3px;display:block}}
.evs{{flex:1;margin-left:12px;display:grid;gap:9px}}.ev{{display:flex}}.ev>i{{width:56px;line-height:19px}}.ev b{{display:block;font-size:15px;line-height:19px}}.ev span i{{font-size:13px;display:block;line-height:16px}}.t{{display:flex;gap:8px;color:#ffd9a3;font-size:14px;align-items:center}}
.mail{{align-items:center;padding:8px 16px 8px 14px;gap:13px}}.mail em{{width:44px;height:44px;border-radius:50%;background:#b4237a;color:#fff;display:grid;place-items:center;font-size:16px;font-weight:500}}.mail span{{flex:1}}.mail b{{display:block;font-size:15px;line-height:20px}}.mail i{{font-size:14px;color:{c['soft']}}}.mail u{{font-size:13px}}
.unread{{background:#f7e2c4;color:#43210a;flex-direction:column;padding:16px}}.unread div{{display:flex;gap:8px;align-items:center;font-size:15px}}.unread strong{{font-size:54px;line-height:1;flex:1;display:flex;align-items:center}}.unread p{{font-size:14px;line-height:18px}}
.note{{flex-direction:column;padding:16px 12px 12px 17px}}.note>b{{font-size:15px}}.note p{{font-size:14px;line-height:19px;color:{c['soft']};margin-top:4px;flex:1}}.note div{{display:flex;align-items:center;justify-content:space-between}}.note u{{font-size:13px}}
.plus{{width:46px;height:46px;border-radius:17px;background:#13695e;display:grid;place-items:center}}
.tasks{{flex-direction:column;padding:10px 14px 8px 18px}}.top{{display:flex;align-items:center;height:44px;gap:10px}}.top b:first-child{{font-size:17px}}.top u{{font-size:14px;flex:1}}.top .plus{{width:42px;height:42px}}
.todo{{display:flex;align-items:center;height:42px;gap:13px;font-size:15px}}.todo span{{flex:1}}.todo i{{font-size:13px}}.off span{{text-decoration:line-through;color:{c['mute']}}}"""


with sync_playwright() as p:
    b = p.chromium.launch()
    for where, c in (("drawable-nodpi", DAY), ("drawable-night-nodpi", NIGHT)):
        (RES / where).mkdir(exist_ok=True)
        for name, (w, h, html) in pages(c).items():
            g = b.new_page(viewport={"width": w, "height": h}, device_scale_factor=2.5)
            g.set_content(f"<style>{css(c)}</style>{html}")
            g.wait_for_timeout(150)
            g.screenshot(path=str(RES / where / f"w_shot_{name}.png"), omit_background=True)
            g.close()
    b.close()
