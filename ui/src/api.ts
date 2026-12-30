import { invoke } from "@tauri-apps/api/core";

export interface Account {
  id: number; name: string; email: string; fullName: string; kind: "demo" | "local" | "imap" | "pop3" | "dav";
  inHost: string; inPort: number; inSecurity: string; outHost: string; outPort: number; outSecurity: string;
  username: string; outUsername: string; hasPassword: boolean; auth: string; oauthProvider: string; oauthSignedIn: boolean;
  checkOnStart: boolean; checkEvery: number; leaveOnServer: boolean; junkEnabled: boolean; junkMove: boolean; junkMarkRead: boolean; sortOrder: number; focused?: boolean; calendarSync?: boolean;
}
export interface Folder {
  id: number; accountId: number; parentId: number | null; name: string; role: string; remotePath: string;
  favorite: boolean; sortOrder: number; unread: number; total: number; size: number;
}
export interface MsgHeader {
  id: number; folderId: number; accountId: number; messageId: string; inReplyTo: string; threadId: number;
  fromName: string; fromAddr: string; to: string; cc: string; subject: string; date: number; received: number; snippet: string;
  read: boolean; starred: boolean; replied: boolean; forwarded: boolean; junk: boolean; junkScore: number;
  hasAttachments: boolean; size: number; priority: number; tags: string[]; category: string; downloaded: boolean; security: string;
  snoozeUntil: number; resurfaced: number; unsub: string; sendAt: number;
  pinned: boolean; muted: boolean;
}
/** foundIn: attached files that hold the words; onServer: only the mail server knew */
export interface SearchHit extends MsgHeader { foundIn?: string[]; onServer?: boolean }
export interface AttachmentInfo { id: number; filename: string; mime: string; size: number; contentId?: string }
export interface FullMessage extends MsgHeader {
  bcc: string; replyTo: string; refs: string; bodyHtml: string; bodyText: string; attachments: AttachmentInfo[]; composeMeta: string; sender?: SenderCheck;
}
export interface Rec<T = any> { id: number; kind: string; parentId: number; data: T }
export interface Tag { key: string; name: string; color: string; order?: number }
export interface Identity { name: string; email: string; replyTo: string; organization: string; signature: string; signatureHtml: boolean; isDefault: boolean; composeHtml: boolean }
/** Android: what keeps notifications from coming on time. */
export interface PhoneState { free: boolean; xiaomi: boolean }
export interface Boot {
  accounts: Account[]; folders: Folder[]; tags: Rec<Tag>[]; identities: Rec<Identity>[];
  settings: Record<string, any>; screenshot: boolean; version: string; dataDir: string; openOnStart?: string | null; oauthBuiltIn?: Record<string, boolean>; store?: boolean; clock24?: boolean | null; phone?: PhoneState | null;
}
export interface ComposeAttachment { existingId?: number | null; filename: string; mime: string; dataB64?: string | null; size?: number }
export interface Compose {
  draftId?: number | null; accountId: number; fromName: string; fromAddr: string; to: string[]; cc: string[]; bcc: string[];
  replyTo: string; subject: string; bodyHtml: string; bodyText: string; isHtml: boolean; attachments: ComposeAttachment[];
  inReplyTo: string; references: string; priority: number; receipt: boolean; replyOfId?: number | null; forwardOfId?: number | null;
  pgpSign?: boolean; pgpEncrypt?: boolean; sendAt?: number | null; followUpDays?: number; followUpAt?: number | null;
  /** an answer to an invitation (iCalendar) */
  calendar?: string;
}
export interface ServerCfg { protocol: string; host: string; port: number; security: string; username: string; auth: string }
export interface DetectResult { source: string; incoming: ServerCfg[]; outgoing: ServerCfg | null; oauthProvider: string; log: string[]; help?: SetupHelp | null }
/** what to do at the mail provider before signing in */
export interface SetupHelp { title: string; steps: string[]; link: string; linkLabel: string; passwordLabel: string }
export interface InvitePerson { name: string; email: string; status: string }
export interface Invite {
  method: string; uid: string; sequence: number; title: string; location: string; description: string; join: string;
  start: number; end: number; allDay: boolean; repeat: string; rrule?: string; zone?: string; repeatUntil: number | null; oneDay: boolean;
  organizer: InvitePerson | null; people: InvitePerson[]; me: string; myStatus: string;
}
export interface BackupInfo { made: number; version: string; whole: boolean; accounts: string[]; emails: number; contacts: number; events: number }
export interface VaultState { can: boolean; encrypted: boolean; size: number; kept: [string, number][] }
export interface PersonFile { id: number; filename: string; mime: string; size: number; messageId: number; subject: string; date: number; mine: boolean }
export interface Person { address: string; name: string; received: number; sent: number; first: number; last: number; size: number; blocked: boolean; months: number[]; mails: MsgHeader[]; files: PersonFile[] }
export interface SenderSpace { address: string; name: string; count: number; unread: number; size: number; last: number; list: boolean }
export interface Space { onDisk: number; mail: number; count: number; accounts: [number, number, number][]; large: MsgHeader[]; senders: SenderSpace[]; bins: { folderId: number; role: string; count: number; size: number }[]; copies: [number, number, number][] }
/** what a window of its own shows */
export type OwnWhat = { kind: "message"; id: number } | { kind: "compose"; init: Compose & { quoteHtml?: string; sigAdded?: boolean }; dirty?: boolean } | { kind: "note" };
export interface NewMailItem { muted?: boolean; silent?: boolean; sound?: string; id: number; accountId: number; folderId: number; from: string; subject: string; snippet: string; junk: boolean; category?: string }
export interface SendResult { sentId: number; queued: boolean; deliveredLocally: number; note: string; sendAt: number; undo: boolean }
export interface UnsubOutcome { kind: "done" | "open" | "mail"; url: string; to: string; subject: string; sender: string }
export interface Subscription { sender: string; name: string; count: number; unread: number; last: number; latestId: number; oneClick: boolean; unsubscribed: number }
export interface FileRow { id: number; filename: string; mime: string; size: number; messageId: number; subject: string; from: string; date: number; accountId: number }

export interface TbAccount { email: string; fullName: string; kind: string; inHost: string; auth: string; oauthProvider: string; exists: boolean }
export interface TbScan { profile: string; profiles: string[]; accounts: TbAccount[]; contacts: number; events: number; localFolders: [string, number][] }
export interface TbImported { accounts: number; contacts: number; events: number; messages: number; folders: number; notes: string[] }

export interface PgpKey { id: number; own: boolean; fingerprint: string; userIds: string[]; email: string; created: number; source: string }
export interface Snippet { name: string; short: string; html: string }
export interface AutoReply { on: boolean; from: number | null; to: number | null; subject: string; text: string; days: number; contactsOnly: boolean }
export interface Security { encrypted: boolean; signature: "" | "good" | "bad" | "unknown" | "untrusted" | "expired" | "other"; signer: string; error: string; kind?: "smime"; issuer?: string }
/** what the person's own mail provider found out about the sender */
export interface SenderCheck { verdict: "" | "good" | "bad" | "open"; domain: string; by: string; nameSays: string }
export interface Cert { id: number; own: boolean; email: string; name: string; issuer: string; until: number; fingerprint: string }
export interface Copies { keep: number; extra: number[]; folderId: number; from: string; subject: string; date: number; size: number }

/** A sent email that waits for an answer (src/waiting.rs). `mail` is 0 when it isn't here any more. */
export interface Waiting { key: string; mail: number; folderId: number; messageId: string; subject: string; to: string; sent: number; due: number; theirs?: boolean }

export interface MoveFound { path: string; name: string; kind: string; size: number; folders: [string, number][]; emails: number; contacts: number; events: number; tasks: number; notes: number; error: string }
export interface MoveChoice { mail: boolean; contacts: boolean; calendar: boolean; notes: boolean; without: string[] }
export interface MoveDone { emails: number; folders: number; contacts: number; events: number; tasks: number; notes: number; known: number; broken: number; stopped: boolean; problems: string[] }

/** Microsoft 365 through Microsoft's own way in, without IMAP (src/graphmail.rs); a shared mailbox is one, too */
export const isGraph = (a: Pick<Account, "inHost">) => a.inHost === "graph.microsoft.com";
export const isShared = (a: Pick<Account, "inHost" | "inSecurity">) => isGraph(a) && a.inSecurity === "shared";

export const api = {
  notesList: () => invoke<Record<string, unknown>[]>("notes_list"),
  noteSave: (note: object, base: number) => invoke<Record<string, unknown>>("note_save", { note, base }),
  notesErase: (sids: string[]) => invoke("notes_erase", { sids }),
  notePicAdd: (dataB64: string) => invoke<string>("note_pic_add", { dataB64 }),
  notePic: (hash: string) => invoke<string | null>("note_pic", { hash }),
  /** [folder, email]; 0 when the email isn't here */
  noteMail: (messageId: string) => invoke<[number, number]>("note_mail", { messageId }),
  rate: () => invoke("rate_tamurt"),
  smimeList: () => invoke<Cert[]>("smime_list"),
  smimeImport: (dataB64: string, password: string) => invoke<Cert>("smime_import", { dataB64, password }),
  smimeDelete: (id: number) => invoke("smime_delete", { id }),
  duplicates: () => invoke<Copies[]>("find_duplicates"),
  exportFolders: (ids: number[], single: boolean) => invoke<[string, number]>("export_folders", { ids, single }),
  exportStop: () => invoke("export_stop"),
  pgpList: () => invoke<PgpKey[]>("pgp_list"),
  pgpGenerate: (accountId: number) => invoke<PgpKey>("pgp_generate", { accountId }),
  pgpImport: (text: string) => invoke<number>("pgp_import", { text }),
  pgpExport: (id: number) => invoke<string>("pgp_export", { id }),
  pgpDelete: (id: number) => invoke("pgp_delete", { id }),
  pgpStatus: (from: string, recipients: string[]) => invoke<{ ownKey: boolean; haveKeys: boolean[]; smime?: boolean }>("pgp_status", { from, recipients }),
  thunderbirdScan: (profile?: string | null) => invoke<TbScan>("thunderbird_scan", { profile: profile ?? null }),
  thunderbirdImport: (profile: string, parts: { accounts: boolean; contacts: boolean; calendar: boolean; localFolders: boolean }) =>
    invoke<TbImported>("thunderbird_import", { profile, ...parts }),
  ready: () => invoke("frontend_ready"),
  bootstrap: () => invoke<Boot>("bootstrap"),
  folders: () => invoke<Folder[]>("list_folders"),
  accounts: () => invoke<Account[]>("list_accounts"),
  messages: (folderIds: number[]) => invoke<MsgHeader[]>("list_messages", { folderIds }),
  message: (id: number) => invoke<FullMessage>("get_message", { id }),
  /** what is here of an email already, while the rest is on its way */
  peek: (id: number) => invoke<FullMessage>("peek_message", { id }),
  filesNotHere: () => invoke<[id: number, accountId: number, size: number][]>("files_not_here"),
  downloadEmails: (ids: number[]) => invoke("download_emails", { ids }),
  attachment: (id: number) => invoke<{ filename: string; mime: string; dataB64: string }>("get_attachment", { id }),
  readInvite: (id: number, mine: string[]) => invoke<Invite | null>("read_invite", { id, mine }),
  inviteAnswer: (id: number, me: string, name: string, status: string) => invoke<{ to: string; subject: string; text: string; calendar: string }>("invite_answer", { id, me, name, status }),
  readSheet: (id: number) => invoke<{ name: string; rows: any[][] }[]>("read_sheet", { id }),
  readEmailFile: (id: number) => invoke<{ subject: string; from: string; to: string; date: number; html: string; text: string }>("read_email_file", { id }),
  saveAttachment: (id: number, open: boolean) => invoke<string>("save_attachment", { id, open }),
  raw: (id: number) => invoke<string>("get_raw", { id }),
  setFlag: (ids: number[], flag: "read" | "starred", value: boolean) => invoke("set_flag", { ids, flag, value }),
  openOwnWindow: (title: string, what: OwnWhat) => invoke("open_own_window", { title, what }),
  ownContent: () => invoke<OwnWhat>("own_window_content"),
  closeOwn: () => invoke("close_own_window"),
  titleOwn: (title: string) => invoke("title_own_window", { title }),
  showMain: () => invoke("show_main"),
  /** where the PDF is; empty on a phone, where Android's own print page opened */
  savePdf: (name: string, html: string) => invoke<string>("save_pdf", { name, html }),
  vaultState: () => invoke<VaultState>("vault_state"),
  vaultNews: () => invoke<{ ok: boolean; text: string } | null>("vault_news"),
  vaultSet: (on: boolean) => invoke("vault_set", { on }),
  vaultCancel: () => invoke("vault_cancel"),
  vaultForget: (name: string) => invoke("vault_forget", { name }),
  restartApp: () => invoke("restart_app"),
  draftsOpen: () => invoke<boolean>("drafts_open"),
  backupMake: (password: string, whole: boolean) => invoke<[string, BackupInfo, number] | null>("backup_make", { password, whole }),
  backupPick: () => invoke<string | null>("backup_pick"),
  backupRead: (path: string, password: string) => invoke<BackupInfo>("backup_read", { path, password }),
  backupRestore: (path: string, password: string) => invoke<BackupInfo>("backup_restore", { path, password }),
  moveCode: (ids: number[]) => invoke<string[]>("move_code", { ids }),
  moveRead: (pieces: string[]) => invoke<[string[], string[]]>("move_read", { pieces }),
  personCard: (address: string) => invoke<Person>("person_card", { address }),
  spaceReport: (accountId: number | null) => invoke<Space>("space_report", { accountId }),
  senderEmails: (address: string, keepNewest: number, olderThanDays: number) => invoke<[number, number][]>("sender_emails", { address, keepNewest, olderThanDays }),
  freeSpace: (days: number) => invoke<[number, number]>("free_space", { days }),
  setPinned: (ids: number[], on: boolean) => invoke("set_pinned", { ids, on }),
  setMuted: (ids: number[], on: boolean) => invoke("set_muted", { ids, on }),
  blockSender: (address: string) => invoke<[number, number][]>("block_sender", { address }),
  unblockSender: (address: string, back: [number, number][]) => invoke("unblock_sender", { address, back }),
  setPriority: (ids: number[], priority: number) => invoke("set_priority", { ids, priority }),
  markFolderRead: (folderIds: number[]) => invoke("mark_folder_read", { folderIds }),
  setTags: (ids: number[], tag: string | null, mode: "add" | "remove" | "toggle" | "clear") => invoke("set_tags", { ids, tag, mode }),
  move: (ids: number[], folderId: number, copy = false) => invoke<number[]>("move_messages", { ids, folderId, copy }),
  del: (ids: number[], permanent = false) => invoke("delete_messages", { ids, permanent }),
  archive: (ids: number[]) => invoke("archive_messages", { ids }),
  markJunk: (ids: number[], junk: boolean, moveIt = true) => invoke("mark_junk", { ids, junk, moveIt }),
  runJunk: (folderId: number) => invoke<number>("run_junk_controls", { folderId }),
  resetJunk: () => invoke("reset_junk_training"),
  emptyFolder: (folderId: number) => invoke("empty_folder", { folderId }),
  compact: () => invoke("compact_folders"),
  createFolder: (accountId: number, parentId: number | null, name: string) => invoke<number>("create_folder", { accountId, parentId, name }),
  renameFolder: (id: number, name: string) => invoke("rename_folder", { id, name }),
  moveFolder: (id: number, parentId: number | null) => invoke("move_folder", { id, parentId }),
  deleteFolder: (id: number) => invoke("delete_folder", { id }),
  favoriteFolder: (id: number, favorite: boolean) => invoke("set_folder_favorite", { id, favorite }),
  runFilters: (folderId: number, filterId: number | null) => invoke<number>("run_filters", { folderId, filterId }),
  search: (q: { text: string; fields?: string[]; folderIds?: number[]; limit?: number }) => invoke<SearchHit[]>("search_messages", { q }),
  searchServer: (q: { text: string; fields?: string[] }, accountId: number) => invoke<SearchHit[]>("search_server", { q, accountId }),
  searchWaiting: () => invoke<[number, number]>("search_waiting"),
  records: <T = any>(kind: string) => invoke<Rec<T>[]>("list_records", { kind }),
  saveRecord: (rec: Rec) => invoke<number>("save_record", { rec }),
  /** saves a meeting and tells its guests; `words` go with it. `waiting`: why they haven't been told yet */
  saveMeeting: (rec: Rec, words: string) => invoke<{ id: number; waiting: string }>("save_meeting", { rec, words }),
  /** changes days of a repeating meeting, or cancels (data null; scope "" for one that doesn't repeat) */
  changeMeeting: (id: number, day: number, scope: string, data: any | null, words: string) => invoke<{ id: number; waiting: string }>("change_meeting", { id, day, scope, data, words }),
  /** when people are busy; who isn't in the answer doesn't share it */
  guestTimes: (calendarId: number, emails: string[], from: number, to: number) => invoke<Record<string, [number, number][]>>("guest_times", { calendarId, emails, from, to }),
  deleteRecord: (id: number) => invoke("delete_record", { id }),
  setSetting: (key: string, value: any) => invoke("set_setting", { key, value }),
  importEml: (folderId: number, dataB64: string) => invoke<number>("import_eml", { folderId, dataB64 }),
  writeTextFile: (name: string, content: string) => invoke<string>("write_text_file", { name, content }),
  openExternal: (url: string) => invoke("open_external", { url }),
  helloAvailable: () => invoke<boolean>("hello_available"),
  helloVerify: () => invoke<boolean>("hello_verify"),
  defaultMailApp: () => invoke<string>("default_mail_app"),
  openDefaultApps: () => invoke("open_default_apps"),
  pauseAccount: (id: number, paused: boolean) => invoke<Record<string, any>>("pause_account", { id, paused }),
  waiting: () => invoke<Waiting[]>("waiting_list"),
  /** `due` 0 stops waiting */
  waitingSet: (ids: number[], due: number) => invoke("waiting_set", { ids, key: null, due }),
  waitingMove: (key: string, due: number) => invoke("waiting_set", { ids: [], key, due }),
  updateNotice: (version: string, url: string) => invoke("update_notice", { version, url }),
  notificationTest: () => invoke("notification_test"),
  openNotificationSettings: () => invoke("open_notification_settings"),
  /** until: when they come back; below 0 they are dismissed. */
  phoneState: () => invoke<PhoneState | null>("phone_state"),
  addWidget: (kind: string) => invoke<null>("add_widget", { kind }),
  takeShared: () => invoke<{ go?: string; openMessage?: number; reply?: boolean; openCalendar?: boolean; openNote?: string; note?: boolean; to: string[]; cc?: string[]; bcc?: string[]; subject: string; text: string; files: { filename: string; mime: string; dataB64: string; size: number }[]; skipped: string[] } | null>("take_shared"),
  focusedOn: (accountId: number) => invoke<string>("focused_on", { accountId }),
  focusedOff: (accountId: number) => invoke<void>("focused_off", { accountId }),
  calendarSyncOn: (accountId: number) => invoke<string>("calendar_sync_on", { accountId }),
  calendarSyncOff: (accountId: number) => invoke<void>("calendar_sync_off", { accountId }),
  davAdd: (a: { name: string; calendars: string; contacts: string; username: string; password: string }) => invoke<string>("dav_add", a),
  davChange: (id: number, name: string, password: string) => invoke("dav_change", { id, name, password }),
  webCalendarAdd: (url: string, name: string) => invoke<number>("web_calendar_add", { url, name }),
  changeSeries: (id: number, day: number, scope: string, data: any | null) => invoke("change_series", { id, day, scope, data }),
  seriesMaster: (id: number) => invoke<any>("series_master", { id }),
  importCalendar: (calendarId: number, text: string) => invoke<number>("import_calendar", { calendarId, text }),
  exportCalendar: (calendarId: number) => invoke<string>("export_calendar", { calendarId }),
  findMessage: (messageId: string) => invoke<[number, number] | null>("find_message", { messageId }),
  calendarSyncNow: () => invoke<string[]>("calendar_sync_now"),
  saveDraft: (m: Compose) => invoke<number>("save_draft", { m }),
  sendPersonal: (m: Compose, people: { to: string; subject: string; bodyHtml: string; bodyText: string }[], gap: number, start: number | null) => invoke<[string, number]>("send_personal", { m, people, gap, start }),
  cancelPersonal: (group: string) => invoke<number>("cancel_personal", { group }),
  tableFile: (dataB64: string) => invoke<{ name: string; rows: any[][] }[]>("table_file", { dataB64 }),
  syncState: () => invoke<{ on: boolean; joining: boolean; accountId: number; last: number }>("sync_state"),
  syncCode: () => invoke<string>("sync_code"),
  /** no code: this is the first device, and the answer is the code for the others */
  syncBegin: (accountId: number, code: string | null, fresh = false) => invoke<string>("sync_begin", { accountId, code, fresh }),
  syncEnd: (erase: boolean) => invoke("sync_end", { erase }),
  syncNow: () => invoke("sync_now"),
  allSettings: () => invoke<Record<string, any>>("all_settings"),
  autoreplyRead: (accountId: number) => invoke<{ way: "outlook" | "sieve" | "gmail" | ""; reply: AutoReply; error: string }>("autoreply_read", { accountId }),
  autoreplyWrite: (accountId: number, reply: AutoReply) => invoke("autoreply_write", { accountId, reply }),
  autoreplyRunning: () => invoke<number[]>("autoreply_running"),
  saveTemplate: (m: Compose) => invoke<number>("save_template", { m }),
  send: (m: Compose, later: boolean) => invoke<SendResult>("send_message", { m, later }),
  wakeMail: () => invoke("wake_mail"),
  setTrayUnread: (unread: number) => invoke("set_tray_unread", { unread }),
  conversations: (folderIds: number[]) => invoke<MsgHeader[]>("list_conversations", { folderIds }),
  cancelSend: (id: number) => invoke<Compose>("cancel_send", { id }),
  snooze: (ids: number[], until: number) => invoke("snooze", { ids, until }),
  snoozed: () => invoke<MsgHeader[]>("list_snoozed"),
  unsubscribe: (id: number) => invoke<UnsubOutcome>("unsubscribe", { id }),
  markUnsubscribed: (sender: string) => invoke("mark_unsubscribed", { sender }),
  subscriptions: (accountId?: number | null) => invoke<Subscription[]>("list_subscriptions", { accountId: accountId ?? null }),
  messagesFrom: (sender: string, accountId?: number | null) => invoke<MsgHeader[]>("messages_from", { sender, accountId: accountId ?? null }),
  attachmentsList: (text: string, limit: number) => invoke<FileRow[]>("list_attachments", { text, limit }),
  setAppPin: (pin: string, current: string) => invoke("set_app_pin", { pin, current }),
  checkAppPin: (pin: string) => invoke<boolean>("check_app_pin", { pin }),
  sendOutbox: () => invoke<{ sent: number; errors: string[] }>("send_outbox"),
  getNewMail: (accountId: number | null) => invoke<{ newMail: NewMailItem[]; errors: string[]; checked: number[] }>("get_new_mail", { accountId }),
  saveAccount: (a: any) => invoke<number>("save_account", { a }),
  deleteAccount: (id: number) => invoke("delete_account", { id }),
  /** a mailbox that others share with a Microsoft 365 account; its new account's id */
  addSharedMailbox: (accountId: number, email: string, name: string) => invoke<number>("add_shared_mailbox", { accountId, email, name }),
  /** people of the person's company or school, by a part of their name */
  companyPeople: (text: string) => invoke<{ name: string; email: string; what: string }[]>("company_people", { text }),
  /** Outlook files that stand where Outlook keeps them; choosing files or a folder; what is in them; bringing it in */
  moveinNearby: () => invoke<MoveFound[]>("movein_nearby"),
  moveinPick: (folder: boolean) => invoke<string[]>("movein_pick", { folder }),
  moveinLook: (paths: string[]) => invoke<MoveFound[]>("movein_look", { paths }),
  moveinRun: (paths: string[], choice: MoveChoice) => invoke<MoveDone>("movein_run", { paths, choice }),
  moveinStop: () => invoke<void>("movein_stop"),
  reorderAccounts: (ids: number[]) => invoke("reorder_accounts", { ids }),
  autodetect: (email: string) => invoke<DetectResult>("autodetect", { email }),
  testAccount: (a: any) => invoke<string[]>("test_account", { a }),
  oauthSignIn: (accountId: number, provider: string, email: string) => invoke<string>("oauth_sign_in", { accountId, provider, email }),
};

export function errText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object" && "message" in e) return String((e as any).message);
  return String(e);
}
