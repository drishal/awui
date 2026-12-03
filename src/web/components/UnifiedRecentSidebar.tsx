// Experimental unified Recent: all native sessions in one attention-first list. Existing SessionRows
// retain native open/resume/reclaim actions. Projects reuses the existing grouped list without its harness menu.
import { useEffect, useMemo, useRef, useState } from "react";
import type { ProjectSession } from "../../shared/protocol.js";
import { Sidebar, SessionRow, ActiveWash, useListKeys, type SidebarProps } from "./Sidebar.js";
import { useUnifiedHarness, stableOrder, unifiedSessions } from "../unified-navigation.js";
import { dateGroup, isWorking as statusWorking } from "../session-groups.js";
import { projectTag, RECENT_PAGE, SHOW_MORE } from "../recent-view.js";

import { IconChevronDown, IconPin, IconPlus, IconSearch, IconSettings, IconSidebar, IconWarning, IconX } from "../icons.js";
import { shortcutHint } from "../shortcuts.js";
import { Select } from "./Select.js";

import { WorkingRing } from "./WorkingRing.js";
import { projectSlots } from "../project-badge.js";
import { load, save } from "../storage.js";
import { useSelectionMode, enterSelection, leaveSelection, setSelectionOrder } from "../selection-mode.js";
import { IconCheckSquare, IconClock } from "../icons.js";
import { useFocusTrap } from "../focus-trap.js";

function SectionHeading({ children, count, icon }: { children: React.ReactNode; count: number; icon?: React.ReactNode }) {
  return <li role="heading" aria-level={3} className="date-divider unified-section-heading"><span className="date-label">{icon}{children}</span><span className="date-count">{count}<span className="visually-hidden"> sessions</span></span></li>;
}

function UnifiedList(props: SidebarProps & { onProjects: (view: "recent" | "projects" | "team") => void }) {
  const [filter, setFilter] = useUnifiedHarness();
  const [limit, setLimit] = useState(RECENT_PAGE);
  const [older, setOlder] = useState(false);
  const [showArchived, setShowArchived] = useState(false);
  const [showSettled, setShowSettled] = useState(false);
  const [showSnoozed, setShowSnoozed] = useState(false);
  const [workingOpen, setWorkingOpen] = useState(() => load<boolean>("workingOpen", true));
  const [focus, setFocus] = useState(false);
  const [pointerDown, setPointerDown] = useState(false);
  const [order, setOrder] = useState<string[]>([]);

  const selection = useSelectionMode();
  const list = useRef<HTMLUListElement>(null);
  const aside = useRef<HTMLElement>(null);
  const onKeys = useListKeys(list);
  const trapTab = useFocusTrap(aside, props.open);
  useEffect(() => {
    if (!props.open) return;
    const opener = document.activeElement as HTMLElement | null;
    aside.current?.querySelector<HTMLElement>("button:not(:disabled)")?.focus();
    return () => { (document.querySelector<HTMLElement>(".drawer-open") ?? opener)?.focus(); };
  }, [props.open]);
  const working = (s: ProjectSession) => (s.id === props.activeSessionId || s.liveChatId === props.activeChatId) ? statusWorking(props.activeStatus) : statusWorking(s.status);
  const sessions = useMemo(() => unifiedSessions(props.overview.sessions, filter, props.query).filter((s) => (s.archived && !showArchived) || (s.settled && !showSettled) || ((s.snoozedUntil ?? 0) > Date.now() && !showSnoozed) ? false : older || props.query.trim() || s.asking || s.pinned || working(s) || (Date.parse(s.updatedAt ?? "") || 0) > Date.now() - 86_400_000), [props.overview.sessions, filter, props.query, props.activeSessionId, props.activeChatId, props.activeStatus, older, showArchived, showSettled, showSnoozed]);
  const liveOverview = useMemo(() => ({ ...props.overview, sessions }), [props.overview, sessions]);
  const ordered = useMemo(() => [...liveOverview.sessions].sort((a, b) => {
    const rank = (s: ProjectSession) => s.asking && s.id !== props.activeSessionId && s.liveChatId !== props.activeChatId ? 1 : working(s) && s.id !== props.activeSessionId && s.liveChatId !== props.activeChatId ? 2 : s.pinned ? 3 : s.archived ? 5 : 4;
    return rank(a) - rank(b) || (Date.parse(b.updatedAt ?? "") || 0) - (Date.parse(a.updatedAt ?? "") || 0);
  }), [liveOverview, props.activeSessionId, props.activeChatId, props.activeStatus]);
  useEffect(() => {
    const next = ordered.map((s) => s.id);
    // Filtering removes rows immediately; live arrival/status motion must not reinsert a stale identity.
    setOrder((previous) => stableOrder(previous.filter((id) => next.includes(id)), next, (focus || pointerDown) && previous.length > 0));
  }, [ordered.map((s) => s.id).join("\0"), focus, pointerDown]);
  const byId = new Map(liveOverview.sessions.map((s) => [s.id, s]));

  const shown = order.slice(0, limit).flatMap((id) => { const s = byId.get(id); return s ? [s] : []; });
  useEffect(() => setSelectionOrder(shown.map((s) => s.id)), [shown.map((s) => s.id).join("\0")]);
  const active = (s: ProjectSession) => s.id === props.activeSessionId || s.liveChatId === props.activeChatId;
  const sections = {
    needs: shown.filter((s) => s.asking && !active(s) && !s.archived && !s.settled && (s.snoozedUntil ?? 0) <= Date.now()),
    working: shown.filter((s) => working(s) && !s.asking && !active(s) && !s.archived && !s.settled && (s.snoozedUntil ?? 0) <= Date.now()),
    pinned: shown.filter((s) => s.pinned && !s.asking && !working(s) && !active(s) && !s.archived && !s.settled && (s.snoozedUntil ?? 0) <= Date.now()),
  };
  const normal = shown.filter((s) => !sections.needs.includes(s) && !sections.working.includes(s) && !sections.pinned.includes(s));
  const slots = useMemo(() => projectSlots(liveOverview.workspaces.map((w) => w.name)), [liveOverview.workspaces]);
  const row = (s: ProjectSession, tone?: "needs" | "working") => {
    const tag = projectTag(liveOverview, s);
    return <SessionRow key={s.id} s={s} active={active(s)} working={working(s)} stateTone={tone} harnessName={props.harnesses.find((h) => h.id === s.harnessId)?.displayName ?? s.harnessId} showHarness query={props.query} tag={tag} slot={tag ? slots.get(tag.name) : undefined} onOpen={(newTab) => props.onOpenSession(s, newTab)} onMark={(change) => props.onMarkSession(s, change)} />;
  };
  let day = "";
  const dates = normal.flatMap((s) => {
    const date = dateGroup(Date.parse(s.updatedAt ?? "") || 0, Date.now()).label;
    const heading = day !== date ? <SectionHeading key={`date-${date}`} count={normal.filter((x) => dateGroup(Date.parse(x.updatedAt ?? "") || 0, Date.now()).label === date).length}>{date}</SectionHeading> : null;
    day = date;
    return [heading, row(s)];
  });
  return <>
    <div className={`backdrop${props.open ? " is-open" : ""}`} onClick={props.onClose} aria-hidden="true" />
    <aside ref={aside} className={`sidebar unified-sidebar${props.open ? " is-open" : ""}`} aria-label="Sessions" {...(props.open ? { role: "dialog", "aria-modal": true } : {})} onKeyDown={(e) => { if (e.key === "Escape" && selection.on) { e.preventDefault(); e.stopPropagation(); leaveSelection(); return; } if (props.open && e.key === "Escape") { props.onClose(); return; } trapTab(e); }} onFocus={() => setFocus(true)} onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setFocus(false); }} onPointerDown={() => setPointerDown(true)} onPointerUp={() => setPointerDown(false)} onPointerLeave={() => setPointerDown(false)}>
    <div className="sidebar-head unified-head">
      <Select label="Session navigation view" value="recent" onChange={(view) => props.onProjects(view as "recent" | "projects" | "team")} options={[{ value: "recent", label: "Recent" }, { value: "projects", label: "Projects" }, { value: "team", label: "Team" }]} />
      <button type="button" className="icon-btn sidebar-compose" aria-label="New chat" aria-keyshortcuts="Control+N Meta+N" title={`New chat (${shortcutHint("new")})`} onClick={props.onNewChat} disabled={props.newChatDisabled !== null}><IconPlus size={16} /></button>
      <button type="button" className="icon-btn sidebar-collapse" aria-label="Collapse sidebar" title="Collapse sidebar" onClick={props.onCollapse}><IconSidebar size={16} /></button>
      <button type="button" className="icon-btn drawer-close" aria-label="Close menu" onClick={props.onClose}><IconX size={16} /></button>
    </div>
    {props.tabs}
    {props.newChatDisabled ? <p className="sidebar-note">{props.newChatDisabled}</p> : null}
    <div className="sessions">
      <div className="sessions-head">{selection.on ? <div className="selection-bar" role="group" aria-label="Selected sessions">
        <span className="selection-count">{selection.ids.size} selected</span>
        {([["Settle", { settled: true }], ["Archive", { archived: true }], ["Pin", { pinned: true }], ["Snooze an hour", { snoozedUntil: Date.now() + 3_600_000 }]] as const).map(([label, change]) => <button type="button" key={label} className="btn btn-small" disabled={selection.ids.size === 0} onClick={() => { props.onMarkMany([...selection.ids], change); leaveSelection(); }}>{label}</button>)}
        <button type="button" className="btn btn-small btn-ghost" onClick={leaveSelection}>Done</button>
      </div> : <div className="search-field">
        <IconSearch size={14} />
        <input type="search" aria-label="Search sessions" placeholder="Search sessions" value={props.query} onChange={(e) => props.onQuery(e.target.value)}
        onKeyDown={(e) => { if (e.key === "Escape" && props.query) { e.preventDefault(); e.stopPropagation(); props.onQuery(""); } if (e.key === "Enter" && props.query.trim().length >= 2) { e.preventDefault(); props.onSearchAll?.(props.query.trim()); } }} />
        <button type="button" className="icon-btn" aria-label="Select sessions" title="Select sessions" onClick={() => enterSelection()}><IconCheckSquare size={14} /></button>
      </div>}</div>
      <div className="unified-filters" role="group" aria-label="Harness filter">
        <Select label="Harness filter" value={filter ?? ""} onChange={(next) => { setFilter(next === "" ? null : next); setLimit(RECENT_PAGE); }} options={[{ value: "", label: "All harnesses" }, ...props.harnesses.filter((h) => props.overview.sessions.some((s) => s.harnessId === h.id)).map((h) => ({ value: h.id, label: h.displayName }))]} />
        {filter ? <button type="button" className="icon-btn" aria-label="Show every harness" title="Show every harness" onClick={() => setFilter(null)}><IconX size={12} /></button> : null}
        {(showArchived || showSettled || showSnoozed) ? <button type="button" className="unified-show-hidden" title="Hide snoozed, settled, and archived sessions" onClick={() => { setShowArchived(false); setShowSettled(false); setShowSnoozed(false); }}>Hide inactive</button> : null}
      </div>
      {filter ? <div className="search-scope"><span>Across every project</span><button className="search-scope-back" type="button" onClick={() => setFilter(null)}>All harnesses</button></div> : null}
      {props.sessionsError ? <p className="sidebar-note is-warning">{props.sessionsError}</p> : null}
      <ul ref={list} className="session-list unified-session-list" aria-busy={props.sessionsLoading} aria-label="Sessions across harnesses" onKeyDown={onKeys}>
        <ActiveWash />
        {sections.needs.length ? <SectionHeading count={sections.needs.length} icon={<IconWarning size={13} />}>Needs you</SectionHeading> : null}{sections.needs.map((s) => row(s, "needs"))}
        {sections.working.length ? <li className="unified-working-section"><button className="unified-section-toggle" type="button" aria-expanded={workingOpen} aria-label={`Working, ${sections.working.length} sessions`} onClick={() => { setWorkingOpen(!workingOpen); save("workingOpen", !workingOpen); }}><WorkingRing colored={false} still /><span>Working</span><span className="unified-section-count">{sections.working.length}</span><IconChevronDown size={12} className="fold-chevron group-chevron" /></button>{workingOpen ? sections.working.map((s) => row(s, "working")) : null}</li> : null}
        {sections.pinned.length ? <SectionHeading count={sections.pinned.length} icon={<IconPin size={13} />}>Pinned</SectionHeading> : null}{sections.pinned.map((s) => row(s))}
        {dates}
        {!props.sessionsLoading && shown.length === 0 ? <li className="sidebar-note">{props.query ? "No matching sessions" : "No sessions yet. Start one on the right."}</li> : null}
        {order.length > limit ? <li><button type="button" className="show-more" onClick={() => setLimit((n) => n + SHOW_MORE)}>Show {Math.min(SHOW_MORE, order.length - limit)} more <IconChevronDown size={12} /></button></li> : null}
        {!older && props.overview.sessions.length > sessions.length ? <li><button type="button" className="show-more" onClick={() => setOlder(true)}>Include older sessions <IconChevronDown size={12} /></button></li> : null}
        <li className="list-tray" role="presentation" aria-hidden="true" />
      </ul>
      {(!showArchived || !showSettled || !showSnoozed) && props.overview.sessions.some((s) => s.snoozedUntil || s.settled || s.archived) ? <div className="list-toggles unified-hidden-toggle">
        <button type="button" className="show-more" onClick={() => { setShowSnoozed(true); setShowSettled(true); setShowArchived(true); }}><IconClock size={13} /> Show inactive sessions</button>
      </div> : null}
    </div>
    <button type="button" className="new-chat drawer-new-chat" onClick={props.onNewChat} disabled={props.newChatDisabled !== null} aria-label="New chat in folder"><IconPlus size={15} /> New chat</button>
    <div className="sidebar-footer">{props.footer}{props.themeMenu}<button type="button" className="icon-btn sidebar-settings" aria-label="Settings" title="Settings" onClick={props.onSettings}><IconSettings size={16} /></button></div>
    {props.resizer}
  </aside>
  </>;
}

export function UnifiedRecentSidebar({ props }: { props: SidebarProps }) {
  const [projects, setProjects] = useState(false);
  const [team, setTeam] = useState(false);
  const choose = (next: "recent" | "projects" | "team") => {
    if (next === "team") { setTeam(true); return; }
    setTeam(false); setProjects(next === "projects");
  };
  if (team) return <Sidebar {...props} neutralChrome harnessId="all" viewMode="team" onProjectsView={choose} onHarness={() => undefined} />;
  return <>
    {projects ? null : <UnifiedList {...props} onProjects={choose} />}
    {projects ? <Sidebar {...props} neutralChrome harnessId="all" viewMode="projects" onProjectsView={choose} onHarness={() => undefined} /> : null}
  </>;
}
