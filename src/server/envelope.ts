// The hidden envelope: a system contract that travels inside a send and is never
// chat content. The pattern, in one place, so a second user does not reinvent it:
//
//   - a send may carry a machine-readable contract between one BEGIN and one END
//     marker, the whole message and nothing else;
//   - remembered or quoted text that could contain the markers is broken first
//     (`escapeMarkers`), so history cannot forge a contract;
//   - a message that *is* one envelope is recorded without its text and shown
//     without it: the contract is the agent's business, never the room's transcript.
//
// Board consultations are the first user: a bot's entire reply may be one control
// document (consult.ts parses it), and the room records the run without the text.
// Everything here is bytes-and-markers only; what a contract means is the caller's.
import type { ChatItem } from "../shared/protocol.js";

export const ENVELOPE_BEGIN = "<<<AWUI_BOARD_CONTROL";
export const ENVELOPE_END = "AWUI_BOARD_CONTROL";

/**
 * Break the markers inside remembered text, so a quoted contract is read as quoted.
 * The replacement no longer contains a marker (the begin's replacement is broken
 * first, which also breaks any end inside it).
 */
export function escapeEnvelopeMarkers(text: string): string {
  return text
    .split(ENVELOPE_BEGIN)
    .join("<<<AWUI_BOARD_ CONTROL (quoted)")
    .split(ENVELOPE_END)
    .join("AWUI_BOARD_ CONTROL (quoted)");
}

/**
 * What a settled answer leaves visible: a message that is exactly one envelope
 * carries no showable text ("" — the caller records the run without it), and any
 * other message is shown whole.
 */
export function visibleOfEnvelope(text: string): string {
  const trimmed = text.trim();
  if (!trimmed.startsWith(ENVELOPE_BEGIN)) return text;
  // After the begin marker: the end's bytes are inside the begin's, so a search from 0 finds the begin itself.
  const endAt = trimmed.indexOf(ENVELOPE_END, ENVELOPE_BEGIN.length);
  if (endAt < 0) return text;
  return trimmed.slice(endAt + ENVELOPE_END.length).trim();
}

// ---- the memory block -------------------------------------------------------
//
// Recall (server/book/recall.ts) sends the agent earlier notes with a prompt. They go after the person's words, so
// a harness that names a session by its first characters still names it by those, and a slash command still opens the
// line. Like the envelope, the block is the agent's: the transcript, titles and search show only what was typed.

/** The two lines every block starts with: `<memory>` alone is a tag a person can write, both lines together are awui's. */
export const MEMORY_BEGIN = "<memory>\nEarlier notes for context only. Current instructions take precedence. Use the memory tool for details.";
export const MEMORY_END = "</memory>";

/** The block a sent prompt carries, or null. */
export function memoryBlockOf(text: string): string | null {
  const at = text.indexOf(MEMORY_BEGIN);
  if (at < 0) return null;
  const end = text.indexOf(MEMORY_END, at);
  return end < 0 ? text.slice(at) : text.slice(at, end + MEMORY_END.length);
}

/** A prompt as the person wrote it: without the envelope before it and without the recalled notes after it. */
export function visibleOfPrompt(text: string): string {
  const visible = visibleOfEnvelope(text);
  const block = memoryBlockOf(visible);
  return block === null ? visible : visible.replace(block, () => "").trimEnd();
}

/**
 * A stored title without recalled notes. A harness makes one from the prompt's first characters, often with its line
 * breaks folded, so the block can be cut anywhere: whatever tail is a start of the block goes, from `<mem` on.
 */
export function titleWithoutMemory(title: string): string {
  const at = title.lastIndexOf("<mem");
  if (at < 0) return title;
  const tail = title.slice(at).replace(/\s+/g, " ").replace(/\s*(?:…|\.\.\.)$/, "");
  const begin = MEMORY_BEGIN.replace("\n", " ");
  return begin.startsWith(tail) || tail.startsWith(begin) ? title.slice(0, at).trimEnd() : title;
}

/** A stored transcript's items with each prompt as the person wrote it, for a reader that opens no chat. */
export function visibleItems(items: ChatItem[]): ChatItem[] {
  return items.map((item) => (item.kind === "user" ? { ...item, text: visibleOfPrompt(item.text) } : item));
}
