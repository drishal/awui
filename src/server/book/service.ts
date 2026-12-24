/**
 * The memory book's server service: config resolution, status, listing,
 * keyword search, chapter reads, note and appendix writes, and the change log
 * with undo. Every write goes through BookStore's flock; every read is
 * lock-free because files are replaced whole. Memory is off by default and
 * nothing is created on disk until a write happens while it is on.
 */
import * as fs from "node:fs";
import * as path from "node:path";
import { ChatError } from "../chats/chat.js";
import { BOOK_REL, MAX_BOOK_REL, MAX_MEMORY_CHAPTERS, MAX_MEMORY_HITS, expandHomePath, type MemoryAppendixRow, type MemoryCaptureStatus, type MemoryChangeView, type MemoryChapterRow, type MemoryChapterText, type MemoryHitRow, type MemoryList, type MemoryNoteResult, type MemoryScope, type MemoryStatus, type MemoryUndoResult } from "../../shared/memory.js";
import type { UserConfig } from "../user-config.js";
import { BookStore, BookStoreError } from "./store.js";
import { bulletUnits, chunkSections, KeywordIndex } from "./search.js";
import { JOURNAL, projectId } from "./book.js";
import { Archive } from "./archive.js";
import { recall } from "./recall.js";
import { runMemoryTool, type MemoryArgs } from "./tool.js";

export interface BookServiceOptions {
  /** config.yml as it is now (re-read per request); undefined when no settings folder. */
  config: () => UserConfig | undefined;
  /** Environment for PI_MEMORY_DIR and PI_CODING_AGENT_DIR (the server's startup env). */
  env: NodeJS.ProcessEnv;
  home: string;
  /** awui's own state folder, for the UI change log; null keeps it in memory. */
  stateDir: string | null;
  /** Where a failed change-log save is reported; the server's logger when absent. */
  log?: (message: string) => void;
  /** The capture queue's status, or absent when capture is not wired (tests). */
  captureStatus?: () => MemoryCaptureStatus;
}

export interface ResolvedBook {
  enabled: boolean;
  dir: string;
}

const PROJECT_PATTERN = /^[a-z0-9][a-z0-9-]{0,47}$/;

function readPiBookDir(agentDir: string): string | null {
  try {
    const raw = JSON.parse(fs.readFileSync(path.join(agentDir, "pi-book.json"), "utf8")) as { dir?: unknown };
    return typeof raw.dir === "string" && raw.dir.trim() ? raw.dir.trim() : null;
  } catch {
    return null;
  }
}

/** Chapters over 64 KB under the book: listed as a count, never cut. */
function countOversized(dir: string): number {
  let count = 0;
  const scan = (sub: string) => {
    let names: string[] = [];
    try {
      names = fs.readdirSync(path.join(dir, sub)).filter((n) => n.endsWith(".md"));
    } catch {
      return;
    }
    for (const name of names) {
      try {
        if (fs.statSync(path.join(dir, sub, name)).size > 64 * 1024) count++;
      } catch {
        // A vanished file is not oversized.
      }
    }
  };
  scan("user");
  let projects: string[] = [];
  try {
    projects = fs.readdirSync(path.join(dir, "projects"));
  } catch {
    // No projects yet.
  }
  for (const id of projects) scan(`projects/${id}`);
  return count;
}

/** Pi's agent folder: PI_CODING_AGENT_DIR, else ~/.pi/agent (the same rule pi and pi-book use). */
export function piAgentDir(env: NodeJS.ProcessEnv, home: string): string {
  return env.PI_CODING_AGENT_DIR || path.join(home, ".pi", "agent");
}

/** The book root, by pi-book's loadConfig order (read-only; never creates anything). */
export function resolveBookDir(config: UserConfig | undefined, env: NodeJS.ProcessEnv, home: string): string {
  if (env.PI_MEMORY_DIR) return expandHomePath(env.PI_MEMORY_DIR, home);
  const configured = config?.memory?.dir?.trim();
  if (configured) return expandHomePath(configured, home);
  const agentDir = piAgentDir(env, home);
  const fromBook = readPiBookDir(agentDir);
  if (fromBook) return expandHomePath(fromBook, home);
  return path.join(agentDir, "book");
}

/** How long a folder's project id is trusted: finding it runs git, and every first prompt and memory call asks. */
const PROJECT_TTL_MS = 60_000;

/** The chat a tool call or a recall is for, as far as memory cares. */
export interface MemoryCaller {
  cwd: string;
  nativeId: string | null;
}

export class BookService {
  private stores = new Map<string, BookStore>();
  private projects = new Map<string, { id: string; at: number }>();
  private archive: Archive | null = null;
  private index = new KeywordIndex();
  /** Called after a project's first recall while memory is on: the expiry pass hangs here. */
  onProjectUsed?: (project: string) => void;
  /** The capture queue's status, wired by the app after both exist. */
  captureStatus?: () => MemoryCaptureStatus;

  constructor(private options: BookServiceOptions) {
    this.captureStatus = options.captureStatus;
  }

  /** Memory is off unless config.yml turns it on. */
  enabled(): boolean {
    return this.options.config()?.memory?.enabled === true;
  }

  resolve(): ResolvedBook {
    return { enabled: this.enabled(), dir: resolveBookDir(this.options.config(), this.options.env, this.options.home) };
  }

  private storeFor(dir: string): BookStore {
    let store = this.stores.get(dir);
    if (!store) {
      // Clear the cached instance when the file is gone (a deleted temp folder in a test).
      store = new BookStore(dir, {
        changesFile: this.options.stateDir ? path.join(this.options.stateDir, "book-changes.json") : null,
        ...(this.options.log ? { log: this.options.log } : {}),
      });
      this.stores.set(dir, store);
    }
    return store;
  }

  private active(): { dir: string; store: BookStore; project?: string } {
    if (!this.enabled()) throw new ChatError(409, "memory_off", "Memory is off. Turn it on in config.yml (memory.enabled: true).");
    const dir = this.resolve().dir;
    return { dir, store: this.storeFor(dir) };
  }

  private projectOf(cwd: string): string {
    const known = this.projects.get(cwd);
    if (known && Date.now() - known.at < PROJECT_TTL_MS) return known.id;
    const id = projectId(cwd);
    if (this.projects.size > 500) this.projects.clear();
    this.projects.set(cwd, { id, at: Date.now() });
    return id;
  }

  /** A chat folder's project id, cached like every other caller's. */
  projectFor(cwd: string): string {
    return this.projectOf(cwd);
  }

  /** The store and project a capture for this folder writes to; null while memory is off. */
  captureAccess(cwd: string): { store: BookStore; project: string } | null {
    if (!this.enabled()) return null;
    return { store: this.storeFor(this.resolve().dir), project: this.projectOf(cwd) };
  }

  /** The book store the expiry pass works on; null while memory is off. */
  captureStore(): BookStore | null {
    if (!this.enabled()) return null;
    return this.storeFor(this.resolve().dir);
  }

  /** The `memory` tool, for one chat. What the book refuses comes back as a sentence the model can act on. */
  tool(args: MemoryArgs, caller: MemoryCaller): string {
    const { store } = this.active();
    this.archive ??= new Archive(path.join(piAgentDir(this.options.env, this.options.home), "sessions"));
    try {
      return runMemoryTool(args, { store, archive: this.archive, project: this.projectOf(caller.cwd), nativeId: caller.nativeId });
    } catch (error) {
      const known = BookService.wire(error);
      if (known) return `Not done — ${known.message}`;
      throw error;
    }
  }

  /** The hidden block of earlier notes for a prompt, or "" (memory off, an empty book, nothing to say). Never throws: a prompt goes out either way. */
  recallFor(prompt: string, caller: MemoryCaller): string {
    try {
      if (!this.enabled()) return "";
      const { dir, store } = this.active();
      const project = this.projectOf(caller.cwd);
      if (project) this.onProjectUsed?.(project);
      if (!fs.existsSync(dir)) return "";
      return recall(store.book, prompt, project, caller.nativeId ? { sid: caller.nativeId } : {});
    } catch (error) {
      this.options.log?.(`memory: recall failed: ${(error as Error).message}`);
      return "";
    }
  }

  /** A store error as the wire's ChatError; a lock timeout/missing flock is 503 memory_busy. */
  private static wire(error: unknown): ChatError | null {
    if (error instanceof BookStoreError) return new ChatError(error.status, error.code, error.message);
    if (error instanceof Error && (error as { code?: unknown }).code === "memory_busy") return new ChatError(503, "memory_busy", error.message);
    return null;
  }

  private checkProject(project: string | undefined): string | undefined {
    if (project === undefined || project === "") return undefined;
    if (!PROJECT_PATTERN.test(project)) throw new ChatError(400, "bad_project", "A project id is lowercase letters, digits, or '-', at most 48 characters");
    return project;
  }

  private checkRel(rel: string): string {
    if (!rel || rel.length > MAX_BOOK_REL || rel.includes("\0") || rel.includes("..") || !BOOK_REL.test(rel)) throw new ChatError(400, "bad_rel", "Not a valid book path");
    return rel;
  }

  private scopeProjects(scope: MemoryScope | "all" | undefined, project: string | undefined): string[] | undefined {
    if (scope === "user") return [];
    if (scope === "project") return project ? [project] : [];
    return project ? [project] : undefined;
  }

  status(): MemoryStatus {
    const { enabled, dir } = this.resolve();
    const base = {
      enabled,
      embeddings: { enabled: false as const, reason: "embeddings are not part of this phase (BM25 keywords only)" },
      recall: { enabled: true, budgetTokens: 600, maxChars: 4800 },
      capture: this.captureStatus?.() ?? { available: false, reason: "Automatic memory capture is off.", usedThisHour: 0 },
      web: { enabled: false },
    };
    if (!enabled) {
      return { ...base, path: "", oversized: 0, chapters: 0, notes: 0, journalDigests: 0, appendices: 0 };
    }
    const store = this.storeFor(dir);
    const chapters = fs.existsSync(dir) ? store.chapters() : [];
    const appendices = fs.existsSync(dir) ? store.appendices() : [];
    const notes = chapters.reduce((n, c) => n + c.sections.reduce((m, s) => m + s.text.split("\n").slice(1).filter((l) => l.startsWith("- ")).length, 0), 0);
    const journalDigests = chapters.filter((c) => c.chapter === JOURNAL && c.scope === "project").reduce((n, c) => n + c.sections.length, 0);
    const oversized = countOversized(dir);
    return { ...base, path: dir, oversized, chapters: chapters.length, notes, journalDigests, appendices: appendices.length };
  }

  list(input: { project?: string; scope?: "user" | "project" | "all"; query?: string }): MemoryList {
    const { dir, store } = this.active();
    const project = this.checkProject(input.project);
    if (!fs.existsSync(dir)) return { chapters: [], appendices: [], ...(input.query ? { hits: [] } : {}) };
    const projects = this.scopeProjects(input.scope, project);
    const chapters = store.chapters(projects);
    // The browser's project scope is that project's own book: no You chapters in its tree or searches.
    const scopedChapters = input.scope === "project" ? chapters.filter((chapter) => chapter.scope === "project" && (!project || chapter.project === project)) : chapters;
    const appendices = store.appendices(projects);
    const chapterRows: MemoryChapterRow[] = scopedChapters.slice(0, MAX_MEMORY_CHAPTERS).map((c) => ({
      rel: c.rel,
      scope: c.scope,
      ...(c.project ? { project: c.project } : {}),
      chapter: c.chapter,
      title: c.title,
      summary: c.summary,
      sections: c.sections.map((s) => s.heading),
      notes: c.sections.reduce((n, s) => n + s.text.split("\n").slice(1).filter((l) => l.startsWith("- ")).length, 0),
    }));
    const appendixRows: MemoryAppendixRow[] = appendices.slice(0, MAX_MEMORY_CHAPTERS).map((a) => ({
      rel: a.rel,
      scope: a.scope,
      ...(a.project ? { project: a.project } : {}),
      summary: a.summary,
      date: a.date,
    }));
    let hits: MemoryHitRow[] | undefined;
    if (input.query !== undefined && input.query !== "") {
      const sections = scopedChapters.flatMap((c) => c.sections);
      const chunks = [...chunkSections(sections), ...bulletUnits(sections)];
      const result = this.index.search(chunks, input.query, MAX_MEMORY_HITS);
      hits = result.hits.map((h) => ({
        rel: h.chunk.section.rel,
        section: h.chunk.section.heading,
        text: (h.chunk.line !== undefined ? (h.chunk.text.split("\n")[1] ?? "") : h.chunk.text).slice(0, 2000),
        score: Math.round(h.score * 1e6) / 1e6,
      }));
    }
    return { chapters: chapterRows, appendices: appendixRows, ...(hits ? { hits } : {}) };
  }

  chapter(rel: string): MemoryChapterText {
    const { dir, store } = this.active();
    this.checkRel(rel);
    if (!fs.existsSync(dir)) throw new ChatError(404, "no_chapter", "No such chapter or appendix");
    let file: { text: string; hash: string } | null;
    try {
      file = store.readChapter(rel);
    } catch (error) {
      throw BookService.wire(error) ?? error;
    }
    if (!file) throw new ChatError(404, "no_chapter", "No such chapter or appendix");
    return { rel, text: file.text, hash: file.hash };
  }

  note(input: { op: "add" | "update" | "delete"; rel?: string; scope?: MemoryScope; project?: string; chapter?: string; section?: string; old?: string; text?: string }): MemoryNoteResult {
    const { store } = this.active();
    let project = this.checkProject(input.project) ?? "";
    if (input.rel !== undefined) {
      this.checkRel(input.rel);
      if (!/^(?:user|projects\/[a-z0-9-]+)\/[a-z0-9-]+\.md$/.test(input.rel)) throw new ChatError(400, "bad_rel", "A note lives in a chapter, not an appendix or the index");
      // A rel pins the chapter: its scope and project come from the path, not the caller's fields.
      if (input.op !== "add") project = input.rel.startsWith("projects/") ? (input.rel.split("/")[1] ?? "") : "";
    }
    try {
      const result = store.applyNote({ ...input, project });
      const change = result.change;
      return {
        ok: result.applied.ok,
        rel: result.rel,
        note: result.applied.note,
        changeId: change?.id ?? null,
        undo: change ? { id: change.id, at: change.at, kind: change.kind, rel: change.rel, note: change.note, undone: change.undone } : null,
      };
    } catch (error) {
      throw BookService.wire(error) ?? error;
    }
  }

  saveAppendix(input: { scope: MemoryScope; project?: string; title: string; summary: string; text: string }): { ok: boolean; rel: string; note: string; changeId: string | null; undo: MemoryChangeView | null } {
    const { store } = this.active();
    const project = this.checkProject(input.project) ?? "";
    try {
      const result = store.saveAppendix({ scope: input.scope, project: input.scope === "project" ? project : undefined, title: input.title ?? "", summary: input.summary, body: input.text });
      const change = result.change;
      return { ok: result.ok, rel: result.rel, note: result.note, changeId: change?.id ?? null, undo: change ? { id: change.id, at: change.at, kind: change.kind, rel: change.rel, note: change.note, undone: change.undone } : null };
    } catch (error) {
      throw BookService.wire(error) ?? error;
    }
  }

  deleteAppendix(rel: string): { ok: boolean; note: string; changeId: string | null; undo: MemoryChangeView | null } {
    const { store } = this.active();
    this.checkRel(rel);
    if (!/\/appendix\/[a-z0-9-]+\.md$/.test(rel)) throw new ChatError(400, "bad_rel", "That path is not an appendix");
    try {
      const result = store.removeAppendix(rel);
      if (!result.ok) throw new ChatError(404, "no_appendix", "No such appendix");
      const change = result.change;
      return { ok: true, note: result.note, changeId: change?.id ?? null, undo: change ? { id: change.id, at: change.at, kind: change.kind, rel: change.rel, note: change.note, undone: change.undone } : null };
    } catch (error) {
      throw BookService.wire(error) ?? error;
    }
  }

  changes(): { changes: MemoryChangeView[] } {
    const { store } = this.active();
    return { changes: store.listChanges() };
  }

  undo(id: string): MemoryUndoResult {
    const { store } = this.active();
    if (!/^[0-9a-f-]{8,64}$/.test(id)) throw new ChatError(400, "bad_change", "Not a valid change id");
    try {
      const result = store.undo(id);
      const c = result.change;
      return { ok: true, rel: result.rel, text: result.text, state: { id: c.id, at: c.at, kind: c.kind, rel: c.rel, note: c.note, undone: c.undone } };
    } catch (error) {
      throw BookService.wire(error) ?? error;
    }
  }
}
