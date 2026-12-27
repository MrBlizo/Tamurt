import React, { useEffect, useMemo, useState } from "react";
import { Cloud, MoreVertical, ArrowLeft, BookUser, UserPlus, Users, Search, Star, Pencil, Trash2, Mail, Upload, Download, Plus, Phone, Building2, Cake, Globe, StickyNote, X, BookPlus } from "lucide-react";
import { api, errText, Rec } from "../api";
import { useApp } from "../store";
import { avatarColor, downloadText, initials, parseVcards, pickFile, toVcard, usePhone, useWide } from "../util";
import { EmptyState, Fab } from "./Phone";
import { Field, Toggle } from "./Dialog";
import { useMailActions } from "../mailActions";
import { menuAt, showMenu } from "./Menu";
import { PersonPanel } from "./Person";

export interface Contact {
  firstName: string; lastName: string; displayName: string; nickname?: string; email: string; email2?: string;
  phoneWork?: string; phoneHome?: string; phoneMobile?: string; org?: string; jobTitle?: string; department?: string;
  website?: string; address?: string; city?: string; region?: string; postal?: string; country?: string; birthday?: string; notes?: string; favorite?: boolean;
}

const blank: Contact = { firstName: "", lastName: "", displayName: "", email: "", favorite: false };

export function ContactEditor({ value, onSave, onCancel, books, bookId, setBookId }: { value: Contact; onSave: (c: Contact) => void; onCancel: () => void; books: Rec[]; bookId: number; setBookId: (n: number) => void }) {
  const [c, setC] = useState<Contact>(value);
  const [autoName, setAutoName] = useState(!value.displayName);
  const set = (p: Partial<Contact>) => {
    const n = { ...c, ...p };
    if (autoName && ("firstName" in p || "lastName" in p)) n.displayName = `${n.firstName} ${n.lastName}`.trim();
    setC(n);
  };
  return (
    <div className="contact-edit">
      <div className="contact-edit-head">
        <div className="avatar big" style={{ background: avatarColor(c.displayName || c.email || "?") }}>{initials(c.displayName || c.email || "?")}</div>
        <div className="grow">
          <div className="row2">
            <Field label="First name"><input autoFocus value={c.firstName} onChange={(e) => set({ firstName: e.target.value })} /></Field>
            <Field label="Last name"><input value={c.lastName} onChange={(e) => set({ lastName: e.target.value })} /></Field>
          </div>
          <div className="row2">
            <Field label="Display name"><input value={c.displayName} onChange={(e) => { setAutoName(false); set({ displayName: e.target.value }); }} /></Field>
            <Field label="Nickname"><input value={c.nickname || ""} onChange={(e) => set({ nickname: e.target.value })} /></Field>
          </div>
        </div>
      </div>
      <h4>Email</h4>
      <div className="row2">
        <Field label="Primary email"><input type="email" value={c.email} onChange={(e) => set({ email: e.target.value })} /></Field>
        <Field label="Other email"><input type="email" value={c.email2 || ""} onChange={(e) => set({ email2: e.target.value })} /></Field>
      </div>
      <h4>Phone</h4>
      <div className="row3">
        <Field label="Work"><input value={c.phoneWork || ""} onChange={(e) => set({ phoneWork: e.target.value })} /></Field>
        <Field label="Home"><input value={c.phoneHome || ""} onChange={(e) => set({ phoneHome: e.target.value })} /></Field>
        <Field label="Mobile"><input value={c.phoneMobile || ""} onChange={(e) => set({ phoneMobile: e.target.value })} /></Field>
      </div>
      <h4>Organization</h4>
      <div className="row3">
        <Field label="Organization"><input value={c.org || ""} onChange={(e) => set({ org: e.target.value })} /></Field>
        <Field label="Title"><input value={c.jobTitle || ""} onChange={(e) => set({ jobTitle: e.target.value })} /></Field>
        <Field label="Department"><input value={c.department || ""} onChange={(e) => set({ department: e.target.value })} /></Field>
      </div>
      <h4>Address</h4>
      <Field label="Street"><input value={c.address || ""} onChange={(e) => set({ address: e.target.value })} /></Field>
      <div className="row3">
        <Field label="City"><input value={c.city || ""} onChange={(e) => set({ city: e.target.value })} /></Field>
        <Field label="Postal code"><input value={c.postal || ""} onChange={(e) => set({ postal: e.target.value })} /></Field>
        <Field label="Country"><input value={c.country || ""} onChange={(e) => set({ country: e.target.value })} /></Field>
      </div>
      <h4>Other</h4>
      <div className="row2">
        <Field label="Birthday"><input type="date" value={c.birthday || ""} onChange={(e) => set({ birthday: e.target.value })} /></Field>
        <Field label="Website"><input value={c.website || ""} onChange={(e) => set({ website: e.target.value })} /></Field>
      </div>
      <Field label="Notes"><textarea rows={3} value={c.notes || ""} onChange={(e) => set({ notes: e.target.value })} /></Field>
      <div className="row2">
        <Toggle checked={!!c.favorite} onChange={(v) => set({ favorite: v })} label="Favorite" />
        <Field label="Address book"><select value={bookId} onChange={(e) => setBookId(Number(e.target.value))}>{books.map((b) => <option key={b.id} value={b.id}>{b.data.name}</option>)}</select></Field>
      </div>
      <div className="form-actions">
        <button className="btn" onClick={onCancel}>Cancel</button>
        <button className="btn primary" disabled={!c.displayName && !c.email} onClick={() => onSave({ ...c, displayName: c.displayName || c.email })}>Save</button>
      </div>
    </div>
  );
}

const letterOf = (c: Rec<any>) => ((c.data.displayName || c.data.email || "#").trim()[0] || "#").toUpperCase();

export function AddressBookTab({ params }: { params?: { contact?: number } }) {
  const phone = usePhone();
  const wide = useWide();
  const app = useApp();
  const actions = useMailActions();
  const [books, setBooks] = useState<Rec[]>([]);
  const [contacts, setContacts] = useState<Rec<Contact>[]>([]);
  const [lists, setLists] = useState<Rec[]>([]);
  const [book, setBook] = useState<string>("all");
  const [q, setQ] = useState("");
  const [sel, setSel] = useState<number | null>(null);
  const [selList, setSelList] = useState<number | null>(null);
  const [editing, setEditing] = useState<{ rec?: Rec<Contact>; data: Contact } | null>(null);
  const [editBook, setEditBook] = useState(0);
  const [sort, setSort] = useState<"name" | "email" | "org">("name");
  const [listEdit, setListEdit] = useState<Rec | null>(null);

  const load = async () => {
    const [b, c, l] = await Promise.all([api.records("book"), api.records<Contact>("contact"), api.records("list")]);
    setBooks(b); setContacts(c); setLists(l);
  };
  useEffect(() => { load(); }, [app.dataVersion]);
  // from a birthday in the calendar
  useEffect(() => { if (params?.contact) { setBook("all"); setQ(""); setSelList(null); setSel(params.contact); } }, [params]);

  const shown = useMemo(() => {
    let list = contacts;
    if (book.startsWith("b:")) list = list.filter((c) => c.parentId === Number(book.slice(2)));
    if (book.startsWith("l:")) {
      const l = lists.find((x) => x.id === Number(book.slice(2)));
      const ids = new Set(l?.data.members || []);
      list = list.filter((c) => ids.has(c.id));
    }
    if (book === "fav") list = list.filter((c) => c.data.favorite);
    const t = q.toLowerCase();
    if (t) list = list.filter((c) => `${c.data.displayName} ${c.data.email} ${c.data.email2 || ""} ${c.data.org || ""} ${c.data.nickname || ""}`.toLowerCase().includes(t));
    const key = (c: Rec<Contact>) => (sort === "email" ? c.data.email : sort === "org" ? c.data.org || "~" : c.data.displayName || c.data.email).toLowerCase();
    return [...list].sort((a, b) => key(a).localeCompare(key(b)));
  }, [contacts, book, q, lists, sort]);

  const current = contacts.find((c) => c.id === sel);
  const currentList = lists.find((l) => l.id === selList);
  // new contacts go to a synced account's address book when there is one (they reach the phone too)
  const defaultBook = book.startsWith("b:") ? Number(book.slice(2)) : books.find((b) => b.data.sync)?.id || books.find((b) => b.data.kind === "personal")?.id || books[0]?.id || 0;

  const saveContact = async (c: Contact) => {
    const id = await api.saveRecord({ id: editing?.rec?.id || 0, kind: "contact", parentId: editBook || defaultBook, data: c });
    setEditing(null);
    await load();
    setSel(id);
    app.toast("Contact saved", "ok");
  };

  const importVcf = async () => {
    const files = await pickFile(".vcf,text/vcard", true);
    let n = 0;
    for (const f of files) {
      for (const c of parseVcards(await f.text())) {
        await api.saveRecord({ id: 0, kind: "contact", parentId: defaultBook, data: c });
        n++;
      }
    }
    if (n) { app.toast(`Imported ${n} contact${n === 1 ? "" : "s"}`, "ok"); load(); }
  };
  const exportVcf = async () => {
    const text = shown.map((c) => toVcard(c.data)).join("\r\n");
    try { const p = await api.writeTextFile("tamurt-contacts.vcf", text); app.toast(`Exported ${shown.length} contacts to ${p}`, "ok"); } catch { downloadText("tamurt-contacts.vcf", text, "text/vcard"); }
  };

  const bookItem = (key: string, label: string, icon: React.ReactNode, count?: number, onCtx?: (e: React.MouseEvent) => void) => (
    <div className={"ab-book" + (book === key ? " selected" : "")} onClick={() => { setBook(key); setSelList(key.startsWith("l:") ? Number(key.slice(2)) : null); }} onContextMenu={onCtx}>
      {icon}<span className="grow ellipsis">{label}</span>{count !== undefined && <span className="muted small">{count}</span>}
    </div>
  );

  const detail = sel !== null || !!editing || !!listEdit || (!!currentList && book.startsWith("l:"));
  const newContact = () => { setEditBook(defaultBook); setEditing({ data: { ...blank } }); };
  const newList = () => setListEdit({ id: 0, kind: "list", parentId: defaultBook, data: { name: "", nickname: "", description: "", members: [] } });
  const newBook = () => app.openDialog("prompt", { title: "New Address Book", label: "Name", okLabel: "Create", onOk: async (n: string) => { await api.saveRecord({ id: 0, kind: "book", parentId: 0, data: { name: n, kind: "personal" } }); load(); } });
  return (
    <div className={"ab-tab" + (detail ? " has-detail" : "")}>
      {phone && (!detail || wide) && (
        <div className="m3-headwrap">
          <div className="m3-pill-search typing">
            <span className="m3-icon"><Search size={20} /></span>
            <input placeholder="Search contacts" value={q} onChange={(e) => setQ(e.target.value)} />
            {q ? <button className="m3-icon" title="Clear" onClick={() => setQ("")}><X size={20} /></button>
              : <button className="m3-icon" title="More" onClick={(e) => menuAt(e.currentTarget, [
                { label: "New list", onClick: newList },
                { label: "New address book", onClick: newBook },
                { separator: true },
                { label: "Import contacts (vCard)", onClick: importVcf },
                { label: "Export contacts", onClick: exportVcf },
                { separator: true },
                ...([["name", "Sort by name"], ["email", "Sort by email"], ["org", "Sort by organization"]] as const).map(([k, l]) => ({ label: l, checked: sort === k, radio: true, onClick: () => setSort(k as any) })),
              ])}><MoreVertical size={20} /></button>}
          </div>
        </div>
      )}
      {phone && (!detail || wide) && <Fab icon={<UserPlus size={22} />} label="New contact" onClick={newContact} />}
      <div className="ab-toolbar">
        <button className="btn primary" onClick={() => { setEditBook(defaultBook); setEditing({ data: { ...blank } }); }}><UserPlus size={15} /> New Contact</button>
        <button className="btn" onClick={() => setListEdit({ id: 0, kind: "list", parentId: defaultBook, data: { name: "", nickname: "", description: "", members: [] } })}><Users size={15} /> New List</button>
        <button className="btn" onClick={() => app.openDialog("prompt", { title: "New Address Book", label: "Name", okLabel: "Create", onOk: async (n: string) => { await api.saveRecord({ id: 0, kind: "book", parentId: 0, data: { name: n, kind: "personal" } }); load(); } })}><BookPlus size={15} /> New Address Book</button>
        <span className="tb-sep" />
        <button className="btn" onClick={importVcf}><Upload size={15} /> Import</button>
        <button className="btn" onClick={exportVcf}><Download size={15} /> Export</button>
      </div>
      <div className="ab-body">
        <aside className="ab-books">
          {bookItem("all", "All Address Books", <BookUser size={16} />, contacts.length)}
          {bookItem("fav", "Favorites", <Star size={16} />, contacts.filter((c) => c.data.favorite).length)}
          {books.map((b) => (
            <React.Fragment key={b.id}>
              {bookItem(`b:${b.id}`, b.data.name, b.data.sync ? <Cloud size={16} /> : <BookUser size={16} />, contacts.filter((c) => c.parentId === b.id).length, (e) => {
                e.preventDefault();
                showMenu(e.clientX, e.clientY, [
                  { label: "Rename...", onClick: () => app.openDialog("prompt", { title: "Rename Address Book", label: "Name", initial: b.data.name, onOk: async (n: string) => { await api.saveRecord({ ...b, data: { ...b.data, name: n } }); load(); } }) },
                  { label: "Delete Address Book", disabled: b.data.kind === "collected" || books.length < 2, onClick: () => app.openDialog("confirm", { title: "Delete Address Book", text: `Delete "${b.data.name}" and all of its contacts?`, danger: true, okLabel: "Delete", onOk: async () => { await api.deleteRecord(b.id); setBook("all"); load(); } }) },
                ]);
              })}
              {lists.filter((l) => l.parentId === b.id).map((l) => (
                <div key={l.id} className="ab-sub">{bookItem(`l:${l.id}`, l.data.name, <Users size={15} />, (l.data.members || []).length)}</div>
              ))}
            </React.Fragment>
          ))}
        </aside>
        <section className="ab-list">
          <div className="ab-search">
            <Search size={14} />
            <input placeholder="Search contacts" value={q} onChange={(e) => setQ(e.target.value)} />
            {q && <button className="icon-btn tiny" onClick={() => setQ("")}><X size={12} /></button>}
            <select value={sort} onChange={(e) => setSort(e.target.value as any)} title="Sort by">
              <option value="name">Name</option><option value="email">Email</option><option value="org">Organization</option>
            </select>
          </div>
          <div className="ab-cards">
            {shown.length === 0 && (phone ? <EmptyState title={q ? "No matches" : "No contacts yet"} text={q ? "Try another name or address." : "People you write to are added here, or tap New contact."} /> : <div className="empty-note">No contacts found.</div>)}
            {shown.map((c, i) => (
              <React.Fragment key={c.id}>
              {phone && sort === "name" && letterOf(c) !== (i ? letterOf(shown[i - 1]) : "") && <div className="m3-letter">{letterOf(c)}</div>}
              <div className={"ab-card" + (sel === c.id ? " selected" : "") + (phone && i < 16 ? " row-in" : "")} style={phone && i < 16 ? { animationDelay: `${i * 30}ms` } : undefined} onClick={() => { setSel(c.id); setEditing(null); }}
                onDoubleClick={() => { setEditBook(c.parentId); setEditing({ rec: c, data: c.data }); }}
                onContextMenu={(e) => { e.preventDefault(); setSel(c.id); showMenu(e.clientX, e.clientY, [
                  { label: "Write", onClick: () => actions.newMessage(undefined, [`${c.data.displayName} <${c.data.email}>`]) },
                  { label: "Edit", onClick: () => { setEditBook(c.parentId); setEditing({ rec: c, data: c.data }); } },
                  { label: c.data.favorite ? "Remove from Favorites" : "Add to Favorites", onClick: async () => { await api.saveRecord({ ...c, data: { ...c.data, favorite: !c.data.favorite } }); load(); } },
                  { label: "Add to List", submenu: lists.map((l) => ({ label: l.data.name, onClick: async () => { await api.saveRecord({ ...l, data: { ...l.data, members: [...new Set([...(l.data.members || []), c.id])] } }); load(); } })) },
                  { label: "Export as vCard", onClick: async () => { const p = await api.writeTextFile(`${c.data.displayName || "contact"}.vcf`, toVcard(c.data)); app.toast(`Saved to ${p}`, "ok"); } },
                  { separator: true },
                  { label: "Delete", onClick: () => app.openDialog("confirm", { title: "Delete Contact", text: `Delete ${c.data.displayName}?`, danger: true, okLabel: "Delete", onOk: async () => { await api.deleteRecord(c.id); setSel(null); load(); } }) },
                ]); }}>
                <div className="avatar" style={{ background: avatarColor(c.data.displayName || c.data.email) }}>{initials(c.data.displayName || c.data.email)}</div>
                <div className="ab-card-text">
                  <div className="ab-name">{c.data.displayName}{c.data.favorite && <Star size={11} className="fav-mark" fill="currentColor" />}</div>
                  <div className="ab-email">{c.data.email}</div>
                </div>
              </div>
              </React.Fragment>
            ))}
          </div>
          <div className="ab-count muted small">{shown.length} contact{shown.length === 1 ? "" : "s"}</div>
        </section>
        <section className="ab-detail">
          <button className="btn phone-only ab-back" onClick={() => { setSel(null); setEditing(null); setListEdit(null); if (book.startsWith("l:")) { setBook("all"); setSelList(null); } }}><ArrowLeft size={15} /> Contacts</button>
          {editing ? (
            <ContactEditor value={editing.data} books={books} bookId={editBook || defaultBook} setBookId={setEditBook} onCancel={() => setEditing(null)} onSave={saveContact} />
          ) : listEdit ? (
            <ListEditor rec={listEdit} contacts={contacts} books={books} onClose={() => setListEdit(null)} onSaved={() => { setListEdit(null); load(); }} />
          ) : currentList && book.startsWith("l:") && !current ? (
            <div className="contact-view">
              <div className="cv-head"><div className="avatar big list"><Users size={28} /></div><div><h2>{currentList.data.name}</h2><p className="muted">{currentList.data.description}</p></div></div>
              <div className="cv-actions">
                <button className="btn primary" onClick={() => actions.newMessage(undefined, contacts.filter((c) => (currentList.data.members || []).includes(c.id)).map((c) => `${c.data.displayName} <${c.data.email}>`))}><Mail size={15} /> Write to List</button>
                <button className="btn" onClick={() => setListEdit(currentList)}><Pencil size={15} /> Edit List</button>
                <button className="btn danger" onClick={() => app.openDialog("confirm", { title: "Delete List", text: `Delete the list "${currentList.data.name}"? The contacts stay.`, danger: true, okLabel: "Delete", onOk: async () => { await api.deleteRecord(currentList.id); setBook("all"); load(); } })}><Trash2 size={15} /> Delete</button>
              </div>
              <p className="muted small">Nickname: {currentList.data.nickname || "-"} · Type the list name in the To field to address everyone.</p>
            </div>
          ) : current ? (
            <div className="contact-view">
              <div className="cv-head">
                <div className="avatar big" style={{ background: avatarColor(current.data.displayName || current.data.email) }}>{initials(current.data.displayName || current.data.email)}</div>
                <div>
                  <h2>{current.data.displayName}</h2>
                  {(current.data.jobTitle || current.data.org) && <p className="muted">{[current.data.jobTitle, current.data.org].filter(Boolean).join(", ")}</p>}
                </div>
              </div>
              <div className="cv-actions">
                <button className="btn primary" onClick={() => actions.newMessage(undefined, [`${current.data.displayName} <${current.data.email}>`])}><Mail size={15} /> Write</button>
                <button className="btn" onClick={() => { setEditBook(current.parentId); setEditing({ rec: current, data: current.data }); }}><Pencil size={15} /> Edit</button>
                <button className="btn danger" onClick={() => app.openDialog("confirm", { title: "Delete Contact", text: `Delete ${current.data.displayName}?`, danger: true, okLabel: "Delete", onOk: async () => { await api.deleteRecord(current.id); setSel(null); load(); } })}><Trash2 size={15} /></button>
              </div>
              <dl className="cv-fields">
                <dt><Mail size={14} /> Email</dt><dd>{current.data.email}{current.data.email2 && <><br />{current.data.email2}</>}</dd>
                {(current.data.phoneWork || current.data.phoneHome || current.data.phoneMobile) && <><dt><Phone size={14} /> Phone</dt><dd>
                  {current.data.phoneWork && <div>{current.data.phoneWork} <span className="muted small">work</span></div>}
                  {current.data.phoneHome && <div>{current.data.phoneHome} <span className="muted small">home</span></div>}
                  {current.data.phoneMobile && <div>{current.data.phoneMobile} <span className="muted small">mobile</span></div>}
                </dd></>}
                {current.data.org && <><dt><Building2 size={14} /> Organization</dt><dd>{current.data.org}{current.data.department && ` - ${current.data.department}`}</dd></>}
                {(current.data.address || current.data.city) && <><dt>Address</dt><dd>{[current.data.address, current.data.postal, current.data.city, current.data.country].filter(Boolean).join(", ")}</dd></>}
                {current.data.birthday && <><dt><Cake size={14} /> Birthday</dt><dd>{new Date(current.data.birthday + "T00:00").toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" })}</dd></>}
                {current.data.website && <><dt><Globe size={14} /> Website</dt><dd>{current.data.website}</dd></>}
                {current.data.notes && <><dt><StickyNote size={14} /> Notes</dt><dd className="pre">{current.data.notes}</dd></>}
                <dt>Address book</dt><dd>{books.find((b) => b.id === current.parentId)?.data.name}</dd>
              </dl>
              {current.data.email && <PersonPanel address={current.data.email} />}
            </div>
          ) : (
            <div className="empty-reader"><BookUser size={46} className="muted" /><p className="muted">Select a contact to see the details.</p></div>
          )}
        </section>
      </div>
    </div>
  );
}

function ListEditor({ rec, contacts, books, onClose, onSaved }: { rec: Rec; contacts: Rec<Contact>[]; books: Rec[]; onClose: () => void; onSaved: () => void }) {
  const [d, setD] = useState(rec.data);
  const [parent, setParent] = useState(rec.parentId);
  const [q, setQ] = useState("");
  const members: number[] = d.members || [];
  return (
    <div className="contact-edit">
      <h3>{rec.id ? "Edit Mailing List" : "New Mailing List"}</h3>
      <Field label="List name"><input autoFocus value={d.name} onChange={(e) => setD({ ...d, name: e.target.value })} /></Field>
      <div className="row2">
        <Field label="Nickname"><input value={d.nickname} onChange={(e) => setD({ ...d, nickname: e.target.value })} /></Field>
        <Field label="Address book"><select value={parent} onChange={(e) => setParent(Number(e.target.value))}>{books.map((b) => <option key={b.id} value={b.id}>{b.data.name}</option>)}</select></Field>
      </div>
      <Field label="Description"><input value={d.description} onChange={(e) => setD({ ...d, description: e.target.value })} /></Field>
      <h4>Members ({members.length})</h4>
      <input placeholder="Filter contacts" value={q} onChange={(e) => setQ(e.target.value)} />
      <div className="member-list">
        {contacts.filter((c) => c.data.email && `${c.data.displayName} ${c.data.email}`.toLowerCase().includes(q.toLowerCase())).map((c) => (
          <label key={c.id} className="check">
            <input type="checkbox" checked={members.includes(c.id)} onChange={(e) => setD({ ...d, members: e.target.checked ? [...members, c.id] : members.filter((x) => x !== c.id) })} />
            <span>{c.data.displayName} <span className="muted small">{c.data.email}</span></span>
          </label>
        ))}
      </div>
      <div className="form-actions">
        <button className="btn" onClick={onClose}>Cancel</button>
        <button className="btn primary" disabled={!d.name} onClick={async () => { await api.saveRecord({ ...rec, parentId: parent, data: d }); onSaved(); }}>Save</button>
      </div>
    </div>
  );
}

export { Plus };
