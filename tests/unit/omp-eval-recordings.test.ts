// omp's eval is a script-producing Pi-family call, unlike its evalagents card:
// `{language:"py",code}` is its outer source, while details.changes names its
// invocations. Those inner rows, not Python's first '{', name the script.
import { readFileSync } from "node:fs";
import { expect, it } from "vitest";
import { ompChanges } from "../../src/server/harness/codemode.js";
import { describeCall } from "../../src/server/harness/agent-events.js";
import { toolSentence } from "../../src/shared/tool-row.js";
import { Chat } from "../../src/server/chats/chat.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { historyToItems, normalizeAgentEvent } from "../../src/server/harness/agent-events.js";
import type { ToolItem } from "../../src/shared/protocol.js";

const messages = readFileSync(new URL("../fixtures/omp-eval-call-result.jsonl", import.meta.url), "utf8").trim().split("\n").filter((line) => JSON.parse(line).type === "message").map((line) => JSON.parse(line) as { message: Record<string, unknown> });
const result = messages.find((message) => message.message.role === "toolResult" && message.message.toolName === "eval")!;

it("words omp's recorded eval invocations with their own family and target", () => {
  const calls = ompChanges(result.message.details, describeCall);
  expect(calls).toHaveLength(29);
  expect(calls[0]).toMatchObject({ name: "write", category: "write", paths: ["/home/drishal/awui/vendor/tern/src/atui/assist.ts"] });
    const title = toolSentence({ kind: "tool", id: "s", args: "{}", name: "eval", category: "command", summary: "Reading", paths: [], status: "done", output: "", truncated: false, script: { calls } } as ToolItem, "/home/drishal/awui").text;
  expect(title.startsWith("Wrote 29 files: ")).toBe(true);
  expect(title).not.toBe("Ran a script: {");
});

it("reads omp's live invocation end and its stored eval result alike", async () => {
  const live = await new FakeAdapter().openChat({ cwd: "/home/drishal/awui" });
  const chat = await Chat.open("omp-eval-live", new FakeAdapter(), { id: "w", path: "/home/drishal/awui", name: "awui" }, live);
  const end = {
    type: "tool_execution_end",
    toolCallId: result.message.toolCallId,
    toolName: "eval",
    result: { content: result.message.content, details: result.message.details },
    isError: false,
  };
  const args = (messages.find((message) => message.message.role === "assistant")!.message.content as Array<Record<string, unknown>>)[0]!.arguments;
  for (const event of normalizeAgentEvent({ ...end, type: "tool_execution_start", args }, "session_settled")) chat.apply(event);
  for (const event of normalizeAgentEvent(end, "session_settled")) chat.apply(event);
  const stored = historyToItems(messages.map((message) => message.message));
  const liveItem = chat.snapshot().items.find((item) => item.kind === "tool");
  expect(liveItem).toMatchObject({ toolKind: "script" });
  expect(liveItem?.args).toContain("Recompute full closure");
  expect(liveItem?.args).not.toContain('"language": "py"');
  for (const item of [liveItem, stored.find((item) => item.kind === "tool")]) {
    expect(item).toMatchObject({ toolKind: "script", name: "eval" });
    expect(toolSentence(item as ToolItem, "/home/drishal/awui").text).toMatch(/^Wrote 29 files: /);
    expect(item?.output).toContain("vendor tree now 95 entries");
    expect(item?.args).toContain("Recompute full closure");
    expect(item?.args).not.toContain('"language": "py"');
  }
  await chat.dispose("test");
});
