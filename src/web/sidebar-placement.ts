// The classic sidebar's placement input: fields used by grouping, date buckets, marks and filter counts.
// Commentary/usage belongs to rendered rows, not to any of those decisions.
import type { ProjectSession } from "../shared/protocol.js";
import { recency } from "./session-groups.js";
import { SLEEPING_AFTER_MS } from "./sidebar-filter.js";

/** Local midnight at or before `ms`. */
function startOfToday(ms: number): number {
  const day = new Date(ms);
  day.setHours(0, 0, 0, 0);
  return day.getTime();
}

/**
 * The settled placement instant: the latest moment at or before `now` when a time rule used by placement
 * changed its answer — local midnight (Today, date groups), a snooze ending, or a session turning sleeping.
 * Between two such moments every placement decision is the same, so memos key on this instead of `now`,
 * and a minute tick rebuilds nothing. It never runs ahead of `now`, so `snoozedUntil > placeNow` stays right.
 */
export function placementNow(sessions: readonly ProjectSession[], now: number): number {
  let at = startOfToday(now);
  for (const row of sessions) {
    const recencyAt = recency(row);
    if (recencyAt > 0) {
      const sleepingAt = recencyAt + SLEEPING_AFTER_MS;
      if (sleepingAt <= now && sleepingAt > at) at = sleepingAt;
    }
    if (row.snoozedUntil && row.snoozedUntil <= now && row.snoozedUntil > at) at = row.snoozedUntil;
  }
  return at;
}

export function placementKey(sessions: readonly ProjectSession[], quick: string | null, activeStatus: string | null, now: number): string {
  return JSON.stringify([quick, activeStatus, placementNow(sessions, now), sessions.map((row) => [
    row.id,
    row.harnessId,
    row.workspaceId,
    row.title,
    row.updatedAt,
    row.status,
    row.liveChatId,
    row.asking,
    row.pinned,
    row.archived,
    row.settled,
    row.snoozedUntil,
    row.unread,
    row.inbox,
    row.origin,
    row.bot,
  ])]);
}

/** Drop only metadata those placement functions never read; don't rename a field they use as identity. */
export function placementRows(sessions: readonly ProjectSession[]): ProjectSession[] {
  return sessions.map(({ agentStatus: _agentStatus, usage: _usage, ...session }) => session);
}
