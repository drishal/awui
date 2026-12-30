import { chmodSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { ORCH_INSTRUCTIONS } from "../../src/server/orchestration/tools.js";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { Chat } from "../../src/server/chats/chat.js";
import { CodexAdapter, liveCodexChildren, updatedAtOf } from "../../src/server/harness/codex.js";
import { codexExecCalls, codexExecOutput } from "../../src/server/harness/codex-exec.js";
import { toSeed } from "../../src/server/harness/handoff.js";
import type { HarnessEvent, LiveChat } from "../../src/server/harness/types.js";
import type { WorkspaceInfo } from "../../src/shared/protocol.js";
import { tempDir } from "../helpers/app.js";
import { expectEndedJob, jobNotice } from "../helpers/background-job.js";

const script = path.join(import.meta.dirname, "..", "fixtures", "fake-codex.mjs");
chmodSync(script, 0o755);

let home: string;
/** The agent dir: what CODEX_HOME points at, never the developer's ~/.codex. */
let codexHome: string;
let project: string;
let state: string;
let adapter: CodexAdapter;
const open: LiveChat[] = [];

beforeEach(() => {
  home = tempDir("awui-codex-home-");
  codexHome = path.join(home, ".codex");
  project = path.join(home, "proj");
  mkdirSync(project);
  state = path.join(home, "state.json");
  adapter = new CodexAdapter({ command: script, home, env: { ...process.env, CODEX_HOME: codexHome, FAKE_CODEX_HOME: codexHome, FAKE_CODEX_STATE: state } });
});

afterEach(async () => {
  for (const chat of open.splice(0)) await chat.dispose();
  await adapter.shutdown();
  expect(liveCodexChildren()).toBe(0);
});

const ws = (): WorkspaceInfo => ({ id: "w", path: project, name: "proj" });

async function openChat(resumeNativeId?: string) {
  const live = await adapter.openChat({ cwd: project, ...(resumeNativeId ? { resumeNativeId } : {}) });
  open.push(live);
  return { live, chat: await Chat.open(`c${open.length}`, adapter, ws(), live) };
}

async function until(predicate: () => boolean, ms = 8000) {
  const start = Date.now();
  while (!predicate()) {
    if (Date.now() - start > ms) throw new Error("timeout");
    await new Promise((r) => setTimeout(r, 10));
  }
}

const recorded = (key: string): unknown[] => {
  try {
    return (JSON.parse(readFileSync(state, "utf8")) as Record<string, unknown[]>)[key] ?? [];
  } catch {
    return [];
  }
};

const calls = (method: string) => (recorded("calls") as Array<{ method: string; params: Record<string, unknown> }>).filter((c) => c.method === method);
const answered = (chat: Chat, text: string) => chat.snapshot().items.some((i) => i.kind === "assistant" && i.text.includes(text));
const toolItem = (chat: Chat) => {
  const item = chat.snapshot().items.find((i) => i.kind === "tool");
  if (!item || item.kind !== "tool") throw new Error("no tool item");
  return item;
};

describe("the codex adapter (scripted app-server)", () => {
  it("shows Codex 0.174's config deprecation once on a live or resumed chat and reports it to doctor", async () => {
    adapter = new CodexAdapter({ command: script, home, env: {
      ...process.env, CODEX_HOME: codexHome, FAKE_CODEX_HOME: codexHome, FAKE_CODEX_STATE: state,
      FAKE_CODEX_MULTI_AGENT_WARNING: "startup",
    } });
    expect(await adapter.discover()).toMatchObject({
      version: "0.174.0", warnings: [expect.stringContaining("[features].multi_agent_v2 = true")],
    });
    const first = await openChat();
    const nativeId = first.live.nativeId ?? "";
    const expectNotice = (chat: Chat) => {
      expect(chat.snapshot().items.filter((i) => i.kind === "notice")).toEqual([
        expect.objectContaining({ level: "info", ambient: true, text: expect.stringContaining("multi_agent` is deprecated") }),
      ]);
    };
    await first.chat.send("hello there", "normal");
    await until(() => first.chat.status === "idle" && answered(first.chat, "Fake reply: hello there"));
    expectNotice(first.chat);
    await first.live.dispose();

    const resumed = await openChat(nativeId);
    await resumed.chat.send("hello again", "normal");
    await until(() => resumed.chat.status === "idle" && answered(resumed.chat, "Fake reply: hello again"));
    expectNotice(resumed.chat);
  });

  it("discovers the installed CLI, and reports a missing one with the reason to install it", async () => {
    const discovery = await adapter.discover();
    expect(discovery).toMatchObject({ available: true, version: "0.167.0", warnings: [], overrides: { CODEX_HOME: "set" } });
    const missing = new CodexAdapter({ command: path.join(home, "no-such-codex"), home, env: { ...process.env, CODEX_HOME: codexHome } });
    try {
      expect(await missing.discover()).toMatchObject({
        available: false,
        reason: "The codex CLI is not installed. Install Codex, run `codex login`, and try again.",
        warnings: [],
        overrides: { CODEX_HOME: "set" },
      });
    } finally {
      await missing.shutdown();
    }
  });

  it("starts a read-only chat's thread in the read-only mode, whose sandbox refuses edits", async () => {
    expect(adapter.capabilities.supportsReadOnlyOpen).toBe(true);
    const live = await adapter.openChat({ cwd: project, readOnly: true });
    open.push(live);
    const chat = await Chat.open(`c${open.length}`, adapter, ws(), live);
    expect(chat.snapshot().config.permissionMode).toBe("read-only");
    expect(calls("thread/start").at(-1)?.params).toMatchObject({ approvalPolicy: "on-request", sandbox: "read-only" });
  });

  it("starts a thread in auto mode, with the models and effort levels Codex lists", async () => {
    const { chat, live } = await openChat();
    expect(live.nativeId).toMatch(/^[0-9a-f-]{36}$/);
    const config = chat.snapshot().config;
    expect(config).toMatchObject({ model: "fake-1", thinkingLevel: "medium", permissionMode: "auto" });
    expect(config.models.map((m) => [m.key, m.provider, m.name, m.levels, m.vision])).toEqual([
      ["fake-1", "openai", "Fake One", ["low", "medium", "high"], true],
      ["fake-max", "openai", "Fake Max", ["low"], undefined],
    ]);
    expect(config.thinkingLevels).toEqual(["low", "medium", "high"]);
    expect(config.permissionModes?.map((m) => m.id)).toEqual(["read-only", "auto", "full-access"]);
    // The sandbox and approval policy went out with the thread, as awui's mode.
    expect(calls("thread/start")[0]?.params).toMatchObject({ approvalPolicy: "on-request", sandbox: "workspace-write", cwd: project });
  });

  it("gives app-server awui's MCP servers only when the chat has their tokens", async () => {
    await openChat();
    const plain = recorded("args").at(-1) as string[];
    expect(plain.some((a) => a.startsWith("mcp_servers."))).toBe(false);
    const tokens = { AWUI_RENDER_URL: "http://127.0.0.1:4783/api/render", AWUI_RENDER_TOKEN: "r0ken", AWUI_ORCH_URL: "http://127.0.0.1:4783/api/orchestration", AWUI_ORCH_TOKEN: "t0ken" };
    const live = await adapter.openChat({ cwd: project, toolEnv: tokens });
    open.push(live);
    const args = recorded("args").at(-1) as string[];
    const overrides = args.filter((a, i) => args[i - 1] === "-c");
    expect(overrides).toEqual([
      `mcp_servers.awui.command=${JSON.stringify(process.execPath)}`,
      `mcp_servers.awui.args=${JSON.stringify([path.join(import.meta.dirname, "..", "..", "extensions", "render-html-mcp.mjs")])}`,
      `mcp_servers.awui.env.AWUI_RENDER_URL=${JSON.stringify(tokens.AWUI_RENDER_URL)}`,
      `mcp_servers.awui.env.AWUI_RENDER_TOKEN=${JSON.stringify(tokens.AWUI_RENDER_TOKEN)}`,
      // The orchestration tools are an HTTP server awui serves itself, with the token named by
      // variable: no Node child, and the value stays out of this command line.
      `mcp_servers.awui-orchestrate.url=${JSON.stringify(`${tokens.AWUI_ORCH_URL}/mcp`)}`,
      `mcp_servers.awui-orchestrate.bearer_token_env_var="AWUI_ORCH_TOKEN"`,
    ]);
    // Codex reads that variable from the child it starts, so awui hands the token over in its env.
    expect(recorded("env").at(-1)).toMatchObject({ AWUI_ORCH_TOKEN: tokens.AWUI_ORCH_TOKEN });
  });

  it("gives a thread awui's words as developer instructions only when it has the orchestration tools", async () => {
    await openChat();
    expect(calls("thread/start").at(-1)?.params).not.toHaveProperty("developerInstructions");
    const toolEnv = { AWUI_ORCH_URL: "http://127.0.0.1:4783/api/orchestration", AWUI_ORCH_TOKEN: "t0ken" };
    open.push(await adapter.openChat({ cwd: project, toolEnv }));
    expect(calls("thread/start").at(-1)?.params).toMatchObject({ developerInstructions: ORCH_INSTRUCTIONS });
    // A resumed thread is given them again: Codex keeps developer instructions per run, not in the rollout.
    // Close the first writer before opening the second: Codex and awui both allow only one.
    const first = open.at(-1);
    await first?.dispose();
    open.push(await adapter.openChat({ cwd: project, toolEnv, resumeNativeId: first?.nativeId ?? "" }));
    expect(calls("thread/resume").at(-1)?.params).toMatchObject({ developerInstructions: ORCH_INSTRUCTIONS });
  });

  it("starts on a model the account can run when the config names one it cannot", async () => {
    // As a free ChatGPT account with a paid model in config.toml: Codex fails every turn with modelNotFound.
    const paid = new CodexAdapter({ command: script, home, env: { ...process.env, CODEX_HOME: codexHome, FAKE_CODEX_HOME: codexHome, FAKE_CODEX_STATE: state, FAKE_CODEX_CONFIG_MODEL: "ghost-model" } });
    try {
      const live = await paid.openChat({ cwd: project });
      open.push(live);
      const chat = await Chat.open("paid", paid, ws(), live);
      expect(chat.snapshot().config.model).toBe("fake-1");
      expect(calls("thread/start")[0]?.params).toMatchObject({ model: "fake-1" });
      expect(await paid.defaultModel(project)).toEqual({ model: "fake-1", thinkingLevel: "medium" });
      await chat.send("hello there", "normal");
      await until(() => chat.status === "idle" && answered(chat, "Fake reply: hello there"));
    } finally {
      await paid.shutdown();
    }
  });

  it("seeds a new thread through thread/inject_items, shows the turns live and after resume, and never runs a turn", async () => {
    const seed = toSeed([
      { kind: "user", id: "u1", text: "first question" },
      { kind: "assistant", id: "a1", text: "first answer", thinking: "", streaming: false },
      { kind: "user", id: "u2", text: "second question" },
      { kind: "tool", id: "t1", name: "shell", args: "{}", status: "done", output: "out", truncated: false, category: "command", summary: "ls", paths: [] },
      { kind: "assistant", id: "a2", text: "second answer", thinking: "hmm", streaming: false },
    ], { title: "Seeded chat" });
    const live = await adapter.seedChat({ cwd: project, seed });
    open.push(live);
    const nativeId = live.nativeId as string;
    expect(nativeId).toMatch(/^[0-9a-f-]{36}$/);
    const injected = calls("thread/inject_items");
    expect(injected).toHaveLength(1);
    expect(injected[0]?.params).toMatchObject({
      threadId: nativeId,
      items: [
        { type: "message", role: "user", content: [{ type: "input_text", text: "first question" }] },
        { type: "message", role: "assistant", content: [{ type: "output_text", text: "first answer" }] },
        { type: "message", role: "user", content: [{ type: "input_text", text: "second question" }] },
        { type: "message", role: "assistant", content: [{ type: "output_text", text: "[Handed off from another harness] shell: ls\nout" }] },
        { type: "reasoning", summary: [{ type: "summary_text", text: "hmm" }], content: [] },
        { type: "message", role: "assistant", content: [{ type: "output_text", text: "second answer" }] },
      ],
    });
    expect(calls("turn/start")).toHaveLength(0);
    const chat = await Chat.open("seeded", adapter, ws(), live);
    expect(chat.snapshot().title).toBe("Seeded chat");
    expect(chat.snapshot().items.map((i) => i.kind)).toEqual(["user", "assistant", "user", "tool", "assistant", "assistant"]);
    expect(chat.snapshot().items.filter((i) => i.kind === "user").map((i) => (i.kind === "user" ? i.text : ""))).toEqual(["first question", "second question"]);
    expect(chat.snapshot().items.find((i) => i.kind === "tool")).toMatchObject({ name: "shell", summary: "ls", output: "out" });
    expect(chat.snapshot().items.at(-1)).toMatchObject({ kind: "assistant", text: "second answer" });
    expect(chat.snapshot().items.some((i) => i.kind === "assistant" && i.thinking === "hmm")).toBe(true);
    // A later turn on the same thread leaves the injected items in the reopened history.
    await chat.send("third prompt", "normal");
    await until(() => chat.status === "idle" && answered(chat, "Fake reply: third prompt"));
    await chat.dispose("done");
    const { chat: resumed } = await openChat(nativeId);
    expect(resumed.snapshot().items.filter((i) => i.kind === "user").map((i) => (i.kind === "user" ? i.text : ""))).toEqual(["first question", "second question", "third prompt"]);
    expect(resumed.snapshot().items.find((i) => i.kind === "tool")).toMatchObject({ name: "shell", summary: "ls", output: "out" });
  });

  it("publishes a successful model refresh to the chat", async () => {
    const { live } = await openChat();
    const configs: Extract<HarnessEvent, { type: "config" }>[] = [];
    live.subscribe((event) => {
      if (event.type === "config") configs.push(event);
    });
    await live.refreshModels();
    // The old refresh adopted the list silently: a chat kept the models it was seeded with.
    const last = configs.at(-1);
    expect(last).toBeDefined();
    expect(last?.config.models?.map((m) => m.key)).toEqual(["fake-1", "fake-max"]);
    // And it asked the app-server again rather than trusting its cache.
    expect(calls("model/list").length).toBeGreaterThanOrEqual(2);
  });

  it("streams a turn and counts its tokens and the window it filled", async () => {
    const { chat, live } = await openChat();
    await chat.send("hello there", "normal");
    await until(() => chat.status === "idle" && answered(chat, "Fake reply: hello there"));
    const snap = chat.snapshot();
    expect(snap.items.map((i) => i.kind)).toEqual(["user", "assistant"]);
    expect(snap.items[1]).toMatchObject({ text: "Fake reply: hello there", streaming: false });
    expect(await live.getUsage()).toMatchObject({ turns: 1, steps: 1, input: 1000, cachedInput: 1000, cacheWrite: 0, output: 400, cost: null });
    expect(await live.getContextUsage()).toEqual({ tokens: 1200, window: 200000, percent: 0.6 });
    // Codex states a window only with a turn: a switched model's comes from its own catalog, and is unknown without one.
    await chat.setConfig({ model: "fake-max" });
    expect(chat.snapshot().context).toBeNull();
    await chat.setConfig({ model: "fake-1" });
    expect(chat.snapshot().context).toMatchObject({ window: 200000 });
  });

  it("shows a shell call with its category, summary, output, and exit code", async () => {
    const { chat } = await openChat();
    await chat.send("use the tool", "normal");
    await until(() => chat.status === "idle" && answered(chat, "Listed the folder."));
    expect(toolItem(chat)).toMatchObject({ name: "shell", category: "command", summary: "ls", output: "fake output\n", status: "done", exitCode: 0 });
  });

  it("shows a code-mode exec as a script with its literal inner command", async () => {
    const { chat } = await openChat();
    await chat.send("exec the branch check", "normal");
    await until(() => chat.status === "idle" && answered(chat, "Checked the branch."));
    expect(toolItem(chat)).toMatchObject({
      name: "exec", toolKind: "script", args: "text(await tools.exec_command({cmd:`git status -sb`}))\n",
      summary: "git status -sb", output: "* rust...origin/rust\n", exitCode: 0,
      script: { calls: [{ name: "exec_command", summary: "git status -sb", status: "done" }] },
    });
    expect(toolItem(chat).output).not.toContain("Script completed");
    expect(toolItem(chat).output).not.toContain("chunk_id");
  });

  it("sends the prompt even when turn/started arrives after the turn/start reply", async () => {
    process.env.FAKE_CODEX_TURN_NOTIFY_DELAY_MS = "30";
    try {
      const { chat } = await openChat();
      await chat.send("exec with a delayed started notification", "normal");
      await until(() => chat.status === "idle" && answered(chat, "Checked the branch."));
      expect(toolItem(chat).name).toBe("exec");
      expect(chat.snapshot().items.filter((item) => item.kind === "notice").map((item) => item.kind === "notice" && item.text)).not.toContain("Nothing is running to steer");
    } finally {
      delete process.env.FAKE_CODEX_TURN_NOTIFY_DELAY_MS;
    }
  });

  it("does not reopen a completed turn when its start notification arrives last", async () => {
    process.env.FAKE_CODEX_TRACE = path.join(home, "frames.jsonl");
    try {
      const { live, chat } = await openChat();
      await chat.send("exec with a completed turn arriving last", "normal");
      await until(() => chat.status === "idle" && answered(chat, "Checked the branch."));
      const completed = readFileSync(process.env.FAKE_CODEX_TRACE, "utf8").split("\n").filter(Boolean).map((line) => JSON.parse(line) as Record<string, unknown>);
      const frame = completed.findLast((item) => item.method === "turn/completed");
      const turnStarted = completed.find((item) => item.method === "turn/started");
      expect(frame && turnStarted).toBeTruthy();
      (live as unknown as { onFrame(frame: unknown): void }).onFrame(turnStarted);
      expect(chat.status).toBe("idle");
      (live as unknown as { onFrame(frame: unknown): void }).onFrame(frame);
      expect(chat.status).toBe("idle");
    } finally {
      delete process.env.FAKE_CODEX_TRACE;
    }
  });

  it("states a result's facts beside its details: a command's exit, a change's diff", async () => {
    const { live, chat } = await openChat();
    const ends: Array<Extract<HarnessEvent, { type: "tool_end" }>> = [];
    live.subscribe((event) => {
      if (event.type === "tool_end") ends.push(event);
    });
    await chat.send("use the tool", "normal");
    await until(() => chat.status === "idle" && answered(chat, "Listed the folder."));
    expect(ends.at(-1)?.facts).toEqual({ exitCode: 0 });
    await chat.send("diff the file", "normal");
    const lastTool = () => chat.snapshot().items.filter((i) => i.kind === "tool").at(-1);
    await until(() => chat.status === "idle" && lastTool()?.name === "apply_patch" && lastTool()?.status === "done");
    expect(ends.at(-1)?.facts?.diff?.added).toBe(2);
  });

  it("turns Codex's command approval into a card and sends the decision back", async () => {
    const { chat } = await openChat();
    await chat.send("ask to run it", "normal");
    await until(() => chat.snapshot().pending.length === 1);
    const card = chat.snapshot().pending[0];
    expect(card).toMatchObject({ kind: "select", title: "Run this command?", options: ["Allow once", "Allow for this session", "Deny"] });
    expect(card?.message).toContain("rm -rf build");
    chat.answer(card?.id as string, { kind: "select", value: "Allow once" });
    await until(() => chat.status === "idle" && toolItem(chat).status === "done");
    expect(recorded("decisions")).toEqual([{ itemId: expect.stringMatching(/^exec-/), decision: "accept" }]);
    expect(toolItem(chat)).toMatchObject({ status: "done", output: "fake output\n" });
  });

  it("sends a denial as cancel, and the call shows as failed", async () => {
    const { chat } = await openChat();
    await chat.send("ask to run it", "normal");
    await until(() => chat.snapshot().pending.length === 1);
    chat.answer(chat.snapshot().pending[0]?.id as string, { kind: "select", value: "Deny" });
    await until(() => chat.status === "idle" && toolItem(chat).status === "error");
    expect(recorded("decisions")).toEqual([{ itemId: expect.stringMatching(/^exec-/), decision: "cancel" }]);
    expect(chat.snapshot().pending).toEqual([]);
  });

  it("turns Codex's file change into the diff the chat folds, one hunk per file", async () => {
    const { chat } = await openChat();
    await chat.send("diff the file", "normal");
    await until(() => chat.status === "idle" && toolItem(chat).status === "done");
    const tool = toolItem(chat);
    expect(tool).toMatchObject({ name: "apply_patch", category: "edit", diffStat: { added: 2, removed: 1 } });
    const lines = tool.diff?.lines ?? [];
    expect(lines.some((line) => line.kind === "del" && line.text === "old")).toBe(true);
    expect(lines.some((line) => line.kind === "add" && line.text === "new")).toBe(true);
    expect(lines.some((line) => line.kind === "add" && line.text === "fresh")).toBe(true);
    expect(lines.some((line) => line.kind === "hunk" && line.text.endsWith("b.txt"))).toBe(true);
  });

  it("asks Codex's question as a card and answers it by question id", async () => {
    const { chat } = await openChat();
    await chat.send("question please", "normal");
    await until(() => chat.snapshot().pending.length === 1);
    const card = chat.snapshot().pending[0];
    expect(card).toMatchObject({ kind: "select", title: "Color", message: "Which color?", options: ["Blue", "Green"], optionDetails: ["Calm", "Fresh"] });
    chat.answer(card?.id as string, { kind: "select", value: "Blue" });
    await until(() => chat.status === "idle" && answered(chat, "Got the answer."));
    expect(recorded("answers")).toEqual([{ q1: { answers: ["Blue"] } }]);
  });

  it("streams a thought before the answer, and an empty thought never makes an empty row", async () => {
    const { chat } = await openChat();
    await chat.send("think about it", "normal");
    await until(() => chat.status === "idle" && answered(chat, "Fake reply: think about it"));
    const assistants = chat.snapshot().items.filter((i) => i.kind === "assistant");
    expect(assistants).toHaveLength(2);
    expect(assistants[0]).toMatchObject({ text: "", thinking: "Checking the workspace." });
    expect(assistants.every((i) => i.kind === "assistant" && (i.text || i.thinking))).toBe(true);
  });

  it("steers into the active turn with its id as the precondition", async () => {
    const { chat, live } = await openChat();
    const queue: string[][] = [];
    const unsubscribe = live.subscribe((event) => {
      if (event.type === "queue") queue.push(event.queue.steering);
    });
    await chat.send("slow reply please", "normal");
    await until(() => chat.snapshot().items.some((i) => i.kind === "assistant" && i.text.length > 0));
    await chat.send("make it shorter", "steer");
    await until(() => recorded("steers").length === 1);
    const steer = recorded("steers")[0] as { turnId: string; text: string };
    expect(steer.text).toBe("make it shorter");
    expect(steer.turnId).toMatch(/^[0-9a-f-]{36}$/);
    const turnStarted = chat.snapshot().items.find((i) => i.kind === "user" && i.text === "slow reply please");
    expect(turnStarted).toBeDefined();
    await until(() => chat.status === "idle");
    expect(chat.snapshot().items.filter((i) => i.kind === "user").map((i) => i.kind === "user" && i.text)).toEqual(["slow reply please", "make it shorter"]);
    expect(chat.snapshot().items.find((i) => i.kind === "user" && i.text === "make it shorter")).toMatchObject({ interjected: true });
    expect(queue).toEqual([["make it shorter"], []]);
    unsubscribe();
  });

  it("queues a follow-up in Codex's own queue and runs it as the next turn", async () => {
    const { chat } = await openChat();
    await chat.send("slow reply please", "normal");
    await until(() => chat.snapshot().items.some((i) => i.kind === "assistant" && i.text.length > 0));
    await chat.send("queued please", "followUp");
    await until(() => chat.snapshot().queue.followUp.length === 1);
    expect(chat.snapshot().queue.followUp).toEqual(["queued please"]);
    await until(() => chat.status === "idle" && answered(chat, "Fake reply: queued please"), 12000);
    expect(recorded("prompts")).toEqual(["slow reply please", "queued please"]);
    expect(chat.snapshot().queue.followUp).toEqual([]);
  });

  it("replaces the queue by deleting Codex's submissions and adding the new ones", async () => {
    const { chat } = await openChat();
    await chat.send("slow reply please", "normal");
    await until(() => chat.snapshot().items.some((i) => i.kind === "assistant" && i.text.length > 0));
    await chat.send("first queued", "followUp");
    await until(() => chat.snapshot().queue.followUp.length === 1);
    await chat.replaceQueue({ steering: [], followUp: ["replacement"] });
    await until(() => calls("thread/queue/delete").length === 1 && calls("thread/queue/add").length === 2);
    expect(chat.snapshot().queue.followUp).toEqual(["replacement"]);
    await chat.abort();
  });

  it("stops a slow run with turn/interrupt", async () => {
    const { chat } = await openChat();
    await chat.send("slow reply please", "normal");
    await until(() => chat.snapshot().items.some((i) => i.kind === "assistant" && i.text.length > 0));
    await chat.abort();
    await until(() => chat.status === "idle");
    expect(calls("turn/interrupt")).toHaveLength(1);
    expect(chat.snapshot().items.some((i) => i.kind === "notice" && i.text === "Run stopped")).toBe(true);
  });

  it("reports a turn Codex failed, and still settles", async () => {
    const { chat } = await openChat();
    await chat.send("fail now", "normal");
    await until(() => chat.status === "idle" && chat.snapshot().items.some((i) => i.kind === "notice"));
    expect(chat.snapshot().items.find((i) => i.kind === "notice")).toMatchObject({ level: "error", text: "the fake model refused" });
    expect(recorded("prompts")).toEqual(["fail now"]);
  });

  it("changes model, effort, and permission mode through the thread's settings", async () => {
    const { chat } = await openChat();
    await chat.setConfig({ model: "fake-max" });
    expect(chat.snapshot().config.model).toBe("fake-max");
    await chat.setConfig({ thinkingLevel: "low" });
    expect(chat.snapshot().config.thinkingLevel).toBe("low");
    // A level the model does not list never reaches the wire.
    await expect(chat.setConfig({ thinkingLevel: "high" })).rejects.toMatchObject({ status: 422, code: "config_rejected" });
    await chat.setConfig({ permissionMode: "read-only" });
    expect(chat.snapshot().config.permissionMode).toBe("read-only");
    const settings = calls("thread/settings/update").map((c) => c.params);
    expect(settings[0]).toMatchObject({ model: "fake-max" });
    expect(settings.at(-1)).toMatchObject({ approvalPolicy: "on-request", sandboxPolicy: { type: "readOnly", networkAccess: false } });
  });

  it("maps Full access onto approval never and the danger-full-access sandbox", async () => {
    const { chat } = await openChat();
    expect(chat.snapshot().config.permissionModes?.find((m) => m.id === "full-access")).toMatchObject({ label: "Full access", caution: true });
    await chat.setConfig({ permissionMode: "full-access" });
    expect(chat.snapshot().config.permissionMode).toBe("full-access");
    // Codex's equivalent of --dangerously-bypass-approvals-and-sandbox, through the app-server's own settings.
    expect(calls("thread/settings/update").at(-1)?.params).toMatchObject({ approvalPolicy: "never", sandboxPolicy: { type: "dangerFullAccess" } });
  });

  it("renames the thread on Codex's own name, and shows the title it announces", async () => {
    const { chat } = await openChat();
    await chat.rename("a better name");
    await until(() => chat.snapshot().title === "a better name");
    expect(calls("thread/name/set")[0]?.params).toMatchObject({ name: "a better name" });
    expect((await adapter.listSessions(project))[0]?.title).toBe("a better name");
  });

  it("compacts through Codex and says so when the compaction lands", async () => {
    const { chat } = await openChat();
    await chat.send("hello", "normal");
    await until(() => chat.status === "idle");
    await chat.compact();
    expect(calls("thread/compact/start")).toHaveLength(1);
    expect(chat.snapshot().items.some((i) => i.kind === "notice" && i.text === "Compacted conversation")).toBe(true);
  });

  it("forks through Codex at the chosen turn", async () => {
    const { chat, live } = await openChat();
    await chat.send("first", "normal");
    await until(() => chat.status === "idle");
    await chat.send("second", "normal");
    await until(() => chat.status === "idle" && answered(chat, "Fake reply: second"));
    const nativeId = live.nativeId as string;
    const { nativeId: forkId } = await adapter.forkSession({ cwd: project, nativeId, throughTurns: 1 });
    expect(forkId).not.toBe(nativeId);
    const forked = calls("thread/fork")[0]?.params as { threadId: string; lastTurnId?: string };
    expect(forked.threadId).toBe(nativeId);
    expect(forked.lastTurnId).toMatch(/^[0-9a-f-]{36}$/);
    expect((await adapter.listSessions(project)).map((s) => s.nativeId)).toEqual(expect.arrayContaining([nativeId, forkId]));
  });

  it("resumes the same session in one child, and the file's transcript is the same conversation", async () => {
    const { chat, live } = await openChat();
    await chat.send("hello there", "normal");
    await until(() => chat.status === "idle" && answered(chat, "Fake reply: hello there"));
    const nativeId = live.nativeId as string;
    const transcript = await adapter.readTranscript({ cwd: project, nativeId });
    expect(transcript?.items.filter((i) => i.kind === "user").map((i) => i.kind === "user" && i.text)).toEqual(["hello there"]);
    expect(transcript?.items.some((i) => i.kind === "assistant" && i.text.includes("Fake reply: hello there"))).toBe(true);
    const usage = await adapter.readUsage({ cwd: project, nativeId });
    expect(usage).toHaveLength(1);
    expect(usage?.[0]).toMatchObject({ model: "fake-1", input: 400, cachedInput: 600, cacheWrite: 0, output: 200, cost: null });
    await chat.dispose("done");

    const { chat: resumed, live: again } = await openChat(nativeId);
    expect(again.nativeId).toBe(nativeId);
    // The chat's own child and the adapter's metadata child.
    expect(liveCodexChildren()).toBe(2);
    expect(calls("thread/resume")[0]?.params).toMatchObject({ threadId: nativeId });
    expect(resumed.snapshot().items.filter((i) => i.kind === "user").map((i) => i.kind === "user" && i.text)).toEqual(["hello there"]);
    expect((await again.history()).filter((i) => i.kind === "user").map((i) => i.kind === "user" && i.text)).toEqual(["hello there"]);
    await resumed.send("and again", "normal");
    await until(() => resumed.status === "idle" && answered(resumed, "Fake reply: and again"));
    expect((await again.history()).filter((i) => i.kind === "user")).toHaveLength(2);
  });

  it("releases a disposed thread before its child closes, and resumes it again", async () => {
    const first = await openChat();
    const nativeId = first.live.nativeId as string;
    await first.chat.dispose("done");
    // The app-server is told the thread is no longer ours while the child is still alive, so the
    // CLI does not leave the session claimed by a process awui closed.
    expect(calls("thread/unsubscribe")).toEqual([{ method: "thread/unsubscribe", params: { threadId: nativeId } }]);
    // And a fresh child resumes the same thread; it does not start a new one in its place.
    const { live: again } = await openChat(nativeId);
    expect(again.nativeId).toBe(nativeId);
    expect(calls("thread/resume").at(-1)?.params).toMatchObject({ threadId: nativeId });
    expect(calls("thread/start")).toHaveLength(1);
  });

  it("switches a resumed session off a model this account cannot run", async () => {
    const { chat, live } = await openChat();
    await chat.send("first", "normal");
    await until(() => chat.status === "idle");
    const nativeId = live.nativeId as string;
    await chat.dispose("done");
    // A session written under a paid login (or another TUI's config), as Codex stores it.
    const file = path.join(codexHome, "threads", `${nativeId}.json`);
    const thread = JSON.parse(readFileSync(file, "utf8")) as Record<string, unknown>;
    thread.model = "ghost-model";
    writeFileSync(file, JSON.stringify(thread));

    const { chat: resumed } = await openChat(nativeId);
    expect(resumed.snapshot().config.model).toBe("fake-1");
    await until(() => calls("thread/settings/update").some((c) => c.params.model === "fake-1"));
    await resumed.send("after the switch", "normal");
    await until(() => resumed.status === "idle" && answered(resumed, "Fake reply: after the switch"));
  });

  it("dates a thread by its turns, not by the settings a resume records", () => {
    expect(updatedAtOf({ createdAt: 10, updatedAt: 900, recencyAt: 20 })?.getTime()).toBe(20_000);
    expect(updatedAtOf({ createdAt: 10, updatedAt: 900, recencyAt: null })?.getTime()).toBe(900_000);
    expect(updatedAtOf({ createdAt: 10 })?.getTime()).toBe(10_000);
    expect(updatedAtOf({})).toBeNull();
  });

  it("lists a project's sessions, recent ones, and a resume command", async () => {
    const { chat, live } = await openChat();
    await chat.send("list me", "normal");
    await until(() => chat.status === "idle" && answered(chat, "Fake reply: list me"));
    const nativeId = live.nativeId as string;
    expect((await adapter.listSessions(project)).map((s) => s.nativeId)).toEqual([nativeId]);
    expect((await adapter.listRecentSessions(10)).map((s) => [s.nativeId, s.cwd])).toEqual([[nativeId, project]]);
    expect(await adapter.resumeCommand({ cwd: project, nativeId })).toEqual(["codex", "resume", nativeId]);
    expect(await adapter.resumeCommand({ cwd: project, nativeId: "../../etc/passwd" })).toBeNull();
    expect(await adapter.resumeCommand({ cwd: project, nativeId: "00000000-0000-4000-8000-000000000000" })).toBeNull();
  });

  it("leaves out a session whose rollout belongs to another project", async () => {
    const other = path.join(home, "other");
    mkdirSync(other);
    const elsewhere = await adapter.openChat({ cwd: other });
    await elsewhere.dispose();
    expect(await adapter.listSessions(project)).toEqual([]);
  });

  it("reports the plan's windows from account/rateLimits/read", async () => {
    const [account] = await adapter.usageLimits();
    expect(account).toMatchObject({ id: "codex", source: "Codex", provider: "OpenAI", plan: "plus", limited: false, windows: [{ label: "5 hours", used: 0.12 }] });
    expect(account?.windows[0]?.resetsAt).toBeGreaterThan(Date.now());
  });

  it("sends an image as a data URL with the prompt's text", async () => {
    const { chat } = await openChat();
    await chat.send("look at this", "normal", [{ mimeType: "image/png", data: "aGk=" }]);
    await until(() => chat.status === "idle");
    const sent = calls("turn/start")[0]?.params as { input: Array<{ type: string; url?: string }> };
    expect(sent.input).toEqual([{ type: "image", url: "data:image/png;base64,aGk=" }, { type: "text", text: "look at this", text_elements: [] }]);
    expect(chat.snapshot().items[0]).toMatchObject({ kind: "user", text: "look at this", imageCount: 1 });
  });

  it("shows a command left running after its turn as a job, and one line when it ends", async () => {
    const { chat } = await openChat();
    await chat.send("background please", "normal");
    await until(() => chat.snapshot().items.some((i) => i.kind === "tool" && i.jobs?.[0]?.status === "running" && i.jobs[0].startedAt !== undefined));
    await until(() => chat.status === "idle" && jobNotice(chat.snapshot().items) !== undefined);
    expectEndedJob(chat.snapshot().items, false);
  });

  it("a stop ends the turn's own commands, and leaves the job an earlier turn started", async () => {
    const { chat } = await openChat();
    await chat.send("lingering server", "normal");
    await until(() => chat.status === "idle");
    await chat.send("lingering, hold", "normal");
    const tools = () => chat.snapshot().items.filter((i) => i.kind === "tool");
    await until(() => tools().length === 2);
    await chat.abort();
    await until(() => chat.status === "idle" && recorded("terminated").length > 0);
    expect(recorded("terminated")).toEqual(["4201"]);
    expect(tools().map((t) => [t.status, t.jobs?.[0]?.status])).toEqual([["done", "running"], ["done", undefined]]);
  });

  it("an agent it spawned keeps to its own row, and a stop ends it", async () => {
    const { chat } = await openChat();
    const tools = () => chat.snapshot().items.filter((i) => i.kind === "tool");
    await chat.send("spawn an agent", "normal");
    await until(() => chat.status === "idle");
    expect(tools().map((t) => [t.name, t.subagents?.runs.map((r) => [r.agent, r.status, r.output])])).toEqual([["spawn_agent", [["probe", "done", "AGENT ANSWER"]]]]);
    // The agent's own end did not end the chat's turn, nor its words become the chat's.
    expect(chat.snapshot().items.flatMap((i) => (i.kind === "assistant" ? [i.text] : []))).toEqual(["PARENT ANSWER"]);
    await chat.send("spawn an agent, hold", "normal");
    await until(() => tools()[1]?.subagents?.runs[0]?.activity?.[0] === "npm run agent");
    await chat.abort();
    await until(() => chat.status === "idle" && tools()[1]?.subagents?.runs[0]?.status === "stopped");
    expect(tools()).toHaveLength(2);
  });
});

describe("the metadata child", () => {
  it("is stopped once it has been idle, and a later listing starts it again", async () => {
    const quick = new CodexAdapter({ command: script, home, probeIdleMs: 60, env: { ...process.env, CODEX_HOME: codexHome, FAKE_CODEX_HOME: codexHome, FAKE_CODEX_STATE: state } });
    try {
      await quick.listRecentSessions(5);
      expect(liveCodexChildren()).toBe(1);
      await until(() => liveCodexChildren() === 0, 3000);
      await quick.listRecentSessions(5);
      expect(liveCodexChildren()).toBe(1);
    } finally {
      await quick.shutdown();
    }
  });
});
