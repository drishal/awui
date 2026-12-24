/**
 * The pure side of memory capture: what a chat's settled items say as a
 * transcript, whether that run is worth a model call, the prompts pi-book sends
 * (word for word), the reply parsers with their limits, and which journal
 * digests have expired. No network or disk work here; capture-queue.ts and
 * model.ts do that.
 */
import type { ChatItem } from "../../shared/protocol.js";
import { visibleOfPrompt } from "../envelope.js";
import type { Book, JournalEntry, Scope } from "./book.js";
import { JOURNAL } from "./book.js";
import { looksSecret } from "./privacy.js";
import { chunkSections, KeywordIndex } from "./search.js";
import { cleanFact, kebab, MAX_BULLET, MAX_FACT, MAX_OPS, parseJournal, parseOps, quoted, today, type Applied, type Op } from "./text.js";

export const TRANSCRIPT_CHARS = 12_000;
export const MESSAGE_CHARS = 2_000;
/** The digest bullet cap pi-book uses (memory.ts journal.maxBullets). */
export const MAX_JOURNAL_BULLETS = 8;
/** Replies with nothing to remember — skipped without a model call (pi-book's ACK). */
export const ACK = /^(?:(?:ok(?:ay)?|k|yes|yep|yeah|sure|no|nope|thanks?|thank you|thx|go ahead|go on|continue|proceed|do it|sounds good|great|nice|cool|perfect|lgtm|done|next)[\s,.!]*)+$/i;

/** A run's text as the model reads it, tool calls as names only and tool output never. */
export function transcriptOf(items: ChatItem[]): { text: string; userChars: number; toolCalls: number } {
  const lines: string[] = [];
  let userChars = 0;
  let toolCalls = 0;
  const clip = (s: string) => (s.length > MESSAGE_CHARS ? `${s.slice(0, MESSAGE_CHARS)} …` : s);
  let pendingTools: string[] = [];
  const flushTools = () => {
    if (!pendingTools.length) return;
    lines.push(`[used tools: ${[...new Set(pendingTools)].join(", ")}]`);
    pendingTools = [];
  };
  for (const item of items) {
    if (item.kind === "user") {
      flushTools();
      const t = visibleOfPrompt(item.text).trim();
      if (!t) continue;
      if (!ACK.test(t)) userChars += t.length;
      lines.push(`User: ${clip(t)}`);
    } else if (item.kind === "assistant") {
      flushTools();
      const t = item.text.trim();
      if (t) lines.push(`Assistant: ${clip(t)}`);
    } else if (item.kind === "tool") {
      toolCalls += 1;
      pendingTools.push(item.name);
    }
  }
  flushTools();
  const text = lines.join("\n");
  if (text.length <= TRANSCRIPT_CHARS) return { text, userChars, toolCalls };
  // Too long: keep every user line — the request, corrections and preferences
  // come first in a run and would be the first cut — then the newest of the rest.
  const isUser = (l: string) => l.startsWith("User: ");
  let room = TRANSCRIPT_CHARS - lines.filter(isUser).reduce((n, l) => n + l.length + 1, 0);
  const keep = new Set<number>();
  for (let i = lines.length - 1; i >= 0; i--) {
    const line = lines[i] ?? "";
    if (isUser(line)) keep.add(i);
    else if (room >= line.length + 1) {
      keep.add(i);
      room -= line.length + 1;
    } else room = -1; // the rest stays a contiguous tail
  }
  const out: string[] = [];
  lines.forEach((l, i) => {
    if (keep.has(i)) out.push(l);
    else if (out.at(-1) !== "…") out.push("…");
  });
  const kept = out.join("\n");
  return { text: kept.length > TRANSCRIPT_CHARS ? `…${kept.slice(-TRANSCRIPT_CHARS)}` : kept, userChars, toolCalls };
}

/**
 * Whether a settled run earns a model call, and whether it may write notes:
 * an acknowledgement ("go ahead") with no tools is skipped; tools with only an
 * acknowledgement rewrite the digest and write no notes; 12+ characters of
 * real user text allows notes.
 */
export function worthCapturing(counts: { userChars: number; toolCalls: number }): { capture: boolean; notes: boolean } {
  if (counts.userChars >= 12) return { capture: true, notes: true };
  if (counts.toolCalls > 0) return { capture: true, notes: false };
  return { capture: false, notes: false };
}

/** Existing non-journal chapters as the prompt's table of contents names them. */
export function captureChapters(book: Book, project: string): Array<{ scope: Scope; chapter: string; headings: string[] }> {
  return book
    .chapters([project])
    .filter((c) => c.chapter !== JOURNAL)
    .map((c) => ({ scope: c.scope, chapter: c.chapter, headings: c.sections.map((s) => s.heading) }));
}

/** Existing notes that may overlap the new turns, as pi-book's capture() shows them (bounded, no tool output). */
export function relatedNotes(book: Book, transcript: string, project: string): string[] {
  const chapters = book.chapters([project]).filter((c) => c.chapter !== JOURNAL);
  const chunks = chunkSections(chapters.flatMap((c) => c.sections));
  const { hits } = new KeywordIndex().search(chunks, transcript.slice(-4000), 6);
  return [
    ...new Set(
      hits.flatMap((h) =>
        h.chunk.text
          .split("\n")
          .slice(1)
          .map((l) => (h.chunk.section.chapter === JOURNAL ? `(journal) ${l}` : l)),
      ),
    ),
  ].slice(0, 30);
}

export interface CapturePromptInput {
  transcript: string;
  project: string;
  date?: string;
  notesOn: boolean;
  journalOn: boolean;
  chapters: Array<{ scope: Scope; chapter: string; headings: string[] }>;
  related: string[];
  digest: string[];
  maxBullets?: number;
}

/** pi-book's capture prompt: system text plus the conversation, the book's contents and the reply shape. */
export function capturePrompt(input: CapturePromptInput): { system: string; prompt: string } {
  const base = CODING_SYSTEM;
  const rules = JOURNAL_RULES;
  const system = input.journalOn ? `${base}\n\n${rules.replace("{max}", String(input.maxBullets ?? MAX_JOURNAL_BULLETS))}` : base;
  const reply = input.notesOn
    ? input.journalOn
      ? 'Reply with JSON only: {"ops": [...], "journal": [...] or null}'
      : 'Reply with JSON only: {"ops": [...]}'
    : 'Do not write notes. Reply with JSON only: {"journal": [...] or null}';
  const toc = input.chapters.map((c) => `${c.scope === "user" ? "user" : "project"}:${c.chapter} — ${c.headings.join(" | ")}`);
  const prompt = [
    `Today: ${input.date ?? today()}`,
    `Project id: ${input.project}`,
    ...(input.notesOn
      ? ["", "Existing chapters (scope:chapter — sections):", toc.length ? toc.join("\n") : "(none yet)", "", "Existing notes that may overlap:", input.related.length ? input.related.join("\n") : "(none)"]
      : []),
    ...(input.journalOn ? ["", "This session's journal digest so far:", input.digest.length ? input.digest.map((b) => b.replace(/^- \d{4}-\d{2}-\d{2} · /, "- ")).join("\n") : "(empty)"] : []),
    "",
    "<conversation>",
    input.transcript,
    "</conversation>",
    "",
    reply,
  ].join("\n");
  return { system, prompt };
}

export interface CaptureRead {
  /** Ops that passed the user-claim gate (applyOps still decides refusals and dedupes). */
  ops: Op[];
  /** Add ops dropped because no user words state the preference. */
  refused: Applied[];
  /** Cleaned digest bullets when the reply carried a journal change; undefined when it did not. */
  journal: string[] | undefined;
}

/**
 * Read a capture reply the way pi-book's capture() does: parse ops and journal,
 * refuse inferred preferences, route long facts to the digest, clean and clip.
 */
export function readCapture(
  text: string,
  opts: { notesOn: boolean; journalOn: boolean; transcript: string; digest?: string[]; maxBullets?: number },
): CaptureRead {
  let ops = opts.notesOn ? parseOps(text) : [];
  const refused: Applied[] = [];
  if (opts.notesOn) {
    ops = ops.filter((o) => {
      if (o.op !== "add") return true;
      const claim = USER_CLAIM.test(cleanFact(String(o.text ?? ""))) || PREFERENCE_CHAPTER.test(kebab(o.chapter || ""));
      if (!claim || quoted(String(o.quote ?? ""), opts.transcript)) return true;
      refused.push({ op: o, ok: false, note: "refused: no user words state this preference" });
      return false;
    });
  }
  // An empty list never wipes a digest: models send [] for "nothing new" as often as null.
  let journal = opts.journalOn ? parseJournal(text) : undefined;
  if (journal && !journal.length) journal = undefined;
  // Size routing: a "fact" too long to be a note is session detail — it goes
  // to the digest (when there is one) instead of being lost.
  const long = ops.filter((o): o is Extract<Op, { op: "add" }> => o.op === "add" && cleanFact(String(o.text ?? "")).length > MAX_FACT);
  if (long.length && opts.journalOn) {
    ops = ops.filter((o) => !long.includes(o as Extract<Op, { op: "add" }>));
    journal = [...(journal ?? (opts.digest ?? []).map((b) => b.replace(/^- \d{4}-\d{2}-\d{2} · /, ""))), ...long.map((o) => String(o.text))];
  }
  const bullets = journal
    ?.map((b) => cleanFact(String(b)))
    .filter((b) => b && !looksSecret(b))
    .map((b) => (b.length > MAX_BULLET ? `${b.slice(0, MAX_BULLET - 1)}…` : b))
    .slice(0, opts.maxBullets ?? MAX_JOURNAL_BULLETS);
  return { ops, refused, journal: journal === undefined ? undefined : bullets };
}

/** Existing non-journal chapters for the expiry promotion prompt. */
export function promotionChapters(book: Book, project: string): Array<{ scope: Scope; chapter: string; headings: string[] }> {
  return book
    .chapters([project])
    .filter((c) => c.chapter !== JOURNAL)
    .map((c) => ({ scope: c.scope, chapter: c.chapter, headings: c.sections.map((s) => s.heading) }));
}

/** pi-book's promote prompt: the book's TOC and the digests about to expire. */
export function promotePrompt(input: { chapters: Array<{ scope: Scope; chapter: string; headings: string[] }>; entries: JournalEntry[] }): { system: string; prompt: string } {
  const toc = input.chapters.map((c) => `${c.scope === "user" ? "user" : "project"}:${c.chapter} — ${c.headings.join(" | ")}`);
  const body = input.entries.map((e) => `[${e.heading}]\n${e.bullets.join("\n")}`).join("\n\n");
  const prompt = [
    "Existing chapters (scope:chapter — sections):",
    toc.length ? toc.join("\n") : "(none yet)",
    "",
    "Journal entries about to expire:",
    body,
    "",
    'Reply with JSON only: {"ops": [...]}',
  ].join("\n");
  return { system: PROMOTE_SYSTEM, prompt };
}

/** Read a promotion reply; invalid ops throw so the digests stay for the next start (pi-book's rule). */
export function readPromotion(text: string): Op[] {
  const parsed = JSON.parse(text.slice(text.indexOf("{"), text.lastIndexOf("}") + 1)) as { ops?: unknown };
  const ops = parseOps(text);
  if (!Array.isArray(parsed?.ops) || parsed.ops.length !== ops.length || ops.length > MAX_OPS || ops.some((o) => o.op !== "add")) {
    throw new Error("invalid journal promotion; retained for retry");
  }
  return ops;
}

/** Digests older than ttlDays (0 keeps everything), pi-book's date cutoff. */
export function expiredDigests<T extends { date: string }>(entries: T[], ttlDays: number, now = new Date()): T[] {
  if (!ttlDays) return [];
  const cutoff = new Date(now.getTime() - ttlDays * 86_400_000).toISOString().slice(0, 10);
  return entries.filter((e) => e.date < cutoff);
}

/** A journal heading's title: a credential-shaped title is replaced, as pi-book does. */
export function digestTitle(title: string): string {
  return looksSecret(title) ? "session" : title;
}

// pi-book's memory.ts prompts, copied word for word so the model sees the same contract.
const OPS_FORMAT = `Output format — JSON only, no prose:
{"ops": [
  {"op": "add", "scope": "user" | "project", "chapter": "kebab-case-name", "section": "Short Heading", "text": "one self-contained fact", "quote": "the user's words, for a preference"},
  {"op": "update", "old": "<existing note text, copied>", "text": "the corrected fact"},
  {"op": "delete", "old": "<existing note text, copied>"}
]}
Put a fact in an existing chapter and section when one fits; invent a new one only when none does. Chapter names are broad topics (preferences, environment, workflow, architecture, conventions, decisions, gotchas, commands), not one per fact.
When a new fact changes or contradicts an existing note, "update" that note instead of adding. "delete" only when the conversation says a note is no longer true.
If an existing note already says it, do nothing — do not reword notes that are still correct.
Most conversations contain nothing worth keeping: then reply {"ops": []}.`;

export const CODING_SYSTEM = `You maintain a coding agent's long-term memory: a small book of notes it reads at the start of future sessions. From the conversation, record only facts that will still be true and useful weeks from now.

Keep:
- the user's stated preferences, corrections of the agent, and how they like to work (scope "user" only when it holds in every project; a preference about this project's own code, UI, output or files is scope "project")
- the user's machine, tools and environment when it matters for future work (scope "user")
- project decisions and why, conventions, architecture, non-obvious gotchas, commands that work, constraints (scope "project")
- what the session established, even when the assistant found it: a confirmed root cause, a gotcha, an environment detail, a command that works — once verified, never while it is a guess. Such a finding may also update a note it proves wrong.

Never record:
- what was done in this session, task progress, or plans ("we fixed X", "next we will…") — that is journal material when there is a journal, never a note
- a preference, rule or correction the user did not state: never turn what the assistant did or suggested into "the user wants …"
- anything readable from the code, git history or docs
- guesses, unconfirmed hypotheses, one-off errors, file contents, long lists, measurements that only describe one debugging session
- secrets: keys, tokens, passwords, private URLs with credentials

A preference, rule or correction of the user's needs "quote": the user's own words from the conversation that state it, copied exactly (a short phrase is enough). Without one it is not recorded.

Each fact: one sentence under 200 characters, specific (names, paths, versions), understandable without the conversation. No relative time ("last month", "yesterday"): give the date or leave it out.

${OPS_FORMAT}`;

export const JOURNAL_RULES = `Second tier — the session journal: a short digest of THIS session that the next sessions read to pick up where it stopped. It expires after a few weeks.
- Up to {max} bullets, each starting with Done:, Tried:, Failed:, Decided:, Open: or Next: — name files, commands, errors and reasons.
- It REPLACES the digest so far: keep what still matters from it and fold in what the new turns changed.
- No code, logs or long explanations — the raw session stays searchable.
- Give "journal": null when the new turns change nothing worth resuming from (small talk, a plain question answered).
Notes marked (journal) come from earlier sessions. When one has proven to be a lasting fact — it came up again, or the user confirmed it — also record it as a long-term add.`;

const PROMOTE_SYSTEM = `Journal entries from a coding agent's past sessions are about to expire. Record as long-term notes only what is still a lasting fact: user preferences, project decisions and why, conventions, gotchas, commands that work. Skip progress, finished tasks and anything the notes already cover. Never turn a Done: or Tried: bullet into a preference of the user. Usually there is nothing.

${OPS_FORMAT}`;

const USER_CLAIM =
  /^(?:the )?user (?:wants|prefers|likes|dislikes|asks|asked|insists|expects|requires|chose|approved|rejects|rejected|does not want|doesn't want)\b|^(?:prefers|wants|likes|dislikes)\b/i;
const PREFERENCE_CHAPTER = /^(?:preferences|workflow|style|styling|rules)$/;

