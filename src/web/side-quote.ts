// "Add to chat" in a side chat: its newest answer as a quote for the parent's draft, which the person reads and may
// edit before anything is sent. The text is copied, so it survives the side chat's discard and grants no one a read
// of a hidden session.
import type { SideChatSummary } from "../shared/protocol.js";
import { asQuote } from "./draft-bus.js";
import type { Turn } from "./turns.js";

/**
 * Null when there is nothing safe to quote: the newest turn still runs, stopped or failed, said nothing, or is not the
 * side chat's own (a fork opens on the parent's turns; after a restart cut its first run, nobody knows whose the last one is).
 */
export function sideQuote(side: Pick<SideChatSummary, "title" | "anchorTurn" | "throughTurn" | "contextMode" | "interrupted">, turns: Turn[]): string | null {
  const last = turns[turns.length - 1];
  const answer = last?.answer?.text.trim();
  if (!last?.prompt || !answer || last.live || last.ending || side.interrupted) return null;
  if (side.contextMode === "fork" && last.through <= side.throughTurn) return null;
  const about = side.anchorTurn === null ? "" : ` about turn ${side.anchorTurn}`;
  return `From side chat “${side.title || "Side chat"}”${about}:\n\n${asQuote(answer)}\n\n`;
}
