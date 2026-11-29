// Never infer a task or status that the ordered transcript does not contain.
import { describe, expect, it } from "vitest";
import type { ChatItem } from "../../src/shared/protocol.js";
import { buildTurns } from "../../src/web/turns.js";
import { chapters } from "../../src/web/chapters.js";
import { recapOf } from "../../src/web/work-recap.js";
import { codeFold, shouldReduceResponse } from "../../src/web/reading-limits.js";

const prompt = (id: string, text: string): ChatItem => ({ kind: "user", id, text });
const tool = (id: string, over: Record<string, unknown>): ChatItem => ({ kind: "tool", id, name: "bash", args: "{}", status: "done", output: "", truncated: false, category: "command", summary: "", paths: [], ...over });
const answer = (id: string, over: Record<string, unknown> = {}): ChatItem => ({ kind: "assistant", id, text: "done", thinking: "", streaming: false, ...over });

describe("conversation chapters", () => {
  it("keeps genuine prompt turns ordered with a truthful live/failure badge", () => {
    const t = buildTurns([
      prompt("u1", "  First request\n> quoted context"),
      prompt("u2", "Second request"), tool("t1", { status: "error" }),
      prompt("u3", "third latest follow up"), tool("t2", { status: "running" }),
    ], "running");
    const list = chapters(t);
    expect(list.map(c => [c.ordinal, c.label, c.status])).toEqual([
      [1, "First request", "done"],
      [2, "Second request", "failed"],
      [3, "third latest follow up", "live"],
    ]);
    expect(list.every(c => c.id && c.detail)).toBe(true);
  });
  it("caps a long label without suffocating the timeline", () => {
    const t = buildTurns([prompt("u1", "a".repeat(130)), answer("a", { endedAt: 1234 })], "idle");
    expect(chapters(t)[0]?.label).toHaveLength(80);
    expect(chapters(t)[0]?.status).toBe("done");
    expect(t).toHaveLength(1);
  });
});

describe("evidence recap", () => {
  it("links an actual file diff and a real Vitest tally without a generated summary", () => {
    const t = buildTurns([
      prompt("u1", "edit and test"),
      tool("e1", { name: "edit", category: "edit", paths: ["/work/src/auth.ts"], diffStat: { added: 15, removed: 3 } }),
      tool("test1", { name: "bash", status: "done", output: " Test Files  1 passed (1)\n      Tests  5 passed (5)\n" }),
    ], "idle");
    const recap = recapOf(t[0]!, "/work")!;
    expect(recap.files[0]?.path).toBe("src/auth.ts");
    expect(recap.files[0]?.itemId).toBe("e1");
    expect(recap.tests[0]?.label).toBe("5 passed");
    expect(recap.files[0]?.added).toBe(15);
    expect(recap.issues).toHaveLength(0);
  });

  it("never marks unrelated read tools failed because the final answer failed", () => {
    const t = buildTurns([prompt("u1", "go"), tool("read", { name: "read", category: "read" }), answer("a1", { error: "Provider refused" })], "error");
    const recap = recapOf(t[0]!, "/work")!;
    expect(recap.issues).toHaveLength(1);
    expect(recap.issues[0]?.id).toBe("answer-error:a1");
  });

  it("excludes quiet turns that have no evidence substantiated by tools or output", () => {
    const t = buildTurns([prompt("u", "hi"), answer("a", { text: "I'll look into it." })], "idle");
    expect(recapOf(t[0]!, "/work")).toBeNull();
  });

  it("makes pending prompt answers distinct from failed tool runs", () => {
    const request: ChatItem = { kind: "request", id: "request-1", request: { id: "request-1", kind: "confirm", title: "Allow network access?", message: "", options: ["Allow", "Deny"], createdAt: 100 } };
    const t = buildTurns([prompt("u", "ask"), tool("r", { name: "read", category: "read" }), request], "running");
    const recap = recapOf(t[0]!, "/work")!;
    expect(recap.pending[0]?.label).toBe("Allow network access?");
    expect(recap.issues).toHaveLength(0);
  });
});

describe("reading only fold boundaries", () => {
  it("keeps a line-limited code preview and full source untouched", () => {
    const code = Array.from({ length: 92 }, (_, i) => `const number${i} = ${i};`).join("\n");
    const preview = codeFold(code);
    expect(preview.available).toBe(true);
    expect(preview.folded).toHaveLength(code.split("\n").slice(0, 18).join("\n").length);
    expect(preview.folded).toContain("const number17 = 17;");
    expect(code).toContain("const number91 = 91;");
  });
  it("never truncates streamed answers and doesn't reduce coherent short replies", () => {
    expect(shouldReduceResponse("One concise explanation.")).toBe(false);
    expect(shouldReduceResponse(Array.from({ length: 32 }, (_, i) => `line ${i}`).join("\n"))).toBe(true);
  });
});
