import { describe, expect, it } from "vitest";
import type { ChatItem, ToolItem } from "../../src/shared/protocol.js";
import { chapters } from "../../src/web/chapters.js";
import { recapOf, recapCounts } from "../../src/web/work-recap.js";
import { buildTurns } from "../../src/web/turns.js";

const tool = (id: string, extra: Partial<ToolItem> = {}): ToolItem => ({ kind: "tool", id, name: "bash", args: "{}", status: "done", output: "", truncated: false, category: "command", summary: "command", paths: [], ...extra });
const user = (id: string, text: string): ChatItem => ({ kind: "user", id, text });
const answer = (id: string, text = "done", error?: string): ChatItem => ({ kind: "assistant", id, text, thinking: "", streaming: false, ...(error ? { error } : {}) });

describe("conversation chapters", () => {
  it("uses actual prompt order and text rather than pseudo milestone headings", () => {
    const made = chapters(buildTurns([
      user("p1", "> quoted first line\nFix the actual harness\n\nwith more detail now unshown"), tool("t1"), answer("a1"),
      user("p2", "Run the test afterwards"), answer("a2"),
    ], "idle"));
    expect(made[0]).toMatchObject({ ordinal: 1, id: "p1", label: "Fix the actual harness", mark: null });
    expect(made[1]).toMatchObject({ ordinal: 2, id: "p2", label: "Run the test afterwards" });
  });

  it("leaves work in flight and a recovered tool failure unmarked", () => {
    const items = [
      user("p1", "A failed command"), tool("f1", { status: "error" }), answer("done"),
      user("p2", "Now working"), { kind: "assistant" as const, id: "a", text: "running", thinking: "", streaming: true, endedAt: 1 },
    ];
    expect(chapters(buildTurns(items, "running")).map(c => c.mark)).toEqual([null, null]);
  });

  it("separates a run the user stopped from a failure, and never marks a nonzero exit on its own", () => {
    const stopped = chapters(buildTurns([user("p1", "Read only"), tool("exit", { exitCode: 1 }), { kind: "assistant", id: "a1", text: "", thinking: "", streaming: false, error: "Stopped", endedAt: 1 }], "idle"));
    expect(stopped[0]?.mark).toEqual({ kind: "stopped", text: "Stopped" });
    expect(chapters(buildTurns([user("p2", "Read only"), tool("exit2", { exitCode: 1 })], "idle"))[0]?.mark).toBeNull();
  });
});

describe("work evidence", () => {
  it("stays empty for a prose-only turn with no tests/files/errors/questions", () => {
    const [turn] = buildTurns([user("u1", "Explain this"), answer("a1", "Just plain text")], "idle");
    expect(recapOf(turn!, "/work")).toBeNull();
  });

  it("uses the parser's real test facts and known file evidence with stable tool ids", () => {
    const [turn] = buildTurns([
      user("u1", "Fix the target"),
      tool("edit-1", { category: "edit", paths: ["/work/src/app.ts"], diffStat: { added: 3, removed: 2 } }),
      tool("test-1", { output: " Tests  1 failed | 3 passed (4)\n" }),
      answer("a1", "There is a failed test to check"),
    ], "idle");
    const evidence = recapOf(turn!, "/work")!;
    expect(evidence.files[0]).toMatchObject({ path: "src/app.ts", itemId: "edit-1", added: 3, removed: 2 });
    expect(evidence.tests[0]).toMatchObject({ id: "facts:test-1", label: "3 passed · 1 failed", itemId: "test-1", failed: true });
    // The check's own row is the record of the failure; a second Issue row only repeated it.
    expect(evidence.issues.some(x => x.itemId === "test-1")).toBe(false);
    expect(recapCounts(evidence)).toBe("1 file · 1 check");
  });

  it("links pending work via the harness request id which the original approval actually renders", () => {
    const items: ChatItem[] = [user("p", "wait"), {
      kind: "request", id: "item-outer", request: { id: "approval-123", kind: "confirm", title: "Use write?", message: "This writes a file", options: ["Approve", "Deny"], expiresAt: 0, createdAt: 0 },
    }];
    const recap = recapOf(buildTurns(items, "running")[0]!, "/work")!;
    expect(recap.pending).toMatchObject([{ itemId: "approval-123", kind: "waiting" }]);
    expect(recap.pending[0]?.itemId).not.toBe("item-outer");
  });

  it("doesn't count a failed edit's claimed lines, and never turns a failed call into an issue", () => {
    const [turn] = buildTurns([user("u", "failing call"), tool("failed-1", { category: "edit", paths: ["/w/a.ts"], diffStat: { added: 9, removed: 9 }, status: "error", output: "Refused" })], "idle");
    // No file, no check, no issue and nothing waiting: the recap has nothing to index.
    expect(recapOf(turn!, "/w")).toBeNull();
  });
});
