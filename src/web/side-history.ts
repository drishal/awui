// Where a side chat's own turns begin. A fork opens on the parent's turns and a seed on a copy of some of them; they are
// what the side chat knows, not what was said in it, so the pane folds them into one line instead of drawing them again.
import type { ChatItem, SideChatSummary } from "../shared/protocol.js";
import type { Turn } from "./turns.js";

/**
 * How many leading turns are the parent's (awui-view's `side::inherited` is the same). With the question not there yet
 * that is every turn, so the parent's never flash by. `cut` is a transcript that starts at a compaction: a seed's turns
 * can no longer be counted there, and drawing one of the parent's beats hiding one of its own.
 */
export function inheritedTurns(side: Pick<SideChatSummary, "contextMode" | "throughTurn" | "inheritedTurns" | "createdAt">, turns: Turn[], cut: boolean): number {
  const fork = side.contextMode === "fork";
  const known = side.inheritedTurns ?? (fork ? side.throughTurn : 0);
  if (known === 0 || (cut && !fork)) return 0;
  const own = turns.findIndex((turn) => turn.through > known || (fork && turn.through > 0 && (turn.prompt?.at ?? 0) >= side.createdAt));
  return own < 0 ? turns.length : own;
}

/** A side chat's turns without the parent's. A turn keeps its own number (`through`), so Edit and Retry still name the right prompt. */
export function ownTurns(side: SideChatSummary | null | undefined, items: ChatItem[], turns: Turn[]): Turn[] {
  if (!side) return turns;
  const from = inheritedTurns(side, turns, items[0]?.kind === "notice" && items[0].earlier === true);
  return from === 0 ? turns : turns.slice(from);
}
