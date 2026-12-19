// Editing a running chat's queue: the route replaces what the harness holds,
// bounded, and refuses once the run has ended.
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatEvent, ChatSnapshot } from "../../src/shared/protocol.js";
import { makeTestApp, openSse, signedIn, type TestApp } from "../helpers/app.js";

let t: TestApp | null = null;
afterEach(async () => {
  await t?.close();
  t = null;
});

describe("editing the queue", () => {
  it("replaces a running chat's queued messages, and refuses once the run has ended", async () => {
    t = await makeTestApp();
    const agent = await signedIn(t);
    const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string };
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    expect(chat.capabilities.supportsQueueEdit).toBe(true);
    const sse = openSse(t, chat.chatId, agent.cookie);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "snapshot"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow stream please" });
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "running"));
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first follow-up", mode: "followUp" });
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "second follow-up", mode: "followUp" });
    const put = await agent.put(`/api/chats/${chat.chatId}/queue`).send({ steering: [], followUp: ["first, edited", "second follow-up"] });
    expect(put.status).toBe(200);
    const queues = () => sse.chatEvents().flatMap((e) => (e.type === "queue" ? [(e as unknown as Extract<ChatEvent, { type: "queue" }>).queue] : []));
    await sse.waitFor(() => queues().some((q) => q.followUp[0] === "first, edited"));
    const ids = queues().at(-1)?.ids;
    expect(ids).toHaveLength(2);
    expect(ids).toEqual(queues().find((q) => q.followUp.length === 2)?.ids);
    expect(t.manager.get(chat.chatId).snapshot().queue.ids).toEqual(ids);
    expect((await agent.put(`/api/chats/${chat.chatId}/queue`).send({ steering: [], followUp: ["x".repeat(100_001)] })).status).toBe(400);
    expect(t.manager.get(chat.chatId).snapshot().queue.ids).toEqual(ids);
    await agent.post(`/api/chats/${chat.chatId}/abort`);
    await sse.waitFor(() => sse.chatEvents().some((e) => e.type === "status" && e.status === "idle"));
    sse.close();
    expect((await agent.put(`/api/chats/${chat.chatId}/queue`).send({ steering: [], followUp: [] })).status).toBe(409);
  });
  it("keeps the confirmed delivery link when abort rejects", async () => {
    t = await makeTestApp();
    const agent = await signedIn(t);
    const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string };
    const opened = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const chat = t.manager.get(opened.chatId);
    await chat.send("ask before reading", "normal");
    await chat.send("same", "followUp");
    const confirmed = chat.snapshot().queue;
    expect(confirmed.ids).toHaveLength(1);
    vi.spyOn(chat["live"], "abort").mockRejectedValueOnce(new Error("refused"));
    vi.spyOn(chat, "waitSettled").mockResolvedValueOnce(undefined);
    await chat.abort();
    expect(chat.snapshot().queue).toEqual(confirmed);
    chat.apply({ type: "user_message", text: "same" });
    expect(chat.snapshot().items.at(-1)).toMatchObject({ kind: "user", queueId: confirmed.ids![0] });
  });

  it("leaves the confirmed queue intact on adapter rejection and invalidates it on stop", async () => {
    t = await makeTestApp();
    const agent = await signedIn(t);
    const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string };
    const opened = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const chat = t.manager.get(opened.chatId);
    await chat.send("ask before reading", "normal");
    await chat.send("same", "followUp");
    const confirmed = chat.snapshot().queue;
    expect(confirmed.ids).toHaveLength(1);
    const live = chat["live"];
    for (const mode of ["steer", "followUp"] as const) {
      vi.spyOn(live, mode).mockRejectedValueOnce(new Error("refused"));
      await expect(chat.send("same", mode)).rejects.toThrow("refused");
    }
    vi.spyOn(live, "replaceQueue").mockRejectedValueOnce(new Error("refused"));
    await expect(chat.replaceQueue({ steering: [], followUp: [] })).rejects.toThrow("refused");
    expect(chat.snapshot().queue).toEqual(confirmed);
    await chat.abort();
    expect(chat.snapshot().queue.ids).toBeUndefined();
    await chat.send("same", "normal");
    expect(chat.snapshot().items.filter((item) => item.kind === "user" && item.queueId)).toEqual([]);
  });

  it("promotes a removed follow-up and runs a second follow-up behind it", async () => {
    t = await makeTestApp();
    const agent = await signedIn(t);
    const ws = (await agent.post("/api/workspaces/open").send({ path: t.project })).body as { id: string };
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "slow stream please" });
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first prompt now", mode: "followUp" });
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "second prompt later", mode: "followUp" });
    await agent.put(`/api/chats/${chat.chatId}/queue`).send({ steering: [], followUp: ["second prompt later"] });
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "first prompt now", mode: "stopAndSend" });
    const deadline = Date.now() + 10_000;
    let texts: string[] = [];
    while (Date.now() < deadline) {
      const current = (await agent.get(`/api/chats/${chat.chatId}`)).body as ChatSnapshot;
      texts = current.items.filter((item) => item.kind === "user").map((item) => item.text);
      if (texts.includes("second prompt later") && current.status === "idle") break;
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    expect(texts).toEqual(expect.arrayContaining(["first prompt now", "second prompt later"]));
    expect(texts.filter((text) => text === "first prompt now")).toHaveLength(1);
    expect(texts.filter((text) => text === "second prompt later")).toHaveLength(1);
    expect(texts.indexOf("first prompt now")).toBeLessThan(texts.indexOf("second prompt later"));
  });
});
