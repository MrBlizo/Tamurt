# Tamurt — credits

Tamurt is made by MrBlizo. The name, icon, artwork, sample mail, contacts and
calendar data are original to Tamurt.

## Open-source parts

These parts keep their own licences, whatever the licence of Tamurt itself. The ones under MPL-2.0
(cssparser, selectors, dtoa-short, option-ext, mtx-decompressor) are used unchanged; their source is
on crates.io and npmjs.com under those names.

| Part | Used for | Licence |
|---|---|---|
| Tauri 2 (tauri, wry, tao) | Desktop window and bridge between Rust and the UI | MIT / Apache-2.0 |
| webview2-com, windows-rs | Window screenshots on Windows | MIT / Apache-2.0 |
| chrono-tz, Unicode CLDR windowsZones | Time zones in invitations and Outlook events | MIT / Apache-2.0, Unicode-3.0 |
| React, React DOM | User interface | MIT |
| Vite, TypeScript | Building the user interface | MIT / Apache-2.0 |
| Lucide icons (lucide-react) | Toolbar and menu icons | ISC |
| rusqlite + SQLite | Local mail store and search index | MIT / public domain |
| SQLCipher Community Edition | Encrypting the mail store and backups | BSD-3-Clause, © Zetetic LLC |
| OpenSSL | Cryptography for SQLCipher | Apache-2.0 |
| pdf-extract | Finding words inside PDF files | MIT |
| DOMPurify | Making quoted emails safe | MPL-2.0 / Apache-2.0 |
| qrcode-generator, jsQR | The code that moves accounts to a phone | MIT, Apache-2.0 |
| flate2, zip, fs2 | Reading Office files, backups | MIT / Apache-2.0 |
| imap | IMAP mail retrieval | MIT / Apache-2.0 |
| lettre | Sending mail over SMTP | MIT |
| mail-parser | Reading messages | Apache-2.0 / MIT |
| native-tls | Secure connections | MIT / Apache-2.0 |
| ureq | Server settings lookup and sign-in | MIT / Apache-2.0 |
| PDF.js (pdfjs-dist) | Showing PDF files | Apache-2.0 |
| docx-preview, JSZip | Showing Word files | Apache-2.0 / MIT |
| @aiden0z/pptx-renderer, Apache ECharts | Showing PowerPoint files and their charts | Apache-2.0 |
| fflate, numfmt | Reading Excel files and number formats | MIT |
| calamine | Reading .xls, .xlsb and .ods spreadsheets | MIT |
| Motion (motion/react) | Movement in the interface | MIT |
| serde, serde_json, chrono, base64, png, rand, sha2 | Data handling | MIT / Apache-2.0 |

No fonts, sounds or pictures were taken from other products. The interface uses
the system font (Segoe UI on Windows). The website tamurt.app uses Anybody and Atkinson
Hyperlegible Next, both under the SIL Open Font License 1.1 (`docs/fonts`).
