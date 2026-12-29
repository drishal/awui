import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { ScriptCall, ToolCategory, ToolItem } from "../../src/shared/protocol.js";
import { callDuration, callTime, echoesDiff, errorLine, jobEndSentence, orchestrationTool, scriptCallKinds, scriptSummary, TOOK_AFTER_MS, toolSentence, toolWords } from "../../src/shared/tool-row.js";

const WS = "/home/me/proj";
function tool(over: Partial<ToolItem> & Pick<ToolItem, "name" | "category">): ToolItem {
  return { kind: "tool", id: "t1", args: "{}", status: "done", output: "", truncated: false, summary: "", paths: [], ...over };
}
const args = (o: object) => JSON.stringify(o);

describe("toolWords", () => {
  it("turns snake, kebab and camel case into words", () => {
    expect(toolWords("list_issues")).toBe("list issues");
    expect(toolWords("resolve-library-id")).toBe("resolve library id");
    expect(toolWords("getPullRequest")).toBe("get pull request");
  });
});

describe("toolSentence: read", () => {
  const read = tool({ name: "read", category: "read", paths: [`${WS}/src/app.ts`], output: "a\nb\nc\n" });
  it("words the three states", () => {
    expect(toolSentence({ ...read, status: "running", output: "" }, WS).text).toBe("Reading src/app.ts");
    expect(toolSentence(read, WS).text).toBe("Read src/app.ts");
    expect(toolSentence({ ...read, status: "error", output: "ENOENT: no such file\nmore" }, WS).text).toBe("Couldn't read src/app.ts");
  });
  it("counts lines and says partial for a cut output", () => {
    expect(toolSentence(read, WS).facts).toEqual(["3 lines"]);
    expect(toolSentence({ ...read, truncated: true }, WS).facts).toEqual(["partial"]);
    expect(toolSentence({ ...read, output: "" }, WS).facts).toEqual([]);
  });
  it("keeps a path outside the project whole", () => {
    expect(toolSentence({ ...read, paths: ["/etc/hosts"] }, WS).target).toBe("/etc/hosts");
  });
  it("gives the error's first line on a failure and no facts", () => {
    const s = toolSentence({ ...read, status: "error", output: "\nENOENT: no such file\nat x" }, WS);
    expect(s.error).toBe("ENOENT: no such file");
    expect(s.facts).toEqual([]);
  });
});

describe("toolSentence: search", () => {
  const search = tool({ name: "grep", category: "search", args: args({ pattern: "quokka", path: `${WS}/src` }), output: "src/a.ts:1:quokka\nsrc/b.ts:2:quokka\n" });
  it("words the three states with the directory", () => {
    expect(toolSentence({ ...search, status: "running" }, WS).text).toBe("Searching for quokka in src");
    expect(toolSentence(search, WS).text).toBe("Searched for quokka in src");
    expect(toolSentence({ ...search, status: "error" }, WS).text).toBe("Couldn't search for quokka in src");
  });
  it("counts results, says no results, and does not count a cut output", () => {
    expect(toolSentence(search, WS).facts).toEqual(["2 results in 2 files"]);
    expect(toolSentence({ ...search, output: "x\n" }, WS).facts).toEqual(["1 result"]);
    expect(toolSentence({ ...search, output: "" }, WS).facts).toEqual(["no results"]);
    expect(toolSentence({ ...search, truncated: true }, WS).facts).toEqual([]);
    expect(toolSentence({ ...search, status: "running", output: "" }, WS).facts).toEqual([]);
  });
  it("leaves out the directory when it is the project itself", () => {
    expect(toolSentence({ ...search, args: args({ pattern: "x", path: WS }) }, WS).rest).toBeUndefined();
    expect(toolSentence({ ...search, args: args({ pattern: "x", path: "." }) }, WS).rest).toBeUndefined();
  });
});

describe("toolSentence: edit and write", () => {
  const edit = tool({ name: "edit", category: "edit", paths: [`${WS}/src/turns.ts`], diffStat: { added: 12, removed: 3 } });
  it("words edit and shows +a −r", () => {
    expect(toolSentence({ ...edit, status: "running" }, WS).text).toBe("Editing src/turns.ts");
    expect(toolSentence(edit, WS).text).toBe("Edited src/turns.ts");
    expect(toolSentence({ ...edit, status: "error" }, WS).text).toBe("Couldn't edit src/turns.ts");
    expect(toolSentence(edit, WS).facts).toEqual(["+12 −3"]);
    expect(toolSentence({ ...edit, diffStat: { added: 0, removed: 2 } }, WS).facts).toEqual(["−2"]);
    expect(toolSentence({ ...edit, diffStat: undefined }, WS).facts).toEqual([]);
  });
  it("words write and shows +a lines", () => {
    const write = tool({ name: "write", category: "write", paths: [`${WS}/notes.md`], diffStat: { added: 4, removed: 0 } });
    expect(toolSentence({ ...write, status: "running" }, WS).text).toBe("Writing notes.md");
    expect(toolSentence(write, WS).text).toBe("Wrote notes.md");
    expect(toolSentence({ ...write, status: "error" }, WS).text).toBe("Couldn't write notes.md");
    expect(toolSentence(write, WS).facts).toEqual(["+4"]);
  });
  it("knows its own echo of the diff, and only that", () => {
    const diff = { added: 12, removed: 3 };
    expect(echoesDiff("Edited src/turns.ts (+12 -3)", diff)).toBe(true);
    expect(echoesDiff("Edited src/turns.ts (+12 −3)\n", diff)).toBe(true);
    expect(echoesDiff("Edited a path with spaces.ts (+12 −3)", diff)).toBe(true);
    // Another tally, extra words, another verb, a failure: the body keeps all of them.
    expect(echoesDiff("Edited src/turns.ts (+12 -4)", diff)).toBe(false);
    expect(echoesDiff("Edited src/turns.ts (+12 -3) and left 2 warnings", diff)).toBe(false);
    expect(echoesDiff("Wrote src/turns.ts (+12 -3)", diff)).toBe(false);
    expect(echoesDiff("Edited src/turns.ts (+12 -3)\nErrno 13", diff)).toBe(false);
    expect(echoesDiff("", diff)).toBe(false);
    expect(echoesDiff(undefined, diff)).toBe(false);
  });
});

describe("toolSentence: commands", () => {
  const bash = tool({ name: "bash", category: "command", args: args({ command: "npm test" }), output: "a\nb" });
  it("words the three states", () => {
    expect(toolSentence({ ...bash, status: "running" }, WS).text).toBe("Running npm test");
    expect(toolSentence(bash, WS).text).toBe("Ran npm test");
    expect(toolSentence({ ...bash, status: "error" }, WS).text).toBe("Couldn't run npm test");
  });
  it("counts output lines, or says no output", () => {
    expect(toolSentence(bash, WS).facts).toEqual(["2 lines"]);
    expect(toolSentence({ ...bash, output: "" }, WS).facts).toEqual(["no output"]);
    expect(toolSentence({ ...bash, status: "running", output: "" }, WS).facts).toEqual([]);
  });
  it("says exit N when the harness reported one, else the line count", () => {
    // OpenCode's shell result carries metadata.exit; Pi/omp/Claude bash results carry none.
    expect(toolSentence({ ...bash, exitCode: 0 }, WS).facts).toEqual(["2 lines"]);
    expect(toolSentence({ ...bash, exitCode: 2 }, WS).facts).toEqual(["exit 2"]);
    expect(toolSentence({ ...bash, status: "error", output: "boom", exitCode: 1 }, WS).facts).toEqual(["exit 1"]);
    // A parsed test run still wins over the bare code: the summary says more.
    expect(toolSentence({ ...bash, output: " Tests  1 failed | 1 passed (2)", exitCode: 1 }, WS).facts).toEqual(["1 passed", "1 failed"]);
  });
  it("takes the first line, skips a leading comment, and cuts at 60 characters", () => {
    expect(toolSentence({ ...bash, args: args({ command: "# check it\nrg -n listen src\nwc -l" }) }, WS).target).toBe("rg -n listen src");
    const long = toolSentence({ ...bash, args: args({ command: `echo ${"x".repeat(100)}` }) }, WS).target;
    expect(long).toHaveLength(60);
    expect(long.endsWith("…")).toBe(true);
  });
  it("falls back to the item's summary when the arguments do not parse", () => {
    expect(toolSentence({ ...bash, args: "not json", summary: "ls -la" }, WS).target).toBe("ls -la");
  });
});

describe("toolSentence: web", () => {
  it("fetches a host and path", () => {
    const fetch = tool({ name: "web_fetch", category: "web", args: args({ url: "https://example.com/docs/listen?x=1" }), output: "Example" });
    expect(toolSentence({ ...fetch, status: "running" }, WS).text).toBe("Fetching example.com/docs/listen");
    expect(toolSentence(fetch, WS).text).toBe("Fetched example.com/docs/listen");
    expect(toolSentence({ ...fetch, status: "error" }, WS).text).toBe("Couldn't fetch example.com/docs/listen");
    expect(toolSentence(fetch, WS).facts).toEqual([]);
  });
  it("searches the web for a query", () => {
    const search = tool({ name: "web_search", category: "web", args: args({ query: "quokka facts" }) });
    expect(toolSentence({ ...search, status: "running" }, WS).text).toBe("Searching the web for quokka facts");
    expect(toolSentence(search, WS).text).toBe("Searched the web for quokka facts");
    expect(toolSentence({ ...search, status: "error" }, WS).text).toBe("Couldn't search the web for quokka facts");
  });
});

describe("toolSentence: MCP, agents, plan, unknown", () => {
  it("names an MCP call by its server and the tool's words", () => {
    const mcp = tool({ name: "mcp__linear__list_issues", category: "other" });
    expect(toolSentence({ ...mcp, status: "running" }, WS).text).toBe("Asking linear: list issues");
    expect(toolSentence(mcp, WS).text).toBe("Asked linear: list issues");
    expect(toolSentence({ ...mcp, status: "error" }, WS).text).toBe("Couldn't ask linear: list issues");
    expect(toolSentence(mcp, WS).code).toBe(false);
  });
  it("counts agents and their states", () => {
    const run = (agent: string, status: "done" | "failed" | "running") => ({ id: agent, agent, task: "t", status });
    const agents = tool({ name: "subagent", category: "agent", subagents: { runs: [run("scout", "done"), run("worker", "done"), run("critic", "running")] } });
    expect(toolSentence({ ...agents, status: "running" }, WS).text).toBe("Running 3 agents: scout, worker, critic");
    expect(toolSentence(agents, WS).text).toBe("Ran 3 agents: scout, worker, critic");
    expect(toolSentence(agents, WS).facts).toEqual(["2 done", "1 running"]);
    expect(toolSentence({ ...agents, status: "error" }, WS).text).toBe("Couldn't run 3 agents: scout, worker, critic");
    expect(toolSentence({ ...agents, subagents: { runs: [run("scout", "failed")] } }, WS).facts).toEqual(["1 failed"]);
  });
  it("updates the plan and counts finished steps from a whole list", () => {
    const todos = [{ content: "a", status: "completed" }, { content: "b", status: "in_progress" }, { content: "c", status: "pending" }];
    const plan = tool({ name: "TodoWrite", category: "other", args: args({ todos }) });
    expect(toolSentence({ ...plan, status: "running" }, WS).text).toBe("Updating the plan (3 steps)");
    expect(toolSentence(plan, WS).text).toBe("Updated the plan (3 steps)");
    expect(toolSentence(plan, WS).facts).toEqual(["1 of 3 done"]);
    expect(toolSentence({ ...plan, status: "error" }, WS).text).toBe("Couldn't update the plan (3 steps)");
  });
  it("shows no step count for a todo call that is not a whole list", () => {
    const ops = tool({ name: "todo_write", category: "other", args: args({ ops: [{ op: "done", task: "a" }] }) });
    expect(toolSentence(ops, WS).text).toBe("Updated the plan");
    expect(toolSentence(ops, WS).facts).toEqual([]);
  });
  it("words rpiv-todo's todo by its action, not as the whole plan", () => {
    const todo = (call: object, status: "running" | "done" | "error" = "done") => toolSentence({ ...tool({ name: "todo", category: "other", args: args(call) }), status }, WS);
    expect(todo({ action: "create", subject: "Ship the diff view" }).text).toBe("Added a todo: Ship the diff view");
    expect(todo({ action: "create", tasks: [{ subject: "a" }, { subject: "b" }, { subject: "c" }] }).text).toBe("Added 3 todos");
    expect(todo({ action: "update", id: 2, status: "in_progress" }).text).toBe("Updated #2 to in progress");
    expect(todo({ action: "update", id: 2, status: "in_progress" }, "running").text).toBe("Updating #2 to in progress");
    expect(todo({ action: "delete", id: 3 }, "error").text).toBe("Couldn't delete #3");
    expect(todo({ action: "get", id: 3 }).text).toBe("Read #3");
    expect(todo({ action: "list" }).text).toBe("Listed the todos");
    expect(todo({ action: "clear" }).text).toBe("Cleared the todos");
    // No count to claim: the list itself is the status stack's, not this call's.
    expect(todo({ action: "update", id: 2, status: "completed" }).facts).toEqual([]);
    // An `action` this tool does not take stays a plan call.
    expect(toolSentence(tool({ name: "todo", category: "other", args: args({ action: "rewind" }) }), WS).text).toBe("Updated the plan");
    // Another tool's `action` is not a todo's.
    expect(toolSentence(tool({ name: "bg_status", category: "other", args: args({ action: "list" }) }), WS).text).not.toMatch(/todo/);
    expect(toolSentence(tool({ name: "memory", category: "other", args: args({ action: "update", content: "x" }) }), WS).text).not.toMatch(/todo/);
  });
  it("uses an unknown tool by its words and invents no fact", () => {
    const odd = tool({ name: "lspDiagnostics", category: "other", output: "a\nb\nc" });
    expect(toolSentence({ ...odd, status: "running" }, WS).text).toBe("Using lsp diagnostics");
    expect(toolSentence(odd, WS).text).toBe("Used lsp diagnostics");
    expect(toolSentence({ ...odd, status: "error" }, WS).text).toBe("Couldn't use lsp diagnostics");
    expect(toolSentence(odd, WS).facts).toEqual([]);
  });
  it("words omp's ask as a question, not a tool named ask", () => {
    const ask = tool({ name: "ask", category: "other", args: args({ html: "<form></form>" }), output: "User answers: {}" });
    expect(toolSentence({ ...ask, status: "running" }, WS).text).toBe("Asking a question");
    expect(toolSentence(ask, WS).text).toBe("Asked a question");
    expect(toolSentence({ ...ask, status: "error" }, WS).text).toBe("Couldn't ask a question");
  });

  it("reads a plain output as lines and claims no more", () => {
    const bash = tool({ name: "bash", category: "command", args: args({ command: "npm test" }), output: "a\nb" });
    expect(toolSentence(bash, WS).facts).toEqual(["2 lines"]);
    expect(toolSentence({ ...bash, status: "error" }, WS).facts).toEqual([]);
  });
});

describe("helpers", () => {
  it("cuts a long error line", () => {
    expect(errorLine("x".repeat(300))).toHaveLength(140);
    expect(errorLine("\n  \n")).toBeUndefined();
  });
  it("finds the line that says why, not a command's banner", () => {
    expect(errorLine("Running 1 test using 1 worker\n  ✘ 1 failed\n  Error: port 4791 is already in use\n  at global-setup.ts:71")).toBe("Error: port 4791 is already in use");
    expect(errorLine("compiling...\nsegmentation fault")).toBe("segmentation fault");
    // A grep -c that found nothing exits 1 with "0": no reason to show.
    expect(errorLine("0\n")).toBeUndefined();
  });
  it("leaves out the cd into the project a command starts with", () => {
    const bash = (command: string) => toolSentence(tool({ name: "bash", category: "command", args: args({ command }), output: "" }), WS).target;
    expect(bash("cd /home/me/app && git status --short")).toBe("git status --short");
    expect(bash('cd "/tmp/a b"; cd src && ls')).toBe("ls");
    expect(bash("cdk deploy")).toBe("cdk deploy");
  });
  it("words a call's time", () => {
    expect(callTime(760)).toBe("760ms");
    expect(callTime(1200)).toBe("1.2s");
    expect(callTime(38_000)).toBe("38s");
  });
});

describe("calls about background jobs", () => {
  const job = { id: "bg_1", kind: "shell" as const, status: "running" as const, label: "npm run test:e2e", title: "Running the e2e suite" };
  const call = (name: string, extra: Partial<ToolItem>) => ({ kind: "tool" as const, id: "t:1", name, args: "{}", status: "done" as const, output: "", truncated: false, category: "other" as const, summary: "", paths: [], ...extra });
  it("names a wait's job by its id and what it is for", () => {
    expect(toolSentence(call("wait", { status: "running", jobs: [job] }), "/w").text).toBe("Waiting on bg_1: Running the e2e suite");
    expect(toolSentence(call("wait", { jobs: [job, { ...job, id: "bg_2", status: "done" }] }), "/w")).toMatchObject({ text: "Waited on 2 jobs", facts: ["1 of 2 finished"] });
  });
  it("says a command was left running in the background, as which job", () => {
    expect(toolSentence(call("bash", { category: "command", args: JSON.stringify({ command: "npm run test:e2e" }), jobs: [job] }), "/w").facts).toEqual(["in background · bg_1"]);
  });
});

describe("the orchestration surface", () => {
  const call = (name: string, a: object = {}, extra: Partial<ToolItem> = {}) => tool({ name, category: "other", args: args(a), ...extra });
  it("names the tool whichever bridge carried it, and nothing else", () => {
    expect(orchestrationTool("delegate_task")).toBe("delegate_task");
    expect(orchestrationTool("mcp__awui-orchestrate__thread_wait")).toBe("thread_wait");
    // OpenCode registers the same server per chat, so its name carries that chat's id.
    expect(orchestrationTool("awui-o-0123456789abcdef_thread_wait")).toBe("thread_wait");
    // The render server's tool, another chat's server, and an ordinary MCP tool are not it.
    expect(orchestrationTool("mcp__awui__render_html")).toBeUndefined();
    expect(orchestrationTool("awui-r-0123456789abcdef_render_html")).toBeUndefined();
    expect(orchestrationTool("mcp__github__list_issues")).toBeUndefined();
    expect(orchestrationTool("read")).toBeUndefined();
  });
  it("words a delegation as who it went to, with the task's title", () => {
    const delegation = call("delegate_task", { brief: "Summarise the readme\nand its links", harness: "pi", title: "Readme summary" });
    expect(toolSentence(delegation, WS).text).toBe("Delegated to pi: Readme summary");
    expect(toolSentence({ ...delegation, status: "running" }, WS).text).toBe("Delegating to pi: Readme summary");
    expect(toolSentence({ ...delegation, status: "error" }, WS).text).toBe("Couldn't delegate to pi: Readme summary");
    // No harness named: a profile, else any agent; no title: the brief's first line.
    expect(toolSentence(call("delegate_task", { brief: "Check the lockfile" }), WS).text).toBe("Delegated to another agent: Check the lockfile");
    expect(toolSentence(call("delegate_task", { brief: "x", profile: "reviewer" }), WS).target).toBe("reviewer");
    // The MCP spelling reads the same as the extension's.
    expect(toolSentence(call("mcp__awui-orchestrate__delegate_task", { brief: "x", harness: "omp" }), WS).text).toBe("Delegated to omp: x");
  });
  it("words a harness's own delegate_task from the goal it was given", () => {
    // Hermes's spawn carries no awui words: its tasks name the goal, and `context` sits beside it.
    const hermes = (a: object, extra: Partial<ToolItem> = {}) => tool({ name: "delegate_task", category: "agent", args: args(a), ...extra });
    const spawn = hermes({ tasks: [{ goal: "Find the loader", context: "src/" }] });
    expect(toolSentence(spawn, WS).text).toBe("Delegated: Find the loader");
    expect(toolSentence(spawn, WS).target).toBe("Find the loader");
    expect(toolSentence({ ...spawn, status: "running" }, WS).text).toBe("Delegating: Find the loader");
    expect(toolSentence({ ...spawn, status: "error" }, WS).text).toBe("Couldn't delegate: Find the loader");
    // A task with no goal says what it was given around it.
    expect(toolSentence(hermes({ tasks: [{ context: "src/" }] }), WS).text).toBe("Delegated: src/");
    // The card can carry runs and be worded the same: the goal is known before any progress event.
    const card = hermes({ tasks: [{ goal: "Find the loader" }] }, { subagents: { mode: "parallel", runs: [{ id: "0", agent: "agent", task: "Find the loader", status: "pending" }] } });
    expect(toolSentence(card, WS).text).toBe("Delegated: Find the loader");
    // awui's own delegation of the same name keeps the agent it went to.
    expect(toolSentence(hermes({ harness: "pi", brief: "x", title: "Lockfile" }), WS).text).toBe("Delegated to pi: Lockfile");
  });
  it("names the task each follow-up call touched", () => {
    const mcp = (name: string, a: object) => call(`mcp__awui-orchestrate__${name}`, a);
    expect(toolSentence(call("task_status", { taskId: "ab12" }), WS).text).toBe("Checked task ab12");
    expect(toolSentence(call("task_status"), WS).text).toBe("Checked its tasks");
    expect(toolSentence(call("task_cancel", { taskId: "ab12" }), WS).text).toBe("Stopped task ab12");
    expect(toolSentence(call("thread_send", { taskId: "ab12", text: "go on" }), WS).text).toBe("Messaged task ab12");
    expect(toolSentence(mcp("thread_read", { taskId: "ab12" }), WS).text).toBe("Read task ab12");
    expect(toolSentence(mcp("thread_wait", { taskIds: ["ab12", "cd34"] }), WS).text).toBe("Waited on 2 tasks");
    expect(toolSentence({ ...mcp("thread_wait", { taskIds: ["ab12"] }), status: "running" }, WS).text).toBe("Waiting on task ab12");
    expect(toolSentence(call("list_profiles"), WS).text).toBe("Listed the agents");
  });
});

describe("a call with no command of its own", () => {
  it("says what it was rather than standing targetless", () => {
    // Claude's `BashOutput {shell_id}` names no command, and its summary is empty.
    const out = toolSentence(tool({ name: "BashOutput", category: "command", args: args({ shell_id: "abc" }), output: "one line\n" }), WS);
    expect(out.text).toBe("Ran bash output");
    expect(out.target).toBe("bash output");
  });
});

describe("a call's time on its row", () => {
  it("says nothing under the threshold, and the settled time after", () => {
    const call = tool({ name: "bash", category: "command" });
    const done = { ...call, at: 1_000, endedAt: 1_000 + TOOK_AFTER_MS + 200 };
    // A quick read's "0.2s" is noise, so a call under the threshold shows nothing at all.
    expect(callDuration({ ...done, endedAt: 1_200 }, 5_000)).toBeUndefined();
    expect(callDuration(done, 5_000)).toBe(callTime(TOOK_AFTER_MS + 200));
    // A call with no times of its own says nothing either.
    expect(callDuration(call, 5_000)).toBeUndefined();
  });
  it("ticks while the call runs, and only once it has gone on that long", () => {
    const running = { ...tool({ name: "bash", category: "command" }), status: "running" as const, at: 1_000 };
    expect(callDuration(running, 1_000 + TOOK_AFTER_MS - 1)).toBeUndefined();
    expect(callDuration(running, 1_000 + 4_000)).toBe("4s");
    expect(callDuration(running, 1_000 + 64_000)).toBe("1m 4s");
  });
});

describe("a script and the calls it made from inside it", () => {
  const inner = (id: string, category: ToolCategory, a: object, extra: Partial<ScriptCall> = {}): ScriptCall => ({ id, name: category === "command" ? "bash" : category, args: args(a), category, summary: "", paths: [], status: "done", ...extra });
  const read = (id: string, path: string, extra: Partial<ScriptCall> = {}) => inner(id, "read", { path }, extra);
  const bash = (id: string, command: string, extra: Partial<ScriptCall> = {}) => inner(id, "command", { command }, extra);
  const grep = (id: string, pattern: string, extra: Partial<ScriptCall> = {}) => inner(id, "search", { pattern }, extra);
  const script = (calls: ScriptCall[] | undefined, over: Partial<ToolItem> = {}): ToolItem => ({ ...tool({ name: "codemode", category: "other", toolKind: "script", args: "// Find the order\nconst a = await read()", ...over }), ...(calls ? { script: { calls } } : {}) });

  it("falls back to what the script was for until it records a call", () => {
    expect(toolSentence(script(undefined), WS).text).toBe("Ran a script: Find the order");
    expect(toolSentence(script([]), WS).text).toBe("Ran a script: Find the order");
    expect(scriptSummary(script([]), WS)).toBeUndefined();
    // A dropped call has no name left to word, so it makes no title of its own; the badge still counts it.
    expect(toolSentence({ ...script([]), script: { calls: [], dropped: 3 } }, WS)).toMatchObject({ text: "Ran a script: Find the order", facts: ["3 calls"] });
  });

  it("reads one call as that call's own row, in that call's tense", () => {
    expect(toolSentence(script([read("1", `${WS}/src/app.ts`)]), WS)).toMatchObject({ verb: "Read", target: "src/app.ts", code: true, text: "Read src/app.ts", facts: ["1 call"] });
    expect(toolSentence(script([read("1", `${WS}/src/app.ts`, { status: "running" })]), WS).text).toBe("Reading src/app.ts");
    // A finished read on a script that still runs keeps its own past tense.
    expect(toolSentence({ ...script([read("1", `${WS}/src/app.ts`)]), status: "running" }, WS).text).toBe("Read src/app.ts");
    expect(toolSentence(script([grep("1", "listen", { status: "running" })]), WS).text).toBe("Searching for listen");
  });

  it("inherits none of the inner call's facts, failure, or error", () => {
    const failed = read("1", `${WS}/src/app.ts`, { status: "error", error: "ENOENT: no such file" });
    const sentence = toolSentence(script([failed]), WS);
    expect(sentence).toMatchObject({ text: "Couldn't read src/app.ts", facts: ["1 call", "1 failed"] });
    expect(sentence.failed).toBeUndefined();
    expect(sentence.error).toBeUndefined();
  });

  it("counts calls of one kind and names them", () => {
    const commands = script([bash("1", "grep -rn listen src"), bash("2", "cat README.md")]);
    expect(toolSentence(commands, WS)).toMatchObject({ verb: "Ran", target: "2 commands", rest: ": grep, cat", code: false, text: "Ran 2 commands: grep, cat", facts: ["2 calls"] });
    expect(scriptSummary(commands, WS)?.text).toBe("Ran 2 commands: grep, cat");
    // Several calls of one kind follow the script's tense.
    expect(toolSentence({ ...commands, status: "running" }, WS).text).toBe("Running 2 commands: grep, cat");
    expect(toolSentence({ ...commands, status: "error" }, WS).text).toBe("Couldn't run 2 commands: grep, cat");
    // A file is named by its basename, a search by its pattern, and each kind takes its own noun.
    expect(toolSentence(script([read("1", `${WS}/src/app.ts`), read("2", `${WS}/src/shared/tool-row.ts`)]), WS).text).toBe("Read 2 files: app.ts, tool-row.ts");
    expect(toolSentence(script([grep("1", "foo"), grep("2", "bar")]), WS).text).toBe("Searched for 2 patterns: foo, bar");
  });

  it("words mixed kinds as counts, in the order they first appeared", () => {
    const mixed = script([grep("1", "sortSessions"), read("2", `${WS}/src/web/session-order.ts`), read("3", `${WS}/tests/unit/session-order.test.ts`), bash("4", "npx vitest run tests/unit/session-order.test.ts")]);
    expect(toolSentence(mixed, WS)).toMatchObject({ verb: "Searched for 1 pattern, read 2 files, ran 1 command", target: "", code: false, facts: ["4 calls"] });
    expect(toolSentence(mixed, WS).rest).toBeUndefined();
    expect(toolSentence({ ...mixed, status: "running" }, WS).text).toBe("Searching for 1 pattern, reading 2 files, running 1 command");
    expect(toolSentence({ ...mixed, status: "error" }, WS).text).toBe("Couldn't search for 1 pattern, read 2 files, run 1 command");
    // Edit and write stay apart: their verbs differ.
    expect(toolSentence(script([inner("1", "edit", { path: `${WS}/a.ts` }), inner("2", "edit", { path: `${WS}/b.ts` }), inner("3", "write", { path: `${WS}/c.ts` })]), WS).text).toBe("Edited 2 files, wrote 1 file");
  });

  it("cuts a list that would run long, and counts a repeated name", () => {
    const many = script(["grep a", "cat b", "ls c", "rg d", "wc e", "sed f"].map((command, i) => bash(String(i + 1), command)));
    expect(toolSentence(many, WS).text).toBe("Ran 6 commands: grep, cat, ls, rg, …");
    const long = script([bash("1", `${"x".repeat(40)} a`), bash("2", `${"y".repeat(40)} b`)]);
    expect(toolSentence(long, WS).text).toBe(`Ran 2 commands: ${"x".repeat(40)}, …`);
    expect(toolSentence(script([bash("1", "grep a"), bash("2", "grep b")]), WS).text).toBe("Ran 2 commands: grep ×2");
  });

  it("shows repeat counts with × and keeps first-seen order", () => {
    const five = script(["ls a", "ls b", "ls c", "ls d", "ls e"].map((command, i) => bash(String(i + 1), command)));
    expect(toolSentence(five, WS).text).toBe("Ran 5 commands: ls ×5");
    const mixed = script(["ls a", "ls b", "ls c", "uname -a"].map((command, i) => bash(String(i + 1), command)));
    expect(toolSentence(mixed, WS).text).toBe("Ran 4 commands: ls ×3, uname");
    expect(toolSentence(script([bash("1", "grep a"), bash("2", "grep b")]), WS).text).toBe("Ran 2 commands: grep ×2");
    expect(toolSentence(script([bash("1", "grep a"), bash("2", "cat b")]), WS).text).toBe("Ran 2 commands: grep, cat");
  });

  it("lists distinct inner-call families in first-seen order", () => {
    expect(scriptCallKinds(tool({ name: "codemode", category: "other", args: "{}", script: { calls: [] } }))).toEqual([]);
    expect(scriptCallKinds(script([bash("1", "ls"), bash("2", "pwd")]))).toEqual(["command"]);
    const mixed = script([grep("1", "x"), read("2", `${WS}/a.ts`), bash("3", "npm test"), grep("4", "y")]);
    expect(scriptCallKinds(mixed)).toEqual(["search", "read", "command"]);
  });

  it("grows with the calls a running script has recorded", () => {
    const item = { ...script([bash("1", "grep -rn listen src", { status: "running" })]), status: "running" as const };
    expect(toolSentence(item, WS).text).toBe("Running grep -rn listen src");
    const grown = { ...item, script: { calls: [...(item.script?.calls ?? []), bash("2", "cat README.md")] } };
    expect(toolSentence(grown, WS)).toMatchObject({ text: "Running 2 commands: grep, cat", facts: ["2 calls"] });
  });
});

describe("jobEndSentence", () => {
  // awui-view's `job_end` answers the same cases.
  const cases = JSON.parse(readFileSync(new URL("../fixtures/job-ends.json", import.meta.url), "utf8")) as Array<{ line: string; agent?: boolean; sentence: object | null }>;
  it.each(cases)("$line", ({ line, agent, sentence }) => {
    expect(jobEndSentence(line)).toEqual(sentence && { ...sentence, agent });
  });
});
