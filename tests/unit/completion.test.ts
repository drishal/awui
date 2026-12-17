import { describe, expect, it } from "vitest";
import { completionTransition } from "../../src/web/completion.js";

describe("task completion", () => {
  it("plays exactly once when a live incomplete row finishes", () => {
    expect(completionTransition("in_progress", "completed").phase).toEqual({ check: true, strike: true });
    expect(completionTransition("completed", "completed", true).phase).toEqual({ check: true, strike: true });
  });
  it("history, a mount already done, and undo never replay the finish", () => {
    expect(completionTransition("pending", "done").phase).toEqual({ check: true, strike: true });
    expect(completionTransition("done", "done").phase).toEqual({ check: false, strike: false });
    expect(completionTransition("completed", "in_progress", true)).toEqual({ phase: { check: false, strike: false }, drawn: false });
  });
  it("cancel rows stop rather than being marked complete", () => {
    expect(completionTransition("in_progress", "cancelled").phase).toEqual({ check: false, strike: false });
  });
});
