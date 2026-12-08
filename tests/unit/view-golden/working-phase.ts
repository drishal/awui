import type { ChatItem, ToolItem } from "../../../src/shared/protocol.js";
import { buildTurns, type Turn } from "../../../src/web/turns.js";
import * as phase from "../../../src/web/working-phase.js";
import type { GoldenModule } from "./types.js";

const user: ChatItem = { kind: "user", id: "u", text: "go", at: 1 };
const assistant = (extra: Record<string, unknown> = {}): ChatItem => ({ kind: "assistant", id: `a-${Object.keys(extra).join("-")}`, text: "", thinking: "", streaming: true, ...extra });
const bash = (status: ToolItem["status"], command: string): ChatItem => ({ kind: "tool", id: `t-${command}`, name: "bash", args: JSON.stringify({ command }), status, output: "", truncated: false, category: "command", summary: command, paths: [] });
const request = (outcome?: string): ChatItem => ({ kind: "request", id: "r1", request: { id: "req1", kind: "confirm", title: "Allow tool: read", createdAt: 1 }, ...(outcome ? { outcome } : {}) });
const turn = (items: ChatItem[], status: "running" | "idle" = "running") => buildTurns([user, ...items], status)[0]!;
const cases: Array<[string, unknown[]]> = [];
for (const [label, items, status] of [
  ["empty", []],
  ["thinking", [assistant({ thinking: "Let me look" })]],
  ["running", [assistant({ streaming: false, thinking: "x" }), bash("running", "npm test")]],
  ["newest", [bash("done", "ls"), bash("running", "npm run lint"), bash("running", "npm test")]],
  ["settled", [bash("done", "ls"), assistant({ streaming: false })]],
  ["writing", [bash("done", "ls"), assistant({ text: "Here is" })]],
  ["waiting", [request()]],
  ["waiting running", [bash("running", "npm test"), request()]],
  ["answered", [request("Approved")]],
] as Array<[label: string, items: ChatItem[], status?: "running" | "idle"]>) {
  const value = turn(items, status);
  cases.push(["waitingOnYou", [value]], ["workingPhase", [value, "/p"]]);
}
const tool = (name: string, category: ToolItem["category"], args: Record<string, unknown> = {}, extra: Partial<ToolItem> = {}): Turn => turn([{ kind: "tool", id: `call-${name}`, name, args: JSON.stringify(args), status: "running", output: "", truncated: false, category, summary: "", paths: [], ...extra }]);
const calls: Turn[] = [
  tool("read", "read", { path: "/p/src/a.ts" }, { paths: ["/p/src/a.ts"] }),
  tool("edit", "edit", { path: "/p/src/a.ts" }, { paths: ["/p/src/a.ts"] }),
  tool("write", "write", { path: "/p/notes/a.md" }, { paths: ["/p/notes/a.md"] }),
  tool("grep", "search", { pattern: "quokka", path: "/p/src" }, { paths: ["/p/src"] }),
  tool("bash", "command", { command: "# build docs\ncd \"/p\" && npm test && echo done" }, { summary: "npm test" }),
  tool("web_fetch", "web", { url: "https://example.com/docs/start/?q=1" }),
  tool("web_search", "web", { query: "rust ownership" }),
  tool("mcp__tracker__listIssues", "other"),
  tool("TodoWrite", "other", { todos: [{ content: "Read", status: "completed" }] }, { toolKind: "todo" }),
  tool("todo", "other", { action: "update", id: 2, status: "in_progress" }, { toolKind: "todo" }),
  tool("todo", "other", { action: "create", subject: "Read the code" }, { toolKind: "todo" }),
  tool("ExitPlanMode", "other", {}, { toolKind: "plan" }),
  tool("render_html", "other", {}, { toolKind: "render", htmlRender: { id: "r", title: "A report", height: 400 } }),
  tool("delegate_task", "agent", { harness: "claude", title: "Read the sessions" }),
  tool("thread_wait", "agent", { taskIds: ["t1", "t2"] }),
  tool("delegate_task", "agent", { goal: "Read the sessions" }),
  tool("Task", "agent", {}, { summary: "Review the code", subagents: { runs: [{ id: "1", agent: "scout", status: "running" }] } as ToolItem["subagents"] }),
  tool("wait", "other", {}, { toolKind: "job", jobs: [{ id: "bg1", title: "Run the suite", status: "running" }] as ToolItem["jobs"] }),
  tool("bg_task", "other", { action: "spawn" }, { toolKind: "job", jobs: [{ id: "bg2", title: "Run the suite", label: "Tests", status: "running" }] as ToolItem["jobs"] }),
  tool("codemode", "other", { code: "// Find the sessions\nconst x = await tools.read({path: 'x'});" }, { toolKind: "script" }),
  tool("ask", "other", {}, { toolKind: "ask" }),
];
for (const value of calls) cases.push(["workingPhase", [value, "/p"]]);
for (const [last, now, hold] of [[0, 5000], [1000, 1200], [1000, 1700], [1000, 1400, 100], [1000, 1400, 0], [0, 5000, 200]] as const) {
  cases.push(["phaseDelay", [...(hold === undefined ? [last, now] : [last, now, hold])]]);
}

export const golden: GoldenModule = { name: "working-phase", fns: phase as unknown as Record<string, (...args: never[]) => unknown>, cases };
