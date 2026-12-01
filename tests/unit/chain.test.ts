// The chain: steps a chat runs after its runs settle, kept by the server so
// they happen with no browser open; a stop or a failure pauses it.
import { afterEach, describe, expect, it } from "vitest";
import type { ChainStep, ChatSnapshot } from "../../src/shared/protocol.js";
import { makeTestApp, openSse, signedIn, type TestApp } from "../helpers/app.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

async function until(check: () => boolean, ms = 10_000) {
  const start = Date.now();
  while (!check()) {
    if (Date.now() - start > ms) throw new Error("timed out");
    await new Promise((r) => setTimeout(r, 20));
  }
}

async function setUp(options: Parameters<typeof makeTestApp>[0] = {}) {
  t = await makeTestApp(options);
  const agent = await signedIn(t);
  const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string };
  const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
  const sse = openSse(t, chat.chatId, agent.cookie);
  await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
  const live = () => (t as TestApp).manager.get(chat.chatId);
  const prompts = () => live().snapshot().items.flatMap((i) => (i.kind === "user" ? [i.text] : []));
  return { agent, chat, sse, live, prompts };
}

describe("the chain", () => {
  it("runs each step once the run before it settles, starting at once on an idle chat", async () => {
    const { agent, chat, sse, live, prompts } = await setUp();
    const res = await agent.put(`/api/chats/${chat.chatId}/chain`).send({ steps: [{ kind: "send", text: "step one" }, { kind: "send", text: "step two" }] });
    expect(res.status).toBe(200);
    expect((res.body.chain as ChainStep[]).every((s) => typeof s.id === "string")).toBe(true);
    await until(() => prompts().length === 2 && live().status === "idle");
    expect(prompts()).toEqual(["step one", "step two"]);
    expect(live().snapshot().chain).toEqual([]);
    expect(sse.chatEvents().some((e) => e.type === "chain")).toBe(true);
    sse.close();
  });

  it("pauses when a run is stopped, keeping what was left, and goes on when resumed", async () => {
    const { agent, chat, sse, live, prompts } = await setUp();
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow first run" });
    await until(() => live().status === "running");
    await agent.put(`/api/chats/${chat.chatId}/chain`).send({ steps: [{ kind: "send", text: "after it" }] });
    await agent.post(`/api/chats/${chat.chatId}/abort`).send({});
    await until(() => live().status === "idle");
    await new Promise((r) => setTimeout(r, 100));
    expect(live().snapshot()).toMatchObject({ chainPaused: "Stopped", chain: [{ kind: "send", text: "after it" }] });
    expect(prompts()).toEqual(["slow first run"]);
    await agent.put(`/api/chats/${chat.chatId}/chain`).send({ steps: [{ kind: "send", text: "after it" }], resume: true });
    await until(() => prompts().length === 2 && live().status === "idle");
    expect(live().snapshot().chainPaused).toBeNull();
    sse.close();
  });

  it("hands the chat off to another harness, the rest of the chain going with it", async () => {
    const { agent, chat, sse, live } = await setUp();
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "the work so far" });
    await until(() => live().status === "idle" && live().snapshot().items.some((i) => i.kind === "assistant"));
    await agent.put(`/api/chats/${chat.chatId}/chain`).send({ steps: [{ kind: "handoff", harness: "fake-b", prompt: "carry on" }, { kind: "send", text: "then this" }] });
    const other = () => (t as TestApp).manager.list().find((c) => c.adapter.id === "fake-b");
    // Until the chain's last step has run there: the moved chat is idle for a moment between "carry on" and it.
    await until(() => {
      const moved = other();
      const users = moved?.snapshot().items.filter((i) => i.kind === "user") ?? [];
      return Boolean(moved && moved.status === "idle" && users.at(-1)?.kind === "user" && users.at(-1)?.text === "then this");
    }, 15_000);
    const texts = (other() as NonNullable<ReturnType<typeof other>>).snapshot().items.flatMap((i) => (i.kind === "user" ? [i.text] : []));
    expect(texts.slice(-2)).toEqual(["carry on", "then this"]);
    // The chat that was left says where it went, and names the new chat for a client to open.
    const left = live().snapshot().items.find((i) => i.kind === "notice" && i.text === "Continued in Fake B");
    expect(left).toMatchObject({ kind: "notice", chatId: (other() as NonNullable<ReturnType<typeof other>>).chatId });
    sse.close();
  });

  it("hands off without a choice of how: a copy where the target keeps turns, a briefing where it cannot", async () => {
    // The step carries no `how`, `model`, or `writer`: the target's own capability picks, and no model writes anything.
    for (const fakeBBriefOnly of [false, true]) {
      const { agent, chat, sse, live } = await setUp({ fakeBBriefOnly });
      await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "the work so far" });
      await until(() => live().status === "idle" && live().snapshot().items.some((i) => i.kind === "assistant"));
      await agent.put(`/api/chats/${chat.chatId}/chain`).send({ steps: [{ kind: "handoff", harness: "fake-b", prompt: "carry on" }] });
      const other = () => (t as TestApp).manager.list().find((c) => c.adapter.id === "fake-b");
      await until(() => Boolean(other()?.status === "idle" && other()?.snapshot().items.some((i) => i.kind === "assistant" && i.text.startsWith("Echo: "))), 15_000);
      const items = (other() as NonNullable<ReturnType<typeof other>>).snapshot().items;
      const users = items.flatMap((i) => (i.kind === "user" ? [i.text] : []));
      if (fakeBBriefOnly) {
        // One prompt: the framed record ending on the step's own text.
        expect(users).toHaveLength(1);
        expect(users[0]).toMatch(/^This conversation is continuing here from Fake/);
        expect(users[0]?.endsWith("continue with this request:\n\ncarry on")).toBe(true);
      } else {
        expect(users).toEqual(["the work so far", "carry on"]);
      }
      // Only the two chats exist: no third one wrote a summary, and no harness was opened for a writer.
      expect((t as TestApp).manager.list()).toHaveLength(2);
      expect((t as TestApp).fake.opened).toHaveLength(1);
      // fake-b opened a chat only where it was briefed (a copy is seeded, not opened): never a second one, for a writer.
      expect(((t as TestApp).registry.get("fake-b") as unknown as { opened: unknown[] }).opened).toHaveLength(fakeBBriefOnly ? 1 : 0);
      sse.close();
      await t?.close();
      t = null;
    }
  });

  it("hands the chat off from a chain even while the source is limited, which a send step still waits out", async () => {
    const { agent, chat, sse, live, prompts } = await setUp();
    // The limit is known before the run settles, which is when the chat reads it: an account its own harness named.
    (t as TestApp).limits.report({ id: "fake-acct", source: "Fake", provider: "Fake", windows: [], limited: true, at: Date.now() });
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "the work so far" });
    await until(() => live().status === "idle" && live().snapshot().items.some((i) => i.kind === "assistant"));
    expect(live().snapshot().limitedAccounts).toEqual(["fake-acct"]);
    // A handoff step calls no model here, so the queued handoff goes now: the rest of the chain goes with it.
    await agent.put(`/api/chats/${chat.chatId}/chain`).send({ steps: [{ kind: "handoff", harness: "fake-b", prompt: "carry on" }] });
    const other = () => (t as TestApp).manager.list().find((c) => c.adapter.id === "fake-b");
    await until(() => Boolean(other()?.snapshot().items.some((i) => i.kind === "user" && i.text === "carry on")), 15_000);
    expect(live().snapshot().chainPaused).toBeNull();
    expect(live().snapshot().chain).toEqual([]);
    // The chat that was left says where it went, and names the new chat for a client to open.
    const notice = live().snapshot().items.find((i) => i.kind === "notice" && i.text === "Continued in Fake B");
    expect(notice).toMatchObject({ kind: "notice", chatId: other()?.chatId });
    sse.close();
  });

  it("pauses a send step while the source is limited, saying why", async () => {
    const { agent, chat, sse, live, prompts } = await setUp();
    (t as TestApp).limits.report({ id: "fake-acct", source: "Fake", provider: "Fake", windows: [], limited: true, at: Date.now() });
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "the work so far" });
    await until(() => live().status === "idle" && live().snapshot().items.some((i) => i.kind === "assistant"));
    await agent.put(`/api/chats/${chat.chatId}/chain`).send({ steps: [{ kind: "send", text: "step one" }] });
    await until(() => live().snapshot().chainPaused !== null);
    // The reason is set (not silently returned), names the account, and the step is kept for the resume.
    expect(live().snapshot().chainPaused).toMatch(/^The provider is limited \(fake-acct\); queued work waits until expiry or manual Continue$/);
    expect(live().snapshot().chain).toHaveLength(1);
    expect(prompts()).toEqual(["the work so far"]);
    sse.close();
  });

  it("refuses a handoff to the same harness or one it does not know, and too many steps", async () => {
    const { agent, chat, sse } = await setUp();
    expect((await agent.put(`/api/chats/${chat.chatId}/chain`).send({ steps: [{ kind: "handoff", harness: "fake" }] })).status).toBe(400);
    expect((await agent.put(`/api/chats/${chat.chatId}/chain`).send({ steps: [{ kind: "handoff", harness: "nope" }] })).status).toBe(404);
    const many = Array.from({ length: 11 }, (_, i) => ({ kind: "send", text: `s${i}` }));
    expect((await agent.put(`/api/chats/${chat.chatId}/chain`).send({ steps: many })).status).toBe(400);
    sse.close();
  });
});
