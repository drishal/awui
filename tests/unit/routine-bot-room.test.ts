// Routines as a bot's standing jobs (GRO-44 Phase 2, commit 3): a routine with
// `botId` runs as that bot — profile, memory, budget, on the bot's own harness —
// and its chat is tagged as the bot's; a routine with `roomId` posts into the
// room and opens no chat. A hit budget skips the run with the same Raise budget /
// Stop line instead of opening work. Plain routines keep working as today.
import { afterEach, describe, expect, it } from "vitest";
import type { BotProfile, ProjectSession, Routine, RoutineRun, SessionsOverview } from "../../src/shared/protocol.js";
import { buildTeam } from "../../src/web/team.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { agent, botRuns, makeBot, makeRoom, openProject, snapshot, waitRecords, waitUntil } from "../helpers/board.js";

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

async function tagOf(a: Awaited<ReturnType<typeof signedIn>>, sessionId: string): Promise<string | undefined> {
  const overview = (await a.get("/api/sessions").expect(200)).body as SessionsOverview;
  return overview.sessions.find((session) => session.id === sessionId)?.bot;
}

async function saveRoutine(a: Awaited<ReturnType<typeof signedIn>>, body: Record<string, unknown>): Promise<Routine> {
  const res = await a.put("/api/routines").send(body);
  if (res.status !== 200) throw new Error(`routine save failed: ${res.status} ${JSON.stringify(res.body)}`);
  return res.body as Routine;
}

function runNow(a: Awaited<ReturnType<typeof signedIn>>, id: string) {
  return a.post(`/api/routines/${id}/run`).send({});
}

describe("routines as a bot or into a room", () => {
  it("runs a bot routine as that bot, tagged on the bot's harness with its memory", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    await a.put(`/api/bots/${bot.id}/memory`).send({ rules: ["Cite the failing test first."], preferences: [], worklog: [] }).expect(200);
    const routine = await saveRoutine(a, { name: "Nightly", prompt: "Review today's commits", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, botId: bot.id });
    expect(routine.botId).toBe(bot.id);
    const before = t.manager.list().length;
    const res = await runNow(a, routine.id).expect(202);
    const chatId = (res.body as { chatId: string }).chatId;
    expect(typeof chatId).toBe("string");
    expect(t.manager.list().length).toBe(before + 1);
    expect(t.manager.get(chatId).bot?.id).toBe(bot.id);
    await waitUntil(() => t?.manager.get(chatId).status === "idle");
    const sessionId = t.manager.get(chatId).sessionId as string;
    expect(sessionId).toMatch(/^fake:/);
    // The session is tagged as the bot's, on the bot's own harness, carrying its memory.
    // (A routine's run stays out of the session list by design, so the tag is read here,
    // not through the overview a sidebar reads for ordinary chats.)
    await waitUntil(() => t?.marks.get(sessionId)?.bot === bot.id);
    expect(t?.marks.get(sessionId)?.bot).toBe(bot.id);
    expect(promptsOf(t, sessionId).join("\n")).toContain("Cite the failing test first.");
  });

  it("posts a room routine into the room and opens no chat", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const lead = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const room = await makeRoom(a, ws.id, [{ botId: lead.id, handle: "atlas" }]);
    const routine = await saveRoutine(a, { name: "Sync", prompt: "What got done today?", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, roomId: room.room.id });
    const before = t.manager.list().length;
    const res = await runNow(a, routine.id).expect(202);
    expect((res.body as { roomId: string }).roomId).toBe(room.room.id);
    expect((res.body as Record<string, unknown>).chatId).toBeUndefined();
    // No chat opens for a room post.
    expect(t.manager.list().length).toBe(before);
    await waitRecords(a, room.room.id, (s) => s.records.some((record) => record.kind === "user" && record.text === "What got done today?"));
    // Let the posted turn settle before teardown: a persist racing close is the known flake.
    const snap = await waitRecords(a, room.room.id, (s) => s.activeTurn === null);
    const runs = (await a.get(`/api/routines/runs?routineId=${routine.id}`).expect(200)).body.runs as RoutineRun[];
    expect(runs[0]).toMatchObject({ routineId: routine.id, outcome: "posted" });
    expect(runs[0]?.detail).toContain('posted into room "Room"');
  });

  it("starts a bot routine on the bot's model, thinking and permission mode", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake", model: "acme/gpt-5.5-mini", thinkingLevel: "high", permissionMode: "acceptEdits" });
    const routine = await saveRoutine(a, { name: "Nightly", prompt: "hello routine", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, botId: bot.id });
    const res = await runNow(a, routine.id).expect(202);
    const chat = t.manager.get((res.body as { chatId: string }).chatId);
    // Before send: the routine's prompt must not run on the harness's defaults.
    expect(chat.snapshot().config).toMatchObject({ model: "acme/gpt-5.5-mini", thinkingLevel: "high", permissionMode: "acceptEdits" });
    expect(promptsOf(t, chat.sessionId!).join("\n")).toContain("hello routine");
    await waitUntil(() => chat.status === "idle");
  });

  it("disposes a bot routine whose startup settings are refused and fails one slot", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake", model: "acme/gpt-5.5-mini", permissionMode: "acceptEdits" });
    await a.patch(`/api/bots/${bot.id}`).send({ model: "removed/model" }).expect(200);
    const routine = await saveRoutine(a, { name: "Nightly", prompt: "hello routine", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, botId: bot.id });
    const res = await runNow(a, routine.id);
    expect(res.status).toBe(409);
    expect(JSON.stringify(res.body)).toContain("Unknown model");
    expect(t.manager.list()).toHaveLength(0);
    const runs = (await a.get(`/api/routines/runs?routineId=${routine.id}`).expect(200)).body.runs as RoutineRun[];
    expect(runs).toHaveLength(1);
    expect(runs[0]).toMatchObject({ outcome: "failed", detail: "Unknown model" });
  });

  it("keeps a plain routine working as today: an untagged chat, no room post", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const routine = await saveRoutine(a, { name: "Nightly", prompt: "hello routine", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 } });
    expect(routine.botId).toBeNull();
    expect(routine.roomId).toBeNull();
    const res = await runNow(a, routine.id).expect(202);
    const chat = t.manager.get((res.body as { chatId: string }).chatId);
    expect(chat.bot).toBeUndefined();
    await waitUntil(() => t?.manager.get(chat.chatId).status === "idle");
  });

  it("skips a run on a hit bot budget, opening no chat, with the Raise budget line", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake", maxInvocations: 0 });
    const routine = await saveRoutine(a, { name: "Nightly", prompt: "hello routine", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, botId: bot.id });
    const before = t.manager.list().length;
    const res = await runNow(a, routine.id);
    expect(res.status).toBe(409);
    expect(String(res.body.error ?? JSON.stringify(res.body))).toMatch(/Budget hit/);
    expect(t.manager.list().length).toBe(before);
    const runs = (await a.get(`/api/routines/runs?routineId=${routine.id}`).expect(200)).body.runs as RoutineRun[];
    expect(runs[0]).toMatchObject({ outcome: "skipped" });
    expect(String(runs[0]?.detail)).toMatch(/Budget hit.*Raise budget or Stop/);
  });

  it("skips a room routine on a hit budget and posts the Raise budget line into the room", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const lead = await makeBot(a, { name: "Atlas", harnessId: "fake", maxInvocations: 0 });
    const room = await makeRoom(a, ws.id, [{ botId: lead.id, handle: "atlas" }]);
    const routine = await saveRoutine(a, { name: "Sync", prompt: "What got done today?", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, roomId: room.room.id });
    const res = await runNow(a, routine.id);
    expect(res.status).toBe(409);
    const snap = await waitRecords(a, room.room.id, (s) => s.records.some((record) => record.kind === "notice" && record.text.includes("Budget hit")));
    const line = snap.records.find((record) => record.kind === "notice" && record.text.includes("Budget hit"));
    expect(line).toBeDefined();
    expect(line?.kind === "notice" && line.action).toMatchObject({ kind: "raise-budget" });
    const posted = botRuns(snap).length;
    expect(posted).toBe(0);
  });

  it("refuses both a bot and a room at save with bot_and_room", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const room = await makeRoom(a, ws.id, [{ botId: bot.id, handle: "atlas" }]);
    const res = await a.put("/api/routines").send({ name: "Ambiguous", prompt: "hi", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, botId: bot.id, roomId: room.room.id });
    expect(res.status).toBe(400);
    expect((res.body as { code?: string }).code).toBe("bot_and_room");
    expect(((await a.get("/api/routines").expect(200)).body as { routines: Routine[] }).routines).toEqual([]);
  });

  it("refuses an unknown bot, a mismatched harness, an unknown room, and a used bot's deletion", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const other = await makeBot(a, { name: "Scout", harnessId: "fake-b" });
    // Unknown bot and unknown room are refused at save time, not at 3 a.m.
    expect((await a.put("/api/routines").send({ name: "Bad bot", prompt: "hi", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, botId: "nope" })).status).toBe(404);
    expect((await a.put("/api/routines").send({ name: "Bad harness", prompt: "hi", harnessId: "fake-b", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, botId: bot.id })).status).toBe(400);
    expect((await a.put("/api/routines").send({ name: "Bad room", prompt: "hi", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, roomId: "nope" })).status).toBe(404);
    // A bot a routine runs as cannot be deleted until the routine lets it go.
    const routine = await saveRoutine(a, { name: "Nightly", prompt: "hi", harnessId: "fake", workspaceId: ws.id, cadence: { kind: "daily", hour: 9, minute: 0 }, botId: bot.id });
    expect((await a.delete(`/api/bots/${bot.id}`)).status).toBe(409);
    expect((await a.delete(`/api/bots/${other.id}`)).status).toBe(200);
    void routine;
  });
});

describe("team bot routines", () => {
  it("lists a bot's routines under it with next run and last verdict", async () => {
    const bot = { id: "b1", name: "Atlas", harnessId: "fake", role: "" } as BotProfile;
    const team = buildTeam({
      bots: [bot],
      harnesses: [],
      rooms: [],
      sessions: [] as ProjectSession[],
      routines: [
        { id: "r1", name: "Sync", botId: "b1", roomId: null, nextRunAt: 1_000, lastRunOutcome: "posted", lastRunDetail: "into Team" } as unknown as Routine,
        { id: "r2", name: "Watch", botId: null, roomId: null, nextRunAt: null, lastRunOutcome: null, lastRunDetail: null } as unknown as Routine,
      ],
    });
    expect(team.bots).toHaveLength(1);
    expect(team.bots[0]?.routines.map((r) => r.name)).toEqual(["Sync"]);
    expect(team.bots[0]?.routines[0]).toMatchObject({ nextRunAt: 1_000, lastRunOutcome: "posted", lastRunDetail: "into Team" });
  });
});
