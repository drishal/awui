// Spend caps stop new bot work without stopping work already running: a hit per-bot
// or daily budget refuses a new delegation, a hit room or bot budget refuses a new room
// turn, and the in-flight child or turn settles on its own. Pure wording first, then
// the real routes through the fake harnesses.
import { afterEach, describe, expect, it } from "vitest";
import type { ChatItem, ChatSnapshot, DelegatedTaskView, RoomRecord, WorkspaceInfo } from "../../src/shared/protocol.js";
import { checkSpend, emptySpend, foldUsage, raiseOrStop, spendSummary, startOfDayUtc } from "../../src/server/boards/budgets.js";
import { runRoutine } from "../../src/server/routine-runner.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { botRuns, makeBot, makeRoom, openProject, send, snapshot, waitRecords, type Agent } from "../helpers/board.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

describe("spend verdicts", () => {
  it("stops new work at the invocation cap, priced or not", () => {
    expect(checkSpend({ cost: null, runs: 0 }, { maxCost: null, maxInvocations: 1 })).toEqual({ ok: true });
    expect(checkSpend({ cost: null, runs: 1 }, { maxCost: null, maxInvocations: 1 })).toEqual({
      ok: false,
      reason: "its 1 recorded invocation reached the cap of 1",
    });
    expect(checkSpend({ cost: null, runs: 5 }, { maxCost: 10, maxInvocations: null })).toEqual({ ok: true });
  });

  it("stops priced work at the dollar cap but never unpriced work", () => {
    expect(checkSpend({ cost: 0.04, runs: 2 }, { maxCost: 0.04, maxInvocations: null })).toEqual({
      ok: false,
      reason: "its $0.04 spend reached the cap of $0.04",
    });
    expect(checkSpend({ cost: 0.03, runs: 2 }, { maxCost: 0.04, maxInvocations: null })).toEqual({ ok: true });
    expect(checkSpend({ cost: null, runs: 99 }, { maxCost: 0.01, maxInvocations: null })).toEqual({ ok: true });
  });

  it("words the spend and the one Needs-you line", () => {
    expect(spendSummary({ cost: 0.04, runs: 2 })).toBe("2 runs · $0.04");
    expect(spendSummary({ cost: null, runs: 1 })).toBe("1 run · cost unavailable");
    const spend = { cost: 0.04, runs: 2 };
    expect(raiseOrStop('bot "Fixer"', spend, { ok: false, reason: "its $0.04 spend reached the cap of $0.04" })).toBe(
      'Budget hit: bot "Fixer" spent 2 runs · $0.04 (its $0.04 spend reached the cap of $0.04). No new bot work starts. Raise budget or Stop.',
    );
    expect(startOfDayUtc(Date.UTC(2026, 5, 4, 12, 30))).toBe(Date.UTC(2026, 5, 4, 0, 0));
  });

  it("folds priced usage and leaves the null-cost total alone", () => {
    const spend = emptySpend();
    foldUsage(spend, null);
    foldUsage(spend, { turns: 1, steps: 1, input: 1, cachedInput: 0, cacheWrite: 0, output: 1, cost: null, unpriced: 0 });
    expect(spend).toEqual({ cost: null, runs: 0 });
    foldUsage(spend, { turns: 1, steps: 1, input: 1, cachedInput: 0, cacheWrite: 0, output: 1, cost: 0.02, unpriced: 0 });
    foldUsage(spend, { turns: 1, steps: 1, input: 1, cachedInput: 0, cacheWrite: 0, output: 1, cost: 0.03, unpriced: 0 });
    expect(spend).toEqual({ cost: 0.05, runs: 0 });
  });
});

async function setup(limits?: { dailyBotInvocationsMax?: number }) {
  const app = await makeTestApp(limits ? { orchestrationLimits: limits } : {});
  t = app;
  const agent = await signedIn(app);
  const ws = (await agent.post("/api/workspaces/open").send({ path: app.project })).body as WorkspaceInfo;
  const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
  const token = app.manager.list().find((c) => c.chatId === chat.chatId)?.orchestration?.token;
  if (!token) throw new Error("the chat was spawned without an orchestration token");
  return { app, agent, ws, chat, token };
}

async function delegate(agent: Agent, token: string, args: Record<string, unknown>) {
  return agent.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool: "delegate_task", args });
}

describe("delegation budgets", () => {
  it("refuses a new delegation at a bot's invocation cap without stopping the in-flight child", async () => {
    const { agent, token, app } = await setup();
    const worker = await makeBot(agent, { name: "Fixer", harnessId: "fake", maxInvocations: 1 });

    const first = await delegate(agent, token, { brief: "slow work on the parser", profile: worker.id });
    expect(first.status).toBe(200);
    const firstId = (first.body.data as { taskId: string }).taskId;

    const refused = await delegate(agent, token, { brief: "more work", profile: worker.id });
    expect(refused.status).toBe(429);
    expect(refused.body.code).toBe("budget_exceeded");
    expect(refused.body.message).toContain("Raise budget");
    expect(refused.body.message).toContain("Stop");

    // The first child was not stopped mid-write: it still runs (or settled on its own), never cancelled.
    const status = await agent.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool: "task_status", args: { taskId: firstId } });
    const task = (status.body.data as { tasks: DelegatedTaskView[] }).tasks[0] as DelegatedTaskView;
    expect(["working", "result_available"]).toContain(task.state);
    expect(task.outcome === null || task.outcome === "done").toBe(true);
    expect(app.manager.list().some((c) => c.chatId === task.childChatId)).toBe(true);
  });

  it("refuses a new delegation when the daily all-bots invocation cap is hit", async () => {
    const { agent, token } = await setup({ dailyBotInvocationsMax: 1 });
    const worker = await makeBot(agent, { name: "Implementer", harnessId: "fake" });

    const first = await delegate(agent, token, { brief: "first work", profile: worker.id });
    expect(first.status).toBe(200);
    const refused = await delegate(agent, token, { brief: "second work", profile: worker.id });
    expect(refused.status).toBe(429);
    expect(refused.body.code).toBe("budget_exceeded");
    expect(refused.body.message).toContain("all bots today");
  });

  it("leaves an ordinary chat's delegation alone when the daily all-bots cap is hit", async () => {
    const { agent, token } = await setup({ dailyBotInvocationsMax: 1 });
    // No bot anywhere in this work: a plain chat delegating to a plain harness is not bot spend, so the
    // day's bot cap must not stop it (it used to count every task on the server).
    const first = await delegate(agent, token, { brief: "first work", harness: "fake" });
    expect(first.status).toBe(200);
    const second = await delegate(agent, token, { brief: "second work", harness: "fake" });
    expect(second.status).toBe(200);
  });

  it("counts a bot's own threads beside its tasks, so its caps stop its own delegating", async () => {
    const { agent, ws } = await setup();
    // Two runs allowed: this thread is one, so only one delegation may follow.
    const chief = await makeBot(agent, { name: "Chief", harnessId: "fake", maxInvocations: 2 });
    const thread = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, botId: chief.id }).expect(201)).body as ChatSnapshot;
    const chiefToken = t?.manager.list().find((c) => c.chatId === thread.chatId)?.orchestration?.token;
    if (!chiefToken) throw new Error("the bot thread was spawned without an orchestration token");

    const first = await delegate(agent, chiefToken, { brief: "one", harness: "fake" });
    expect(first.status).toBe(200);
    const refused = await delegate(agent, chiefToken, { brief: "two", harness: "fake" });
    expect(refused.status).toBe(429);
    expect(refused.body.code).toBe("budget_exceeded");
    expect(refused.body.message).toContain('bot "Chief"');
  });
});

describe("room turn budgets", () => {
  it("refuses a new turn at a member bot's invocation cap, after the first turn ran", async () => {
    t = await makeTestApp();
    try {
      const a = await signedIn(t);
      const ws = await openProject(t, a);
      const lead = await makeBot(a, { name: "Atlas", harnessId: "fake", role: "lead", maxInvocations: 1 });
      const room = await makeRoom(a, ws.id, [{ botId: lead.id, handle: "atlas" }]);
      await send(a, room.room.id, "hello room");
      const done = await waitRecords(a, room.room.id, (s) => s.activeTurn === null && botRuns(s).length === 1);
      expect(botRuns(done)).toHaveLength(1);

      const refused = await a.post(`/api/rooms/${room.room.id}/messages`).send({ text: "a second turn", mentions: [] });
      expect(refused.status).toBe(429);
      expect(refused.body.code).toBe("budget_exceeded");
      expect(refused.body.error).toContain("Raise budget");
    } finally {
      await t.close();
      t = null;
    }
  });

  it("refuses a new turn when the room's dollar cap is hit, and the turn before still settled", async () => {
    t = await makeTestApp();
    try {
      const a = await signedIn(t);
      const ws = await openProject(t, a);
      const lead = await makeBot(a, { name: "Atlas", harnessId: "fake", role: "lead" });
      const room = await makeRoom(a, ws.id, [{ botId: lead.id, handle: "atlas" }]);
      await send(a, room.room.id, "priced hello");
      const done = await waitRecords(a, room.room.id, (s) => s.activeTurn === null && botRuns(s).length === 1);
      expect(botRuns(done)).toHaveLength(1);
      const spent = (await snapshot(a, room.room.id)).usage;
      expect(spent.cost).not.toBeNull();

      await a.patch(`/api/rooms/${room.room.id}`).send({ budgets: { maxCost: 0.001 } }).expect(200);
      const refused = await a.post(`/api/rooms/${room.room.id}/messages`).send({ text: "priced hello again", mentions: [] });
      expect(refused.status).toBe(429);
      expect(refused.body.code).toBe("budget_exceeded");
    } finally {
      await t.close();
      t = null;
    }
  });
});

/** The Needs-you lines a chat's own server posted (a hit budget's, with its action). */
function budgetLines(chat: ChatSnapshot): Array<Extract<ChatItem, { kind: "notice" }>> {
  return chat.items.filter((item): item is Extract<ChatItem, { kind: "notice" }> => item.kind === "notice" && item.action?.kind === "raise-budget");
}

describe("the Needs-you line a hit budget posts", () => {
  it("posts one line per budget per day on the bot's thread, offering Raise budget", async () => {
    const { agent, token, app } = await setup();
    const worker = await makeBot(agent, { name: "Fixer", harnessId: "fake", maxInvocations: 1 });
    await delegate(agent, token, { brief: "first work", profile: worker.id }).then((r) => expect(r.status).toBe(200));
    await delegate(agent, token, { brief: "second work", profile: worker.id }).then((r) => expect(r.status).toBe(429));

    const thread = app.manager.list().find((chat) => chat.orchestration?.token === token);
    const lines = budgetLines(thread?.snapshot() as ChatSnapshot);
    expect(lines).toHaveLength(1);
    expect(lines[0]?.text).toContain('bot "Fixer"');
    expect(lines[0]?.text).toContain("Raise budget or Stop");
    expect(lines[0]?.action).toEqual({ kind: "raise-budget", botId: worker.id });

    // The same budget refusing again is not news: one line a day.
    await delegate(agent, token, { brief: "third work", profile: worker.id }).then((r) => expect(r.status).toBe(429));
    expect(budgetLines(thread?.snapshot() as ChatSnapshot)).toHaveLength(1);
  });

  it("posts the room's line as one notice record, not one per refused message", async () => {
    t = await makeTestApp();
    try {
      const a = await signedIn(t);
      const ws = await openProject(t, a);
      const lead = await makeBot(a, { name: "Atlas", harnessId: "fake", role: "lead" });
      const room = await makeRoom(a, ws.id, [{ botId: lead.id, handle: "atlas" }]);
      await send(a, room.room.id, "priced hello");
      await waitRecords(a, room.room.id, (s) => s.activeTurn === null && botRuns(s).length === 1);
      await a.patch(`/api/rooms/${room.room.id}`).send({ budgets: { maxCost: 0.001 } }).expect(200);
      await a.post(`/api/rooms/${room.room.id}/messages`).send({ text: "over budget", mentions: [] }).then((r) => expect(r.status).toBe(429));
      await a.post(`/api/rooms/${room.room.id}/messages`).send({ text: "over budget again", mentions: [] }).then((r) => expect(r.status).toBe(429));

      // The record is appended off the refusal path, so wait for it rather than guessing.
      const snap = await waitRecords(a, room.room.id, (s) => s.records.some((record) => record.kind === "notice" && record.action?.kind === "raise-budget"));
      const lines = snap.records.filter((record): record is Extract<RoomRecord, { kind: "notice" }> => record.kind === "notice" && record.action?.kind === "raise-budget");
      expect(lines).toHaveLength(1);
      expect(lines[0]?.action).toEqual({ kind: "raise-budget", roomId: room.room.id });
      expect(lines[0]?.text).toContain("Raise budget or Stop");
    } finally {
      await t.close();
      t = null;
    }
  });
});

describe("room budget edits", () => {
  it("clears a room's dollar cap when the patch sends null", async () => {
    t = await makeTestApp();
    try {
      const a = await signedIn(t);
      const ws = await openProject(t, a);
      const lead = await makeBot(a, { name: "Atlas", harnessId: "fake", role: "lead" });
      const room = await makeRoom(a, ws.id, [{ botId: lead.id, handle: "atlas" }]);

      const set = await a.patch(`/api/rooms/${room.room.id}`).send({ budgets: { maxCost: 0.5 } }).expect(200);
      expect((set.body as { budgets: { maxCost: number | null } }).budgets.maxCost).toBe(0.5);
      // A cap that could only be raised would be a one-way door: null removes it again.
      const cleared = await a.patch(`/api/rooms/${room.room.id}`).send({ budgets: { maxCost: null } }).expect(200);
      expect((cleared.body as { budgets: { maxCost: number | null } }).budgets.maxCost).toBeNull();
      await send(a, room.room.id, "a turn after the cap was cleared");
      const done = await waitRecords(a, room.room.id, (s) => s.activeTurn === null && botRuns(s).length === 1);
      expect(botRuns(done)).toHaveLength(1);
    } finally {
      await t.close();
      t = null;
    }
  });
});

describe("routine budget hook", () => {
  it("records a skipped run and opens no chat when the gate refuses", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const routine = {
      id: "r1",
      name: "Nightly review",
      prompt: "Review today's commits",
      harnessId: "fake",
      workspaceId: ws.id,
      cadence: { kind: "daily", hour: 9, minute: 0 },
      precheck: "",
      timezone: "",
      until: null,
      maxRuns: null,
      graceMinutes: 0,
      hook: null,
      runs: 0,
      halted: null,
      enabled: true,
      nextRunAt: Date.now(),
      lastRunAt: null,
      lastRunOutcome: null,
      lastRunDetail: null,
    } as const;
    const before = t.manager.list().length;
    const result = await runRoutine({ ...routine }, ws, t.registry.get("fake")!, t.manager, {
      budgetGate: async () => ({ ok: false as const, reason: "Budget hit: all bots today spent 3 runs (cap 1). No new bot work starts. Raise budget or Stop." }),
    });
    expect(result.chat).toBeNull();
    expect(result.detail).toContain("Budget hit");
    expect(result.run?.outcome).toBe("skipped");
    expect(t.manager.list().length).toBe(before);
    void a;
  });
});
