import { describe, expect, it } from "vitest";
import { delegatedUsage } from "../../src/web/context-insight.js";
import { asHarnessId, type DelegatedTaskView, type SessionUsage } from "../../src/shared/protocol.js";

const usage = (over: Partial<SessionUsage> = {}): SessionUsage => ({ turns: 1, steps: 2, input: 20, cachedInput: 30, cacheWrite: 4, output: 10, cost: null, llmMs: null, ttftMs: null, tokensPerSecond: null, ...over });
const child = (id: string, state: DelegatedTaskView["state"], resultUsage: SessionUsage | null = usage()): DelegatedTaskView => ({
  id, parentChatId: "p", childChatId: id, title: id, harnessId: asHarnessId("omp"), model: null, role: "worker", profile: null, depth: 1,
  state, outcome: "done", createdAt: 1, endedAt: state === "result_available" ? 2 : null,
  activity: null, reviewable: false, asking: null,
  result: resultUsage === undefined ? null : { finalText: "result", error: null, usage: resultUsage },
});

describe("delegated context usage", () => {
  it("adds only completed child sessions that actually report usage, and keeps cached input separately", () => {
    const metric = delegatedUsage([
      child("first", "result_available"),
      child("second", "result_available", usage({ input: 5, cachedInput: 7, output: 3, cacheWrite: 0, steps: 1 })),
      child("working", "working", null),
      child("no-stats", "result_available", null),
    ])!;
    expect(metric).toEqual({ children: 2, tokens: 79, cachedInput: 37, childSessionIds: ["first", "second"] });
  });

  it("does not disguise unfinished or unreported child activity as zero", () => {
    expect(delegatedUsage([child("working", "working", null), child("zero", "result_available", usage({ steps: 0, input: 0, cacheWrite: 0, cachedInput: 0, output: 0 }))])).toBeNull();
    expect(delegatedUsage([])).toBeNull();
  });
});
