#!/usr/bin/env node
// Scripted `pi --mode rpc` for adapter tests. Every record here is taken from the records the
// installed Pi documents (`docs/rpc.md`, `docs/json.md`, `docs/rpc-commands.md`) rather than
// recorded from a live model call: the shapes are the implementation's own, the *answers* are
// this file's.
//
//   "tool"   a bash call, then the answer      "think"  a thought before the text
//   "ask"    a confirm dialog first            "slow"   small chunks a stop can interrupt
//   "fail"   the run ends with an error
// Anything else answers `Echo: <text>`.
//
// Every command and every event written is recorded in $FAKE_PI_STATE, so a test can read what
// went out on the wire.
import { appendFileSync, existsSync, mkdirSync, writeFileSync } from "node:fs";
import readline from "node:readline";

const argv = process.argv.slice(2);
const statePath = process.env.FAKE_PI_STATE;

/** One record on stdout: the protocol is strict JSONL, one object per line. */
const out = (record) => process.stdout.write(`${JSON.stringify(record)}\n`);
const record = (key, value) => {
  if (!statePath) return;
  appendFileSync(statePath, `${JSON.stringify({ [key]: value })}\n`);
};

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
let sessionId = process.env.FAKE_PI_SESSION ?? "pi-session-1";
let nextToolCall = 0;
// The RPC dialog ids this child is waiting on, and whether a stop has ended the run.
const pendingUi = new Map();
let aborted = false;
let running = false;
let releaseTurn;
let activeRun;
const steering = [];

function queueSteer(command) {
  steering.push(command);
  showSteering();
}

function showSteering() {
  out({ type: "queue_update", steering: steering.map((command) => command.message), followUp: [] });
}

function usage() {
  return { input: 10, output: 5, cacheRead: 0, cacheWrite: 0, totalTokens: 15, cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 } };
}

/** The tool lifecycle and its result, in the shapes `json.md` documents. */
async function bashCall(command) {
  const toolCallId = `call_${++nextToolCall}`;
  const args = { command };
  out({ type: "tool_execution_start", toolCallId, toolName: "bash", args });
  await sleep(2);
  out({ type: "tool_execution_update", toolCallId, toolName: "bash", args, partialResult: { content: [{ type: "text", text: "partial" }] } });
  await sleep(2);
  const result = { content: [{ type: "text", text: "file.txt" }], details: {} };
  out({ type: "tool_execution_end", toolCallId, toolName: "bash", result, isError: false, durationMs: 4 });
  return toolCallId;
}

async function streamText(text, { chunk = text.length, delay = 2 } = {}) {
  let shown = "";
  for (let at = 0; at < text.length; at += chunk) {
    if (aborted) break;
    const delta = text.slice(at, at + chunk);
    out({
      type: "message_update",
      usage: usage(),
      assistantMessageEvent: { type: "text_delta", contentIndex: 0, delta },
    });
    shown += delta;
    await sleep(delay);
  }
  out({
    type: "message_end",
    message: { role: "assistant", content: [{ type: "text", text: shown }], usage: usage(), ...(aborted ? { stopReason: "aborted" } : {}) },
  });
  return shown;
}

// Pi keeps one JSONL session per conversation in its agent dir's per-project bucket.
let rememberParent = null;
let rememberAt = 0;
function remember(role, text) {
  const agent = process.env.PI_CODING_AGENT_DIR ?? (process.env.HOME ? `${process.env.HOME}/.pi/agent` : "");
  // An adapter test with no agent folder configured runs the wire without a session store.
  if (!agent) return;
  const cwd = process.cwd();
  const key = `--${cwd.replace(/^[/\\]/, "").replace(/[^A-Za-z0-9]/g, "-")}--`;
  const dir = `${agent}/sessions/${key}`;
  mkdirSync(dir, { recursive: true });
  const file = `${dir}/2026-12-13T00-00-00-000Z_${sessionId}.jsonl`;
  const now = new Date().toISOString();
  if (!existsSync(file)) writeFileSync(file, `${JSON.stringify({ type: "session", version: 3, id: sessionId, timestamp: now, cwd })}\n`);
  const id = `entry-${++rememberAt}`;
  const message = role === "user"
    ? { role, content: [{ type: "text", text }], timestamp: Date.now() }
    : { role, content: [{ type: "text", text }], api: "fake", provider: "fake", model: "m1", usage: usage(), stopReason: "stop", timestamp: Date.now() };
  appendFileSync(file, `${JSON.stringify({ type: "message", id, parentId: rememberParent, timestamp: now, message })}\n`);
  rememberParent = id;
}

async function run(text, images = []) {
  // A stop ends this run; the next prompt starts a fresh one.
  aborted = false;
  running = true;
  remember("user", text);
  out({ type: "agent_start" });
  out({ type: "turn_start" });
  out({ type: "message_start", message: { role: "user", content: [{ type: "text", text }, ...images] } });
  if (text === "finish before steer") {
    await new Promise((resolve) => { releaseTurn = resolve; });
  }
  out({ type: "message_start", message: { role: "assistant", content: [] } });
  if (text.includes("think")) {
    out({
      type: "message_update",
      usage: usage(),
      assistantMessageEvent: { type: "thinking_delta", contentIndex: 0, delta: "thinking it over" },
    });
  }
  if (text.includes("ask")) {
    // Pi's extension_ui_request dialogs: the RPC frame id is the answer's id.
    const uiId = "ask-1";
    const { promise, resolve } = Promise.withResolvers();
    pendingUi.set(uiId, resolve);
    const toolGate = text === "ask during tool";
    if (toolGate) out({ type: "tool_execution_start", toolCallId: "held", toolName: "bash", args: { command: "ls" } });
    out({ type: "extension_ui_request", id: uiId, method: "select", title: "Allow tool: bash", options: ["Approve", "Deny"] });
    const answer = await promise;
    pendingUi.delete(uiId);
    record("answers", answer);
    if (toolGate) out({ type: "tool_execution_end", toolCallId: "held", toolName: "bash", result: { content: [{ type: "text", text: "file.txt" }] }, isError: aborted });
  }
  if (!aborted && text.includes("tool") && text !== "ask during tool") await bashCall("ls");
  while (!aborted && steering.length > 0) {
    const { message, images = [] } = steering.shift();
    showSteering();
    remember("user", message);
    out({ type: "message_start", message: { role: "user", content: [{ type: "text", text: message }, ...images] } });
  }
  if (text.includes("fail")) {
    out({ type: "agent_end", messages: [], willRetry: false });
    out({ type: "agent_settled", aborted: false });
    running = false;
    return;
  }
  const answer = text.includes("slow") ? "A slow reply, word by word. ".repeat(4) : `Echo: ${text}`;
  const shown = await streamText(answer, text.includes("slow") ? { chunk: 3, delay: 60 } : {});
  remember("assistant", shown);
  out({ type: "turn_end", message: { role: "assistant", content: [{ type: "text", text: shown }], ...(aborted ? { stopReason: "aborted" } : {}) }, toolResults: [] });
  out({ type: "agent_end", messages: [], willRetry: false });
  out({ type: "agent_settled", aborted });
  running = false;
}

async function finishHeldTurn() {
  if (!releaseTurn) return;
  releaseTurn();
  releaseTurn = undefined;
  await activeRun;
}

const commands = {
  get_state: (id) => ({ id, type: "response", command: "get_state", success: true, data: { sessionId, sessionFile: null, model: { provider: "fake", id: "m1", reasoning: true }, thinkingLevel: "medium", isStreaming: running } }),
  get_available_models: (id) => ({ id, type: "response", command: "get_available_models", success: true, data: { models: [{ provider: "fake", id: "m1", name: "Fake m1", reasoning: true }, { provider: "fake", id: "m2", name: "Fake m2" }] } }),
  get_available_thinking_levels: (id) => ({ id, type: "response", command: "get_available_thinking_levels", success: true, data: { levels: ["low", "medium", "high"] } }),
  get_commands: (id) => ({ id, type: "response", command: "get_commands", success: true, data: { commands: [{ name: "fixture-action", source: "extension" }] } }),
  get_messages: (id) => ({ id, type: "response", command: "get_messages", success: true, data: { messages: [] } }),
  get_entries: (id) => ({ id, type: "response", command: "get_entries", success: true, data: { entries: [] } }),
  get_session_stats: (id) => ({ id, type: "response", command: "get_session_stats", success: true, data: { userMessages: 0, assistantMessages: 0, tokens: { input: 10, cacheRead: 0, cacheWrite: 0, output: 5 }, cost: 0, contextUsage: { tokens: 50_000, contextWindow: 200_000, percent: null } } }),
  // Pi's own queue frames: steering for this run, follow-ups for the next.
  steer: async (id, command) => {
    if (command.message === "/fixture-action") {
      return { id, type: "response", command: "steer", success: false, error: 'Extension command "/fixture-action" cannot be queued.' };
    }
    await finishHeldTurn();
    queueSteer(command);
    return { id, type: "response", command: "steer", success: true, data: {} };
  },
  follow_up: (id, command) => {
    out({ type: "queue_update", steering: [], followUp: [String(command.message ?? "")] });
    return { id, type: "response", command: "follow_up", success: true, data: {} };
  },
  clear_queue: (id) => {
    steering.length = 0;
    showSteering();
    return { id, type: "response", command: "clear_queue", success: true, data: {} };
  },
  set_thinking_level: (id) => ({ id, type: "response", command: "set_thinking_level", success: true, data: {} }),
  set_session_name: (id) => ({ id, type: "response", command: "set_session_name", success: true, data: {} }),
  compact: (id) => ({ id, type: "response", command: "compact", success: true, data: {} }),
  prompt: async (id, command) => {
    // An extension's own command runs in place: nothing streams, and no agent run ends.
    if (command.message === "/fixture-action") return { id, type: "response", command: "prompt", success: true, data: { disposition: "handled" } };
    if (command.streamingBehavior === "steer") {
      await finishHeldTurn();
      if (running) {
        queueSteer(command);
        return { id, type: "response", command: "prompt", success: true, data: { disposition: "queued" } };
      }
    }
    // A successful response means the prompt was accepted, queued or handled — not that the
    // model finished; the events follow.
    activeRun = run(String(command.message ?? ""), command.images);
    return { id, type: "response", command: "prompt", success: true, data: { disposition: "started" } };
  },
  abort: (id) => {
    aborted = true;
    for (const [uiId, resolve] of pendingUi) {
      pendingUi.delete(uiId);
      out({ type: "extension_ui_request", id: `cancel-${uiId}`, method: "cancel", targetId: uiId });
      resolve({ cancelled: true });
    }
    return { id, type: "response", command: "abort", success: true, data: {} };
  },
  set_model: (id, command) => ({ id, type: "response", command: "set_model", success: true, data: { model: command.model ?? null } }),
};

const lines = readline.createInterface({ input: process.stdin });
lines.on("line", async (line) => {
  const trimmed = line.trim();
  if (!trimmed) return;
  let command;
  try {
    command = JSON.parse(trimmed);
  } catch {
    out({ type: "response", command: "parse", success: false, error: "Failed to parse command" });
    return;
  }
  if (command.type === "extension_ui_response") {
    const resolve = pendingUi.get(command.id);
    if (resolve) {
      pendingUi.delete(command.id);
      resolve(command);
    }
    return;
  }
  record("commands", command);
  const handler = commands[command.type];
  if (!handler) {
    out({ id: command.id, type: "response", command: command.type, success: false, error: `Unknown command: ${command.type}` });
    return;
  }
  out(await handler(command.id, command));
});
lines.on("close", () => process.exit(0));
