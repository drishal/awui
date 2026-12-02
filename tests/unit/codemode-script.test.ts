// A codemode script's row: the calls it made from inside it fold into one bounded record on the script's row
// (never rows of their own), its output loses Pi's report header, and a reload reads the same as the live run.
import { describe, expect, it } from "vitest";
import { Chat } from "../../src/server/chats/chat.js";
import { describeCall } from "../../src/server/harness/agent-events.js";
import { MAX_SCRIPT_CALLS, mergeScript, scriptInfo, scriptOutput, settleScript } from "../../src/server/harness/codemode.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import type { ScriptCall, ToolItem, WorkspaceInfo } from "../../src/shared/protocol.js";
import { toolSentence } from "../../src/shared/tool-row.js";

const workspace: WorkspaceInfo = { id: "w", path: "/tmp/proj", name: "proj" };
const call = (id: string, status: ScriptCall["status"], extra: Partial<ScriptCall> = {}): ScriptCall => ({ id, name: "read", args: "{}", category: "read", summary: "", paths: [], status, ...extra });

describe("codemode.ts", () => {
  it("takes Pi's report header off a script's output", () => {
    expect(scriptOutput("Script completed\nWall time 0.1 seconds\nOutput:\nhello")).toBe("hello");
    expect(scriptOutput("Script failed\nWall time 2.0 seconds\nOutput:\nScript error:\nboom")).toBe("Script error:\nboom");
    expect(scriptOutput("plain text")).toBe("plain text");
  });

  it("reads the stored arguments first and fills errors and times from the record", () => {
    const details = { calls: [{ id: "s/1", name: "read", args: '{"path":"a.t', status: "error", durationMs: 2.6, error: "ENOENT" }] };
    const nested = { calls: [{ id: "s/1", name: "read", status: "error", arguments: { path: "a.ts" } }], complete: false };
    const info = scriptInfo(details, nested, describeCall);
    expect(info?.calls[0]).toMatchObject({ id: "s/1", status: "error", args: '{"path":"a.ts"}', category: "read", paths: ["a.ts"], durationMs: 3, error: "ENOENT" });
    expect(info?.incomplete).toBe(true);
    // A cut preview alone still names its call.
    expect(scriptInfo(details, undefined, describeCall)?.calls[0]).toMatchObject({ args: '{"path":"a.t', summary: '{"path":"a.t' });
    expect(scriptInfo({ other: 1 }, undefined, describeCall)).toBeNull();
  });

  it("merges by id without letting a settled call run again, and bounds the record", () => {
    const merged = mergeScript({ calls: [call("1", "done"), call("2", "running")] }, [call("1", "running"), call("3", "running")]);
    expect(merged.calls.map((c) => [c.id, c.status])).toEqual([["1", "done"], ["2", "running"], ["3", "running"]]);
    expect(settleScript(merged).calls.map((c) => c.status)).toEqual(["done", "stopped", "stopped"]);
    const many = mergeScript(undefined, Array.from({ length: MAX_SCRIPT_CALLS + 6 }, (_, i) => call(String(i), "done")));
    expect(many.calls).toHaveLength(MAX_SCRIPT_CALLS);
    expect(many.dropped).toBe(6);
    expect(many.calls[0]?.id).toBe("6");
  });
});

async function runCodemode(): Promise<{ live: ToolItem[]; reloaded: ToolItem[] }> {
  const adapter = new FakeAdapter({ chunkDelayMs: 1 });
  const live = await adapter.openChat({ cwd: workspace.path });
  const chat = await Chat.open("c1", adapter, workspace, live);
  let settled = false;
  live.subscribe((e) => {
    if (e.type === "settled") settled = true;
  });
  await live.prompt("codemode");
  while (!settled) await new Promise((r) => setTimeout(r, 5));
  const tools = (items: readonly { kind: string }[]) => items.filter((item): item is ToolItem => item.kind === "tool");
  const result = { live: tools(chat.snapshot().items), reloaded: tools(await live.history()) };
  await chat.dispose("test");
  return result;
}

describe("a codemode script, live and reloaded", () => {
  it("is one row whose record holds its calls, and a reload reads the same", async () => {
    const { live, reloaded } = await runCodemode();
    // The inner calls' own events never became rows.
    expect(live.map((t) => t.name)).toEqual(["codemode"]);
    expect(reloaded.map((t) => t.name)).toEqual(["codemode"]);
    for (const tool of [live[0], reloaded[0]]) {
      expect(tool).toMatchObject({ status: "done", toolKind: "script" });
      expect(tool?.args.startsWith("// Find where the session list is sorted")).toBe(true);
      expect(tool?.output.startsWith("<console_output>")).toBe(true);
      expect(tool?.script?.calls.map((c) => [c.name, c.status])).toEqual([["grep", "done"], ["read", "done"], ["read", "error"], ["bash", "stopped"]]);
      expect(tool?.script?.calls[2]?.error).toContain("ENOENT");
      const sentence = toolSentence(tool as ToolItem, workspace.path);
      expect(sentence.text).toContain("Ran a script: Find where the session list is sorted, then check its tests");
      expect(sentence.facts).toEqual(["4 calls", "1 failed"]);
      // An inner call's failure is a fact about the script, not the script's own outcome.
      expect(sentence.failed).toBeUndefined();
    }
    expect(live[0]?.script?.calls.map((c) => c.paths)).toEqual(reloaded[0]?.script?.calls.map((c) => c.paths));
  });
});
