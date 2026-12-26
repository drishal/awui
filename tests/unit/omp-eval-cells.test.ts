// omp's eval cells as omp 19.8 records them (the fake's `evalcells`, shapes read from real sessions): the title, the
// language, the steps and the shown values reach the row, live and after a reload alike.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { Chat } from "../../src/server/chats/chat.js";
import { describeCall } from "../../src/server/harness/agent-events.js";
import { ompScript, ompStart } from "../../src/server/harness/codemode.js";
import { EVAL_CELLS, FakeAdapter } from "../../src/server/harness/fake.js";
import { evalOutput } from "../../src/shared/eval-output.js";
import type { ToolItem, WorkspaceInfo } from "../../src/shared/protocol.js";
import { toolSentence } from "../../src/shared/tool-row.js";

const workspace: WorkspaceInfo = { id: "w", path: "/tmp/proj", name: "proj" };
const cell = (more: Record<string, unknown>) => ({ language: "python", cells: [{ index: 0, ...more }] });

describe("ompScript", () => {
  it("reads a title and a language from the arguments", () => {
    expect(ompStart({ language: "py", title: " Draft\n it ", code: "x" })).toEqual({ calls: [], title: "Draft it", language: "py" });
    expect(ompStart({ language: "javascript" })).toEqual({ calls: [], language: "js" });
    expect(ompStart("nonsense")).toEqual({ calls: [] });
    expect(ompStart({ title: "t".repeat(500) }).title).toHaveLength(120);
  });

  it("tells a step on an object in scope from a tool, and leaves agents to their own card", () => {
    const { calls } = ompScript(cell({ statusEvents: [{ op: "commit", detail: "commit.take(**)" }, { op: "browser", error: "Tab is busy" }, { op: "read", path: "/tmp/proj/a.ts", chars: 12, preview: "x" }, { op: "agent", id: "one" }, { op: "recall", chars: 3, hasError: true }, { op: 4 }, null] }), describeCall);
    expect(calls.map((c) => [c.id, c.name, c.category, c.status, c.step ?? false])).toEqual([["step-0-0", "commit", "command", "done", true], ["step-0-1", "browser", "command", "error", true], ["step-0-2", "read", "read", "done", false], ["step-0-4", "recall", "other", "error", false]]);
    expect(calls[1]).toMatchObject({ summary: "browser", error: "Tab is busy" });
    // What the read answered is not one of its arguments.
    expect(calls[2]).toMatchObject({ args: '{"path":"/tmp/proj/a.ts"}', paths: ["/tmp/proj/a.ts"] });
  });

  it("bounds the steps and the values, and keeps only values worth a tree", () => {
    const big = ompScript(cell({
      statusEvents: Array.from({ length: 70 }, () => ({ op: "browser", detail: `app.evaluate(${"x".repeat(900)})` })),
      views: [{ text: "3", view: { kind: "json", value: 3 } }, { text: "long", view: { kind: "json", value: ["y".repeat(9000)] } }, { text: "[1]", view: { kind: "json", value: [1] } }, { text: "pic", view: { kind: "image", value: {} } }],
    }), describeCall);
    expect(big.calls).toHaveLength(64);
    expect(big.dropped).toBe(6);
    expect(big.calls[0]?.summary).toHaveLength(200);
    expect(big.views).toEqual([{ text: "[1]", json: "[\n  1\n]" }]);
  });

  it("does not count an older omp's tools twice", () => {
    const { calls } = ompScript({ ...cell({ statusEvents: [{ op: "read", path: "a.ts" }, { op: "commit", detail: "commit.show()" }] }), changes: [{ tool: "read", args: { path: "a.ts" }, exitCode: 0 }] }, describeCall);
    expect(calls.map((c) => c.id)).toEqual(["change-0", "step-0-1"]);
  });
});

describe("three eval cells, live and reloaded", () => {
  it("are the ones the Rust fake plays", () => {
    expect(JSON.parse(readFileSync(new URL("../../crates/awui-harness/src/fake-eval-cells.json", import.meta.url), "utf8"))).toEqual(JSON.parse(JSON.stringify(EVAL_CELLS)));
  });

  it("name themselves, list their steps, and read the same after a reload", async () => {
    const adapter = new FakeAdapter({ chunkDelayMs: 1 });
    const live = await adapter.openChat({ cwd: workspace.path });
    const chat = await Chat.open("c1", adapter, workspace, live);
    const settled = new Promise<void>((resolve) => live.subscribe((e) => void (e.type === "settled" && resolve())));
    await live.prompt("evalcells");
    await settled;
    const tools = (items: readonly { kind: string }[]) => items.filter((item): item is ToolItem => item.kind === "tool");
    const rows = tools(chat.snapshot().items);
    const reloaded = tools(await live.history());
    await chat.dispose("test");
    // The recorded chat the Rust server and Rune are tested against says the same of each cell.
    const recorded = JSON.parse(readFileSync(new URL("../fixtures/chats/evalcells.json", import.meta.url), "utf8")) as { items: ToolItem[] };
    const said = (item: ToolItem) => ({ args: item.args, output: item.output, status: item.status, script: item.script });
    expect(tools(recorded.items).map(said)).toEqual(rows.map(said));
    for (const items of [rows, reloaded]) {
      expect(items.map((item) => toolSentence(item, workspace.path).text)).toEqual([
        "Ran a script: Draft selective commit",
        "Made 4 calls: commit.take, commit.show ×2, commit.commit",
        "Script failed: Check the page",
      ]);
      expect(items.map((item) => toolSentence(item, workspace.path).facts)).toEqual([["2 calls"], ["4 calls"], ["3 calls", "1 failed"]]);
      expect(items.map((item) => item.script?.language)).toEqual(["py", "py", "js"]);
      expect(items.map((item) => item.toolKind)).toEqual(["script", "script", "script"]);
    }
    expect(reloaded.map((item) => item.script)).toEqual(rows.map((item) => item.script));
    const drawn = (item?: ToolItem) => evalOutput(item?.output ?? "", item?.script?.views ?? [], item?.status === "error");
    expect(drawn(rows[1]).printed.map((piece) => piece.kind)).toEqual(["text", "files", "diff", "diff", "text", "json"]);
    expect(drawn(rows[1]).printed[3]).toMatchObject({ path: "src/notes.md", note: "+1 selected", lines: [{ kind: "hunk", text: "1a · unrecorded" }, { kind: "add", line: 2 }, { kind: "hunk", text: "1b · unrecorded · left out" }, { kind: "add", line: 3 }] });
    expect(drawn(rows[2])).toEqual({ printed: [{ kind: "text", text: "awui" }], error: 'ToolError: No element matches role/button[name="Save"]\n    at click (browser-run.js:3:11)' });
  });
});
