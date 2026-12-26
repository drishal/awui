// A tool call's arguments while the model is still writing them: JSON that is not whole yet. A call is worth
// showing the moment it starts, and its first fields (the command, the path) say what it is long before a file's
// whole body has arrived. This reads the top-level fields that are finished and leaves the one being written out,
// so a row never shows half a path. Only the fields that name a call are given: an edit whose old text has arrived and
// whose new text has not would draw as a deletion. Each piece is scanned once, however long the arguments grow.
import { isObj } from "./agent-events.js";

/** Past this the arguments are not read again until they are whole: what names a call comes first. */
const MAX_STREAMED_INPUT = 64 * 1024;
/** What a call is told apart by, over every tool that has it. */
const NAMING_FIELDS = ["command", "description", "file_path", "notebook_path", "path", "pattern", "glob", "query", "url", "skill", "subagent_type", "title"];

export class StreamedInput {
  private text = "";
  private scanned = 0;
  private depth = 0;
  private inString = false;
  private escaped = false;
  /** Whether a top-level string that closes now is a value (after its colon) rather than a key. */
  private afterColon = false;
  private cut = 0;
  private given = 0;

  /** Take the next piece. The naming fields that are whole now, when this piece finished one; else null. */
  push(chunk: string): Record<string, unknown> | null {
    if (this.text.length >= MAX_STREAMED_INPUT) return null;
    this.text += chunk;
    const before = this.cut;
    for (; this.scanned < this.text.length; this.scanned++) {
      const c = this.text[this.scanned];
      if (this.inString) {
        if (this.escaped) this.escaped = false;
        else if (c === "\\") this.escaped = true;
        else if (c === '"') {
          this.inString = false;
          if (this.depth === 1 && this.afterColon) this.cut = this.scanned + 1;
        }
      } else if (c === '"') this.inString = true;
      else if (c === "{" || c === "[") this.depth++;
      else if (c === "}" || c === "]") {
        this.depth--;
        if (this.depth === 1) this.cut = this.scanned + 1;
      } else if (this.depth === 1 && c === ":") this.afterColon = true;
      else if (this.depth === 1 && c === ",") {
        this.afterColon = false;
        // A number or a word has no end of its own: the comma after it is what says it is whole.
        if (this.cut < this.scanned) this.cut = this.scanned;
      }
    }
    // The comma right after a value moves the mark by nothing new.
    if (this.cut === before || this.text.slice(before, this.cut).trim() === "") return null;
    try {
      const fields: unknown = JSON.parse(`${this.text.slice(0, this.cut)}}`);
      if (!isObj(fields)) return null;
      const named = Object.fromEntries(NAMING_FIELDS.flatMap((key) => (fields[key] === undefined ? [] : [[key, fields[key]]])));
      const count = Object.keys(named).length;
      if (count === this.given) return null;
      this.given = count;
      return named;
    } catch {
      return null;
    }
  }
}
