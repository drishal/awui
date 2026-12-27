#!/usr/bin/env node
// Scripted ACP agent for acp-adapter tests: the JSON-RPC lines a generic
// Agent Client Protocol app speaks on stdio. Every frame here is the shape the
// protocol documents (agentclientprotocol.com: initialization, session setup,
// prompt turn, tool calls) — the same session/update vocabulary Grok's real ACP
// surface sends, which tests/fixtures/fake-grok.mjs records; this file invents
// no fields of its own.
// Prompt text selects behaviour:
//   "tool"    a read call and its result        "diff"  an edit call with diff content
//   "ask"     an execute call needing approval  "think" a thought before the answer
//   "slow"    many small chunks (cancellable)   "fail"  accept the prompt, then error
//   "plan"    a plan update                     "usage" a usage_update
//   "title"   a session_info_update             "commands" available_commands_update
//   "config"  a config_option_update            "unknown" an update kind awui does not know
//   "crash"   exit mid-run                        "manyoptions" a permission card past awui's bounds
//   "subagents" a delegation with a reporting child "childerror" a child that fails
//   "duplicaterequest" one permission request written twice   "weirdoptions" odd option shapes
//   "hugeframe" one stdout line past the bound
// Every prompt, session handshake, config value, auth method, permission answer,
// $FAKE_ACP_DIE_ON_INIT prints that text on stderr and exits 7 at `initialize`: an agent that
// says something on stderr and dies, which a failure message must not repeat.
// $FAKE_ACP_AUTH_REQUIRED: session/new answers with the documented
// authentication-required JSON-RPC error instead of starting a session.
// and cancel is recorded in $FAKE_ACP_STATE so a test can see what went out.
// $FAKE_ACP_NO_LIST drops sessionCapabilities.list (an agent with no session history surface);
// $FAKE_ACP_LIST_FAILS_AT makes session/list fail from that offset on (a later page that never comes);
// session/list answers from the "sessions" array in $FAKE_ACP_SESSIONS when it is set.
// $FAKE_ACP_RESUME_ONLY advertises sessionCapabilities.resume without loadSession: a resume
// then replays nothing, so a resumed chat shows its one-line seed instead of a transcript.
// `session/set_mode` answers {}; the agent's own switch ("modeswitch" prompt) sends
// current_mode_update. Both land as modeValues in $FAKE_ACP_STATE. "subagents" runs one
// delegation with a child that reports (announcement, running, idle); "childerror" runs one
// whose child reports idle with stopReason "error".
import { randomUUID } from "node:crypto";
import { readFileSync, renameSync, writeFileSync } from "node:fs";

const argv = process.argv.slice(2);
// As a CLI answers it, so discovery finds a version.
if (argv.includes("--version")) {
  console.log("fake-acp 0.9.1");
  process.exit(0);
}

const statePath = process.env.FAKE_ACP_STATE;
const record = (key, value) => {
  if (!statePath) return;
  let state = {};
  try {
    state = JSON.parse(readFileSync(statePath, "utf8"));
  } catch {}
  state[key] = [...(state[key] ?? []), value];
  // Whole or not at all: a test reads this file while the stand-in runs.
  writeFileSync(`${statePath}.${process.pid}.tmp`, JSON.stringify(state));
  renameSync(`${statePath}.${process.pid}.tmp`, statePath);
};

const out = (frame) => process.stdout.write(`${JSON.stringify(frame)}\n`);
const respond = (id, result) => out({ jsonrpc: "2.0", id, result });
const fail = (id, code, message) => out({ jsonrpc: "2.0", id, error: { code, message } });
const notify = (method, params) => out({ jsonrpc: "2.0", method, params });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---- the models and their session options ------------------------------------

const MODELS = [
  { value: "acp-pro", name: "ACP Pro" },
  { value: "acp-lite", name: "ACP Lite" },
];
let currentModel = "acp-pro";
let effort = "medium";

const configOptions = () => [
  // FAKE_ACP_GROUPED: the model option arrives grouped under headers, with a boolean beside it.
  process.env.FAKE_ACP_GROUPED
    ? {
        id: "model",
        name: "Model",
        category: "model",
        type: "select",
        currentValue: currentModel,
        options: [{ group: "g1", name: "Fast", options: MODELS }, { group: "g2", name: "Slow", options: [] }],
      }
    : { id: "model", name: "Model", category: "model", type: "select", currentValue: currentModel, options: MODELS },
  ...(process.env.FAKE_ACP_GROUPED ? [{ id: "verbose", name: "Verbose", category: "other", type: "boolean", currentValue: true }] : []),
  {
    id: "reasoning_effort",
    name: "Reasoning effort",
    category: "thought_level",
    type: "select",
    currentValue: effort,
    options: [
      { value: "low", name: "Low" },
      { value: "medium", name: "Medium" },
      { value: "high", name: "High" },
    ],
  },
];
// The session's modes (ACP SessionModeState): the permission pill's table.
let currentMode = "default";
const sessionModes = () => ({
  currentModeId: currentMode,
  availableModes: [
    { id: "default", name: "Default", description: "Ask before running commands" },
    { id: "yolo", name: "Auto", description: "Run everything without asking" },
  ],
});

// ---- the session -------------------------------------------------------------

let sessionId = null;
let cancelled = false;
let toolSeq = 0;
/** The last session/new (or load) params, so a test can read what awui mounted. */
let mounted = [];


/** Stored sessions `session/list` may return (SessionInfo as the schema documents it). */
const SESSIONS = [
  { sessionId: "sess-one", cwd: "/tmp/proj", title: "First stored session", updatedAt: "2026-11-30T10:00:00Z" },
  { sessionId: "sess-two", cwd: "/tmp/proj", updatedAt: "2026-11-29T09:00:00Z", _meta: { messageCount: 4 } },
  { sessionId: "sess-other", cwd: "/tmp/elsewhere", title: "Another project", updatedAt: "2026-11-28T08:00:00Z" },
];
function send(update) {
  notify("session/update", { sessionId, update });
}

/** A request of the client this script waits on (the permission prompt). */
const asked = new Map();
let askSeq = 500;
function askClient(method, params) {
  const id = askSeq++;
  return new Promise((resolve) => {
    asked.set(id, resolve);
    out({ jsonrpc: "2.0", id, method, params });
  });
}

async function turn(id, text) {
  record("prompts", text);
  if (text.includes("crash")) {
    // Died mid-run: the prompt request never answers, the child's stderr says why.
    process.stderr.write("fake-acp: the provider connection closed\n");
    process.exit(3);
  }
  if (text.includes("fail")) {
    fail(id, -32000, "the model refused");
    return;
  }
  if (text.includes("think")) send({ sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "thinking it over" } });

  if (text.includes("tool")) {
    const toolCallId = `call-${++toolSeq}`;
    send({ sessionUpdate: "tool_call", toolCallId, title: "Read the file", name: "read_file", kind: "read", status: "pending", rawInput: { path: "/tmp/notes.txt" }, locations: [{ path: "/tmp/notes.txt", line: 1 }] });
    send({ sessionUpdate: "tool_call_update", toolCallId, status: "in_progress" });
    send({ sessionUpdate: "tool_call_update", toolCallId, status: "completed", content: [{ type: "content", content: { type: "text", text: "hello from the file" } }] });
  }

  if (text.includes("diff")) {
    const toolCallId = `call-${++toolSeq}`;
    send({ sessionUpdate: "tool_call", toolCallId, title: "Edit the file", name: "edit_file", kind: "edit", status: "pending", rawInput: { path: "/tmp/notes.txt" } });
    send({
      sessionUpdate: "tool_call_update",
      toolCallId,
      status: "completed",
      content: [{ type: "diff", path: "/tmp/notes.txt", oldText: "before\n", newText: "after\n" }],
    });
  }

  // A permission request past awui's bounds: 20 options, 300 characters in a title and in a name.
  if (text.includes("manyoptions")) {
    const toolCallId = `call-${++toolSeq}`;
    const long = (lead) => `${lead} ${"x".repeat(300)}`;
    send({ sessionUpdate: "tool_call", toolCallId, title: long("Pick one"), name: "pick_one", kind: "execute", status: "pending", rawInput: { step: "one" } });
    const answer = await askClient("session/request_permission", {
      sessionId,
      toolCall: { toolCallId, title: long("Pick one") },
      options: Array.from({ length: 20 }, (_, i) => ({ optionId: `option-${i}`, name: long(`Option ${i}`), kind: "allow_once" })),
    });
    record("permissionAnswers", answer?.result ?? answer);
    respond(id, { stopReason: "end_turn" });
    return;
  }

  // A line no ACP message can be: the client must stop reading and fail the request in flight.
  if (text.includes("hugeframe")) {
    process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", method: "session/update", params: { update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "x".repeat(4 * 1024 * 1024 + 1) } } } })}\n}`);
    return;
  }

  if (text.includes("ask")) {
    const toolCallId = `call-${++toolSeq}`;
    send({ sessionUpdate: "tool_call", toolCallId, title: "Run the command", name: "run_command", kind: "execute", status: "pending", rawInput: { command: "rm -rf build" } });
    const answer = await askClient("session/request_permission", {
      sessionId,
      toolCall: { toolCallId },
      options: [
        { optionId: "allow-once", name: "Allow once", kind: "allow_once" },
        { optionId: "reject-once", name: "Reject", kind: "reject_once" },
      ],
    });
    record("permissionAnswers", answer?.result ?? answer);
    const chosen = answer?.result?.outcome?.outcome === "selected" ? answer.result.outcome.optionId : "cancelled";
    const allowed = chosen === "allow-once";
    send({
      sessionUpdate: "tool_call_update",
      toolCallId,
      status: allowed ? "completed" : "failed",
      content: [{ type: "content", content: { type: "text", text: allowed ? "build removed" : "not allowed" } }],
    });
    respond(id, { stopReason: "end_turn" });
    return;
  }

  // The same request id twice: only one card may stand, and each wire id gets
// "duplicaterequest" writes one permission request twice (the same wire id): the host
// answers once and opens one card. "weirdoptions" sends kinds as objects and a numeral id.
  if (text.includes("duplicaterequest")) {
    const toolCallId = `call-${++toolSeq}`;
    send({ sessionUpdate: "tool_call", toolCallId, title: "Run the command", name: "run_command", kind: "execute", status: "pending", rawInput: { command: "rm -rf build" } });
    const params = {
      sessionId,
      toolCall: { toolCallId },
      options: [
        { optionId: "allow-once", name: "Allow once", kind: "allow_once" },
        { optionId: "reject-once", name: "Reject", kind: "reject_once" },
      ],
    };
    // A retransmission: the very same wire id written twice, as a nervous client
    // may see from a.restart agent. The host must answer it once, not open a second card.
    const wireId = ++askSeq;
    const frame = { jsonrpc: "2.0", id: wireId, method: "session/request_permission", params };
    const promise = new Promise((resolve) => asked.set(wireId, resolve));
    out(frame);
    out(frame);
    const a = await promise;
    record("permissionAnswers", { first: a?.result ?? a, second: "(none: the repeat never answers separately)" });
    respond(id, { stopReason: "end_turn" });
    return;
  }
  // Options the client does not know: kinds as objects, an option without a name,
  // and an option whose optionId is a number (recorded shapes, not invented ones).
  if (text.includes("weirdoptions")) {
    const toolCallId = `call-${++toolSeq}`;
    send({ sessionUpdate: "tool_call", toolCallId, title: "Weird", name: "run_command", kind: "execute", status: "pending", rawInput: {} });
    const answer = await askClient("session/request_permission", {
      sessionId,
      toolCall: { toolCallId },
      options: [
        { optionId: 42, kind: { kind: "allow_once" } },
        { optionId: "reject-obj", name: "Reject", kind: { kind: "reject_once" } },
      ],
    });
    record("permissionAnswers", answer?.result ?? answer);
    respond(id, { stopReason: "end_turn" });
    return;
  }

  if (text.includes("plan")) {
    send({
      sessionUpdate: "plan",
      entries: [
        { content: "Read the project", priority: "high", status: "completed" },
        { content: "Change one file", priority: "medium", status: "pending" },
      ],
    });
  }

  if (text.includes("usage")) send({ sessionUpdate: "usage_update", used: 12000, size: 200000, cost: { amount: 0.02, currency: "USD" } });
  if (text.includes("title")) send({ sessionUpdate: "session_info_update", title: "A named session" });
  if (text.includes("commands")) {
    send({ sessionUpdate: "available_commands_update", availableCommands: [{ name: "/review", description: "Review the diff", input: { hint: "[path]" } }] });
  }
  if (text.includes("config")) {
    currentModel = "acp-lite";
    send({ sessionUpdate: "config_option_update", configOptions: configOptions() });
  }
  if (text.includes("unknown")) send({ sessionUpdate: "auto_approved", toolCallId: "none" });
  if (text.includes("modeswitch")) {
    currentMode = "yolo";
    send({ sessionUpdate: "current_mode_update", currentModeId: "yolo" });
  }
  // A delegation: the parent's `task` call, then child reports keyed by the child's
  // session id — the announcement, its running state, and its end (spec: subagents).
  if (text.includes("subagents")) {
    const toolCallId = `call-${++toolSeq}`;
    send({ sessionUpdate: "tool_call", toolCallId, title: "Delegate", name: "task", kind: "other", status: "pending", rawInput: { description: "Scout the tests" } });
    const child = `sess-child-${toolSeq}`;
    send({ sessionUpdate: "subagent_update", sessionId: child, title: "Scout", description: "Investigates the failing tests." });
    send({ sessionUpdate: "subagent_update", sessionId: child, state: { state: "running" } });
    // The child's own traffic rides the child's sessionId in the frame's params.
    notify("session/update", { sessionId: child, update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "child here" } } });
    send({ sessionUpdate: "subagent_update", sessionId: child, state: { state: "idle", stopReason: "end_turn" } });
    send({ sessionUpdate: "tool_call_update", toolCallId, status: "completed", content: [{ type: "content", content: { type: "text", text: "child finished" } }] });
  }

  // A child that fails: its only report is idle with stopReason "error" and an error object.
  if (text.includes("childerror")) {
    const toolCallId = `call-${++toolSeq}`;
    send({ sessionUpdate: "tool_call", toolCallId, title: "Delegate", name: "task", kind: "other", status: "pending", rawInput: { description: "Break the build" } });
    const child = `sess-child-${toolSeq}`;
    send({ sessionUpdate: "subagent_update", sessionId: child, title: "Breaker", description: "Will fail." });
    send({ sessionUpdate: "subagent_update", sessionId: child, state: { state: "idle", stopReason: "error", error: { code: -32000, message: "the child refused" } } });
    send({ sessionUpdate: "tool_call_update", toolCallId, status: "completed", content: [{ type: "content", content: { type: "text", text: "delegation done" } }] });
  }

  if (text.includes("slow")) {
    for (const char of `acp says ${text}`) {
      if (cancelled) break;
      await sleep(5);
      send({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: char } });
    }
    respond(id, { stopReason: cancelled ? "cancelled" : "end_turn" });
    return;
  }

  send({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "acp says ok" } });
  respond(id, { stopReason: "end_turn" });
}

// ---- frames ------------------------------------------------------------------

let buffer = "";
process.stdin.on("data", (chunk) => {
  buffer += chunk.toString("utf8");
  let at;
  while ((at = buffer.indexOf("\n")) >= 0) {
    const line = buffer.slice(0, at);
    buffer = buffer.slice(at + 1);
    if (!line.trim()) continue;
    let frame;
    try {
      frame = JSON.parse(line);
    } catch {
      continue;
    }
    void handle(frame);
  }
});

async function handle(frame) {
  const method = frame.method;
  // A response to a request this script made (the permission answer).
  if (method === undefined) {
    const resolve = asked.get(frame.id);
    if (resolve) {
      asked.delete(frame.id);
      resolve(frame);
    }
    return;
  }
  if (method === "initialize") {
    record("initialize", { clientCapabilities: frame.params?.clientCapabilities ?? null, clientInfo: frame.params?.clientInfo ?? null });
    // FAKE_ACP_DIE_ON_INIT: an agent that says something on stderr and dies before it answers.
    if (process.env.FAKE_ACP_DIE_ON_INIT) {
      process.stderr.write(`fake-acp: ${process.env.FAKE_ACP_DIE_ON_INIT}\n`);
      process.exit(7);
    }
    respond(frame.id, {
      // FAKE_ACP_NO_LOAD: a build that advertises neither loadSession nor resume (an app with no session history surface).
      agentCapabilities: process.env.FAKE_ACP_NO_LOAD
        ? { promptCapabilities: {} }
        : process.env.FAKE_ACP_RESUME_ONLY
          // FAKE_ACP_RESUME_ONLY: resumption without a replay (sessionCapabilities.resume only).
          ? { promptCapabilities: { image: true }, sessionCapabilities: { resume: {} } }
          : {
              loadSession: true,
              promptCapabilities: { image: true, embeddedContext: false },
              mcpCapabilities: { http: true, sse: false },
              // Object form, as the spec's SessionListCapabilities shows: an object means listing works.
              sessionCapabilities: process.env.FAKE_ACP_NO_LIST ? {} : { list: {} },
            },
      agentInfo: { name: "fake-acp", title: "Fake ACP", version: "0.9.1" },
      authMethods: [
        { id: "agent-login", name: "Sign in with the agent", description: "Runs the agent's own login" },
        { id: "api-key", name: "API key" },
      ],
    });
    return;
  }
  if (method === "authenticate") {
    record("authenticate", frame.params ?? null);
    respond(frame.id, {});
    return;
  }
  if (method === "session/new" || method === "session/load" || method === "session/resume") {
    if (process.env.FAKE_ACP_AUTH_REQUIRED && method === "session/new") {
      // ACP's documented auth-required error: readiness must distinguish this
      // from an agent that cannot initialize at all. No session ID is issued.
      fail(frame.id, -32000, "Authentication required");
      return;
    }
    sessionId = method === "session/new" ? `sess-${randomUUID()}` : String(frame.params?.sessionId ?? "");
    mounted = frame.params?.mcpServers ?? [];
    record("mcpServers", { method, servers: mounted });
    if (method === "session/load") {
      // The replay, before the response: the conversation as it was.
      send({ sessionUpdate: "user_message_chunk", content: { type: "text", text: "first question" } });
      send({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "first answer" } });
    }
    respond(frame.id, { sessionId, configOptions: configOptions(), modes: sessionModes() });
    return;
  }
  if (method === "session/set_mode") {
    currentMode = String(frame.params?.modeId ?? "default");
    record("modeValues", { modeId: currentMode });
    respond(frame.id, {});
    return;
  }
  if (method === "session/set_config_option") {
    const { configId, value } = frame.params ?? {};
    record("configValues", { configId, value });
    if (configId === "model") currentModel = String(value);
    if (configId === "reasoning_effort") effort = String(value);
    respond(frame.id, { configOptions: configOptions() });
    return;
  }
  if (method === "session/cancel") {
    cancelled = true;
    record("cancels", frame.params ?? null);
    return;
  }
  if (method === "session/prompt") {
    record("promptBlocks", (frame.params?.prompt ?? []).slice(0, 12));
    cancelled = false;
    const text = (frame.params?.prompt ?? []).map((block) => block?.text ?? "").join(" ");
    await turn(frame.id, text);
    return;
  }
  if (method === "session/list") {
    // The schema's ListSessionsRequest: both params optional, cwd an absolute-path filter.
    const list = process.env.FAKE_ACP_SESSIONS ? JSON.parse(process.env.FAKE_ACP_SESSIONS).sessions : SESSIONS;
    const cwd = typeof frame.params?.cwd === "string" ? frame.params.cwd : null;
    const offset = typeof frame.params?.cursor === "string" ? Number(frame.params.cursor) || 0 : 0;
    if (process.env.FAKE_ACP_LIST_FAILS_AT && offset >= Number(process.env.FAKE_ACP_LIST_FAILS_AT)) return fail(frame.id, -32603, "the session store went away");
    const matching = list.filter((s) => !cwd || s.cwd === cwd);
    // One per page, so a test exercises the cursor without a taller list.
    const page = matching.slice(offset, offset + 1);
    const nextAt = offset + page.length;
    record("sessionList", { cwd, cursor: frame.params?.cursor ?? null, found: matching.length });
    respond(frame.id, { sessions: page, ...(nextAt < matching.length ? { nextCursor: String(nextAt) } : {}) });
    return;
  }
  if (frame.id !== undefined) fail(frame.id, -32601, `fake-acp does not implement ${method}`);
}
