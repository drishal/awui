// The agent dashboard's decisions, kept pure: which column a session or a room belongs to
// (Needs you, Working, Done), which cards a filter leaves (one project, one bot, one
// pull-request state), and which delegated children nest under their parent's card.
// The Dashboard component only draws what this answers. Everything it reads is already
// metadata (the sidebar's overview, the sessions' status lines, the rooms' summaries, the
// bot profiles, the GitHub lookup awui makes on request): no transcript reaches it from here.
import type { BotProfile, ProjectSession, RoomSummary, SessionsOverview, WorkspaceInfo } from "../shared/protocol.js";
import { plainTitle } from "./plain-title.js";
import { isWorking, recency } from "./session-groups.js";
import { threadTitle } from "./team.js";

export type BoardColumn = "needs" | "working" | "done";

/** The board's columns, left to right. */
export const BOARD_COLUMNS: readonly BoardColumn[] = ["needs", "working", "done"];

export const BOARD_TITLES: Record<BoardColumn, string> = { needs: "Needs you", working: "Working", done: "Done" };

/** How a column reads when it holds nothing, so an empty board says why. */
export const BOARD_EMPTY: Record<BoardColumn, string> = {
  needs: "Nothing waiting on you.",
  working: "Nothing is running.",
  done: "Nothing finished yet.",
};

/** A project's pull request as this board filters it. `none` also covers "could not ask". */
export type PrState = "open" | "draft" | "merged" | "closed" | "none";

/** The pull-request filter's values: any, or one state. */
export type PrFilter = "any" | PrState;

export const PR_FILTERS: readonly PrFilter[] = ["any", "open", "draft", "merged", "closed", "none"];

export const PR_FILTER_LABELS: Record<PrFilter, string> = {
  any: "Any pull request",
  open: "Open",
  draft: "Draft",
  merged: "Merged",
  closed: "Closed",
  none: "No pull request",
};

/** A pull request as `GET /api/workspaces/:id/github/pr` answers it. */
export interface PullRequestShape {
  url: string;
  title: string;
  state: string;
  isDraft: boolean;
}

/** One project's pull request as the filter sees it; null (no PR, or gh could not be asked) is `none`. */
export function prStateOf(pr: PullRequestShape | null | undefined): PrState {
  if (!pr) return "none";
  const state = pr.state.toUpperCase();
  if (state === "MERGED") return "merged";
  if (state === "CLOSED") return "closed";
  return pr.isDraft ? "draft" : "open";
}

/** One card: a session, and the delegated children that nest under it. */
export interface BoardCard {
  session: ProjectSession;
  children: ProjectSession[];
}

export interface BoardOptions {
  /** The session on screen counts as working by its live status; the caller knows it. */
  working?: (s: ProjectSession) => boolean;
  /** One project only; null or absent is every project. */
  project?: string | null;
  /** A bot profile's id: only the sessions it started, on any harness. Null or absent is every bot. */
  bot?: string | null;
  pr?: PrFilter;
  /** Each project's pull request as last read, by workspace id. A project not read yet never hides a card. */
  prStates?: Record<string, PrState>;
}

/** Where a session stands: asking for you, running, or done for now. */
export function columnOf(s: ProjectSession, working: (s: ProjectSession) => boolean = (x) => isWorking(x.status)): BoardColumn {
  if (s.asking) return "needs";
  if (working(s)) return "working";
  return "done";
}

/**
 * Where a room stands. A room waiting on a person is Needs you, a run in flight (with or
 * without a message queued behind it) is Working, and an idle room is done for now.
 */
export function roomColumnOf(room: RoomSummary): BoardColumn {
  if (room.status === "waiting") return "needs";
  if (room.status === "running" || room.status === "queued") return "working";
  return "done";
}

/** Newest activity first, the way every list in awui orders a run. */
const byRecency = (a: ProjectSession, b: ProjectSession): number => recency(b) - recency(a);

/** Whether a card survives the pull-request filter: a project not read yet is not hidden. */
function passesPr(s: ProjectSession, opts: BoardOptions): boolean {
  const filter = opts.pr ?? "any";
  if (filter === "any") return true;
  const state = opts.prStates?.[s.workspaceId];
  if (state === undefined) return true;
  return state === filter;
}

/**
 * The board: every unarchived session in the chosen project, split by column, sorted
 * newest first, with a delegated child nested under its parent's card when that parent
 * is on the board (a child whose parent is not listed is a card of its own).
 */
export function boardCards(overview: SessionsOverview, opts: BoardOptions = {}): Record<BoardColumn, BoardCard[]> {
  const working = opts.working ?? ((s: ProjectSession) => isWorking(s.status));
  const visible = overview.sessions.filter((s) => !s.archived && (!opts.project || s.workspaceId === opts.project) && (!opts.bot || s.bot === opts.bot) && passesPr(s, opts));
  const byLiveChat = new Map<string, ProjectSession>();
  for (const s of visible) if (s.liveChatId) byLiveChat.set(s.liveChatId, s);
  const nested = new Set<string>();
  const childrenOf = new Map<string, ProjectSession[]>();
  for (const s of visible) {
    const parent = s.lineage ? byLiveChat.get(s.lineage.parentChatId) : undefined;
    if (!parent || parent.id === s.id) continue;
    nested.add(s.id);
    const list = childrenOf.get(parent.id) ?? [];
    list.push(s);
    childrenOf.set(parent.id, list);
  }
  const out: Record<BoardColumn, BoardCard[]> = { needs: [], working: [], done: [] };
  for (const s of visible) {
    if (nested.has(s.id)) continue;
    out[columnOf(s, working)].push({ session: s, children: (childrenOf.get(s.id) ?? []).sort(byRecency) });
  }
  for (const column of BOARD_COLUMNS) out[column].sort((a, b) => byRecency(a.session, b.session));
  return out;
}

/** How many cards (not children) each column holds, for its heading: sessions and rooms alike. */
export const boardCounts = <T>(cards: Record<BoardColumn, T[]>): Record<BoardColumn, number> => ({
  needs: cards.needs.length,
  working: cards.working.length,
  done: cards.done.length,
});

/** A room's activity, newest first, then its name: a room that never ran sorts by name after the rest. */
const byRoomRecency = (a: RoomSummary, b: RoomSummary): number => (b.lastActivityAt ?? 0) - (a.lastActivityAt ?? 0) || a.name.localeCompare(b.name);

/**
 * The board's rooms by column: unarchived only, the most recently active first. A room's
 * summary names neither its project nor its members, so a project or bot filter — which it
 * cannot be checked against — leaves rooms off the board rather than showing a room the
 * person did not ask for.
 */
export function boardRooms(rooms: readonly RoomSummary[], opts: Pick<BoardOptions, "project" | "bot"> = {}): Record<BoardColumn, RoomSummary[]> {
  const out: Record<BoardColumn, RoomSummary[]> = { needs: [], working: [], done: [] };
  if (opts.project || opts.bot) return out;
  for (const room of rooms) if (!room.archived) out[roomColumnOf(room)].push(room);
  for (const column of BOARD_COLUMNS) out[column].sort(byRoomRecency);
  return out;
}

/** One bot the filter offers, with how many unarchived sessions it started. */
export interface BotChoice {
  id: string;
  name: string;
  count: number;
}

/**
 * The Bot filter's choices: every profile, with the threads it started on any harness,
 * most first. Null until the profiles arrive is no choice at all, not an empty one.
 */
export function boardBots(overview: SessionsOverview, bots: readonly BotProfile[] | null | undefined): BotChoice[] {
  if (!bots) return [];
  const counts = new Map<string, number>();
  for (const s of overview.sessions) if (!s.archived && s.bot) counts.set(s.bot, (counts.get(s.bot) ?? 0) + 1);
  return bots.map((bot) => ({ id: bot.id, name: bot.name, count: counts.get(bot.id) ?? 0 })).sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
}

/**
 * A card's title. A bot's first prompt carries the hidden board envelope, and the harness named
 * the session after it, so what the person wrote is shown; a chat the envelope leaves unnamed says
 * so rather than wearing the marker.
 */
export function cardTitle(s: ProjectSession): string {
  return plainTitle(threadTitle(s.title)) || (s.bot ? "Bot chat" : "New chat");
}

/** A card's pull request badge, if its project has one: the words and the link. */
export function prBadge(s: ProjectSession, prs: Record<string, PullRequestShape | null> | undefined): { words: string; url: string } | null {
  const pr = prs?.[s.workspaceId];
  if (!pr) return null;
  const state = prStateOf(pr);
  return { words: state === "open" ? "PR open" : state === "draft" ? "PR draft" : state === "merged" ? "PR merged" : "PR closed", url: pr.url };
}

/** The projects the board may filter to, with how many cards each would show. */
export function boardProjects(overview: SessionsOverview): Array<WorkspaceInfo & { count: number }> {
  const counts = new Map<string, number>();
  for (const s of overview.sessions) if (!s.archived) counts.set(s.workspaceId, (counts.get(s.workspaceId) ?? 0) + 1);
  return overview.workspaces
    .filter((w) => (counts.get(w.id) ?? 0) > 0)
    .map((w) => ({ ...w, count: counts.get(w.id) ?? 0 }))
    .sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
}

/**
 * The mesh peer a delegated child runs on, as its parent's card shows it:
 * "@lab-vm-3". Null for a child that runs on this machine.
 */
export function childHost(child: ProjectSession): string | null {
  const host = child.lineage?.host;
  return host ? `@${host}` : null;
}

/** How a card's own status line reads, if its agent set one (none when it did not). */
export const cardStatusLine = (s: ProjectSession): string | null => (s.agentStatus ? s.agentStatus.comment || s.agentStatus.state : null);
