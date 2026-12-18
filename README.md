<p align="center"><img src="brand/postwell-logo.svg" width="96" alt="Postwell logo"></p>

<h1 align="center">Postwell</h1>

<p align="center">Mail, contacts, calendar and tasks in one Windows app.</p>

## Features

- Several IMAP and POP3 accounts, with server settings found automatically
- Sign-in with Google or Microsoft (needs your own app key, see below) or with a password / app password
- Three-pane mail view with folders, threads, tags, quick filter and search
- Writing mail with formatting, attachments, signatures and several identities
- Drafts, Outbox and working offline
- Junk filter that learns, plus message filters (rules)
- Address book, calendar and tasks
- Light and dark themes
- Updates itself from GitHub releases

Passwords and sign-in tokens are encrypted with Windows' per-user encryption (DPAPI) before they are saved. Remote images in mail are blocked until you allow them.

## Install

Download the latest `Postwell_x.y.z_x64-setup.exe` from [Releases](https://github.com/MrBlizo/postwell/releases/latest). No administrator rights are needed. Postwell checks for new versions on its own; you can also use **Settings > About Postwell > Check for updates**.

## Build from source

Requires Node.js 22 and Rust (stable), on Windows 10 or 11.

```powershell
npm ci
npx tauri build --config tauri.ci.conf.json   # installer in target/release/bundle/nsis
```

`--demo` starts Postwell with sample accounts and mail in a separate database, so your real mail is never touched.

## Google and Microsoft sign-in

Sign-in with Google or Microsoft needs an OAuth client ID. Add your own in **Settings > Privacy & Security > Sign-in app keys**. Password and app-password sign-in work without one.

## Credits

See [CREDITS.md](CREDITS.md). Made by MrBlizo. Licensed under the [MIT License](LICENSE).
