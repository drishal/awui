import type { BackgroundJob, ChatItem } from "../../../src/shared/protocol.js";
import { chatJobs, FINISHED_SHOWN_MS, jobElapsed, jobStart, shownJobs, STALE_AFTER_MS, type ChatJob } from "../../../src/web/jobs.js";
import type { Fn, GoldenModule } from "./types.js";

const tool = (id: string, at: number | undefined, jobs: BackgroundJob[]): ChatItem => ({ kind: "tool", id, name: "bash", args: "{}", status: "done", output: "", truncated: false, category: "command", summary: "", paths: [], ...(at === undefined ? {} : { at }), jobs });
const job = (over: Partial<BackgroundJob>): BackgroundJob => ({ id: "bg_1", kind: "shell", status: "running", label: "npm run test:e2e", ...over });
const now = 10 * 3600_000;
const start = tool("t:a", 1000, [job({})]);
const folded = chatJobs([start, tool("t:b", 5000, [job({ label: "bg_1", widget: { title: "e2e", blocks: [] } })])]);
const boundary = [
  tool("t:a", now - 1000, [job({ id: "a", status: "done", endedAt: now - 500 })]),
  tool("t:b", now - 2000, [job({ id: "b" })]),
  tool("t:c", now - STALE_AFTER_MS - 1, [job({ id: "c" })]),
  tool("t:d", now - FINISHED_SHOWN_MS * 3, [job({ id: "d", status: "failed", endedAt: now - FINISHED_SHOWN_MS * 2 })]),
  tool("t:e", now - STALE_AFTER_MS, [job({ id: "e" })]),
  tool("t:f", now - STALE_AFTER_MS - 0.5, [job({ id: "f" })]),
  tool("t:g", now - FINISHED_SHOWN_MS, [job({ id: "g", status: "done", endedAt: now - FINISHED_SHOWN_MS })]),
  tool("t:h", 0, [{ id: "h", kind: "task", status: "stopped", label: "h", endedAt: now - 500 }]),
  tool("t:i", 0, [{ id: "i", kind: "shell", status: "done", label: "i", endedAt: now + 100 }]),
  tool("t:j", 0, [{ id: "j", kind: "shell", status: "running", label: "j", startedAt: now - 1 }]),
];
const all = chatJobs(boundary);
const firstSeen = chatJobs([tool("a", 100, [job({ id: "b", status: "done", label: "name" }), job({ id: "a" })]), tool("b", 200, [job({ id: "b", status: "running", label: "b" })])]);
const allJobs = [start, ...boundary, tool("z", 0, []), userItem()];
function userItem(): ChatItem { return { kind: "user", id: "u", text: "go" }; }
const cases: Array<[string, unknown[]]> = [
  ["chatJobs", [[]]], ["chatJobs", [[start, ...boundary]]], ["chatJobs", [[userItem()]]], ["chatJobs", [[tool("no-time", undefined, [job({})])]]],
  ...all.map((job): [string, unknown[]] => ["jobStart", [job]]),
  ...all.map((job): [string, unknown[]] => ["jobElapsed", [job, now]]),
  ...all.map((job): [string, unknown[]] => ["jobElapsed", [job, -10]]),
  ...folded.map((job): [string, unknown[]] => ["jobStart", [job]]),
  ...folded.map((job): [string, unknown[]] => ["jobElapsed", [job, 61000]]),
  ["chatJobs", [allJobs]],
  ...firstSeen.map((job): [string, unknown[]] => ["jobStart", [job]]), ["shownJobs", [firstSeen, now]],
];
for (const at of [now, now + FINISHED_SHOWN_MS - 1, now + FINISHED_SHOWN_MS, now - 500, now + STALE_AFTER_MS, -1]) cases.push(["shownJobs", [all, at]]);
export const golden: GoldenModule = { name: "jobs", fns: { chatJobs, jobStart, jobElapsed, shownJobs } as unknown as Record<string, Fn>, cases };
