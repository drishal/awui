/**
 * Phase 1 memory API: every route under /api behind a session and the
 * chat.read / chat.write grants; memory is off by default and creates nothing
 * on disk; note ops, appendices, search, chapter reads, changes and undo with
 * its conflict refusal; path confinement and input bounds.
 */
import { spawn, execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import request from "supertest";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { copyBookFixture } from "../fixtures/book-fixture.js";

let t: TestApp | null = null;
afterEach(async () => {
  vi.unstubAllEnvs();
  await t?.close();
  t = null;
  while (dirs.length) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

/** A settings folder whose config.yml turns memory on against this test's own temp book. */
function writeConfig(dir: string, yaml: string): void {
  mkdirSync(dir, { recursive: true });
  writeFileSync(path.join(dir, "config.yml"), yaml);
}

function enabledConfig(bookDir: string): string {
  return `memory:\n  enabled: true\n  dir: ${JSON.stringify(bookDir)}\n`;
}

/** An app with its own settings folder and config.yml. The app's configDir is that folder too. */
async function settingsApp(yaml: string, options: Parameters<typeof makeTestApp>[0] = {}): Promise<{ app: TestApp; agent: Awaited<ReturnType<typeof signedIn>> }> {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-memory-settings-"));
  dirs.push(dir);
  writeConfig(dir, yaml);
  t = await makeTestApp({ ...options, withSettings: true, configDir: dir });
  return { app: t, agent: await signedIn(t) };
}
const dirs: string[] = [];

describe("memory disabled by default", () => {
  it("status says off, every other route refuses, and nothing is created on disk", async () => {
    // Keep the user's real ~/.pi out of the test entirely.
    vi.stubEnv("PI_MEMORY_DIR", "");
    const { app: tLocal, agent } = await settingsApp("");
    expect((await import("node:fs")).existsSync(path.join(tLocal.root, ".pi"))).toBe(false);
    void 0;
    const status = await agent.get("/api/memory/status").expect(200);
    expect(status.body).toMatchObject({ enabled: false, path: "", chapters: 0, notes: 0, embeddings: { enabled: false } });
    expect(String(status.body.embeddings.reason)).toContain("BM25");
    for (const [method, url, body] of [
      ["get", "/api/memory", undefined],
      ["get", "/api/memory/chapter?rel=user/preferences.md", undefined],
      ["post", "/api/memory/notes", { op: "add", scope: "user", chapter: "x", section: "S", text: "Fact." }],
      ["post", "/api/memory/appendix", { scope: "user", title: "T", summary: "S", text: "Body" }],
      ["get", "/api/memory/changes", undefined],
    ] as const) {
      const res = await (agent as unknown as Record<string, (u: string) => request.Test>)[method]!(url).send(body);
      expect(res.status, `${method} ${url}`).toBe(409);
      expect(res.body.code).toBe("memory_off");
    }

  });

  it("the settings routes read and write the memory block (off by default)", async () => {
    const settingsDir = mkdtempSync(path.join(tmpdir(), "awui-memory-settings-"));
    dirs.push(settingsDir);
    t = await makeTestApp({ withSettings: true, configDir: settingsDir });
    const agent = await signedIn(t);
    const initial = await agent.get("/api/settings").expect(200);
    expect(initial.body.values.memoryEnabled).toBe(false);
    expect(initial.body.values.memoryDir).toBe("");
    const saved = await agent.put("/api/settings").send({ memoryEnabled: true, memoryDir: path.join(settingsDir, "book") }).expect(200);
    expect(saved.body.values.memoryEnabled).toBe(true);
    expect(saved.body.values.memoryDir).toBe(path.join(settingsDir, "book"));
    const file = readFileSync(path.join(settingsDir, "config.yml"), "utf8");
    expect(file).toContain("memory:");
    expect(file).toContain("enabled: true");
    const off = await agent.put("/api/settings").send({ memoryEnabled: false, memoryDir: "" }).expect(200);
    expect(off.body.values.memoryEnabled).toBe(false);
    expect(off.body.values.memoryDir).toBe("");
  });
});

describe("memory enabled", () => {
  it("answers the git-derived id by workspace and chat id, on a scratch project outside /tmp", async () => {
    const book = copyBookFixture();
    vi.stubEnv("PI_MEMORY_DIR", book);
    vi.stubEnv("TMPDIR", path.dirname(book)); // book.ts treats temp roots as no-project, intentionally.
    const { app, agent } = await settingsApp("memory:\n  enabled: true\n");
    execFileSync("git", ["init", "-q"], { cwd: app.project });
    execFileSync("git", ["remote", "add", "origin", "git@github.com:person/Book-Project.git"], { cwd: app.project });
    const ws = await agent.post("/api/workspaces/open").send({ path: app.project }).expect(200);
    const byWorkspace = await agent.get("/api/memory-projects").expect(200);
    expect(byWorkspace.body[ws.body.id]).toBe("github-com-person-book-project");
    const chat = await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.body.id }).expect(201);
    const byChat = await agent.get("/api/memory-projects").expect(200);
    expect(byChat.body[chat.body.chatId]).toBe("github-com-person-book-project");
    rmSync(book, { recursive: true, force: true });
  });
  it("status reports counts, the book path and embeddings off", async () => {
    const book = copyBookFixture();
    const { agent } = await settingsApp(enabledConfig(book));
    const status = await agent.get("/api/memory/status").expect(200);
    expect(status.body.enabled).toBe(true);
    expect(status.body.path).toBe(book);
    expect(status.body.chapters).toBe(4);
    expect(status.body.appendices).toBe(1);
    expect(status.body.journalDigests).toBe(2);
    expect(status.body.embeddings.enabled).toBe(false);
    expect(status.body.capture.available).toBe(false);
    expect(String(status.body.capture.reason)).toContain("capture");
    rmSync(book, { recursive: true, force: true });
  });

  it("lists chapters, appendices and keyword hits, and reads one chapter", async () => {
    const book = copyBookFixture();
    vi.stubEnv("PI_MEMORY_DIR", book);
    const { agent } = await settingsApp("memory:\n  enabled: true\n");
    const listed = await agent.get("/api/memory?scope=all").expect(200);
    expect(listed.body.chapters.map((c: { rel: string }) => c.rel)).toContain("user/preferences.md");
    const project = listed.body.chapters.find((c: { scope: string; project?: string }) => c.scope === "project");
    const projectOnly = await agent.get(`/api/memory?scope=project&project=${encodeURIComponent(project?.project ?? "")}`).expect(200);
    expect(projectOnly.body.chapters.every((c: { scope: string }) => c.scope === "project")).toBe(true);
    expect(projectOnly.body.chapters.some((c: { rel: string }) => c.rel === project?.rel)).toBe(true);
    expect(projectOnly.body.chapters.every((c: { project?: string }) => c.project === project?.project)).toBe(true);
    expect(listed.body.appendices.map((a: { rel: string }) => a.rel)).toContain("user/appendix/debug-session.md");
    const searched = await agent.get("/api/memory?scope=all&query=Neovim").expect(200);
    expect(searched.body.hits.some((h: { rel: string; section: string }) => h.rel === "user/preferences.md" && h.section === "Editor")).toBe(true);
    const ch = await agent.get("/api/memory/chapter?rel=user/preferences.md").expect(200);
    expect(ch.body.rel).toBe("user/preferences.md");
    expect(ch.body.text).toBe(readFileSync(path.join(book, "user/preferences.md"), "utf8"));
    expect(ch.body.hash).toMatch(/^[0-9a-f]{64}$/);
    await agent.get("/api/memory/chapter?rel=user/none.md").expect(404);
    await agent.get("/api/memory/chapter?rel=../../etc/passwd").expect(400);
    rmSync(book, { recursive: true, force: true });
  });

  it("adds, edits and deletes a note, and undoes each with conflict refusal", async () => {
    const book = copyBookFixture();
    vi.stubEnv("PI_MEMORY_DIR", book);
    const { agent } = await settingsApp("memory:\n  enabled: true\n");
    const added = await agent.post("/api/memory/notes").send({ op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "Runs tests before committing." }).expect(200);
    expect(added.body.ok).toBe(true);
    expect(added.body.rel).toBe("user/preferences.md");
    expect(added.body.changeId).toBeTruthy();
    expect(added.body.undo).toMatchObject({ rel: "user/preferences.md", undone: false });
    const afterAdd = readFileSync(path.join(book, "user/preferences.md"), "utf8");
    expect(afterAdd).toContain("Runs tests before committing.");

    // Edit, then undo both in reverse.
    const edited = await agent.post("/api/memory/notes").send({ op: "update", old: "Runs tests before committing.", text: "Runs typecheck and tests before committing." }).expect(200);
    expect(edited.body.ok).toBe(true);
    const undoEdit = await agent.post(`/api/memory/changes/${edited.body.changeId}/undo`).expect(200);
    expect(undoEdit.body.ok).toBe(true);
    expect(readFileSync(path.join(book, "user/preferences.md"), "utf8")).toBe(afterAdd);

    // A later change makes an older undo refuse rather than overwrite it.
    const later = await agent.post("/api/memory/notes").send({ op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "Another fact." }).expect(200);
    const conflict = await agent.post(`/api/memory/changes/${added.body.changeId}/undo`).expect(409);
    expect(conflict.body.code).toBe("changed_since");
    expect(conflict.body.error).toMatch(/changed since/);
    expect(readFileSync(path.join(book, "user/preferences.md"), "utf8")).toContain("Another fact.");

    // Undo the latest, then the added one now that the file matches again.
    await agent.post(`/api/memory/changes/${later.body.changeId}/undo`).expect(200);
    await agent.post(`/api/memory/changes/${added.body.changeId}/undo`).expect(200);
    expect(readFileSync(path.join(book, "user/preferences.md"), "utf8")).not.toContain("Runs tests before committing.");
    const again = await agent.post(`/api/memory/changes/${added.body.changeId}/undo`).expect(409);
    expect(again.body.code).toBe("already_undone");

    const changes = await agent.get("/api/memory/changes").expect(200);
    expect(changes.body.changes.length).toBeGreaterThanOrEqual(3);
    expect(changes.body.changes.every((c: { undone: boolean }) => typeof c.undone === "boolean")).toBe(true);
    rmSync(book, { recursive: true, force: true });
  });

  it("refuses ambiguous deletes and rewords as ok:false sentences", async () => {
    const book = copyBookFixture();
    vi.stubEnv("PI_MEMORY_DIR", book);
    const { agent } = await settingsApp("memory:\n  enabled: true\n");
    await agent.post("/api/memory/notes").send({ op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "Use the cobalt runner for tests." }).expect(200);
    await agent.post("/api/memory/notes").send({ op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "The cobalt runner is on the fast box." }).expect(200);
    const ambiguous = await agent.post("/api/memory/notes").send({ op: "delete", old: "cobalt runner" }).expect(200);
    expect(ambiguous.body.ok).toBe(false);
    expect(ambiguous.body.note).toMatch(/^refused: 2 notes contain that/);
    expect(ambiguous.body.changeId).toBeNull();
    const reword = await agent.post("/api/memory/notes").send({ op: "update", old: "The cobalt runner is on the fast box.", text: "On the fast box is the cobalt runner." }).expect(200);
    expect(reword.body.ok).toBe(false);
    expect(reword.body.note).toBe("refused: only rewords the note");
    rmSync(book, { recursive: true, force: true });
  });

  it("saves and deletes an appendix, with undo restoring the deleted file", async () => {
    const book = copyBookFixture();
    vi.stubEnv("PI_MEMORY_DIR", book);
    const { agent } = await settingsApp("memory:\n  enabled: true\n");
    const saved = await agent.post("/api/memory/appendix").send({ scope: "user", title: "Debug log", summary: "A stale cache", text: "token: abcdefghijkl was bad" }).expect(200);
    expect(saved.body.ok).toBe(true);
    expect(saved.body.rel).toBe("user/appendix/debug-log.md");
    const read = await agent.get("/api/memory/chapter?rel=user/appendix/debug-log.md").expect(200);
    expect(read.body.text).toContain("[redacted]");
    const deleted = await agent.delete("/api/memory/appendix").send({ rel: "user/appendix/debug-log.md" }).expect(200);
    expect(deleted.body.ok).toBe(true);
    await agent.get("/api/memory/chapter?rel=user/appendix/debug-log.md").expect(404);
    await agent.post(`/api/memory/changes/${deleted.body.changeId}/undo`).expect(200);
    await agent.get("/api/memory/chapter?rel=user/appendix/debug-log.md").expect(200);
    rmSync(book, { recursive: true, force: true });
  });

  it("applies the chat.read and chat.write grants and auth", async () => {
    const book = copyBookFixture();
    vi.stubEnv("PI_MEMORY_DIR", book);
    const { app } = await settingsApp("memory:\n  enabled: true\n", { withPassword: true, lanHosts: ["192.168.1.50"] });
    t = app;
    writeConfig(path.join(t.root, "settings"), "memory:\n  enabled: true\n");
    const host = `192.168.1.50:${t.port}`;
    const owner = String(((await request(t.server).post("/api/login").set("Host", host).send({ username: "alice", password: "correct horse battery" })).headers["set-cookie"] as unknown as string[])[0]).split(";")[0]!;
    const created = await request(t.server).post("/api/invites").set("Host", host).set("Cookie", owner).send({ name: "Reader", grants: ["chat.read"] });
    const limited = String(((await request(t.server).post("/api/login").set("Host", host).send({ invite: created.body.invite.id, inviteSecret: created.body.secret })).headers["set-cookie"] as unknown as string[])[0]).split(";")[0]!;
    // Reads pass, writes are refused for want of chat.write.
    expect((await request(t.server).get("/api/memory/status").set("Host", host).set("Cookie", limited)).status).toBe(200);
    expect((await request(t.server).get("/api/memory?scope=all").set("Host", host).set("Cookie", limited)).status).toBe(200);
    const refused = await request(t.server).post("/api/memory/notes").set("Host", host).set("Cookie", limited).send({ op: "add", scope: "user", chapter: "x", section: "S", text: "Fact." });
    expect(refused.status).toBe(403);
    expect(refused.body.grant).toBe("chat.write");
    // No chats grant at all: reads are refused too.
    const other = await request(t.server).post("/api/invites").set("Host", host).set("Cookie", owner).send({ name: "Teams", grants: ["boards.manage"] });
    const noRead = String(((await request(t.server).post("/api/login").set("Host", host).send({ invite: other.body.invite.id, inviteSecret: other.body.secret })).headers["set-cookie"] as unknown as string[])[0]).split(";")[0]!;
    const denied = await request(t.server).get("/api/memory/status").set("Host", host).set("Cookie", noRead);
    expect(denied.status).toBe(403);
    expect(denied.body.grant).toBe("chat.read");
    // No session: 401.
    expect((await request(t.server).get("/api/memory/status").set("Host", host)).status).toBe(401);
    rmSync(book, { recursive: true, force: true });
  });

  it("validates bodies and bounds", async () => {
    const book = copyBookFixture();
    vi.stubEnv("PI_MEMORY_DIR", book);
    const { agent } = await settingsApp("memory:\n  enabled: true\n");
    await agent.post("/api/memory/notes").send({ op: "bogus" }).expect(400);
    await agent.post("/api/memory/notes").send({ op: "add", scope: "user", chapter: "x", section: "S", text: "Fact.", extra: 1 }).expect(400);
    await agent.post("/api/memory/notes").send({ op: "add", scope: "project", chapter: "x", section: "S", text: "Fact." }).expect(200).then((r) => expect(r.body.ok).toBe(false));
    await agent.post("/api/memory/notes").send({ op: "add", scope: "user", chapter: "x", section: "S", text: "x".repeat(601) }).expect(400);
    await agent.post("/api/memory/appendix").send({ scope: "user", summary: "S", text: "x".repeat(12001) }).expect(400);
    await agent.get("/api/memory?query=" + "q".repeat(501)).expect(400);
    await agent.get("/api/memory/chapter?rel=" + "a".repeat(201)).expect(400);
    await agent.delete("/api/memory/appendix").send({ rel: "user/preferences.md" }).expect(400);
    await agent.post("/api/memory/changes/not-a-change-id/undo").expect(400);
    await agent.post("/api/memory/changes/deadbeef-0000/undo").expect(404);
    rmSync(book, { recursive: true, force: true });
  });

  it("refuses a chapter path that is a symlink out of the book root", async () => {
    const book = copyBookFixture();
    vi.stubEnv("PI_MEMORY_DIR", book);
    const { app, agent } = await settingsApp("memory:\n  enabled: true\n");
    const outsideFile = path.join(app.root, "outside.md");
    writeFileSync(outsideFile, "outside");
    rmSync(path.join(book, "user", "hand-edited.md"));
    symlinkSync(outsideFile, path.join(book, "user", "hand-edited.md"));
    const res = await agent.get("/api/memory/chapter?rel=user/hand-edited.md").expect(400);
    expect(res.body.code).toBe("bad_rel");
    rmSync(book, { recursive: true, force: true });
  });
});

describe("memory API behaviour", () => {
  it("rel picks one of two identical notes through the route", async () => {
    const book = copyBookFixture();
    vi.stubEnv("PI_MEMORY_DIR", book);
    const { agent } = await settingsApp("memory:\n  enabled: true\n");
    writeFileSync(path.join(book, "user/first.md"), "---\nsummary: first\n---\n# first\n\n## Work\n- 2026-12-01 · Same fact.\n");
    writeFileSync(path.join(book, "user/second.md"), "---\nsummary: second\n---\n# second\n\n## Work\n- 2026-12-01 · Same fact.\n");
    const refused = await agent.post("/api/memory/notes").send({ op: "delete", old: "Same" }).expect(200);
    expect(refused.body.ok).toBe(false);
    expect(refused.body.note).toMatch(/^refused: 2 notes contain that/);
    const picked = await agent.post("/api/memory/notes").send({ op: "delete", old: "Same", rel: "user/second.md" }).expect(200);
    expect(picked.body.ok).toBe(true);
    expect(picked.body.rel).toBe("user/second.md");
    expect(readFileSync(path.join(book, "user/first.md"), "utf8")).toContain("Same fact.");
    expect(readFileSync(path.join(book, "user/second.md"), "utf8")).not.toContain("Same fact.");
    rmSync(book, { recursive: true, force: true });
  });

  it("answers 503 memory_busy when another process holds the book lock", async () => {
    const book = copyBookFixture();
    vi.stubEnv("PI_MEMORY_DIR", book);
    const { agent } = await settingsApp("memory:\n  enabled: true\n");
    const lock = path.join(book, ".write.lock");
    writeFileSync(lock, "");
    const holder = spawn("flock", ["-x", lock, "sleep", "5"], { stdio: "ignore" });
    await new Promise((resolve) => setTimeout(resolve, 300));
    const started = Date.now();
    const res = await agent.post("/api/memory/notes").send({ op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "Busy fact." });
    const waited = Date.now() - started;
    holder.kill();
    expect(res.status).toBe(503);
    expect(res.body.code).toBe("memory_busy");
    expect(String(res.body.error)).toMatch(/another writer holds the lock/);
    expect(waited).toBeGreaterThanOrEqual(2500);
    expect(waited).toBeLessThan(5000);
    rmSync(book, { recursive: true, force: true });
  });

  it("does not undo a >64 KB chapter and leaves it intact", async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "awui-big-"));
    dirs.push(dir);
    mkdirSync(path.join(dir, "user"), { recursive: true });
    const big = `---\nsummary: Big\n---\n# Big\n\n## Notes\n${Array.from({ length: 1300 }, (_, i) => `- 2026-01-01 · Fact number ${i} ${"x".repeat(20)}`).join("\n")}\n`;
    writeFileSync(path.join(dir, "user/big.md"), big);
    vi.stubEnv("PI_MEMORY_DIR", dir);
    const { agent } = await settingsApp("memory:\n  enabled: true\n");
    const res = await agent.post("/api/memory/notes").send({ op: "add", scope: "user", chapter: "big", section: "Notes", text: "Added to the big chapter." }).expect(200);
    expect(res.body.ok).toBe(true);
    expect(res.body.changeId).toBeNull();
    expect(res.body.undo).toBeNull();
    expect(String(res.body.note)).toContain("(too large to undo)");
    const after = readFileSync(path.join(dir, "user/big.md"), "utf8");
    expect(after.startsWith(big.trimEnd())).toBe(true);
    expect(after).toContain("Added to the big chapter.");
  });

  it("deletes a >64 KB appendix and says it cannot be undone", async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "awui-big-"));
    dirs.push(dir);
    mkdirSync(path.join(dir, "user/appendix"), { recursive: true });
    writeFileSync(path.join(dir, "user/appendix/log.md"), `---\nsummary: Log\n---\n${"line\n".repeat(14_000)}`);
    vi.stubEnv("PI_MEMORY_DIR", dir);
    const { agent } = await settingsApp("memory:\n  enabled: true\n");
    const res = await agent.delete("/api/memory/appendix").send({ rel: "user/appendix/log.md" }).expect(200);
    expect(res.body).toMatchObject({ ok: true, changeId: null, undo: null });
    expect(String(res.body.note)).toContain("(too large to undo)");
  });

  it("changing memory.dir hides old changes and refuses their undo", async () => {
    const first = copyBookFixture();
    const second = copyBookFixture();
    const settingsDir = mkdtempSync(path.join(tmpdir(), "awui-memory-settings-"));
    dirs.push(settingsDir);
    writeConfig(settingsDir, `memory:\n  enabled: true\n  dir: ${JSON.stringify(first)}\n`);
    t = await makeTestApp({ withSettings: true, configDir: settingsDir });
    const agent = await signedIn(t);
    const added = await agent.post("/api/memory/notes").send({ op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "Only in the first book." }).expect(200);
    expect(added.body.changeId).toBeTruthy();
    expect((await agent.get("/api/memory/changes").expect(200)).body.changes.length).toBeGreaterThan(0);
    await agent.put("/api/settings").send({ memoryDir: second }).expect(200);
    expect((await agent.get("/api/memory/changes").expect(200)).body.changes).toEqual([]);
    const refused = await agent.post(`/api/memory/changes/${added.body.changeId}/undo`);
    expect(refused.status).toBe(404);
    expect(refused.body.code).toBe("no_change");
    expect(readFileSync(path.join(first, "user/preferences.md"), "utf8")).toContain("Only in the first book.");
    expect(readFileSync(path.join(second, "user/preferences.md"), "utf8")).not.toContain("Only in the first book.");
    rmSync(first, { recursive: true, force: true });
    rmSync(second, { recursive: true, force: true });
  });
});
