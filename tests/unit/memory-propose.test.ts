// A bot's `memory_propose` (GRO-44 Phase 2, commit 2): the Remember this? card with
// Accept / Edit / Decline, the change list with Undo, auto-accept for work-log lines
// only, secret refusal, and the Memory tab's row ops. Forgetting is a delete with
// Undo, never a model request.
import { afterEach, describe, expect, it } from "vitest";
import type { BotMemory, BotProfile, ChatSnapshot, WorkspaceInfo } from "../../src/shared/protocol.js";
import { FakeAwuiAdapter } from "../../src/server/harness/fake-awui.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { agent, makeBot, openProject, waitUntil } from "../helpers/board.js";

type Agent = Awaited<ReturnType<typeof signedIn>>;

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

/** One tool call as the chat's child would make it. */
function call(agent: Agent, token: string, tool: string, args: unknown) {
  return agent.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool, args });
}

function tokenOf(app: TestApp, chatId: string): string {
  const token = app.manager.list().find((c) => c.chatId === chatId)?.orchestration?.token;
  if (!token) throw new Error(`chat ${chatId} has no orchestration token`);
  return token;
}

async function botThread(a: Agent, app: TestApp, bot: BotProfile, harnessId: string, workspaceId: string): Promise<ChatSnapshot> {
  const chat = (await a.post("/api/chats").send({ harnessId, workspaceId, botId: bot.id }).expect(201)).body as ChatSnapshot;
  await waitUntil(() => app.manager.get(chat.chatId).status === "idle");
  return app.manager.get(chat.chatId).snapshot();
}

async function pendingMemCard(app: TestApp, chatId: string): Promise<{ id: string; title: string }> {
  await waitUntil(() => app.manager.get(chatId).snapshot().pending.some((r) => r.id.startsWith("mem-") && !r.id.endsWith("-edit")));
  const request = app.manager.get(chatId).snapshot().pending.find((r) => r.id.startsWith("mem-") && !r.id.endsWith("-edit"))!;
  expect(request.title).toBe("Remember this?");
  return { id: request.id, title: request.title };
}

async function botMemory(a: Agent, botId: string): Promise<BotMemory> {
  return (await a.get(`/api/bots/${botId}/memory`).expect(200)).body as BotMemory;
}

describe("memory_propose", () => {
  it("accept applies the row, logs a change, and Undo restores it", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot, "fake", ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "rule", text: "Cite the failing test first." });
    void parked.then(() => undefined);
    const card = await pendingMemCard(t!, chat.chatId);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Accept" } }).expect(200);
    const done = await parked;
    expect(done.status).toBe(200);
    expect(done.body.data).toMatchObject({ botId: bot.id, kind: "rule", state: "applied" });
    expect(await botMemory(a, bot.id)).toEqual({ rules: ["Cite the failing test first."], preferences: [], worklog: [] });
    const changes = (await a.get(`/api/bots/${bot.id}/memory/changes`).expect(200)).body.changes as Array<{ id: string; kind: string; undone: boolean }>;
    expect(changes).toHaveLength(1);
    expect(changes[0]).toMatchObject({ kind: "add", undone: false });
    await a.post(`/api/bots/${bot.id}/memory/changes/${changes[0]?.id}/undo`).expect(200);
    expect(await botMemory(a, bot.id)).toEqual({ rules: [], preferences: [], worklog: [] });
    const again = await a.post(`/api/bots/${bot.id}/memory/changes/${changes[0]?.id}/undo`);
    expect(again.status).toBe(400);
  });

  it("decline drops the proposal and saves nothing", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot, "fake", ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "preference", text: "Keep answers short." });
    void parked.then(() => undefined);
    const card = await pendingMemCard(t!, chat.chatId);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Decline" } }).expect(200);
    const done = await parked;
    expect(done.status).toBe(200);
    expect(done.body.data).toMatchObject({ state: "declined" });
    expect(await botMemory(a, bot.id)).toEqual({ rules: [], preferences: [], worklog: [] });
  });

  it("edit raises an input card prefilled with the text and saves the edit", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot, "fake", ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "worklog", text: "2026-12-02: shipped the chip" });
    void parked.then(() => undefined);
    const card = await pendingMemCard(t!, chat.chatId);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Edit" } }).expect(200);
    await waitUntil(() => t!.manager.get(chat.chatId).snapshot().pending.some((r) => r.id === `${card.id}-edit`));
    const edit = t!.manager.get(chat.chatId).snapshot().pending.find((r) => r.id === `${card.id}-edit`)!;
    expect(edit.prefill).toBe("2026-12-02: shipped the chip");
    await a.post(`/api/chats/${chat.chatId}/requests/${edit.id}`).send({ answer: { kind: "input", value: "2026-12-02: shipped the chip, with tests" } }).expect(200);
    const done = await parked;
    expect(done.status).toBe(200);
    expect(done.body.data).toMatchObject({ state: "applied" });
    expect(await botMemory(a, bot.id)).toEqual({ rules: [], preferences: [], worklog: ["2026-12-02: shipped the chip, with tests"] });
  });

  it("auto-accepts work-log lines only, and never on a read-only caller", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    await a.patch(`/api/bots/${bot.id}`).send({ autoAcceptWorklog: true }).expect(200);
    const chat = await botThread(a, t, bot, "fake", ws.id);
    // A work-log line saves at once: no card, no wait.
    const quick = await call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "worklog", text: "2026-12-02: quiet day" });
    expect(quick.status).toBe(200);
    expect(quick.body.data).toMatchObject({ state: "applied" });
    expect(t!.manager.get(chat.chatId).snapshot().pending.some((r) => r.id.startsWith("mem-"))).toBe(false);
    // A rule still asks, even with auto-accept on.
    const parked = call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "rule", text: "Cite the test." });
    void parked.then(() => undefined);
    const card = await pendingMemCard(t!, chat.chatId);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Decline" } }).expect(200);
    await parked;
    // A read-only dispatcher thread always asks, work-log lines included.
    const home = (await a.post("/api/workspaces/open").send({ path: t.root }).expect(200)).body as WorkspaceInfo;
    const chief = await makeBot(a, { name: "Chief", harnessId: "awui", dispatcher: true });
    await a.patch(`/api/bots/${chief.id}`).send({ autoAcceptWorklog: true }).expect(200);
    const thread = await botThread(a, t, chief, "awui", home.id);
    const slow = call(a, tokenOf(t, thread.chatId), "memory_propose", { kind: "worklog", text: "2026-12-02: planned the week" });
    void slow.then(() => undefined);
    const asked = await pendingMemCard(t!, thread.chatId);
    await a.post(`/api/chats/${thread.chatId}/requests/${asked.id}`).send({ answer: { kind: "select", value: "Accept" } }).expect(200);
    const settled = await slow;
    expect(settled.body.data).toMatchObject({ state: "applied" });
    void ws;
  });

  it("an Accept that cannot be saved says so on the card and to the bot, never as stored", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const rules = Array.from({ length: 50 }, (_, i) => `Rule ${String(i).padStart(2, "0")}.`);
    await a.put(`/api/bots/${bot.id}/memory`).send({ rules, preferences: [], worklog: [] }).expect(200);
    const chat = await botThread(a, t, bot, "fake", ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "rule", text: "A fifty-first rule." });
    void parked.then(() => undefined);
    const card = await pendingMemCard(t!, chat.chatId);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Accept" } }).expect(200);
    const done = await parked;
    // The bot hears why the row was not saved, not a Decline it never got.
    expect(done.status).toBe(200);
    expect(done.body.data).toMatchObject({ state: "declined" });
    expect(String(done.body.text)).toMatch(/not saved/i);
    expect(String(done.body.text)).toMatch(/full/i);
    // The card carries the same words: the person clicked Accept, and the card must not say it landed.
    const item = t.manager.get(chat.chatId).snapshot().items.find((entry) => entry.kind === "request" && entry.request.id === card.id) as { outcome?: string } | undefined;
    expect(item?.outcome).toMatch(/^Not saved:/);
    expect(item?.outcome).toMatch(/full/i);
    expect(await botMemory(a, bot.id)).toEqual({ rules, preferences: [], worklog: [] });
  });

  it("a secret-shaped edit is refused with the keychain sentence on the card and in a notice", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot, "fake", ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "worklog", text: "2026-12-02: shipped the chip" });
    void parked.then(() => undefined);
    const card = await pendingMemCard(t!, chat.chatId);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Edit" } }).expect(200);
    await waitUntil(() => t!.manager.get(chat.chatId).snapshot().pending.some((r) => r.id === `${card.id}-edit`));
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}-edit`).send({ answer: { kind: "input", value: "api-key: sk-abcdef123456" } }).expect(200);
    const done = await parked;
    expect(String(done.body.text)).toMatch(/not saved/i);
    expect(String(done.body.text)).toMatch(/keychain/i);
    const snapshot = t.manager.get(chat.chatId).snapshot();
    const edit = snapshot.items.find((entry) => entry.kind === "request" && entry.request.id === `${card.id}-edit`) as { outcome?: string } | undefined;
    expect(edit?.outcome).toMatch(/keychain/i);
    // The person reads the refusal as a notice too, not only as the card's outcome.
    expect(snapshot.items.some((entry) => entry.kind === "notice" && /keychain/i.test(entry.text))).toBe(true);
    expect(await botMemory(a, bot.id)).toEqual({ rules: [], preferences: [], worklog: [] });
  });

  it("refuses a row that repeats a value this chat's person typed into a secret request", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot, "fake", ws.id);
    // The fake harness asks for a masked password; the person types a value with no credential
    // shape at all, so only the chat's own memory of it can refuse a row that repeats it.
    const secret = "correcthorsebattery";
    await a.post(`/api/chats/${chat.chatId}/messages`).send({ text: "sudo the disk check" }).expect(202);
    const asked = () => t!.manager.get(chat.chatId).snapshot().pending.find((r) => r.secret === true);
    await waitUntil(() => asked() !== undefined);
    await a.post(`/api/chats/${chat.chatId}/requests/${asked()?.id}`).send({ answer: { kind: "input", value: secret } }).expect(200);
    await waitUntil(() => t!.manager.get(chat.chatId).status === "idle");
    const proposed = await call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "rule", text: `The disk check uses ${secret}.` });
    expect(proposed.status).toBe(422);
    expect(proposed.body.code).toBe("secret_refused");
    expect(JSON.stringify(proposed.body)).toMatch(/keychain/i);
    // The edit path refuses it too: an accepted card's free text is not a way around the check.
    const parked = call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "worklog", text: "2026-12-02: ran the disk check" });
    void parked.then(() => undefined);
    const card = await pendingMemCard(t!, chat.chatId);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Edit" } }).expect(200);
    await waitUntil(() => t!.manager.get(chat.chatId).snapshot().pending.some((r) => r.id === `${card.id}-edit`));
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}-edit`).send({ answer: { kind: "input", value: `reused ${secret} here` } }).expect(200);
    const done = await parked;
    expect(String(done.body.text)).toMatch(/not saved/i);
    expect(String(done.body.text)).toMatch(/keychain/i);
    expect(await botMemory(a, bot.id)).toEqual({ rules: [], preferences: [], worklog: [] });
  });

  it("refuses a row that repeats one of the server's own environment secrets", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const value = "envonlysecretvalue";
    process.env.AWUI_TEST_API_KEY = value;
    try {
      const chat = await botThread(a, t, bot, "fake", ws.id);
      const proposed = await call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "preference", text: `The key is ${value}.` });
      expect(proposed.status).toBe(422);
      expect(proposed.body.code).toBe("secret_refused");
      expect(await botMemory(a, bot.id)).toEqual({ rules: [], preferences: [], worklog: [] });
    } finally {
      delete process.env.AWUI_TEST_API_KEY;
    }
  });

  it("refuses credential-shaped text and a chat with no bot", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot, "fake", ws.id);
    const secret = await call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "rule", text: "api-key: sk-abcdef123456" });
    expect(secret.status).toBe(422);
    expect(secret.body.code).toBe("secret_refused");
    expect(JSON.stringify(secret.body)).toMatch(/keychain/i);
    expect(await botMemory(a, bot.id)).toEqual({ rules: [], preferences: [], worklog: [] });
    const plain = (await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id }).expect(201)).body as ChatSnapshot;
    const homeless = await call(a, tokenOf(t, plain.chatId), "memory_propose", { kind: "rule", text: "Be nice." });
    expect(homeless.status).toBe(403);
    expect(homeless.body.code).toBe("not_a_bot");
  });
});

describe("memory rows", () => {
  it("adds, edits, forgets, and pins with Undo, refusing secrets and a second Undo", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    // Add a preference, then pin it: it lands at the top of Rules.
    await a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "add", kind: "preference", text: "Short answers." }).expect(200);
    const pinned = (await a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "pin", kind: "preference", index: 0 }).expect(200)).body as { memory: BotMemory };
    expect(pinned.memory).toEqual({ rules: ["Short answers."], preferences: [], worklog: [] });
    // Edit the rule, then Undo twice: the first restores, the second is refused.
    await a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "edit", kind: "rule", index: 0, text: "Short answers, always." }).expect(200);
    const changes = (await a.get(`/api/bots/${bot.id}/memory/changes`).expect(200)).body.changes as Array<{ id: string; kind: string }>;
    expect(changes.map((c) => c.kind)).toEqual(["edit", "pin", "add"]);
    await a.post(`/api/bots/${bot.id}/memory/changes/${changes[0]?.id}/undo`).expect(200);
    expect((await botMemory(a, bot.id)).rules).toEqual(["Short answers."]);
    expect((await a.post(`/api/bots/${bot.id}/memory/changes/${changes[0]?.id}/undo`)).status).toBe(400);
    // Forget the pinned rule: Undo puts it back in Rules.
    const deleted = (await a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "delete", kind: "rule", index: 0 }).expect(200)).body as { change: { id: string } };
    expect(await botMemory(a, bot.id)).toEqual({ rules: [], preferences: [], worklog: [] });
    await a.post(`/api/bots/${bot.id}/memory/changes/${deleted.change.id}/undo`).expect(200);
    expect((await botMemory(a, bot.id)).rules).toEqual(["Short answers."]);
    // Credential-shaped rows never land, and the reason names the keychain.
    const secret = await a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "add", kind: "rule", text: "token: sk-abcdef123456" });
    expect(secret.status).toBe(422);
    expect(secret.body.code).toBe("secret_refused");
    expect(JSON.stringify(secret.body)).toMatch(/keychain/i);
    // A row that is not there is a 400, not a silent no-op.
    expect((await a.post(`/api/bots/${bot.id}/memory/rows`).send({ op: "delete", kind: "rule", index: 3 })).status).toBe(400);
  });

  it("deleting the bot removes its memory and change files and declines its pending proposals", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    await a.put(`/api/bots/${bot.id}/memory`).send({ rules: ["Keep answers short."], preferences: [], worklog: ["2026-12-02: shipped"] }).expect(200);
    const chat = await botThread(a, t, bot, "fake", ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "memory_propose", { kind: "preference", text: "Prefer tables." });
    void parked.then(() => undefined);
    const card = await pendingMemCard(t!, chat.chatId);
    const { readFile, stat } = await import("node:fs/promises");
    const memoryFile = `${t!.stateDir}/bot-memory/${bot.id}.json`;
    const changesFile = `${t!.stateDir}/bot-memory/changes/${bot.id}.json`;
    expect(await stat(memoryFile)).toBeTruthy();
    await a.delete(`/api/bots/${bot.id}`).expect(200);
    const [answer] = await Promise.all([parked, card]);
    expect(answer.body.text).toContain("the bot was deleted");
    expect(await stat(memoryFile).then(() => true).catch(() => false)).toBe(false);
    expect(await stat(changesFile).then(() => true).catch(() => false)).toBe(false);
    const stored = JSON.parse(await readFile(`${t!.stateDir}/bot-memory/proposals.json`, "utf8")) as { proposals: Array<{ botId: string; state: string }> };
    expect(stored.proposals.filter((p) => p.botId === bot.id).every((p) => p.state === "declined")).toBe(true);
    // A recreation with the same id starts empty, never with the old memory.
    const again = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    expect((await a.get(`/api/bots/${again.id}/memory`).expect(200)).body).toEqual({ rules: [], preferences: [], worklog: [] });
  });

  it("refuses a sixth pending proposal from one bot with a reason, instead of dropping an older one", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot, "fake", ws.id);
    const token = tokenOf(t, chat.chatId);
    // Five cards park; the tool calls block until answered.
    const parkedCalls = [1, 2, 3, 4, 5].map((n) => {
      const parked = call(a, token, "memory_propose", { kind: "worklog", text: `2026-12-02: pending line ${n}` });
      void parked.then(() => undefined);
      return parked;
    });
    await waitUntil(() => t!.manager.get(chat.chatId).snapshot().pending.filter((r) => r.id.startsWith("mem-")).length === 5, 20_000);
    const sixth = await call(a, token, "memory_propose", { kind: "worklog", text: "2026-12-02: one too many" });
    expect(sixth.status).toBe(429);
    expect(sixth.body.code).toBe("too_many_proposals");
    expect(sixth.body.message).toMatch(/unanswered memory proposals/i);
    // Accepting every card applies each row; answering one frees a slot for the next proposal.
    for (const left of [4, 3, 2, 1, 0]) {
      const pending = t!.manager.get(chat.chatId).snapshot().pending.find((r) => r.id.startsWith("mem-") && !r.id.endsWith("-edit"));
      if (!pending) break;
      await a.post(`/api/chats/${chat.chatId}/requests/${pending.id}`).send({ answer: { kind: "select", value: "Accept" } }).expect(200);
      // The card settles once its row is saved (the memory gate answers after the write), so wait for it to leave
      // before taking the next one; otherwise the loop answers the same card again.
      await waitUntil(() => t!.manager.get(chat.chatId).snapshot().pending.filter((r) => r.id.startsWith("mem-")).length === left, 20_000);
    }
    for (const parked of parkedCalls) await parked;
    const memory = await botMemory(a, bot.id);
    expect(memory.worklog).toHaveLength(5);
  });
});
