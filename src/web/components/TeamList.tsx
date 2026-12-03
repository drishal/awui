// The sidebar's Team mode: bots with their threads from every harness, then the rooms. Only the Awui scope
// draws it (sidebar-view.ts says what a scope shows). A bot's card names what the harness itself reports — the
// mark, the model, the thinking level, the capability words, the spend — and its threads are the ordinary
// session rows: the same classes, the same mark column, the agent's own status under the title. Opening a
// thread is the sidebar's own open path, with the scope switched to the thread's harness first. The card's one
// action starts a task as that bot: it hands the profile's id back to the app, which owns scopes and projects.
import { useEffect, useRef } from "react";
import type { BotProfile, HarnessStatus, ProjectSession, RoomSummary, Routine, PinnedPageView } from "../../shared/protocol.js";
import { IconAgents, IconChevronDown, IconPlus } from "../icons.js";
import { harnessColor } from "../harness-colors.js";
import { isModKey } from "../shortcuts.js";
import { plainTitle } from "../plain-title.js";
import { rowState, rowSubline } from "../session-state.js";
import { shortAgo } from "../turns.js";
import { buildTeam, shortModel, TEAM_EMPTY_WORDS, threadSpend, type TeamBot, type TeamThread } from "../team.js";
import { HarnessMark } from "./HarnessMark.js";
import { RoomList } from "./RoomList.js";
import { WorkingRing } from "./WorkingRing.js";
import { TeamPageList } from "./TeamPageList.js";
import { usePinnedPages } from "../pinned-pages.js";
import type { PageOwner } from "../../shared/protocol.js";


export function TeamList({
  bots,
  sessions,
  harnesses,
  rooms,
  /** The routines, null until the list arrives; a bot's routines list under it. */
  routines,
  roomsLoading,
  roomsError,
  activeRoomId,
  isActive,
  isWorking,
  onOpenThread,
  onOpenRoom,
  onNewRoom,
  onRefreshRooms,
  onNewBot,
  onStarterTeam,
  onStartTask,
  focusBot,
  onOpenPage,
  roomOnOpenPage,
  onOpenAwuiSettings,
}: {
  /** The profiles, null until the list arrives. */
  bots: BotProfile[] | null;
  /** Every harness's sessions: a bot's threads are not narrowed to the scope that draws this list. */
  sessions: readonly ProjectSession[];
  harnesses: HarnessStatus[];
  rooms: RoomSummary[] | null;
  routines: Routine[] | null;
  roomsLoading: boolean;
  roomsError: string | null;
  activeRoomId: string | null;
  isActive: (s: ProjectSession) => boolean;
  isWorking: (s: ProjectSession) => boolean;
  onOpenThread: (s: ProjectSession, newTab: boolean) => void;
  onOpenRoom: (roomId: string) => void;
  onNewRoom: () => void;
  onRefreshRooms: () => void;
  onNewBot: () => void;
  /** The empty state's one-step template: the dialog that makes a chief, its specialists, and their room. */
  onStarterTeam: () => void;
  /** Start a task as this bot, on the bot's own harness (the deleted group has no profile to start). */
  onStartTask: (botId: string) => void;
  /** The card to bring into view — what a bot thread's mark lands on — with the moment it was asked for. */
  focusBot: { id: string; at: number } | null;
  /** Open Settings at the Awui section, for the empty state's no-model note. Absent hides the button. */
  onOpenPage: (page: PinnedPageView) => void;
  roomOnOpenPage?: (page: PinnedPageView) => void;
  onOpenAwuiSettings?: () => void;
}) {
  const team = buildTeam({ bots, sessions, rooms: rooms ?? [], harnesses, routines: routines ?? [] });
  const awui = harnesses.find((h) => h.id === "awui") ?? null;
  // The starter team's chief runs on the Awui harness: when it is missing or unusable, a bot team
  // cannot start here, and the empty state says so with the way to fix it.
  const awuiUnusable = bots !== null && team.bots.length === 0 && (awui === null || !awui.available);
  return (
    <ul className="session-list team-list" aria-label="Team">
      <li className="project-group section-group is-open team-bots-group" data-testid="team-bots-group">
        <div className="project-head" role="group" aria-label="Bots">
          <span className="project-toggle team-group-head">
            <IconChevronDown size={12} className="fold-chevron group-chevron" />
            <IconAgents size={14} />
            <span className="project-name section-name">Bots</span>
            {team.bots.length > 0 ? <span className="group-count">{team.bots.length}</span> : null}
          </span>
          <span className="team-group-actions">
            <button type="button" className="icon-btn" aria-label="New bot" title="New bot" onClick={onNewBot}>
              <IconPlus size={14} />
            </button>
          </span>
        </div>
        <ul className="session-sublist" aria-label="Bots">
          {bots === null ? <li className="sidebar-note">Loading bots…</li> : null}
          {bots !== null && team.bots.length === 0 ? (
            <li className="team-empty" data-testid="team-empty">
              <p className="team-empty-words">{TEAM_EMPTY_WORDS}</p>
              {awuiUnusable ? (
                <p className="team-empty-words" data-testid="team-awui-note">
                  {awui === null
                    ? "The Awui harness is not installed, so no chief of staff can run here."
                    : `The Awui harness has no usable model here (${awui.reason ?? "unavailable"}), so no chief of staff can run.`}{" "}
                  Set it up in Settings → Awui.
                </p>
              ) : null}
              <span className="team-empty-actions">
                {awuiUnusable && onOpenAwuiSettings ? (
                  <button type="button" className="btn btn-small btn-ghost" onClick={onOpenAwuiSettings}>
                    Open Awui settings
                  </button>
                ) : null}
                <button type="button" className="btn btn-small btn-ghost" onClick={onStarterTeam}>
                  Set up a starter team
                </button>
                <button type="button" className="btn btn-small" onClick={onNewBot}>
                  New bot
                </button>
              </span>
            </li>
          ) : null}
          {team.bots.map((bot) => (
            <BotCard
              key={bot.id || "deleted"}
              bot={bot}
              isActive={isActive}
              isWorking={isWorking}
              onOpenThread={onOpenThread}
              onStartTask={onStartTask}
              focusAt={focusBot !== null && bot.id !== "" && focusBot.id === bot.id ? focusBot.at : null}
              onOpenPage={onOpenPage}
            />
          ))}
        </ul>
      </li>
      <RoomList rooms={rooms} activeRoomId={activeRoomId} loading={roomsLoading} error={roomsError} onOpen={onOpenRoom} onNew={onNewRoom} onRefresh={onRefreshRooms} pageSuffix={roomOnOpenPage ? (room) => <RoomPageRows id={room.id} onOpenPage={roomOnOpenPage} /> : undefined} />
    </ul>
  );
}

function BotCard({ bot, isActive, isWorking, onOpenThread, onStartTask, focusAt, onOpenPage }: {
  bot: TeamBot;
  isActive: (s: ProjectSession) => boolean;
  isWorking: (s: ProjectSession) => boolean;
  onOpenThread: (s: ProjectSession, newTab: boolean) => void;
  /** When this card was asked for (a bot thread's mark, the palette's Open Team): it comes into view then. */
  focusAt: number | null;
  /** Start a task as this bot: the card's one action, and nothing for the deleted group. */
  onStartTask: (botId: string) => void;
  onOpenPage: (page: PinnedPageView) => void;
}) {
  const ref = useRef<HTMLLIElement>(null);
  // The card is drawn after the switch, so this runs on the render that lands in Team: `nearest` keeps the
  // list where it is when the card is already on screen.
  useEffect(() => {
    if (focusAt !== null) ref.current?.scrollIntoView({ block: "nearest" });
  }, [focusAt]);
  return (
    <li
      ref={ref}
      className={`team-bot${bot.deleted ? " is-deleted" : ""}${focusAt !== null ? " is-focused" : ""}`}
      data-testid="team-bot"
      data-bot={bot.name}
      data-bot-id={bot.id || undefined}
    >
      <div className="team-bot-head">
        {bot.harness ? <HarnessMark harness={bot.harness} size={16} /> : null}
        <span className="team-bot-name">{bot.name}</span>
        {bot.role ? <span className="team-bot-role">{bot.role}</span> : null}
        <span className="team-bot-facts">
          {bot.model ? (
            <span className="team-bot-fact" title={`Model: ${bot.model}`}>
              {shortModel(bot.model)}
            </span>
          ) : null}
          {bot.thinkingLevel ? (
            <span className="team-bot-fact" title="Thinking level">
              {bot.thinkingLevel}
            </span>
          ) : null}
        </span>
        <span className="team-bot-spend" title="What this bot's threads moved and cost">
          {bot.spend}
        </span>
      </div>
      {bot.capability ? <p className="team-bot-words">{bot.capability}</p> : null}
      {/* The card's one action, under the words and on the threads' left edge: quiet until the pointer or the
          keyboard reaches it, so the card reads as a card first. A deleted profile has nothing to start. */}
      {bot.id ? (
        <button type="button" className="team-bot-start" aria-label={`Start a task with ${bot.name}`} onClick={() => onStartTask(bot.id)}>
          <IconPlus size={11} />
          Start a task
        </button>
      ) : null}
      {bot.threads.length > 0 ? (
        <ul className="session-sublist team-threads" aria-label={`${bot.name}'s threads`}>
          {bot.threads.map((thread) => (
            <ThreadRow key={thread.session.id} thread={thread} active={isActive(thread.session)} working={isWorking(thread.session)} onOpen={onOpenThread} />
          ))}
        </ul>
      ) : (
        <p className="team-bot-quiet">No threads yet</p>
      )}
      <BotPages key={bot.id} bot={bot} onOpenPage={onOpenPage} />
      {bot.routines.length > 0 ? (
        <ul className="session-sublist team-routines" aria-label={`${bot.name}'s routines`}>
          {bot.routines.map((routine) => (
            <li key={routine.id} className="team-bot-quiet" title={routine.lastRunDetail ?? `Next run ${routine.nextRunAt === null ? "none" : new Date(routine.nextRunAt).toLocaleString()}`}>
              {routine.name} · {routine.nextRunAt === null ? "no further run" : `next ${shortAgo(routine.nextRunAt)}`} · {routine.lastRunOutcome ?? "never ran"}
            </li>
          ))}
        </ul>
      ) : null}
    </li>
  );
}

function BotPages({ bot, onOpenPage }: { bot: TeamBot; onOpenPage: (page: PinnedPageView) => void }) {
  const { pages, error } = usePinnedPages(bot.deleted ? null : { kind: "bot", id: bot.id });
  return <TeamPageList pages={pages} error={error} onOpen={onOpenPage} />;
}

function RoomPageRows({ id, onOpenPage }: { id: string; onOpenPage: (page: PinnedPageView) => void }) {
  const owner: PageOwner = { kind: "room", id };
  const { pages, error } = usePinnedPages(owner);
  return <TeamPageList pages={pages} error={error} onOpen={onOpenPage} />;
}

/** An ordinary session row: the harness's mark in the mark column (a run's ring while it works), the title,
 *  then the harness and model it runs on and whatever the agent's own status line says. */
function ThreadRow({ thread, active, working, onOpen }: {
  thread: TeamThread;
  active: boolean;
  working: boolean;
  onOpen: (s: ProjectSession, newTab: boolean) => void;
}) {
  const s = thread.session;
  const state = rowState(s, { working, showHarness: false });
  // A thread's tag line is the harness and model above, so only the session's own fact rides beside it.
  // The thread's spend rides with them: its own window's tokens and dollars, then a separate Delegated
  // figure for the children its tasks started — never merged into the parent's tokens.
  const line = rowSubline(s, {});
  const sub = line && line.kind !== "tag" ? line : null;
  const spend = threadSpend(s.usage, s.delegated ?? null);
  const age = s.updatedAt ? shortAgo(Date.parse(s.updatedAt)) : "";
  const harnessName = thread.harnessName;
  // A bot's first prompt carries the hidden envelope and the harness named the session after it: the row shows
  // what the person wrote, and names the chat itself when that leaves nothing to read.
  const title = plainTitle(s.title) || "Bot chat";
  return (
    <li className="session-item team-thread">
      <button
        type="button"
        className={`session${active ? " is-active" : ""}${working ? " is-working" : ""}${state.unread ? " is-unread" : ""}`}
        aria-current={active ? "true" : undefined}
        title={sub ? `${title} · ${sub.text}` : title}
        onClick={(e) => onOpen(s, isModKey(e))}
      >
        {working ? <WorkingRing harnessId={s.harnessId} colored /> : <span className="harness-dot" style={harnessColor(s.harnessId)} role="img" aria-label={harnessName} title={harnessName} />}
        <span className="session-body has-sub">
          <span className="session-title-line">
            <span className="session-title">{title}</span>
            <span className="session-slot">
              {state.word ? (
                <span className={`session-state is-${state.word.tone}`}>{state.word.text}</span>
              ) : (
                <span className="session-time">{age}</span>
              )}
            </span>
          </span>
          <span className={`session-sub${sub?.kind === "agent" ? ` session-agent is-${sub.state}` : ""}`}>
            <span className="session-sub-name" title={spend ? `Thread spend: ${spend}` : undefined}>
              {harnessName}
              {thread.model ? ` · ${shortModel(thread.model)}` : ""}
              {spend ? ` · ${spend}` : ""}
            </span>
            {sub ? <span className="team-thread-status">{sub.text}</span> : null}
          </span>
        </span>
      </button>
    </li>
  );
}
