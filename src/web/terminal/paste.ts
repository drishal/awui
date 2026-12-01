// Pasting into the terminal. The engine encodes the paste itself (src/web/terminal/vt.ts, Terminal.encodePaste: the
// bracketed-paste markers when the program turned mode 2004 on, with an end marker inside the text removed, and
// newlines as carriage returns when it did not); this module is what surrounds that call: the text a paste event
// carries, and the pieces it is sent in, since the write route takes at most TERMINAL_WRITE_MAX (16 384) characters
// in one request (terminalWriteSchema in src/shared/protocol.ts).
import { TERMINAL_WRITE_MAX } from "../../shared/terminal-limits.js";

/** What a paste event carries (a ClipboardEvent's clipboardData fits it). */
export interface PasteSource {
  getData(type: string): string;
}

/** The text of a paste, or null when there is none (an image on the clipboard, an empty copy). */
export function pastedText(data: PasteSource | null | undefined): string | null {
  if (!data) return null;
  const text = data.getData("text/plain");
  return text === "" ? null : text;
}

/** The part of the engine a paste needs. */
export interface PasteEngine {
  readonly bracketedPaste: boolean;
  encodePaste(text: string, bracketed?: boolean): Uint8Array;
}

/** The bytes to send for a paste, or null when there is nothing to send. */
export function pasteBytes(text: string | null, engine: PasteEngine): Uint8Array | null {
  if (text === null || text === "") return null;
  return engine.encodePaste(text, engine.bracketedPaste);
}

const decoder = new TextDecoder();

/**
 * Splits bytes into strings of at most `max` characters for the write route, never inside a UTF-8 sequence or a
 * surrogate pair. Order matters and is the caller's: write the pieces one after the other.
 */
export function writePieces(bytes: Uint8Array, max = TERMINAL_WRITE_MAX): string[] {
  const text = decoder.decode(bytes);
  const pieces: string[] = [];
  for (let at = 0; at < text.length;) {
    let end = Math.min(text.length, at + max);
    // Do not cut a surrogate pair in half.
    if (end < text.length && text.charCodeAt(end - 1) >= 0xd800 && text.charCodeAt(end - 1) <= 0xdbff) end--;
    pieces.push(text.slice(at, end));
    at = end;
  }
  return pieces;
}
