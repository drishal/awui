// The classic sidebar's placement input: fields used by grouping, date buckets, marks and filter counts.
// Commentary/usage belongs to rendered rows, not to any of those decisions.
import type { ProjectSession } from "../shared/protocol.js";

export function placementKey(sessions: readonly ProjectSession[], quick: string | null, activeStatus: string | null, now: number): string {
  return JSON.stringify([quick, activeStatus, now, sessions.map((row) => [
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
