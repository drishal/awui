// Tone presets (GRO-44 Phase 2, commit 5): Plain, Warm, and Terse live on the bot
// profile and shape bot text only. Plain (the default, and what absent means) adds
// nothing; Warm and Terse add one line to every invocation, in rooms and in the
// bot's own threads. Chrome stays calm: no new styles, no start-screen change.
import { afterEach, describe, expect, it } from "vitest";
import type { BotProfile, ChatSnapshot } from "../../src/shared/protocol.js";
import { botChatContract, buildInvocationPrompt, toneLine } from "../../src/server/boards/context.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";
import { agent, makeBot, openProject, waitUntil } from "../helpers/board.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

function promptsOf(app: TestApp, sessionId: string): string[] {
  const nativeId = sessionId.slice(sessionId.indexOf(":") + 1);
  const adapter = app.registry.get(sessionId.slice(0, sessionId.indexOf(":"))) as FakeAdapter;
  const session = adapter.sessions.get(nativeId);
  if (!session) throw new Error(`no fake session ${nativeId}`);
  return session.messages.filter((m) => (m as { role?: unknown }).role === "user").map((m) => String((m as { content?: unknown }).content ?? ""));
}

describe("tone presets", () => {
  it("stores the preset, defaulting to plain", async () => {
    t = await makeTestApp();
    const a = await agent(t);
    await openProject(t, a);
    const plain = await makeBot(a, { name: "Plain", harnessId: "fake" });
    expect(plain.tone).toBe("plain");
    const warm = await makeBot(a, { name: "Warm", harnessId: "fake" });
    await a.patch(`/api/bots/${warm.id}`).send({ tone: "warm" }).expect(200);
    expect(((await a.get("/api/bots").expect(200)).body as BotProfile[]).find((b) => b.id === warm.id)?.tone).toBe("warm");
    expect((await a.patch(`/api/bots/${warm.id}`).send({ tone: "flat" })).status).toBe(400);
  });

  it("adds one line for warm and terse, and nothing for plain or absent", () => {
    expect(toneLine("warm")).toContain("warmly");
    expect(toneLine("terse")).toContain("terse");
    expect(toneLine("plain")).toBeNull();
    expect(toneLine(undefined)).toBeNull();
    const room = { name: "Team", topic: null } as never;
    const member = { handle: "atlas" } as never;
    const base = { id: "b", name: "Atlas", instructions: "Do it.", role: "" };
    const warm = buildInvocationPrompt({ room, bot: { ...base, tone: "warm" } as never, member, consultants: [], history: [], task: { kind: "message", text: "go" }, depth: 0 });
    expect(warm.prompt).toContain("Tone:");
    expect(warm.prompt).toContain("warmly");
    const terse = buildInvocationPrompt({ room, bot: { ...base, tone: "terse" } as never, member, consultants: [], history: [], task: { kind: "message", text: "go" }, depth: 0 });
    expect(terse.prompt).toContain("fewest words");
    for (const tone of ["plain", undefined] as const) {
      const prompt = buildInvocationPrompt({ room, bot: { ...base, tone } as never, member, consultants: [], history: [], task: { kind: "message", text: "go" }, depth: 0 }).prompt;
      expect(prompt).not.toContain("Tone:");
      expect(prompt).not.toContain("warmly");
    }
    expect(botChatContract({ ...base, tone: "warm" } as unknown as BotProfile)).toContain("warmly");
    expect(botChatContract({ ...base, tone: "plain" } as unknown as BotProfile)).not.toContain("Tone");
  });

  it("travels with the bot's thread injection, room or ordinary", async () => {
    t = await makeTestApp();
    const a = await signedIn(t);
    const ws = await openProject(t, a);
    const bot = await makeBot(a, { name: "Atlas", harnessId: "fake" });
    await a.patch(`/api/bots/${bot.id}`).send({ tone: "terse" }).expect(200);
    const chat = (await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, botId: bot.id }).expect(201)).body as ChatSnapshot;
    await a.post(`/api/chats/${chat.chatId}/messages`).send({ text: "hello" }).expect(202);
    await waitUntil(() => t?.manager.get(chat.chatId).status === "idle");
    const injected = promptsOf(t, t.manager.get(chat.chatId).sessionId as string).join("\n");
    expect(injected).toContain("fewest words");
    // Plain adds nothing: the same thread without a tone carries no Tone section.
    await a.patch(`/api/bots/${bot.id}`).send({ tone: "plain" }).expect(200);
    const second = (await a.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id, botId: bot.id }).expect(201)).body as ChatSnapshot;
    await a.post(`/api/chats/${second.chatId}/messages`).send({ text: "hello again" }).expect(202);
    await waitUntil(() => t?.manager.get(second.chatId).status === "idle");
    expect(promptsOf(t, t.manager.get(second.chatId).sessionId as string).join("\n")).not.toContain("Tone:");
  });
});
