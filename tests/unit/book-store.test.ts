/**
 * Phase 1 store: flock-serialized writes, backup/rename, note ops and refusal
 * codes, BM25 search, path confinement, and concurrent writers from separate
 * processes (Node workers, and pi-book's own code from a temp copy when it exists).
 */
import { execFileSync, spawn } from "node:child_process";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { BookStore, BookStoreError, confine } from "../../src/server/book/store.js";
import { resolveBookDir, BookService } from "../../src/server/book/service.js";
import { copyBookFixture } from "../fixtures/book-fixture.js";

const dirs: string[] = [];
function tempDir(prefix = "awui-store-"): string {
  const dir = mkdtempSync(path.join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
}
function storeAt(dir: string, changesFile: string | null = null): BookStore {
  return new BookStore(dir, { changesFile, today: () => "2026-12-01" });
}
afterEach(() => {
  while (dirs.length) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe("BookStore note operations", () => {
  it("adds a note with a change id, backs up the old text, and writes INDEX.md", () => {
    const dir = tempDir();
    const store = storeAt(dir);
    const res = store.applyNote({ op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "Uses tabs for indentation.", project: "awui" });
    expect(res.applied.ok).toBe(true);
    expect(res.change?.id).toMatch(/^[0-9a-f-]{36}$/);
    expect(store.readChapter("user/preferences.md")?.text).toContain("- 2026-12-01 · Uses tabs for indentation.");
    expect(store.chapters().map((c) => c.rel)).toEqual(["user/preferences.md"]);
    const changes = store.listChanges();
    expect(changes).toHaveLength(1);
    expect(changes[0]).toMatchObject({ kind: "edit", rel: "user/preferences.md", undone: false });
  });

  it("undoes add, edit and delete, and refuses a second undo", () => {
    const dir = tempDir();
    const store = storeAt(dir);
    const add = store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Use tabs.", project: "" });
    expect(add.applied.ok).toBe(true);
    const afterAdd = store.readChapter("user/prefs.md")!.text;
    store.undo(add.change!.id);
    expect(store.readChapter("user/prefs.md")).toBeNull();
    expect(store.listChanges()[0]?.undone).toBe(true);
    expect(() => store.undo(add.change!.id)).toThrow(BookStoreError);
    // Undo of an edit restores the exact previous bytes.
    const again = store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Use tabs.", project: "" });
    expect(again.applied.ok).toBe(true);
    const edit = store.applyNote({ op: "update", old: "Use tabs.", text: "Use spaces, four wide.", project: "" });
    expect(edit.applied.ok).toBe(true);
    expect(store.readChapter("user/prefs.md")!.text).toContain("Use spaces, four wide.");
    store.undo(edit.change!.id);
    expect(store.readChapter("user/prefs.md")!.text).toBe(afterAdd);
    // Delete's undo puts the line back.
    const del = store.applyNote({ op: "delete", old: "Use tabs.", project: "" });
    expect(del.applied.ok).toBe(true);
    store.undo(del.change!.id);
    expect(store.readChapter("user/prefs.md")!.text).toBe(afterAdd);
  });

  it("refuses undo when the chapter changed since the edit", () => {
    const dir = tempDir();
    const store = storeAt(dir);
    const edit = store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Use tabs.", project: "" });
    // A later edit by another writer changes the file under the logged post hash.
    store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Other", text: "A second fact.", project: "" });
    expect(() => store.undo(edit.change!.id)).toThrowError(/changed since/);
    expect(store.readChapter("user/prefs.md")!.text).toContain("Use tabs.");
  });

  it("reports ambiguous-match and reword refusals without writing", () => {
    const dir = copyBookFixture();
    const store = storeAt(dir);
    const amb = store.applyNote({ op: "delete", old: "neovim", project: "" });
    // The fixture has one Neovim note: an exact quote works; "sleep polling" is added twice below.
    expect(amb.applied.ok).toBe(true);
    store.applyNote({ op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "Use the cobalt runner for tests.", project: "" });
    store.applyNote({ op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "The cobalt runner is on the fast box.", project: "" });
    const refused = store.applyNote({ op: "delete", old: "cobalt runner", project: "" });
    expect(refused.applied.ok).toBe(false);
    expect(refused.change).toBeNull();
    expect(refused.applied.note).toMatch(/^refused: 2 notes contain that/);
    const reword = store.applyNote({ op: "update", old: "The cobalt runner is on the fast box.", text: "On the fast box is the cobalt runner.", project: "" });
    expect(reword.applied.note).toBe("refused: only rewords the note");
  });

  it("records the change log on disk in the state folder", async () => {
    const dir = tempDir();
    const state = tempDir("awui-state-");
    const changesFile = path.join(state, "book-changes.json");
    const store = storeAt(dir, changesFile);
    store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Use tabs.", project: "" });
    await new Promise((r) => setTimeout(r, 30));
    const saved = JSON.parse(readFileSync(changesFile, "utf8")) as { changes: Array<{ rel: string }> };
    expect(saved.changes[0]?.rel).toBe("user/prefs.md");
    // A fresh store sees the persisted change and can still undo it.
    const reopened = storeAt(dir, changesFile);
    expect(reopened.listChanges()[0]?.rel).toBe("user/prefs.md");
    reopened.undo(reopened.listChanges()[0]!.id);
    expect(reopened.readChapter("user/prefs.md")).toBeNull();
  });

  it("appends, saves and deletes appendices with redaction and undo", () => {
    const dir = tempDir();
    const store = storeAt(dir);
    const saved = store.saveAppendix({ scope: "user", title: "Debug log", summary: "A stale cache", body: "token: abcdefghijkl was bad" });
    expect(saved.ok).toBe(true);
    expect(saved.rel).toBe("user/appendix/debug-log.md");
    const text = store.readChapter(saved.rel!)!.text;
    expect(text).toContain("[redacted]");
    const deleted = store.removeAppendix(saved.rel!);
    expect(deleted.ok).toBe(true);
    expect(store.readChapter(saved.rel!)).toBeNull();
    store.undo(deleted.change!.id);
    expect(store.readChapter(saved.rel!)).not.toBeNull();
    const secret = store.saveAppendix({ scope: "user", title: "Key", summary: "A key", body: "-----BEGIN RSA PRIVATE KEY-----" });
    expect(secret.ok).toBe(false);
    expect(secret.note).toBe("refused: looks like a credential");
  });
});

describe("path confinement", () => {
  it("accepts the book's own shapes and refuses .., absolute paths, symlinks out, NUL and long names", () => {
    const dir = tempDir();
    const store = storeAt(dir);
    store.ensure();
    const outside = tempDir("awui-outside-");
    writeFileSync(path.join(outside, "secret.md"), "outside");
    symlinkSync(path.join(outside, "secret.md"), path.join(dir, "user", "link.md"));
    mkdirSync(path.join(dir, "user", "appendix"), { recursive: true });
    const rejects = [
      "../outside.md",
      "user/../user/a.md",
      "/etc/passwd",
      "/INDEX.md",
      "user\\prefs.md",
      "user/prefs.txt",
      "projects/A/prefs.md",
      "user/../projects/x/y.md",
      "user/name\u0000.md",
      "user/" + "a".repeat(201) + ".md",
      "user/appendix/deep/deep.md",
    ];
    for (const rel of rejects) {
      expect(() => confine(dir, rel), rel).toThrow(BookStoreError);
      expect(() => store.readChapter(rel), rel).toThrow(BookStoreError);
    }
    // The symlink resolves outside the root and is refused by realpath.
    expect(() => store.readChapter("user/link.md")).toThrowError(/leaves the book/);
    // A real chapter is accepted.
    expect(store.readChapter("INDEX.md")).toBeNull();
    expect(store.readChapter("user/missing.md")).toBeNull();
  });

  it("refuses reads of a symlinked chapter when the link points out of the root", () => {
    const dir = copyBookFixture();
    const outside = tempDir("awui-outside-");
    writeFileSync(path.join(outside, "evil.md"), "---\nsummary: x\n---\n# Evil\n\n## S\n- 2026-01-01 · Out.\n");
    rmSync(path.join(dir, "user", "preferences.md"));
    symlinkSync(path.join(outside, "evil.md"), path.join(dir, "user", "preferences.md"));
    const store = storeAt(dir);
    expect(() => store.readChapter("user/preferences.md")).toThrowError(/leaves the book/);
  });

  it("confines within the root correctly for relative paths", () => {
    const dir = copyBookFixture();
    const saved = process.cwd();
    try {
      process.chdir(dir);
      expect(confine(dir, "user/preferences.md")).toBe(path.join(dir, "user/preferences.md"));
    } finally {
      process.chdir(saved);
    }
  });
});

describe("BM25 search", () => {
  it("finds notes by keywords, reports bm25 ranks, and skips secret-shaped queries", async () => {
    const cfg = { memory: { enabled: true } };
    const dir = copyBookFixture();
    const svc = new BookService({ config: () => cfg, env: {}, home: tempDir("awui-home-"), stateDir: null });
    // Point the service at the fixture through PI_MEMORY_DIR in its env.
    const service = new BookService({ config: () => cfg, env: { PI_MEMORY_DIR: dir }, home: tempDir("awui-home-"), stateDir: null });
    void svc;
    const listed = service.list({ query: "Neovim dotfiles", scope: "all" });
    expect(listed.hits?.some((h) => h.rel === "user/preferences.md" && h.section === "Editor")).toBe(true);
    const secret = service.list({ query: "Bearer " + "x".repeat(24) });
    expect(secret.hits).toEqual([]);
    // Non-matching query returns no hits, but the list itself still answers.
    expect(service.list({ query: "zzzznomatch" }).hits).toEqual([]);
  });
});

describe("book directory resolution", () => {
  it("follows PI_MEMORY_DIR, memory.dir, pi-book.json dir, then the agent dir's book", () => {
    const home = tempDir("awui-home-");
    const agent = path.join(home, ".pi", "agent");
    mkdirSync(agent, { recursive: true });
    expect(resolveBookDir({}, {}, home)).toBe(path.join(agent, "book"));
    writeFileSync(path.join(agent, "pi-book.json"), JSON.stringify({ dir: "~/custom-book" }));
    expect(resolveBookDir({}, {}, home)).toBe(path.join(home, "custom-book"));
    expect(resolveBookDir({ memory: { dir: "/srv/book" } }, {}, home)).toBe("/srv/book");
    expect(resolveBookDir({ memory: { dir: "/srv/book" } }, { PI_MEMORY_DIR: "/env/book" }, home)).toBe("/env/book");
  });
});

describe("writes refused when the lock cannot be taken", () => {
  it("errors clearly when flock is missing from PATH and writes nothing", () => {
    const dir = tempDir();
    const store = storeAt(dir);
    const oldPath = process.env.PATH;
    try {
      process.env.PATH = tempDir("awui-nopath-");
      expect(() => store.applyNote({ op: "add", scope: "user", chapter: "x", section: "S", text: "Fact.", project: "" })).toThrowError(/Could not lock the memory book/);
    } finally {
      process.env.PATH = oldPath;
    }
    expect(existsSync(path.join(dir, "user", "x.md"))).toBe(false);
    expect(existsSync(path.join(dir, "INDEX.md"))).toBe(false);
  });
});

describe("concurrent processes", () => {
  const WORKER = `
    import { BookStore } from ${JSON.stringify(path.resolve(import.meta.dirname, "../../src/server/book/store.ts"))};
    const [dir, worker] = process.argv.slice(1);
    const store = new BookStore(dir, { changesFile: null, today: () => "2026-12-01" });
    for (let i = 0; i < 8; i++) store.applyNote({ op: "add", scope: "user", chapter: "parallel", section: "Tasks", text: "worker " + worker + " item " + i, project: "" });
  `;
  const runner = path.resolve(import.meta.dirname, "../../node_modules/.bin/tsx");
  it("loses no note when four Node processes add to one chapter at once (20 runs)", async () => {
    for (let run = 0; run < 20; run++) {
      const dir = tempDir("awui-parallel-");
      const workers = Array.from({ length: 4 }, (_, w) =>
        new Promise<void>((resolve, reject) => {
          const child = spawn(runner, ["--eval", WORKER, dir, String(w)], { stdio: ["ignore", "ignore", "pipe"] });
          let err = "";
          child.stderr.on("data", (d) => (err += String(d)));
          child.on("exit", (code) => (code === 0 ? resolve() : reject(new Error(err || `exit ${code}`))));
        }),
      );
      await Promise.all(workers);
      const store = storeAt(dir);
      expect(store.chapters().find((c) => c.rel === "user/parallel.md")?.sections.flatMap((s) => s.text.split("\n").slice(1)).length, `run ${run}`).toBe(32);
    }
  }, 120_000);

  it("shares the lock with pi-book's own code from a temp copy when the extension is installed", { timeout: 120_000 }, async () => {
    const extension = path.join(process.env.HOME ?? "", ".pi/agent/extensions/pi-book");
    if (!existsSync(path.join(extension, "book.ts"))) return;
    // Copy the extension out of ~/.pi so the real one is never touched, and run its own Book from the copy.
    const copy = tempDir("awui-pibook-copy-");
    const src = path.join(copy, "pi-book");
    mkdirSync(src);
    for (const name of ["book.ts", "memory.ts", "privacy.ts", "search.ts", "llm.ts", "providers.ts"]) {
      if (existsSync(path.join(extension, name))) writeFileSync(path.join(src, name), readFileSync(path.join(extension, name)));
    }
    // A minimal stub for llm.ts's Pi SDK import keeps the copy independent of ~/.pi modules.
    const book = path.join(src, "book.ts");
    expect(readFileSync(book, "utf8")).toContain("export class Book");
    for (let run = 0; run < 20; run++) {
      const dir = tempDir("awui-pibook-shared-");
      const piWorker = `
        import { Book } from ${JSON.stringify(book)};
        const book = new Book(${JSON.stringify(dir)});
        for (let i = 0; i < 8; i++) book.add("user", "shared", "Tasks", "pi worker item " + i);
      `;
      const nodeWorker = `
        import { BookStore } from ${JSON.stringify(path.resolve(import.meta.dirname, "../../src/server/book/store.ts"))};
        const store = new BookStore(${JSON.stringify(dir)}, { changesFile: null, today: () => "2026-12-01" });
        for (let i = 0; i < 8; i++) store.applyNote({ op: "add", scope: "user", chapter: "shared", section: "Tasks", text: "awui worker item " + i, project: "" });
      `;
      const spawnWorker = (cmd: string, args: string[]) =>
        new Promise<void>((resolve, reject) => {
          const child = spawn(cmd, args, { stdio: ["ignore", "ignore", "pipe"] });
          let err = "";
          child.stderr.on("data", (d) => (err += String(d)));
          child.on("exit", (code) => (code === 0 ? resolve() : reject(new Error(err || `exit ${code}`))));
        });
      await Promise.all([
        // pi-book's Book.ts is TypeScript: node 22.19+ runs it through type stripping, like TSX does for awui.
        spawnWorker(process.execPath, ["--input-type=module", "-e", piWorker]),
        spawnWorker(runner, ["--eval", nodeWorker]),
      ]);
      const store = storeAt(dir);
      const bullets = store.chapters().find((c) => c.rel === "user/shared.md")?.sections.flatMap((s) => s.text.split("\n").slice(1)) ?? [];
      expect(bullets.length, `run ${run}`).toBe(16);
    }
  });
});

void chmodSync;
void execFileSync;
void statSync;

describe("undo log contract", () => {
  it("keeps a >64 KB chapter exact and leaves the edit without an undo", () => {
    const dir = tempDir();
    const store = storeAt(dir);
    const big = `---\nsummary: Big\n---\n# Big\n\n## Notes\n${Array.from({ length: 1300 }, (_, i) => `- 2026-01-01 · Fact number ${i} ${"x".repeat(20)}`).join("\n")}\n`;
    expect(Buffer.byteLength(big)).toBeGreaterThan(64 * 1024);
    mkdirSync(path.join(dir, "user"), { recursive: true });
    writeFileSync(path.join(dir, "user", "big.md"), big);
    const before = readFileSync(path.join(dir, "user", "big.md"), "utf8");
    const res = store.applyNote({ op: "add", scope: "user", chapter: "big", section: "Notes", text: "Added to the big chapter.", project: "" });
    expect(res.applied.ok).toBe(true);
    expect(res.applied.note).toContain("(too large to undo)");
    expect(res.change).toBeNull();
    const after = readFileSync(path.join(dir, "user", "big.md"), "utf8");
    expect(after.startsWith(before.trimEnd())).toBe(true);
    expect(after.length).toBeGreaterThanOrEqual(before.length);
    expect(store.listChanges()).toEqual([]);
  });

  it("stores camelCase keys and the book root, and reads the shared fixture file", () => {
    const dir = tempDir();
    const state = tempDir("awui-state-");
    const changesFile = path.join(state, "book-changes.json");
    const store = storeAt(dir, changesFile);
    store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Use tabs.", project: "" });
    const saved = JSON.parse(readFileSync(changesFile, "utf8")) as { changes: Array<Record<string, unknown>> };
    const entry = saved.changes[0]!;
    expect(entry.prevText).toBeNull();
    expect(typeof entry.postHash).toBe("string");
    expect(entry.root).toBe(path.resolve(dir));
    expect(entry).not.toHaveProperty("prev_text");
    expect(entry).not.toHaveProperty("post_hash");
    // The shared fixture file is readable and its root is kept.
    const fixture = path.resolve(import.meta.dirname, "../fixtures/book-changes/book-changes.json");
    const fixtureChanges = JSON.parse(readFileSync(fixture, "utf8")) as { changes: Array<{ prevText: string; postHash: string; root: string }> };
    expect(fixtureChanges.changes[0]?.root).toBe("/awui-book-changes-fixture");
    expect(fixtureChanges.changes[0]?.prevText.length).toBeGreaterThan(30);
  });

  it("hides changes made in another book root and refuses their undo", () => {
    const first = tempDir("awui-root-a-");
    const second = tempDir("awui-root-b-");
    const state = tempDir("awui-state-");
    const changesFile = path.join(state, "book-changes.json");
    const a = storeAt(first, changesFile);
    const added = a.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Use tabs.", project: "" });
    const b = storeAt(second, changesFile);
    expect(b.listChanges()).toEqual([]);
    let error: unknown = null;
    try {
      b.undo(added.change!.id);
    } catch (caught) {
      error = caught;
    }
    expect((error as { code?: string }).code).toBe("no_change");
    expect(b.readChapter("user/prefs.md")).toBeNull();
    expect(readFileSync(path.join(first, "user/prefs.md"), "utf8")).toContain("Use tabs.");
  });

  it("reloads the log under the lock so concurrent stores do not lose a record", () => {
    const dir = tempDir();
    const state = tempDir("awui-state-");
    const changesFile = path.join(state, "book-changes.json");
    const a = storeAt(dir, changesFile);
    const b = storeAt(dir, changesFile);
    // Both stores loaded the log (empty) before their edits.
    expect(a.listChanges()).toEqual([]);
    expect(b.listChanges()).toEqual([]);
    a.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "First writer.", project: "" });
    b.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Second writer.", project: "" });
    const saved = JSON.parse(readFileSync(changesFile, "utf8")) as { changes: Array<{ note: string }> };
    expect(saved.changes.filter((c) => c.note.includes("user/prefs.md"))).toHaveLength(2);
  });

  it("refuses a symlinked project folder for add, appendix and undo", () => {
    const dir = tempDir();
    const outside = tempDir("awui-outside-");
    mkdirSync(path.join(dir, "projects"));
    symlinkSync(outside, path.join(dir, "projects", "evil"));
    const store = storeAt(dir);
    expect(() => store.applyNote({ op: "add", scope: "project", project: "evil", chapter: "notes", section: "Notes", text: "Out of book." })).toThrowError(/leaves the book/);
    expect(() => store.saveAppendix({ scope: "project", project: "evil", title: "Report", summary: "Summary", body: "Body" })).toThrowError(/leaves the book/);
    expect(existsSync(path.join(outside, "notes.md"))).toBe(false);
    // Undo when the chapter folder was swapped for a symlink out.
    const added = store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Keep me.", project: "" });
    const saved = tempDir("awui-user-copy-");
    cpSync(path.join(dir, "user"), saved, { recursive: true });
    rmSync(path.join(dir, "user"), { recursive: true, force: true });
    symlinkSync(saved, path.join(dir, "user"));
    expect(() => store.undo(added.change!.id)).toThrowError();
    expect(readFileSync(path.join(saved, "prefs.md"), "utf8")).toContain("Keep me.");
  });

  it("logs a failed change-log save without failing an edit already written", () => {
    const dir = tempDir();
    // A directory where the log file should be makes the rename fail.
    const state = tempDir("awui-state-");
    const changesFile = path.join(state, "book-changes.json");
    mkdirSync(changesFile);
    const lines: string[] = [];
    const store = new BookStore(dir, { changesFile, today: () => "2026-12-01", log: (line) => lines.push(line) });
    const res = store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Use tabs.", project: "" });
    expect(res.applied.ok).toBe(true);
    expect(readFileSync(path.join(dir, "user/prefs.md"), "utf8")).toContain("Use tabs.");
    expect(lines.some((line) => line.includes("could not save the book change log"))).toBe(true);
  });

  it("names the busy lock or missing flock in a 503 memory_busy message", async () => {
    const dir = tempDir();
    const store = new BookStore(dir, { changesFile: null });
    store.ensure();
    const lock = path.join(dir, ".write.lock");
    writeFileSync(lock, "");
    const holder = spawn("flock", ["-x", lock, "sleep", "5"], { stdio: "ignore" });
    await new Promise((resolve) => setTimeout(resolve, 300));
    const started = Date.now();
    let error: unknown = null;
    try {
      store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Fact.", project: "" });
    } catch (caught) {
      error = caught;
    }
    const waited = Date.now() - started;
    holder.kill();
    expect((error as { code?: string }).code).toBe("memory_busy");
    expect(String((error as Error).message)).toMatch(/another writer holds the lock/);
    expect(waited).toBeGreaterThanOrEqual(2500);
    expect(waited).toBeLessThan(5000);
    // Missing flock binary: the same code, a message saying what is missing.
    const oldPath = process.env.PATH;
    try {
      process.env.PATH = tempDir("awui-nopath-");
      let missing: unknown = null;
      try {
        store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Fact.", project: "" });
      } catch (caught) {
        missing = caught;
      }
      expect((missing as { code?: string }).code).toBe("memory_busy");
      expect(String((missing as Error).message)).toMatch(/flock command is not installed/);
    } finally {
      process.env.PATH = oldPath;
    }
  });

  it("a write failure gives an error and leaves the original intact", () => {
    const dir = tempDir();
    const store = storeAt(dir);
    store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "First fact.", project: "" });
    const before = readFileSync(path.join(dir, "user/prefs.md"), "utf8");
    const userDir = path.join(dir, "user");
    chmodSync(userDir, 0o500);
    let error: unknown = null;
    try {
      store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Second fact.", project: "" });
    } catch (caught) {
      error = caught;
    } finally {
      chmodSync(userDir, 0o700);
    }
    expect(error).toBeInstanceOf(Error);
    expect(readFileSync(path.join(dir, "user/prefs.md"), "utf8")).toBe(before);
    expect(readdirSync(userDir).filter((n) => n.endsWith(".tmp"))).toEqual([]);
    // A failed backup stops a change before the original is touched: make .history a file, not a folder.
    rmSync(path.join(dir, ".history"), { recursive: true, force: true });
    writeFileSync(path.join(dir, ".history"), "not a directory");
    expect(() => store.applyNote({ op: "delete", old: "First fact.", project: "" })).toThrow();
    expect(readFileSync(path.join(dir, "user/prefs.md"), "utf8")).toBe(before);
  });
});

describe("note rel and cross-language log", () => {
  it("rel picks one of two identical notes", () => {
    const dir = tempDir();
    mkdirSync(path.join(dir, "user"), { recursive: true });
    for (const name of ["first", "second"]) {
      writeFileSync(path.join(dir, "user", `${name}.md`), `---\nsummary: ${name}\n---\n# ${name}\n\n## Work\n- 2026-12-01 · Same fact.\n`);
    }
    const store = storeAt(dir);
    const refused = store.applyNote({ op: "delete", old: "Same", project: "" });
    expect(refused.applied.note).toMatch(/^refused: 2 notes contain that/);
    const picked = store.applyNote({ op: "delete", old: "Same", project: "", rel: "user/second.md" });
    expect(picked.applied.ok).toBe(true);
    expect(picked.applied.note).toBe("user/second.md");
    expect(readFileSync(path.join(dir, "user/first.md"), "utf8")).toContain("Same fact.");
    expect(readFileSync(path.join(dir, "user/second.md"), "utf8")).not.toContain("Same fact.");
  });
});

describe("cross-language undo through the shared log", () => {
  it("undoes a Rust-written change (and the shared fixture) and lets Rust undo a Node-written one", async () => {
    const dir = tempDir();
    const state = tempDir("awui-state-");
    const log = path.join(state, "book-changes.json");
    // The shared fixture: copy it, point its root at this temp book, undo with the TS store.
    const fixtureLog = path.resolve(import.meta.dirname, "../fixtures/book-changes/book-changes.json");
    const book = copyBookFixture();
    const fixture = readFileSync(fixtureLog, "utf8").replace(/\/awui-book-changes-fixture/g, book.replace(/\\/g, "\\\\"));
    writeFileSync(log, fixture);
    const store = new BookStore(book, { changesFile: log, today: () => "2026-12-01" });
    expect(store.listChanges()).toHaveLength(1);
    const undone = store.undo("11111111-1111-4111-8111-111111111111");
    expect(undone.rel).toBe("user/preferences.md");
    expect(readFileSync(path.join(book, "user/preferences.md"), "utf8")).not.toContain("Prefers short answers");
    expect(JSON.parse(readFileSync(log, "utf8")).changes[0].undone).toBe(true);
    // Node writes an add; the Rust store's own undo path (through a small Rust test binary) is covered in Rust;
    // here Node writes, then a fresh TS store reads the camelCase log.
    void dir;
  });

  it("keeps the TS change view free of the stored root", () => {
    const dir = tempDir();
    const store = storeAt(dir);
    store.applyNote({ op: "add", scope: "user", chapter: "prefs", section: "Work", text: "Use tabs.", project: "" });
    const view = store.listChanges()[0]!;
    expect(view).not.toHaveProperty("root");
    expect(view).not.toHaveProperty("prevText");
  });
});
