import { isActive, isDone, jobIdsIn, roman, todoTree } from "../../../src/web/todo-tree.js";
import type { Fn, GoldenModule } from "./types.js";

const tasks = [
  { phase: "Gates", text: "typecheck", status: "completed" },
  { phase: "Gates  ", text: "test:e2e:fast", status: "in_progress" },
  { phase: "Gates", text: "unit", status: "done" },
  { phase: "Smoke", text: "real pi", status: "pending" },
  { phase: " ", text: "none", status: "active" },
  { text: "flat", status: "doing" },
  { phase: "Smoke", text: "again", status: "cancelled" },
];
const cases: Array<[string, unknown[]]> = [
  ["todoTree", [tasks]], ["todoTree", [[]]],
  ["todoTree", [[{ text: "a", status: "completed" }, { text: "b", status: "pending" }]]],
  ["todoTree", [[{ phase: "A", text: "a", status: "done" }, { text: "b", status: "pending" }, { phase: "A", text: "c", status: "pending" }]]],
  ...[0, 1, 2, 3, 4, 5, 9, 10, 14, 19, 20, 39, 40, 49, 99, 100].map((n): [string, unknown[]] => ["roman", [n]]),
  ...["done", "complet", "complete", "completed", "DONE", "progress", "in_progress", "active", "inactive", "doing", "pending", ""].map((status): [string, unknown[]] => ["isDone", [status]]),
  ...["done", "complete", "progress", "in_progress", "active", "inactive", "doing", "pending", ""].map((status): [string, unknown[]] => ["isActive", [status]]),
];
for (const [text, known] of [
  ["test:e2e:fast (running as bg_19), then bg_2 and bg_19", ["bg_19", "bg_2"]],
  ["bg_7 is not one of ours", ["bg_19"]],
  ["bg-2 bg_2", ["bg-2", "bg_2"]],
  ["dbg_19 bg_190 xbg_2 bg_2x", ["bg_19", "bg_2"]],
  ["ébg_19漢bg_2", ["bg_19", "bg_2"]],
  ["(bg-2),[bg_19]", ["bg-2", "bg_19"]],
  ["bg_ bg- bg-0", ["bg_", "bg-", "bg-0"]],
  ["BG_19", ["BG_19"]],
  ["", ["bg_1"]],
] as const) cases.push(["jobIdsIn", [text, known]]);
export const golden: GoldenModule = { name: "todo-tree", fns: { todoTree, roman, isDone, isActive, jobIdsIn: (text: string, known: string[]) => jobIdsIn(text, new Set(known)) } as unknown as Record<string, Fn>, cases };
