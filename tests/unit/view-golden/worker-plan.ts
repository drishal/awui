import { planTaskIdSchema, workerPlanSchema, workerProposalSchema, workerTaskSchema, MAX_PLAN_TASKS, MAX_PLAN_WORKERS, MAX_PLAN_WRITE_SCOPES } from "../../../src/shared/worker-plan.js";
import type { GoldenModule } from "./types.js";

const task = (extra: Record<string, unknown> = {}) => ({ id: "a", prompt: "Do work", ...extra });
const proposal = (extra: Record<string, unknown> = {}) => ({ title: "Plan", tasks: [task()], maxParallel: 2, ...extra });
const plan = (extra: Record<string, unknown> = {}) => ({ ...proposal(), id: "abcdef12", status: "draft", createdAt: 0, updatedAt: 0, note: null, taskIds: { a: "beef" }, ...extra });
const result = (schema: { safeParse: (value: unknown) => unknown }, value: unknown) => {
  const parsed = schema.safeParse(value) as { success: boolean; data?: unknown; error?: { issues: Array<{ path: PropertyKey[] }> } };
  return parsed.success ? { success: true, data: parsed.data } : { success: false, paths: parsed.error?.issues.map((issue) => issue.path) };
};
const ids = ["a", "A", "a-b0", "a".repeat(48), "a".repeat(49), "", "1", "é", "a_b", "a b", "a.b", "éabc", null, undefined, 0];
const taskInputs: unknown[] = [
  task(), task({ title: " Title ", prompt: " Do work " }), task({ dependsOn: ["b", "B-2"], writeScope: [" src/** ", "README.md"] }),
  task({ harness: "pi", model: "anthropic/m", isolation: "worktree" }), task({ title: " " }), task({ harness: " " }), task({ model: "" }),
  task({ id: "1" }), task({ id: "a_b" }), task({ prompt: " " }), task({ prompt: "x".repeat(32_001) }), task({ title: "x".repeat(121) }),
  task({ dependsOn: null }), task({ dependsOn: ["1"] }), task({ dependsOn: Array.from({ length: 17 }, () => "a") }),
  task({ writeScope: null }), task({ writeScope: ["", " ", "a\0b", "x".repeat(257)] }), task({ writeScope: Array.from({ length: 65 }, () => "src") }),
  task({ isolation: "shared" }), task({ isolation: null }), task({ extra: true }), { ...task(), id: null }, null, [], "task",
];
const proposalInputs: unknown[] = [
  proposal(), proposal({ title: " Plan ", tasks: [task({ prompt: " x " })] }), proposal({ maxParallel: 1 }), proposal({ maxParallel: 4 }),
  proposal({ maxParallel: 0 }), proposal({ maxParallel: 5 }), proposal({ maxParallel: 1.5 }), proposal({ maxParallel: "2" }),
  proposal({ tasks: [] }), proposal({ tasks: Array.from({ length: 17 }, () => task()) }), proposal({ tasks: [task({ id: "bad id" })] }),
  proposal({ title: " " }), proposal({ title: "x".repeat(161) }), proposal({ extra: true }), null,
];
const planInputs: unknown[] = [
  plan(), ...["running", "review", "done", "failed", "cancelled"].map((status) => plan({ status })),
  plan({ id: "ABCDEF12" }), plan({ id: "abc" }), plan({ status: "OPEN" }), plan({ createdAt: -1 }), plan({ updatedAt: 1.5 }),
  plan({ note: "a note" }), plan({ note: "x".repeat(1001) }), plan({ taskIds: { a: "beef", b: "1234567890abcdef" } }),
  plan({ taskIds: { a: "ABC" } }), plan({ taskIds: [] }), plan({ extra: true }), plan({ tasks: [task({ dependsOn: undefined, writeScope: undefined })] }), null,
];
const cases: Array<[string, unknown[]]> = [
  ["constants", []], ...ids.map((id): [string, unknown[]] => ["planTaskId", [id]]),
  ...taskInputs.map((input): [string, unknown[]] => ["workerTask", [input]]),
  ...proposalInputs.map((input): [string, unknown[]] => ["workerProposal", [input]]),
  ...planInputs.map((input): [string, unknown[]] => ["workerPlan", [input]]),
];
export const golden: GoldenModule = { name: "worker-plan", fns: { constants: () => ({ MAX_PLAN_TASKS, MAX_PLAN_WORKERS, MAX_PLAN_WRITE_SCOPES }), planTaskId: (value: unknown) => result(planTaskIdSchema, value), workerTask: (value: unknown) => result(workerTaskSchema, value), workerProposal: (value: unknown) => result(workerProposalSchema, value), workerPlan: (value: unknown) => result(workerPlanSchema, value) }, cases };
