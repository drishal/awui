/**
 * The store over one memory book: pi-book's lock, atomic writes, backups and
 * INDEX regeneration, plus awui's own bounded change log for undo. Every
 * mutation holds the book's `.write.lock` across the whole read-modify-write
 * and records the previous file text under the same lock, so an undo can
 * restore it only while the file still holds the exact post-edit bytes.
 */
import { createHash, randomUUID } from "node:crypto";
import * as fs from "node:fs";
import * as path from "node:path";
import { BOOK_REL, MAX_BOOK_REL, MAX_MEMORY_CHANGE_TEXT, MAX_MEMORY_CHANGES, type MemoryChangeView } from "../../shared/memory.js";
import { writeJsonChecked } from "../state-file.js";
import { Book, type Appendix, type Chapter, type Scope } from "./book.js";
import { applyOps, cleanFact, kebab, MAX_APPENDIX, MAX_FACT, MAX_SUMMARY, today, type Applied, type Op } from "./text.js";
import { looksSecret, REDACT } from "./privacy.js";

/** A change the service asks for that cannot be made. */
export class BookStoreError extends Error {
  constructor(
    readonly code: string,
    message: string,
    readonly status = 422,
  ) {
    super(message);
  }
}

export interface StoredChange {
  id: string;
  at: number;
  kind: MemoryChangeView["kind"];
  rel: string;
  note: string;
  undone: boolean;
  /** Previous file text; null when the file did not exist before (undo removes it). */
  prevText: string | null;
  /** SHA-256 of the file after the change; undo refuses when the file no longer matches. */
  postHash: string;
}

export interface BookStoreOptions {
  /** The state folder's change log file; null keeps changes in memory (tests). */
  changesFile: string | null;
  /** The date the note ops stamp; tests pin it. */
  today?: () => string;
}

function sha256(text: string | null): string {
  return text === null ? "" : createHash("sha256").update(text, "utf8").digest("hex");
}

function validRel(rel: string): boolean {
  return rel.length > 0 && rel.length <= MAX_BOOK_REL && !rel.includes("\0") && !rel.includes("..") && BOOK_REL.test(rel);
}

/** Confine a book-relative path to the root through realpath: `..`, absolute paths and links out refuse. */
export function confine(root: string, rel: string): string {
  if (!validRel(rel)) throw new BookStoreError("bad_rel", "Not a valid book path", 400);
  const realRoot = fs.realpathSync(root);
  const abs = path.resolve(realRoot, rel);
  if (abs !== realRoot && !abs.startsWith(realRoot + path.sep)) throw new BookStoreError("bad_rel", "That path leaves the book", 400);
  // A target that exists must resolve inside the root; a missing target is checked through its parent.
  let cursor = abs;
  while (cursor !== realRoot) {
    try {
      const real = fs.realpathSync(cursor);
      if (real !== realRoot && !real.startsWith(realRoot + path.sep)) throw new BookStoreError("bad_rel", "That path leaves the book", 400);
      return abs;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
      const parent = path.dirname(cursor);
      if (parent === cursor) break;
      cursor = parent;
    }
  }
  return abs;
}

/** True when a rel is a chapter (not an appendix or the index). */
export function isChapterRel(rel: string): boolean {
  return /^(?:user|projects\/[a-z0-9-]+)\/[a-z0-9-]+\.md$/.test(rel);
}

export class BookStore {
  book: Book;
  private changes: StoredChange[] | null = null;
  private changeSerial: Promise<unknown> = Promise.resolve();
  private clock: () => string;

  constructor(root: string, private options: BookStoreOptions) {
    this.book = new Book(root);
    this.clock = options.today ?? today;
  }

  get root(): string {
    return this.book.root;
  }

  /** Create the book folder and layout on first use (0700). Nothing happens until called. */
  ensure(): void {
    this.book.ensure();
  }

  private loadChanges(): StoredChange[] {
    if (this.changes) return this.changes;
    if (!this.options.changesFile) return (this.changes = []);
    try {
      const raw = JSON.parse(fs.readFileSync(this.options.changesFile, "utf8")) as { changes?: unknown };
      const list = Array.isArray(raw.changes) ? raw.changes : [];
      this.changes = list.filter(
        (c): c is StoredChange => !!c && typeof c === "object" && typeof (c as StoredChange).id === "string" && typeof (c as StoredChange).rel === "string",
      );
    } catch {
      this.changes = [];
    }
    return this.changes;
  }

  private saveChanges(): Promise<void> {
    const snapshot = { changes: this.loadChanges().slice(-MAX_MEMORY_CHANGES) };
    this.changeSerial = this.changeSerial.then(() => writeJsonChecked(this.options.changesFile, snapshot)).catch(() => undefined);
    return this.changeSerial as Promise<void>;
  }

  /** Public view of recent changes, newest first. */
  listChanges(): MemoryChangeView[] {
    return [...this.loadChanges()].reverse().map((c) => ({ id: c.id, at: c.at, kind: c.kind, rel: c.rel, note: c.note, undone: c.undone }));
  }

  private hashFile(rel: string): string {
    return sha256(this.book.readText(rel) ?? null);
  }

  /** Run fn under the book lock, creating the layout first. Any lock failure throws and nothing is written. */
  private locked<T>(fn: () => T): T {
    this.ensure();
    return this.book.batch(() => {
      // The batch sets `saved`; reentrant Book methods already see it.
      return fn();
    });
  }

  /**
   * Apply one note op (add/update/delete) and record an undoable change.
   * Refusals from the note rules come back as `{ ok: false, note }` with no change.
   */
  applyNote(input: {
    op: "add" | "update" | "delete";
    rel?: string;
    scope?: Scope;
    project?: string;
    chapter?: string;
    section?: string;
    old?: string;
    text?: string;
  }): { applied: Applied; change: StoredChange | null; rel: string } {
    const root = this.root;
    const project = input.project ?? "";
    return this.locked(() => {
      const projectSet = project ? [project] : [];
      // Resolve which file the op touches before applying, so the previous text is snapshotted under the lock.
      let rel: string;
      if (input.op === "add") {
        const scope: Scope = input.scope === "user" ? "user" : "project";
        if (scope === "project" && !project) {
          return { applied: { op: { op: "add", scope, chapter: input.chapter ?? "", section: input.section ?? "", text: input.text ?? "" }, ok: false, note: "refused: no project here (temp directory)" }, change: null, rel: "" };
        }
        const chapter = kebab(input.chapter || "notes");
        rel = this.book.rel(scope, chapter, scope === "project" ? project : undefined);
      } else {
        const hits = this.book.resolve(input.old ?? "", projectSet);
        if (!hits.length) {
          return { applied: { op: { op: input.op, old: input.old ?? "", ...(input.op === "update" ? { text: input.text ?? "" } : {}) } as Op, ok: false, note: "no matching note" }, change: null, rel: "" };
        }
        if (hits.length > 1) {
          const note = `refused: ${hits.length} notes contain that — quote one in full:\n${hits.map((h) => `  ${h.rel} › ${cleanFact(h.line).slice(0, 120)}`).join("\n")}`;
          return { applied: { op: { op: input.op, old: input.old ?? "", ...(input.op === "update" ? { text: input.text ?? "" } : {}) } as Op, ok: false, note }, change: null, rel: hits[0]?.rel ?? "" };
        }
        rel = hits[0]!.rel;
      }
      const abs = confine(root, rel);
      void abs;
      const prevText = this.book.readText(rel) ?? null;
      const op: Op =
        input.op === "add"
          ? { op: "add", scope: (input.scope as Scope) ?? "user", chapter: input.chapter ?? "", section: input.section ?? "", text: input.text ?? "" }
          : input.op === "update"
            ? { op: "update", old: input.old ?? "", text: input.text ?? "" }
            : { op: "delete", old: input.old ?? "" };
      const [applied] = applyOps(this.book, [op], project, { date: this.clock() });
      if (!applied) throw new BookStoreError("op_failed", "The note operation produced no result");
      if (!applied.ok) return { applied, change: null, rel };
      if (prevText !== null && this.book.readText(rel) === prevText) {
        // The op was accepted but changed nothing on disk (e.g. duplicate add).
        return { applied: { ...applied, ok: false, note: "already recorded" }, change: null, rel };
      }
      const change = this.record("edit", rel, applied.note, prevText);
      return { applied, change, rel };
    });
  }

  private record(kind: StoredChange["kind"], rel: string, note: string, prevText: string | null): StoredChange {
    const list = this.loadChanges();
    const change: StoredChange = {
      id: randomUUID(),
      at: Date.now(),
      kind,
      rel,
      note: note.slice(0, 300),
      undone: false,
      prevText: prevText === null ? null : prevText.slice(0, MAX_MEMORY_CHANGE_TEXT),
      postHash: this.hashFile(rel),
    };
    list.push(change);
    while (list.length > MAX_MEMORY_CHANGES) list.shift();
    void this.saveChanges();
    return change;
  }

  /** Save an appendix; refusals come back as a sentence. */
  saveAppendix(input: { scope: Scope; project?: string; title: string; summary: string; body: string }): { ok: boolean; note: string; rel: string; change: StoredChange | null } {
    const project = input.project ?? "";
    const summary = cleanFact(input.summary);
    const title = (input.title || summary).replace(/[#\n]/g, " ").trim().slice(0, 80);
    const body = input.body.trim();
    if (input.scope === "project" && !project) return { ok: false, note: "refused: no project here (temp directory)", rel: "", change: null };
    if (!summary) return { ok: false, note: "refused: an appendix needs a one-line summary", rel: "", change: null };
    if (summary.length > MAX_SUMMARY) return { ok: false, note: `refused: summary over ${MAX_SUMMARY} chars`, rel: "", change: null };
    if (!body) return { ok: false, note: "refused: empty body", rel: "", change: null };
    if (body.length > MAX_APPENDIX) return { ok: false, note: `refused: body over ${MAX_APPENDIX} chars — keep the lines that matter`, rel: "", change: null };
    if (looksSecret(summary) || looksSecret(input.title) || looksSecret(body.replace(REDACT, "[redacted]"))) return { ok: false, note: "refused: looks like a credential", rel: "", change: null };
    const redacted = body.replace(REDACT, "[redacted]");
    const rel = this.book.appendixRel(input.scope, kebab(title), input.scope === "project" ? project : undefined);
    return this.locked(() => {
      const prevText = this.book.readText(rel) ?? null;
      const { rel: savedRel, replaced } = this.book.writeAppendix(input.scope, title, summary, redacted, { project: input.scope === "project" ? project : undefined, date: this.clock() });
      this.book.writeIndex();
      const change = this.record("appendix-save", savedRel, `${replaced ? "replaced" : "saved"} ${savedRel}`, prevText);
      return { ok: true, note: `${replaced ? "replaced" : "saved"} ${savedRel}`, rel: savedRel, change };
    });
  }

  /** Delete an appendix, saving its text to .history/ and the change log. */
  removeAppendix(rel: string): { ok: boolean; note: string; change: StoredChange | null } {
    return this.locked(() => {
      confine(this.root, rel);
      const prevText = this.book.readText(rel) ?? null;
      if (prevText === null) return { ok: false, note: "no such appendix", change: null };
      this.book.removeAppendix(rel);
      this.book.writeIndex();
      const change = this.record("appendix-delete", rel, `deleted ${rel}`, prevText);
      return { ok: true, note: `deleted ${rel}`, change };
    });
  }

  /**
   * Undo one recorded change under the lock. Refuses when the change is already
   * undone, was pruned, or the file changed since the edit (the post hash differs).
   */
  undo(changeId: string): { rel: string; text: string | null; change: StoredChange } {
    return this.locked(() => {
      const list = this.loadChanges();
      const at = list.findIndex((c) => c.id === changeId);
      if (at < 0) throw new BookStoreError("no_change", "No such memory change: it may have been pruned", 404);
      const change = list[at]!;
      if (change.undone) throw new BookStoreError("already_undone", "That change is already undone", 409);
      const current = this.hashFile(change.rel);
      if (current !== change.postHash) throw new BookStoreError("changed_since", "The chapter changed since, so Undo cannot put it back safely", 409);
      if (change.prevText === null) {
        // The chapter did not exist before: remove it, unless it was an appendix deletion's reverse (always has prevText).
        const abs = confine(this.root, change.rel);
        const backupDir = path.join(this.root, ".history", path.dirname(change.rel));
        fs.mkdirSync(backupDir, { recursive: true, mode: 0o700 });
        if (fs.existsSync(abs)) {
          const stamp = new Date().toISOString().replace(/[:.]/g, "-");
          fs.writeFileSync(path.join(backupDir, `${path.basename(change.rel, ".md")}.${stamp}.md`), this.book.readText(change.rel) ?? "", { mode: 0o600 });
          fs.rmSync(abs, { force: true });
        }
      } else {
        this.book.replaceChapter(change.rel, change.prevText);
      }
      this.book.writeIndex();
      change.undone = true;
      void this.saveChanges();
      const text = this.book.readText(change.rel) ?? null;
      return { rel: change.rel, text, change };
    });
  }

  // ---- Reads (no lock: every file is replaced atomically) ----

  chapters(projects?: string[]): Chapter[] {
    return this.book.chapters(projects);
  }

  appendices(projects?: string[]): Appendix[] {
    return this.book.appendices(projects);
  }

  readChapter(rel: string): { text: string; hash: string } | null {
    if (!fs.existsSync(this.root)) return null;
    const abs = confine(this.root, rel);
    let text: string;
    try {
      if (!fs.statSync(abs).isFile()) return null;
      text = fs.readFileSync(abs, "utf8");
    } catch {
      return null;
    }
    const capped = text.length > 64 * 1024 ? text.slice(0, 64 * 1024) : text;
    return { text: capped, hash: sha256(text) };
  }

  /** One stored note as findable: resolve a hit line back to the whole text. */
  static factOf(line: string): string {
    return cleanFact(line);
  }
}
