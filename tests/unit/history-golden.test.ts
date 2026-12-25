// A reopened chat is read from the harness's own record, by this server and by its Rust port, and the two must show the
// same rows. Each case is one stored session in the shape the harness writes it, with the shapes that have gone wrong:
// a call without a result, a failed call, output past the bound, a picture, an edit, the harness's own hidden messages, a
// stop, a compaction. The answers are kept in tests/fixtures/history/<harness>.json (rewrite them with AWUI_GOLDEN=write
// after a deliberate change); awui-harness's history_golden.rs reads the same files and must give the same rows.
import { describe, expect, it } from "vitest";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { historyToItems } from "../../src/server/harness/agent-events.js";
import { earlierMessages, parseEntries, transcriptMessages } from "../../src/server/harness/claude-sessions.js";
import { itemsToChatItems, parseRollout, rolloutItems } from "../../src/server/harness/codex-transcript.js";
import { eventsFromText, itemsFromEvents } from "../../src/server/harness/dsh-transcript.js";
import { foldsFromJsonl, itemsFromFolds } from "../../src/server/harness/grok-transcript.js";
import { transcriptOf } from "../../src/server/harness/opencode-messages.js";
import { branchMessages, earlierMessagesOfEntries } from "../../src/server/harness/session-files.js";

const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const LONG = Array.from({ length: 1500 }, (_, i) => `line ${i} of a long log`).join("\n");
const DIFF = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n-old\n+new\n same\n";
const jsonl = (rows: unknown[]) => rows.map((row) => JSON.stringify(row)).join("\n");
const iso = (n: number) => new Date(Date.UTC(2026, 9, 1, 12, 0, n)).toISOString();
const text = (value: string) => ({ type: "text", text: value });

function pi(): string {
  let n = 0;
  let parent: string | null = null;
  const entry = (fields: object) => {
    const row = { id: `e${++n}`, parentId: parent, timestamp: iso(n), ...fields };
    parent = row.id;
    return row;
  };
  const said = (message: object) => entry({ type: "message", message: { timestamp: Date.parse(iso(n + 1)), ...message } });
  const usage = { input: 10, output: 5, cacheRead: 3, cacheWrite: 0, totalTokens: 18, cost: { total: 0.01 } };
  const answer = (content: unknown[], extra: object = {}) => said({ role: "assistant", content, provider: "p", model: "m", usage, stopReason: "toolUse", ...extra });
  const result = (id: string, name: string, content: unknown[], extra: object = {}) => said({ role: "toolResult", toolCallId: id, toolName: name, content, isError: false, ...extra });
  return jsonl([
    { type: "session", version: 3, id: "s", timestamp: iso(0), cwd: "/work" },
    said({ role: "user", content: [text("fix it"), { type: "image", data: PNG, mimeType: "image/png" }] }),
    answer([{ type: "thinking", thinking: "look first" }, text("Looking."), { type: "toolCall", id: "c1", name: "bash", arguments: { command: "npm test", timeout: 30 } }, { type: "toolCall", id: "c2", name: "edit", arguments: { path: "a.txt", edits: [{ oldText: "old", newText: "new" }] } }]),
    result("c1", "bash", [text(LONG)], { isError: true, details: { exitCode: 1 } }),
    result("c2", "edit", [text("Edited a.txt")], { details: { diff: "-1 old\n+1 new\n 2 same" } }),
    entry({ type: "custom_message", customType: "hidden-note", content: "the model reads this", display: false }),
    entry({ type: "custom_message", customType: "note", content: "# A title\nand its text", display: true }),
    entry({ type: "model_change", provider: "p", modelId: "m2" }),
    answer([{ type: "toolCall", id: "c3", name: "mcp__files__list", arguments: { dir: "." } }]),
    said({ role: "user", content: "never mind" }),
    answer([text("Stopping.")], { stopReason: "aborted", errorMessage: "Request was aborted" }),
    entry({ type: "branch_summary", summary: "what the other branch tried", fromId: "e2" }),
    said({ role: "user", content: "once more" }),
    answer([text("Done, 5 × 3.")], { stopReason: "stop" }),
  ]);
}

function claude(): string {
  let n = 0;
  let parent: string | null = null;
  const entry = (fields: object) => {
    const row = { uuid: `u${++n}`, parentUuid: parent, sessionId: "s", cwd: "/work", isSidechain: false, timestamp: iso(n), ...fields };
    parent = row.uuid;
    return row;
  };
  const user = (content: unknown, extra: object = {}) => entry({ type: "user", message: { role: "user", content }, ...extra });
  const answer = (id: string, block: object) => entry({ type: "assistant", message: { id, model: "claude-opus-5-5", role: "assistant", content: [block], usage: { input_tokens: 5, output_tokens: 9 } } });
  const result = (id: string, content: unknown, extra: object = {}, is_error = false) => user([{ type: "tool_result", tool_use_id: id, content, is_error }], extra);
  return jsonl([
    user([{ type: "image", source: { type: "base64", media_type: "image/png", data: PNG } }, text("fix it")]),
    user("<system-reminder>be nice</system-reminder>", { isMeta: true }),
    answer("m1", { type: "thinking", thinking: "look first" }),
    answer("m1", { type: "thinking", thinking: "then run" }),
    answer("m1", text("Looking.")),
    answer("m1", text("Twice.")),
    answer("m1", { type: "tool_use", id: "t1", name: "Bash", input: { command: "npm test", description: "Run the tests" } }),
    result("t1", `Exit code 1\n${LONG}`, {}, true),
    answer("m2", { type: "tool_use", id: "t2", name: "Edit", input: { file_path: "/work/a.txt", old_string: "old", new_string: "new" } }),
    result("t2", "The file /work/a.txt has been updated.", { toolUseResult: { filePath: "/work/a.txt", structuredPatch: [{ oldStart: 1, oldLines: 2, newStart: 1, newLines: 2, lines: ["-old", "+new", " same"] }] } }),
    answer("m3", { type: "tool_use", id: "t3", name: "TodoWrite", input: { todos: [{ content: "Ship", status: "pending", activeForm: "Shipping" }] } }),
    result("t3", "Todos have been modified successfully."),
    entry({ type: "attachment", attachment: { type: "queued_command", prompt: "also the docs", source_uuid: "q1" } }),
    answer("m4", { type: "tool_use", id: "t4", name: "mcp__files__list", input: { dir: "." } }),
    user([text("[Request interrupted by user]")]),
    user("<command-name>/review</command-name>\n<command-message>review</command-message>\n<command-args>auth</command-args>"),
    user("<local-command-stdout>Reviewed 3 files</local-command-stdout>"),
    answer("m5", text("Done, 5 × 3.")),
  ]);
}

function codex(): string {
  let n = 0;
  const line = (type: string, payload: object) => ({ timestamp: iso(++n), type, payload });
  const item = (payload: object) => line("response_item", payload);
  return jsonl([
    line("session_meta", { id: "s", cwd: "/work", timestamp: iso(0), cli_version: "0.167.0" }),
    line("turn_context", { cwd: "/work", model: "gpt-6.3" }),
    item({ type: "message", role: "user", content: [{ type: "input_text", text: "<environment_context>\n  cwd: /work\n</environment_context>" }] }),
    line("event_msg", { type: "user_message", message: "fix it", images: [`data:image/png;base64,${PNG}`] }),
    item({ type: "reasoning", summary: ["Look first."], content: [] }),
    item({ type: "message", role: "assistant", content: [{ type: "output_text", text: "Looking." }], phase: "commentary" }),
    item({ type: "function_call", name: "exec_command", call_id: "c1", arguments: JSON.stringify({ cmd: "npm test", yield_time_ms: 1000 }) }),
    item({ type: "function_call_output", call_id: "c1", output: `Chunk ID: 1\nWall time: 1.0 seconds\nProcess exited with code 1\nOutput:\n${LONG}` }),
    item({ type: "custom_tool_call", name: "apply_patch", call_id: "c2", input: "*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** End Patch" }),
    item({ type: "custom_tool_call_output", call_id: "c2", output: "Success" }),
    item({ type: "function_call", name: "exec_command", call_id: "c3", arguments: JSON.stringify({ cmd: "sleep 9" }) }),
    line("event_msg", { type: "turn_aborted", reason: "interrupted" }),
    line("event_msg", { type: "user_message", message: "once more" }),
    line("event_msg", { type: "context_compacted" }),
    item({ type: "message", role: "assistant", content: [{ type: "output_text", text: "Done, 5 × 3." }], phase: "final_answer" }),
  ]);
}

function grok(): string {
  let n = 0;
  const line = (update: object) => ({ timestamp: 1797939860 + ++n, method: "session/update", params: { update } });
  const call = (id: string, name: string, rawInput: object) => line({ sessionUpdate: "tool_call", toolCallId: id, title: name, rawInput, _meta: { "x.ai/tool": { name } } });
  const done = (id: string, status: string, content: unknown[]) => line({ sessionUpdate: "tool_call_update", toolCallId: id, status, content });
  const child = "11111111-1111-4111-8111-111111111111";
  return jsonl([
    line({ sessionUpdate: "user_message_chunk", content: text("fix it") }),
    line({ sessionUpdate: "agent_thought_chunk", content: text("look first") }),
    line({ sessionUpdate: "agent_message_chunk", content: text("Looking.") }),
    call("t1", "bash", { command: "npm test" }),
    done("t1", "failed", [{ type: "content", content: text(LONG) }]),
    call("t2", "search_replace", { file_path: "a.txt", old_string: "old", new_string: "new" }),
    done("t2", "completed", [{ type: "diff", path: "a.txt", oldText: "old\nsame\n", newText: "new\nsame\n" }]),
    call("t3", "spawn_subagent", { description: "Look around", subagent_type: "explore", prompt: "look" }),
    line({ sessionUpdate: "subagent_spawned", child_session_id: child, subagent_type: "explore", description: "Look around", model: "grok-4.7" }),
    line({ sessionUpdate: "subagent_finished", child_session_id: child, status: "completed", output: "found it", tool_calls: 2, tokens_used: 80, duration_ms: 90 }),
    done("t3", "completed", [{ type: "content", content: text("found it") }]),
    call("t4", "bash", { command: "true" }),
    line({ sessionUpdate: "agent_message_chunk", content: text("Done, 5 × 3.") }),
    line({ sessionUpdate: "turn_completed", usage: { inputTokens: 1, outputTokens: 2 } }),
  ]);
}

function dsh(): string {
  let n = 0;
  const event = (type: string, data: object) => ({ type, seq: ++n, time: 1792245548000 + n * 1000, data });
  const user = (value: string, kind?: string) => event("user/message", { content: [text(value)], ...(kind ? { source: { kind } } : {}) });
  const call = (id: string, name: string, args: object) => [
    event("assistant/message", { message: { id: `m${n}`, role: "assistant", content: [{ type: "tool-call", id, name, arguments: JSON.stringify(args) }] } }),
    event("tool/call", { callId: id, name, arguments: JSON.stringify(args) }),
  ];
  const result = (id: string, value: string, isError = false, meta?: object) => event("tool/result", { message: { role: "tool", toolCallId: id, content: [text(value)], isError }, ...(meta ? { meta } : {}) });
  return jsonl([
    { type: "session", version: 4, id: "s", createdAt: 1792245548000, cwd: "/work", isSeeded: false, delegationDepth: 0 },
    user("<runtime-context>where it runs</runtime-context>", "runtime-context"),
    user("fix it", "user"),
    event("assistant/message", { message: { id: `m${n}`, role: "assistant", content: [{ type: "reasoning", text: "look first" }, text("Looking.")] } }),
    ...call("c1", "bash", { command: "npm test" }),
    result("c1", LONG, true),
    ...call("c2", "edit", { file_path: "a.txt" }),
    result("c2", "The file a.txt has been updated.", false, { path: "a.txt", diffs: [{ path: "a.txt", oldText: "old\nsame\n", newText: "new\nsame\n" }] }),
    ...call("c3", "read", { file_path: "README.md" }),
    user("once more"),
    event("assistant/message", { message: { id: `m${n}`, role: "assistant", content: [text("Done, 5 × 3.")] } }),
  ]);
}

function opencode(): unknown[] {
  const model = { providerID: "opencode", id: "m" };
  const tool = (id: string, name: string, state: object) => ({ type: "tool", id, name, state, time: { created: 2, completed: 3 } });
  return [
    { id: "u1", type: "user", time: { created: 1 }, text: "fix it" },
    {
      id: "a1", type: "assistant", time: { created: 2 }, model, cost: 0, tokens: { input: 10, output: 2, reasoning: 1, cache: { read: 5, write: 0 } },
      content: [
        { type: "reasoning", text: "look first" },
        text("Looking."),
        tool("c1", "shell", { status: "completed", input: { command: "npm test" }, content: [text(LONG)], metadata: { exit: 1 } }),
        tool("c2", "edit", { status: "completed", input: { path: "a.txt" }, content: [text("Edited")], metadata: { files: [{ file: "a.txt", patch: DIFF }] } }),
        tool("c3", "shell", { status: "error", input: { command: "false" }, error: { message: "Denied" } }),
        tool("c4", "read", { status: "running", input: { path: "README.md" } }),
      ],
    },
    { id: "a2", type: "assistant", time: { created: 4 }, content: [text("partial")], error: { type: "aborted", message: "Step interrupted" } },
    { id: "k1", type: "compaction", time: { created: 6 }, status: "completed", summary: "## Objective" },
    { id: "u2", type: "user", time: { created: 7 }, text: "once more" },
    { id: "a3", type: "assistant", time: { created: 8 }, model, content: [text("Done, 5 × 3.")] },
  ];
}

/** A session compacted twice: the first kept its last turn word for word, and an attempt was left behind before it. */
function piCompacted(): string {
  const at = (n: number) => Date.parse(iso(n));
  const row = (id: string, parentId: string | null, n: number, fields: object) => ({ id, parentId, timestamp: iso(n), ...fields });
  const said = (id: string, parentId: string | null, n: number, role: string, words: string) =>
    row(id, parentId, n, { type: "message", message: { role, content: [text(words)], timestamp: at(n), ...(role === "assistant" ? { provider: "p", model: "m", stopReason: "stop" } : {}) } });
  return jsonl([
    { type: "session", version: 3, id: "s", timestamp: iso(0), cwd: "/work" },
    said("u1", null, 1, "user", "first"), said("a1", "u1", 2, "assistant", "one"), said("ax", "u1", 3, "assistant", "abandoned"),
    said("u2", "a1", 4, "user", "second"), said("a2", "u2", 5, "assistant", "two"),
    row("c1", "a2", 6, { type: "compaction", summary: "s1", firstKeptEntryId: "u2" }),
    said("u3", "c1", 7, "user", "third"), said("a3", "u3", 8, "assistant", "three"),
    row("c2", "a3", 9, { type: "compaction", summary: "s2", firstKeptEntryId: "gone" }),
    said("u4", "c2", 10, "user", "fourth"), said("a4", "u4", 11, "assistant", "four"),
  ]);
}

/** The same in Claude Code's file: the first compaction starts a new chain, print mode hangs what follows the second off the old one. */
function claudeCompacted(): string {
  const row = (uuid: string, parentUuid: string | null, n: number, fields: object) => ({ uuid, parentUuid, sessionId: "s", cwd: "/work", isSidechain: false, timestamp: iso(n), ...fields });
  const user = (uuid: string, parent: string | null, n: number, content: string, extra: object = {}) => row(uuid, parent, n, { type: "user", message: { role: "user", content }, ...extra });
  const answer = (uuid: string, parent: string | null, n: number, words: string) => row(uuid, parent, n, { type: "assistant", message: { id: `m-${uuid}`, role: "assistant", model: "claude", content: [text(words)] } });
  return jsonl([
    user("u1", null, 1, "first"), answer("a1", "u1", 2, "one"),
    row("b1", null, 3, { type: "system", subtype: "compact_boundary" }), user("s1", "b1", 4, "summary one", { isCompactSummary: true }),
    user("u2", "s1", 5, "second"), answer("a2", "u2", 6, "two"),
    row("b2", null, 7, { type: "system", subtype: "compact_boundary" }), user("s2", "b2", 8, "summary two", { isCompactSummary: true }),
    user("u3", "a2", 9, "third"), answer("a3", "u3", 10, "three"),
  ]);
}

/** What a reopened chat shows, then what is read apart from before the first and the last compaction. */
const compactedRows = (shown: unknown[], earlier: (at: number | null) => unknown[], first: number) => [...historyToItems(shown), ...historyToItems(earlier(Date.parse(iso(first)))), ...historyToItems(earlier(null))];

const cases: Array<[string, unknown, () => unknown[]]> = [
  ["pi", pi(), () => historyToItems(branchMessages(pi()))],
  ["claude", claude(), () => historyToItems(transcriptMessages(parseEntries(claude())))],
  ["pi-compacted", piCompacted(), () => compactedRows(branchMessages(piCompacted()), (at) => earlierMessagesOfEntries(parseEntries(piCompacted()), at), 6)],
  ["claude-compacted", claudeCompacted(), () => compactedRows(transcriptMessages(parseEntries(claudeCompacted())), (at) => earlierMessages(parseEntries(claudeCompacted()), at), 3)],
  ["codex", codex(), () => itemsToChatItems(rolloutItems(parseRollout(codex())))],
  ["grok", grok(), () => itemsFromFolds(foldsFromJsonl(grok()))],
  ["dsh", dsh(), () => itemsFromEvents(eventsFromText(dsh()))],
  ["opencode", opencode(), () => historyToItems(transcriptOf(opencode()))],
];

const folder = join(dirname(fileURLToPath(import.meta.url)), "..", "fixtures", "history");

describe("a stored session's rows", () => {
  for (const [name, input, read] of cases) {
    it(`${name} reads as its golden file says`, () => {
      // One row per line, so a changed answer is a one-line diff.
      const answer = `{"input":${JSON.stringify(input)},"items":[\n${read().map((item) => JSON.stringify(item)).join(",\n")}\n]}\n`;
      const file = join(folder, `${name}.json`);
      if (process.env.AWUI_GOLDEN === "write") {
        mkdirSync(folder, { recursive: true });
        writeFileSync(file, answer);
        return;
      }
      expect(answer).toBe(readFileSync(file, "utf8"));
    });
  }
});
