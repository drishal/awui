// The real Pi 1.10 event shapes, not the old parentToolCallId-with-/n stand-in.
// The inner call's start retains the pathname its end event omits; the script alone has an output.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { Chat } from "../../src/server/chats/chat.js";
import { FakeAdapter } from "../../src/server/harness/fake.js";
import { normalizeAgentEvent, historyToItems } from "../../src/server/harness/agent-events.js";
import { scriptInfo } from "../../src/server/harness/codemode.js";
import { describeCall } from "../../src/server/harness/agent-events.js";
import { toolSentence } from "../../src/shared/tool-row.js";


const lines = (name: string) => readFileSync(new URL(`../fixtures/pi-1.10/${name}`, import.meta.url), "utf8").trim().split("\n").map((line) => JSON.parse(line) as Record<string, unknown>);

describe("Pi 1.10 codemode recordings", () => {
  it("folds one live nested call and its report without losing the script", async () => {
    const live = await new FakeAdapter().openChat({ cwd: "/tmp/proj" });
    const chat = await Chat.open("recording", new FakeAdapter(), { id: "w", path: "/tmp/proj", name: "proj" }, live);
    for (const row of lines("live-events.jsonl")) for (const event of normalizeAgentEvent(row, "agent_settled")) chat.apply(event);
    const tools = chat.snapshot().items.filter((item) => item.kind === "tool");
    expect(tools).toHaveLength(1);
    const item = tools[0]!;
    expect(item.args).toContain('tools.read({ path: "flake.nix"');
    expect(item.script?.calls).toHaveLength(1);
    expect(item.script?.calls[0]).toMatchObject({ args: '{"path":"flake.nix","limit":300}', summary: "flake.nix", paths: ["flake.nix"], status: "done" });
    expect(item.output).toBe('{"lines":302}');
    expect(toolSentence(item, "/tmp/proj").text).toBe("Read flake.nix");
    expect(item.output).not.toContain("[recorded flake.nix read");
    await chat.dispose("test");
  });

  it("replays the eight stored scripts, including failures and multiple calls", () => {
    const items = historyToItems(lines("session.jsonl").map((entry) => entry.message));
    const tools = items.filter((item) => item.kind === "tool");
    expect(tools).toHaveLength(8);
    for (const item of tools) {
      expect(item.args).not.toContain('"code"');
      expect(item.args.trim().startsWith("{")).toBe(false);
      expect(item.script?.calls[0]?.args.trim().startsWith("{")).toBe(true);
      expect(toolSentence(item, "/tmp/proj").text).not.toBe("Ran a script: {");
      expect(item.output).not.toMatch(/^Script (?:completed|failed)/);
      expect(item.script?.calls.length).toBeGreaterThan(0);
    }
    expect(tools[0]?.script?.calls.map((call) => call.name)).toEqual(["find", "read"]);
    expect(tools[1]?.output).toMatch(/^15: inputs/);
    expect(toolSentence(tools[1]!, "/tmp/proj").text).toBe("Read flake.nix");
    expect(tools[2]?.output).toMatch(/^Script error:/);
    expect(tools[5]?.script?.calls.filter((call) => call.status === "error")[0]?.error).toContain("ENOENT");
    expect(toolSentence(tools[5]!, "/tmp/proj").text).toBe("Read 2 files: mult-inputs-debug, flake.nix");
  });

  it("unifies live argument previews with stored arguments by id", () => {
    const details = { calls: [{ id: "script/1", name: "read", args: '{"path":"flake.nix","limit":300}', status: "ok", durationMs: 2.4 }] };
    const nested = { calls: [{ id: "script/1", name: "read", arguments: { path: "flake.nix", limit: 300 }, status: "ok", durationMs: 2 }], complete: true };
    const left = scriptInfo(details, nested, describeCall)!;
    const right = scriptInfo(undefined, nested, describeCall)!;
    expect(left.calls).toEqual(right.calls);
    expect(left.calls[0]?.durationMs).toBe(2);
  });
});
