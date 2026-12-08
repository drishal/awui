import { delegatedUsage } from "../../../src/web/context-insight.js";
import { asHarnessId, type DelegatedTaskView, type SessionUsage } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const usage = (over: Partial<SessionUsage> = {}): SessionUsage => ({ turns: 1, steps: 2, input: 20, cachedInput: 30, cacheWrite: 4, output: 10, cost: null, llmMs: null, ttftMs: null, tokensPerSecond: null, ...over });
const child = (id: string, state: DelegatedTaskView["state"], resultUsage: SessionUsage | null = usage()): DelegatedTaskView => ({
  id, parentChatId: "p", childChatId: id, title: id, harnessId: asHarnessId("omp"), model: null, role: "worker", profile: null, depth: 1,
  state, outcome: "done", createdAt: 1, endedAt: state === "result_available" ? 2 : null,
  activity: null, reviewable: false, asking: null,
  result: resultUsage === undefined ? null : { finalText: "result", error: null, usage: resultUsage },
});

export const golden: GoldenModule = {
  name: "context-insight",
  fns: { delegatedUsage: delegatedUsage } as unknown as Record<string, Fn>,
  cases: [
    ["delegatedUsage", [[]]],
    ["delegatedUsage", [[child("first", "result_available")]]],
    ["delegatedUsage", [[child("first", "result_available"), child("second", "result_available", usage({ input: 5, cachedInput: 7, output: 3, cacheWrite: 0, steps: 1 }))]]],
    ["delegatedUsage", [[child("first", "result_available"), child("working", "working", null), child("no-stats", "result_available", null)]]],
    ["delegatedUsage", [[child("working", "working", null), child("zero", "result_available", usage({ steps: 0, input: 0, cacheWrite: 0, cachedInput: 0, output: 0 }))]]],
    ["delegatedUsage", [[child("first", "working", null)]]],
    ["delegatedUsage", [[child("first", "result_available", usage({ childChatId: undefined } as never)), child("second", "result_available", usage({}))]]],
    ["delegatedUsage", [[child("empty", "result_available", usage({})).result === undefined ? child("empty", "result_available") : { ...child("empty", "result_available"), childChatId: null }]]],
  ],
};
