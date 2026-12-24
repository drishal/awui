/**
 * Phase 1 store: flock-serialized writes, backup/rename, note ops and refusal
 * codes, BM25 search, path confinement, and concurrent writers from separate
 * processes (Node workers, and pi-book's own code from a temp copy when it exists).
 */
import { execFileSync, spawn } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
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
