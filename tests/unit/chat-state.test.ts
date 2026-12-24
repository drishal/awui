import { describe, expect, it, vi } from "vitest";
import { asHarnessId, MAX_DELEGATED_TASKS, type ChatSnapshot, type DelegatedTaskView, type SideChatStatus } from "../../src/shared/protocol.js";
import { applyEvents } from "../../src/web/chat-state.js";

/** Only what this fold reads is real; the rest of a snapshot is the server's business. */
const snapshot = (delegated?: DelegatedTaskView[]): ChatSnapshot => ({ chatId: "parent", items: [], lastEventId: 0, ...(delegated ? { delegated } : {}) }) as unknown as ChatSnapshot;

const task = (id: string, extra: Partial<DelegatedTaskView> = {}): DelegatedTaskView => ({
  id,
  parentChatId: "parent",
  childChatId: `child-${id}`,
  title: `Task ${id}`,
  harnessId: asHarnessId("pi"),
  model: null,
  role: "",
  profile: null,
  depth: 1,
  state: "working",
  outcome: null,
  createdAt: 1,
  endedAt: null,
  activity: null,
  result: null,
  asking: null,
  scope: null,
  reviewable: false,
  ...extra,
});

describe("the delegated tasks fold", () => {
  it("seeds the panel from the snapshot", () => {
    const state = applyEvents(null, [{ type: "snapshot", snapshot: snapshot([task("b"), task("a")]) }]);
    expect(state?.delegated?.map((t) => t.id)).toEqual(["b", "a"]);
  });

  it("updates a row in place and puts a new task in front", () => {
    let state = applyEvents(null, [{ type: "snapshot", snapshot: snapshot([task("b"), task("a")]) }]);
    state = applyEvents(state, [{ type: "task", task: task("a", { state: "result_available", outcome: "done" }) }]);
    expect(state?.delegated?.map((t) => t.id)).toEqual(["b", "a"]);
    expect(state?.delegated?.[1]).toMatchObject({ id: "a", state: "result_available", outcome: "done" });

    state = applyEvents(state, [{ type: "task", task: task("c") }]);
    expect(state?.delegated?.map((t) => t.id)).toEqual(["c", "b", "a"]);
  });

  it("starts a list for a chat whose snapshot carried none, and keeps it bounded", () => {
    let state = applyEvents(null, [{ type: "snapshot", snapshot: snapshot() }]);
    expect(state?.delegated).toBeUndefined();
    state = applyEvents(state, [{ type: "task", task: task("a") }]);
    expect(state?.delegated?.map((t) => t.id)).toEqual(["a"]);

    for (let i = 0; i < MAX_DELEGATED_TASKS + 5; i += 1) state = applyEvents(state, [{ type: "task", task: task(`t${i}`) }]);
    expect(state?.delegated).toHaveLength(MAX_DELEGATED_TASKS);
    // Newest first: the oldest rows are the ones that fall off the end.
    expect(state?.delegated?.[0]?.id).toBe(`t${MAX_DELEGATED_TASKS + 4}`);
  });
});

describe("the status fold", () => {
  it("keeps the run's start with its status, so the live turn is the run's own", () => {
    const started = applyEvents(snapshot(), [{ type: "status", status: "running", runStartedAt: 1_000 }]);
    expect(started?.status).toBe("running");
    expect(started?.runStartedAt).toBe(1_000);
    // Settled, nothing runs: the stamp goes with it.
    const settled = applyEvents(started, [{ type: "status", status: "idle", runStartedAt: null }]);
    expect(settled?.status).toBe("idle");
    expect(settled?.runStartedAt).toBeNull();
  });
});

describe("the side chats fold", () => {
  const side = (id: string, status: SideChatStatus = "running") => ({
    id,
    chatId: `child-${id}`,
    sessionId: `fake:${id}`,
    title: `Question ${id}`,
    status,
    anchorTurn: null,
    throughTurn: 1,
    contextMode: "fork" as const,
    readOnly: true,
    toolActivity: false,
    createdAt: 1,
    updatedAt: 2,
  });

  it("replaces the bounded list on each event, never merging", () => {
    const started = applyEvents(null, [{ type: "snapshot", snapshot: { ...(snapshot() as object), sideChats: [side("a"), side("b", "done")] } as ChatSnapshot }]);
    expect(started?.sideChats?.map((s) => s.id)).toEqual(["a", "b"]);
    const next = applyEvents(started, [{ type: "side_chats", sideChats: [side("b", "done")] }]);
    expect(next?.sideChats?.map((s) => [s.id, s.status])).toEqual([["b", "done"]]);
    // An empty list is a real answer: every child was discarded.
    expect(applyEvents(next, [{ type: "side_chats", sideChats: [] }])?.sideChats).toEqual([]);
  });
});

describe("the batched items copy", () => {
  it("copies the items list once for a batch of deltas and concatenates them", () => {
    const base = applyEvents(null, [{ type: "snapshot", snapshot: { ...(snapshot() as object), items: [{ kind: "assistant", id: "a1", text: "", thinking: "", streaming: true }] } as ChatSnapshot }]);
    const state = base!;
    const slice = vi.spyOn(Array.prototype, "slice");
    const next = applyEvents(state, [
      { type: "delta", itemId: "a1", field: "text", append: "he" },
      { type: "delta", itemId: "a1", field: "text", append: "llo" },
      { type: "delta", itemId: "a1", field: "text", append: "!" },
    ]);
    const copies = slice.mock.calls.length;
    slice.mockRestore();
    expect(copies).toBe(1);
    expect((next?.items[0] as { text: string }).text).toBe("hello!");
    expect(next?.items).not.toBe(state.items);
  });

  it("keeps item events and deltas in one copy and respects a snapshot in the batch", () => {
    const base = applyEvents(null, [{ type: "snapshot", snapshot: { ...(snapshot() as object), items: [{ kind: "assistant", id: "a1", text: "x", thinking: "", streaming: true }] } as ChatSnapshot }]);
    const next = applyEvents(base, [
      { type: "item", item: { kind: "assistant", id: "a2", text: "new", thinking: "", streaming: true } },
      { type: "delta", itemId: "a2", field: "text", append: "+" },
    ]);
    expect(next?.items.map((i) => (i as { text?: string }).text)).toEqual(["x", "new+"]);
    // The input item was not mutated in place.
    expect((base?.items[0] as { text: string }).text).toBe("x");
  });
});

describe("the stream batcher", () => {
  it("applies once per animation frame while visible", async () => {
    const { createBatcher } = await import("../../src/web/chat-stream.js");
    const calls: unknown[][] = [];
    const frames: Array<() => void> = [];
    vi.stubGlobal("document", { hidden: false });
    vi.stubGlobal("window", {
      requestAnimationFrame: (fn: () => void) => { frames.push(fn); return frames.length; },
      cancelAnimationFrame: () => {},
      setTimeout: () => 1,
      clearTimeout: () => {},
    });
    const batcher = createBatcher((events) => calls.push(events));
    batcher.push({ type: "status", status: "running", runStartedAt: 1 } as never);
    batcher.push({ type: "title", title: "T", sessionId: null } as never);
    expect(calls).toHaveLength(0);
    frames.shift()?.();
    expect(calls).toHaveLength(1);
    expect((calls[0] as unknown[]).length).toBe(2);
    vi.unstubAllGlobals();
  });

  it("coalesces hidden events into one bounded timer and flushes at once when shown", async () => {
    const { createBatcher, HIDDEN_FLUSH_MS } = await import("../../src/web/chat-stream.js");
    const calls: number[] = [];
    const timers: Array<{ fn: () => void; ms: number }> = [];
    let hidden = true;
    vi.stubGlobal("document", { get hidden() { return hidden; } });
    vi.stubGlobal("window", {
      requestAnimationFrame: () => 1,
      cancelAnimationFrame: () => {},
      setTimeout: (fn: () => void, ms: number) => { timers.push({ fn, ms }); return timers.length; },
      clearTimeout: () => {},
    });
    const batcher = createBatcher((events) => calls.push(events.length));
    batcher.push({ type: "status", status: "running", runStartedAt: 1 } as never);
    batcher.push({ type: "title", title: "T", sessionId: null } as never);
    batcher.push({ type: "status", status: "idle", runStartedAt: null } as never);
    expect(timers).toHaveLength(1);
    expect(timers[0]?.ms).toBe(HIDDEN_FLUSH_MS);
    timers.shift()?.fn();
    expect(calls).toEqual([3]);
    // A second batch schedules a new timer, and showing the page flushes the waiting one early.
    batcher.push({ type: "title", title: "T2", sessionId: null } as never);
    expect(timers).toHaveLength(1);
    hidden = false;
    batcher.flush();
    expect(calls).toEqual([3, 1]);
    // A frame asked for just before the page hides never comes: hiding applies its events, and later ones use the timer.
    batcher.push({ type: "title", title: "T3", sessionId: null } as never);
    hidden = true;
    batcher.flush();
    batcher.push({ type: "title", title: "T4", sessionId: null } as never);
    expect(calls).toEqual([3, 1, 1]);
    expect(timers).toHaveLength(2);
    batcher.stop();
    vi.unstubAllGlobals();
  });
});
