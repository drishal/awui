// An omp eval cell's output in the pieces its card draws. omp hands it over as one string meant for the model, which
// reads as a wall when shown raw; what is inside it is known, though:
//   - a value the cell showed, which the record also keeps as data (ScriptView): drawn as a tree where it was printed;
//   - `commit.show()`'s own layout: the changed files with a mark each, and a file's hunks with the unit ids that
//     `take` and `drop` name ("1a"), which becomes a file list and a real diff;
//   - a failure's traceback after whatever was printed before it;
//   - anything else, which stays the text it is.
// Pure. Ported to crates/awui-view/src/eval_output.rs; both answer tests/fixtures/view/eval-output.json. The shapes were
// read from real omp sessions (omp 19.8). A line that does not fit one exactly is left as text, never guessed at.
import type { DiffLine, ScriptView, ToolDiff } from "./protocol.js";

/** One file of a `commit` listing: how much it changed, whether it is in the commit, and what omp says beside it. */
export interface EvalFile {
  path: string;
  added: number;
  removed: number;
  /** `some`: only part of its change is selected. */
  selected: "all" | "some" | "none";
  note?: string;
}

export type EvalPiece =
  | { kind: "text"; text: string }
  /** A value it showed, as JSON. */
  | { kind: "json"; json: string }
  | { kind: "files"; files: EvalFile[] }
  /** One file's change; `note` says so when less than all of it is selected. */
  | { kind: "diff"; path: string; added: number; removed: number; note?: string; lines: ToolDiff["lines"] };

export interface EvalOutput {
  printed: EvalPiece[];
  /** What it failed with, apart from what it printed first; null when it did not fail. */
  error: string | null;
}

const COUNTS = String.raw`\+\d+(?: −\d+)?|−\d+`;
const FILE_ROW = new RegExp(String.raw`^ {2}([✓◐·]) (.+?) {2}(${COUNTS})(?= |;|$)(.*)$`);
const DIFF_HEAD = new RegExp(String.raw`^(\S.*?) {2}(.*?) ?of (${COUNTS}) selected$`);
const HUNK = /^@@ -(\d+),\d+ \+(\d+),\d+ @@ {2}hunk \d+$/;
const UNIT = /^ {2}(\d+[a-z]*) ([✓·?]) (.+)$/;
const BODY = /^ {4}([+-])(.*)$/;
const EXIT_NOTE = /\n+Command exited with code \d+\s*$/;

function counts(text: string): { added: number; removed: number } {
  return { added: Number(/\+(\d+)/.exec(text)?.[1] ?? 0), removed: Number(/−(\d+)/.exec(text)?.[1] ?? 0) };
}

/** What follows a file's counts, without omp's punctuation: "  [Main]" → "Main", " of +5 −1; left out: x  [Main]" → "of +5 −1; left out: x · Main". */
function rowNote(rest: string): string | undefined {
  const owner = /^(.*?) *\[([^\]]+)\]$/.exec(rest);
  const parts = [(owner ? (owner[1] as string) : rest).replace(/^[;\s]+/, "").trim(), owner?.[2] ?? ""].filter(Boolean);
  return parts.length > 0 ? parts.join(" · ") : undefined;
}

/** A file's hunks from `at`, the line after its heading; null when what follows is not one. */
function readDiff(lines: string[], at: number): { lines: DiffLine[]; next: number } | null {
  if (!HUNK.test(lines[at] ?? "")) return null;
  const out: DiffLine[] = [];
  let oldNo = 0;
  let newNo = 0;
  let inUnit = false;
  let i = at;
  for (; i < lines.length; i += 1) {
    const line = lines[i] as string;
    const hunk = HUNK.exec(line);
    if (hunk) {
      oldNo = Number(hunk[1]);
      newNo = Number(hunk[2]);
      inUnit = false;
      continue;
    }
    const unit = UNIT.exec(line);
    if (unit) {
      // The id is what `take` and `drop` are given, so it heads its lines; a unit in the commit needs no more said.
      const state = unit[2] === "✓" ? "" : unit[2] === "?" ? " · needs review" : " · left out";
      out.push({ kind: "hunk", text: `${unit[1]} · ${unit[3]}${state}` });
      inUnit = true;
      continue;
    }
    const body = inUnit ? BODY.exec(line) : null;
    if (!body) break;
    out.push(body[1] === "+" ? { kind: "add", text: body[2] as string, line: newNo++ } : { kind: "del", text: body[2] as string, line: oldNo++ });
  }
  return out.some((line) => line.kind !== "hunk") ? { lines: out, next: i } : null;
}

const trimBlank = (text: string): string => text.replace(/^\n+/, "").replace(/\n+$/, "");

/** Printed text with every `commit` listing and diff in it told apart from the words around them. */
function readPrinted(text: string): EvalPiece[] {
  const lines = text.split("\n");
  const out: EvalPiece[] = [];
  let plain: string[] = [];
  const flush = () => {
    const words = trimBlank(plain.join("\n"));
    if (words.trim()) out.push({ kind: "text", text: words });
    plain = [];
  };
  for (let i = 0; i < lines.length; ) {
    const line = lines[i] as string;
    const head = DIFF_HEAD.exec(line);
    const diff = head ? readDiff(lines, i + 1) : null;
    if (head && diff) {
      flush();
      const chosen = (head[2] as string).trim();
      const note = chosen === head[3] ? undefined : `${chosen || "none"} selected`;
      out.push({ kind: "diff", path: head[1] as string, ...counts(head[3] as string), ...(note ? { note } : {}), lines: diff.lines });
      i = diff.next;
      continue;
    }
    const files: EvalFile[] = [];
    for (let row = FILE_ROW.exec(line); row; row = FILE_ROW.exec(lines[i + files.length] ?? "")) {
      const note = rowNote(row[4] as string);
      files.push({ path: row[2] as string, ...counts(row[3] as string), selected: row[1] === "✓" ? "all" : row[1] === "◐" ? "some" : "none", ...(note ? { note } : {}) });
    }
    if (files.length > 0) {
      flush();
      out.push({ kind: "files", files });
      i += files.length;
      continue;
    }
    plain.push(line);
    i += 1;
  }
  flush();
  return out;
}

/** Whether a line opens a failure: Python's traceback, or an error named at the start of the line ("TypeError: …"). */
function opensError(line: string): boolean {
  return line.startsWith("Traceback (most recent call last):") || /^[A-Za-z_.]*(?:Error|Exception|Interrupt)(?::|$)/.test(line);
}

/** `output` in the pieces to draw, in order. `views` are the values the cell showed; `failed` is the call's own status. */
export function evalOutput(output: string, views: readonly ScriptView[], failed: boolean): EvalOutput {
  let printed = output;
  let error: string | null = null;
  if (failed) {
    const said = output.replace(EXIT_NOTE, "");
    const lines = said.split("\n");
    const at = lines.findIndex(opensError);
    // A failure worded some other way (a timeout) has no line to split at: all of it is the error.
    error = trimBlank(lines.slice(Math.max(at, 0)).join("\n")) || null;
    printed = at > 0 ? lines.slice(0, at).join("\n") : "";
  }
  const pieces: EvalPiece[] = [];
  for (const view of views) {
    // The output is bounded, so a value from its cut middle is simply not found, and nothing stands in for it.
    const at = printed.indexOf(view.text);
    if (at < 0) continue;
    pieces.push(...readPrinted(printed.slice(0, at)), { kind: "json", json: view.json });
    printed = printed.slice(at + view.text.length);
  }
  pieces.push(...readPrinted(printed));
  return { printed: pieces, error };
}
