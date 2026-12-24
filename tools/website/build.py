"""Writes the pages of tamurt.app to docs/ from tools/website/pages/, with one shared top bar and foot.

Run:  python3 tools/website/build.py
"""
import hashlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PAGES = Path(__file__).parent / "pages"
OUT = ROOT / "docs"
SITE = "https://tamurt.app/"
ABOUT = "Tamurt is a free email, calendar, contacts and tasks app for Windows and Android. Your mail stays on your own device."
# file: (title, description)
META = {
    "index": ("Tamurt: a home for all your mail, on Windows and Android", ABOUT),
    "whats-new": ("What's new in Tamurt", "Every version of Tamurt, and what it brought."),
    "help": ("Help with Tamurt", "Add Gmail, Outlook and other accounts, move them to your phone, and fix common problems."),
    "privacy": ("Privacy policy - Tamurt", "What Tamurt keeps on your device, who it connects to, and how it uses Google data."),
    "terms": ("Terms of use - Tamurt", "Tamurt is free for personal and other noncommercial use."),
    "404": ("Page not found - Tamurt", ABOUT),
}


def stamped(name):
    """The file with a stamp of its content, so a browser never mixes a new page with an old style or script."""
    return f"{name}?v={hashlib.sha256((OUT / name).read_bytes()).hexdigest()[:8]}"


def page(name):
    title, about = META[name]
    home, base = name == "index", "/" if name == "404" else ""
    link = SITE + ("" if home else f"{name}.html")
    nav = [("index.html#rooms", "Features", ""), ("index.html#privacy", "Privacy", ""), ("whats-new.html", "What's new", "whats-new"), ("help.html", "Help", "help")]
    items = "".join(f'<a href="{(h.removeprefix("index.html") if home else h)}"{" aria-current=page" if k == name else ""}>{t}</a>' for h, t, k in nav)
    robots = '<meta name="robots" content="noindex">\n' if name == "404" else f'<link rel="canonical" href="{link}">\n'
    return f"""<!DOCTYPE html>
<html lang="en" data-sky="day">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
{f'<base href="{base}">' if base else ''}<title>{title}</title>
<meta name="description" content="{about}">
{robots}<meta name="theme-color" content="#0f3d38">
<meta property="og:title" content="{title}">
<meta property="og:description" content="{about}">
<meta property="og:type" content="website">
<meta property="og:url" content="{link}">
<meta property="og:image" content="{SITE}og.png">
<meta name="twitter:card" content="summary_large_image">
<link rel="icon" href="favicon.png">
<link rel="preload" href="fonts/anybody.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="{stamped('style.css')}">
<script>document.documentElement.classList.add("js")</script>
</head>
<body{'' if home else ' class="page"'}>
<a class="skip" href="#main">Skip to the content</a>
<header class="bar"><div class="wrap">
<a class="brand" href="{'#top' if home else 'index.html'}"><img src="logo.svg" alt="" width="36" height="27">Tamurt</a>
<nav aria-label="Main">{items}</nav>
<a class="btn small" href="{'' if home else 'index.html'}#get">Get Tamurt</a>
</div></header>
<main id="main">
{(PAGES / f"{name}.html").read_text().strip()}
</main>
<footer class="foot">
<canvas aria-hidden="true"></canvas>
<div class="wrap">
<div><h3>Tamurt</h3><p>Your digital home. Made by MrBlizo.<br>Free for personal and other noncommercial use.</p></div>
<div><h3>The app</h3><a href="index.html#get">Get Tamurt</a><a href="whats-new.html">What's new</a><a href="https://apps.microsoft.com/detail/9PMQDTLJNLTZ">Microsoft Store</a><a href="https://github.com/MrBlizo/tamurt">Source on GitHub</a></div>
<div><h3>Help</h3><a href="help.html">Help pages</a><a href="mailto:welcome.tamurt@proton.me">Write to us</a><a href="https://github.com/MrBlizo/tamurt/issues">Report a bug</a></div>
<div><h3>Legal</h3><a href="privacy.html">Privacy policy</a><a href="terms.html">Terms of use</a></div>
</div>
</footer>
<script src="{stamped('scene.js')}"></script>
<script src="{stamped('site.js')}"></script>
</body>
</html>
"""


def main():
    for name in META:
        (OUT / f"{name}.html").write_text(page(name))
    (OUT / "sitemap.xml").write_text('<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n' + "".join(
        f"<url><loc>{SITE}{'' if n == 'index' else n + '.html'}</loc></url>\n" for n in META if n != "404") + "</urlset>\n")
    (OUT / "robots.txt").write_text(f"User-agent: *\nAllow: /\nSitemap: {SITE}sitemap.xml\n")
    print("wrote", len(META), "pages")


if __name__ == "__main__":
    main()
