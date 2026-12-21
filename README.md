<p align="center"><img src="brand/tamurt-logo.svg" width="96" alt="Tamurt logo"></p>

<h1 align="center">Tamurt</h1>

<p align="center"><b>Your digital home.</b> Mail, contacts, calendar and tasks in one app for Windows and Android.</p>

Website: [mrblizo.github.io/tamurt](https://mrblizo.github.io/Tamurt/) · [Privacy policy](https://mrblizo.github.io/Tamurt/privacy.html)

## Features

- Gmail, Outlook and any IMAP or POP3 account, with server settings found automatically
- Sign in with Google or Microsoft in your browser, or with a password / app password
- Push mail: new messages show up within seconds, with a notification
- Three-pane mail view with folders, threads, tags, quick filter and search; Focused and Other for Outlook, Gmail's tabs for Gmail
- Writing mail with formatting, attachments, signatures and several identities
- Drafts, Outbox and working offline
- Undo send, scheduled send and "remind me if nobody replies"
- Snooze, one-click unsubscribe with a Subscriptions page, and a Files view of every attachment
- Address book, calendar and tasks, kept in sync with Google Calendar, Contacts and Tasks or with Outlook
- Ctrl+K command palette, and a lock with a PIN, Windows Hello or your fingerprint
- OpenPGP encryption and signatures, and import from Thunderbird
- Junk filter that learns, plus message filters (rules)
- Light and dark themes, and a Material design Android app with "Share to Tamurt"
- Updates itself from GitHub releases

Passwords and sign-in tokens are encrypted before they are saved: with Windows' per-user encryption (DPAPI), or with a key in the Android Keystore. Remote images in mail are blocked until you allow them.

## Install

**Windows:** download the latest `Tamurt_x.y.z_x64-setup.exe` from [Releases](https://github.com/MrBlizo/tamurt/releases/latest). No administrator rights are needed. Tamurt checks for new versions on its own; you can also use **Settings > About Tamurt > Check for updates**.

**Android:** download `Tamurt-x.y.z-android.apk` from the same page on your phone and open it. Android asks once to allow installs from your browser. Tamurt tells you when a new version is out.

## Build from source

Requires Node.js 22 and Rust (stable), on Windows 10 or 11. The Android app is built by `.github/workflows/android.yml` (Android SDK and NDK, `npx tauri android build`).

```powershell
npm ci
npx tauri build --config tauri.ci.conf.json   # installer in target/release/bundle/nsis
```

## Google and Microsoft sign-in

Official builds include Tamurt's own Google sign-in key, so Gmail users click **Sign in with Google** and approve Tamurt in their browser. The key is added at build time from the repository secrets `TAMURT_GOOGLE_CLIENT_ID` and `TAMURT_GOOGLE_CLIENT_SECRET` (and `TAMURT_MS_CLIENT_ID` for Microsoft). If you build Tamurt yourself without them, add your own key in **Settings > Privacy & Security > Sign-in app keys**, or use an app password.

## Support

Email [welcome.tamurt@proton.me](mailto:welcome.tamurt@proton.me), or report a bug in [Issues](https://github.com/MrBlizo/tamurt/issues).

## Credits

See [CREDITS.md](CREDITS.md). Made by MrBlizo. Licensed under the [MIT License](LICENSE).
