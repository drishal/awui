import { applyEvents } from "../../../src/web/chat-state.js";
import { MAX_CONTEXT_HISTORY } from "../../../src/shared/protocol.js";
import type { ChatSnapshot, DelegatedTaskView } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const base = (delegated?: DelegatedTaskView[]): ChatSnapshot => ({ chatId: "parent", items: [], pending: [], contextHistory: [], status: "idle", lastEventId: 0, ...(delegated ? { delegated } : {}) }) as unknown as ChatSnapshot;
const snapshot = (delegated?: DelegatedTaskView[]) => applyEvents(null, [{ type: "snapshot", snapshot: base(delegated) }]);
const task = (id: string, state = "working"): DelegatedTaskView => ({ id, parentChatId: "parent", childChatId: `child-${id}`, title: id, harnessId: "pi", model: null, role: "", profile: null, depth: 1, state, outcome: null, createdAt: 1, endedAt: null, activity: null, result: null, asking: null, scope: null, reviewable: false } as unknown as DelegatedTaskView);
const manyContexts = Array.from({ length: MAX_CONTEXT_HISTORY + 5 }, (_, i) => ({ type: "context" as const, context: { tokens: i, window: 1000, percent: i / 10 } }));
const longTasks = Array.from({ length: 25 }, (_, i) => ({ type: "task" as const, task: task(`t${i}`) }));
const assistant = (id: string, text: string) => ({ kind: "assistant" as const, id, text, thinking: "", streaming: true });

export const golden: GoldenModule = {
  name: "chat-state",
  fns: { applyEvents } as unknown as Record<string, Fn>,
  cases: [
    ["applyEvents", [null, [{ type: "status", status: "running", runStartedAt: 1000 }]]],
    ["applyEvents", [null, [{ type: "snapshot", snapshot: base() }]]],
    ["applyEvents", [snapshot(), [{ type: "status", status: "running", runStartedAt: 1000 }, { type: "status", status: "idle", runStartedAt: null }]]],
    ["applyEvents", [snapshot([task("b"), task("a")]), []]],
    ["applyEvents", [snapshot([task("b"), task("a")]), [{ type: "task", task: task("a", "result_available") }, { type: "task", task: task("c") }]]],
    ["applyEvents", [snapshot(), longTasks]],
    ["applyEvents", [snapshot(), manyContexts]],
    ["applyEvents", [snapshot(), [
      { type: "context", context: null },
      { type: "context", context: { tokens: null, percent: null, window: 100 } },
      { type: "context", context: { tokens: 100, percent: null, window: 100 } },
      { type: "context", context: { tokens: null, percent: 25, window: 100 } },
    ]]],
    ["applyEvents", [snapshot(), [
      { type: "item", item: assistant("a", "He") },
      { type: "delta", itemId: "a", field: "text", append: "llo" },
      { type: "item", item: assistant("a", "Hello!") },
      { type: "delta", itemId: "a", field: "thinking", append: "plan" },
      { type: "delta", itemId: "missing", field: "text", append: "ghost" },
      { type: "item", item: { kind: "tool", id: "t", name: "bash", status: "running", output: "", category: "command" } },
      { type: "delta", itemId: "t", field: "output", append: "result" },
      { type: "delta", itemId: "t", field: "text", append: "ignored" },
    ]]],
    ["applyEvents", [snapshot(), [
      { type: "item", item: assistant("same", "first") },
      { type: "item", item: assistant("same", "second") },
      { type: "delta", itemId: "same", field: "text", append: "!" },
    ]]],
    ["applyEvents", [snapshot(), [
      { type: "snapshot", snapshot: { ...base(), items: [assistant("new", "fresh")] } },
      { type: "delta", itemId: "new", field: "text", append: "!" },
    ]]],
    ["applyEvents", [snapshot(), [
      { type: "queue", queue: { steering: ["wait"], followUp: [] } },
      { type: "config", config: { model: "m" } },
      { type: "title", title: "Renamed", sessionId: "pi:new" },
      { type: "request", request: { id: "q1", kind: "confirm", title: "Allow", createdAt: 1 } },
      { type: "request", request: { id: "q1", kind: "confirm", title: "Allow", createdAt: 1 } },
      { type: "extension_status", key: "x", text: "on" },
      { type: "viewers", viewers: 3 },
      { type: "usage", usage: { turns: 2 } },
      { type: "todos", todos: [{ text: "work", status: "pending" }] },
      { type: "side_chats", sideChats: [{ id: "side" }] },
      { type: "checkpoints", turns: [1, 3] },
      { type: "chain", chain: [], paused: "stopped" },
      { type: "plan", plan: { title: "Plan", items: [] } },
    ]]],
    ["applyEvents", [snapshot(), [
      { type: "request", request: { id: "q1" } },
      { type: "request_resolved", requestId: "q1", outcome: "approved" },
      { type: "extension_status", key: "x", text: "on" },
      { type: "extension_status", key: "x", text: null },
      { type: "plan", plan: { title: "Plan" } },
      { type: "disposed", reason: "closed" },
    ]]],
    ["applyEvents", [snapshot(), [{ type: "side_chats", sideChats: [{ id: "a" }, { id: "b" }] }, { type: "side_chats", sideChats: [] }]]],
    ["applyEvents", [snapshot(), [{ type: "unknown-future", value: { kept: true } }]]],
  ],
};
