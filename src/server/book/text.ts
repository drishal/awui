/**
 * Pure wording and parsing rules shared by every memory-book caller: fact
 * cleanup, bullet normalization, project slugs, the capture reply parsers, and
 * the overlap/quote checks that refuse a reworded note or an inferred
 * preference. These are pi-book's memory.ts rules with no model or disk work,
 * so tests and both servers read the same contract.
 */
import { looksSecret } from "./privacy.js";
import { tokenize } from "./search.js";
import type { Book, Scope } from "./book.js";

const BULLET_DATE = /^(- )?\d{4}-\d{2}-\d{2} · /;

export const MAX_FACT = 300;
export const MAX_BULLET = 240;
export const MAX_OPS = 8;
export const MAX_APPENDIX = 6000;
export const MAX_SUMMARY = 200;
export const NEAR_DUP = 0.85;

export function today(): string {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** Lowercase, collapse whitespace, drop the date prefix and trailing punctuation. */
export function normalize(text: string): string {
  return text
    .replace(BULLET_DATE, "")
    .toLowerCase()
    .replace(/\s+/g, " ")
    .replace(/[.;,!]+$/, "")
    .trim();
}

/** A fact as stored after the date: one line, without a bullet or date the model copied in. */
export function cleanFact(text: string): string {
  return text
    .replace(/\s+/g, " ")
    .trim()
    .replace(/^[-*•]\s*/, "")
    .replace(/^(?:\d{4}-\d{2}-\d{2}\s*[·:-]\s*)+/, "")
    .trim();
}

export function kebab(name: string): string {
  return (
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 48) || "notes"
  );
}

/** One edit proposed by capture or asked for through the tool. */
export type Op =
  | { op: "add"; scope: Scope; chapter: string; section: string; text: string; summary?: string; quote?: string }
  | { op: "update"; old: string; text: string }
  | { op: "delete"; old: string };

export interface Applied {
  op: Op;
  ok: boolean;
  /** Where it landed, or why it was refused. */
  note: string;
}

/** Word overlap (Jaccard, stopwords dropped) — near 1 means the same note reworded. */
export function overlap(a: string, b: string): number {
  const x = new Set(tokenize(a));
  const y = new Set(tokenize(b));
  if (!x.size || !y.size) return 0;
  let both = 0;
  for (const t of x) if (y.has(t)) both++;
  return both / (x.size + y.size - both);
}

const THIS_PROJECT = /\b(?:this|the current) (?:repo|repository|project|codebase|workspace)\b/i;

/** A note that says what the user wants — it needs the user's own words behind it (see quoted()). */
const USER_CLAIM =
  /^(?:the )?user (?:wants|prefers|likes|dislikes|asks|asked|insists|expects|requires|chose|approved|rejects|rejected|does not want|doesn't want)\b|^(?:prefers|wants|likes|dislikes)\b/i;
const PREFERENCE_CHAPTER = /^(?:preferences|workflow|style|styling|rules)$/;

/**
 * True when the quote's words (stemmed, stopwords dropped) nearly all appear in
 * one user line of the transcript — so a preference was stated, not inferred
 * from what the assistant did.
 */
export function quoted(quote: string, transcript: string): boolean {
  const q = new Set(tokenize(quote));
  if (!q.size) return false;
  return transcript
    .split("\n")
    .filter((l) => l.startsWith("User: "))
    .some((l) => {
      const words = new Set(tokenize(l));
      let n = 0;
      for (const w of q) if (words.has(w)) n++;
      return n / q.size >= 0.8;
    });
}

/**
 * An update whose words (stemmed, stopwords dropped) are exactly the note's is
 * a pure rewording, and is refused. Anything less strict blocks real changes:
 * "the main branch is called master" → "… called main" shares 3 of 4 words.
 */
const REWORD = 1;

/** The "journal" array of a capture reply; undefined when absent or null (no change). */
export function parseJournal(text: string): string[] | undefined {
  const start = text.indexOf("{");
  const end = text.lastIndexOf("}");
  if (start < 0 || end <= start) return undefined;
  try {
    const j = (JSON.parse(text.slice(start, end + 1)) as { journal?: unknown }).journal;
    return Array.isArray(j) ? j.filter((b): b is string => typeof b === "string" && !!b.trim()) : undefined;
  } catch {
    return undefined;
  }
}

export function parseOps(text: string): Op[] {
  const start = text.indexOf("{");
  const end = text.lastIndexOf("}");
  if (start < 0 || end <= start) return [];
  try {
    const parsed = JSON.parse(text.slice(start, end + 1)) as { ops?: unknown };
    if (!Array.isArray(parsed.ops)) return [];
    return parsed.ops.filter(
      (o): o is Op =>
        !!o &&
        typeof o === "object" &&
        ((o as Op).op === "add" || (o as Op).op === "update" || (o as Op).op === "delete"),
    );
  } catch {
    return [];
  }
}

/**
 * Validate and apply capture-shaped ops inside one batch; every refusal is
 * reported as a sentence and nothing throws. The book's own operations decide
 * where bullets land; this layer owns the refusal order and wording.
 */
export function applyOps(book: Book, ops: Op[], project: string, opts: { date?: string; maxOps?: number; rel?: string } = {}): Applied[] {
  return book.batch(() => applyOpsLocked(book, ops, project, opts));
}

function applyOpsLocked(book: Book, ops: Op[], project: string, opts: { date?: string; maxOps?: number; rel?: string }): Applied[] {
  const out: Applied[] = [];
  const date = opts.date;
  for (const op of ops.slice(0, opts.maxOps ?? MAX_OPS)) {
    const text = "text" in op ? cleanFact(String(op.text ?? "")) : "";
    if (Object.values(op).some((value) => typeof value === "string" && looksSecret(value))) {
      out.push({ op, ok: false, note: "refused: looks like a credential" });
      continue;
    }
    if (text.length > MAX_FACT) {
      out.push({ op, ok: false, note: `refused: over ${MAX_FACT} chars` });
      continue;
    }
    if (op.op === "add") {
      if (!text) {
        out.push({ op, ok: false, note: "refused: empty" });
        continue;
      }
      // "this repo" is never a fact about the user, whatever scope the model picked.
      const scope: Scope = op.scope === "user" && !THIS_PROJECT.test(text) ? "user" : "project";
      if (scope === "project" && !project) {
        out.push({ op, ok: false, note: "refused: no project here (temp directory)" });
        continue;
      }
      const chapter = kebab(op.chapter || "notes");
      const section = String(op.section || "Notes").replace(/[#\n]/g, " ").trim().slice(0, 60) || "Notes";
      const rel = opts.rel ?? book.rel(scope, chapter, project);
      const chapterName = opts.rel ? (rel.split("/").pop() ?? "").replace(/\.md$/, "") : chapter;
      const added = book.add(scope, chapterName, section, text, { project: scope === "project" ? project : undefined, summary: op.summary, date });
      out.push({ op, ok: added, note: added ? `${rel} › ${section}` : "already recorded" });
    } else if (op.op === "update" && !text) {
      out.push({ op, ok: false, note: "refused: empty update" });
    } else if (op.op === "update" || op.op === "delete") {
      const hits = book.resolve(String(op.old ?? ""), [project]).filter((h) => (opts.rel ? h.rel === opts.rel : true));
      if (!hits.length) out.push({ op, ok: false, note: "no matching note" });
      else if (hits.length > 1)
        out.push({
          op,
          ok: false,
          note: `refused: ${hits.length} notes contain that — quote one in full:\n${hits.map((h) => `  ${h.rel} › ${cleanFact(h.line).slice(0, 120)}`).join("\n")}`,
        });
      else if (op.op === "update" && overlap(hits[0]!.norm, text) >= REWORD) out.push({ op, ok: false, note: "refused: only rewords the note" });
      else {
        const rel = book.change(hits[0]!, op.op === "update" ? text : undefined);
        out.push({ op, ok: !!rel, note: rel ?? "no matching note" });
      }
    }
  }
  if (out.some((a) => a.ok)) book.writeIndex();
  return out;
}
