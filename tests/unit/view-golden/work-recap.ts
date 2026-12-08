import { buildComposerRecap, recapCounts, recapOf } from "../../../src/web/work-recap.js";
import { toolFacts } from "../../../src/shared/output-facts.js";
import { buildTurns } from "../../../src/web/turns.js";
import type { ChatItem, ToolItem } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const tool = (id: string, over: Partial<ToolItem> = {}): ChatItem => ({ kind: "tool", id, name: "command", args: JSON.stringify({ command: "npm test" }), status: "done", output: "", truncated: false, category: "command", summary: "", paths: [], ...over });
const turn = (...items: ChatItem[]) => buildTurns([{ kind: "user", id: "u1", text: "go" }, ...items], "idle")[0]!;
const recap = (workspace: string, ...items: ChatItem[]) => recapOf(turn(...items), workspace);
const vitestFail = "FAIL tests/unit/sum.test.ts > keeps the order of two lists\nAssertionError: expected [ 1, 2 ] to deeply equal [ 2, 1 ]\n\n Test Files  1 failed (1)\n      Tests  1 failed | 25 passed (26)\n";
const pathTool = (id: string, name: string, added: number, removed: number) => tool(id, { category: "edit", name: "edit", paths: [`/work/${name}`], diffStat: { added, removed } });
const files = (count: number) => Array.from({ length: count }, (_, i) => pathTool(`t${i}`, `f${i}.ts`, i, i % 3));
const many = [...Array.from({ length: 7 }, (_, i) => tool(`pass${i}`, { output: "Tests  25 passed (25)\n" })), tool("c", { output: "FAIL tests/unit/sum.test.ts > keeps the order of two lists\n\n      Tests  1 failed | 1 passed (2)\n" }), tool("d", { output: "Tests  30 passed (30)\n" })];
const counts = recap("/work", ...files(3), tool("t3", { output: "Tests  1 failed | 25 passed (26)\n" }), { kind: "assistant", id: "a5", text: "", thinking: "", streaming: false, error: "Provider refused" });
const longError = (" Provider timed out after the budget expired 😀 ".repeat(12)).trim();
const pending = [...Array.from({ length: 6 }, (_, i): ChatItem => ({ kind: "request", id: `r:${i}`, request: { id: `p${i}`, kind: "confirm", title: i === 0 ? "\n×" : `Allow step ${i}?`, createdAt: 1000 } }))];
const evidence: Array<[string, ChatItem[]]> = [
  ["", []], ["", [tool("t1")]], ["/work", files(2)], ["/work", files(3)], ["/work", files(10)],
  ["/work", [tool("t1", { category: "write", name: "write", paths: ["/work/one.ts"], diffStat: { added: 4, removed: 0 } }), tool("t2", { category: "edit", name: "edit", paths: ["/work/two.ts"], diffStat: { added: 1, removed: 2 } }), tool("t3", { category: "edit", name: "edit", paths: ["/work/three.ts"], diffStat: { added: 0, removed: 1 } })]],
  ["", [tool("t1", { output: vitestFail })]],
  ["", [tool("t1", { truncated: true, output: "Tests  1 failed | 25 passed (26)\n" })]],
  ["", [tool("t2", { truncated: true, output: "middle of a log\n" })]],
  ["", [tool("t1", { output: "src/app.ts(4,10): error TS2345: Argument of type 'string' is not assignable to parameter of type 'number'.\nFound 1 error in src/app.ts:4\n" })]],
  ["", [tool("t1", { status: "error" })]], ["", [tool("t2", { exitCode: 1 })]], ["", [tool("t3", { status: "error", output: "fatal: not a git repository\n" })]],
  ["", [{ kind: "assistant", id: "a1", text: "", thinking: "", streaming: false, error: "Provider timed out\nafter 30s" }, { kind: "notice", id: "n1", level: "error", text: "stream dropped mid-run" }]],
  ["", [{ kind: "assistant", id: "a1", text: longError, thinking: "", streaming: false, error: longError }]],
  ["", [{ kind: "assistant", id: "a1", text: "\nnext", thinking: "", streaming: false, error: "\nnext" }]],
  ["", [{ kind: "assistant", id: "a1", text: "Stopped", thinking: "", streaming: false, error: "Stopped" }]],
  ["", [tool("t1"), { kind: "request", id: "r:perm-1", request: { id: "perm-1", kind: "confirm", title: "Allow edit of src/a.ts?", createdAt: 1000 } }]],
  ["", [{ kind: "request", id: "r:perm-1", request: { id: "perm-1", kind: "confirm", title: "Allow edit?", createdAt: 1000 }, outcome: "Approved" }]],
  ["", pending], ["", many],
  ["", [tool("t1", { category: "read", output: "Tests  1 passed (1)" })]],
  ["", [tool("t1", { status: "running", output: "Tests  1 passed (1)" })]],
];
const allCount = counts!;
const parsers: Array<Partial<ToolItem>> = [
  { output: vitestFail },
  { output: "\u001b[32m✓\u001b[39m tests/unit/a.test.ts\n Test Files  1 passed (1)\n      Tests  24 passed (24)\n   Duration  201ms" },
  { output: "FAIL src/a.test.js\n  ● math › adds\n\nTests:       1 failed, 2 skipped, 5 passed, 8 total\nTime:        1.2 s" },
  { output: "FAILED tests/test_x.py::test_adds - assert 1 == 2\n===== 1 failed, 2 passed in 0.12s =====", args: JSON.stringify({ command: "pytest" }) },
  { output: "running 2 tests\ntest a ... ok\ntest tests::adds ... FAILED\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored;\n\ntest result: ok. 4 passed; 0 failed; 1 ignored;", args: JSON.stringify({ command: "cargo test" }) },
  { output: "=== RUN   TestA\n--- PASS: TestA (0.00s)\n=== RUN   TestB\n--- FAIL: TestB (0.00s)", args: JSON.stringify({ command: "go test -v ./..." }) },
  { output: "ok  \tex.com/a\t0.003s\nok  \tex.com/b\t(cached)", args: JSON.stringify({ command: "go test ./..." }) },
  { output: "the deploy passed 3 checks\nTests passed on staging" },
  { output: "src/server/zz.ts(1,14): error TS2322: Type 'string' is not assignable to type 'number'.\nsrc/server/zz.ts(2,14): error TS2322: Type 'number' is not assignable to type 'string'." },
  { output: "src/a.ts:3:7 - error TS2304: Cannot find name 'x'.\nsrc/b.ts:9:1 - error TS1005: ';' expected." },
  { output: "/home/me/proj/src/a.ts\n  12:5  error  'x' is defined but never used  no-unused-vars\n  14:1  warning  Unexpected console  no-console\n\n✖ 2 problems (1 error, 1 warning)" },
  { category: "search", output: "src/web/tool-sentence.ts:9:import { formatSpan } from \"./turn-time.js\";\nsrc/web/turn-time.ts:46:export function formatSpan(ms: number): string {" },
  { category: "search", output: "src/a.ts\nsrc/b.ts" },
  { category: "search", output: "a.ts:1:foo", truncated: true },
  { output: " README.md | 2 +-\n src/app.ts | 195 ++++\n 6 files changed, 387 insertions(+), 19 deletions(-)", args: JSON.stringify({ command: "git diff --stat" }) },
  { output: " M src/a.ts\n?? node_modules\nD  old.ts", args: JSON.stringify({ command: "git status --short" }) },
  { output: "On branch work\nChanges not staged:\n\tmodified:   src/a.ts\n\nUntracked files:\n\tnode_modules\n\tsrc/new.ts", args: JSON.stringify({ command: "git status" }) },
  { output: "On branch main\nnothing to commit, working tree clean", args: JSON.stringify({ command: "git status" }) },
  { output: " M a\n?? b", args: JSON.stringify({ command: "cat notes.txt" }) },
  { output: "added 12 packages, and audited 13 packages in 2s\nfound 0 vulnerabilities", args: JSON.stringify({ command: "npm install" }) },
  { output: "added 1 package, removed 2 packages in 1s", args: JSON.stringify({ command: "npm i" }) },
  { output: "up to date, audited 300 packages in 1s", args: JSON.stringify({ command: "npm ci" }) },
  { output: "Packages: +12\n++++++++++\nDone in 2.1s", args: JSON.stringify({ command: "pnpm add x" }) },
  { output: "Successfully installed requests-2.32.0 idna-3.7", args: JSON.stringify({ command: "pip install requests" }) },
  { output: "[{\"id\":1},{\"id\":2}]", category: "other" }, { output: "[]", category: "other" }, { output: "{\"items\":[1,2]}", category: "other" },
  { output: vitestFail, status: "running" }, { output: "" },
  { truncated: true, output: `${Array.from({ length: 400 }, (_, i) => `line ${i}`).join("\n")}\n[... 3000 bytes cut ...]\n Tests  5 passed (5)` },
  { output: "Running 27 tests using 4 workers\n  1) [chromium] › e2e/checkout.spec.ts:42:5 › checkout › pays with saved card ───────\n     Error: Timed out 5000ms waiting for getByRole('button')\n  2) [chromium] › e2e/checkout.spec.ts:57:5 › checkout › retries a declined card ─────\n  1 failed\n  26 passed (1.3m)\n  2 flaky\n  1 skipped" },
  { output: "  1 failed\n  26 passed" },
  { output: "npm ERR! Test failed.  See above for more details.", status: "error" },
  { output: "https://github.com/drishal/awui/pull/42", args: JSON.stringify({ command: "gh pr create --fill" }) },
  { output: "https://github.com/drishal/awui/pull/42", args: JSON.stringify({ command: "curl -s https://api.github.com" }) },
  { output: ` FAIL  tests/a.test.ts > ${"a suite whose name is long ".repeat(20).trim()}\n Test Files  1 failed (1)\n      Tests  1 failed | 0 passed (1)` },
  { output: "Tests  1 passed (1)", exitCode: 1 },
  { output: "   ", args: "{bad" },
  { output: "Tests: see the report" },
  { output: "===== 3 errors, 1 skipped in 0.12s =====", args: JSON.stringify({ command: "pytest" }) },
  { output: "test result: ok. 16 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s", args: JSON.stringify({ command: "cargo test" }) },
  { output: "added 12 packages in 400ms", args: JSON.stringify({ command: "npm install" }) },
  { output: "  12 passed (2.5s) " },
  { output: "On branch main\nUntracked files:\n  (use \"git add <file>...\" to include in what will be committed)\n\tsrc/new.ts\n", args: JSON.stringify({ command: "git status" }) },
  { output: "On branch main\nChanges not staged for commit:\n  (use \"git add <file>...\" to update what will be committed)\n\tmodified:   src/a.ts\n\nUntracked files:\n  (use \"git add <file>...\" to include in what will be committed)\n\tnew.ts\n", args: JSON.stringify({ command: "git status" }) },
  { output: " M a\n?? b", args: JSON.stringify({ command: "git --literal status" }) },
  { output: " M a\n?? b", args: JSON.stringify({ command: "git -c status" }) },
];

export const golden: GoldenModule = {
  name: "work-recap",
  fns: {
    recapOf: (items: ChatItem[], workspace: string) => recap(workspace, ...items),
    buildComposerRecap: (items: ChatItem[], workspace: string) => buildComposerRecap(buildTurns(items, "idle"), workspace),
    recapCounts: (cap: { files: unknown[], tests: unknown[], issues: unknown[], pending: unknown[] }) => recapCounts(cap as typeof allCount),
    toolFacts: (over: Partial<ToolItem>) => toolFacts(tool("t", over) as ToolItem),
  } as Record<string, Fn>,
  cases: [
    ...evidence.map(([workspace, items]): [string, unknown[]] => ["recapOf", [items, workspace]]),
    ["buildComposerRecap", [[], ""]],
    ["buildComposerRecap", [[{ kind: "user", id: "u", text: "go" }, tool("t", { output: "Tests  25 passed (25)" })], ""]],
    ["buildComposerRecap", [[{ kind: "user", id: "quiet", text: "go" }, tool("t")], "/work"]],
    ["buildComposerRecap", [[{ kind: "user", id: "first", text: "go" }, tool("a", { output: "Tests  1 passed (1)" }), { kind: "user", id: "newest", text: "again" }, tool("b", { output: "Tests  2 passed (2)" })], ""]],
    ["recapCounts", [allCount]],
    ["recapCounts", [{ files: [], tests: [], issues: [], pending: [] }]],
    ["recapCounts", [{ files: allCount.files.slice(0, 1), tests: allCount.tests, issues: [], pending: [] }]],
    ["recapCounts", [{ files: [], tests: [], issues: [], pending: [{ id: "asm", kind: "waiting", label: "Ask" }] }]],
    ["recapCounts", [{ files: allCount.files, tests: allCount.tests, issues: allCount.issues, pending: [{ id: "asm", kind: "waiting", label: "Ask" }] }]],
    ...parsers.map((over): [string, unknown[]] => ["toolFacts", [over]]),
  ],
};
