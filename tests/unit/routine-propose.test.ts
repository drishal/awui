// `routine_propose`: a chat's agent asks for a standing routine, a person answers one card.
// Nothing is created by the model, nothing runs before that answer, and an Accept lands in the
// routines list through the dialog's own save. The card is an ordinary select request, so the
// tests read it from the chat's snapshot and answer it through the ordinary answer route.
import request from "supertest";
import { afterEach, describe, expect, it } from "vitest";
import type { ChatSnapshot, InteractionRequest, Routine, WorkspaceInfo } from "../../src/shared/protocol.js";
import { FakeAwuiAdapter } from "../../src/server/harness/fake-awui.js";
import { makeTestApp, PASS, USER, signedIn, type TestApp } from "../helpers/app.js";
import { agent, makeBot, openProject, waitUntil } from "../helpers/board.js";

type Agent = Awaited<ReturnType<typeof signedIn>>;

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

/** One tool call as the chat's child would make it. */
function call(a: Agent, token: string, tool: string, args: unknown) {
  return a.post("/api/orchestration/call").set("x-awui-orch-token", token).send({ tool, args });
}

function tokenOf(app: TestApp, chatId: string): string {
  const token = app.manager.list().find((c) => c.chatId === chatId)?.orchestration?.token;
  if (!token) throw new Error(`chat ${chatId} has no orchestration token`);
  return token;
}

const proposal = (over: Record<string, unknown> = {}) => ({ name: "Morning check", prompt: "Check the open PRs and report.", schedule: { kind: "interval", minutes: 1440 }, ...over });

async function botThread(a: Agent, app: TestApp, botId: string, workspaceId: string, harnessId = "fake"): Promise<ChatSnapshot> {
  const chat = (await a.post("/api/chats").send({ harnessId, workspaceId, botId }).expect(201)).body as ChatSnapshot;
  await waitUntil(() => app.manager.get(chat.chatId).status === "idle");
  return app.manager.get(chat.chatId).snapshot();
}

/** The proposal's card on the chat, once it is drawn. */
async function routineCard(app: TestApp, chatId: string): Promise<InteractionRequest> {
  await waitUntil(() => app.manager.get(chatId).snapshot().pending.some((r) => r.id.startsWith("rtn-") && !r.id.endsWith("-edit")));
  const card = app.manager.get(chatId).snapshot().pending.find((r) => r.id.startsWith("rtn-") && !r.id.endsWith("-edit"));
  if (!card) throw new Error("no routine card");
  return card;
}

async function routines(a: Agent): Promise<Routine[]> {
  return (await a.get("/api/routines").expect(200)).body.routines as Routine[];
}

describe("routine_propose", () => {
  it("Accept creates the routine switched off, and it is the dialog's routine", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "routine_propose", proposal());
    void parked.then(() => undefined);
    const card = await routineCard(t, chat.chatId);
    // The schedule and the whole prompt are on the card: a person answers what would run, and when.
    expect(card.title).toBe("Add a routine?");
    expect(card.message).toContain("every day at 00:00");
    expect(card.message).toContain("Check the open PRs and report.");
    expect(card.message).toContain("as Atlas");
    expect(card.options).toEqual(["Accept", "Accept and turn on", "Edit", "Decline"]);
    // Nothing exists before the answer.
    expect(await routines(a)).toEqual([]);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Accept" } }).expect(200);
    const done = await parked;
    expect(done.status).toBe(200);
    expect(done.body.data).toMatchObject({ state: "created", enabled: false });
    const [saved] = await routines(a);
    expect(saved).toMatchObject({ name: "Morning check", prompt: "Check the open PRs and report.", harnessId: "fake", workspaceId: ws.id, botId: bot.id, enabled: false, cadence: { kind: "daily", hour: 0, minute: 0 } });
    expect(done.body.data.routineId).toBe(saved?.id);
    // The card is settled with the truth: created, off.
    const item = t.manager.get(chat.chatId).snapshot().items.find((entry) => entry.kind === "request" && entry.request.id === card.id) as { outcome?: string } | undefined;
    expect(item?.outcome).toBe("Added, switched off");
    expect(String(done.body.text)).toMatch(/switched off/i);
  });

  it("Accept and turn on creates it enabled", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "routine_propose", proposal({ schedule: { kind: "cron", expr: "30 9 * * 1-5" } }));
    void parked.then(() => undefined);
    const card = await routineCard(t, chat.chatId);
    expect(card.message).toContain("cron 30 9 * * 1-5");
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Accept and turn on" } }).expect(200);
    const done = await parked;
    expect(done.body.data).toMatchObject({ state: "created", enabled: true });
    const [saved] = await routines(a);
    expect(saved).toMatchObject({ enabled: true, cadence: { kind: "cron", expr: "30 9 * * 1-5" } });
    expect(saved?.nextRunAt).toEqual(expect.any(Number));
  });

  it("Decline creates nothing, and says so to the agent", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "routine_propose", proposal());
    void parked.then(() => undefined);
    const card = await routineCard(t, chat.chatId);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Decline" } }).expect(200);
    const done = await parked;
    expect(done.body.data).toMatchObject({ state: "declined" });
    expect(String(done.body.text)).toMatch(/declined/i);
    expect(await routines(a)).toEqual([]);
    // Declining is final for that card: the answer route refuses a second answer.
    expect((await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Accept" } })).status).toBe(409);
  });

  it("Edit raises an input card with the prompt, and creates the routine with the edited text, switched off", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "routine_propose", proposal());
    void parked.then(() => undefined);
    const card = await routineCard(t, chat.chatId);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Edit" } }).expect(200);
    await waitUntil(() => t!.manager.get(chat.chatId).snapshot().pending.some((r) => r.id === `${card.id}-edit`));
    const edit = t.manager.get(chat.chatId).snapshot().pending.find((r) => r.id === `${card.id}-edit` as string);
    expect(edit?.prefill).toBe("Check the open PRs and report.");
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}-edit`).send({ answer: { kind: "input", value: "Check the open PRs, then the failing tests." } }).expect(200);
    const done = await parked;
    expect(done.body.data).toMatchObject({ state: "created", enabled: false });
    const [saved] = await routines(a);
    expect(saved).toMatchObject({ prompt: "Check the open PRs, then the failing tests.", enabled: false });
  });

  it("refuses a credential in the prompt before any card exists", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const refused = await call(a, tokenOf(t, chat.chatId), "routine_propose", proposal({ prompt: "Deploy with api-key: sk-abcdef123456" }));
    expect(refused.status).toBe(422);
    expect(refused.body.code).toBe("secret_refused");
    expect(JSON.stringify(refused.body)).toMatch(/keychain/i);
    expect(t.manager.get(chat.chatId).snapshot().pending.some((r) => r.id.startsWith("rtn-"))).toBe(false);
    // The Edit card's free text cannot carry one either: it is the same check.
    const parked = call(a, tokenOf(t, chat.chatId), "routine_propose", proposal());
    void parked.then(() => undefined);
    const card = await routineCard(t, chat.chatId);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Edit" } }).expect(200);
    await waitUntil(() => t!.manager.get(chat.chatId).snapshot().pending.some((r) => r.id === `${card.id}-edit`));
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}-edit`).send({ answer: { kind: "input", value: "token: sk-abcdef123456" } }).expect(200);
    const done = await parked;
    expect(String(done.body.text)).toMatch(/not added/i);
    expect(String(done.body.text)).toMatch(/keychain/i);
    expect(await routines(a)).toEqual([]);
    const snapshot = t.manager.get(chat.chatId).snapshot();
    expect(snapshot.items.some((entry) => entry.kind === "notice" && /keychain/i.test(entry.text))).toBe(true);
  });

  it("refuses a bot other than the caller's own, and refuses a bot with a room", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const other = await makeBot(a, { name: "Borealis", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const foreign = await call(a, tokenOf(t, chat.chatId), "routine_propose", proposal({ botId: other.id }));
    expect(foreign.status).toBe(403);
    expect(foreign.body.code).toBe("not_your_bot");
    // A chat with no bot of its own may name none either.
    const plain = (await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id }).expect(201)).body as ChatSnapshot;
    await waitUntil(() => t!.manager.get(plain.chatId).status === "idle");
    expect((await call(a, tokenOf(t, plain.chatId), "routine_propose", proposal({ botId: bot.id }))).status).toBe(403);
    // A bot and a room are mutually exclusive, as the dialog's own save says.
    const room = (await a.post("/api/rooms").send({ name: "Standup", workspaceId: ws.id, members: [{ botId: bot.id }] }).expect(201)).body as { room: { id: string } };
    const both = await call(a, tokenOf(t, chat.chatId), "routine_propose", proposal({ botId: bot.id, roomId: room.room.id }));
    expect(both.status).toBe(400);
    expect(both.body.code).toBe("invalid_request");
    expect(t.manager.get(chat.chatId).snapshot().pending.some((r) => r.id.startsWith("rtn-"))).toBe(false);
  });

  it("refuses another chat's card, and only the chat that raised it creates the routine", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const other = await botThread(a, t, bot.id, ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "routine_propose", proposal());
    void parked.then(() => undefined);
    const card = await routineCard(t, chat.chatId);
    // A second thread of the same bot is not the one that asked: its answer route has no such card.
    const foreign = await a.post(`/api/chats/${other.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Accept" } });
    expect(foreign.status).toBe(409);
    expect(await routines(a)).toEqual([]);
    // The thread that raised it answers, as usual.
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Accept" } }).expect(200);
    expect((await parked).body.data).toMatchObject({ state: "created" });
    expect(await routines(a)).toHaveLength(1);
  });

  it("refuses a fourth unanswered proposal on one chat, with the reason", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const token = tokenOf(t, chat.chatId);
    const parked = [1, 2, 3].map((n) => {
      const one = call(a, token, "routine_propose", proposal({ name: `Check ${n}`, waitMs: 20_000 }));
      void one.then(() => undefined);
      return one;
    });
    await waitUntil(() => t!.manager.get(chat.chatId).snapshot().pending.filter((r) => r.id.startsWith("rtn-")).length === 3, 20_000);
    const fourth = await call(a, token, "routine_propose", proposal({ name: "Check 4" }));
    expect(fourth.status).toBe(429);
    expect(fourth.body.code).toBe("too_many_proposals");
    expect(fourth.body.message).toMatch(/already waiting/i);
    // Answering one frees a slot: the cap is on unanswered cards, not on proposals ever made.
    for (const left of [2, 1, 0]) {
      const next = t.manager.get(chat.chatId).snapshot().pending.find((r) => r.id.startsWith("rtn-") && !r.id.endsWith("-edit"));
      if (!next) break;
      await a.post(`/api/chats/${chat.chatId}/requests/${next.id}`).send({ answer: { kind: "select", value: "Decline" } }).expect(200);
      // The card settles once its proposal leaves the pending list; answering the next too soon
      // would reach for a card already gone.
      await waitUntil(() => t!.manager.get(chat.chatId).snapshot().pending.filter((r) => r.id.startsWith("rtn-")).length === left, 20_000);
    }
    for (const one of parked) await one;
  });

  it("re-raises an unanswered card when the thread is reopened", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "routine_propose", proposal({ waitMs: 50 }));
    void parked.then(() => undefined);
    const card = await routineCard(t, chat.chatId);
    await parked;
    const session = t.manager.get(chat.chatId).sessionId;
    await a.post(`/api/chats/${chat.chatId}/dispose`).expect(200);
    const resumed = await a.post("/api/chats/resume").send({ harnessId: "fake", workspaceId: ws.id, sessionId: session });
    expect(resumed.status).toBe(200);
    const reopened = resumed.body as ChatSnapshot;
    const again = await routineCard(t, reopened.chatId);
    expect(again.id).toBe(card.id);
    expect(again.createdAt).toBe(card.createdAt);
    await a.post(`/api/chats/${reopened.chatId}/requests/${again.id}`).send({ answer: { kind: "select", value: "Accept" } }).expect(200);
    await waitUntil(() => t!.manager.get(reopened.chatId).snapshot().pending.every((r) => !r.id.startsWith("rtn-")));
    expect((await routines(a)).map((routine) => routine.enabled)).toEqual([false]);
  });

  it("a stale bot is refused at Accept, and the card says nothing was added", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "routine_propose", proposal());
    void parked.then(() => undefined);
    const card = await routineCard(t, chat.chatId);
    // The bot is deleted while the card waits: the routine can no longer run as it.
    await a.delete(`/api/bots/${bot.id}`).expect(200);
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Accept" } }).expect(200);
    const done = await parked;
    expect(done.body.data).toMatchObject({ state: "declined" });
    expect(String(done.body.text)).toMatch(/not added/i);
    expect(String(done.body.text)).toMatch(/no such bot/i);
    expect(await routines(a)).toEqual([]);
    const item = t.manager.get(chat.chatId).snapshot().items.find((entry) => entry.kind === "request" && entry.request.id === card.id) as { outcome?: string } | undefined;
    expect(item?.outcome).toMatch(/^Not added:/);
  });

  it("refuses an interval a routine cadence cannot say, and a cron the dialog cannot run", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const token = tokenOf(t, chat.chatId);
    const ninety = await call(a, token, "routine_propose", proposal({ schedule: { kind: "interval", minutes: 90 } }));
    expect(ninety.status).toBe(400);
    expect(ninety.body.code).toBe("invalid_request");
    expect(ninety.body.message).toMatch(/cron expression/i);
    const broken = await call(a, token, "routine_propose", proposal({ schedule: { kind: "cron", expr: "0 9 * *" } }));
    expect(broken.status).toBe(400);
    expect(broken.body.code).toBe("invalid_request");
    expect(t.manager.get(chat.chatId).snapshot().pending.some((r) => r.id.startsWith("rtn-"))).toBe(false);
  });

  it("a read-only dispatcher thread may propose, on a card like anyone's", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await agent(t);
    const home = (await a.post("/api/workspaces/open").send({ path: t.root }).expect(200)).body as WorkspaceInfo;
    const chief = await makeBot(a, { name: "Chief", harnessId: "awui", dispatcher: true });
    const thread = await botThread(a, t, chief.id, home.id, "awui");
    const parked = call(a, tokenOf(t, thread.chatId), "routine_propose", proposal({ prompt: "Plan the week." }));
    void parked.then(() => undefined);
    const card = await routineCard(t, thread.chatId);
    await a.post(`/api/chats/${thread.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Accept" } }).expect(200);
    const done = await parked;
    expect(done.body.data).toMatchObject({ state: "created" });
    // It runs on the thread's own harness and in the thread's own project.
    const [saved] = await routines(a);
    expect(saved).toMatchObject({ harnessId: "awui", workspaceId: home.id, botId: chief.id });
  });
});

describe("the routine card's grants", () => {
  const LAN = "192.168.1.50";
  const lanHost = (port: number) => `${LAN}:${port}`;
  const signIn = async (invite?: string) => {
    const res = await request(t!.server).post("/api/login").set("Host", lanHost(t!.port)).send({ username: USER, password: PASS, ...(invite ? { invite } : {}) });
    return String((res.headers["set-cookie"] as unknown as string[])[0]).split(";")[0] as string;
  };
  const createInvite = async (cookie: string, grants: string[]) => {
    const created = await request(t!.server).post("/api/invites").set("Host", lanHost(t!.port)).set("Cookie", cookie).send({ name: "Phone", grants });
    return created.body as { invite: { id: string }; secret: string };
  };
  const inviteSignIn = async (id: string, secret: string) => {
    return request(t!.server).post("/api/login").set("Host", lanHost(t!.port)).send({ invite: id, inviteSecret: secret });
  };

  it("chat.approve accepts a routine card but cannot type its Edit text", async () => {
    t = await makeTestApp({ withPassword: true, lanHosts: [LAN] });
    const host = lanHost(t.port);
    const fullCookie = await signIn();
    const created = await createInvite(fullCookie, ["chat.read", "chat.approve"]);
    const limitedCookie = String((await inviteSignIn(created.invite.id, created.secret)).headers["set-cookie"] as unknown as string[]).split(";")[0] as string;
    const a = await agent(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const chat = await botThread(a, t, bot.id, ws.id);
    const parked = call(a, tokenOf(t, chat.chatId), "routine_propose", proposal());
    void parked.then(() => undefined);
    const card = await routineCard(t, chat.chatId);
    // The Edit card's free text becomes the routine's prompt: a write, so it needs boards.manage.
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}`).send({ answer: { kind: "select", value: "Edit" } }).expect(200);
    await waitUntil(() => t!.manager.get(chat.chatId).snapshot().pending.some((r) => r.id === `${card.id}-edit`));
    const typed = await request(t.server).post(`/api/chats/${chat.chatId}/requests/${card.id}-edit`).set("Host", host).set("Cookie", limitedCookie).send({ answer: { kind: "input", value: "Do the thing." } });
    expect(typed.status).toBe(403);
    expect(typed.body.code).toBe("missing_grant");
    expect(typed.body.grant).toBe("boards.manage");
    // The model's own words are an approval: chat.approve answers them.
    await a.post(`/api/chats/${chat.chatId}/requests/${card.id}-edit`).send({ answer: { kind: "input", value: "Do the thing." } }).expect(200);
    await parked;
    const second = call(a, tokenOf(t, chat.chatId), "routine_propose", proposal({ name: "Evening check" }));
    void second.then(() => undefined);
    const accepted = await routineCard(t, chat.chatId);
    const answered = await request(t.server).post(`/api/chats/${chat.chatId}/requests/${accepted.id}`).set("Host", host).set("Cookie", limitedCookie).send({ answer: { kind: "select", value: "Accept" } });
    expect(answered.status).toBe(200);
    expect((await second).body.data).toMatchObject({ state: "created" });
    expect((await routines(a)).map((routine) => routine.enabled)).toEqual([false, false]);
  });
});
