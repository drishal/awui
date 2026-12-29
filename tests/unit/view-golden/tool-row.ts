import type { ScriptCall, ToolCategory, ToolItem } from "../../../src/shared/protocol.js";
import { readFileSync, readdirSync } from "node:fs";
import { toolFacts, toolArgs, testProgress, progressRest } from "../../../src/shared/output-facts.js";
import { awuiDelegation, callDuration, callTime, changeFact, commandLine, echoesDiff, errorLine, isPlanCall, isScriptCall, orchestrationTool, scriptCallKinds, scriptCallSentence, scriptFacts, scriptPurpose, scriptSource, scriptSummary, TOOK_AFTER_MS, toolSentence, toolWords } from "../../../src/shared/tool-row.js";
import type { Fn, GoldenModule } from "./types.js";

const WS = "/home/me/proj";
const tool = (name = "read", category: ToolCategory = "read", over: Partial<ToolItem> = {}): ToolItem => ({ kind: "tool", id: "t1", name, category, args: "{}", status: "done", output: "", truncated: false, summary: "", paths: [], ...over });
const args = (a: unknown) => JSON.stringify(a);
const call = (id: string, category: ToolCategory, a: unknown, over: Partial<ScriptCall> = {}): ScriptCall => ({ id, name: category === "command" ? "bash" : category, category, args: args(a), summary: "", paths: [], status: "done", ...over });
const script = (calls: ScriptCall[], over: Partial<ToolItem> = {}) => tool("codemode", "other", { toolKind: "script", args: "// Find the order\nconst a = await read()", script: { calls }, ...over });
const read = (id: string, path: string, over: Partial<ScriptCall> = {}) => call(id, "read", { path }, over);
const bash = (id: string, command: string, over: Partial<ScriptCall> = {}) => call(id, "command", { command }, over);
const grep = (id: string, pattern: string, over: Partial<ScriptCall> = {}) => call(id, "search", { pattern }, over);
const list: ToolItem[] = [
  tool(), tool("read", "read", { status: "running" }), tool("read", "read", { status: "error", output: "\nENOENT: no such file\nat x" }),
  tool("read", "read", { paths: [`${WS}/src/app.ts`], output: "a\nb\nc\n" }), tool("read", "read", { paths: [`${WS}/src/app.ts`], output: "a\nb\nc\n", truncated: true }), tool("read", "read", { paths: ["/etc/hosts"], output: "", status: "error" }),
  tool("grep", "search", { args: args({ pattern: "quokka", path: `${WS}/src` }), output: "src/a.ts:1:quokka\nsrc/b.ts:2:quokka\n" }), tool("grep", "search", { args: args({ query: "clock", path: "." }), output: "x\n" }), tool("grep", "search", { args: args({ regex: "" }), summary: "fallback", status: "running" }),
  tool("grep", "search", { args: args({ glob: "*.rs", directory: `${WS}/src` }), truncated: true, output: "src/a:1:x" }), tool("grep", "search", { args: args({ q: "q", dir: `${WS}/src` }), status: "error", output: "denied: no access" }), tool("grep", "search", { args: args({ pattern: "root", path: WS }) }),
  tool("edit", "edit", { paths: [`${WS}/src/turns.ts`], diffStat: { added: 12, removed: 3 } }), tool("edit", "edit", { paths: [`${WS}/src/turns.ts`], diff: { lines: [], added: 0, removed: 2 }, status: "running" }), tool("write", "write", { paths: [`${WS}/notes.md`], diffStat: { added: 4, removed: 3 } }), tool("write", "write", { paths: [] }),
  tool("bash", "command", { args: args({ command: "npm test" }), output: "a\nb" }), tool("bash", "command", { args: args({ command: "npm test" }), status: "running" }), tool("bash", "command", { args: args({ cmd: "# comment\npwd" }), exitCode: 0 }), tool("bash", "command", { args: args({ script: "echo yes" }), exitCode: 2 }), tool("bash", "command", { args: args({ input: "ls -la" }), status: "error", exitCode: 1, output: "boom" }),
  tool("bash", "command", { args: "not json", summary: "ls -la" }), tool("BashOutput", "command", { args: args({ shell_id: "abc" }), output: "one line\n" }), tool("bash", "command", { args: args({ command: "cd /home/me && git status" }) }), tool("bash", "command", { args: args({ command: 'cd "/tmp/a b"; cd src && ls' }) }),
  tool("web_fetch", "web", { args: args({ url: "https://example.com/docs/listen/?x=1#top" }) }), tool("web_fetch", "web", { args: args({ urls: ["ftp://example.org/a", "https://example.net/b"] }), status: "running" }), tool("web_search", "web", { args: args({ query: "quokka facts" }) }), tool("web_search", "web", { args: args({ queries: [" quokka birds "] }), status: "error" }), tool("web_search", "web", { summary: "summary" }),
  tool("mcp__linear__list_issues", "other"), tool("mcp__linear__list_issues", "other", { status: "running" }), tool("mcp__github__getPullRequest", "other", { status: "error" }), tool("subagent", "agent"), tool("lspDiagnostics", "other", { output: "a\nb" }),
  tool("subagent", "agent", { subagents: { runs: [{ id: "1", agent: "scout", task: "t", status: "done" }, { id: "2", agent: "worker", task: "t", status: "failed" }, { id: "3", agent: "scout", task: "t", status: "running" }, { id: "4", agent: "fourth", task: "t", status: "pending" }] } }),
  tool("TodoWrite", "other", { args: args({ todos: [{ content: "a", status: "completed" }, { content: "b", status: "pending" }] }) }),
  tool("todo_write", "other", { args: args({ ops: [{ op: "done", task: "a" }] }) }), tool("ExitPlanMode", "other", { plan: "# Plan" }), tool("plan_mode_complete", "other", { status: "running" }),
  ...["create", "update", "list", "get", "delete", "clear", "rewind"].map((action) => tool("todo", "other", { args: args({ action, id: 2, status: "in_progress", subject: "Ship it" }) })),
  tool("todo", "other", { args: args({ action: "create", tasks: [{ subject: "a" }, { subject: "b" }] }) }), tool("todo", "other", { args: args({ action: "create", subject: "one" }) }), tool("bg_status", "other", { args: args({ action: "list" }) }),
  tool("ask", "other"), tool("ask", "other", { toolKind: "ask", status: "error" }), tool("custom", "other", { toolKind: "ask" }),
  tool("render_html", "other", { htmlRender: { id: "r", title: "A report", height: 200 } }),
  script([]), script([], { script: { calls: [], dropped: 3 } }), tool("codemode", "other", { args: "not json" }), tool("codemode", "other", { args: args({ code: "// @options: {}\nconsole.log(1)" }) }), tool("codemode", "other", { args: args({ code: "//\n/* heading */\n/* still heading */" }), script: { calls: [] } }),
  script([read("1", `${WS}/src/app.ts`)]), script([read("1", `${WS}/src/app.ts`, { status: "running" })]), script([read("1", `${WS}/src/app.ts`, { status: "error", error: "ENOENT: no such file" })]), script([read("1", `${WS}/src/app.ts`)], { status: "running" }),
  script([bash("1", "grep -rn listen src"), bash("2", "cat README.md")]), script([bash("1", "grep a"), bash("2", "cat b")], { status: "running" }), script([bash("1", "grep a"), bash("2", "cat b")], { status: "error" }),
  script([read("1", `${WS}/src/app.ts`), read("2", `${WS}/src/shared/tool-row.ts`)]), script([grep("1", "foo"), grep("2", "bar")]),
  script(["grep a", "cat b", "ls c", "rg d", "wc e", "sed f"].map((command, i) => bash(String(i), command))), script([bash("1", `${"x".repeat(40)} a`), bash("2", `${"y".repeat(40)} b`)]), script(["ls a", "ls b", "ls c", "ls d", "ls e"].map((command, i) => bash(String(i), command))),
  script([grep("1", "sortSessions"), read("2", `${WS}/src/web/session-order.ts`), read("3", `${WS}/tests/unit/session-order.test.ts`), bash("4", "npx vitest")]),
  script([call("1", "edit", { path: `${WS}/a.ts` }), call("2", "edit", { path: `${WS}/b.ts` }), call("3", "write", { path: `${WS}/c.ts` })], { status: "error" }),
  script([call("1", "web", { url: "https://example.com" }), call("2", "web", { urls: ["https://example.org"] }), call("3", "web", { query: "x" }), call("4", "agent", {}), call("5", "other", {})]),
  ...["delegate_task", "mcp__awui-orchestrate__delegate_task", "awui-o-0123456789abcdef_delegate_task"].map((name) => tool(name, "other", { args: args({ brief: "Summarise the readme\nand links", harness: "pi", title: "Readme summary" }) })),
  tool("delegate_task", "agent", { args: args({ tasks: [{ goal: "Find the loader", context: "src/" }] }) }), tool("delegate_task", "agent", { args: args({ tasks: [{ context: "src/" }] }) }), tool("delegate_ask", "agent"),
  tool("delegate_task", "agent", { args: args({ tasks: [{}], goal: "top goal" }) }), tool("delegate_task", "agent", { args: args({ harness: "pi", brief: "x", title: "x" }) }),
  ...["task_status", "task_cancel", "thread_send", "thread_read", "thread_wait", "list_profiles"].flatMap((name) => [tool(name, "other"), tool(`mcp__awui-orchestrate__${name}`, "other", { args: args({ taskId: "ab12", taskIds: ["ab12", "cd34"] }) }), tool(name, "other", { status: "running" })]),
];
const job = { id: "bg_1", kind: "shell" as const, status: "running" as const, label: "npm test", title: "Running the suite" };
list.push(tool("wait", "other", { jobs: [job] }), tool("wait", "other", { toolKind: "job", jobs: [job, { ...job, id: "bg_2", status: "done" }] }), tool("await", "other", { toolKind: "job", status: "running", jobs: [job] }), tool("stop_job", "other", { toolKind: "job", jobs: [job] }), tool("bg_task", "other", { toolKind: "job", jobs: [job], args: args({ action: "stop" }) }), tool("bg_task", "other", { toolKind: "job", jobs: [{ ...job, label: "Run", title: undefined }], args: args({ action: "spawn" }) }), tool("jobs", "other", { toolKind: "job", jobs: [job, { ...job, id: "bg_2", status: "done" }] }), tool("bash", "command", { args: args({ command: "npm test" }), jobs: [job] }), tool("custom", "other", { toolKind: "job", jobs: [job] }));
const outputs: Array<[ToolCategory, string, string, Partial<ToolItem>?]> = [
  ["command", "npm test", " RUN  v5.0.3 /home/me/proj\n ❯ tests/unit/zz-sample.test.ts (2 tests | 1 failed) 10ms\n FAIL  tests/unit/zz-sample.test.ts > keeps the order of two lists\nAssertionError: expected [1,2]\n Test Files  1 failed | 1 passed (2)\n      Tests  1 failed | 25 passed (26)\n   Duration  220ms"],
  ["command", "vitest", "\u001b[32m✓\u001b[39m tests/unit/a.test.ts\nTests: 24 passed (24)"], ["command", "jest", "FAIL src/a.test.js\n  ● math › adds\nTests:       1 failed, 2 skipped, 5 passed, 8 total\nTime:        1.2 s"], ["command", "jest", "  ● Console\nTests  2 passed (2)"],
  ["command", "pytest", "FAILED tests/test_x.py::test_adds - assert 1 == 2\n===== 1 failed, 2 passed in 0.12s ====="], ["command", "pytest", "============ 3 passed in 0.50s ============"], ["command", "pytest", "ERROR tests/a.py::test_bad - yes\n== 1 error, 1 skipped in 1s =="],
  ["command", "cargo test", "test tests::adds ... FAILED\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\ntest result: ok. 4 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out"],
  ["command", "go test -v", "=== RUN   TestA\n--- PASS: TestA (0.00s)\n--- FAIL: TestB (0.00s)\nFAIL\tex.com/p\t0.004s"], ["command", "go test", "ok  \tex.com/a\t0.003s\nok  \tex.com/b\t(cached)"], ["command", "go test", "FAIL\tex.com/p\t0.004s"],
  ["command", "npm test", "the deploy passed 3 checks\nTests passed on staging"], ["command", "npm test", "Tests: see the report"], ["command", "npx tsc", "src/server/zz.ts(1,14): error TS2322: Type 'string' is not assignable.\nsrc/server/zz.ts(2,14): error TS2322: Other."],
  ["command", "tsc --pretty", "src/a.ts:3:7 - error TS2304: Cannot find name 'x'.\nsrc/b.ts:9:1 - error TS1005: ';' expected."], ["command", "eslint src", "/home/me/proj/src/a.ts\n  12:5  error  'x' is defined but never used  no-unused-vars\n  14:1  warning  Unexpected console  no-console\n\n✖ 2 problems (1 error, 1 warning)"],
  ["search", "", "src/web/a.ts:9:import x from \"y\";\nsrc/web/a.ts:194:  return ms < 1000;\nsrc/web/b.ts:46:export function x() {}"], ["search", "", "a.ts:1:5:foo\nb.ts:2:1:foo"], ["search", "", "src/a.ts\nsrc/b.ts"], ["command", "rg", "Note: line 4: something happened\nand then some more text"], ["search", "", "a - b:1:text\nb:2: other"], ["command", "rg", "C:\\a\\b.ts:1:text"],
  ["command", "git diff --stat", " README.md | 2 +-\n docs/ui.md | 2 +-\n src/a.ts | 195 ++++\n 6 files changed, 387 insertions(+), 19 deletions(-)"], ["command", "git diff --stat", " 1 file changed, 1 insertion(+)"], ["command", "git status --short", "## work\n M src/a.ts\n?? node_modules\n?? src/b.ts\nD  old.ts"], ["command", "git -C x status", "On branch work\nChanges not staged for commit:\n\tmodified:   src/a.ts\nUntracked files:\n\tnode_modules\n\tsrc/b.ts"], ["command", "git status", "On branch main\nnothing to commit, working tree clean"], ["command", "cat notes.txt", " M a\n?? b"],
  ["command", "npm install", "added 12 packages, and audited 13 packages in 2s\nfound 0 vulnerabilities"], ["command", "npm i", "added 1 package, removed 2 packages, changed 3 packages in 1.5s"], ["command", "npm ci", "up to date, audited 300 packages in 1s"], ["command", "npm audit fix", "up to date in 1s"], ["command", "pnpm add x", "Packages: +12\n++++++++++"], ["command", "pip install requests", "Successfully installed requests-2.32.0 idna-3.7"],
  ["other", "", "[{\"id\":1},{\"id\":2},{\"id\":3}]"], ["other", "", "[1]"], ["other", "", "[]"], ["other", "", "{\"items\":[1,2]}"], ["other", "", "[not json]"], ["command", "gh pr create --fill", "https://github.com/drishal/awui/pull/42"], ["command", "curl", "https://github.com/drishal/awui/pull/42"],
  ["command", "npx playwright test", "  27 passed (1.2m)"], ["command", "npx playwright test", "Running 27 tests using 4 workers\n  1) [chromium] › e2e/checkout.spec.ts:42:5 › checkout › pays with saved card ───────\n     Error: Timed out 5000ms waiting\n  2) [chromium] › e2e/checkout.spec.ts:57:5 › checkout › retries a declined card ─────\n  1 failed\n  26 passed (1.3m)\n  2 flaky"], ["command", "npx playwright test", "  1 failed\n  26 passed"],
  ["command", "npm test", "npm ERR!  My   test failed.\nnpm ERR! See above.", { status: "error" }], ["command", "npm test", "npm ERR! failed.", { status: "done" }], ["read", "", "Tests: 1 passed (1)"], ["command", "npm test", "", { status: "running" }], ["command", "npm test", "✓ file", { output: "" }], ["command", "npm test", `${Array.from({ length: 400 }, (_, i) => `line ${i}`).join("\n")}\n[... cut ...]\n Tests  5 passed (5)`, { truncated: true }], ["search", "", "a.ts:1:x", { truncated: true }], ["other", "", "[{\"id\":1},{\"i", { truncated: true }],
  ["command", "npm test", ` FAIL  tests/a.test.ts > ${"a suite whose name is long ".repeat(20).trim()}\nTests: 1 failed, 0 passed, 1 total`], ["other", "", "  "],
];
for (const [category, command, output, over = {}] of outputs) list.push(tool(category === "search" ? "grep" : "bash", category, { args: args({ command }), output, ...over }));
for (const file of readdirSync("tests/fixtures/chats").filter((name) => name.endsWith(".json")).sort()) {
  const data = JSON.parse(readFileSync(`tests/fixtures/chats/${file}`, "utf8"));
  for (const item of data.items ?? []) if (item.kind === "tool") list.push(item);
}
const cases: Array<[string, unknown[]]> = list.map((item) => ["toolSentence", [item, WS]]);
for (const item of list) cases.push(["toolFacts", [item]]);
for (const item of list.filter((item) => item.script)) for (const fn of [scriptCallKinds, scriptFacts, scriptSummary, isScriptCall]) cases.push([fn.name, [item, WS]]);
for (const name of ["list_issues", "resolve-library-id", "getPullRequest", "ABCThing", "a.b c--d", "", "møreTools", "thing1Two"]) cases.push(["toolWords", [name]]);
for (const name of ["delegate_task", "mcp__awui-orchestrate__thread_wait", "awui-o-0123456789abcdef_thread_wait", "awui-o-ABC_thread_wait", "awui-o-abc_", "mcp__awui-orchestrate__", "read"]) cases.push(["orchestrationTool", [name]]);
for (const error of ["permission denied", "file not found", "cannot continue", "invalid request", "timeout", "timed out", "connection refused", "panicked", "fatal exception", "failed", "no such file", "unable to act", "abcdef", "errorX"])
  cases.push(["errorLine", [error]]);
for (const item of [
  tool("bash", "command", { args: args({ command: "go test" }), output: "FAIL\tex.com/p\t0.004s" }),
  tool("bash", "command", { args: args({ command: "go test" }), output: "FAIL\tex.com/p\t0.004s\nok  \tex.com/a\t(cached)" }),
  tool("bash", "command", { args: args({ command: "git diff --stat" }), output: " 2 files changed, 3 deletions(-)" }),
  tool("bash", "command", { args: args({ command: "git diff --stat" }), output: " 1 file changed, 2 insertions(+), 1 deletion(-)" }),
  tool("bash", "command", { args: args({ command: "npm i" }), output: "removed 5 packages, and audited 6 packages in 500ms" }),
  tool("bash", "command", { args: args({ command: "npm i" }), output: "changed 1 package, and audited 2 packages in 2s" }),
]) cases.push(["toolSentence", [item, WS]], ["toolFacts", [item]]);
const familyCalls: ScriptCall[] = (["read", "edit", "write", "command", "search", "agent", "other"] as ToolCategory[]).map((category, i) => call(String(i), category, {}));
cases.push(["scriptCallKinds", [script(familyCalls), WS]]);
for (const source of ["// x", "@options", "// abc", "// abx", "/*", "//note\n// other", "/** doc\nconst x = 1", "// 😀😀\nconst x = 1"]) cases.push(["scriptPurpose", [source]]);
for (const toolName of ["wait", "await", "stop_job", "bg_task", "jobs"]) {
  for (const action of ["stop", "spawn", "list"]) {
    for (const status of ["running", "done"] as const) {
      const item = tool(toolName, "other", { toolKind: "job", args: args({ action }), jobs: [job], status });
      cases.push(["toolSentence", [item, WS]]);
    }
  }
}
for (const extra of [
  tool("todo", "other", { toolKind: "todo", args: args({ action: "delete", id: 2 }) }),
  tool("delegate_task", "agent", { args: args({ goal: "top" }) }),
  tool("delegate_ask", "other"),
  tool("delegateTask", "agent", { args: args({ goal: "goal" }) }),
  tool("bash", "command", { args: args({ command: "echo x" }), status: "running", at: 1000 }),
  tool("bash", "command", { args: args({ command: "echo x" }), at: 1000, endedAt: 2499 }),
  tool("bash", "command", { args: args({ command: "echo x" }), at: 1000, endedAt: 2500 }),
]) cases.push(["callDuration", [extra, 5000]]);
for (const out of [null, "Edited +0 -0", "Edited a.ts (+12 -3)junk", "Edited a.ts (+12 −3)\nErrno", "Edited (+12 -3)", "Edited a.ts (+12 −0)", "Edited a.ts (+0 −3)"])
  cases.push(["echoesDiff", [out, { added: 12, removed: 3 }]]);
for (const output of ["x".repeat(300), "\n  \n", "Running 1 test using 1 worker\n  ✘ 1 failed\n  Error: port 4791 is already in use\n  at x", "compiling...\nsegmentation fault", "0\n", "ab", "abc", "ERRORS!", "abc...", "timeout 😀 " + "x".repeat(160)]) cases.push(["errorLine", [output]]);
for (const [cmd, cut] of [["# check it\nrg -n listen src\nwc -l", undefined], ["cd /home/me && git status", undefined], ['cd "/tmp/a b"; cd src && ls', undefined], ["cdk deploy", undefined], ["#! /bin/sh\necho hello", undefined], ["# only", undefined], ["   ", undefined], [`echo ${"x".repeat(100)}`, undefined], ["echo hello", 0], ["echo 😀" + "x".repeat(60), 60]] as const) cases.push(["commandLine", cut === undefined ? [cmd] : [cmd, cut]]);
for (const source of ["// Find the order\nconst a = 1", "// @options: {}\nconst a = 1", "/**\n heading\n*/\nconst x = 1", "", "// abc😀" + "x".repeat(60), "// ab\nconst x = 1", "/* only", "// abc"]) cases.push(["scriptPurpose", [source]]);
for (const source of ["# Find the order\nx = 1", "#!/usr/bin/env python\nx = 1", "# 1\n# more words\nx = 1", "## Two\nx = 1", "x = 1", "# only words", "# %%", "", "// not python\nx = 1"]) cases.push(["scriptPurpose", [source, 60, "py"]]);
// omp's eval: a title, steps on the objects in scope, and tools beside them.
const step = (id: string, summary: string, extra: Partial<ScriptCall> = {}): ScriptCall => ({ ...call(id, "command", { command: summary }), name: summary.startsWith("commit") ? "commit" : "browser", summary, step: true, ...extra });
const cell = (calls: ScriptCall[], script: Partial<NonNullable<ToolItem["script"]>> = {}, extra: Partial<ToolItem> = {}) => tool("eval", "command", { toolKind: "script", args: "# Count the inputs\nd = await commit.draft()", script: { calls, ...script }, ...extra });
for (const item of [
  cell([], { title: "Draft selective commit", language: "py" }), cell([step("1", "commit.draft()")], { title: "Draft selective commit", language: "py" }, { status: "running" }), cell([step("1", "commit.draft()")], { title: "Draft it" }, { status: "error", output: "boom" }),
  cell([], { language: "py" }), cell([], {}), cell([step("1", "commit.draft()")], { language: "py" }), cell([step("1", "open app http://127.0.0.1:5173/")], {}, { status: "running" }),
  cell([step("1", "commit.take(**)"), step("2", "commit.show()"), step("3", "commit.show()")]), cell([step("1", "app.title()"), step("2", "browser", { status: "error", error: "busy" })], {}, { status: "error" }),
  cell([step("1", "app.title()"), call("2", "read", { path: "/home/me/proj/src/a.ts" })]), cell([call("1", "read", { path: "/home/me/proj/src/a.ts" }), step("2", "app.title()"), step("3", "app.url()")]),
]) cases.push(["toolSentence", [item, WS]], ["scriptCallKinds", [item]], ["scriptCallSentence", [(item.script?.calls[0] ?? step("0", "commit.show()")), WS]]);
for (const [a, b] of [[0, 0], [1, 0], [0, 1], [12, 3]]) cases.push(["changeFact", [a, b]]);
for (const text of ["Edited src/a.ts (+12 -3)", "Edited a path with spaces.ts (+12 −3)\n", "Edited a.ts (+12 -4)", "Edited a.ts (+12 -3) and warns", "Wrote a.ts (+12 -3)", "", undefined]) cases.push(["echoesDiff", [text, { added: 12, removed: 3 }]]);
for (const call of [{ brief: "x" }, { harness: "pi" }, { profile: "reviewer" }, { taskId: " ab " }, { title: "  " }, { title: "Hello" }, { brief: 3 }, {}]) for (const format of ["object", "json"]) cases.push(["awuiDelegation", [format === "json" ? JSON.stringify(call) : call]]);
for (const name of ["todo", "TodoWrite", "ExitPlanMode", "plan_mode_complete", "update_plan", "explain", "plan", "preplan", "plan-a", "PLAN_x"]) cases.push(["isPlanCall", [name]]);
for (const item of [tool("bash", "command"), tool("bash", "command", { at: 1000, endedAt: 2700 }), tool("bash", "command", { status: "running", at: 1000 })]) cases.push(["callDuration", [item, 5000]]);
for (const ms of [-1, 0, 500, 760, 1000, 1200, 9999, 10_000, 38_000, 64_000]) cases.push(["callTime", [ms]]);
for (const raw of ["{}", "not json", "null", "1", "[]", "true", '{"code":"// yes"}', '{"x":1}']) cases.push(["toolArgs", [raw]]);
for (const out of ["Running 27 tests using 4 workers\n[1/27] [chromium] › a.spec.ts › first\n  ✓  2 [chromium] › a.spec.ts › second (1.2s)\n  ✘  3 [chromium] › a.spec.ts › bad (20ms)", "collected 10 items\ntest_a.py .FE.. [50%]\ntest_a.py::test_x PASSED [60%]", "running 2 tests\ntest a ... ok\ntest b ... FAILED\nrunning 1 test\ntest c ... ignored", "[1] Running 5 tests using 2 workers\n[2] Running 7 tests using 2 workers\n[1] [2/5] [a] › a.ts › x\n[2] [3/7] [b] › b.ts › y", "", "collected 1 item\ntest_x.py F [100%]"]) cases.push(["testProgress", [out]]);
// What the tools really print, piped and on a terminal, half way and whole; and the shapes no recording holds.
const PROGRESS = new URL("../../fixtures/progress/", import.meta.url);
const recorded = readdirSync(PROGRESS).sort().map((name) => readFileSync(new URL(name, PROGRESS), "utf8"));
const written = [
  "[12/40] Building CXX object src/a.o\n[13/40] Linking b",
  "[ 45%] Building C object a.o\n[ 46%] Linking",
  "Test Suites: 1 failed, 2 passed, 3 of 9 total\nTests: 1 failed, 20 passed, 21 total",
  "PASS src/a.test.ts\nFAIL src/b.test.ts (5.1 s)\nPASS src/c.test.ts",
  " ❯ tests/a.test.ts (4 tests | 1 failed) 12ms\n ✓ tests/b.test.ts (1 test) 3ms",
  "1..3\nok 1 first\nnot ok 2 second # in 3 ms",
  "these 2 derivations will be built:\n  /nix/store/x\nthese 3 paths will be fetched (1 MiB download, 2 MiB unpacked):\ncopying path '/nix/store/" + "a".repeat(32) + "-zlib-1.3' from 'https://cache.nixos.org'...\ncopying path '/nix/store/" + "b".repeat(32) + "-xz-5' from 'https://cache.nixos.org'...",
  "   Compiling a v0.1.0\n…[900 chars omitted]…\n   Compiling z v0.1.0",
  "   Compiling a v0.1.0\nrunning 2 tests\ntest a ... ok\n[3/5] printed by a test",
  "building… [3/5] steps",
];
for (const out of [...recorded.flatMap((text) => [text.slice(0, text.length >> 1), text]), ...written]) cases.push(["testProgress", [out]], ["progressRest", [out]]);
// Keep dependency and row exports under this module's fixture: output-facts is internal to the port's same commit.
export const golden: GoldenModule = { name: "tool-row", fns: { scriptCallSentence, toolSentence, toolFacts, toolArgs, testProgress, progressRest: (out: string) => { const p = testProgress(out); return p ? progressRest(p) : null; }, toolWords, orchestrationTool, awuiDelegation, errorLine, commandLine, scriptPurpose, scriptFacts, scriptSource, isScriptCall, scriptCallKinds, scriptSummary, changeFact, echoesDiff, isPlanCall, callTime, callDuration } as unknown as Record<string, Fn>, cases };
