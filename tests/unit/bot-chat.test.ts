// A chat started as a bot profile: it runs on that bot's own harness, takes the profile's
// settings where the request picked none, tags its session once the harness names one, and
// carries the profile's instructions in the hidden envelope on every send while the transcript
// shows only the user's words (GRO-44 P0.3).
import { afterEach, describe, expect, it } from "vitest";
import type { BotProfile, ChatSnapshot, SessionsOverview, UserItem } from "../../src/shared/protocol.js";
import { ENVELOPE_BEGIN } from "../../src/server/envelope.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { FakeAwuiAdapter } from "../../src/server/harness/fake-awui.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { makeBot, openProject, waitUntil, type Agent } from "../helpers/board.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

const userTexts = (chat: ChatSnapshot): string[] => chat.items.filter((item): item is UserItem => item.kind === "user").map((item) => item.text);

/** What the harness itself received for a session: the prompts as sent, contract and all. */
function promptsOf(app: TestApp, sessionId: string): string[] {
  const nativeId = sessionId.slice(sessionId.indexOf(":") + 1);
  const adapter = app.registry.get(sessionId.slice(0, sessionId.indexOf(":"))) as FakeAdapter;
  const session = adapter.sessions.get(nativeId);
  if (!session) throw new Error(`no fake session ${nativeId}`);
  return session.messages.filter((m) => (m as { role?: unknown }).role === "user").map((m) => String((m as { content?: unknown }).content ?? ""));
}

/** The bot tag a session carries, read the way the sidebar reads it. */
async function tagOf(a: Agent, sessionId: string): Promise<string | undefined> {
  const overview = (await a.get("/api/sessions").expect(200)).body as SessionsOverview;
  return overview.sessions.find((session) => session.id === sessionId)?.bot;
}

async function startChat(a: Agent, body: Record<string, unknown>): Promise<ChatSnapshot> {
  const res = await a.post("/api/chats").send(body).expect(201);
  return res.body as ChatSnapshot;
}

async function sendAndSettle(a: Agent, app: TestApp, chatId: string, text: string): Promise<ChatSnapshot> {
  await a.post(`/api/chats/${chatId}/messages`).send({ text }).expect(202);
  await waitUntil(() => app.manager.get(chatId).status === "idle");
  return app.manager.get(chatId).snapshot();
}

describe("starting a chat as a bot", () => {
  it("runs on the bot's own harness with the profile's settings, and tags the session", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake", model: "fake/slow", thinkingLevel: "high", permissionMode: "acceptEdits" });

    const chat = await startChat(a, { harnessId: "fake", workspaceId: ws.id, botId: bot.id });
    expect(chat.config).toMatchObject({ model: "fake/slow", thinkingLevel: "high", permissionMode: "acceptEdits" });
    // The fake opens its session with an id, so the tag is there before anything else happens.
    expect(chat.sessionId).toMatch(/^fake:/);
    expect(await tagOf(a, chat.sessionId as string)).toBe(bot.id);
  });

  it("keeps a setting the request picked and fills only the rest from the profile", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake", model: "fake/slow", thinkingLevel: "high", permissionMode: "bypass" });

    const chat = await startChat(a, { harnessId: "fake", workspaceId: ws.id, botId: bot.id, model: "fake/echo" });
    expect(chat.config).toMatchObject({ model: "fake/echo", thinkingLevel: "high", permissionMode: "bypass" });
  });

  it("tags the session once a late native id arrives on the first prompt", async () => {
    const late = new FakeAdapter({ id: "fake-late", displayName: "Fake Late", lateSessionId: true, chunkDelayMs: 2 });
    t = await makeTestApp({ extraHarnesses: [late] });
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Late", harnessId: "fake-late" });

    const chat = await startChat(a, { harnessId: "fake-late", workspaceId: ws.id, botId: bot.id });
    expect(chat.sessionId).toBeNull();
    await sendAndSettle(a, t, chat.chatId, "hello there");
    const sessionId = t.manager.get(chat.chatId).sessionId as string;
    expect(sessionId).toMatch(/^fake-late:/);
    await waitUntil(() => t?.marks.get(sessionId)?.bot === bot.id);
    expect(await tagOf(a, sessionId)).toBe(bot.id);
  });

  it("starts an Awui chat as an awui bot on the home workspace", async () => {
    t = await makeTestApp({ extraHarnesses: [new FakeAwuiAdapter()] });
    const a = await signedIn(t);
    // The stand-in is not project-scoped: its chats live in a workspace the client opened, the home folder here.
    const home = (await a.post("/api/workspaces/open").send({ path: t.root }).expect(200)).body as { id: string };
    const bot = await makeBot(a, { name: "Guide", harnessId: "awui", model: "fake/echo" });

    const chat = await startChat(a, { harnessId: "awui", workspaceId: home.id, botId: bot.id });
    expect(chat.harnessId).toBe("awui");
    expect(chat.config.model).toBe("fake/echo");
    // The stand-in has no permission modes, so a profile cannot name one and none is applied.
    expect(chat.config.permissionMode).toBeUndefined();
    expect(await tagOf(a, chat.sessionId as string)).toBe(bot.id);
  });

  it("refuses a profile on another harness by name, without leaving a chat behind", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Elsewhere", harnessId: "fake-b" });
    const before = t.manager.list().length;

    const res = await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, botId: bot.id });
    expect(res.status).toBe(400);
    expect(res.body.code).toBe("wrong_harness");
    expect(t.manager.list().length).toBe(before);
    // The same request on the profile's own harness starts it.
    expect((await startChat(a, { harnessId: "fake-b", workspaceId: ws.id, botId: bot.id })).harnessId).toBe("fake-b");
  });

  it("refuses an unknown bot and a workspace it cannot open, as it does without one", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    const before = t.manager.list().length;

    const missing = await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, botId: "no-such-bot" });
    expect(missing.status).toBe(404);
    expect(missing.body.code).toBe("no_bot");
    // A project-scoped bot's chat still needs a real workspace: a bot id changes nothing about that.
    const noWorkspace = await a.post("/api/chats").send({ harnessId: "fake", workspaceId: "nope", botId: bot.id });
    expect(noWorkspace.status).toBe(404);
    expect(t.manager.list().length).toBe(before);
  });
});

describe("a bot chat's hidden envelope", () => {
  it("goes out with every send, and the transcript keeps only the user's words", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const instructions = "Answer only about the failing build, and never edit a test.";
    const bot: BotProfile = await makeBot(a, { name: "Atlas", harnessId: "fake", instructions });
    const chat = await startChat(a, { harnessId: "fake", workspaceId: ws.id, botId: bot.id });

    const first = await sendAndSettle(a, t, chat.chatId, "what broke?");
    expect(userTexts(first)).toEqual(["what broke?"]);
    expect(first.title).toBe("what broke?");

    // The harness itself was told who it works for, in the envelope, before the user's words.
    const [sent] = promptsOf(t, first.sessionId as string);
    expect(sent).toContain(ENVELOPE_BEGIN);
    expect(sent).toContain(bot.id);
    expect(sent).toContain(instructions);
    expect(sent?.endsWith("what broke?")).toBe(true);

    // A second send carries the contract again: a native compaction cannot erase what every send restates.
    const second = await sendAndSettle(a, t, chat.chatId, "and now?");
    expect(userTexts(second)).toEqual(["what broke?", "and now?"]);
    const prompts = promptsOf(t, second.sessionId as string);
    expect(prompts).toHaveLength(2);
    expect(prompts[1]).toContain(ENVELOPE_BEGIN);
    expect(prompts[1]?.endsWith("and now?")).toBe(true);

    // Nothing the client can read carries the contract: not the items, not the title, not the answer.
    const readable = JSON.stringify(second);
    expect(readable).not.toContain(ENVELOPE_BEGIN);
    expect(readable).not.toContain(instructions);
  });

  it("stays out of the transcript when the harness's own history is reloaded", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const instructions = "Speak like a release note.";
    const bot = await makeBot(a, { name: "Scribe", harnessId: "fake", instructions });
    const chat = await startChat(a, { harnessId: "fake", workspaceId: ws.id, botId: bot.id });
    await sendAndSettle(a, t, chat.chatId, "summarise the fix");

    // A restart re-reads the session from the harness: the stored prompt still holds the contract,
    // and the same rule has to strip it there.
    const restarted = (await a.post(`/api/chats/${chat.chatId}/restart`).expect(200)).body as ChatSnapshot;
    expect(restarted.chatId).not.toBe(chat.chatId);
    expect(userTexts(restarted)).toEqual(["summarise the fix"]);
    expect(restarted.title).toBe("summarise the fix");
    expect(JSON.stringify(restarted)).not.toContain(ENVELOPE_BEGIN);
    expect(JSON.stringify(restarted)).not.toContain(instructions);
  });

  it("is not added to a chat that was not started as a bot", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const chat = await startChat(a, { harnessId: "fake", workspaceId: ws.id });

    await sendAndSettle(a, t, chat.chatId, "plain hello");
    const [sent] = promptsOf(t, t.manager.get(chat.chatId).sessionId as string);
    expect(sent).toBe("plain hello");
  });
});
