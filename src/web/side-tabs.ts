// Which side chats of a parent are open as tabs in the side pane, and which of them is
// shown. Pure list logic: the pane keeps the list, and this file says how it changes. The
// order is the order they were opened in, never re-sorted by recency, so a tab stays where
// the person left it. Nothing here is stored: a reload starts with the one chat the URL
// reopens, as before.
import type { SideChatSummary } from "../shared/protocol.js";

/** Open `id` as a tab: at the end when it is not open yet; one that is stays where it is. */
export function openSideTab(ids: readonly string[], id: string): string[] {
  return ids.includes(id) ? [...ids] : [...ids, id];
}

/** Close `id`: what is left, and which of its neighbours to show: the next one, else the previous, else none. */
export function closeSideTab(ids: readonly string[], id: string): { ids: string[]; show: string | null } {
  const at = ids.indexOf(id);
  if (at < 0) return { ids: [...ids], show: null };
  const rest = ids.filter((open) => open !== id);
  // The neighbour the person's eye was already beside: the tab after the closed one, else the one before.
  const show = rest[at] ?? rest[at - 1] ?? null;
  return { ids: rest, show };
}

/**
 * The strip's tabs, in their opened order: the parent's summaries for the ids open (one discarded elsewhere has none, so
 * no tab), plus the pane's own summary of the one on show while the parent's list has not caught up with it yet.
 */
export function sideTabsOf(live: readonly SideChatSummary[], shown: SideChatSummary | null, ids: readonly string[]): SideChatSummary[] {
  const byId = new Map(live.map((side) => [side.id, side]));
  // The pane's own copy stands in for a moment only; the parent's row is the live one after that.
  if (shown !== null && !byId.has(shown.id)) byId.set(shown.id, shown);
  return ids.map((id) => byId.get(id)).filter((side): side is SideChatSummary => side !== undefined);
}
