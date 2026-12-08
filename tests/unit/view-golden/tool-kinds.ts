import type { ChatItem, ScriptCall, ToolCategory, ToolItem } from "../../../src/shared/protocol.js";
import { iconStack, monogram, rowMark, scriptCallChips, scriptLeadChip, serverHue, toolKind, toolKinds, usedLabel } from "../../../src/web/tool-kinds.js";
import type { Fn, GoldenModule } from "./types.js";

const tool = (name: string, category: ToolCategory = "other", over: Partial<ToolItem> = {}): ToolItem => ({ kind: "tool", id: name, name, args: "{}", status: "done", output: "", truncated: false, category, summary: "", paths: [], ...over });
const cases: Array<[string, unknown[]]> = [];
for (const item of [
  tool("read", "read"), tool("mcp__linear__list_issues", "other"), tool("mcp__github__get_pr", "search"), tool("mcp____private", "other"),
  tool("awui-r-0123456789abcdef_render_html"), tool("awui-o-0123456789abcdef_delegate_task"), tool("awui-o-0123456789abcdef_task_status"),
  tool("awui-r-INVALID_render_html"), tool("awui-o-abc_"), tool("delegate_task"), tool("mcp__awui-orchestrate__thread_wait"), tool("mcp__awui-orchestrate__"),
  tool("codemode", "other", { script: { calls: [] } }), tool("custom", "other", { toolKind: "script" }),
  tool("eval", "other", { subagents: { runs: [] } }), tool("todo"), tool("TodoWrite"), tool("ExitPlanMode"), tool("plan_mode_complete"), tool("update_plan"),
  tool("explain"), tool("task", "agent", { toolKind: "agent" }), tool("mcp__linear__list_issues", "search", { toolKind: "mcp:linear" }),
  tool("read", "read", { toolKind: "test" }), tool("custom", "other", { toolKind: "job" }), tool("custom", "other", { toolKind: "render" }),
  tool("bash", "command", { args: '{"command":"npm test"}', output: " Test Files  1 passed (1)\n      Tests  3 passed (3)\n   Duration  200ms" }),
  tool("bash", "command", { output: "hello, all tests passed I think" }),
  tool("bash", "command", { output: "Tests: 1 failed, 2 passed, 3 total" }),
  tool("bash", "command", { output: " 27 passed (1.2m)\n 1 failed" }),
  tool("bash", "command", { output: " 1 failed" }),
  tool("bash", "command", { output: "===== 1 failed, 2 passed in 0.12s =====" }),
  tool("bash", "command", { output: "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out" }),
  tool("bash", "command", { output: "--- FAIL: TestOne (0.01s)" }),
  tool("bash", "command", { output: "ok pkg 1.2s" }),
  tool("bash", "command", { output: " 1 passed" }),
  tool("bash", "command", { output: " 1 passed (1.2m)" }),
  tool("bash", "command", { output: "FAIL pkg 0.5s" }),
  tool("bash", "command", { output: "\u001b[31mtest result: ok. 2 passed; 0 failed\u001b[0m" }),
  tool("bash", "command", { output: "Tests  3 passed (3)", status: "running" }),
  tool("todo", "other", { plan: "# Plan" }),
]) for (const fn of ["toolKind", "rowMark", "scriptCallChips", "scriptLeadChip"]) cases.push(fn === "rowMark" ? [fn, [toolKind(item)]] : [fn, [item]]);
const calls: ScriptCall[] = (["read", "edit", "write", "command", "search", "agent", "web", "web", "other"] as ToolCategory[]).map((category, index) => ({ id: String(index), name: `call-${index}`, args: index === 6 ? '{"url":"https://example.com"}' : index === 7 ? '{"query":"rust"}' : "{}", status: "done", category, summary: "", paths: [] }));
const script = tool("codemode", "other", { toolKind: "script", script: { calls } });
for (const item of [script, tool("codemode", "other", { script: { calls: [] } })]) for (const fn of ["scriptCallChips", "scriptLeadChip"]) cases.push([fn, [item]]);
for (const items of [
  [tool("read", "read"), tool("bash", "command"), tool("read", "read"), tool("grep", "search"), tool("bash", "command")],
  [tool("mcp__linear__list_issues"), tool("mcp__github__get_pr"), tool("mcp__linear__get_issue"), tool("lsp")],
  [{ kind: "notice", id: "n", level: "info", text: "x" } as ChatItem],
  [tool("todo"), tool("TodoWrite")],
]) cases.push(["toolKinds", [items]]);
const chips = ["a", "b", "c", "d", "e"].map((key) => ({ key, category: "other" }));
for (const max of [0, 1, 2, 3, 5]) cases.push(["iconStack", [chips, max]]);
for (const server of ["linear", "git-hub", "context7", "", "?", "-", "git--hub", "møre tools", "服务器 china", "😀-one", "one😀two", "123 abc", "one two three", "Git_Hub"]) for (const fn of ["monogram", "serverHue"]) cases.push([fn, [server]]);
for (const n of [0, 1, 2, 6]) cases.push(["usedLabel", [n]]);
export const golden: GoldenModule = { name: "tool-kinds", fns: { toolKind, rowMark: ({ category, test, plan, script }: { category: ToolCategory; test?: boolean; plan?: boolean; script?: boolean }) => rowMark({ category, test, plan, script, key: "" }), scriptCallChips, scriptLeadChip, toolKinds, iconStack, monogram, serverHue, usedLabel } as unknown as Record<string, Fn>, cases };
