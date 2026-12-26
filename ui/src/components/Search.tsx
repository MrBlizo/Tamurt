import { useEffect, useMemo, useRef, useState } from "react";
import { motion } from "motion/react";
import { ArrowLeft, BookmarkPlus, CalendarDays, FileSearch, Folder as FolderIcon, History, Loader2, Paperclip, Search, Server, Tag as TagIcon, Trash2, Users, X } from "lucide-react";
import { api, Rec, SearchHit } from "../api";
import { useApp } from "../store";
import { useMailActions } from "../mailActions";
import { DAY, EventData, fmtDate, usePhone } from "../util";
import { SOFT } from "../motion";
import { Dialog, Field } from "./Dialog";
import { MessageView } from "./mail/MessageView";
import { Chip } from "./Phone";

export interface SavedSearch { name: string; text: string }

/** What people can type besides words; each one is a tap away. */
export const SEARCH_WORDS: { word: string; what: string }[] = [
  { word: "from:me", what: "Emails you sent" },
  { word: "to:", what: "Who it was sent to" },
  { word: "subject:", what: "Words in the subject" },
  { word: "has:attachment", what: "With a file" },
  { word: "file:", what: "Name of an attached file" },
  { word: "is:unread", what: "Not read yet" },
  { word: "is:starred", what: "Starred" },
  { word: "newer_than:7d", what: "The last 7 days (also w, m, y)" },
  { word: "before:2026-06", what: "Before a day, month or year" },
  { word: "larger:5m", what: "Bigger than 5 MB" },
  { word: "in:trash", what: "In a folder, Junk and Trash too" },
  { word: "tag:", what: "With a tag" },
  { word: "\"two words\"", what: "Words that stand together" },
  { word: "-word", what: "Without a word" },
];
const CHIPS: [string, string][] = [["has:attachment", "Has a file"], ["is:unread", "Unread"], ["from:me", "Sent by me"], ["newer_than:7d", "Last 7 days"], ["is:starred", "Starred"], ["larger:5m", "Large"]];

export const hasWord = (text: string, w: string) => ` ${text.toLowerCase()} `.includes(` ${w} `);
export const toggleWord = (text: string, w: string) => (hasWord(text, w) ? ` ${text} `.replace(new RegExp(` ${w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")} `, "i"), " ") : `${text} ${w}`).replace(/\s+/g, " ").trim();
/** The plain words of a search: what to look for in names and what to mark in results. */
export function plainWords(text: string): string[] {
  return (text.match(/-?(?:[\w]+:)?"[^"]*"?|\S+/g) || []).map((p) => p.replace(/^(from|to|cc|subject|body|file|filename):/i, "")).filter((p) => !/^(-|OR$)|^\w+:\S/.test(p)).map((p) => p.replace(/"/g, "").trim()).filter(Boolean);
}

const CJK = /[\u3040-\u30ff\u3400-\u9fff]/;
/** The found words, marked. */
export function Marked({ text, words }: { text: string; words: string[] }) {
  const parts = useMemo(() => {
    const esc = (x: string) => x.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const w = [...new Set(words)].filter((x) => x.length > 1 || CJK.test(x)).sort((a, b) => b.length - a.length);
    // words are found by their beginning; Chinese and Japanese anywhere
    return w.length ? text.split(new RegExp(`(${w.map((x) => (CJK.test(x) ? esc(x) : `(?<![\\p{L}\\p{N}])${esc(x)}`)).join("|")})`, "giu")) : [text];
  }, [text, words.join("\n")]);
  return <>{parts.map((p, i) => (i % 2 ? <mark key={i}>{p}</mark> : p))}</>;
}

/** Gmail keeps one email in several folders (Inbox, Sent, All Mail): show it once. */
function once(list: SearchHit[], roleOf: (folderId: number) => string) {
  const rank: Record<string, number> = { inbox: 0, sent: 1, drafts: 2, templates: 3, "": 4, junk: 5, trash: 6, archive: 7 };
  const key = (m: SearchHit) => (m.messageId ? `${m.accountId} ${m.messageId}` : `id ${m.id}`);
  const best = new Map<string, SearchHit>();
  for (const m of list) {
    const have = best.get(key(m));
    if (!have || (rank[roleOf(m.folderId)] ?? 4) < (rank[roleOf(have.folderId)] ?? 4)) best.set(key(m), m);
  }
  return list.filter((m) => best.get(key(m)) === m);
}

/** Searches while typing; when typing stops, the mail servers look into older mail too. */
export function useMailSearch(text: string, fields?: string[]) {
  const app = useApp();
  const [found, setFound] = useState<SearchHit[]>([]);
  const [server, setServer] = useState<{ text: string; hits: SearchHit[]; busy: number; failed: string[] }>({ text: "", hits: [], busy: 0, failed: [] });
  const [busy, setBusy] = useState(false);
  const [waiting, setWaiting] = useState(0);
  const q = text.trim(), fkey = (fields || []).join();
  const roleOf = (id: number) => app.folders.find((f) => f.id === id)?.role || "";
  useEffect(() => {
    if (!q) { setFound([]); setBusy(false); return; }
    let alive = true;
    setBusy(true);
    const t = setTimeout(() => api.search({ text: q, fields }).then((r) => alive && setFound(r)).catch(() => alive && setFound([])).finally(() => alive && setBusy(false)), 90);
    return () => { alive = false; clearTimeout(t); };
  }, [q, fkey, app.dataVersion]);
  useEffect(() => {
    setServer({ text: q, hits: [], busy: 0, failed: [] });
    if (plainWords(q).join("").length < 3 || app.setting("app.offline")) return;
    let alive = true;
    const t = setTimeout(() => {
      const accs = app.accounts.filter((a) => a.kind === "imap");
      setServer({ text: q, hits: [], busy: accs.length, failed: [] });
      for (const a of accs) {
        api.searchServer({ text: q, fields }, a.id)
          .then((r) => alive && setServer((s) => ({ ...s, busy: s.busy - 1, hits: [...s.hits, ...r] })))
          .catch(() => alive && setServer((s) => ({ ...s, busy: s.busy - 1, failed: [...s.failed, a.name || a.email] })));
      }
    }, 1000);
    return () => { alive = false; clearTimeout(t); };
  }, [q, fkey]);
  // right after an update the index is still being made
  useEffect(() => {
    if (!q) return;
    let alive = true;
    const ask = () => api.searchWaiting().then(([mails, files]) => alive && setWaiting(mails + files)).catch(() => {});
    ask();
    const t = setInterval(ask, 3000);
    return () => { alive = false; clearInterval(t); };
  }, [!q]);
  const results = useMemo(() => {
    const have = new Set(found.map((m) => m.id));
    const older = server.text === q ? server.hits.filter((m) => !have.has(m.id)).map((m) => ({ ...m, onServer: true })) : [];
    return once([...found, ...older].sort((a, b) => b.date - a.date), roleOf);
  }, [found, server, q, app.folders]);
  return { results, busy, waiting, serverBusy: server.busy > 0, serverFailed: server.failed, words: useMemo(() => plainWords(text), [text]) };
}

export function useSavedSearches() {
  const app = useApp();
  const [saved, setSaved] = useState<Rec<SavedSearch>[]>([]);
  const load = () => api.records<SavedSearch>("search").then(setSaved).catch(() => {});
  useEffect(() => { load(); }, [app.dataVersion]);
  return {
    saved,
    recent: app.setting<string[]>("search.recent") || [],
    save: (text: string) => app.openDialog("prompt", {
      title: "Save this search", label: "Name", initial: text.length > 40 ? "" : text, okLabel: "Save",
      onOk: async (name: string) => { await api.saveRecord({ id: 0, kind: "search", parentId: 0, data: { name: name.trim() || text, text } }); load(); app.invalidate(); app.toast("Search saved", "ok"); },
    }),
    remove: async (r: Rec<SavedSearch>) => {
      await api.deleteRecord(r.id); load();
      app.toast(`Removed “${r.data.name}”`, "info", { label: "Undo", run: async () => { await api.saveRecord({ ...r, id: 0 }); load(); } });
    },
    remember: (text: string) => {
      const t = text.trim();
      if (t.length < 2) return;
      const old = app.setting<string[]>("search.recent") || [];
      if (old[0] !== t) app.setSetting("search.recent", [t, ...old.filter((x) => x !== t && !t.startsWith(x))].slice(0, 8));
    },
    forget: () => app.setSetting("search.recent", []),
  };
}

function HitRow({ m, words, selected, onClick, onDoubleClick }: { m: SearchHit; words: string[]; selected?: boolean; onClick: () => void; onDoubleClick?: () => void }) {
  const app = useApp();
  return (
    <div className={"result-row" + (selected ? " selected" : "") + (m.read ? "" : " unread")} onClick={onClick} onDoubleClick={onDoubleClick}>
      <div className="rr-line1"><b className="ellipsis"><Marked text={m.fromName || m.fromAddr} words={words} /></b><span className="muted small rr-folder ellipsis">{app.folderName(m.folderId)}</span><span className="rr-date">{fmtDate(m.date)}</span></div>
      <div className="rr-subject ellipsis">{m.hasAttachments && <Paperclip size={12} />} <Marked text={m.subject || "(no subject)"} words={words} /></div>
      {m.foundIn && m.foundIn.length > 0
        ? <div className="rr-snippet rr-file ellipsis"><FileSearch size={13} /> Found in {m.foundIn.join(", ")}</div>
        : m.onServer ? <div className="rr-snippet rr-file ellipsis"><Server size={13} /> Older email, found by the mail server</div>
          : <div className="rr-snippet ellipsis muted"><Marked text={m.snippet} words={words} /></div>}
    </div>
  );
}

/** Under the results: what is still going on. */
function SearchNotes({ s }: { s: ReturnType<typeof useMailSearch> }) {
  return (
    <>
      {s.serverBusy && <div className="search-note"><Loader2 size={14} className="spin" /> Looking for older mail on the server…</div>}
      {!s.serverBusy && s.serverFailed.length > 0 && <div className="search-note"><Server size={14} /> Older mail of {s.serverFailed.join(", ")} was not searched: the server did not answer.</div>}
      {s.waiting > 400 && <div className="search-note"><Loader2 size={14} className="spin" /> Tamurt is still reading {s.waiting.toLocaleString()} emails and files, so more may be found in a moment.</div>}
    </>
  );
}

const byFile = (q: string) => /(?:^|\s)-?file(?:name)?:\S/i.test(q);
const FILES_AWAY = "Some older emails aren't on this device in full. Tamurt learns the names of their files when they are opened, or at once with Download on the Files page.";

/** Whether some emails with files haven't been downloaded. */
function useFilesAway(on: boolean) {
  const [away, setAway] = useState(false);
  useEffect(() => { if (on) api.filesNotHere().then((r) => setAway((r || []).length > 0)).catch(() => {}); }, [on]);
  return away;
}

function WordHelp({ onPick }: { onPick: (w: string) => void }) {
  return (
    <div className="word-help">
      <div className="facet-title">Words that narrow a search</div>
      <div className="word-grid">
        {SEARCH_WORDS.map((w) => <button key={w.word} className="word-item" onClick={() => onPick(w.word)}><code>{w.word}</code><span>{w.what}</span></button>)}
      </div>
    </div>
  );
}

export function SearchTab({ params, tabId }: { params?: any; tabId: string }) {
  const app = useApp();
  const phone = usePhone();
  const actions = useMailActions();
  const saves = useSavedSearches();
  const [text, setText] = useState<string>(params?.text || "");
  const [people, setPeople] = useState<Rec[]>([]);
  const [events, setEvents] = useState<Rec<EventData>[]>([]);
  const [facet, setFacet] = useState<{ from?: string; folder?: number; tag?: string; range?: number }>({});
  const [sel, setSel] = useState<number | null>(null);
  const [fields, setFields] = useState<string[]>(["subject", "from", "to", "body"]);
  const input = useRef<HTMLInputElement>(null);
  const s = useMailSearch(text, fields);
  const away = useFilesAway(byFile(text));
  const { results } = s;

  useEffect(() => { setText(params?.text || ""); }, [params?.text]);
  useEffect(() => {
    let alive = true;
    const plain = s.words.join(" ").toLowerCase();
    if (!plain) { setPeople([]); setEvents([]); } else {
      api.records("contact").then((c) => alive && setPeople(c.filter((x) => `${x.data.displayName} ${x.data.email}`.toLowerCase().includes(plain)).slice(0, 6)));
      api.records<EventData>("event").then((e) => alive && setEvents(e.filter((x) => `${x.data.title} ${x.data.location}`.toLowerCase().includes(plain)).slice(0, 6)));
    }
    app.updateTab(tabId, { title: text.trim() ? `Search: ${text}` : "Search" });
    const t = setTimeout(() => saves.remember(text), 2500);
    return () => { alive = false; clearTimeout(t); };
  }, [text]);

  const filtered = useMemo(() => results.filter((m) =>
    (!facet.from || m.fromAddr === facet.from) && (!facet.folder || m.folderId === facet.folder) && (!facet.tag || m.tags.includes(facet.tag)) &&
    (!facet.range || m.date > Date.now() - facet.range * DAY)), [results, facet]);

  const top = <T,>(list: T[], key: (t: T) => string | number) => {
    const m = new Map<string | number, number>();
    list.forEach((x) => m.set(key(x), (m.get(key(x)) || 0) + 1));
    return [...m.entries()].sort((a, b) => b[1] - a[1]).slice(0, 8);
  };
  const senders = top(results, (m) => m.fromAddr);
  const folders = top(results, (m) => m.folderId);
  const tags = top(results.flatMap((m) => m.tags.map((t) => ({ t }))), (x) => x.t);
  const nameFor = (addr: string) => results.find((m) => m.fromAddr === addr)?.fromName || addr;

  // counts per month for the last 12 months
  const timeline = useMemo(() => {
    const now = new Date();
    return Array.from({ length: 12 }, (_, i) => {
      const d = new Date(now.getFullYear(), now.getMonth() - 11 + i, 1);
      const e = new Date(d.getFullYear(), d.getMonth() + 1, 1);
      return { label: d.toLocaleDateString(undefined, { month: "short" }), n: filtered.filter((m) => m.date >= d.getTime() && m.date < e.getTime()).length };
    });
  }, [filtered]);
  const maxN = Math.max(1, ...timeline.map((t) => t.n));
  const add = (w: string) => { setText((t) => (w.endsWith(":") ? `${t} ${w}`.trim() : toggleWord(t, w))); input.current?.focus(); };
  const isSaved = saves.saved.some((x) => x.data.text === text.trim());

  if (phone) {
    return (
      <div className="search-tab">
        <div className="m3-headwrap"><div className="m3-headrow"><div className="m3-pill-search typing">
          <button className="m3-icon" title="Back" onClick={() => app.closeTab(tabId)}><ArrowLeft size={22} /></button>
          <input ref={input} enterKeyHint="search" autoCapitalize="none" placeholder="Search mail, files and notes" value={text} onChange={(e) => setText(e.target.value)} />
          {text && <button className="m3-icon" title="Clear" onClick={() => setText("")}><X size={20} /></button>}
        </div></div></div>
        <div className="phone-body"><PhoneSearch text={text} setText={setText} onOpen={(m) => app.openTab({ kind: "message", title: m.subject, params: { id: m.id } })} /></div>
      </div>
    );
  }

  return (
    <div className="search-tab">
      <div className="search-head">
        <div className="big-search"><Search size={16} /><input ref={input} value={text} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") saves.remember(text); }} placeholder="Search emails, attached files, people and events" autoFocus />
          {text && <button className="icon-btn tiny" title="Clear" onClick={() => { setText(""); input.current?.focus(); }}><X size={13} /></button>}</div>
        <button className="btn small" disabled={!text.trim() || isSaved} onClick={() => saves.save(text.trim())} title="Keep this search in the list on the left"><BookmarkPlus size={14} /> {isSaved ? "Saved" : "Save"}</button>
        <div className="seg small">
          {[["subject", "Subject"], ["from", "From"], ["to", "To / Cc"], ["body", "Text and files"]].map(([k, l]) => (
            <button key={k} className={fields.includes(k) ? "on" : ""} onClick={() => setFields(fields.includes(k) ? (fields.length > 1 ? fields.filter((x) => x !== k) : fields) : [...fields, k])}>{l}</button>
          ))}
        </div>
        <span className="muted search-count">{text.trim() ? `${filtered.length.toLocaleString()}${results.length >= 500 ? "+" : ""} email${filtered.length === 1 ? "" : "s"}` : ""}</span>
      </div>
      <div className="search-chips">{CHIPS.map(([w, l]) => <button key={w} className={"word-chip" + (hasWord(text, w) ? " on" : "")} title={w} onClick={() => add(w)}>{l}</button>)}</div>
      <div className="search-body">
        <aside className="facets">
          {saves.saved.length > 0 && <div className="facet"><div className="facet-title"><BookmarkPlus size={13} /> Saved searches</div>
            {saves.saved.map((r) => <div key={r.id} className={"facet-item" + (r.data.text === text.trim() ? " on" : "")} title={r.data.text} onClick={() => setText(r.data.text)}><span className="ellipsis">{r.data.name}</span><button className="icon-btn tiny" title="Remove" onClick={(e) => { e.stopPropagation(); saves.remove(r); }}><X size={12} /></button></div>)}
          </div>}
          <div className="facet"><div className="facet-title"><CalendarDays size={13} /> Date</div>
            {[[0, "Any time"], [7, "Last week"], [31, "Last month"], [365, "Last year"]].map(([d, l]) => (
              <div key={d} className={"facet-item" + ((facet.range || 0) === d ? " on" : "")} onClick={() => setFacet({ ...facet, range: Number(d) || undefined })}>{l}</div>
            ))}
          </div>
          {senders.length > 0 && <div className="facet"><div className="facet-title"><Users size={13} /> People</div>
            {senders.map(([a, n]) => <div key={a} className={"facet-item" + (facet.from === a ? " on" : "")} onClick={() => setFacet({ ...facet, from: facet.from === a ? undefined : String(a) })}><span className="ellipsis">{nameFor(String(a))}</span><span className="count">{n}</span></div>)}
          </div>}
          {folders.length > 0 && <div className="facet"><div className="facet-title"><FolderIcon size={13} /> Folders</div>
            {folders.map(([f, n]) => <div key={f} className={"facet-item" + (facet.folder === f ? " on" : "")} onClick={() => setFacet({ ...facet, folder: facet.folder === f ? undefined : Number(f) })}><span className="ellipsis">{app.folderName(Number(f))} <span className="muted small">{app.accountOf(app.folders.find((x) => x.id === f)?.accountId || 0)?.name}</span></span><span className="count">{n}</span></div>)}
          </div>}
          {tags.length > 0 && <div className="facet"><div className="facet-title"><TagIcon size={13} /> Tags</div>
            {tags.map(([t, n]) => { const tg = app.tags.find((x) => x.key === t); return <div key={t} className={"facet-item" + (facet.tag === t ? " on" : "")} onClick={() => setFacet({ ...facet, tag: facet.tag === t ? undefined : String(t) })}><span className="tag-dot" style={{ background: tg?.color }} /><span className="ellipsis">{tg?.name || t}</span><span className="count">{n}</span></div>; })}
          </div>}
          {(facet.from || facet.folder || facet.tag || facet.range) && <button className="link-btn" onClick={() => setFacet({})}><X size={12} /> Clear filters</button>}
        </aside>
        <section className="search-results">
          {(people.length > 0 || events.length > 0) && (
            <div className="search-extra">
              {people.map((p) => <span key={p.id} className="addr-pill" onClick={() => actions.newMessage(undefined, [`${p.data.displayName} <${p.data.email}>`])} title="Write an email"><Users size={12} /> {p.data.displayName}</span>)}
              {events.map((e) => <span key={e.id} className="addr-pill" onClick={() => app.openDialog("eventView", { event: e })}><CalendarDays size={12} /> {e.data.title} · {new Date(e.data.start).toLocaleDateString()}</span>)}
            </div>
          )}
          {text.trim() && results.length > 0 && <div className="timeline">
            {timeline.map((t, i) => <div key={i} className="tl-col" title={`${t.n} emails`}><motion.div className="tl-bar" initial={{ height: 0 }} animate={{ height: `${(t.n / maxN) * 100}%` }} transition={{ ...SOFT, delay: i * 0.012 }} /><span>{t.label}</span></div>)}
          </div>}
          <div className="result-list">
            {!text.trim() && <>
              {saves.recent.length > 0 && <div className="recent-list"><div className="facet-title"><History size={13} /> Recent <button className="link-btn small" onClick={saves.forget}>Clear</button></div>
                {saves.recent.map((r) => <div key={r} className="facet-item" onClick={() => setText(r)}><span className="ellipsis">{r}</span></div>)}</div>}
              <WordHelp onPick={add} />
            </>}
            {text.trim() && !s.busy && !s.serverBusy && filtered.length === 0 && <div className="empty-note">Nothing found. Fewer or shorter words may help, and <button className="link-btn" onClick={() => add("in:anywhere")}>Junk and Trash</button> are only searched when asked.{byFile(text) && away && <> {FILES_AWAY}</>}</div>}
            {filtered.map((m) => <HitRow key={m.id} m={m} words={s.words} selected={sel === m.id} onClick={() => { setSel(m.id); saves.remember(text); }} onDoubleClick={() => actions.openInTab(m)} />)}
            {text.trim() && <SearchNotes s={s} />}
          </div>
        </section>
        <section className="search-reader">
          {sel ? <MessageView id={sel} /> : <div className="empty-reader"><Search size={40} className="muted" /><p className="muted">Select a result to read it.</p></div>}
        </section>
      </div>
    </div>
  );
}

/** The phone's search: everything under the search bar, or a page of its own when opened from elsewhere. */
export function PhoneSearch({ text, setText, onOpen }: { text: string; setText: (t: string) => void; onOpen: (m: SearchHit) => void }) {
  const s = useMailSearch(text);
  const away = useFilesAway(byFile(text));
  const saves = useSavedSearches();
  const q = text.trim();
  const isSaved = saves.saved.some((x) => x.data.text === q);
  const row = (key: React.Key, icon: React.ReactNode, title: string, sub: string | undefined, onClick: () => void, end?: React.ReactNode) => (
    <div key={key} className="m3-row ps-row"><button className="ps-main" onClick={onClick}><span className="m3-row-icon">{icon}</span><span className="m3-row-text"><span className="m3-row-title">{title}</span>{sub && <span className="m3-row-sub">{sub}</span>}</span></button>{end}</div>
  );
  return (
    <motion.div className="phone-search" initial={{ opacity: 0, y: 12 }} animate={{ opacity: 1, y: 0 }} transition={SOFT}>
      <div className="ps-chips">{CHIPS.map(([w, l]) => <Chip key={w} on={hasWord(text, w)} onClick={() => setText(toggleWord(text, w))}>{l}</Chip>)}</div>
      <div className="ps-list">
        {!q && <>
          {saves.saved.length > 0 && <div className="ps-head">Saved</div>}
          {saves.saved.map((r) => row("s" + r.id, <BookmarkPlus size={20} />, r.data.name, r.data.name === r.data.text ? undefined : r.data.text, () => setText(r.data.text),
            <button className="m3-icon" title={`Remove ${r.data.name}`} onClick={() => saves.remove(r)}><Trash2 size={18} /></button>))}
          {saves.recent.length > 0 && <div className="ps-head">Recent <button className="link-btn" onClick={saves.forget}>Clear</button></div>}
          {saves.recent.map((r) => row("r" + r, <History size={20} />, r, undefined, () => setText(r)))}
          <div className="ps-head">Words that narrow a search</div>
          {SEARCH_WORDS.map((w) => row("w" + w.word, <Search size={20} />, w.word, w.what, () => setText(w.word)))}
        </>}
        {q && <div className="ps-head">{s.results.length ? `${s.results.length.toLocaleString()}${s.results.length >= 500 ? "+" : ""} email${s.results.length === 1 ? "" : "s"}` : s.busy || s.serverBusy ? "Searching…" : "Nothing found"}
          {!isSaved && <button className="link-btn" onClick={() => saves.save(q)}>Save search</button>}</div>}
        {q && s.results.map((m) => <HitRow key={m.id} m={m} words={s.words} onClick={() => { saves.remember(text); onOpen(m); }} />)}
        {q && !s.busy && !s.serverBusy && s.results.length === 0 && <div className="empty-note">Fewer or shorter words may help. <button className="link-btn" onClick={() => setText(toggleWord(text, "in:anywhere"))}>Search Junk and Trash too</button></div>}
        {q && !s.busy && !s.serverBusy && s.results.length === 0 && byFile(q) && away && <div className="empty-note">{FILES_AWAY}</div>}
        {q && <SearchNotes s={s} />}
      </div>
    </motion.div>
  );
}

export function AdvancedSearchDialog({ onClose }: { accountId?: number; onClose: () => void }) {
  const app = useApp();
  const [f, setF] = useState({ words: "", from: "", to: "", subject: "", after: "", before: "", folder: "", files: false, unread: false });
  const set = (k: string, v: any) => setF((x) => ({ ...x, [k]: v }));
  const quote = (v: string) => (/\s/.test(v.trim()) ? `"${v.trim().replace(/"/g, "")}"` : v.trim());
  const text = [f.words.trim(), ...(["from", "to", "subject", "after", "before"] as const).map((k) => (f[k].trim() ? `${k}:${quote(f[k])}` : "")), f.folder && `in:${quote(f.folder)}`, f.files && "has:attachment", f.unread && "is:unread"].filter(Boolean).join(" ");
  const go = () => { if (!text) return; app.openTab({ kind: "search", title: `Search: ${text}`, params: { text } }); onClose(); };
  const enter = (e: React.KeyboardEvent) => { if (e.key === "Enter") go(); };
  return (
    <Dialog title="Search Messages" onClose={onClose} width={500}
      footer={<><button className="btn" onClick={onClose}>Cancel</button><button className="btn primary" disabled={!text} onClick={go}>Search</button></>}>
      <div onKeyDown={enter}>
        <Field label="Words"><input autoFocus value={f.words} onChange={(e) => set("words", e.target.value)} placeholder="In emails and attached files" /></Field>
        <Field label="From"><input value={f.from} onChange={(e) => set("from", e.target.value)} /></Field>
        <Field label="To"><input value={f.to} onChange={(e) => set("to", e.target.value)} /></Field>
        <Field label="Subject"><input value={f.subject} onChange={(e) => set("subject", e.target.value)} /></Field>
        <Field label="Folder"><select value={f.folder} onChange={(e) => set("folder", e.target.value)}>
          <option value="">All except Junk and Trash</option><option value="anywhere">Everywhere</option>
          {[...new Set(app.folders.map((x) => x.name))].map((n) => <option key={n} value={n.toLowerCase()}>{n}</option>)}</select></Field>
        <Field label="From day"><input type="date" value={f.after} onChange={(e) => set("after", e.target.value)} /></Field>
        <Field label="Before day"><input type="date" value={f.before} onChange={(e) => set("before", e.target.value)} /></Field>
        <label className="check"><input type="checkbox" checked={f.files} onChange={(e) => set("files", e.target.checked)} /> Has attachments</label>
        <label className="check"><input type="checkbox" checked={f.unread} onChange={(e) => set("unread", e.target.checked)} /> Unread</label>
      </div>
    </Dialog>
  );
}
