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
import { Book, type Appendix, type Chapter, type JournalEntry, type Scope } from "./book.js";
import { applyOps, cleanFact, kebab, MAX_APPENDIX, MAX_FACT, MAX_OPS, MAX_SUMMARY, today, type Applied, type Op } from "./text.js";
import { expiredDigests } from "./capture.js";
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
  /** Previous file text; null when the file did not exist before (undo removes it). Never cut. */
  prevText: string | null;
  /** SHA-256 of the file after the change; undo refuses when the file no longer matches. */
  postHash: string;
  /** The book root this change was made in (stored only, never sent to a client). */
  root: string;
}

/** The book root's real path: both servers store this, so a moved memory.dir hides old changes. */
function rootKey(root: string): string {
  try {
    return fs.realpathSync(root);
  } catch {
    return root;
  }
}

export interface BookStoreOptions {
  /** The state folder's change log file; null keeps changes in memory (tests). */
  changesFile: string | null;
  /** The date the note ops stamp; tests pin it. */
  today?: () => string;
  /** Where a failed change-log save is reported; the server's logger by default. */
  log?: (message: string) => void;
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

/** A rel operand must be a valid chapter path; anything else is refused before use. */
function confinedRel(rel: string): void {
  if (!validRel(rel)) throw new BookStoreError("bad_rel", "Not a valid book path", 400);
}

export class BookStore {
  book: Book;
  /** In-memory changes when the store has no log file (tests). */
  private memoryChanges: StoredChange[] = [];
  private clock: () => string;
  private log: (message: string) => void;

  constructor(root: string, private options: BookStoreOptions) {
    this.book = new Book(root);
    this.clock = options.today ?? today;
    this.log = options.log ?? ((message) => console.error(message));
  }

  get root(): string {
    return this.book.root;
  }

  /** Create the book folder and layout on first use (0700). Nothing happens until called. */
  ensure(): void {
    this.book.ensure();
  }

  /** Read the change log fresh from disk; a missing or broken file reads as empty. */
  private loadChanges(): StoredChange[] {
    if (!this.options.changesFile) return this.memoryChanges;
    try {
      const raw = JSON.parse(fs.readFileSync(this.options.changesFile, "utf8")) as { changes?: unknown };
      const list = Array.isArray(raw.changes) ? raw.changes : [];
      return list.filter(
        (c): c is StoredChange => !!c && typeof c === "object" && typeof (c as StoredChange).id === "string" && typeof (c as StoredChange).rel === "string" && typeof (c as StoredChange).root === "string",
      );
    } catch {
      return [];
    }
  }

  /** Write the log; a failed save is logged on the server and never fails an edit already written. */
  private writeChanges(list: StoredChange[]): void {
    if (!this.options.changesFile) {
      this.memoryChanges = list;
      return;
    }
    const file = this.options.changesFile;
    try {
      const dir = path.dirname(file);
      fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
      const tmp = `${file}.${process.pid}.${randomUUID()}.tmp`;
      fs.writeFileSync(tmp, JSON.stringify({ changes: list.slice(-MAX_MEMORY_CHANGES) }), { mode: 0o600 });
      fs.renameSync(tmp, file);
    } catch (error) {
      this.log(`memory: could not save the book change log: ${(error as Error).message}`);
    }
  }

  /** Public view of recent changes for this book, newest first. */
  listChanges(): MemoryChangeView[] {
    const root = rootKey(this.root);
    const list = this.loadChanges().filter((c) => !c.root || c.root === root);
    return list.reverse().map((c) => ({ id: c.id, at: c.at, kind: c.kind, rel: c.rel, note: c.note, undone: c.undone }));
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
    // A rel on update/delete (or add) pins the chapter and takes its scope and project from it.
    let project = input.project ?? "";
    if (input.rel && input.op !== "add") {
      confinedRel(input.rel);
      if (input.rel.startsWith("projects/")) project = input.rel.split("/")[1] ?? "";
      else project = "";
    }
    return this.locked(() => {
      const projectSet = project ? [project] : [];
      // Resolve which file the op touches before applying, so the previous text is snapshotted under the lock.
      let rel: string;
      if (input.op === "add") {
        const scope: Scope = input.scope === "user" ? "user" : "project";
        if (scope === "project" && !project) {
          return { applied: { op: { op: "add", scope, chapter: input.chapter ?? "", section: input.section ?? "", text: input.text ?? "" }, ok: false, note: "refused: no project here (temp directory)" }, change: null, rel: "" };
        }
        rel = input.rel && isChapterRel(input.rel) ? input.rel : this.book.rel(scope, kebab(input.chapter || "notes"), scope === "project" ? project : undefined);
      } else {
        const hits = input.rel ? this.book.resolveIn(input.old ?? "", projectSet, input.rel) : this.book.resolve(input.old ?? "", projectSet);
        if (!hits.length) {
          return { applied: { op: { op: input.op, old: input.old ?? "", ...(input.op === "update" ? { text: input.text ?? "" } : {}) } as Op, ok: false, note: "no matching note" }, change: null, rel: "" };
        }
        if (hits.length > 1) {
          const note = `refused: ${hits.length} notes contain that — quote one in full:\n${hits.map((h) => `  ${h.rel} › ${cleanFact(h.line).slice(0, 120)}`).join("\n")}`;
          return { applied: { op: { op: input.op, old: input.old ?? "", ...(input.op === "update" ? { text: input.text ?? "" } : {}) } as Op, ok: false, note }, change: null, rel: hits[0]?.rel ?? "" };
        }
        rel = hits[0]!.rel;
      }
      confinedRel(rel);
      confine(root, rel);
      const prevText = this.book.readText(rel) ?? null;
      const chapter = input.rel && isChapterRel(input.rel) ? (path.basename(input.rel, ".md")) : (input.chapter ?? "");
      const op: Op =
        input.op === "add"
          ? { op: "add", scope: (input.scope as Scope) ?? "user", chapter, section: input.section ?? "", text: input.text ?? "" }
          : input.op === "update"
            ? { op: "update", old: input.old ?? "", text: input.text ?? "" }
            : { op: "delete", old: input.old ?? "" };
      const [applied] = applyOps(this.book, [op], project, { date: this.clock(), ...(input.rel ? { rel: input.rel } : {}) });
      if (!applied) throw new BookStoreError("op_failed", "The note operation produced no result");
      if (!applied.ok) return { applied, change: null, rel };
      if (prevText !== null && this.book.readText(rel) === prevText) {
        // The op was accepted but changed nothing on disk (e.g. duplicate add).
        return { applied: { ...applied, ok: false, note: "already recorded" }, change: null, rel };
      }
      if (prevText !== null && Buffer.byteLength(prevText, "utf8") > MAX_MEMORY_CHANGE_TEXT) {
        // Keep the exact previous text or no undo at all: never restore a cut copy.
        return { applied: { ...applied, note: `${applied.note} (too large to undo)` }, change: null, rel };
      }
      const change = this.record(root, "edit", rel, applied.note, prevText);
      return { applied, change, rel };
    });
  }

  private record(root: string, kind: StoredChange["kind"], rel: string, note: string, prevText: string | null): StoredChange | null {
    // Under the book lock: read the log fresh so a concurrent writer's records survive.
    const list = this.loadChanges();
    const change: StoredChange = {
      id: randomUUID(),
      at: Date.now(),
      kind,
      rel,
      note: note.slice(0, 300),
      undone: false,
      prevText,
      postHash: this.hashFile(rel),
      root: rootKey(root),
    };
    list.push(change);
    while (list.length > MAX_MEMORY_CHANGES) list.shift();
    this.writeChanges(list);
    return change;
  }

  /**
   * Write one capture: note ops and, when given, the session's rewritten digest,
   * all under one lock. Each touched chapter gets one undoable change entry.
   */
  applyCapture(input: {
    project: string;
    ops: Op[];
    journal?: { sid: string; title: string; date: string; bullets: string[] };
    date?: string;
  }): { applied: Applied[]; journalBullets: number; changes: StoredChange[] } {
    const root = this.root;
    return this.locked(() => {
      const before = new Map<string, string | null>();
      for (const c of this.book.chapters(input.project ? [input.project] : [])) before.set(c.rel, c.raw);
      const journalRel = input.project ? this.book.journalRel(input.project) : "";
      if (journalRel) before.set(journalRel, this.book.readText(journalRel) ?? null);

      const applied = applyOps(this.book, input.ops, input.project, { date: input.date ?? this.clock(), maxOps: MAX_OPS });
      const touched: Array<{ rel: string; note: string }> = [];
      for (const a of applied) {
        if (!a.ok) continue;
        // An add's note is "<rel> › <section>"; every other accepted op's note is the rel that changed.
        const rel = a.op.op === "add" ? a.note.split(" › ")[0] ?? "" : a.note;
        if (rel && !touched.some((t) => t.rel === rel)) touched.push({ rel, note: a.note });
      }
      let journalBullets = 0;
      if (input.journal && input.project) {
        this.book.setJournal(input.project, input.journal.sid, input.journal.date, input.journal.title, input.journal.bullets);
        this.book.writeIndex();
        journalBullets = input.journal.bullets.length;
        const rel = this.book.journalRel(input.project);
        if (!touched.some((t) => t.rel === rel)) touched.push({ rel, note: input.journal.bullets.length ? `journal digest: ${input.journal.bullets.length} bullet${input.journal.bullets.length === 1 ? "" : "s"}` : "journal digest cleared" });
      }

      const changes: StoredChange[] = [];
      for (const t of touched) {
        const prevText = before.get(t.rel) ?? null;
        const now = this.book.readText(t.rel) ?? null;
        if (now === prevText) continue;
        if (prevText !== null && Buffer.byteLength(prevText, "utf8") > MAX_MEMORY_CHANGE_TEXT) continue;
        const change = this.record(root, "edit", t.rel, t.note, prevText);
        if (change) changes.push(change);
      }
      return { applied, journalBullets, changes };
    });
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
      confinedRel(rel);
      confine(this.root, rel);
      const prevText = this.book.readText(rel) ?? null;
      const { rel: savedRel, replaced } = this.book.writeAppendix(input.scope, title, summary, redacted, { project: input.scope === "project" ? project : undefined, date: this.clock() });
      this.book.writeIndex();
      const base = `${replaced ? "replaced" : "saved"} ${savedRel}`;
      if (prevText !== null && Buffer.byteLength(prevText, "utf8") > MAX_MEMORY_CHANGE_TEXT) {
        return { ok: true, note: `${base} (too large to undo)`, rel: savedRel, change: null };
      }
      const change = this.record(this.root, "appendix-save", savedRel, base, prevText);
      return { ok: true, note: base, rel: savedRel, change };
    });
  }

  /** Move a chapter to another project; "" when it is missing or the target already has one. Moving it back is the undo. */
  moveChapter(rel: string, to: string): string {
    return this.locked(() => {
      confinedRel(rel);
      confine(this.root, rel);
      const moved = this.book.moveChapter(rel, to);
      if (moved) this.book.writeIndex();
      return moved;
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
      if (Buffer.byteLength(prevText, "utf8") > MAX_MEMORY_CHANGE_TEXT) {
        return { ok: true, note: `deleted ${rel} (too large to undo)`, change: null };
      }
      const change = this.record(this.root, "appendix-delete", rel, `deleted ${rel}`, prevText);
      return { ok: true, note: `deleted ${rel}`, change };
    });
  }

  /**
   * Drop journal digests older than ttlDays under the lock, with one undo entry.
   * `expect` is the snapshot promotion read: if the journal changed since, the
   * drop is skipped and `conflict` is true (pi-book's retained-for-retry rule).
   */
  expireJournal(project: string, ttlDays: number, opts: { now?: Date; expect?: JournalEntry[] } = {}): { expired: number; conflict: boolean; change: StoredChange | null } {
    const root = this.root;
    return this.locked(() => {
      if (!ttlDays || !project) return { expired: 0, conflict: false, change: null };
      const now = opts.now ?? new Date();
      const current = expiredDigests(this.book.journal(project), ttlDays, now);
      if (!current.length) return { expired: 0, conflict: false, change: null };
      if (opts.expect && JSON.stringify(current) !== JSON.stringify(opts.expect)) return { expired: 0, conflict: true, change: null };
      const rel = this.book.journalRel(project);
      const prevText = this.book.readText(rel) ?? null;
      const dropped = this.book.expireJournal(project, ttlDays, now);
      if (!dropped.length) return { expired: 0, conflict: false, change: null };
      this.book.writeIndex();
      let change: StoredChange | null = null;
      if (prevText !== null && Buffer.byteLength(prevText, "utf8") <= MAX_MEMORY_CHANGE_TEXT) {
        change = this.record(root, "edit", rel, `expired ${dropped.length} journal digest${dropped.length === 1 ? "" : "s"}`, prevText);
      }
      return { expired: dropped.length, conflict: false, change };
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
      if (change.root && change.root !== rootKey(this.root)) throw new BookStoreError("no_change", "No such memory change: it may have been pruned", 404);
      if (change.undone) throw new BookStoreError("already_undone", "That change is already undone", 409);
      const current = this.hashFile(change.rel);
      if (current !== change.postHash) throw new BookStoreError("changed_since", "The chapter changed since, so Undo cannot put it back safely", 409);
      confinedRel(change.rel);
      const abs = confine(this.root, change.rel);
      if (change.prevText === null) {
        // The chapter did not exist before: remove it, unless it was an appendix deletion's reverse (always has prevText).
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
      list[at] = change;
      this.writeChanges(list);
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
}
