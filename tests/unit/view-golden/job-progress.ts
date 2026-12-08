import type { ChatItem, SubagentRun, ToolItem } from "../../../src/shared/protocol.js";
import { jobLine, jobProgress } from "../../../src/web/job-progress.js";
import type { Fn, GoldenModule } from "./types.js";

const run = (id: string, status: SubagentRun["status"]): SubagentRun => ({ id, agent: "scout", task: "t", status });
const tool = (id: string, runs: SubagentRun[], background = false, status: ToolItem["status"] = "running"): ChatItem => ({ kind: "tool", id, name: "task", args: "{}", status, output: "", truncated: false, category: "agent", summary: "", paths: [], subagents: { runs, ...(background ? { background: true } : {}) } });
const user = (id: string): ChatItem => ({ kind: "user", id, text: "go" });
const live = [tool("t1", [run("a", "running"), run("b", "pending")]), tool("t2", [run("c", "done"), run("d", "running")])];
const queued = jobProgress([tool("t1", [run("a", "pending"), run("b", "pending")], true)], true)!;
const cases: Array<[string, unknown[]]> = [
  ["jobProgress", [[]]], ["jobProgress", [[tool("t1", [])]]], ["jobLine", [queued]],
];
for (const [items, busy] of [
  [live, true], [live, false],
  [[tool("t1", [run("a", "running")], true, "done")], true],
  [[tool("t1", [run("a", "running")], true, "done")], false],
  [[tool("t1", [run("a", "pending"), run("b", "pending")], true)], true],
  [[tool("old1", [run("a", "failed"), run("b", "failed")], false, "done"), tool("old2", [run("c", "done")], false, "done"), tool("now", [run("d", "running")])], true],
  [[user("u1"), tool("t1", [run("a", "running")])], true],
  [[user("u1"), tool("t1", [run("a", "running")])], false],
  [[user("u1"), tool("t1", [run("a", "running")], false, "done")], true],
  [[user("u1"), tool("t1", [run("a", "running")], true, "done")], false],
  [[user("u1"), tool("t1", [run("a", "running")], true, "done"), user("u2")], false],
  [[tool("t1", [run("a", "failed"), run("b", "stopped"), run("c", "pending"), run("d", "running")])], true],
] as const) cases.push(["jobProgress", [items, busy]]);
for (const progress of [jobProgress(live, true)!, { total: 6, running: 2, queued: 1, done: 1, failed: 1, stopped: 1, active: 3, mode: "background" as const }, { total: 1, running: 0, queued: 1, done: 0, failed: 0, stopped: 0, active: 1, mode: "inline" as const }]) cases.push(["jobLine", [progress]]);
export const golden: GoldenModule = { name: "job-progress", fns: { jobProgress: (items: ChatItem[], busy = true) => jobProgress(items, busy), jobLine } as unknown as Record<string, Fn>, cases };
