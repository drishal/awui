// The reaper's idle clock vs sidebar recency: viewing an old chat must not
// promote it, but it must not make the chat look abandoned either.
import { afterEach, describe, expect, it, vi } from "vitest";
import { ChatManager } from "../../src/server/chats/manager.js";
import type { Chat, ChatSubscriber } from "../../src/server/chats/chat.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { toSeed } from "../../src/server/harness/handoff.js";
import { runRoutine } from "../../src/server/routine-runner.js";

const WORKSPACE = { id: "w", path: "/p", name: "p" };
const until = async (check: () => boolean, ms = 5_000): Promise<void> => {
  const { promise, resolve } = Promise.withResolvers<void>();
  const end = Date.now() + ms;
  const tick = (): void => {
    if (check() || Date.now() >= end) resolve();
    else setTimeout(tick, 10);
  };
  tick();
  return promise;
};
const asReaper = (manager: ChatManager): { reap(): Promise<void> } => {
  const reap = (manager as unknown as { reap(): Promise<void> }).reap;
  return { reap: reap.bind(manager) };
};

afterEach(() => {
  vi.useRealTimers();
});

describe("chat reaper", () => {
  it("counts idle time from the last viewer leaving, not from the old history", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    const old = new Date("2026-01-01T00:00:00.000Z");
    vi.setSystemTime(old);
    const adapter = new FakeAdapter({ chunkDelayMs: 1 });
    const seeded = await adapter.seedChat({ cwd: "/p", seed: toSeed([{ kind: "user", id: "u", text: "long ago" }]) });
    const nativeId = seeded.nativeId as string;
    await seeded.dispose();

    vi.setSystemTime(new Date("2026-06-01T00:00:00.000Z"));
    const manager = new ChatManager();
    const chat = await manager.resume(adapter, { id: "w", path: "/p", name: "p" }, nativeId);
    // Sidebar order still says "long ago".
    expect(chat.lastActivity).toBe(old.getTime());
    const viewer: ChatSubscriber = { send: () => undefined, close: () => undefined };
    const leave = chat.subscribe(viewer);
    vi.setSystemTime(new Date("2026-06-01T01:00:00.000Z"));
    leave();

    const reap = () => (manager as unknown as { reap(): Promise<void> }).reap();
    await reap();
    expect(chat.status).toBe("idle");
    vi.setSystemTime(new Date("2026-06-01T01:31:00.000Z"));
    await reap();
    expect(chat.status).toBe("disposed");
    await manager.shutdown();
  });
});

describe("what the reaper leaves alone", () => {
  it("keeps a chat whose chain still has steps to run", async () => {
    const adapter = new FakeAdapter({ chunkDelayMs: 1 });
    const manager = new ChatManager(60_000);
    const chat = await manager.create(adapter, { id: "w", path: "/p", name: "p" });
    await chat.send("hello", "normal");
    const until = Date.now() + 5_000;
    while (chat.status !== "idle" && Date.now() < until) await new Promise((r) => setTimeout(r, 10));
    expect(chat.status).toBe("idle");
    chat.setChain([{ id: "step-1", kind: "send", text: "then do this" }]);
    expect(chat.chainLength).toBe(1);
    // Past the idle clock with no viewer: the queued step is work a closed chat would lose.
    chat.lastSeen = Date.now() - 10 * 60_000;
    manager.setIdleSinceForTest(chat.chatId, Date.now() - 10 * 60_000);
    const reap = () => (manager as unknown as { reap(): Promise<void> }).reap();
    await reap();
    expect(chat.status).not.toBe("disposed");
    // With nothing queued it goes, as before.
    chat.setChain([]);
    chat.unviewedSince = Date.now() - 10 * 60_000;
    manager.setIdleSinceForTest(chat.chatId, Date.now() - 10 * 60_000);
    await reap();
    expect(chat.status).toBe("disposed");
    await manager.shutdown();
  });

  it("ordinary reap also protects each outstanding work kind", async () => {
    const adapter = new FakeAdapter({ chunkDelayMs: 1 });
    const manager = new ChatManager(60_000);
    const { reap } = asReaper(manager);
    const chat = await manager.create(adapter, WORKSPACE);
    await chat.send("hello", "normal");
    await until(() => chat.status === "idle");
    const aged = () => {
      chat.lastSeen = Date.now() - 10 * 60_000;
      chat.unviewedSince = Date.now() - 10 * 60_000;
      manager.setIdleSinceForTest(chat.chatId, Date.now() - 10 * 60_000);
    };

    const held = chat.reserveWork();
    aged();
    await reap();
    expect(chat.status).toBe("idle");
    held();

    chat.continueAt = Date.now() + 60_000;
    aged();
    await reap();
    expect(chat.status).toBe("idle");
    chat.continueAt = null;

    chat.fallbackInProgress = true;
    aged();
    await reap();
    expect(chat.status).toBe("idle");
    chat.fallbackInProgress = false;

    chat.delegated = () => [
      { id: "t1", parentChatId: chat.chatId, childChatId: null, title: "work", harnessId: adapter.id, model: null, role: "worker", profile: null, depth: 1, state: "working", outcome: null, createdAt: 0, endedAt: null, activity: null, result: null, asking: null, reviewable: false },
    ];
    aged();
    await reap();
    expect(chat.status).toBe("idle");
    chat.delegated = undefined;

    // Nothing outstanding and past the clock: it is closed.
    aged();
    await reap();
    expect(chat.status).toBe("disposed");
    await manager.shutdown();
  });

  it("reopen waits for close", async () => {
    const adapter = new FakeAdapter({ chunkDelayMs: 1, disposeDelayMs: 80 });
    const manager = new ChatManager(60_000);
    const chat = await manager.create(adapter, WORKSPACE);
    await chat.send("hello", "normal");
    await until(() => chat.status === "idle");
    const nativeId = chat.nativeId as string;
    void chat.dispose("closed by test").catch(() => undefined);
    const resumed = await manager.resume(adapter, WORKSPACE, nativeId);
    expect(resumed.chatId).not.toBe(chat.chatId);
    expect(resumed.nativeId).toBe(nativeId);
    expect(resumed.userTurns()).toContain("hello");
    await manager.shutdown();
  });

  it("routine between open and send is protected", async () => {
    const adapter = new FakeAdapter({ chunkDelayMs: 1 });
    const manager = new ChatManager(60_000);
    const { reap } = asReaper(manager);
    const attachGate = Promise.withResolvers<void>();
    const runs = { start: async () => ({ id: "run-1", routineId: "r1", startedAt: Date.now() }), attach: async () => { await attachGate.promise; }, finish: async () => undefined } as never;
    const routine = { id: "r1", name: "R", workspaceId: "w", harnessId: "fake", prompt: "hello", schedule: { kind: "every", minutes: 60 }, enabled: true, createdAt: 0, updatedAt: 0 } as never;
    const started = runRoutine(routine, WORKSPACE, adapter, manager, { runs });
    await until(() => manager.list().length === 1);
    const chat = manager.list()[0] as Chat;
    chat.lastSeen = Date.now() - 10 * 60_000;
    await reap();
    expect(chat.status).not.toBe("disposed");
    attachGate.resolve();
    await started;
    await until(() => chat.status === "idle");
    await manager.shutdown();
  });
});

describe("failed close", () => {
  it("failed close does not mark parked", async () => {
    const adapter = new FakeAdapter({ chunkDelayMs: 1, disposeFails: true });
    const manager = new ChatManager();
    const parkedIds: string[] = [];
    manager.hibernate = { afterMs: 60_000, onParked: (chat) => parkedIds.push(chat.chatId) };
    const { reap } = asReaper(manager);
    const chat = await manager.create(adapter, WORKSPACE);
    await chat.send("hello", "normal");
    await until(() => chat.status === "idle");
    chat.lastSeen = Date.now() - 10 * 60_000;
    await reap();
    expect(parkedIds).toEqual([]);
    await manager.shutdown();
  });
});
