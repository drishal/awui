// The `memory` tool every harness gets (src/server/book/tool.ts): pi-book's actions over a copy of
// the golden book, its scope (the calling chat's project and the person's notes, never an argument),
// its bounds, and who may call it. Never touches the real book in ~/.pi.
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Archive } from "../../src/server/book/archive.js";
import { BookStore } from "../../src/server/book/store.js";
import { memorySchema, runMemoryTool } from "../../src/server/book/tool.js";
import { projectId } from "../../src/server/book/book.js";
import { ORCH_INSTRUCTIONS, toolsForCaller } from "../../src/server/orchestration/tools.js";
import { copyBookFixture } from "../fixtures/book-fixture.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { openProject, waitUntil } from "../helpers/board.js";

const dirs: string[] = [];
const temp = (prefix: string) => {
  const dir = mkdtempSync(path.join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
};
let t: TestApp | null = null;
afterEach(async () => {
  vi.unstubAllEnvs();
  await t?.close();
  t = null;
  while (dirs.length) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe("the memory tool over a book", () => {
  let root: string;
  let sessions: string;
  const call = (args: Record<string, unknown>, project = "awui", nativeId: string | null = null) =>
    runMemoryTool(memorySchema.parse(args), { store: new BookStore(root, { changesFile: null }), archive: new Archive(sessions), project, nativeId });

  beforeEach(() => {
    root = copyBookFixture("awui-memtool-");
    sessions = temp("awui-memtool-sessions-");
    dirs.push(root);
  });

  it("writes a note, finds it, changes it by quoting it, and deletes it", () => {
    expect(call({ action: "write", chapter: "gotchas", section: "Build", text: "The zebra linker needs the frobnicate flag." })).toMatch(/^Recorded: /);
    expect(call({ action: "search", query: "zebra frobnicate" })).toContain("[projects/awui/gotchas.md › Build]");
    expect(call({ action: "update", old: "zebra linker needs", text: "The zebra linker needs no flag since v2." })).toMatch(/^Updated: /);
    expect(call({ action: "read", path: "projects/awui/gotchas.md" })).toContain("no flag since v2");
    expect(call({ action: "delete", old: "zebra linker" })).toMatch(/^Deleted: /);
    expect(call({ action: "read", path: "INDEX" })).toContain("projects/awui/gotchas.md");
    expect(call({ action: "delete", old: "zebra linker" })).toBe("Not changed — no matching note");
  });

  it("keeps an appendix out of the notes, lists it by summary, and removes it by path", () => {
    expect(call({ action: "appendix", title: "Quokka crash", summary: "Why the quokka daemon crashed", text: "## Cause\nA null pointer." })).toBe("Appendix saved projects/awui/appendix/quokka-crash.md");
    expect(call({ action: "search", query: "quokka daemon" })).toContain("- projects/awui/appendix/quokka-crash.md — Why the quokka daemon crashed");
    expect(call({ action: "delete", path: "projects/awui/appendix/quokka-crash.md" })).toMatch(/^Deleted /);
    expect(call({ action: "read", path: "projects/awui/appendix/quokka-crash.md" })).toMatch(/^No chapter /);
  });

  it("reads and changes only the calling chat's project and the person's notes", () => {
    call({ action: "write", chapter: "gotchas", section: "Build", text: "The zebra linker needs the frobnicate flag." });
    expect(call({ action: "read", path: "projects/awui/gotchas.md" }, "other")).toContain("is not a chapter in scope");
    expect(call({ action: "read", path: "../../etc/passwd" })).toContain("is not a chapter in scope");
    expect(call({ action: "read", path: "user/../projects/other/x.md" })).toContain("is not a chapter in scope");
    expect(call({ action: "move", path: "projects/awui/gotchas.md", to: "mine" }, "other")).toContain("another project's");
    expect(call({ action: "delete", old: "zebra linker" }, "other")).toBe("Not changed — no matching note");
    expect(call({ action: "search", query: "zebra" }, "other")).toContain("search all with allProjects: true");
    expect(call({ action: "search", query: "zebra", allProjects: true }, "other")).toContain("(searched across all projects)");
    expect(call({ action: "move", path: "projects/awui/gotchas.md", to: "mine" })).toBe("Moved projects/awui/gotchas.md → projects/mine/gotchas.md");
    expect(call({ action: "move", path: "projects/awui/gotchas.md", to: "../x" })).toContain("is not a project id");
  });

  it("refuses a credential, and withholds one a file already holds", () => {
    const secret = `ghp_${"a1B2".repeat(9)}`;
    expect(call({ action: "write", text: `The token is ${secret}` })).toBe("Not changed — refused: looks like a credential");
    writeFileSync(path.join(root, "projects/awui/leak.md"), `# Leak\n\n## Notes\n- 2026-01-01 · wombat ${secret}\n`);
    expect(call({ action: "read", path: "projects/awui/leak.md" })).toBe("Memory output withheld: credential-shaped text.");
  });

  it("cuts a long chapter instead of handing all of it over", () => {
    writeFileSync(path.join(root, "projects/awui/long.md"), `# Long\n\n## Notes\n${"- 2026-01-01 · a plain line of notes\n".repeat(1500)}`);
    const read = call({ action: "read", path: "projects/awui/long.md" });
    expect(read.length).toBeLessThan(33 * 1024);
    expect(read).toContain("cut at 32 KB");
  });

  it("searches this project's past Pi sessions, without the one that asks", () => {
    // Outside a temp folder every folder without git is the "machine" project; the header's cwd decides it.
    const cwd = homedir();
    const project = projectId(cwd);
    const write = (dir: string, id: string, folder: string, text: string) => {
      mkdirSync(path.join(sessions, dir), { recursive: true });
      const lines = [{ type: "session", id, cwd: folder }, { type: "message", timestamp: "2026-11-02T10:00:00Z", message: { role: "user", content: text } }];
      writeFileSync(path.join(sessions, dir, `2026-11-02_${id}.jsonl`), lines.map((l) => JSON.stringify(l)).join("\n"));
    };
    write("--home--", "aaaa", cwd, "the narwhal build broke");
    write("--home--", "bbbb", cwd, "narwhal again, asked just now");
    write("--tmp--", "cccc", "/tmp", "a narwhal elsewhere");
    const found = call({ action: "history", query: "narwhal" }, project, "bbbb");
    expect(found).toContain("the narwhal build broke");
    expect(found).not.toContain("asked just now");
    expect(found).not.toContain("elsewhere");
    expect(call({ action: "history", query: "narwhal" }, "")).toContain("No project here");
  });

  it("answers over a book that does not exist yet, creating nothing until a write", () => {
    root = path.join(temp("awui-memtool-none-"), "book");
    expect(call({ action: "read" })).toBe("The book is empty.");
    expect(call({ action: "search", query: "anything" })).toContain("No matching notes");
    expect(existsSync(root)).toBe(false);
    expect(call({ action: "write", scope: "user", chapter: "preferences", text: "Prefers short answers." })).toMatch(/^Recorded: /);
    expect(existsSync(root)).toBe(true);
  });
});

describe("the memory tool in a chat", () => {
  async function open(enabled: boolean, harnessId = "fake") {
    const book = copyBookFixture("awui-memtool-app-");
    const configDir = temp("awui-memtool-config-");
    dirs.push(book);
    vi.stubEnv("PI_MEMORY_DIR", "");
    writeFileSync(path.join(configDir, "config.yml"), enabled ? `memory:\n  enabled: true\n  dir: ${JSON.stringify(book)}\n` : "");
    const plan = new FakeAdapter({ id: "plan", displayName: "Plan caller", permissionModes: [{ id: "default", label: "Default", description: "Ask" }, { id: "plan", label: "Plan", description: "Read only" }] });
    t = await makeTestApp({ withSettings: true, configDir, extraHarnesses: [plan] });
    const app = t;
    const a = await signedIn(app);
    const ws = await openProject(app, a);
    const chatId = (await a.post("/api/chats").send({ harnessId, workspaceId: ws.id }).expect(201)).body.chatId as string;
    await waitUntil(() => app.manager.get(chatId).status === "idle");
    const token = app.manager.get(chatId).orchestration?.token ?? "";
    const names = async () => ((await a.get("/api/orchestration/tools").set("x-awui-orch-token", token).expect(200)).body.tools as Array<{ name: string }>).map((tool) => tool.name);
    const call = (args: unknown) => a.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool: "memory", args });
    return { a, chatId, names, call };
  }

  it("is listed and answers only while memory is on", async () => {
    const off = await open(false);
    expect(await off.names()).not.toContain("memory");
    expect((await off.call({ action: "read" })).status).toBe(409);
    await t?.close();
    const on = await open(true);
    expect(await on.names()).toContain("memory");
    const done = await on.call({ action: "write", scope: "user", chapter: "preferences", section: "Style", text: "Likes the marmoset theme." });
    expect(done.status).toBe(200);
    expect(done.body.text).toMatch(/^Recorded: /);
    expect((await on.call({ action: "search", query: "marmoset" })).body.text).toContain("marmoset theme");
    expect((await on.call({ action: "nonsense" })).status).toBe(400);
  });

  it("lets a plan-mode chat read the book but not change it", async () => {
    const on = await open(true, "plan");
    await on.a.patch(`/api/chats/${on.chatId}/config`).send({ permissionMode: "plan" }).expect(200);
    expect(await on.names()).toContain("memory");
    expect((await on.call({ action: "read" })).status).toBe(200);
    const refused = await on.call({ action: "write", scope: "user", text: "Likes tabs." });
    expect(refused.status).toBe(403);
    expect(refused.body.code).toBe("caller_read_only");
  });

  it("turns pi's own pi-book off in the children it spawns, and says nothing about it while memory is off", async () => {
    await open(true);
    expect(t?.fake.opened.at(-1)?.toolEnv?.PI_BOOK).toBe("off");
    await t?.close();
    await open(false);
    expect(t?.fake.opened.at(-1)?.toolEnv).not.toHaveProperty("PI_BOOK");
  });

  it("costs nothing in the shared instructions, which stay under Codex's cut", () => {
    expect(ORCH_INSTRUCTIONS).not.toMatch(/\bmemory\b/);
    expect(Buffer.byteLength(ORCH_INSTRUCTIONS)).toBeLessThan(4_000);
    expect(toolsForCaller(false, "normal", false).map((tool) => tool.name)).not.toContain("memory");
  });
});
