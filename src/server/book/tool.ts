/**
 * The `memory` tool every awui harness gets: pi-book's own tool, action for action
 * and word for word, over the same book, so a model reads and writes one memory
 * whichever harness it runs in. The project is the calling chat's, never an
 * argument: a chat can search every project but changes and reads only its own
 * and the notes about the person.
 */
import * as fs from "node:fs";
import { z } from "zod";
import type { Archive } from "./archive.js";
import { looksSecret } from "./privacy.js";
import { findAppendices, readUnits } from "./recall.js";
import type { BookStore } from "./store.js";
import { MAX_APPENDIX, MAX_FACT, MAX_SUMMARY } from "./text.js";

export const MEMORY_ACTIONS = ["search", "read", "write", "update", "delete", "appendix", "history", "move"] as const;
const WRITES = new Set<string>(["write", "update", "delete", "appendix", "move"]);
export const memoryWrites = (action: string): boolean => WRITES.has(action);

const DEFAULT_BUDGET = 800;
const MIN_BUDGET = 100;
export const MAX_BUDGET = 4000;
const SEARCH_APPENDICES = 4;
const DEFAULT_HISTORY = 4;
export const MAX_HISTORY = 10;
/** A chapter as one tool result: the store reads up to 64 KB, more than a model should be handed at once. */
const MAX_READ_CHARS = 32 * 1024;
/** How long a history search may read session files; what it found by then is the answer. */
const HISTORY_MS = 5_000;

/** Longer than the notes' own limits, so an over-long note is refused by the note rules, in their words. */
export const memorySchema = z
  .object({
    action: z.enum(MEMORY_ACTIONS),
    query: z.string().max(2_000).optional(),
    path: z.string().max(300).optional(),
    scope: z.enum(["user", "project"]).optional(),
    chapter: z.string().max(120).optional(),
    section: z.string().max(200).optional(),
    text: z.string().max(MAX_APPENDIX * 2).optional(),
    title: z.string().max(300).optional(),
    summary: z.string().max(MAX_SUMMARY * 4).optional(),
    old: z.string().max(MAX_FACT * 4).optional(),
    to: z.string().max(120).optional(),
    budget: z.number().optional(),
    allProjects: z.boolean().optional(),
    k: z.number().optional(),
  })
  .strict();
export type MemoryArgs = z.infer<typeof memorySchema>;

const clamp = (value: number | undefined, fallback: number, min: number, max: number) => Math.round(Math.min(Math.max(value ?? fallback, min), max));

export interface MemoryToolContext {
  store: BookStore;
  archive: Archive;
  /** The calling chat's project id; "" in a temp folder, which has none. */
  project: string;
  /** The calling chat's own Pi session, left out of its history search: that text is already in front of it. */
  nativeId: string | null;
}

/** Run one memory call. Every answer is a sentence or the notes themselves; a refusal of the note rules is one too. */
export function runMemoryTool(args: MemoryArgs, ctx: MemoryToolContext): string {
  const text = answer(args, ctx);
  return looksSecret(text) ? "Memory output withheld: credential-shaped text." : text;
}

function answer(args: MemoryArgs, { store, archive, project, nativeId }: MemoryToolContext): string {
  const book = store.book;
  const has = fs.existsSync(store.root);
  switch (args.action) {
    case "search": {
      if (!args.query) return "search needs a query";
      const projects = args.allProjects ? undefined : project ? [project] : [];
      const found = readUnits(book, args.query, projects, { budgetTokens: clamp(args.budget, DEFAULT_BUDGET, MIN_BUDGET, MAX_BUDGET), unit: "bullet" });
      const appendices = findAppendices(book, args.query, projects, SEARCH_APPENDICES);
      if (!found.groups.length && !appendices.length) {
        if (args.allProjects) return "No matching notes in any project.";
        // Say when another project has chapters, so a miss of scope is not read as an empty book.
        const others = [...new Set(book.chapters().flatMap((c) => (c.scope === "project" && c.project && c.project !== project ? [c.project] : [])))].slice(0, 30);
        return others.length ? `No matching notes in this project. Other projects in the book: ${others.join(", ")} — search all with allProjects: true.` : "No matching notes in this project. No other projects in the book yet.";
      }
      const body = found.groups.map((g) => `[${g.section.rel} › ${g.section.heading}]\n${g.lines.join("\n")}`);
      if (appendices.length) body.push(`Appendices (read the path for the full text):\n${appendices.map((a) => `- ${a.rel} — ${a.summary}`).join("\n")}`);
      return `${body.join("\n\n")}${args.allProjects ? "\n\n(searched across all projects)" : ""}`;
    }
    case "history": {
      if (!args.query) return "history needs a query";
      if (!project) return "No project here (temp directory): past sessions are searched per project.";
      const hits = archive.search(args.query, project, clamp(args.k, DEFAULT_HISTORY, 1, MAX_HISTORY), nativeId ?? undefined, Date.now() + HISTORY_MS);
      return hits.length ? hits.map((h) => `[${h.date} · ${h.file}]\n${h.text}`).join("\n\n---\n\n") : "No past session matches.";
    }
    case "read": {
      const rel = (args.path ?? "INDEX").replace(/^\/+/, "").replace(/#.*$/, "");
      const index = rel === "INDEX" || rel === "INDEX.md";
      if (!index && !inScope(rel, project)) return `${rel} is not a chapter in scope (user/…${project ? ` or projects/${project}/…` : ""})`;
      const file = has ? store.readChapter(index ? "INDEX.md" : rel) : null;
      if (!file) return index ? "The book is empty." : `No chapter ${rel}. Read "INDEX" for the list.`;
      return file.text.length > MAX_READ_CHARS ? `${file.text.slice(0, MAX_READ_CHARS)}\n\n(cut at ${MAX_READ_CHARS / 1024} KB: search finds the rest)` : file.text;
    }
    case "appendix": {
      const saved = store.saveAppendix({ scope: args.scope ?? "project", project, title: args.title ?? "", summary: args.summary ?? "", body: args.text ?? "" });
      return saved.ok ? `Appendix ${saved.note}` : `Not saved — ${saved.note}`;
    }
    case "move": {
      const rel = (args.path ?? "").replace(/^\/+/, "");
      const to = (args.to ?? "").trim().replace(/^projects\//, "");
      if (!rel || !to) return 'move needs path (e.g. "projects/shadow-50f3b0/system-state.md") and to ("machine" or a project id)';
      if (!/^projects\/[^/]+\/[^/]+\.md$/.test(rel)) return `${rel} is not a project chapter (expected projects/<id>/<chapter>.md)`;
      if (!project || !inScope(rel, project)) return `${rel} is another project's: a chapter is moved from its own project${project ? ` (projects/${project}/…)` : ""}`;
      if (!/^[a-z0-9][a-z0-9-]{0,47}$/.test(to)) return `${to} is not a project id (lowercase letters, digits, "-")`;
      if (to === project) return `Already in ${rel}.`;
      const moved = store.moveChapter(rel, to);
      return moved ? `Moved ${rel} → ${moved}` : "Not moved: chapter missing, target occupied, or bad path";
    }
    case "delete":
      if (args.path) {
        const rel = args.path.replace(/^\/+/, "");
        if (!/^(?:user|projects\/[^/]+)\/appendix\/[^/]+\.md$/.test(rel) || !inScope(rel, project)) return `${rel} is not an appendix in scope`;
        return store.removeAppendix(rel).ok ? `Deleted ${rel} (previous text kept in .history/)` : `No appendix ${rel}`;
      }
      return note(store.applyNote({ op: "delete", project, old: args.old ?? "" }).applied, "Deleted");
    case "update":
      return note(store.applyNote({ op: "update", project, old: args.old ?? "", text: args.text ?? "" }).applied, "Updated");
    case "write":
      return note(store.applyNote({ op: "add", scope: args.scope ?? "project", project, chapter: args.chapter ?? "notes", section: args.section ?? "Notes", text: args.text ?? "" }).applied, "Recorded");
  }
}

function note(applied: { ok: boolean; note: string }, done: string): string {
  return applied.ok ? `${done}: ${applied.note}` : `Not changed — ${applied.note}`;
}

/** The notes about the person, or the calling chat's own project. */
function inScope(rel: string, project: string): boolean {
  return !rel.includes("..") && (rel.startsWith("user/") || (project !== "" && rel.startsWith(`projects/${project}/`)));
}
