// The slim rail a collapsed sidebar leaves behind on a wide screen (≥ 1100 px): expand, new chat, search,
// and two counts that open what they count — the chats waiting on you, and the ones running. A narrower
// window keeps the full hide, where the chat header's expand button is the only way back. The rail reads the
// same overview the sidebar does and owns nothing: opening a row opens a chat, exactly as the list does.
import { memo, useMemo, useRef, useState } from "react";
import type { HarnessStatus, ProjectSession, SessionsOverview } from "../../shared/protocol.js";
import { HarnessMenu } from "./HarnessMenu.js";
import { sidebarSections } from "../session-groups.js";
import { plainTitle } from "../plain-title.js";
import { useMenuKeys } from "../menu-focus.js";
import { useNow } from "../hooks.js";
import { shortcutHint } from "../shortcuts.js";
import { IconGauge, IconPlus, IconSearch, IconSettings, IconSidebar, IconWarning } from "../icons.js";
import { HarnessMark } from "./HarnessMark.js";
import { useUnifiedNavigation } from "../unified-navigation.js";
import { WorkingRing } from "./WorkingRing.js";

type Peek = { kind: "needs" | "working"; at: DOMRect };

export const SidebarRail = memo(function SidebarRail({
  overview,
  harnesses,
  harnessId,
  onHarness,
  onExpand,
  onNewChat,
  onSearch,
  onBrowse,
  newChatLabel,
  onOpenSession,
  onUsage,
  onSettings,
  themeMenu,
}: {
  overview: SessionsOverview;
  /** The harnesses the list is scoped to, whose mark the rail leads with (opens the same harness menu). */
  harnesses: HarnessStatus[];
  harnessId: string | null;
  onHarness: (id: string) => void;
  onExpand: () => void;
  onNewChat: () => void;
  onSearch: () => void;
  /** The unified inbox's Search sessions (Browse sessions, Ctrl+Shift+H): the rail's search opens it there. */
  onBrowse?: () => void;
  /** The global action opens project choice; a direct project target names that project instead. */
  newChatLabel: string;
  onOpenSession: (s: ProjectSession) => void;
  /** The footer's Usage panel, and Settings: the rail's bottom cluster stands where the tray does. */
  onUsage: () => void;
  onSettings: () => void;
  /** The theme menu the footer draws (the same element: it places its own popover). */
  themeMenu?: React.ReactNode;
}) {
  const now = useNow(true, 60_000);
  const [unified] = useUnifiedNavigation();
  // The two lists the counts stand for: the same reader the sidebar uses, over the same scope.
  const { needs, working } = useMemo(
    () =>
      sidebarSections(overview, {
        currentId: null,
        query: "",
        harnessId: unified ? "all" : harnessId,
        showArchived: false,
        showSettled: false,
        showSnoozed: false,
        isActive: () => false,
        now,
      }),
    [overview, harnessId, now, unified],
  );
  const [peek, setPeek] = useState<Peek | null>(null);
  const list = useRef<HTMLUListElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  const keys = useMenuKeys(list, { open: peek !== null, close: () => setPeek(null), opener });
  const openPeek = (kind: Peek["kind"], button: HTMLElement | null) => {
    if (!button) return;
    opener.current = button;
    const box = button.getBoundingClientRect();
    setPeek({ kind, at: box });
  };
  const rows = peek?.kind === "needs" ? needs : peek?.kind === "working" ? working : [];
  const projects = useMemo(() => new Map(overview.workspaces.map((w) => [w.id, w.name])), [overview.workspaces]);
  return (
    <aside className="sidebar-rail" aria-label="Sidebar (collapsed)">
      {/* The unified inbox has no harness scope to show: the rail leads with the expand button, as its panel does. */}
      {unified ? null : <HarnessMenu
        variant="mark"
        label="Harness"
        menuLabel="Harness"
        currentId={harnessId}
        choices={harnesses.map((h) => ({ harness: h, blocked: h.available ? null : (h.reason ?? "Not available") }))}
        hint="Filters the list; new chats start with this agent."
        onPick={onHarness}
      />}
      <button type="button" className="icon-btn sidebar-expand" aria-label="Expand sidebar" title="Expand sidebar" onClick={onExpand}>
        <IconSidebar size={16} />
      </button>
      <button type="button" className="icon-btn" aria-label={newChatLabel} aria-keyshortcuts="Control+N Meta+N" title={`${newChatLabel} (${shortcutHint("new")})`} onClick={onNewChat}>
        <IconPlus size={16} />
      </button>
      {unified && onBrowse ? (
        <button type="button" className="icon-btn" aria-label="Search sessions" aria-keyshortcuts="Control+Shift+H Meta+Shift+H" title={`Search sessions (${shortcutHint("history-search")})`} onClick={onBrowse}>
          <IconSearch size={16} />
        </button>
      ) : (
        <button type="button" className="icon-btn" aria-label="Search and commands" aria-keyshortcuts="Control+K Meta+K" title={`Search and commands (${shortcutHint("palette")})`} onClick={onSearch}>
          <IconSearch size={16} />
        </button>
      )}
      <div className="rail-counts">
        {needs.length > 0 ? (
          <button type="button" className="icon-btn rail-btn" aria-label={`${needs.length} waiting on you`} aria-haspopup="menu" title={`${needs.length} waiting on you`} onClick={(e) => openPeek("needs", e.currentTarget)}>
            <IconWarning size={15} className="rail-warn" />
            <span className="rail-badge is-warn">{needs.length}</span>
          </button>
        ) : null}
        {working.length > 0 ? (
          <button type="button" className="icon-btn rail-btn" aria-label={`${working.length} running`} aria-haspopup="menu" title={`${working.length} running`} onClick={(e) => openPeek("working", e.currentTarget)}>
            <WorkingRing colored={false} />
            <span className="rail-badge is-working">{working.length}</span>
          </button>
        ) : null}
      </div>
      {peek ? (
        <>
          <div className="menu-backdrop" onClick={() => setPeek(null)} aria-hidden="true" />
          <ul
            ref={list}
            className="menu-list rail-peek"
            role="menu"
            aria-label={peek.kind === "needs" ? "Waiting on you" : "Running"}
            style={{ left: Math.round(peek.at.right + 8), top: Math.max(8, Math.min(peek.at.top - 6, window.innerHeight - 320)) }}
            onKeyDown={keys.onKeyDown}
          >
            {rows.length === 0 ? (
              <li className="sidebar-note">Nothing here now</li>
            ) : (
              rows.map((s) => (
                <li key={s.id} role="none">
                  <button
                    type="button"
                    role="menuitem"
                    title={s.title}
                    onClick={() => {
                      setPeek(null);
                      onOpenSession(s);
                    }}
                  >
                    {unified ? <HarnessMark harness={s.harnessId} size={12} /> : null}
                    <span className="rail-peek-title">{plainTitle(s.title)}</span>
                    <span className="rail-peek-project">{projects.get(s.workspaceId) ?? ""}</span>
                  </button>
                </li>
              ))
            )}
          </ul>
        </>
      ) : null}
      {/* The tray's own things, where the folded panel's footer would be: Usage, Theme, Settings stay one press away. */}
      <div className="rail-bottom">
        <button type="button" className="icon-btn" aria-label="Usage" title="Usage" onClick={onUsage}>
          <IconGauge size={16} />
        </button>
        {themeMenu}
        <button type="button" className="icon-btn" aria-label="Settings" title="Settings" onClick={onSettings}>
          <IconSettings size={16} />
        </button>
      </div>
    </aside>
  );
});
