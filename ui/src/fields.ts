/**
 * Fields in a snippet, a template or a personal email: {{first name}}, {{order number}}, or
 * {{first name|there}} with a word to use when there is nothing to put in.
 */

/** "First_Name", "first-name" and "first name" are the same field. */
export const fieldKey = (s: string) => s.replace(/[\s_-]+/g, " ").trim().toLowerCase();

const TOKEN = /\{\{((?:<[^>]*>|[^{}<])*)\}\}/g;
const ENTITIES: Record<string, string> = { "&nbsp;": " ", "&amp;": "&", "&lt;": "<", "&gt;": ">", "&quot;": '"', "&#39;": "'" };
const plain = (s: string) => s.replace(/<[^>]*>/g, "").replace(/&(nbsp|amp|lt|gt|quot|#39);/g, (e) => ENTITIES[e]).replace(/\u00a0/g, " ");
const safe = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/\r?\n/g, "<br>");

function read(inner: string) {
  const [name, ...rest] = plain(inner).split("|");
  return { key: fieldKey(name), name: name.replace(/\s+/g, " ").trim(), or: rest.length ? rest.join("|").trim() : undefined };
}

/** The fields a text uses, each once, in the order they appear. */
export function fieldsIn(...texts: string[]): { key: string; name: string; or?: string }[] {
  const out = new Map<string, { key: string; name: string; or?: string }>();
  for (const t of texts) for (const m of t.matchAll(TOKEN)) {
    const f = read(m[1]);
    // the same field may have its fallback in one place only: then that place alone is safe
    if (f.key) { const had = out.get(f.key); if (!had) out.set(f.key, f); else if (f.or === undefined) had.or = undefined; }
  }
  return [...out.values()];
}

/**
 * Puts values in. A field without a value and without a fallback stays as it is, so it can be
 * filled later or found before sending. `html`: values are written as text, never as HTML, and
 * formatting that was put on part of a field's name is kept whole.
 */
export function fillFields(text: string, value: (key: string) => string | undefined, html = false): string {
  if (!text.includes("{{")) return text;
  return text.replace(TOKEN, (all, inner: string) => {
    const f = read(inner);
    if (!f.key) return all;
    const v = value(f.key);
    const say = v !== undefined && v.trim() ? v : f.or;
    if (say === undefined) return v === undefined ? all : "";
    return html ? safe(say) + (inner.match(/<[^>]*>/g) || []).join("") : say;
  });
}

// ---------------------------------------------------------------- tables

/** Reads a table from CSV text or from cells copied out of a spreadsheet. */
export function parseTable(text: string): string[][] {
  const t = text.replace(/^\ufeff/, "");
  // the separator is the sign that splits the first line the most
  const count = (sep: string) => { let n = 0, q = false; for (const c of t) { if (c === '"') q = !q; else if (c === sep && !q) n++; else if (c === "\n" && !q) break; } return n; };
  const sep = ["\t", ";", ",", "|"].reduce((a, b) => (count(b) > count(a) ? b : a), "\t");
  const rows: string[][] = [];
  let row: string[] = [], cell = "", q = false;
  for (let i = 0; i < t.length; i++) {
    const c = t[i];
    if (q) { if (c === '"') { if (t[i + 1] === '"') { cell += '"'; i++; } else q = false; } else cell += c; }
    else if (c === '"' && !cell.trim()) { q = true; cell = ""; }
    else if (c === sep) { row.push(cell); cell = ""; }
    else if (c === "\n" || c === "\r") { if (c === "\r" && t[i + 1] === "\n") i++; row.push(cell); rows.push(row); row = []; cell = ""; }
    else cell += c;
  }
  if (cell || row.length) { row.push(cell); rows.push(row); }
  return rows.map((r) => r.map((c) => c.trim())).filter((r) => r.some(Boolean));
}

export interface MergePerson { email: string; name: string; values: Record<string, string> }
const EMAIL = /^[^\s@<>,;"]+@[^\s@<>,;"]+\.[^\s@<>,;"]+$/;
export const isEmail = (s: string) => EMAIL.test(s.trim());

const FIRST = ["first name", "firstname", "given name", "vorname", "prénom", "prenom", "nombre", "الاسم الأول"];
const LAST = ["last name", "lastname", "surname", "family name", "nachname", "nom", "apellido", "اللقب"];
const NAME = ["name", "full name", "display name", "contact", "الاسم"];

/** The people in a table. Its first row names the columns; every column becomes a field. */
export function peopleOf(rows: string[][]): { people: MergePerson[]; columns: string[]; bad: number[]; twice: number; error?: string } {
  const none = { people: [], columns: [], bad: [], twice: 0 };
  if (!rows.length) return { ...none, error: "The table is empty." };
  // the column that holds the most addresses is the address column
  const width = Math.max(...rows.map((r) => r.length));
  let at = -1, most = 0;
  for (let c = 0; c < width; c++) { const n = rows.filter((r) => isEmail(r[c] || "")).length; if (n > most) { most = n; at = c; } }
  if (at < 0) return { ...none, error: "No column holds email addresses." };
  const headed = !rows[0].some((c) => isEmail(c));
  const head = Array.from({ length: width }, (_, i) => (headed && rows[0][i]) || (i === at ? "email" : `column ${i + 1}`));
  const keys = head.map(fieldKey);
  const seen = new Set<string>(), people: MergePerson[] = [], bad: number[] = [];
  let twice = 0;
  rows.slice(headed ? 1 : 0).forEach((r, i) => {
    const email = (r[at] || "").trim();
    if (!isEmail(email)) { bad.push(i + (headed ? 2 : 1)); return; }
    if (seen.has(email.toLowerCase())) { twice++; return; }
    seen.add(email.toLowerCase());
    const values: Record<string, string> = {};
    keys.forEach((k, j) => { values[k] = r[j] || ""; });
    const pick = (names: string[]) => names.map((n) => values[n]).find((v) => v?.trim())?.trim() || "";
    const first = pick(FIRST), last = pick(LAST), name = pick(NAME) || `${first} ${last}`.trim();
    people.push({ email, name, values: withNames({ ...values, email }, name, first, last) });
  });
  return { people, columns: head.filter((_, i) => i !== at), bad, twice };
}

/** The usual fields, worked out only where the table doesn't have them itself. */
export function withNames(values: Record<string, string>, name: string, first = "", last = ""): Record<string, string> {
  const words = name.trim().split(/\s+/).filter(Boolean);
  const out = { ...values };
  const put = (k: string, v: string) => { if (!(k in out)) out[k] = v; };
  put("name", name);
  // "Smith, Anna" and "Dr. Anna Smith" are not guessed at: a wrong first name is worse than none
  const clear = !name.includes(",") && words.length > 0 && !/\.$/.test(words[0]) && !/^(mr|mrs|ms|miss|dr|prof|professor|sir|madame|monsieur|herr|frau|m|mme)$/i.test(words[0]);
  put("first name", first || (clear ? words[0] : ""));
  put("last name", last || (clear && words.length === 2 ? words[1] : ""));
  return out;
}
