// The sidebar's Recent view, its default: one flat list across a harness's projects (T3 Code's shape).
// The sections above it — what needs you, what is working, what is pinned — are Sidebar.tsx's and
// sidebarSections' business; this module is the rest of the list: every other session, newest first,
// under the same calendar headings the Projects view uses, each row carrying its project as a tag,
// and how much of it one page shows. Pure, so the order, the buckets, the page size, and the tag rule
// are unit-tested without a DOM.
import type { ProjectSession, SessionsOverview } from "../shared/protocol.js";
import { dateGroup, isTrunkBranch, placeOf, recency, visibleSessions, type GroupOptions } from "./session-groups.js";

/** The flat list's first page, and the rows one "Show more" adds — a folder's page adds the same. */
export const RECENT_PAGE = 12;
export const SHOW_MORE = 20;

/** The browser-storage key of the folded day headings (the compact style's), by `dateGroup` key. */
export const FOLDED_DAYS_KEY = "sidebarFoldedDays";

/** The project a flat row is tagged with: its badge and name, and a branch worth saying. */
export interface ProjectTag {
  id: string;
  name: string;
  /** The checkout's branch, when it is one the project does not treat as its trunk (else null). */
  branch: string | null;
}

/**
 * One row of the flat list: a calendar heading, or a session with the project it is out of. A heading
 * says its bucket's whole size (`count`) and how much of it this page draws (`shown`): a page's limit
 * falls in the middle of one bucket, and a count that ignored that would disagree with the rows below it.
 */
export type RecentRow = { kind: "divider"; key: string; label: string; count: number; shown: number } | { kind: "session"; s: ProjectSession; tag: ProjectTag | null };

export interface RecentOptions extends GroupOptions {
  /** The locale's first day of the week, as the Projects view gets it; Monday when absent. */
  weekStartsOn?: number;
}

// The same project keeps one tag object across renders, so a memoized row's prop stays identical.
const tagCache = new Map<string, ProjectTag>();

/**
 * The project a row belongs to, as the tag says it: its name for the badge, and its branch when that
 * is not a trunk one (a worktree's row says what it is checked out on; the main branch is the folder's
 * own fact). Null for a harness with no projects, whose rows have nothing to be out of.
 */
export function projectTag(overview: SessionsOverview, s: ProjectSession): ProjectTag | null {
  const workspace = overview.workspaces.find((w) => w.id === s.workspaceId);
  if (!workspace) return null;
  const branch = overview.checkouts?.[workspace.id]?.branch ?? null;
  const branchValue = branch !== null && !isTrunkBranch(branch) ? branch : null;
  const key = JSON.stringify([workspace.id, workspace.name, branchValue]);
  let tag = tagCache.get(key);
  if (!tag) {
    tag = { id: workspace.id, name: workspace.name, branch: branchValue };
    tagCache.set(key, tag);
  }
  return tag;
}

/** Is this session in the flat list (rather than in a section above it, or hidden by its toggle)? */
function inFlatList(s: ProjectSession, opts: RecentOptions, searching: boolean): boolean {
  // A search lists its matches, wherever they would have sat.
  if (searching) return true;
  switch (placeOf(s, opts)) {
    case "needs":
    case "working":
    case "pinned":
      // They are the sections above this list.
      return false;
    case "archived":
      return opts.showArchived === true;
    case "settled":
      return opts.showSettled === true;
    case "snoozed":
      return opts.showSnoozed === true;
    default:
      return true;
  }
}

/**
 * The flat list as one page of it: the selected harness's sessions that are not above it in their own
 * section, newest first, each run of them under its calendar heading (`dateGroup`: Today, Yesterday,
 * Earlier this week, Last week, …, never one above the first row). `limit` stops the list after that
 * many sessions; `hidden` is how many the page left for "Show more". A heading carries its bucket's whole
 * count, wherever the page's limit fell, and how many of those rows it drew.
 * A day in `folded` (the compact style's headings fold) draws its heading alone and spends none of the page,
 * so the days after it move up; a search opens every day, since it lists its matches wherever they sit.
 * `days` is the whole list's shape, for `pageThatFits`.
 */
export function recentRows(overview: SessionsOverview, opts: RecentOptions, limit = RECENT_PAGE, folded: readonly string[] = []): { rows: RecentRow[]; hidden: number; days: DayCount[] } {
  const searching = opts.query.trim() !== "";
  const now = opts.now ?? Date.now();
  const weekStartsOn = opts.weekStartsOn ?? 1;
  const list = visibleSessions(overview, opts)
    .filter((s) => inFlatList(s, opts, searching))
    .sort((a, b) => recency(b) - recency(a));
  const groupOf = (s: ProjectSession) => dateGroup(recency(s), now, weekStartsOn);
  // A heading's number is the whole bucket's, not the page's: the page cuts rows, and a count that moved
  // with it would say nothing about how much the bucket holds.
  const counts = new Map<string, number>();
  for (const s of list) counts.set(groupOf(s).key, (counts.get(groupOf(s).key) ?? 0) + 1);
  const rows: RecentRow[] = [];
  // The rows the page draws under each heading, filled in below: the limit falls inside one bucket, and
  // that heading is the only one that draws fewer rows than it counts.
  const drawn = new Map<string, number>();
  let shown = 0;
  let hidden = 0;
  let key = "";
  const shut = new Set(searching ? [] : folded);
  for (const s of list) {
    const group = groupOf(s);
    const closed = shut.has(group.key);
    // Once a row is left out nothing after it is drawn, a folded day's heading included: the list stops in one place.
    if (hidden > 0 || (!closed && shown >= limit)) {
      hidden += 1;
      continue;
    }
    if (group.key !== key) {
      key = group.key;
      rows.push({ kind: "divider", key: group.key, label: group.label, count: counts.get(group.key) ?? 0, shown: 0 });
    }
    if (closed) continue;
    drawn.set(group.key, (drawn.get(group.key) ?? 0) + 1);
    rows.push({ kind: "session", s, tag: projectTag(overview, s) });
    shown += 1;
  }
  return { rows: rows.map((r) => (r.kind === "divider" ? { ...r, shown: drawn.get(r.key) ?? 0 } : r)), hidden, days: [...counts].map(([key, count]) => ({ key, count: shut.has(key) ? 0 : count })) };
}

/** One day of the whole list, newest first, and how many rows it can draw (none while it is folded). */
export interface DayCount {
  key: string;
  count: number;
}

/**
 * How many rows of these days fit in `room` pixels, each day's heading paid for: the compact list's first
 * page, which fills a tall panel instead of stopping at twelve over an empty half. Never fewer than
 * RECENT_PAGE, so a short panel (or one whose sections above take the room) keeps the ordinary page.
 */
export function pageThatFits(days: readonly DayCount[], room: number, size: { row: number; heading: number }): number {
  let left = room;
  let rows = 0;
  if (size.row > 0) {
    for (const day of days) {
      left -= size.heading;
      if (left < 0) break;
      const fits = Math.min(day.count, Math.floor(left / size.row));
      rows += fits;
      left -= fits * size.row;
      if (fits < day.count) break;
    }
  }
  return Math.max(RECENT_PAGE, rows);
}
