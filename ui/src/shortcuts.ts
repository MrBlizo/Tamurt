/** Every keyboard shortcut in one place, so each one can be changed in Settings > Shortcuts. */

export type KeyGroup = "General" | "Reading mail" | "Writing";
export interface KeyDef { id: string; group: KeyGroup; label: string; keys: string[] }

const d = (group: KeyGroup) => (id: string, label: string, ...keys: string[]): KeyDef => ({ id, group, label, keys });
const g = d("General"), r = d("Reading mail"), w = d("Writing");

export const KEYS: KeyDef[] = [
  g("new", "Write a new message", "Ctrl+N"), g("check", "Get new messages", "F5"), g("palette", "Command palette: actions, folders and emails", "Ctrl+K"),
  g("search", "Search everywhere", "/"), g("advanced", "Advanced search", "Ctrl+Shift+F"), g("quickFilter", "Quick filter", "Ctrl+Shift+K"),
  g("nextTab", "Next tab", "Ctrl+Tab"), g("prevTab", "Previous tab", "Ctrl+Shift+Tab"), g("closeTab", "Close tab", "Ctrl+W"), g("undo", "Undo move or delete", "Ctrl+Z"),
  g("mail", "Mail", "Ctrl+1"), g("day", "Today", "Ctrl+7"), g("contacts", "Address Book", "Ctrl+2", "Ctrl+Shift+B"), g("calendar", "Calendar", "Ctrl+3", "Ctrl+Shift+C"), g("tasks", "Tasks", "Ctrl+4", "Ctrl+Shift+D"), g("settings", "Settings", "Ctrl+5"), g("notes", "Notes", "Ctrl+6", "Ctrl+Shift+N"),
  g("event", "New event", "Ctrl+I"), g("task", "New task", "Ctrl+D"), g("newNote", "New note", "Ctrl+Alt+N"),
  g("zoomIn", "Larger email text", "Ctrl++", "Ctrl+="), g("zoomOut", "Smaller email text", "Ctrl+-"), g("zoomReset", "Normal email text", "Ctrl+0"),
  g("today", "Show / hide the side pane", "F9"), g("offline", "Work offline / online", "Ctrl+Shift+O"), g("help", "Keyboard shortcuts", "F1"),
  r("reply", "Reply", "Ctrl+R"), r("replyAll", "Reply to all", "Ctrl+Shift+R"), r("forward", "Forward", "Ctrl+L"),
  r("next", "Next message", "F"), r("prev", "Previous message", "B"), r("nextUnread", "Next unread message", "N"), r("prevUnread", "Previous unread message", "P"), r("nextThread", "Next unread conversation", "T"),
  r("open", "Open message in a new tab", "Enter"), r("openWindow", "Open message in a new window", "Shift+Enter"),
  r("archive", "Archive", "A"), r("delete", "Delete", "Delete"), r("deleteForever", "Delete permanently", "Shift+Delete"), r("junk", "Mark as junk", "J"), r("notJunk", "Mark as not junk", "Shift+J"),
  r("read", "Mark read / unread", "M"), r("readThread", "Mark conversation as read", "R"), r("readFolder", "Mark folder as read", "Shift+C"),
  r("star", "Star / unstar", "S"), r("snooze", "Snooze", "Z"), r("pin", "Pin / unpin", "I"), r("mute", "Mute / unmute the conversation", "Shift+M"), r("note", "Write a note", "E"), r("block", "Block the sender", "Shift+B"),
  r("untag", "Remove all tags", "0"), r("selectAll", "Select all", "Ctrl+A"), r("expand", "Open all conversations", "*"), r("collapse", "Close all conversations", "\\"),
  r("pane", "Show / hide the message pane", "F8"), r("find", "Find in this message", "Ctrl+F"), r("source", "View message source", "Ctrl+U"), r("save", "Save message as file", "Ctrl+S"),
  r("print", "Print", "Ctrl+P"), r("pdf", "Save as PDF", "Ctrl+Shift+P"), r("editAsNew", "Edit as new message", "Ctrl+E"),
  w("send", "Send now", "Ctrl+Enter"), w("sendLater", "Send later (Outbox)", "Ctrl+Shift+Enter"), w("saveDraft", "Save draft", "Ctrl+S"), w("attach", "Attach files", "Ctrl+Shift+A"),
  w("link", "Insert link", "Ctrl+K"), w("sidebar", "Contacts sidebar", "F9"), w("closeDraft", "Close the message", "Ctrl+W"),
];

/** Keys that stay as they are: they move around, or name a tag or a quick step by its number. */
export const FIXED: [string, string][] = [
  ["Up / Down", "Previous / next message"], ["Home / End", "First / last message"], ["Left / Right", "Close / open a conversation"],
  ["1 ... 9", "Tag with the tag in that place"], ["Ctrl+Shift+1 ... 9", "Run a quick step"], ["Alt", "Show the menu bar"], ["Ctrl+B / I / U", "Bold / italic / underline while writing"],
];

let own: Record<string, string[]> = {};
export const setKeys = (v: Record<string, string[]> | undefined) => { own = v || {}; };
export const keysOf = (id: string): string[] => own[id] ?? KEYS.find((k) => k.id === id)?.keys ?? [];
export const isChanged = (id: string) => id in own;
/** " (Ctrl+R)" for a button's hint, or nothing when the shortcut was taken away. */
export const hint = (id: string) => { const k = keysOf(id)[0]; return k ? ` (${k})` : ""; };

const NAMES: Record<string, string> = { " ": "Space", ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right", Escape: "Esc" };
const NOT_A_KEY = new Set(["Control", "Shift", "Alt", "Meta", "AltGraph", "CapsLock", "Dead", "Process", "Unidentified"]);

/** The name of what was pressed ("Ctrl+Shift+R"), the same on every keyboard layout as far as that is possible. */
export function comboOf(e: { key: string; code?: string; ctrlKey: boolean; metaKey?: boolean; shiftKey: boolean; altKey: boolean; getModifierState?: (k: string) => boolean }): string {
  if (!e.key || NOT_A_KEY.has(e.key)) return "";
  // AltGr is reported as Ctrl+Alt on Windows, but it only types a sign
  const altGr = !!e.getModifierState?.("AltGraph");
  const ctrl = !altGr && (e.ctrlKey || !!e.metaKey), alt = !altGr && e.altKey;
  const letter = /^Key([A-Z])$/.exec(e.code || ""), digit = /^Digit(\d)$/.exec(e.code || "");
  let key = NAMES[e.key] || (e.key.length === 1 ? e.key.toUpperCase() : e.key);
  // Arabic and other keyboards: the letter printed in Latin on the same key
  if (letter && e.key.length === 1 && !/[a-z]/i.test(e.key) && /\p{L}/u.test(e.key)) key = letter[1];
  // French keyboards need Shift for digits; with Ctrl the digit key itself counts
  else if (digit && ctrl && !["-", "=", "+"].includes(e.key)) key = digit[1];
  const sign = key.length === 1 && !/[\p{L}\d]/u.test(key), bareDigit = !ctrl && /^\d$/.test(key);
  return [ctrl && "Ctrl", alt && "Alt", e.shiftKey && !sign && !bareDigit && "Shift", key].filter(Boolean).join("+");
}

/** Which shortcut a key press is, in the given groups; "" when it is none. */
export function hit(e: Parameters<typeof comboOf>[0], ...groups: KeyGroup[]): string {
  const c = comboOf(e);
  return c ? KEYS.find((k) => groups.includes(k.group) && keysOf(k.id).includes(c))?.id ?? "" : "";
}

/** The other shortcut that already uses these keys. General and Reading share the keyboard; Writing has its own. */
export function usedBy(combo: string, id: string): KeyDef | undefined {
  const writing = KEYS.find((k) => k.id === id)?.group === "Writing";
  return KEYS.find((k) => k.id !== id && (k.group === "Writing") === writing && keysOf(k.id).includes(combo));
}
/** Keys with a fixed meaning (moving around, tags 1 to 9, copy and paste, bold). */
export const reserved = (combo: string) => /^(Up|Down|Left|Right|Home|End|Tab|Shift\+Tab|Esc|Space|[1-9]|Ctrl\+Shift\+\d|Ctrl\+[CVXB]|Alt\+F4)$/.test(combo);

/** Menus name the usual keys; this turns them into the ones in use now. */
export function shown(usual: string): string {
  if (!Object.keys(own).length) return usual;
  const has = (x: KeyDef) => x.id in own && x.keys.includes(usual === "Del" ? "Delete" : usual);
  const k = KEYS.find((x) => x.group !== "Writing" && has(x)) || (KEYS.some((x) => x.group !== "Writing" && x.keys.includes(usual)) ? undefined : KEYS.find(has));
  return k ? keysOf(k.id)[0] || "" : usual;
}

/** Menu items run a shortcut's action by its name. */
export const doKey = (id: string) => window.dispatchEvent(new CustomEvent("tamurt-do", { detail: id }));
