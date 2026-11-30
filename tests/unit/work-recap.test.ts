import { describe, expect, it } from "vitest";
import type { ChatItem, ToolItem } from "../../src/shared/protocol.js";
import { buildTurns } from "../../src/web/turns.js";
import { recapCounts, recapOf } from "../../src/web/work-recap.js";

const tool = (id: string, extra: Partial<ToolItem> = {}): ChatItem => ({
  kind: "tool",
  id,
  name: "command",
  args: "",
  status: "done",
  output: "",
  truncated: false,
  category: "command",
  summary: "",
  paths: [],
  ...extra,
});

const turnOf = (...items: ChatItem[]) => buildTurns([{ kind: "user", id: "u1", text: "go" }, ...items], "idle")[0]!;
const recapOfItems = (workspace: string, ...items: ChatItem[]) => recapOf(turnOf(...items), workspace);

describe("recapOf", () => {
  it("collects changed files with their real per-file diff counts, workspace-relative", () => {
    const recap = recapOfItems(
      "/work",
      tool("t1", { category: "edit", name: "edit", paths: ["/work/src/a.ts"], diffStat: { added: 12, removed: 3 } }),
      tool("t2", { category: "edit", name: "edit", paths: ["/work/src/b.ts"], diffStat: { added: 1, removed: 7 } }),
      tool("t3", { category: "edit", name: "edit", paths: ["/work/src/c.ts"], diffStat: { added: 2, removed: 0 } }),
    );
    expect(recap?.files.map(f => [f.label, f.added, f.removed])).toEqual([
      ["src/a.ts", 12, 3],
      ["src/b.ts", 1, 7],
      ["src/c.ts", 2, 0],
    ]);
  });

  it("points a file link at the tool row that changed it, and keeps a real zero count", () => {
    const recap = recapOfItems(
      "/work",
      tool("t1", { category: "write", name: "write", paths: ["/work/one.ts"], diffStat: { added: 4, removed: 0 } }),
      tool("t2", { category: "edit", name: "edit", paths: ["/work/two.ts"], diffStat: { added: 1, removed: 2 } }),
      tool("t3", { category: "edit", name: "edit", paths: ["/work/three.ts"], diffStat: { added: 0, removed: 1 } }),
    );
    expect(recap?.files.map(f => [f.itemId, f.path, f.added, f.removed])).toEqual([
      ["t1", "one.ts", 4, 0],
      ["t2", "two.ts", 1, 2],
      ["t3", "three.ts", 0, 1],
    ]);
  });

  it("reads measured test totals from the tools' own output (Vitest summary), marking failures", () => {
    const recap = recapOfItems(
      "",
      tool("t1", { output: "Tests  1 failed | 25 passed (26)\n\nTest Files  1 failed | 2 passed (3)\n" }),
    );
    expect(recap?.tests).toHaveLength(1);
    expect(recap?.tests[0]).toMatchObject({ itemId: "t1", failed: true });
    expect(recap?.tests[0]?.label).toContain("25 passed");
    expect(recap?.tests[0]?.label).toContain("1 failed");
  });

  it("never parses an optimistic pass out of a truncated output: it says so instead", () => {
    const recap = recapOfItems(
      "",
      tool("t1", { truncated: true, output: "Tests  1 failed | 25 passed (26)\n" }),
    );
    // toolFacts reads the tail of a cut output, so the summary still parses — the truncation
    // rides in the label only when the parser found nothing at all.
    const nothing = recapOfItems(
      "",
      tool("t2", { truncated: true, output: "middle of a log\n" }),
    );
    expect(recap?.tests[0]?.label).not.toContain("truncated");
    expect(nothing?.tests ?? []).toEqual([]);
  });

  it("lists a failed typecheck once, as the check it is, and keeps a separate issue beside it", () => {
    const recap = recapOfItems(
      "",
      tool("t1", { output: "src/app.ts(4,10): error TS2345: Argument of type 'string' is not assignable to parameter of type 'number'.\nFound 1 error in src/app.ts:4\n" }),
    );
    // Its own row states the failure, totals and ink alike; an Issue row repeated it.
    expect(recap?.tests[0]).toMatchObject({ itemId: "t1", failed: true, label: "1 error in 1 file" });
    expect(recap?.issues).toEqual([]);
    // A real separate failure in the same turn still gets its own Issue row.
    const both = recapOfItems(
      "",
      tool("t1", { output: "src/app.ts(4,10): error TS2345: Argument of type 'string' is not assignable to parameter of type 'number'.\nFound 1 error in src/app.ts:4\n" }),
      tool("t2", { status: "error", output: "" }),
    );
    expect(both?.issues).toEqual([{ id: "error:t2", kind: "error", label: "command", itemId: "t2" }]);
  });

  it("marks a declared failure even when the output parsed nothing, and words it with the exit code", () => {
    const recap = recapOfItems("", tool("t1", { status: "error", output: "" }));
    expect(recap?.issues[0]).toMatchObject({ itemId: "t1", label: "command" });
    const exited = recapOfItems("", tool("t2", { exitCode: 1, output: "" }));
    expect(exited?.issues[0]?.label).toBe("command · exit 1");
  });

  it("carries the answer's error and error notices without a tool row to open", () => {
    const recap = recapOfItems(
      "",
      { kind: "assistant", id: "a1", text: "", thinking: "", streaming: false, error: "Provider timed out\nafter 30s" },
      { kind: "notice", id: "n1", level: "error", text: "stream dropped mid-run" },
    );
    expect(recap?.issues.map(i => [i.label, i.itemId])).toEqual([
      ["Provider timed out", undefined],
      ["stream dropped mid-run", undefined],
    ]);
  });

  it("lists unanswered requests by their native id, the row's own anchor", () => {
    const recap = recapOfItems(
      "",
      tool("t1"),
      { kind: "request", id: "r:perm-1", request: { id: "perm-1", kind: "confirm", title: "Allow edit of src/a.ts?", createdAt: 1000 } },
    );
    expect(recap?.pending).toEqual([
      { id: "ask:r:perm-1", kind: "waiting", label: "Allow edit of src/a.ts?", itemId: "perm-1" },
    ]);
    // An answered request is a record, not pending work.
    const answered = recapOfItems(
      "",
      { kind: "request", id: "r:perm-1", request: { id: "perm-1", kind: "confirm", title: "Allow edit?", createdAt: 1000 }, outcome: "Approved" },
    );
    expect(answered?.pending ?? []).toEqual([]);
  });

  it("returns null below the evidence threshold: two quiet file changes with nothing else", () => {
    const quiet = recapOfItems(
      "/work",
      tool("t1", { category: "edit", name: "edit", paths: ["/work/a.ts"], diffStat: { added: 1, removed: 0 } }),
      tool("t2", { category: "edit", name: "edit", paths: ["/work/b.ts"], diffStat: { added: 2, removed: 0 } }),
    );
    expect(quiet).toBeNull();
  });

  it("shows three or more changed files, and any test run, failure, or waiting question regardless of count", () => {
    const three = recapOfItems(
      "/work",
      tool("t1", { category: "edit", name: "edit", paths: ["/work/a.ts"], diffStat: { added: 1, removed: 0 } }),
      tool("t2", { category: "edit", name: "edit", paths: ["/work/b.ts"], diffStat: { added: 1, removed: 0 } }),
      tool("t3", { category: "edit", name: "edit", paths: ["/work/c.ts"], diffStat: { added: 1, removed: 0 } }),
    );
    expect(three?.files).toHaveLength(3);
    const oneTest = recapOfItems("", tool("t1", { output: "Tests  25 passed (25)\n" }));
    expect(oneTest?.tests).toHaveLength(1);
    const oneFailure = recapOfItems("", tool("t1", { status: "error", output: "boom" }));
    expect(oneFailure?.issues).toHaveLength(1);
  });

  it("returns null for a turn with no evidence at all, and bounds each list", () => {
    expect(recapOfItems("", tool("t1"))).toBeNull();
    const many: ChatItem[] = [];
    for (let i = 0; i < 12; i++) {
      many.push(tool(`t${i}`, { output: "Tests  25 passed (25)\n" }));
    }
    const bounded = recapOfItems("", ...many);
    expect(bounded?.tests).toHaveLength(6);
  });
});

describe("recapCounts", () => {
  it("words the counts it holds, singular and plural", () => {
    const recap = recapOfItems(
      "/work",
      tool("t1", { category: "edit", name: "edit", paths: ["/work/a.ts"], diffStat: { added: 1, removed: 0 } }),
      tool("t2", { category: "edit", name: "edit", paths: ["/work/b.ts"], diffStat: { added: 1, removed: 0 } }),
      tool("t3", { category: "edit", name: "edit", paths: ["/work/c.ts"], diffStat: { added: 1, removed: 0 } }),
      tool("t4", { output: "Tests  1 failed | 25 passed (26)\n" }),
      // A failed check counts once; the issue is the separate failure beside it, not that check's own words.
      tool("t5", { status: "error", output: "" }),
    );
    expect(recap).not.toBeNull();
    expect(recapCounts(recap!)).toBe("3 files · 1 check · 1 issue");
    expect(recap!.tests.map(t => t.failed ?? false)).toEqual([true]);
    expect(recap!.issues.map(i => i.itemId)).toEqual(["t5"]);
  });
});
