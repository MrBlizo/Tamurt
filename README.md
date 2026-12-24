<p align="center"><img src="brand/tamurt-logo.svg" width="96" alt="Tamurt logo"></p>

<h1 align="center">Tamurt</h1>

<p align="center"><b>Your digital home.</b> Mail, contacts, calendar and tasks in one app for Windows and Android.</p>

Website: [tamurt.app](https://tamurt.app/) · [Privacy policy](https://tamurt.app/privacy.html)

<p align="center"><img src="docs/shots/desktop-mail-light.png" alt="Tamurt on Windows: two accounts, the Inbox with Gmail-style tabs and an email open" width="900"></p>

<p align="center">
  <img src="docs/shots/phone-inbox-light.png" alt="Android: Inbox" width="200">
  <img src="docs/shots/phone-email.png" alt="Android: reading an email" width="200">
  <img src="docs/shots/phone-calendar.png" alt="Android: calendar" width="200">
  <img src="docs/shots/phone-inbox-dark.png" alt="Android: dark theme" width="200">
</p>

<p align="center">
  <img src="docs/shots/desktop-calendar.png" alt="Week calendar synced with Google" width="445">
  <img src="docs/shots/desktop-mail-dark.png" alt="Dark theme on Windows" width="445">
</p>

<sub>Screenshots use invented sample mail (`tools/screenshots`).</sub>

## Features

- Gmail, Outlook and any IMAP or POP3 account, with server settings found automatically
- Sign in with Google or Microsoft in your browser, or with a password / app password
- Push mail: new messages show up within seconds, with a notification
- Three-pane mail view with folders, threads, tags, quick filter and search; Focused and Other for Outlook, Gmail's tabs for Gmail
- Writing mail with formatting, attachments, signatures with pictures, several identities, and right-to-left text
- Snippets with fields to fill in, one personal email to each of many people, and automatic replies
- Drafts, Outbox and working offline
- Undo send, scheduled send and "remind me if nobody replies"
- Search in every email and inside attached files, with words like `from:` and `has:attachment`, saved searches, and older mail from the server
- Pin, mute, private notes, blocked senders, and quick steps that do several things in one click
- Emails and drafts in windows of their own, and emails saved as PDF
- Encrypted backups, accounts moved to a phone with a code, and an optional encrypted mail store
- A page for each person with every email and file, and a space cleaner
- Snooze, one-click unsubscribe with a Subscriptions page, and a Files view of every attachment
- Address book, calendar and tasks, kept in sync with Google, Outlook, iCloud, Nextcloud and other CalDAV and CardDAV servers, plus web calendars, sub-tasks and an agenda
- The same tags, rules, signatures and settings on every device, kept encrypted in your own mailbox
- Event reminders as notifications with a sound and a Join button for online meetings
- Quiet hours, a sound for each account, and Reply, Archive and Mark read from the notification
- Ctrl+K command palette, and a lock with a PIN, Windows Hello or your fingerprint
- OpenPGP and S/MIME encryption and signatures, a check whether the sender is real, and trackers removed
- Junk filter that learns, plus rules with groups of AND and OR; import from Thunderbird, folders saved as files
- One action bar you can arrange, three list densities, your own keyboard shortcuts, and one Settings place with search
- Light and dark themes with six accent colours, and a Material design Android app with "Share to Tamurt"
- Updates itself from GitHub releases

Passwords and sign-in tokens are encrypted before they are saved: with Windows' per-user encryption (DPAPI), or with a key in the Android Keystore. Remote images in mail are blocked until you allow them.

## Install

**Windows:** download the latest `Tamurt_x.y.z_x64-setup.exe` from [Releases](https://github.com/MrBlizo/tamurt/releases/latest). No administrator rights are needed. Tamurt checks for new versions on its own; you can also use **Settings > About and updates**.

**Android:** download `Tamurt-x.y.z-android.apk` from the same page on your phone and open it. Android asks once to allow installs from your browser. Tamurt tells you when a new version is out.

## Build from source

Requires Node.js 22 and Rust (stable), on Windows 10 or 11. The Android app is built by `.github/workflows/android.yml` (Android SDK and NDK, `npx tauri android build`).

```powershell
npm ci
npx tauri build --config tauri.ci.conf.json   # installer in target/release/bundle/nsis
```

## Google and Microsoft sign-in

Official builds include Tamurt's own Google sign-in key, so Gmail users click **Sign in with Google** and approve Tamurt in their browser. The key is added at build time from the repository secrets `TAMURT_GOOGLE_CLIENT_ID` and `TAMURT_GOOGLE_CLIENT_SECRET` (and `TAMURT_MS_CLIENT_ID` for Microsoft). If you build Tamurt yourself without them, add your own key in **Settings > Privacy and security > Sign-in app keys**, or use an app password.

## Support

Email [welcome.tamurt@proton.me](mailto:welcome.tamurt@proton.me), or report a bug in [Issues](https://github.com/MrBlizo/tamurt/issues).

## Credits

Made by MrBlizo. Tamurt is built with open-source parts, listed in [CREDITS.md](CREDITS.md).

## License

Tamurt is free for personal and other noncommercial use, under the [PolyForm Strict License 1.0.0](LICENSE). You can read the source and use the app; you may not sell it, share changed versions or use it commercially. For anything else, write to [welcome.tamurt@proton.me](mailto:welcome.tamurt@proton.me). Versions up to 1.9.0 were published under the MIT License and keep it.
