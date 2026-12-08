import { asHarnessId, type DelegatedOutcome, type DelegatedTaskView } from "../../../src/shared/protocol.js";
import { guardWords, hostBadge, metaText, reviewActions, reviewWords, scopeWords, stateClass, stateWords, taskElapsed, taskLine, tasksMeta } from "../../../src/web/delegated-tasks.js";
import type { Fn, GoldenModule } from "./types.js";

const task = (over: Partial<DelegatedTaskView> = {}): DelegatedTaskView => ({ id: "ab12", parentChatId: "parent", childChatId: "child", title: "Review the parser", harnessId: asHarnessId("pi"), model: null, role: "", profile: null, depth: 1, state: "working", outcome: null, createdAt: 1000, endedAt: null, activity: null, result: null, asking: null, scope: null, reviewable: false, ...over });
const name = (id: string) => ({ pi: "Pi", omp: "omp" })[id] ?? id;
const variants = [
  task(), task({ state: "waiting_for_user" }), task({ state: "waiting_for_children" }),
  ...(["done", "failed", "cancelled", "interrupted", null] as Array<DelegatedOutcome | null>).map((outcome) => task({ state: "result_available", outcome })),
  task({ model: "claude-sonnet-4-5", role: "review" }),
  task({ model: "claude-sonnet-4-5-20250929", role: "test", profile: "careful-reviewer-profile" }),
  task({ model: "claude-sonnet-4-5-20250929-with-a-long-tail", role: "test" }),
  task({ profile: "reviewer" }), task({ harnessId: asHarnessId("dsh") }), task({ host: "lab-vm-3" }), task({ host: "lab-vm-3", model: "claude-sonnet-4-5" }),
  task({ model: "a-model", role: "a-very-long-role-name-that-does-not-fit-the-budget" }),
  task({ asking: "Allow tool: bash" }), task({ activity: "Reading src/app.ts" }),
  task({ result: { finalText: "\n\nEcho: hello\nmore", error: null, usage: null } }),
  task({ result: { finalText: "", error: "Cancelled by the parent", usage: null } }),
  task({ result: { finalText: "   \nnext  \nthird", error: null, usage: null } }),
  task({ scope: { globs: ["src/**", "docs/*.md"], scratchDir: null, attempted: 0, blocked: 0, landed: 0, recent: [] } }),
  task({ scope: { globs: [], scratchDir: ".awui/scratch/ab12", attempted: 0, blocked: 0, landed: 0, recent: [] } }),
  task({ scope: { globs: [], scratchDir: null, attempted: 3, blocked: 2, landed: 1, recent: ["write unsafe-outside.ts"] } }),
  task({ scope: { globs: [], scratchDir: null, attempted: 1, blocked: 0, landed: 0, recent: [] } }),
  task({ role: "réview 😀 profile long enough to crop at the boundary", model: "model" }),
];
const cases: Array<[string, unknown[]]> = variants.flatMap((task): Array<[string, unknown[]]> => [
  ["hostBadge", [task]], ["metaText", [task]], ["stateClass", [task]], ["stateWords", [task]], ["taskLine", [task]], ["taskElapsed", [task, 60000]], ["scopeWords", [task]], ["guardWords", [task]],
]);
for (const tasks of [[], variants, [task({ state: "result_available", outcome: "failed" })]]) cases.push(["tasksMeta", [tasks]]);
for (const facts of [
  { review: null, appliedAt: null, discardedAt: null, headsMatch: true, reason: null },
  { review: null, appliedAt: null, discardedAt: null, headsMatch: false, reason: "lead_moved" },
  { review: null, appliedAt: null, discardedAt: null, headsMatch: null, reason: null },
  { review: null, appliedAt: null, discardedAt: null, headsMatch: false, reason: null },
  { review: { decision: "apply", note: "", by: "local", at: 5 }, appliedAt: 5, discardedAt: null, headsMatch: true, reason: null },
  { review: { decision: "discard", note: "", by: "local", at: 6 }, appliedAt: null, discardedAt: 6, headsMatch: true, reason: null },
  { review: { decision: "discard", note: "", by: "local", at: 6 }, appliedAt: null, discardedAt: 6, headsMatch: false, reason: null },
]) for (const fn of ["reviewWords", "reviewActions"]) cases.push([fn, [facts]]);
export const golden: GoldenModule = { name: "delegated-tasks", fns: { hostBadge, metaText: (task: DelegatedTaskView) => metaText(task, name), stateClass, stateWords, taskLine, taskElapsed, tasksMeta, scopeWords, guardWords, reviewWords, reviewActions } as unknown as Record<string, Fn>, cases };
