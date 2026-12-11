// Pi's native codemode nested-tool pipeline, and the durable todo/background state
// that survives a transcript reload. Synthetic frames mirror Pi's nested tool runner:
// inner results never become standalone transcript messages; details live on extension state.
import { readFileSync, writeFileSync, mkdirSync, chmodSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import { tmpdir } from "node:os";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { Chat } from "../../src/server/chats/chat.js";
import { historyToItems, normalizeAgentEvent } from "../../src/server/harness/agent-events.js";
import { PiAdapter } from "../../src/server/harness/pi.js";
import type { HarnessEvent, HarnessEventListener, LiveChat } from "../../src/server/harness/types.js";
import type { ChatConfig, ChatSnapshot, TodoItem, ToolItem, WorkspaceInfo } from "../../src/shared/protocol.js";

const config: ChatConfig = { model: null, thinkingLevel: null, models: [], thinkingLevels: [] };
const workspace: WorkspaceInfo = { id: "w", path: path.resolve("tests/fixtures"), name: "fixtures" };
const replayFixture = () => {
  const task = { id: "bg-1", title: "Tests", command: "npm test", status: "running", startedAt: 1000 };
  const calls = [
    { id: "script/1", name: "bg_task", arguments: { action: "spawn" }, status: "ok" },
    { id: "script/2", name: "bg_task", arguments: { action: "status", id: "bg-1" }, status: "ok" },
  ];
  const entries = [
      { id: "user", parentId: null, type: "message", message: { role: "user", content: "go" } },
    { id: "call", parentId: "user", type: "message", message: { role: "assistant", timestamp: 1000, content: [{ type: "toolCall", id: "script", name: "codemode", arguments: { code: "// only" } }] } },
    { id: "state", parentId: "call", type: "custom", customType: "kendex-background-tasks:state", data: { scriptCallId: "script", tasks: [task] } },
    { id: "result", parentId: "state", type: "message", message: { role: "toolResult", toolCallId: "script", toolName: "codemode", content: [], details: { calls: calls.map((call) => ({ ...call, args: JSON.stringify(call.arguments) })) }, nestedCalls: { calls, complete: true }, isError: false, timestamp: 1001 } },
  ];
  const messages = entries.flatMap((entry) => entry.type === "message" ? [entry.message] : []);
  return { task, entries, messages };
};
const tools = (snapshot: ChatSnapshot): ToolItem[] => snapshot.items.filter((item): item is ToolItem => item.kind === "tool");

function stubLive(): { live: LiveChat & { todos: TodoItem[] }; emit: (event: HarnessEvent) => void } {
  let listener: HarnessEventListener | null = null;
  const live: LiveChat & { todos: TodoItem[] } = {
    nativeId: null,
    title: null,
    todos: [] as TodoItem[],
    subscribe(next: HarnessEventListener) {
      listener = next;
      return () => {
        listener = null;
      };
    },
    history: async () => [],
    getConfig: async () => config,
    getContextUsage: async () => null,
    getUsage: async () => null,
    getTodos: async () => live.todos,
    listCommands: async () => [],
    prompt: async () => undefined,
    steer: async () => undefined,
    followUp: async () => undefined,
    abort: async () => undefined,
    setConfig: async () => undefined,
    refreshModels: async () => undefined,
    rename: async () => undefined,
    compact: async () => undefined,
    answer: () => false,
    dispose: async () => undefined,
  } satisfies LiveChat & { todos: unknown };
  return { live, emit: (event) => listener?.(event) };
}

const nested = (parent: string, id: number, toolName: string, args: unknown, details: unknown) => ({
  type: "tool_execution_end",
  toolCallId: `${parent}/${id}`,
  parentToolCallId: parent,
  toolName,
  args,
  result: { content: [{ type: "text", text: toolName }], details },
  isError: false,
  durationMs: 1,
});

describe("Pi codemode's nested todo and background calls", () => {
  for (const mode of ["on", "only"]) {
    it(`owns their state without a second row in codemode:${mode}`, async () => {
      const { live, emit } = stubLive();
      const chat = await Chat.open(`c-${mode}`, new PiAdapter(), workspace, live);
      const parent = `script-${mode}`;
      const frame = (value: unknown) => {
        for (const event of normalizeAgentEvent(value, "agent_settled")) emit(event);
      };
      frame({ type: "tool_execution_start", toolCallId: parent, toolName: "codemode", args: { code: `// codemode:${mode}` } });
      frame({ type: "tool_execution_start", toolCallId: `${parent}/1`, parentToolCallId: parent, toolName: "todo", args: { action: "create", subject: "Inspect" } });
      frame({ type: "tool_execution_update", toolCallId: `${parent}/1`, parentToolCallId: parent, toolName: "todo", args: { action: "create", subject: "Inspect" }, partialResult: { content: [], details: { tasks: [{ subject: "Inspect", status: "pending" }] } } });
      frame(nested(parent, 1, "todo", { action: "create", subject: "Inspect" }, { tasks: [{ subject: "Inspect", status: "pending" }] }));
      expect(chat.snapshot().todos).toEqual([{ text: "Inspect", status: "pending" }]);
      frame(nested(parent, 2, "todo", { action: "update", id: 1, status: "in_progress" }, { tasks: [{ subject: "Inspect", status: "in_progress" }] }));
      const task = { id: "bg-1", title: "Tests", command: "npm test", status: "running", startedAt: 1000 };
      frame(nested(parent, 3, "bg_task", { action: "spawn" }, { action: "spawn", task }));
      frame(nested(parent, 4, "bg_task", { action: "status", id: "bg-1" }, { action: "status", task }));
      const [script] = tools(chat.snapshot());
      expect(tools(chat.snapshot())).toHaveLength(1);
      expect(script).toMatchObject({ name: "codemode", jobs: [{ id: "bg-1", status: "running", label: "npm test" }] });
      expect(script?.script?.calls).toHaveLength(4);
      // An ordinary settled outer script cannot make a shell job look completed either.
      frame({ type: "tool_execution_end", toolCallId: parent, toolName: "codemode", result: { content: [{ type: "text", text: "Script completed" }], details: { calls: [] }, nestedCalls: { calls: [], complete: true } }, isError: false });
      expect(tools(chat.snapshot())[0]?.jobs?.[0]?.status).toBe("running");
      frame({ type: "message_start", message: { role: "custom", customType: "kendex-background-tasks:event", content: "Background task finished", display: false, details: { task: { ...task, status: "completed", exitCode: 0, updatedAt: 1100 }, outputTail: "all good" } } });
      expect(chat.snapshot().todos).toEqual([{ text: "Inspect", status: "in_progress" }]);
      expect(tools(chat.snapshot())[0]?.jobs).toEqual([{ id: "bg-1", kind: "shell", status: "done", label: "npm test", title: "Tests", startedAt: 1000, endedAt: 1100, exitCode: 0, output: "all good" }]);
      frame(nested(parent, 5, "todo", { action: "clear" }, { tasks: [] }));
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(chat.snapshot().todos).toEqual([]);
      expect(tools(chat.snapshot())).toHaveLength(1);
      await chat.dispose("test");
    });
  }

  it("replays durable bg_task ownership and completion without forcing stopped", () => {
    const { entries, messages, task } = replayFixture();
    // No nested duplicate transcript entry exists. Durable extension state identifies the task.
    const items = historyToItems(messages, { entries, leafId: "result" });
    expect(items.filter((item) => item.kind === "tool")).toHaveLength(1);
    expect(items.find((item) => item.kind === "tool")).toMatchObject({ name: "codemode", jobs: [{ id: "bg-1", status: "running" }] });
    const completion = { id: "exit", parentId: "result", type: "custom_message", customType: "kendex-background-tasks:event", content: "done", details: { task: { ...task, status: "completed", exitCode: 0, updatedAt: 1100 } } };
    const done = historyToItems(messages, { entries: [...entries, completion], leafId: "exit" });
    expect(done.find((item) => item.kind === "tool")).toMatchObject({ jobs: [{ id: "bg-1", status: "done", exitCode: 0 }] });
    // A later checked state may remove an old job, but a bounded manifest may not erase one.
    const cleared = { id: "cleared", parentId: "result", type: "custom", customType: "kendex-background-tasks:state", data: { scriptCallId: "script", tasks: [] } };
    expect(historyToItems(messages, { entries: [...entries, cleared], leafId: "cleared" }).find((item) => item.kind === "tool")).toMatchObject({ jobs: [] });
    const manifest = { id: "manifest", parentId: "result", type: "custom", customType: "kendex-background-tasks:state", data: { fullSnapshot: false, tasks: [] } };
    expect(historyToItems(messages, { entries: [...entries, manifest], leafId: "manifest" }).find((item) => item.kind === "tool")).toMatchObject({ jobs: [{ id: "bg-1", status: "running" }] });
    const moreEntries = [...entries,
      { id: "other-call", parentId: "result", type: "message", message: { role: "assistant", content: [{ type: "toolCall", id: "other", name: "codemode", arguments: { code: "// another script" } }] } },
      { id: "other-result", parentId: "other-call", type: "message", message: { role: "toolResult", toolCallId: "other", toolName: "codemode", content: [], details: { calls: [{ id: "other/1", name: "bg_task", args: '{"action":"spawn" }', status: "ok" }] }, isError: false } },
    ];
    const ambiguous = historyToItems(moreEntries.flatMap((entry) => entry.type === "message" ? [entry.message] : []), { entries: moreEntries, leafId: "other-result" });
    expect(ambiguous.filter((item) => item.kind === "tool").map((item) => ({ id: item.id, jobs: item.jobs }))).toEqual([{ id: "t:script", jobs: [{ id: "bg-1", kind: "shell", status: "running", label: "npm test", title: "Tests", startedAt: 1000 }] }, { id: "t:other", jobs: [] }]);
    // A newer completion never regresses because an older event said running.
    const finalState = { id: "final", parentId: "result", type: "custom", customType: "kendex-background-tasks:state", data: { scriptCallId: "script", tasks: [{ ...task, status: "completed", exitCode: 0, updatedAt: 1100 }] } };
    const oldEvent = { id: "stale", parentId: "result", type: "custom_message", customType: "kendex-background-tasks:event", content: "stale", details: { task } };
    expect(historyToItems(messages, { entries: [...entries, oldEvent, finalState], leafId: "final" }).find((item) => item.kind === "tool")).toMatchObject({ jobs: [{ status: "done" }] });
  });
});

let dir: string;
let adapter: PiAdapter;
const open: LiveChat[] = [];
beforeEach(async () => {
  dir = await mkdtemp(path.join(tmpdir(), "awui-pi-todos-"));
  const fake = path.join(import.meta.dirname, "..", "fixtures", "fake-pi-entries.mjs");
  chmodSync(fake, 0o755);
  const state = path.join(dir, "state.json");
  mkdirSync(path.join(dir, "agent"), { recursive: true });
  mkdirSync(workspace.path, { recursive: true });
  writeFileSync(state, JSON.stringify({ spawns: [], session: null, sessions: {} }));
  adapter = new PiAdapter({ command: fake, env: { ...process.env, FAKE_PI_STATE: state, PI_CODING_AGENT_DIR: path.join(dir, "agent") } });
});
afterEach(async () => {
  for (const live of open.splice(0)) await live.dispose();
  await rm(dir, { recursive: true, force: true });
});

const readState = () => JSON.parse(readFileSync(path.join(dir, "state.json"), "utf8")) as { session: { id: string; entries: unknown[]; leafId?: string }; commands: string[] };

describe("Pi's durable todo source", () => {
  it("reads active-branch rpiv-todo-state entries, including clear, and keeps standalone fallback", async () => {
    const statePath = path.join(dir, "state.json");
    const initial = JSON.parse(readFileSync(statePath, "utf8")) as Record<string, unknown>;
    writeFileSync(statePath, JSON.stringify({
      ...initial,
      session: {
        id: "session-1",
        leafId: "b",
        entries: [
          { type: "session", id: "header" },
          { id: "a", parentId: null, type: "custom", customType: "rpiv-todo-state", data: { tasks: [{ id: 1, subject: "old branch", status: "in_progress" }] } },
          { id: "b", parentId: "a", type: "custom", customType: "rpiv-todo-state", data: { tasks: [{ id: 1, subject: "Inspect", status: "in_progress" }] } },
          { id: "orphan", parentId: null, type: "custom", customType: "rpiv-todo-state", data: { tasks: [{ id: 1, subject: "other branch", status: "pending" }] } },
        ],
      },
    }));
    const live = await adapter.openChat({ cwd: workspace.path });
    open.push(live);
    expect(await live.getTodos()).toEqual([{ text: "Inspect", status: "in_progress" }]);
    expect((JSON.parse(readFileSync(statePath, "utf8")) as { commands: string[] }).commands).toContain("get_entries");
    expect(await live.history()).toEqual([]);
    writeFileSync(statePath, JSON.stringify({ ...readState(), session: { id: "session-1", ...replayFixture(), leafId: "result" } }));
    const replayed = await live.history();
    expect(replayed.filter((item) => item.kind === "tool")).toHaveLength(1);
    expect(replayed.find((item) => item.kind === "tool")).toMatchObject({ jobs: [{ id: "bg-1", status: "running" }] });
    const beforeExit = JSON.parse(readFileSync(statePath, "utf8")) as { session: unknown };
    const exit = { id: "exit", parentId: "result", type: "custom_message", customType: "kendex-background-tasks:event", content: "completed", details: { task: { ...replayFixture().task, status: "completed", exitCode: 0, updatedAt: 1100 }, outputTail: "all good" } };
    const completedEntries = [...replayFixture().entries, exit];
    writeFileSync(statePath, JSON.stringify({ ...readState(), session: { id: "session-1", entries: completedEntries, leafId: "exit" } }));
    expect((await live.history()).find((item) => item.kind === "tool")).toMatchObject({ jobs: [{ id: "bg-1", status: "done", exitCode: 0, output: "all good" }] });
    writeFileSync(statePath, JSON.stringify(beforeExit));
    expect((await live.history()).find((item) => item.kind === "tool")).toMatchObject({ jobs: [{ id: "bg-1", status: "running" }] });
    expect(await live.getTodos()).toEqual([]);
    const noDurable = [
      { id: "user", parentId: null, type: "message", message: { role: "user", content: "list" } },
      { id: "assistant", parentId: "user", type: "message", message: { role: "assistant", content: [{ type: "toolCall", id: "todo-1", name: "todo", arguments: { action: "list" } }] } },
      { id: "result", parentId: "assistant", type: "message", message: { role: "toolResult", toolName: "todo", toolCallId: "todo-1", isError: false, details: { todos: [{ text: "standalone", done: true }] } } },
    ];
    writeFileSync(statePath, JSON.stringify({ ...readState(), session: { id: "session-1", entries: noDurable, leafId: "standalone" } }));
    expect(await live.getTodos()).toEqual([{ text: "standalone", status: "completed" }]);
    writeFileSync(statePath, JSON.stringify({ ...readState(), session: { id: "session-1", entries: [{ id: "a", parentId: null, type: "custom", customType: "rpiv-todo-state", data: { tasks: [] } }], leafId: "a" } }));
    expect(await live.getTodos()).toEqual([]);
    writeFileSync(statePath, JSON.stringify({ ...readState(), session: { id: "session-1", entries: [{ id: "a", parentId: null, type: "custom", customType: "rpiv-todo-state", data: { phases: [{ name: "Tasks", tasks: [{ content: "Inspect", status: "completed" }] }] } }], leafId: "a" } }));
    expect(await live.getTodos()).toEqual([{ phase: "Tasks", text: "Inspect", status: "completed" }]);

    const files = [await adapter.resolveSessionDir(workspace.path)];
    for (const folder of files) mkdirSync(folder, { recursive: true });
    const sessionFile = path.join(files[0] as string, "2026-01-01T00-00-00-000Z_session-1.jsonl");
    const entries = [
      { type: "session", version: 3, id: "session-1", timestamp: "2026-01-01T00:00:00.000Z", cwd: workspace.path },
      ...replayFixture().entries,
      { id: "todo", parentId: "result", type: "custom", customType: "rpiv-todo-state", data: { tasks: [] } },
      { id: "exit", parentId: "todo", type: "custom_message", customType: "kendex-background-tasks:event", content: "end", display: false, details: { task: { ...replayFixture().task, status: "completed", exitCode: 0, updatedAt: 1100 }, outputTail: "all good" } },
    ];
    writeFileSync(sessionFile, `${entries.map((entry) => JSON.stringify(entry)).join("\n")}\n`);
    expect((await adapter.listSessions(workspace.path))[0]?.nativeId).toBe("session-1");
    const file = await adapter.readTranscript({ cwd: workspace.path, nativeId: "session-1" });
    expect(file?.items.filter((item) => item.kind === "tool")).toHaveLength(1);
    expect(file?.items.find((item) => item.kind === "tool")).toMatchObject({ jobs: [{ id: "bg-1", status: "done", exitCode: 0, output: "all good" }] });
  });
});
