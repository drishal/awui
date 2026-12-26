import { afterEach, describe, expect, it } from "vitest";
import { MAX_SESSION_MODES, SessionModes } from "../../src/server/session-modes.js";
import type { ChatSnapshot } from "../../src/shared/protocol.js";
import { makeTestApp, signedIn, tempDir, type TestApp } from "../helpers/app.js";

describe("SessionModes", () => {
  it("keeps the newest picks across a restart, and drops what it cannot read", async () => {
    const dir = tempDir();
    const store = await SessionModes.open(dir);
    for (let i = 0; i <= MAX_SESSION_MODES; i += 1) store.set(`claude:${i}`, "plan", i);
    store.set("claude:1", "bypassPermissions", MAX_SESSION_MODES + 1);
    store.set("", "plan");
    store.set("claude:x", "");
    await store.flush();
    const again = await SessionModes.open(dir);
    expect(again.get("claude:0")).toBeNull();
    expect(again.get("claude:1")).toBe("bypassPermissions");
    expect(again.get(`claude:${MAX_SESSION_MODES}`)).toBe("plan");
    expect(again.get("claude:x")).toBeNull();
  });
});

describe("a picked permission mode", () => {
  let t: TestApp | undefined;
  afterEach(async () => t?.close());

  const start = async () => {
    const app = (t = await makeTestApp());
    const agent = await signedIn(app);
    const ws = (await agent.post("/api/workspaces/open").send({ path: app.project })).body as { id: string };
    const chat = (await agent.post("/api/chats").send({ harnessId: "fake", workspaceId: ws.id })).body as ChatSnapshot;
    const settled = async (id: string) => {
      while (app.manager.get(id).status !== "idle") await new Promise((r) => setTimeout(r, 5));
    };
    const pick = (id: string, permissionMode: string) => agent.patch(`/api/chats/${id}/config`).send({ permissionMode });
    const reopen = async (id: string) => {
      const sessionId = app.manager.get(id).sessionId;
      expect((await agent.post(`/api/chats/${id}/dispose`)).status).toBeLessThan(300);
      const res = await agent.post("/api/chats/resume").send({ harnessId: "fake", workspaceId: ws.id, sessionId });
      expect(res.status).toBeLessThan(300);
      await settled(res.body.chatId as string);
      return app.manager.get(res.body.chatId as string);
    };
    await agent.post(`/api/chats/${chat.chatId}/messages`).send({ text: "hello", mode: "normal" });
    await settled(chat.chatId);
    return { app, agent, chat, pick, reopen, settled };
  };

  it("is still set when the chat is reopened, and one nobody picked is not", async () => {
    const { app, chat, pick, reopen } = await start();
    // The harness's own mode change is not a pick.
    await app.manager.get(chat.chatId).setConfig({ permissionMode: "acceptEdits" });
    const plain = await reopen(chat.chatId);
    expect(plain.snapshot().config.permissionMode).toBe("default");
    expect((await pick(plain.chatId, "bypass")).status).toBe(200);
    const again = await reopen(plain.chatId);
    expect(again.snapshot().config.permissionMode).toBe("bypass");
    // Asking again is a pick like any other.
    await pick(again.chatId, "default");
    expect((await reopen(again.chatId)).snapshot().config.permissionMode).toBe("default");
  });

  it("follows what the chat's mode became, as an approved plan's does", async () => {
    const { app, chat, pick, reopen } = await start();
    await pick(chat.chatId, "bypass");
    const live = app.manager.get(chat.chatId);
    live.apply({ type: "config", config: { ...live.snapshot().config, permissionMode: "acceptEdits" } });
    expect((await reopen(chat.chatId)).snapshot().config.permissionMode).toBe("acceptEdits");
  });

  it("survives a hibernated chat's wake", async () => {
    const { app, chat, pick, reopen, settled } = await start();
    await pick(chat.chatId, "bypass");
    // A chat whose mode changed in this process never sleeps; one reopened with it may.
    const live = await reopen(chat.chatId);
    expect(await live.tryPark()).toBe(true);
    await live.send("again", "normal");
    await settled(live.chatId);
    expect(app.fake.resumed).toHaveLength(2);
    expect(live.snapshot().config.permissionMode).toBe("bypass");
  });

  it("goes along with an edited prompt and a rotation, never with a side chat", async () => {
    const { app, agent, chat, pick, settled } = await start();
    await pick(chat.chatId, "bypass");
    const fork = await agent.post(`/api/chats/${chat.chatId}/fork`).send({ through: 1 });
    await settled(fork.body.chatId as string);
    expect(app.manager.get(fork.body.chatId as string).snapshot().config.permissionMode).toBe("bypass");
    const fresh = await agent.post(`/api/chats/${chat.chatId}/rotate`).send({});
    expect(fresh.body.snapshot.config.permissionMode).toBe("bypass");
    const side = await agent.post(`/api/chats/${chat.chatId}/side`).send({ question: "why?" });
    expect(side.status).toBeLessThan(300);
    expect((side.body.snapshot ?? side.body).config.permissionMode).toBe("default");
  });
});
