// A continuation scheduled for a usage limit's reset: the timer is the server's,
// so it fires with no browser open, and a prompt of the user's own, a stop, or a
// cancel calls it off.
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatSnapshot } from "../../src/shared/protocol.js";
import { CONTINUE_TEXT } from "../../src/shared/limit-stop.js";
import { makeTestApp, signedIn, type TestApp } from "../helpers/app.js";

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

async function setUp() {
  t = await makeTestApp();
  const agent = await signedIn(t);
  const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string };
  const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
  const live = () => (t as TestApp).manager.get(chat.chatId);
  const prompts = () => live().snapshot().items.flatMap((i) => (i.kind === "user" ? [i.text] : []));
  return { agent, chat, live, prompts };
}

describe("a continuation after a usage limit", () => {
  it("fires on the server's clock with nobody watching", async () => {
    const { agent, chat, live, prompts } = await setUp();
    const at = Date.now() + 150;
    const res = await agent.post(`/api/chats/${chat.chatId}/continue-at`).send({ at });
    expect(res.status).toBe(200);
    expect(res.body.continueAt).toBe(at);
    // The appointment is part of the chat, so every device sees it.
    expect(live().snapshot().continueAt).toBe(at);
    await until(() => prompts().includes(CONTINUE_TEXT));
    expect(live().snapshot().continueAt).toBeNull();
    await until(() => live().status === "idle");
  });

  it("rearms an early wake even when the clock reaches the deadline during that wake", async () => {
    const { live, prompts } = await setUp();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const start = Date.now();
    const at = start + 150;
    const now = vi.spyOn(Date, "now").mockReturnValue(start);
    try {
      live().scheduleContinue(at);
      now.mockReturnValue(at).mockReturnValueOnce(at - 1);
      vi.advanceTimersByTime(150);
      expect(live().snapshot().continueAt).toBe(at);
      expect(prompts()).toEqual([]);
      await vi.advanceTimersByTimeAsync(1);
      expect(live().snapshot().continueAt).toBeNull();
      // Settle the fake harness before returning it to the real clock for fixture teardown.
      await vi.advanceTimersByTimeAsync(10_000);
      expect(live().status).toBe("idle");
      expect(prompts()).toEqual([CONTINUE_TEXT]);
    } finally {
      now.mockRestore();
      vi.useRealTimers();
    }
  });

  it("is called off by a prompt of the user's own, or by a cancel", async () => {
    const { agent, chat, live, prompts } = await setUp();
    const far = Date.now() + 60_000;
    await agent.post(`/api/chats/${chat.chatId}/continue-at`).send({ at: far });
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "hello" });
    await until(() => live().status === "idle");
    expect(live().snapshot().continueAt).toBeNull();

    await agent.post(`/api/chats/${chat.chatId}/continue-at`).send({ at: far });
    const cancelled = await agent.post(`/api/chats/${chat.chatId}/continue-at`).send({ at: null });
    expect(cancelled.status).toBe(200);
    expect(cancelled.body.continueAt).toBeNull();
    await new Promise((r) => setTimeout(r, 150));
    expect(prompts()).toEqual(["hello"]);
  });

  it("refuses a time that has passed, one beyond a month, and a body that is not a time", async () => {
    const { agent, chat } = await setUp();
    const post = (at: unknown) => agent.post(`/api/chats/${chat.chatId}/continue-at`).send({ at });
    expect((await post(Date.now() - 1_000)).status).toBe(400);
    expect((await post(Date.now() + 40 * 86_400_000)).status).toBe(400);
    expect((await post("soon")).status).toBe(400);
    expect((await agent.post("/api/chats/no-such-chat/continue-at").send({ at: Date.now() + 60_000 })).status).toBe(404);
  });
});

describe("usage-limit fallback chains", () => {
  async function setupFallback(on_limit: "handoff" | "ask" | "wait", max_hops = 2, how: "copy" | "summary" = "copy") {
    t = await makeTestApp({ withSettings: true });
    const app = t;
    const agent = await signedIn(app);
    const { body: ws } = await agent.post("/api/workspaces/open").send({ path: app.project });
    const { body: chat } = await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id });
    const live = app.manager.get(chat.chatId);
    const saved = await agent.put("/api/settings").send({ fallbacks: {
      how, on_limit, max_hops,
      chain: [{ harness: "missing" }, { harness: "fake-b", model: "fake/slow", thinking: "high" }, { harness: "fake", model: "fake/slow" }],
    } });
    expect(saved.status).toBe(200);
    const sendLimit = (chatId: string) => agent.post(`/api/chats/${chatId}/messages`).send({ text: "ratelimit" });
    const card = () => live.snapshot().items.find((item) => item.kind === "notice" && item.fallback);
    const answer = (action: "handoff" | "wait") => agent.post(`/api/chats/${chat.chatId}/fallback`).send({ id: card()?.id, action });
    const moved = () => app.manager.list().find((candidate) => candidate.harnessId === "fake-b");
    return { app, agent, chat, live, sendLimit, moved, card, answer };
  }

  it("skips an unavailable harness, applies the target model and thinking level, and continues a copied chat", async () => {
    const { chat, live, sendLimit, moved } = await setupFallback("handoff");
    await sendLimit(chat.chatId);
    await until(() => moved()?.snapshot().items.some((item) => item.kind === "user" && item.text === "Continue the task.") === true);
    expect(moved()?.snapshot().config).toMatchObject({ model: "fake/slow", thinkingLevel: "high" });
    expect(live.snapshot().items).toContainEqual(expect.objectContaining({ kind: "notice", chatId: moved()?.chatId }));
    expect(moved()?.snapshot().items).toContainEqual(expect.objectContaining({ kind: "notice", text: expect.stringContaining("Continued from Fake") }));
  });

  it("schedules a reset on a target that has reached the hop cap", async () => {
    const { app, chat, sendLimit, moved } = await setupFallback("handoff", 1, "summary");
    await sendLimit(chat.chatId);
    await until(() => moved()?.status === "idle" && moved()?.snapshot().items.some((item) => item.kind === "user" && item.text.includes("Continue the task.")) === true);
    const target = moved()!;
    await sendLimit(target.chatId);
    await until(() => target.continueAt !== null);
    expect(app.manager.list()).toHaveLength(2);
  });

  it("can continue with a different provider/model on the same harness", async () => {
    const { app, agent, chat, sendLimit } = await setupFallback("handoff");
    const saved = await agent.put("/api/settings").send({ fallbacks: { on_limit: "handoff", chain: [{ harness: "fake", model: "fake/slow" }] } });
    expect(saved.status).toBe(200);
    await sendLimit(chat.chatId);
    await until(() => app.manager.list().some((target) => target.chatId !== chat.chatId && target.snapshot().items.some((item) => item.kind === "user" && item.text.includes("Continue the task."))));
    expect(app.manager.list().find((target) => target.chatId !== chat.chatId)?.snapshot().config.model).toBe("fake/slow");
  });

  it("waits for a known reset without starting another chat", async () => {
    const { app, chat, live, sendLimit } = await setupFallback("wait");
    await sendLimit(chat.chatId);
    await until(() => live.continueAt !== null);
    expect(live.continueAt).toBeGreaterThan(Date.now());
    expect(app.manager.list()).toHaveLength(1);
  });

  it.each(["handoff", "wait"] as const)("answers the ask card with %s once", async (action) => {
    const { chat, live, agent, sendLimit, moved, card, answer } = await setupFallback("ask");
    await sendLimit(chat.chatId);
    await until(() => card() !== undefined);
    const id = card()?.id;
    expect(card()).toMatchObject({ fallback: { target: "Fake B · fake/slow", resetsAt: expect.any(Number) } });
    const response = await answer(action);
    expect(response.status).toBe(200);
    if (action === "wait") {
      expect(response.body.continueAt).toBe(live.continueAt);
      expect(live.continueAt).toBeGreaterThan(Date.now());
      expect(moved()).toBeUndefined();
    } else {
      expect(response.body.chatId).toBe(moved()?.chatId);
      expect(live.continueAt).toBeNull();
    }
    expect(card()).toBeUndefined();
    expect((await agent.post(`/api/chats/${chat.chatId}/fallback`).send({ id, action })).status).toBe(409);
  });

  it("asks without scheduling when no fallback entry is usable", async () => {
    const { app, chat, live, agent, sendLimit, card, moved } = await setupFallback("ask");
    const saved = await agent.put("/api/settings").send({ fallbacks: { on_limit: "ask", chain: [{ harness: "missing" }] } });
    expect(saved.status).toBe(200);
    await sendLimit(chat.chatId);
    await until(() => live.status === "idle");
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(card()).toBeUndefined();
    expect(live.continueAt).toBeNull();
    expect(moved()).toBeUndefined();
    expect(app.manager.list()).toHaveLength(1);
  });
});
