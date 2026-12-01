// A handoff target as a menu draws it: blocked with a reason, or a note on how it would continue. The words are
// shared/handoff.ts's, the same ones the dialog and the terminal clients use.
import { HANDOFF_NOTES, howFor } from "../shared/handoff.js";
import type { HarnessStatus } from "../shared/protocol.js";
import type { ChatState } from "./chat-state.js";

export function handoffChoice(h: HarnessStatus) {
  if (!h.available) return { harness: h, blocked: h.reason ?? "Not available" };
  return { harness: h, blocked: null, note: HANDOFF_NOTES[howFor(h)] };
}

/** What the handoff form needs to know of the chat it hands off. */
export interface HandoffSource {
  chatId: string;
  harnessId: string;
  displayName: string;
  /** The chat's model, which a summary written by its own harness uses. */
  model: string | null;
  limitedAccounts: string[];
  /** Its prompts: with none there is nothing to summarise. */
  turns: number;
  hasSession: boolean;
}

export function handoffSource(chat: ChatState, harnesses: HarnessStatus[]): HandoffSource {
  return {
    chatId: chat.chatId,
    harnessId: chat.harnessId,
    displayName: harnesses.find((h) => h.id === chat.harnessId)?.displayName ?? chat.harnessId,
    model: chat.config.model,
    limitedAccounts: chat.limitedAccounts,
    turns: chat.items.filter((i) => i.kind === "user" && !i.command).length,
    hasSession: chat.sessionId !== null,
  };
}
