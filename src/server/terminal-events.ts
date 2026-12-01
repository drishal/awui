// How a terminal's output goes over the event stream. Live output is `event: terminal`; what a subscriber missed (the
// replay a terminal keeps, up to 1 MiB) is its own event type, `event: replay`, sent in pieces. The frame needs the
// difference: when its stream reconnects by itself the replay repeats output it already drew, and what the screen would
// answer to the queries in it (device attributes, cursor position) must not be typed into the shell a second time. Marking
// the replay at its source, instead of guessing "the first chunk after a reconnect", is exact whatever the replay holds.
import type { TerminalSubscriber } from "./terminal.js";

/** The most characters of replay in one event: a 1 MiB replay is a handful of events, not one very large one. */
export const REPLAY_PIECE_MAX = 64 * 1024;

/** One live output event. */
export function outputEvent(text: string): string {
  return `event: terminal\ndata: ${JSON.stringify({ text })}\n\n`;
}

/**
 * The replay as events of at most REPLAY_PIECE_MAX characters, never cutting a surrogate pair; none for an empty
 * replay. The pieces arrive in one burst and the frame scheduler asks for one animation frame, so a 1 MiB replay
 * (16 pieces) costs one paint, not sixteen.
 */
export function replayEvents(text: string): string[] {
  const events: string[] = [];
  for (let at = 0; at < text.length;) {
    let end = Math.min(text.length, at + REPLAY_PIECE_MAX);
    const last = text.charCodeAt(end - 1);
    if (end < text.length && last >= 0xd800 && last <= 0xdbff) end--;
    events.push(`event: replay\ndata: ${JSON.stringify({ text: text.slice(at, end) })}\n\n`);
    at = end;
  }
  return events;
}

/** Gives a new subscriber the replay as a replay when it can tell the difference, else as plain output (as before). */
export function deliverReplay(subscriber: TerminalSubscriber, text: string): void {
  if (subscriber.onReplay) subscriber.onReplay(text);
  else subscriber.onOutput(text);
}
