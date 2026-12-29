<p align="center"><img src="brand/tamurt-logo.svg" width="96" alt="Tamurt logo"></p>

<h1 align="center">Tamurt</h1>

<p align="center"><b>Your digital home.</b> Mail, contacts, calendar, tasks and notes in one app for Windows and Android.</p>

<p align="center">
  <a href="https://github.com/MrBlizo/tamurt/releases/latest"><b>Download for Windows and Android</b></a> &nbsp;|&nbsp;
  <a href="https://apps.microsoft.com/detail/9PMQDTLJNLTZ">Microsoft Store</a> &nbsp;|&nbsp;
  <a href="https://tamurt.app/">tamurt.app</a> &nbsp;|&nbsp;
  <a href="https://tamurt.app/whats-new.html">What's new</a> &nbsp;|&nbsp;
  <a href="https://tamurt.app/help.html">Help</a>
</p>

<p align="center"><a href="https://tamurt.app/"><img src="docs/og.png" alt="A home for all your mail: Tamurt on Windows in front of the mountains of its logo" width="900"></a></p>

Tamurt keeps every account in one place and your mail on your own device. There is no Tamurt server, no account to make, and nothing that tracks you. [Privacy policy](https://tamurt.app/privacy.html)

<p align="center"><img src="docs/shots/desktop-mail-light.png" alt="Tamurt on Windows: two accounts, the Inbox with Gmail-style tabs and an email open" width="900"></p>

<p align="center"><img src="docs/shots/desktop-today.png" alt="The Today page: meetings and planned tasks on the hours, beside tasks, waiting emails and notes" width="900"></p>

<p align="center">
  <img src="docs/shots/desktop-meeting.png" alt="Inviting three people to an event beside the week" width="445">
  <img src="docs/shots/desktop-answers.png" alt="An event with its guests and their answers" width="445">
</p>

<p align="center">
  <img src="docs/shots/phone-inbox-light.png" alt="Android: Inbox" width="175">
  <img src="docs/shots/phone-today.png" alt="Android: the Today page" width="175">
  <img src="docs/shots/phone-widgets.png" alt="Android: Tamurt's widgets on the home screen" width="175">
  <img src="docs/shots/phone-tasks-widget.png" alt="Android: the Tasks widget, to tick off on the home screen" width="175">
  <img src="docs/shots/phone-inbox-dark.png" alt="Android: dark theme" width="175">
</p>

<p align="center">
  <img src="docs/shots/tablet-mail.png" alt="On a tablet, the list stays beside the open email" width="445">
  <img src="docs/shots/tablet-calendar.png" alt="A tablet in the dark theme: the week with the day's tasks" width="445">
</p>

<p align="center"><img src="docs/shots/desktop-mail-dark.png" alt="Dark theme on Windows" width="900"></p>

<sub>Screenshots use invented sample mail (`tools/screenshots`).</sub>

## Features

**Today**
- Meetings, tasks, emails that wait for a reply, snoozed emails and notes on one page
- Drag a task onto an hour, or type `Call Tom Friday 14:00`; an overview each morning if you want it

**Mail**
- Gmail, Outlook, Microsoft 365 (also without IMAP, with shared mailboxes) and any IMAP or POP3 account, with server settings found automatically; sign in with Google or Microsoft in your browser
- New messages within seconds, with a notification you can answer from
- Conversations, folders, tags, Gmail's tabs, Outlook's Focused and Other, pin, mute, snooze, private notes, quick steps and rules
- A junk filter that learns, one-click unsubscribe, blocked senders and a space cleaner

**Writing**
- Undo send, scheduled send and "remind me if nobody replies" by the day you choose, with a list of what is still unanswered
- Snippets with fields to fill in, one personal email to each of many people, automatic replies
- Signatures with pictures, several identities, right-to-left text, drafts and an outbox that work offline

**Calendar, contacts and tasks**
- Kept in sync with Google, Outlook, iCloud, Nextcloud and other CalDAV and CardDAV servers, plus web calendars
- Meetings: invite people beside the week, see their answers on the event, change or cancel it and tell them
- Event reminders as notifications of Windows and Android, with a sound, Snooze and a Join button for online meetings
- Agenda, sub-tasks, repeating events, and a page for each person with every email and file

**Notes**
- Headings, checklists, links and pictures, saved as you write, with tags, pins and reminders
- Linked to an email, event, task or person, and shown there too
- A quick note from the Windows tray or Android's Share list

**Search and files**
- Search in every email and inside attached files, with words like `from:` and `has:attachment`, saved searches, and older mail from the server
- PDF, Word, Excel and PowerPoint files open inside Tamurt, each in a sealed frame
- `Ctrl+K` command palette and your own keyboard shortcuts

**Safety**
- Lock with a PIN, Windows Hello or your fingerprint; optional encrypted mail storage; encrypted backups
- OpenPGP and S/MIME, a check whether the sender is real, trackers removed, remote pictures blocked

**On all your devices**
- The same tags, rules, signatures and settings on PC and phone, kept encrypted in your own mailbox
- Accounts moved to a phone with a code, import from Thunderbird, Outlook files (.pst), mail archives, calendars and contacts, updates by itself
- Light and dark themes with six accent colours; Material design on Android with swipes and Share to Tamurt
- Android: home screen widgets (next up, unread, newest email, note, tasks), icon shortcuts, and two panes on tablets

Passwords and sign-in tokens are encrypted before they are saved: with Windows' per-user encryption (DPAPI), or with a key in the Android Keystore. Remote images in mail are blocked until you allow them.

## Install

**Microsoft Store:** [Tamurt in the Store](https://apps.microsoft.com/detail/9PMQDTLJNLTZ), checked by Microsoft and updated by the Store.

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
