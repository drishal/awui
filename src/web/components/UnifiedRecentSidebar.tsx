// The unified sidebar: one inbox of the sessions a person works in here, across every harness, read the way
// a coding app's thread list reads (T3 Code, Codex). Old sessions found on disk are not listed: Search
// sessions (Ctrl+Shift+H) browses those, and a session joins the inbox once someone runs a turn in it
// (the server's `inbox` mark), leaving it when settled. Rows are the classic SessionRow with the harness's
// own logo in the leading column, so they keep every native open/resume/reclaim action and row menu.
// Team opens the classic list's Team page; nothing here keeps a second session store.
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import type { ProjectSession } from "../../shared/protocol.js";
import { Sidebar, SessionRow, ActiveWash, SectionList, useListKeys, type SidebarProps } from "./Sidebar.js";
import { heldPlaces, inboxByProject, inboxPlaces, inboxSections, stableOrder, useInboxGrouped, useUnifiedNavigation, type InboxPlace } from "../unified-navigation.js";
import { isWorking as statusWorking } from "../session-groups.js";
import { projectTag, SHOW_MORE } from "../recent-view.js";
import { IconAgents, IconCheck, IconCheckSquare, IconClock, IconDot, IconMore, IconPin, IconPlus, IconRefresh, IconSearch, IconSettings, IconSidebar, IconWarning, IconX } from "../icons.js";
import { WorkingRing } from "./WorkingRing.js";
import { shortcutHint } from "../shortcuts.js";
import { projectSlots } from "../project-badge.js";
import { ProjectBadge } from "./ProjectBadge.js";
import { load, save } from "../storage.js";
import { useSelectionMode, enterSelection, leaveSelection, setSelectionOrder } from "../selection-mode.js";
import { useFocusTrap } from "../focus-trap.js";
import { batchEntry } from "../batch-arrival.js";
import { useMenuKeys } from "../menu-focus.js";
import { useDismiss, useLeave, useNow } from "../hooks.js";
import { glide, tokenMs, type Box } from "../morph.js";

/** How many settled sessions the fold draws before it offers more: the rest are a browse away. */
const SETTLED_PAGE = 12;

/** A row's travel between categories when the open token cannot be read: --dur-open's own 0.38s. */
const ROW_MOVE_MS = 380;

/** A nav row at the panel's top: an icon, its words, and its key on hover (the Codex and Claude sidebars' recipe). */
function NavRow({ icon, label, hint, keys, onClick, disabled = false }: { icon: React.ReactNode; label: string; hint?: string; keys?: string; onClick: () => void; disabled?: boolean }) {
  return (
    <button type="button" className="unified-nav-row" onClick={onClick} disabled={disabled} {...(keys ? { "aria-keyshortcuts": keys } : {})}>
      <span className="unified-nav-icon" aria-hidden="true">{icon}</span>
      <span className="unified-nav-label">{label}</span>
      {hint ? <kbd className="unified-nav-hint" aria-hidden="true">{hint}</kbd> : null}
    </button>
  );
}

/** The inbox's view choices: grouping, bulk selection, a refresh, and the way back to the classic sidebar. */
function InboxOptions({ grouped, onGrouped, onSelect, onRefresh }: { grouped: boolean; onGrouped: (next: boolean) => void; onSelect: () => void; onRefresh: () => void }) {
  const root = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLUListElement>(null);
  const [at, setAt] = useState<DOMRect | null>(null);
  const shown = useRef<DOMRect | null>(null);
  if (at) shown.current = at;
  const leave = useLeave(at !== null);
  const [, setUnified] = useUnifiedNavigation();
  useDismiss(root, at !== null, () => setAt(null));
  const keys = useMenuKeys(menu, { open: at !== null, close: () => setAt(null), opener: button });
  const run = (action: () => void) => {
    setAt(null);
    button.current?.focus();
    action();
  };
  const place = shown.current;
  return (
    <span className="inbox-options" ref={root}>
      <button
        ref={button}
        type="button"
        className="icon-btn inbox-options-btn"
        aria-label="Session list options"
        title="Session list options"
        aria-haspopup="menu"
        aria-expanded={at !== null}
        onClick={() => setAt(at ? null : (button.current?.getBoundingClientRect() ?? null))}
      >
        <IconMore size={14} />
      </button>
      {leave.render && place ? (
        <>
          {at ? <div className="menu-backdrop" onClick={() => setAt(null)} aria-hidden="true" /> : null}
          <ul
            ref={menu}
            className={`menu-list view-menu inbox-menu${leave.leaving ? " is-leaving" : ""}`}
            role="menu"
            aria-label="Session list options"
            style={{ top: place.bottom + 4, right: Math.max(8, window.innerWidth - place.right), left: "auto" }}
            onKeyDown={keys.onKeyDown}
          >
            <li role="none">
              <button type="button" role="menuitemcheckbox" aria-checked={grouped} onClick={() => run(() => onGrouped(!grouped))}>
                <span>Group by project</span>
                {grouped ? <IconCheck size={13} /> : <span className="view-menu-check" aria-hidden="true" />}
              </button>
            </li>
            <li role="none">
              <button type="button" role="menuitem" onClick={() => run(onSelect)}>
                <span>Select sessions</span>
                <IconCheckSquare size={13} />
              </button>
            </li>
            <li role="none">
              <button type="button" role="menuitem" onClick={() => run(onRefresh)}>
                <span>Refresh</span>
                <IconRefresh size={13} />
              </button>
            </li>
            <li role="separator" />
            <li role="none">
              <button type="button" role="menuitem" onClick={() => run(() => setUnified(false))}>
                <span>Classic sidebar</span>
                <IconSidebar size={13} />
              </button>
            </li>
          </ul>
        </>
      ) : null}
    </span>
  );
}

function Inbox(props: SidebarProps & { onTeam: (() => void) | null }) {
  const [grouped, setGrouped] = useInboxGrouped();
  const [batching, setBatching] = useState(false);
  const toggleGrouped = (next: boolean) => {
    setGrouped(next);
    setBatching(next);
  };
  useEffect(() => {
    if (!batching) return;
    const timer = window.setTimeout(() => setBatching(false), 4 * 20 + 180);
    return () => window.clearTimeout(timer);
  }, [batching]);
  const [doneOpen, setDoneOpen] = useState(() => load<boolean>("inboxDoneOpen", false));
  const [snoozedOpen, setSnoozedOpen] = useState(() => load<boolean>("inboxSnoozedOpen", false));
  // The attention lists fold like the project folders: open until the person closes them, then they stay closed.
  const [pinnedOpen, setPinnedOpen] = useState(() => load<boolean>("inboxPinnedOpen", true));
  const [needsOpen, setNeedsOpen] = useState(() => load<boolean>("inboxNeedsOpen", true));
  const [workingOpen, setWorkingOpen] = useState(() => load<boolean>("inboxWorkingOpen", true));
  const [idleOpen, setIdleOpen] = useState(() => load<boolean>("inboxIdleOpen", true));
  const [folded, setFolded] = useState<ReadonlySet<string>>(() => new Set(load<string[]>("inboxFolded", [])));
  const [settledLimit, setSettledLimit] = useState(SETTLED_PAGE);
  const [hold, setHold] = useState({ focus: false, pointer: false });
  const [laid, setLaid] = useState<{ ids: string[]; places: Map<string, InboxPlace> }>({ ids: [], places: new Map() });
  const now = useNow(true, 60_000);
  const selection = useSelectionMode();
  const list = useRef<HTMLUListElement>(null);
  const aside = useRef<HTMLElement>(null);
  const onKeys = useListKeys(list);
  // Where each row was drawn last. A row that changes category is a new node under a new head, so nothing about
  // it says where it came from: the boxes do, and a row that moved glides from the one it had, on the same
  // spring and clock a fold opens on.
  const drawn = useRef(new Map<string, Box>());
  const seen = useRef({ scrollTop: 0, width: 0, top: 0, left: 0 });
  useLayoutEffect(() => {
    const root = list.current;
    if (!root) return;
    const before = drawn.current;
    const next = new Map<string, Box>();
    const frame = root.getBoundingClientRect();
    // A list that scrolled, moved, was dragged wider, or is mid-fold is already travelling: its rows must not
    // be sent somewhere else on top of that, and a box read in the middle of one is no place to start from.
    const steady =
      root.scrollTop === seen.current.scrollTop &&
      root.clientWidth === seen.current.width &&
      frame.top === seen.current.top &&
      frame.left === seen.current.left &&
      !document.body.classList.contains("is-resizing") &&
      !Array.from(root.querySelectorAll(".collapse")).some((body) => body.getAnimations().some((a) => a.playState === "running"));
    seen.current = { scrollTop: root.scrollTop, width: root.clientWidth, top: frame.top, left: frame.left };
    const duration = tokenMs(document.documentElement, "--dur-open", ROW_MOVE_MS);
    for (const el of root.querySelectorAll<HTMLElement>(".session-item > .session[data-session-id]")) {
      const id = el.dataset.sessionId;
      if (!id) continue;
      // The row's place as laid out, transforms aside: an entry lift or a glide of its own is not where it is
      // going, and reading them as a box is how a move of four pixels came out of nothing.
      let top = 0;
      let left = 0;
      let at: HTMLElement | null = el;
      for (; at && at !== root; at = at.offsetParent as HTMLElement | null) {
        top += at.offsetTop;
        left += at.offsetLeft;
      }
      // A row whose offset parents do not lead back to the list is not laid out under it: nothing to place.
      if (at !== root) continue;
      const box: Box = { top: frame.top + root.clientTop - root.scrollTop + top, left: frame.left + root.clientLeft + left, width: el.offsetWidth, height: el.offsetHeight };
      // A row still travelling keeps the glide it has: a second one would restart it from where it is not.
      if (el.getAnimations().some((a) => a.id === "morph:inbox-row" && a.playState === "running")) continue;
      const from = before.get(id);
      next.set(id, box);
      // A row whose menu is open stays where it is: the menu is placed from the row's box, and a row
      // travelling under the pointer moves the item they are reaching for.
      if (!steady || !from || el.closest(".session-item")?.classList.contains("is-menu-open")) continue;
      if (Math.abs(from.top - box.top) < 1 && Math.abs(from.left - box.left) < 1) continue;
      // Nobody sees a row travel from below the list's edge to below it, and each glide costs a style pass at both ends.
      if (![from, box].some((b) => b.top < frame.bottom && b.top + b.height > frame.top)) continue;
      // `is-gliding` (unified-navigation.css) holds the row at full strength where it was: drawn again under a
      // new head, its entry fade and lift would hide the first frames of the move it is in the middle of.
      el.classList.add("is-gliding");
      if (!glide(from, el, { duration, spring: true, id: "morph:inbox-row", while: "is-gliding" })) el.classList.remove("is-gliding");
    }
    drawn.current = steady ? next : new Map();
  });
  // Drawer mode, as the classic panel's: Escape closes from anywhere (focus may still be on the menu button that
  // opened it), unless an open popover inside the drawer takes that Escape first.
  useDismiss(aside, props.open, () => {
    if (!aside.current?.querySelector('[aria-haspopup][aria-expanded="true"]')) props.onClose();
  }, { escape: true, outside: false });
  const trapTab = useFocusTrap(aside, props.open);
  useEffect(() => {
    if (!props.open) return;
    const opener = document.activeElement as HTMLElement | null;
    // The first control that is drawn: the head's collapse button is hidden in the drawer, and focusing it would
    // leave the focus outside, where the drawer's Escape never hears it.
    [...(aside.current?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? [])].find((b) => b.offsetParent !== null)?.focus();
    return () => { (document.querySelector<HTMLElement>(".drawer-open") ?? opener)?.focus(); };
  }, [props.open]);

  const active = (s: ProjectSession) => s.id === props.activeSessionId || (s.liveChatId !== undefined && s.liveChatId === props.activeChatId);
  // The open chat's status is the freshest word on it; the overview may lag a delta behind.
  const working = (s: ProjectSession) => statusWorking(active(s) ? props.activeStatus : s.status);
  const sections = useMemo(
    () => inboxSections(props.overview.sessions, { working, now }),
    [props.overview.sessions, props.activeSessionId, props.activeChatId, props.activeStatus, now],
  );
  // Rows hold still under a pointer or the keyboard: a status change must not move the row being clicked, nor
  // carry it into another section. The person's own marks (pin, settle, snooze, archive) are deliberate, so a
  // change in them reorders and moves sections at once.
  const places = useMemo(() => inboxPlaces(sections), [sections]);
  const ranked = places.map((p) => p.id);
  // Both the order and the place matter: a row can start running without changing its position in the list, and
  // it must still move to its section.
  const lay = places.map((p) => `${p.id}\0${p.place}`).join("\0");
  const marks = useMemo(
    () =>
      props.overview.sessions
        .filter((s) => s.pinned || s.settled || s.snoozedUntil || s.archived)
        .map((s) => `${s.id}:${s.pinned ? 1 : 0}${s.settled ? 1 : 0}${s.snoozedUntil ?? 0}${s.archived ? 1 : 0}`)
        .join("\0"),
    [props.overview.sessions],
  );
  const placedMarks = useRef(marks);
  useEffect(() => {
    const deliberate = placedMarks.current !== marks;
    placedMarks.current = marks;
    const holding = !deliberate && (hold.focus || hold.pointer);
    setLaid((previous) => {
      const still = holding && previous.ids.length > 0;
      return {
        ids: stableOrder(previous.ids.filter((id) => ranked.includes(id)), ranked, still),
        places: heldPlaces(previous.places, places, still),
      };
    });
  }, [lay, marks, hold.focus, hold.pointer]);
  const byId = new Map(props.overview.sessions.map((s) => [s.id, s]));
  const rows = laid.ids.flatMap((id) => {
    const s = byId.get(id);
    return s ? [s] : [];
  });
  /** The rows the list draws in one place, in the order it holds them. */
  const inPlace = (place: InboxPlace) =>
    laid.ids.flatMap((id) => {
      const s = byId.get(id);
      return s && laid.places.get(id) === place ? [s] : [];
    });
  // The categories, in the order a person reads them: what is kept, what wants an answer, what runs, what finished
  // and what rests. The names are the All-work board's, so the two surfaces agree.
  const pinnedRows = inPlace("pinned");
  const needsRows = inPlace("needs");
  const workingRows = inPlace("working");
  const idleRows = inPlace("idle");
  const doneRows = sections.done.slice(0, settledLimit);
  // The rest gets its head only when there is something to tell it apart from: alone, an "Idle" heading over every
  // row is one more line of chrome saying what the list already says.
  const separated = pinnedRows.length + needsRows.length + workingRows.length + sections.done.length > 0;
  useEffect(() => setSelectionOrder([...rows, ...doneRows, ...sections.snoozed].map((s) => s.id)), [[...rows, ...doneRows, ...sections.snoozed].map((s) => s.id).join("\0")]);

  const slots = useMemo(() => projectSlots(props.overview.workspaces.map((w) => w.name)), [props.overview.workspaces]);
  const harness = (s: ProjectSession) => props.harnesses.find((h) => h.id === s.harnessId);
  const row = (s: ProjectSession, above: ProjectSession | null, opts: { project?: boolean } = {}) => {
    const tag = opts.project === false ? null : projectTag(props.overview, s);
    return (
      <SessionRow
        key={s.id}
        s={s}
        now={now}
        active={active(s)}
        working={working(s)}
        harnessName={harness(s)?.displayName ?? s.harnessId}
        harnessLogo={harness(s) ?? s.harnessId}
        pinMark
        tag={tag}
        slot={tag ? slots.get(tag.name) : undefined}
        sameProject={above?.workspaceId === s.workspaceId}
        onOpen={props.onOpenSession}
        onMark={props.onMarkSession}
      />
    );
  };
  const fold = (open: boolean, store: string, set: (next: boolean) => void) => () => {
    set(!open);
    save(store, !open);
  };
  const toggleProject = (id: string) => {
    const next = new Set(folded);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setFolded(next);
    save("inboxFolded", [...next]);
  };
  const count = rows.length;
  const projects = grouped ? inboxByProject(rows) : [];
  const newChatHint = shortcutHint("new");
  const browseHint = shortcutHint("history-search");

  return (
    <>
      <div className={`backdrop${props.open ? " is-open" : ""}`} onClick={props.onClose} aria-hidden="true" />
      <aside
        ref={aside}
        className={`sidebar unified-sidebar${props.open ? " is-open" : ""}`}
        aria-label="Sessions"
        {...(props.open ? { role: "dialog", "aria-modal": true } : {})}
        onKeyDown={(e) => {
          if (e.key === "Escape" && selection.on) {
            e.preventDefault();
            e.stopPropagation();
            leaveSelection();
            return;
          }
          trapTab(e);
        }}
        onFocus={() => setHold((h) => (h.focus ? h : { ...h, focus: true }))}
        onBlur={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setHold((h) => ({ ...h, focus: false }));
        }}
        onPointerDown={() => setHold((h) => ({ ...h, pointer: true }))}
        onPointerUp={() => setHold((h) => ({ ...h, pointer: false }))}
        onPointerLeave={() => setHold((h) => ({ ...h, pointer: false }))}
      >
        <div className="sidebar-head unified-head">
          <span className="unified-wordmark">awui</span>
          <button type="button" className="icon-btn sidebar-collapse" aria-label="Collapse sidebar" title="Collapse sidebar" onClick={props.onCollapse}>
            <IconSidebar size={16} />
          </button>
          <button type="button" className="icon-btn drawer-close" aria-label="Close menu" onClick={props.onClose}>
            <IconX size={16} />
          </button>
        </div>
        <nav className="unified-nav" aria-label="Sidebar">
          <NavRow icon={<IconPlus size={16} />} label="New chat" hint={newChatHint} keys="Control+N Meta+N" onClick={props.onNewChat} disabled={props.newChatDisabled !== null} />
          <NavRow icon={<IconSearch size={16} />} label="Search sessions" hint={browseHint} keys="Control+Shift+H Meta+Shift+H" onClick={() => props.onSearchAll?.("")} />
          {props.onTeam ? <NavRow icon={<IconAgents size={16} />} label="Team" onClick={props.onTeam} /> : null}
        </nav>
        {props.tabs}
        {props.newChatDisabled ? <p className="sidebar-note">{props.newChatDisabled}</p> : null}
        <div className="sessions">
          {selection.on ? (
            <div className="selection-bar" role="group" aria-label="Selected sessions">
              <span className="selection-count">{selection.ids.size} selected</span>
              {(
                [
                  ["Settle", { settled: true }],
                  ["Archive", { archived: true }],
                  ["Pin", { pinned: true }],
                  ["Snooze an hour", { snoozedUntil: Date.now() + 3_600_000 }],
                ] as const
              ).map(([label, change]) => (
                <button
                  type="button"
                  key={label}
                  className="btn btn-small"
                  disabled={selection.ids.size === 0}
                  onClick={() => {
                    props.onMarkMany([...selection.ids], change);
                    leaveSelection();
                  }}
                >
                  {label}
                </button>
              ))}
              <button type="button" className="btn btn-small btn-ghost" onClick={leaveSelection}>
                Done
              </button>
            </div>
          ) : (
            <div className="inbox-head">
              <h2 className="inbox-title">
                Sessions
                {count > 0 ? <span className="inbox-count">{count}</span> : null}
              </h2>
              <InboxOptions grouped={grouped} onGrouped={toggleGrouped} onSelect={() => enterSelection()} onRefresh={props.onRefresh} />
            </div>
          )}
          {props.sessionsError ? <p className="sidebar-note is-warning">{props.sessionsError}</p> : null}
          <ul ref={list} className="session-list unified-session-list" aria-busy={props.sessionsLoading} aria-label="Sessions across harnesses" onKeyDown={onKeys}>
            <ActiveWash />
            {grouped
              ? projects.map((group) => {
                  const ws = props.overview.workspaces.find((w) => w.id === group.workspaceId);
                  const name = ws?.name ?? "Project";
                  return (
                    <SectionList
                      key={group.workspaceId}
                      className="inbox-project"
                      testId={`inbox-project-${group.workspaceId}`}
                      icon={<ProjectBadge id={group.workspaceId} name={name} size={14} slot={slots.get(name)} />}
                      title={name}
                      style={batching ? { "--batch-delay": `${batchEntry(projects.indexOf(group), true, false)}ms` } as React.CSSProperties : undefined}
                      sessions={group.sessions}
                      open={!folded.has(group.workspaceId)}
                      onToggle={() => toggleProject(group.workspaceId)}
                      showHarness={false}
                      row={(s, above) => row(s, above, { project: false })}
                    />
                  );
                })
              : (
                  <>
                    {pinnedRows.length > 0 ? (
                      <SectionList className="pinned-group" testId="inbox-pinned" icon={<IconPin size={14} />} title="Pinned" sessions={pinnedRows} showHarness={false} open={pinnedOpen} onToggle={fold(pinnedOpen, "inboxPinnedOpen", setPinnedOpen)} row={(s, above) => row(s, above)} />
                    ) : null}
                    {needsRows.length > 0 ? (
                      <SectionList className="needs-group" testId="inbox-needs" icon={<IconWarning size={14} />} title="Needs you" sessions={needsRows} showHarness={false} open={needsOpen} onToggle={fold(needsOpen, "inboxNeedsOpen", setNeedsOpen)} row={(s, above) => row(s, above)} />
                    ) : null}
                    {workingRows.length > 0 ? (
                      <SectionList className="working-group" testId="inbox-working" icon={<WorkingRing colored={false} still />} title="Working" sessions={workingRows} showHarness={false} open={workingOpen} onToggle={fold(workingOpen, "inboxWorkingOpen", setWorkingOpen)} row={(s, above) => row(s, above)} />
                    ) : null}
                    {sections.done.length > 0 ? (
                      <SectionList className="inbox-done" testId="inbox-done" icon={<IconCheck size={14} />} title="Done" sessions={doneRows} showHarness={false} open={doneOpen} onToggle={fold(doneOpen, "inboxDoneOpen", setDoneOpen)} row={(s, above) => row(s, above)} />
                    ) : null}
                    {doneOpen && sections.done.length > settledLimit ? (
                      <li>
                        <button type="button" className="show-more" onClick={() => setSettledLimit((n) => n + SHOW_MORE)}>
                          Show {Math.min(SHOW_MORE, sections.done.length - settledLimit)} more done
                        </button>
                      </li>
                    ) : null}
                    {idleRows.length > 0 && separated ? (
                      <SectionList className="inbox-idle" testId="inbox-idle" icon={<IconDot size={14} />} title="Idle" sessions={idleRows} showHarness={false} open={idleOpen} onToggle={fold(idleOpen, "inboxIdleOpen", setIdleOpen)} row={(s, above) => row(s, above)} />
                    ) : (
                      idleRows.map((s, i) => row(s, idleRows[i - 1] ?? null))
                    )}
                  </>
                )}
            {!props.sessionsLoading && count === 0 ? (
              <li className="inbox-empty">
                <span className="inbox-empty-title">No active sessions</span>
                <span className="inbox-empty-text">
                  Start a chat, or open an older one with <button type="button" className="inbox-empty-link" onClick={() => props.onSearchAll?.("")}>Search sessions</button>
                  {browseHint ? <> ({browseHint})</> : null}. A session stays here while you work in it, until you settle it.
                </span>
              </li>
            ) : null}
            {sections.snoozed.length > 0 ? (
              <SectionList
                className="inbox-fold is-snoozed"
                testId="inbox-snoozed"
                icon={<IconClock size={13} />}
                title="Snoozed"
                sessions={sections.snoozed}
                open={snoozedOpen}
                onToggle={fold(snoozedOpen, "inboxSnoozedOpen", setSnoozedOpen)}
                showHarness={false}
                row={(s, above) => row(s, above)}
              />
            ) : null}
            <li className="list-tray" role="presentation" aria-hidden="true" />
          </ul>
        </div>
        <div className="sidebar-footer">
          {props.footer}
          {props.themeMenu}
          <button type="button" className="icon-btn sidebar-settings" aria-label="Settings" title="Settings" onClick={props.onSettings}>
            <IconSettings size={16} />
          </button>
        </div>
        {props.resizer}
      </aside>
    </>
  );
}

export const UnifiedRecentSidebar = memo(function UnifiedRecentSidebar({ props }: { props: SidebarProps }) {
  const [team, setTeam] = useState(false);
  // Team is the Awui harness's list of bots and rooms: offered where that harness runs, or a bot's thread exists.
  const teamAvailable = props.harnesses.some((h) => h.id === "awui") || props.overview.sessions.some((s) => s.bot !== undefined);
  if (team && teamAvailable) return <Sidebar {...props} neutralChrome harnessId="all" viewMode="team" onProjectsView={(view) => setTeam(view === "team")} onHarness={() => undefined} />;
  return <Inbox {...props} onTeam={teamAvailable ? () => setTeam(true) : null} />;
});
