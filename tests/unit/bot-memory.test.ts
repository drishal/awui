// Per-bot memory (GRO-44 Phase 2, commit 1): one file per bot, capped injection,
// a per-bot toggle, and no writes to any harness memory file.
import { promises as fs } from "node:fs";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { BOARD_MAX_MEMORY_BYTES, type BotMemory } from "../../src/shared/protocol.js";
import { buildInvocationPrompt } from "../../src/server/boards/context.js";
import { botChatContract } from "../../src/server/boards/context.js";
import { capMemoryText, formatMemory, memoryTextFor, looksSecret } from "../../src/server/boards/bot-memory.js";
import { ENVELOPE_BEGIN } from "../../src/server/envelope.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { agent, makeBot, openProject, waitUntil, type Agent } from "../helpers/board.js";
import type { ChatSnapshot } from "../../src/shared/protocol.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

/** What the harness itself received for a session: the prompts as sent, contract and all. */
function promptsOf(app: TestApp, sessionId: string): string[] {
  const nativeId = sessionId.slice(sessionId.indexOf(":") + 1);
  const adapter = app.registry.get(sessionId.slice(0, sessionId.indexOf(":"))) as FakeAdapter;
  const session = adapter.sessions.get(nativeId);
  if (!session) throw new Error(`no fake session ${nativeId}`);
  return session.messages.filter((m) => (m as { role?: unknown }).role === "user").map((m) => String((m as { content?: unknown }).content ?? ""));
}

async function sendAndSettle(a: Agent, app: TestApp, chatId: string, text: string): Promise<ChatSnapshot> {
  await a.post(`/api/chats/${chatId}/messages`).send({ text }).expect(202);
  await waitUntil(() => app.manager.get(chatId).status === "idle");
  return app.manager.get(chatId).snapshot();
}

async function walkFiles(dir: string): Promise<string[]> {
  const out: string[] = [];
  const entries = await fs.readdir(dir, { withFileTypes: true }).catch(() => []);
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...(await walkFiles(full)));
    else out.push(full);
  }
  return out;
}

describe("bot memory store", () => {
  it("reads empty for an unknown bot and round-trips one file per bot", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    expect((await a.get(`/api/bots/${bot.id}/memory`).expect(200)).body).toEqual({ rules: [], preferences: [], worklog: [] });
    const memory = { rules: ["Cite the failing test before changing code."], preferences: ["Short answers."], worklog: ["2026-12-01: shipped the chip"] };
    expect((await a.put(`/api/bots/${bot.id}/memory`).send(memory).expect(200)).body).toEqual(memory);
    expect((await a.get(`/api/bots/${bot.id}/memory`).expect(200)).body).toEqual(memory);
    void ws;
  });

  it("refuses credential-shaped rows with a reason, naming the keychain", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    expect(looksSecret("api-key: sk-abcdef123456")).toBe(true);
    expect(looksSecret("Prefer short answers.")).toBe(false);
    // The shapes a key arrives in, not only a keyword and a value: a PEM block (whole or cut off),
    // a GitHub fine-grained token, a Slack token, a GitLab one, and the "… is <value>" wording.
    expect(looksSecret("-----BEGIN RSA PRIVATE KEY-----\nMIIEow\n-----END RSA PRIVATE KEY-----")).toBe(true);
    expect(looksSecret("-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXk")).toBe(true);
    expect(looksSecret("github_pat_11ABCDEFG0123456789_abcdefghijklmnop")).toBe(true);
    expect(looksSecret("xoxb-123456789012-abcdefghijkl")).toBe(true);
    expect(looksSecret("xoxp-987654321098-zyxwvutsrqpo")).toBe(true);
    expect(looksSecret("glpat-abcdefghij23456789")).toBe(true);
    expect(looksSecret("the sudo password is hunter2")).toBe(true);
    // Prose about a password is not a password.
    expect(looksSecret("The password is stored in your keychain, never here.")).toBe(false);
    expect(looksSecret("Work line: shipped the private-key rotation script.")).toBe(false);
    const res = await a.put(`/api/bots/${bot.id}/memory`).send({ rules: ["api-key: sk-abcdef123456"], preferences: [], worklog: [] });
    expect(res.status).toBe(422);
    expect(String(res.body.code ?? res.body.error ?? "")).toMatch(/secret/i);
    expect(JSON.stringify(res.body)).toMatch(/keychain/i);
  });

  it("caps injection at 6 KB, keeping rules and shedding the OLDEST work-log lines first, then preferences", () => {
    const about = { name: "", timezone: "", languages: "" };
    const rules = ["Always cite the failing test before changing code."];
    const worklog = Array.from({ length: 200 }, (_, i) => `2026-12-01: work line ${String(i).padStart(3, "0")} with enough words to fill the cap quickly and deterministically`);
    const memory: BotMemory = { rules, preferences: [], worklog };
    const small: BotMemory = { rules: ["r"], preferences: [], worklog: [] };
    const text = memoryTextFor(memory, about);
    expect(Buffer.byteLength(text, "utf8")).toBeLessThanOrEqual(BOARD_MAX_MEMORY_BYTES);
    // The rule is never dropped, even under pressure.
    expect(text).toContain(rules[0] as string);
    // Recent lines survive: the newest line is kept and the oldest shed first.
    // Trimming newest-first would starve the very lines just added (the bug).
    expect(text).toContain(`work line ${worklog.length - 1}`);
    expect(text).not.toContain("work line 000");
    // Under more pressure, preferences shed (oldest first) before any rule.
    const fatPref = (n: number): string => `${"Prefer quite a lot of words here, ".repeat(70)}variant ${n}`;
    const squeezed = memoryTextFor({ rules, preferences: [fatPref(1), fatPref(2), fatPref(3)], worklog: ["2026-12-01: one recent line"] }, about);
    expect(Buffer.byteLength(squeezed, "utf8")).toBeLessThanOrEqual(BOARD_MAX_MEMORY_BYTES);
    expect(squeezed).toContain(rules[0] as string);
    expect(squeezed).not.toContain("2026-12-01: one recent line");
    expect(squeezed).toContain("variant 3");
    expect(squeezed).not.toContain("variant 1");
    // And the pure cap agrees with the formatter on small input.
    expect(capMemoryText(formatMemory(small, about), small, about)).toBe(formatMemory(small, about));
  });

  it("refuses a save whose rules alone would breach the cap, without touching the old memory", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const keep = { rules: ["Keep answers short."], preferences: [], worklog: [] };
    await a.put(`/api/bots/${bot.id}/memory`).send(keep).expect(200);
    // Fifty rules of ~200 bytes each far exceed the 6 KB cap on their own.
    const fatRules = Array.from({ length: 50 }, (_, i) => `Rule number ${i}, and ${"quite a long rule indeed, enough words to weigh ".repeat(3)}`);
    const res = await a.put(`/api/bots/${bot.id}/memory`).send({ rules: fatRules, preferences: [], worklog: [] });
    expect(res.status).toBe(422);
    expect(String(res.body.code ?? res.body.error ?? "")).toMatch(/memory_full|cap/i);
    expect(JSON.stringify(res.body)).toMatch(/6 KB/);
    expect((await a.get(`/api/bots/${bot.id}/memory`).expect(200)).body).toEqual(keep);
  });

  it("rolls the oldest work-log line off at the 200-row limit, logged for Undo, instead of failing the add", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const seed = Array.from({ length: 200 }, (_, i) => `2026-12-01: work line ${String(i).padStart(3, "0")}`);
    await a.put(`/api/bots/${bot.id}/memory`).send({ rules: [], preferences: [], worklog: seed }).expect(200);
    await a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "add", kind: "worklog", text: "2026-12-02: brand-new line" }).expect(200);
    const memory = (await a.get(`/api/bots/${bot.id}/memory`).expect(200)).body as BotMemory;
    expect(memory.worklog).toHaveLength(200);
    expect(memory.worklog[0]).toBe(seed[1]);
    expect(memory.worklog.at(-1)).toBe("2026-12-02: brand-new line");
    // Undo first the paired add (newest change), then the drop: the restored
    // row needs a free slot, which the add's removal provides.
    const changes = (await a.get(`/api/bots/${bot.id}/memory/changes`).expect(200)).body as { changes: Array<{ id: string; kind: string; prevText: string | null; undone: boolean }> };
    const drop = changes.changes.find((c) => c.kind === "delete" && c.prevText === seed[0]);
    expect(drop).toBeTruthy();
    await a.post(`/api/bots/${bot.id}/memory/changes/${changes.changes.find((c) => c.kind === "add")!.id}/undo`).expect(200);
    await a.post(`/api/bots/${bot.id}/memory/changes/${drop!.id}/undo`).expect(200);
    const restored = (await a.get(`/api/bots/${bot.id}/memory`).expect(200)).body as BotMemory;
    expect(restored.worklog[0]).toBe(seed[0]);
    expect(restored.worklog).toHaveLength(200);
  });

  it("dates an undated work-log row on add (About you's zone when set) and leaves dated rows alone", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    await a.put("/api/bot-memory/about").send({ name: "Sam", timezone: "Pacific/Kiritimati", languages: "" }).expect(200);
    await a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "add", kind: "worklog", text: "shipped the chip" }).expect(200);
    const memory = (await a.get(`/api/bots/${bot.id}/memory`).expect(200)).body as BotMemory;
    expect(memory.worklog[0]).toMatch(/^\d{4}-\d{2}-\d{2}: shipped the chip$/);
    // A row that brings its own date is stored as written.
    await a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "add", kind: "worklog", text: "2026-01-05: brought its own date" }).expect(200);
    const after = (await a.get(`/api/bots/${bot.id}/memory`).expect(200)).body as BotMemory;
    expect(after.worklog[1]).toBe("2026-01-05: brought its own date");
  });

  it("stores nothing outside its own files: no harness memory file is written", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    await a.put(`/api/bots/${bot.id}/memory`).send({ rules: ["Keep answers short."], preferences: [], worklog: [] }).expect(200);
    await a.put("/api/bot-memory/about").send({ name: "Sam", timezone: "UTC", languages: "en" }).expect(200);
    const files = await walkFiles(t.stateDir);
    expect(files.some((f) => f.endsWith(`bot-memory/${bot.id}.json`))).toBe(true);
    const harnessNames = ["CLAUDE.md", "claude.md", ".claude.json", "GROK.md", "grok.md", "AGENTS.md"];
    for (const file of files) {
      expect(harnessNames.includes(path.basename(file))).toBe(false);
      if (file.endsWith(".json") && !file.includes("bot-memory")) {
        const raw = await fs.readFile(file, "utf8").catch(() => "");
        expect(raw).not.toContain("Keep answers short.");
      }
    }
  });

  it("injects memory with every send, and the toggle removes it; an edit changes the next injection", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    await a.put(`/api/bots/${bot.id}/memory`).send({ rules: ["Always answer in haiku."], preferences: [], worklog: [] }).expect(200);
    const chat = (await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, botId: bot.id }).expect(201)).body as ChatSnapshot;
    await sendAndSettle(a, t, chat.chatId, "hello");
    expect(promptsOf(t, t.manager.get(chat.chatId).sessionId as string).join("\n")).toContain("Always answer in haiku.");
    // The transcript keeps only the user's own words: no contract marker leaks into items.
    expect(JSON.stringify(chat.items)).not.toContain(ENVELOPE_BEGIN);
    // An edit changes what the next thread injects.
    await a.put(`/api/bots/${bot.id}/memory`).send({ rules: ["Always answer in limericks."], preferences: [], worklog: [] }).expect(200);
    const second = (await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, botId: bot.id }).expect(201)).body as ChatSnapshot;
    await sendAndSettle(a, t, second.chatId, "hello again");
    const injected = promptsOf(t, t.manager.get(second.chatId).sessionId as string).join("\n");
    expect(injected).toContain("Always answer in limericks.");
    expect(injected).not.toContain("haiku");
    // The toggle is the rollback: off injects nothing.
    await a.patch(`/api/bots/${bot.id}`).send({ memoryEnabled: false }).expect(200);
    const third = (await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, botId: bot.id }).expect(201)).body as ChatSnapshot;
    await sendAndSettle(a, t, third.chatId, "hello a third time");
    expect(promptsOf(t, t.manager.get(third.chatId).sessionId as string).join("\n")).not.toContain("limericks");
  });
  it("reaches a thread that is already open: a saved row, a Forget, and the toggle change its next send", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    await a.put(`/api/bots/${bot.id}/memory`).send({ rules: ["Always answer in haiku."], preferences: [], worklog: [] }).expect(200);
    // One thread, opened before every change below: the contract is built once, so each write
    // has to reach this same live chat or the person's Forget changes nothing they can see.
    const chat = (await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, botId: bot.id }).expect(201)).body as ChatSnapshot;
    const sent = async (text: string): Promise<string> => {
      await sendAndSettle(a, t as TestApp, chat.chatId, text);
      const sessionId = t?.manager.get(chat.chatId).sessionId as string;
      const prompts = promptsOf(t as TestApp, sessionId);
      return String(prompts[prompts.length - 1]);
    };
    expect(await sent("hello")).toContain("Always answer in haiku.");
    // A row added from the Memory tab lands in the next send of the thread that is already open.
    await a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "add", kind: "rule", text: "Cite the failing test." }).expect(200);
    const added = await sent("again");
    expect(added).toContain("Cite the failing test.");
    expect(added).toContain("Always answer in haiku.");
    // Forget is the delete: the forgotten rule is gone from that thread's next prompt, not only
    // from a newly opened one.
    await a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "delete", kind: "rule", index: 0 }).expect(200);
    const forgotten = await sent("a third time");
    expect(forgotten).not.toContain("Always answer in haiku.");
    expect(forgotten).toContain("Cite the failing test.");
    // The toggle is the rollback, and it reaches open threads too; turning it back on reverses it.
    await a.patch(`/api/bots/${bot.id}`).send({ memoryEnabled: false }).expect(200);
    const off = await sent("a fourth time");
    expect(off).not.toContain("Cite the failing test.");
    expect(off).not.toContain('"memory"');
    await a.patch(`/api/bots/${bot.id}`).send({ memoryEnabled: true }).expect(200);
    expect(await sent("a fifth time")).toContain("Cite the failing test.");
  });


  it("sizes the chip from injected bytes and omits it while empty", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    expect((await a.get("/api/bots").expect(200)).body.find((b: { id: string }) => b.id === bot.id)).toMatchObject({ memoryBytes: 0 });
    await a.put(`/api/bots/${bot.id}/memory`).send({ rules: ["Keep answers short."], preferences: [], worklog: [] }).expect(200);
    const listed = (await a.get("/api/bots").expect(200)).body.find((b: { id: string }) => b.id === bot.id);
    expect(listed.memoryBytes).toBeGreaterThan(0);
    expect(botChatContract({ ...bot, instructions: "Do it." }, "Keep answers short.")).toContain("memory");
    expect(botChatContract({ ...bot, instructions: "Do it." }, "")).not.toContain("memory");
  });

  it("imports a bound resident's notes one way, server-read, without merging the stores", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    // A resident bound to the bot: notes are created through the resident_agent tool path.
    const parent = (await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const token = t.manager.list().find((chat) => chat.chatId === parent.chatId)?.orchestration?.token;
    if (!token) throw new Error("orchestration token missing");
    const started = await a.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool: "resident_agent", args: { name: "scribe", prompt: "Take notes", bot: bot.id, note: { key: "rule-format", text: "Cite the test first." } } }).expect(200);
    const nativeId = started.body.data.nativeId as string;
    const residentChat = t.manager.list().find((chat) => chat.nativeId === nativeId);
    await waitUntil(() => t!.manager.get(residentChat!.chatId).status === "idle");
    // The body names the resident; it cannot supply the rows.
    const out = (await a.post(`/api/bots/${bot.id}/memory/import`).send({ residentName: "scribe" }).expect(200)).body as { added: number; skipped: string[] };
    expect(out.added).toBe(1);
    expect(out.skipped).toEqual([]);
    expect((await a.get(`/api/bots/${bot.id}/memory`).expect(200)).body).toEqual({ rules: ["Cite the test first."], preferences: [], worklog: [] });
    // An unknown or unbound resident is a 404, and a bad body is a schema error.
    const missing = await a.post(`/api/bots/${bot.id}/memory/import`).send({ residentName: "nobody" });
    expect(missing.status).toBe(404);
    const badBody = await a.post(`/api/bots/${bot.id}/memory/import`).send({ notes: [{ key: "x", text: "bypass" }] });
    expect(badBody.status).toBe(400);
    void ws;
  });

  it("keeps a global About you, user-edited only, inside bot injection", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    await openProject(t, a);
    expect((await a.get("/api/bot-memory/about").expect(200)).body).toEqual({ name: "", timezone: "", languages: "" });
    await a.put("/api/bot-memory/about").send({ name: "Sam", timezone: "UTC", languages: "en" }).expect(200);
    const bad = await a.put("/api/bot-memory/about").send({ name: "password: hunter2-hunter2", timezone: "", languages: "" });
    expect(bad.status).toBe(422);
  });

  it("keeps every concurrent work-log write: two row ops at once both land", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    // Two writers race: without serialization the second read-modify-write
    // would start from the file the first had not yet written and drop its row.
    const [first, second] = await Promise.all([
      a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "add", kind: "worklog", text: "2026-12-02: first" }),
      a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "add", kind: "worklog", text: "2026-12-02: second" }),
    ]);
    expect(first.status).toBe(200);
    expect(second.status).toBe(200);
    const memory = (await a.get(`/api/bots/${bot.id}/memory`).expect(200)).body as BotMemory;
    expect(memory.worklog).toEqual(["2026-12-02: first", "2026-12-02: second"]);
  });

  it("builds room prompts with memory in the identity section, and without it when absent", async () => {
    t = await makeTestApp();
    const room = { name: "Team", topic: null } as never;
    const bot = { id: "b", name: "Atlas", instructions: "Do it.", role: "lead", memoryEnabled: true } as never;
    const member = { handle: "atlas" } as never;
    const withMemory = buildInvocationPrompt({ room, bot, member, consultants: [], history: [], task: { kind: "message", text: "go" }, depth: 0, memory: "Rules:\n- Cite the test." });
    expect(withMemory.prompt).toContain("Cite the test.");
    const without = buildInvocationPrompt({ room, bot, member, consultants: [], history: [], task: { kind: "message", text: "go" }, depth: 0 });
    expect(without.prompt).not.toContain("Cite the test.");
  });
});
