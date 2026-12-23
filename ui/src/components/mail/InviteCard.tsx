import React, { useEffect, useState } from "react";
import { AlertTriangle, CalendarPlus, CalendarX, Check, Clock, HelpCircle, Loader2, MapPin, Repeat, Users, Video, X } from "lucide-react";
import { api, AttachmentInfo, errText, FullMessage, Invite, Rec } from "../../api";
import { useApp } from "../../store";
import { EventData, expandEvents, fmtTime, sameDay } from "../../util";

type Status = "accepted" | "tentative" | "declined";
interface Saved { uid: string; sequence: number; status: Status; at: number }
type Ev = Rec<EventData & { inviteUid?: string }>;

const SAID: Record<Status, string> = { accepted: "You accepted", tentative: "You answered maybe", declined: "You declined" };
const DID: Record<string, string> = { accepted: "accepted", tentative: "answered maybe to", declined: "declined" };
const REPEAT: Record<string, string> = { daily: "Every day", weekdays: "Every weekday", weekly: "Every week", monthly: "Every month", yearly: "Every year", other: "Repeats" };
export const isInvite = (a: AttachmentInfo) => a.mime === "text/calendar" || a.mime === "application/ics" || /\.ics$/i.test(a.filename);

const inviteKey = (i: Invite) => (i.uid || `${i.title}-${i.start}`) + (i.oneDay ? `#${i.start}` : "");

function whenText(i: Invite) {
  const day = (t: number) => new Date(t).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" });
  const last = i.allDay ? i.end - 1 : i.end;
  const oneDay = sameDay(new Date(i.start), new Date(last));
  if (i.allDay) return oneDay ? `${day(i.start)}, all day` : `${day(i.start)} to ${day(last)}`;
  return oneDay ? `${day(i.start)}, ${fmtTime(i.start)} to ${fmtTime(i.end)}` : `${day(i.start)}, ${fmtTime(i.start)} to ${day(i.end)}, ${fmtTime(i.end)}`;
}

/** An invitation in an email: what, when, who, and an answer that reaches the organizer's calendar. */
export function InviteCard({ m, onRead }: { m: FullMessage; onRead: () => void }) {
  const app = useApp();
  const [inv, setInv] = useState<(Invite & { file: number }) | null>(null);
  const [events, setEvents] = useState<Ev[]>([]);
  const [saved, setSaved] = useState<Rec<Saved> | null>(null);
  const [busy, setBusy] = useState("");
  const [people, setPeople] = useState(false);
  const mine = [...app.identities.map((x) => x.data.email), ...app.accounts.map((a) => a.email)].filter(Boolean);
  const files = m.attachments.filter(isInvite);

  const load = async () => {
    const [ev, answers] = await Promise.all([api.records<Ev["data"]>("event"), api.records<Saved>("invite")]);
    setEvents(ev);
    return { ev, answers };
  };
  useEffect(() => {
    let alive = true;
    setInv(null); setSaved(null); setPeople(false);
    (async () => {
      for (const f of files) {
        const i = await api.readInvite(f.id, mine).catch(() => null);
        if (!alive) return;
        if (i) {
          const { answers } = await load();
          if (!alive) return;
          setSaved(answers.find((r) => r.data.uid === inviteKey(i)) || null);
          setInv({ ...i, file: f.id });
          onRead();
          return;
        }
      }
    })().catch(() => {});
    return () => { alive = false; };
  }, [m.id]);
  if (!inv) return null;

  // one changed day of a repeating event has the id of the whole event: keep the two apart
  const uid = inviteKey(inv);
  // the event in the calendar: added from here, or put there by Google or Outlook themselves
  const matchIn = (list: Ev[], synced: Set<number>) =>
    list.find((e) => e.data.inviteUid === uid) || list.find((e) => synced.has(e.parentId) && e.data.title === inv.title && e.data.start === inv.start);
  const syncedCals = async () => {
    const cals = await api.records<any>("calendar");
    return { cals, synced: new Set(cals.filter((c) => c.data.sync).map((c) => c.id)) };
  };
  const put = async (status: string) => {
    const { cals, synced } = await syncedCals();
    let had = matchIn(await api.records<Ev["data"]>("event"), synced);
    // Google and Outlook often add invitations themselves: fetch theirs before adding a second one
    if (!had && cals.some((c) => c.data.sync?.accountId === m.accountId)) {
      await api.calendarSyncNow().catch(() => []);
      had = matchIn(await api.records<Ev["data"]>("event"), synced);
    }
    const data: any = {
      reminder: app.setting<number>("cal.defaultReminder"), category: "", ...had?.data, inviteUid: uid, title: inv.title, location: inv.location || inv.join, description: inv.description,
      start: inv.start, end: inv.end, allDay: inv.allDay, repeat: inv.repeat === "other" ? "none" : inv.repeat, repeatUntil: inv.repeatUntil, status: status === "tentative" ? "tentative" : "confirmed",
    };
    // an event that a synced calendar already has stays as the server keeps it
    if (had && synced.has(had.parentId) && had.data.inviteUid !== uid) return;
    const cal = had?.parentId || cals.find((c) => c.data.sync?.accountId === m.accountId && !c.data.readOnly)?.id || cals.find((c) => c.data.sync && !c.data.readOnly)?.id || cals.find((c) => !c.data.readOnly)?.id || cals[0]?.id;
    if (cal) await api.saveRecord({ id: had?.id || 0, kind: "event", parentId: cal, data });
  };
  const take = async () => {
    const { synced } = await syncedCals();
    const had = matchIn(await api.records<Ev["data"]>("event"), synced);
    if (had) await api.deleteRecord(had.id);
    return !!had;
  };
  const run = async (what: string, job: () => Promise<string>) => {
    setBusy(what);
    try {
      const said = await job();
      await load();
      app.invalidate();
      if (said) app.toast(said, "ok");
    } catch (e) { app.toast(errText(e), "error"); } finally { setBusy(""); }
  };
  const reply = (status: Status) => run(status, async () => {
    const acc = app.accountOf(m.accountId);
    const me = inv.me || acc?.email || "";
    const who = app.identities.find((x) => x.data.email.toLowerCase() === me.toLowerCase()) || app.identities.find((x) => x.parentId === m.accountId);
    const from = app.accounts.find((a) => a.email.toLowerCase() === me.toLowerCase()) || acc;
    const name = who?.data.name || from?.fullName || "";
    const a = await api.inviteAnswer(inv.file, me, name, status);
    const sent = await api.send({
      accountId: from?.id || m.accountId, fromName: name, fromAddr: who?.data.email || from?.email || me, to: [a.to], cc: [], bcc: [], replyTo: "", subject: a.subject, bodyHtml: "", bodyText: a.text, isHtml: false,
      attachments: [], inReplyTo: m.messageId, references: m.messageId, priority: 3, receipt: false, calendar: a.calendar,
    }, false);
    const data: Saved = { uid, sequence: inv.sequence, status, at: Date.now() };
    const id = await api.saveRecord({ id: saved?.id || 0, kind: "invite", parentId: 0, data });
    setSaved({ id, kind: "invite", parentId: 0, data });
    if (status === "declined") await take(); else await put(status);
    // the card itself shows an answer that went out
    return sent.queued ? "You're offline. The answer waits in the Outbox." : "";
  });

  const inCalendar = events.some((e) => e.data.inviteUid === uid);
  const organizer = inv.organizer;
  const iOrganize = !!organizer && mine.some((x) => x.toLowerCase() === organizer.email.toLowerCase());
  const asks = inv.method === "request" && !!organizer && !iOrganize;
  // a newer version of an invitation that was answered before needs a new answer
  const answered = saved && saved.data.sequence >= inv.sequence ? saved.data.status : !saved && (inv.myStatus as Status) || null;
  const changed = !!saved && saved.data.sequence < inv.sequence;
  const clash = asks && !inv.allDay && inv.end > Date.now()
    ? expandEvents(events.filter((e) => !e.data.allDay && e.data.inviteUid !== uid && !(e.data.title === inv.title && e.data.start === inv.start)), inv.start, inv.end)[0] : undefined;
  const date = new Date(inv.start);
  const said = inv.people.filter((p) => p.status);
  const btn = (s: Status, label: string, icon: React.ReactNode) => (
    <button className={"btn" + (answered === s ? " on " + s : "")} aria-pressed={answered === s} disabled={!!busy} onClick={() => reply(s)}>{busy === s ? <Loader2 size={15} className="spin" /> : icon} {label}</button>
  );

  return (
    <section className={"invite-card" + (inv.method === "cancel" ? " off" : "")} aria-label="Invitation">
      <div className="invite-day" aria-hidden><span>{date.toLocaleDateString(undefined, { month: "short" })}</span><b>{date.getDate()}</b><small>{date.toLocaleDateString(undefined, { weekday: "short" })}</small></div>
      <div className="invite-main">
        {inv.method === "cancel" && <div className="invite-flag bad"><CalendarX size={14} /> This event was cancelled</div>}
        {changed && inv.method === "request" && <div className="invite-flag"><AlertTriangle size={14} /> The organizer changed this event. Please answer again.</div>}
        {inv.method === "reply" && <div className="invite-flag">{inv.people[0]?.name || inv.people[0]?.email || m.fromName} {DID[inv.people[0]?.status] || "answered"} this invitation</div>}
        <h3>{inv.title}</h3>
        <div className="invite-line"><Clock size={14} /><span>{whenText(inv)}</span></div>
        {inv.repeat !== "none" && <div className="invite-line"><Repeat size={14} /><span>{REPEAT[inv.repeat]}{inv.repeatUntil ? ` until ${new Date(inv.repeatUntil).toLocaleDateString()}` : ""}{inv.repeat === "other" ? ". Tamurt's calendar can't repeat it the same way, so it adds the first day only." : ""}</span></div>}
        {inv.location && inv.location !== inv.join && <div className="invite-line"><MapPin size={14} /><span>{inv.location}</span></div>}
        {inv.method !== "reply" && organizer && (
          <div className="invite-line"><Users size={14} /><span>
            {iOrganize ? "You organize this" : `From ${organizer.name || organizer.email}`}
            {inv.people.length > 1 && <button className="link-btn" aria-expanded={people} onClick={() => setPeople(!people)}>{inv.people.length} invited{said.length ? `, ${said.filter((p) => p.status === "accepted").length} accepted` : ""}</button>}
          </span></div>
        )}
        {people && <ul className="invite-people">{inv.people.map((p) => <li key={p.email}><span>{p.name || p.email}</span><small>{{ accepted: "Accepted", tentative: "Maybe", declined: "Declined" }[p.status] || "No answer yet"}</small></li>)}</ul>}
        {clash && <div className="invite-line clash"><AlertTriangle size={14} /><span>At the same time: {clash.data.title}, {fmtTime(clash.start)}</span></div>}
        <div className="invite-actions">
          {asks && <>{btn("accepted", "Accept", <Check size={15} />)}{btn("tentative", "Maybe", <HelpCircle size={15} />)}{btn("declined", "Decline", <X size={15} />)}</>}
          {!asks && (inv.method === "publish" || inv.method === "request") && <button className="btn" disabled={!!busy || inCalendar} onClick={() => run("add", async () => { await put("accepted"); return "Added to your calendar"; })}><CalendarPlus size={15} /> {inCalendar ? "In your calendar" : "Add to Calendar"}</button>}
          {inv.method === "cancel" && inCalendar && <button className="btn" disabled={!!busy} onClick={() => run("take", async () => ((await take()) ? "Removed from your calendar" : ""))}><CalendarX size={15} /> Remove from Calendar</button>}
          {inv.join && inv.method !== "cancel" && inv.method !== "reply" && <button className="btn" onClick={() => api.openExternal(inv.join).catch(() => {})}><Video size={15} /> Join call</button>}
        </div>
        {asks && answered && !changed && <div className="invite-said">{SAID[answered]}. You can change your answer.</div>}
      </div>
    </section>
  );
}
