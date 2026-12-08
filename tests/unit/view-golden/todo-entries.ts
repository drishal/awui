import { todoEntries } from "../../../src/shared/todo-entries.js";
import type { Fn, GoldenModule } from "./types.js";

const argumentsToCheck: unknown[] = [
  null, {}, [], { todos: [] }, { todos: [{ content: "write tests", status: "in_progress" }, { text: "run them", status: "done" }, { title: "later", status: "cancel" }] },
  { todos: [{ content: "done", status: "completed" }, { content: "done", status: "complete" }, { content: "go", status: "progress" }, { content: "go", status: "doing" }, { content: "go", status: "active" }, { content: "go", status: "abandon" }, { content: "go", status: "skip" }, { content: "go", status: "pending" }, { content: "go" }, { content: "go", status: null }, { content: "go", status: 3 }, { content: "go", status: true }] },
  { todos: [{ content: 1 }, { content: true }, { content: ["a", 2] }, { content: { x: 1 } }, { content: null }, 2, null] },
  { todos: { content: "not an array" } }, { todos: [] }, { ops: [] }, { ops: [{ op: "done", task: "port" }, { op: "start", text: "test" }, { op: "skip", task: "old" }] },
  { ops: [{ op: "completes", task: "all" }, { op: "progressing", task: "next" }, { op: "drop", task: "old" }, { op: "remove", task: "other" }, { op: "cancel", task: "other" }, { op: "other", task: "keep" }] },
  { op: "done", task: "implicit" }, { op: "start", text: "implicit" }, { op: "cancel", task: "implicit" }, { op: "other", task: "implicit" },
  { list: [{ phase: "Check", items: ["typecheck", "tests"] }, { items: ["ship"] }] }, { items: ["one", "two"], phase: "Work" },
  { list: [] }, { items: [] }, { op: "done" }, { op: "done", task: 1 }, { op: "done", text: true },
  { ops: [null, 3, { op: "done", task: "valid" }] }, { ops: {} }, { ops: { op: "done", task: "not an array" } },
  { list: [null, 2, { phase: "Gates", items: [] }] }, { items: [], phase: "Gates" }, { op: "done", task: "" }, { op: "done", text: "" },
  { todos: [{ content: "Precedence", text: "not this one", title: "nor this", status: "done" }] },
  { todos: [{ text: "text wins", title: "title loses", status: "skip" }] },
  { todos: [{ content: "whole wins", status: "done" }], op: "done", task: "operation loses" },
  { list: [{ phase: 1, items: ["phase omitted"] }] }, { list: [{ phase: "Gates", items: [1, true, null, { x: 1 }] }] },
  { op: "done", task: "valid", items: ["not this"] }, { op: "done", task: "valid", list: [{ items: ["not this"] }] },
  { list: [{ items: ["one"], phase: "First" }, { items: ["two"], phase: "Second" }] },
  { items: ["no explicit op"], phase: "Phase" },
  { todos: [{ content: "Uppercase", status: "DONE" }, { content: "Camel", status: "inProgress" }, { content: "Quiet", status: "" }] },
  { op: "complete", task: "Closed" }, { op: "abandon", task: "Pending operation keeps pending" },
  { ops: [{ op: "done", task: "A" }, null, { op: "update", task: "B" }] },
];
const cases: Array<[string, unknown[]]> = argumentsToCheck.map((args) => ["todoEntries", [args]]);
export const golden: GoldenModule = { name: "todo-entries", fns: { todoEntries } as unknown as Record<string, Fn>, cases };
