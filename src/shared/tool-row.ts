// A tool call worded as a sentence the way a person would report the work:
// "Read src/app.ts", "Searching for quokka in src", "Couldn't run npm test".
// Running uses the present participle, done the past tense, a failure "Couldn't …".
// The facts beside it ("412 lines", "+12 −3") are only what the item itself holds;
// nothing is guessed, so a call this module cannot read shows just its time.
// Pure and shared (src/shared), so the web tool row, the terminal client's rows, and
// the Tern client word a call the same way; each keeps its own layout around it.
import { awuiOpenCodeTool } from "./awui-mcp.js";
import type { ScriptCall, ToolItem } from "./protocol.js";
import { toolArgs, toolFacts } from "./output-facts.js";
import { relativePath } from "./relative-path.js";
import { formatDuration, formatSpan } from "./time-words.js";

export interface ToolSentence {
  /** "Read", "Searching for", "Couldn't read". */
  verb: string;
  /** What it acted on: a path, a pattern, a command, a server. */
  target: string;
  /** What follows the target: "in src", ": list issues", "(7 steps)". */
  rest?: string;
  /** True when the target is code (a path, a pattern, a command) and reads in the mono face. */
  code: boolean;
  /** What is known of the result: ["412 lines"]. Empty when nothing can be said. */
  facts: string[];
  /** The first line of the failure, for a call that errored. */
  error?: string;
  /** A parsed result tally contains failures, independent of the command's exit status. */
  failed?: boolean;
  /** The whole sentence as plain words, for a name and for the live phase. */
  text: string;
}

type Args = Record<string, unknown>;
type Tense = "running" | "done" | "error";

const str = (v: unknown): string | undefined => (typeof v === "string" && v.trim() ? v.trim() : undefined);
const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
const COMMAND_CUT = 60;
const ERROR_CUT = 140;

/** `list_issues`, `listIssues`, `list-issues` → "list issues". */
export function toolWords(name: string): string {
  return name
    .replace(/([a-z\d])([A-Z])/g, "$1 $2")
    .split(/[_\-.\s]+/)
    .filter(Boolean)
    .join(" ")
    .toLowerCase();
}

/** An MCP tool's name, `mcp__<server>__<tool>`, split in two. */
function mcpParts(name: string): { server: string; tool: string } | undefined {
  const m = /^mcp__(.+?)__(.+)$/.exec(name);
  return m ? { server: m[1] as string, tool: m[2] as string } : undefined;
}

/** The awui orchestration surface's tools, as the extension registers them (src/server/orchestration/tools.ts). */
export const ORCHESTRATION_TOOLS = ["delegate_task", "task_status", "task_cancel", "thread_send", "thread_read", "thread_wait", "list_profiles"] as const;

/** The MCP server the same tools reach Claude Code, Codex, and DSH through; OpenCode registers one per chat (`awui-o-<id>_<tool>`). */
const ORCH_MCP_PREFIX = "mcp__awui-orchestrate__";

/** The orchestration tool a call names, plain, as `mcp__awui-orchestrate__<tool>`, or as OpenCode writes it; undefined for anything else. */
export function orchestrationTool(name: string): string | undefined {
  const bare = name.startsWith(ORCH_MCP_PREFIX) ? name.slice(ORCH_MCP_PREFIX.length) : (awuiOpenCodeTool(name, "orchestrate") ?? name);
  return (ORCHESTRATION_TOOLS as readonly string[]).includes(bare) ? bare : undefined;
}

/**
 * Whether a call's args are awui's own delegation (`brief`, `harness`, `title`…), not a harness's
 * own tool of the same name. The server reads it the same way, so its children never become runs.
 */
export function awuiDelegation(args: Record<string, unknown>): boolean {
  return [args.harness, args.profile, args.brief, args.title, args.taskId].some((v) => str(v) !== undefined);
}

/**
 * The goal a harness's own `delegate_task` was given (Hermes: `tasks[].goal`, else `context`).
 * awui's own delegation has no goal: it names the task in `brief` and `title`.
 */
function delegationGoal(args: Args): string | undefined {
  if (awuiDelegation(args)) return undefined;
  const first = (Array.isArray(args.tasks) ? args.tasks : []).find((t): t is Args => typeof t === "object" && t !== null);
  return str(first?.goal) ?? str(first?.context) ?? str(args.goal);
}

/** Output lines, not counting the newline that ends it. */
function lineCount(output: string): number {
  const trimmed = output.replace(/\n+$/, "");
  return trimmed ? trimmed.split("\n").length : 0;
}

/** Words a failure's own line carries; a command's first line is usually its banner ("Running 1 test"), not the reason. */
const ERROR_WORDS = /\b(error|errors|fail(ed|ure)?|fatal|exception|denied|not found|no such|cannot|can't|unable|invalid|timed? ?out|refused|panic)\b/i;

/**
 * The line that says why a call failed, cut to a line a row can carry: the last line naming an error, else
 * the last line. A line too short to say anything (a `grep -c`'s "0") is no reason, and none is shown.
 */
export function errorLine(output: string): string | undefined {
  const lines = output.split("\n").map((l) => l.trim()).filter(Boolean);
  const line = lines.findLast((l) => ERROR_WORDS.test(l)) ?? lines[lines.length - 1];
  if (!line || !/[a-z]{3}/i.test(line)) return undefined;
  return line.length > ERROR_CUT ? `${line.slice(0, ERROR_CUT - 1)}…` : line;
}

/** A command's first line worth showing: the model's leading `# note` lines are skipped, a shebang is not a note. Cut to `cut` characters (60; a surface that truncates by its own width passes Infinity). */
export function commandLine(cmd: string, cut = COMMAND_CUT): string {
  const lines = cmd.split("\n").map((l) => l.trim()).filter(Boolean);
  // Agents start most commands by changing into the project ("cd /home/me/app && …"); the row says what ran, not where.
  const line = (lines.find((l) => !l.startsWith("#") || l.startsWith("#!")) ?? lines[0] ?? "").replace(/^(?:cd\s+(?:"[^"]*"|'[^']*'|\S+)\s*(?:&&|;)\s*)+/, "");
  return line.length > cut ? `${line.slice(0, cut - 1)}…` : line;
}

function hostAndPath(url: string): string {
  return url.replace(/^[a-z][a-z\d+.-]*:\/\//i, "").replace(/[?#].*$/, "").replace(/\/+$/, "");
}

const VERBS: Record<string, Record<Tense, string>> = {
  read: { running: "Reading", done: "Read", error: "Couldn't read" },
  cwd: { running: "Checking", done: "Checked", error: "Couldn't check" },
  search: { running: "Searching for", done: "Searched for", error: "Couldn't search for" },
  edit: { running: "Editing", done: "Edited", error: "Couldn't edit" },
  write: { running: "Writing", done: "Wrote", error: "Couldn't write" },
  command: { running: "Running", done: "Ran", error: "Couldn't run" },
  fetch: { running: "Fetching", done: "Fetched", error: "Couldn't fetch" },
  websearch: { running: "Searching the web for", done: "Searched the web for", error: "Couldn't search the web for" },
  mcp: { running: "Asking", done: "Asked", error: "Couldn't ask" },
  // omp's ask tool: one HTML form for the person, not a tool named "ask".
  ask: { running: "Asking", done: "Asked", error: "Couldn't ask" },
  skill: { running: "Loading skill", done: "Loaded skill", error: "Couldn't load skill" },
  agents: { running: "Running", done: "Ran", error: "Couldn't run" },
  // Background jobs: a wait on them, a look at their list, one stopped.
  jobwait: { running: "Waiting on", done: "Waited on", error: "Couldn't wait on" },
  joblist: { running: "Checking", done: "Checked", error: "Couldn't check" },
  jobstop: { running: "Stopping", done: "Stopped", error: "Couldn't stop" },
  jobstart: { running: "Starting", done: "Started", error: "Couldn't start" },
  plan: { running: "Updating", done: "Updated", error: "Couldn't update" },
  // rpiv-todo's `todo`: one action on a numbered list, each worded as what it did.
  todo_create: { running: "Adding", done: "Added", error: "Couldn't add" },
  todo_update: { running: "Updating", done: "Updated", error: "Couldn't update" },
  todo_delete: { running: "Deleting", done: "Deleted", error: "Couldn't delete" },
  todo_get: { running: "Reading", done: "Read", error: "Couldn't read" },
  todo_list: { running: "Listing", done: "Listed", error: "Couldn't list" },
  todo_clear: { running: "Clearing", done: "Cleared", error: "Couldn't clear" },
  render: { running: "Rendering", done: "Rendered", error: "Couldn't render" },
  // The orchestration surface: a delegation to another agent, then what follows it. Each names
  // the task it touched, so a run of them reads as one thread of work.
  delegate: { running: "Delegating to", done: "Delegated to", error: "Couldn't delegate to" },
  // A harness's own delegation (Hermes's `delegate_task`): the goal it was given. The colon
  // rides on the verb, so every client puts the goal straight after it.
  delegate_goal: { running: "Delegating:", done: "Delegated:", error: "Couldn't delegate:" },
  task_status: { running: "Checking", done: "Checked", error: "Couldn't check" },
  task_cancel: { running: "Stopping", done: "Stopped", error: "Couldn't stop" },
  thread_send: { running: "Messaging", done: "Messaged", error: "Couldn't message" },
  thread_read: { running: "Reading", done: "Read", error: "Couldn't read" },
  thread_wait: { running: "Waiting on", done: "Waited on", error: "Couldn't wait on" },
  list_profiles: { running: "Listing", done: "Listed", error: "Couldn't list" },
  // A script that runs other tools from inside it (Pi's codemode): what it is for follows the colon, when it says.
  script: { running: "Running a script", done: "Ran a script", error: "Script failed" },
  script_goal: { running: "Running a script:", done: "Ran a script:", error: "Script failed:" },
  // Several calls on an object in a script's scope (omp's `commit`, `browser`): no tool's own verb fits them.
  step: { running: "Making", done: "Made", error: "Couldn't make" },
  other: { running: "Using", done: "Used", error: "Couldn't use" },
};

/**
 * What a script is for, from its own source: its opening comment when it has one (`//`, not a `// @options` line; `#`
 * in Python, not a `#!` one), else its first line of code. `code` says which, so a row draws the code in the mono face
 * and the comment as words.
 */
export function scriptPurpose(source: string, cut = COMMAND_CUT, language = "js"): { text: string; code: boolean } | undefined {
  const lines = source.split("\n").map((l) => l.trim()).filter(Boolean);
  const first = lines[0];
  const fit = (text: string) => (text.length > cut ? `${text.slice(0, cut - 1)}…` : text);
  if (language === "py") {
    const said = first?.startsWith("#") && !first.startsWith("#!") ? first.replace(/^#+\s*/, "") : undefined;
    if (said && /[a-z]{3}/i.test(said)) return { text: fit(said), code: false };
    const line = lines.find((l) => !l.startsWith("#"));
    return line ? { text: fit(line), code: true } : undefined;
  }
  const comment = first?.startsWith("//") ? first.replace(/^\/\/+\s*/, "") : undefined;
  if (comment && !comment.startsWith("@") && /[a-z]{3}/i.test(comment)) return { text: fit(comment), code: false };
  const line = lines.find((l) => !l.startsWith("//") && !l.startsWith("/*") && !l.startsWith("*"));
  return line ? { text: fit(line), code: true } : undefined;
}

/** "4 calls", and "1 failed" when any did: what a script's record says of the calls it made. */
export function scriptFacts(item: ToolItem): string[] {
  const calls = item.script?.calls ?? [];
  const total = calls.length + (item.script?.dropped ?? 0);
  if (total === 0) return [];
  const failed = calls.filter((c) => c.status === "error").length;
  return [plural(total, "call"), ...(failed > 0 ? [`${failed} failed`] : [])];
}

/** A script's source: the server keeps a codemode call's arguments as its code, an older snapshot as `{ "code": … }`. */
export function scriptSource(item: ToolItem): string {
  const parsed = toolArgs(item.args);
  return typeof parsed.code === "string" ? parsed.code : item.args;
}

/** Whether a call is a script (Pi's codemode): the server's family, its record, or a replayed call's name. */
export function isScriptCall(item: ToolItem): boolean {
  return item.toolKind !== undefined ? item.toolKind === "script" : item.script !== undefined || item.name === "codemode";
}

/** An inner call's family: the verb its row is worded with, and the noun its count takes. */
const CALL_KINDS = {
  read: { verb: "read", noun: "file" },
  edit: { verb: "edit", noun: "file" },
  write: { verb: "write", noun: "file" },
  command: { verb: "command", noun: "command" },
  search: { verb: "search", noun: "pattern" },
  fetch: { verb: "fetch", noun: "page" },
  websearch: { verb: "websearch", noun: "query" },
  agents: { verb: "agents", noun: "agent" },
  step: { verb: "step", noun: "call" },
  other: { verb: "other", noun: "tool" },
} as const;

export type CallKind = keyof typeof CALL_KINDS;

/** Named calls shown in an aggregate title's list, before the rest becomes an ellipsis. */
const NAMES_SHOWN = 4;

/** An inner call's family, from the category the server stated: a page read is told from a web query by its args. */
function scriptCallKind(call: ScriptCall): CallKind {
  if (call.step) return "step";
  switch (call.category) {
    case "read":
      return "read";
    case "edit":
      return "edit";
    case "write":
      return "write";
    case "command":
      return "command";
    case "search":
      return "search";
    case "web": {
      const a = toolArgs(call.args);
      return str(a.url) !== undefined || Array.isArray(a.urls) ? "fetch" : "websearch";
    }
    case "agent":
      return "agents";
    default:
      return "other";
  }
}

/** Distinct inner-call families in first-seen order; empty when the script recorded no kept calls. */
export function scriptCallKinds(item: ToolItem): CallKind[] {
  const seen = new Set<CallKind>();
  const out: CallKind[] = [];
  for (const call of item.script?.calls ?? []) {
    const kind = scriptCallKind(call);
    if (seen.has(kind)) continue;
    seen.add(kind);
    out.push(kind);
  }
  return out;
}

/** An inner call worded exactly as its own row would be. A step is the code it called, whatever its arguments look like. */
export function scriptCallSentence(call: ScriptCall, workspace: string): ToolSentence {
  const sentence = sentenceOf(callItem(call), workspace, false);
  if (!call.step) return sentence;
  return { ...sentence, target: call.summary, code: true, text: `${sentence.verb} ${call.summary}` };
}

/** An inner call as the item its own row is worded from. */
function callItem(call: ScriptCall): ToolItem {
  return {
    kind: "tool",
    id: call.id,
    name: call.name,
    args: call.args,
    status: call.status === "running" ? "running" : call.status === "error" ? "error" : "done",
    output: call.error ?? "",
    truncated: false,
    category: call.category,
    summary: call.summary,
    paths: call.paths,
  };
}

/** A call's short name for a list: a command's first word, a file's basename, else the target as it stands. */
function callName(kind: CallKind, target: string): string {
  // "commit.take(**)" is a `commit.take`, "open app http://…" an `open`.
  if (kind === "step") return /^[^\s(]*/.exec(target)?.[0] ?? target;
  const name = kind === "command" ? (target.split(/\s+/)[0] ?? target) : kind === "read" || kind === "edit" || kind === "write" ? (target.split("/").pop() ?? target) : target;
  return name.length > COMMAND_CUT ? `${name.slice(0, COMMAND_CUT - 1)}…` : name;
}

/** The names a count is followed by: at most four, each with ` ×N` when it ran more than once, and cut once the line would run long. */
function nameList(names: string[]): string {
  const counts = new Map<string, number>();
  for (const name of names.filter(Boolean)) counts.set(name, (counts.get(name) ?? 0) + 1);
  const shown: string[] = [];
  let width = 0;
  for (const [name, n] of counts) {
    const label = n > 1 ? `${name} ×${n}` : name;
    const cost = label.length + (shown.length > 0 ? 2 : 0);
    if (shown.length >= NAMES_SHOWN || (shown.length > 0 && width + cost > COMMAND_CUT)) break;
    shown.push(label);
    width += cost;
  }
  return `${shown.join(", ")}${shown.length < counts.size ? ", …" : ""}`;
}

/** The verb of a call's later segment in a mixed title: lowercase, and without the "Couldn't" the first one carries. */
function laterVerb(kind: CallKind, tense: Tense): string {
  const verb = (VERBS[CALL_KINDS[kind].verb] as Record<Tense, string>)[tense];
  const bare = tense === "error" ? verb.replace(/^Couldn't /, "") : verb;
  return bare.charAt(0).toLowerCase() + bare.slice(1);
}

/**
 * A script's title from the calls it made from inside it (Pi's codemode), so a folded row says what the script
 * did rather than what it was written as: one call reads as that call's own row, several of one kind as a count
 * and their names ("Ran 2 commands: grep, cat"), and mixed kinds as counts in the order they appeared
 * ("Searched for 1 pattern, read 2 files, ran 1 command"). Undefined when it recorded no call, so the row falls
 * back to what the script was for. A dropped call has no name left to word, so it is not counted here; the row's
 * facts still count it.
 */
export function scriptSummary(item: ToolItem, workspace: string): ToolSentence | undefined {
  const calls = item.script?.calls ?? [];
  if (calls.length === 0) return undefined;
  const facts = scriptFacts(item);
  // An inner call's own tense, and none of its facts: how it went is the script's badge, not this row's.
  const plain = (sentence: ToolSentence): ToolSentence => ({ verb: sentence.verb, target: sentence.target, ...(sentence.rest ? { rest: sentence.rest } : {}), code: sentence.code, facts, text: sentence.text });
  if (calls.length === 1) return plain(scriptCallSentence(calls[0] as ScriptCall, workspace));
  const groups = new Map<CallKind, ToolSentence[]>();
  for (const call of calls) {
    const kind = scriptCallKind(call);
    const rows = groups.get(kind) ?? [];
    rows.push(scriptCallSentence(call, workspace));
    groups.set(kind, rows);
  }
  const tense = item.status;
  if (groups.size === 1) {
    const [kind, rows] = [...groups.entries()][0] as [CallKind, ToolSentence[]];
    const verb = (VERBS[CALL_KINDS[kind].verb] as Record<Tense, string>)[tense];
    const target = plural(rows.length, CALL_KINDS[kind].noun);
    const named = nameList(rows.map((row) => callName(kind, row.target)));
    const rest = named ? `: ${named}` : undefined;
    return { verb, target, ...(rest ? { rest } : {}), code: false, facts, text: `${verb} ${target}${rest ?? ""}` };
  }
  // Mixed kinds: counts only, since no shared noun would name them all without a list that outgrows the row.
  const segments = [...groups.entries()].map(([kind, rows], i) => {
    const count = plural(rows.length, CALL_KINDS[kind].noun);
    if (i === 0) return `${(VERBS[CALL_KINDS[kind].verb] as Record<Tense, string>)[tense]} ${count}`;
    return `${laterVerb(kind, tense)} ${count}`;
  });
  return { verb: segments.join(", "), target: "", code: false, facts, text: segments.join(", ") };
}

/** "412 lines" for the output a read printed; "partial" when the harness cut it. */
function readFacts(item: ToolItem): string[] {
  const n = lineCount(item.output);
  if (n === 0) return [];
  return item.truncated ? ["partial"] : [plural(n, "line")];
}

/** "+12 −3" for an edit, from the diff the harness reported. */
export function changeFact(added: number, removed: number): string | undefined {
  const parts = [added > 0 ? `+${added}` : "", removed > 0 ? `−${removed}` : ""].filter(Boolean);
  return parts.length > 0 ? parts.join(" ") : undefined;
}

/**
 * A harness's own acknowledgments of an edit, word for word ("Edited src/app.ts (+1 −1)"), for the case where it is
 * all the output says and it agrees with the diff on screen: the row's sentence names the file and its facts carry
 * the same +a −r, so the body leaves the echo out. Any other output — a warning, an error, another tally — stays.
 */
export function echoesDiff(output: string | undefined, diff: { added: number; removed: number }): boolean {
  if (!output) return false;
  const m = /^Edited\s+.+?\s+\(\+(\d+)\s+[-−](\d+)\)$/.exec(output.trim());
  return m !== null && Number(m[1]) === diff.added && Number(m[2]) === diff.removed;
}

/** The actions rpiv-todo's `todo` takes; any other `action` belongs to another tool. */
const TODO_ACTIONS = new Set(["create", "update", "list", "get", "delete", "clear"]);

/** A todo or plan call in any harness's spelling: Pi/omp's `todo`, Claude's `TodoWrite`, `ExitPlanMode`, `plan_mode_complete`. */
export function isPlanCall(name: string, hasPlan = false): boolean {
  return hasPlan || /todo|exitplanmode|plan_mode|(^|_)plan($|_)/i.test(name);
}

function todoCount(args: Args): { done: number; total: number } | undefined {
  if (!Array.isArray(args.todos)) return undefined;
  const todos = args.todos.filter((t): t is Args => typeof t === "object" && t !== null);
  return { done: todos.filter((t) => /done|complete/.test(String(t.status ?? ""))).length, total: todos.length };
}

/**
 * A call as a sentence. `workspace` makes paths project-relative. What
 * output-facts.ts read from the output wins; when it read none, the basic counts
 * (lines, results, +a −r) stand in, except on a failure, whose output is the error.
 */
export function toolSentence(item: ToolItem, workspace: string): ToolSentence {
  return sentenceOf(item, workspace);
}

/**
 * A call as a sentence. `script` is false for a call a script made from inside itself: that record is worded by
 * the row that holds it, and a script of scripts would otherwise recurse.
 */
function sentenceOf(item: ToolItem, workspace: string, script = true): ToolSentence {
  const parsed = toolFacts(item);
  const tense: Tense = item.status;
  const args = toolArgs(item.args);
  const settled = item.status !== "running";
  const path = item.paths[0] ?? str(args.path) ?? str(args.file_path);
  const rel = (p: string) => relativePath(p, workspace);
  const make = (kind: string, target: string, code: boolean, rest: string | undefined, facts: string[]): ToolSentence => {
    const verb = (VERBS[kind] as Record<Tense, string>)[tense];
    // A failure's output is the error, so output-derived counts are dropped; a reported exit code is
    // metadata, not output, so it still reads beside the reason.
    const known = parsed.facts.length > 0 ? parsed.facts : item.status === "error" ? facts.filter((f) => f.startsWith("exit ")) : facts;
    // A run that finished with a failing test says which one, though the call itself did not fail.
    const error = parsed.error ?? (item.status === "error" ? errorLine(item.output) : undefined);
    const tail = rest ? (rest.startsWith(":") ? rest : ` ${rest}`) : "";
    return { verb, target, ...(rest ? { rest } : {}), code, facts: known, ...(error ? { error } : {}), ...(parsed.failed ? { failed: true } : {}), text: `${verb}${target ? ` ${target}` : ""}${tail}` };
  };

  // A harness's own `delegate_task` (Hermes) names the goal it was given, while its card runs and
  // after it settles. awui's own delegation is worded further down, by the agent it went to.
  if (/^delegate_?task$/i.test(item.name)) {
    const goal = delegationGoal(args);
    if (goal) return make("delegate_goal", commandLine(goal, 50), false, undefined, []);
  }

  if (item.subagents) {
    const runs = item.subagents.runs;
    const names = [...new Set(runs.map((r) => r.agent).filter(Boolean))].slice(0, 3);
    const counts = (["done", "failed", "running"] as const).map((s) => [s, runs.filter((r) => r.status === s).length] as const).filter(([, n]) => n > 0);
    return make("agents", plural(runs.length, "agent"), false, names.length > 0 ? `: ${names.join(", ")}` : undefined, counts.map(([s, n]) => `${n} ${s}`));
  }
  if (item.htmlRender) return make("render", item.htmlRender.title, false, undefined, []);

  // A script says what the agent called it (omp's title), else which calls it made from inside it, else what it was
  // for when it recorded none; its output is the script's own, not a tally to read.
  if (script && isScriptCall(item)) {
    const title = item.script?.title;
    const summary = title ? make("script_goal", title, false, undefined, []) : scriptSummary(item, workspace);
    const purpose = scriptPurpose(scriptSource(item), COMMAND_CUT, item.script?.language);
    const sentence = summary ?? (purpose ? make("script_goal", purpose.text, purpose.code, undefined, []) : make("script", "", false, undefined, []));
    const { failed: _tally, ...rest } = sentence;
    return { ...rest, facts: scriptFacts(item) };
  }

  // A call about background jobs says which: the wait on them, the list looked at, the one stopped or started.
  const jobs = item.jobs ?? [];
  // The server decided the family (agent-events.ts `toolKindOf`); a replayed call falls back to its jobs.
  const jobRow = item.toolKind !== undefined ? item.toolKind === "job" : jobs.length > 0 && item.category !== "command";
  if (jobRow) {
    const one = jobs.length === 1 ? jobs[0] : undefined;
    // One job is named by its id, then what it is for ("Waiting on bg_1: Running the e2e suite").
    const named = one ? one.id : plural(jobs.length, "job");
    const why = one?.title ? `: ${one.title}` : undefined;
    const finished = jobs.filter((j) => j.status !== "running").length;
    const counts = settled && jobs.length > 1 && finished > 0 ? [`${finished} of ${jobs.length} finished`] : [];
    if (/^(wait|await)$/i.test(item.name)) return make("jobwait", named, Boolean(one), why, counts);
    if (/stop|kill/i.test(item.name) || str(args.action) === "stop") return make("jobstop", named, Boolean(one), why, []);
    if (str(args.action) === "spawn" && one) return make("jobstart", one.title ?? one.label, false, "in the background", [one.id]);
    return make("joblist", jobs.length === 1 ? named : "background jobs", Boolean(one), why, counts.length > 0 ? counts : jobs.length > 1 ? [plural(jobs.length, "job")] : []);
  }
  // The orchestration surface: a delegation names the agent it went to (and the task's own
  // title), every call after it names the task it touched. Read before the MCP branch, since the
  // MCP server serves these same tools and they are not one server's own family.
  const orchestration = orchestrationTool(item.name);
  if (orchestration) {
    const id = str(args.taskId);
    const ids = Array.isArray(args.taskIds) ? args.taskIds.filter((v): v is string => typeof v === "string") : [];
    switch (orchestration) {
      case "delegate_task": {
        const to = str(args.harness) ?? str(args.profile) ?? "another agent";
        const title = str(args.title) ?? str(args.brief)?.split("\n")[0] ?? "";
        return make("delegate", to, false, title ? `: ${commandLine(title, 50)}` : undefined, []);
      }
      case "thread_wait": {
        const waited = ids.length > 1 ? plural(ids.length, "task") : ids[0] !== undefined ? `task ${ids[0]}` : "a task";
        return make("thread_wait", waited, false, undefined, []);
      }
      case "task_status":
        return make("task_status", id ? `task ${id}` : "its tasks", false, undefined, []);
      case "thread_read":
        return make("thread_read", id ? `task ${id}` : "a task", false, undefined, []);
      case "thread_send":
        return make("thread_send", id ? `task ${id}` : "a task", false, undefined, []);
      case "task_cancel":
        return make("task_cancel", id ? `task ${id}` : "a task", false, undefined, []);
      default:
        return make("list_profiles", "the agents", false, undefined, []);
    }
  }

  const mcp = mcpParts(item.name);
  if (mcp) return make("mcp", mcp.server, false, `: ${toolWords(mcp.tool)}`, []);

  // rpiv-todo's `todo` acts on one numbered task, so the row says which action, not "the plan".
  // Other tools take an `action` too (bg_task, memory, subagent), so only a todo tool's is a todo's.
  const todoAction = (item.toolKind !== undefined ? item.toolKind === "todo" : /todo/i.test(item.name)) ? str(args.action) : undefined;
  if (todoAction && TODO_ACTIONS.has(todoAction)) {
    if (todoAction === "list" || todoAction === "clear") return make(`todo_${todoAction}`, "the todos", false, undefined, []);
    if (todoAction === "create") {
      const batch = Array.isArray(args.tasks) ? args.tasks.filter((t) => typeof t === "object" && t !== null).length : 0;
      if (batch > 0) return make("todo_create", plural(batch, "todo"), false, undefined, []);
      const subject = str(args.subject);
      return make("todo_create", "a todo", false, subject ? `: ${subject}` : undefined, []);
    }
    const id = typeof args.id === "number" ? `#${args.id}` : "";
    const status = todoAction === "update" ? str(args.status) : undefined;
    return make(`todo_${todoAction}`, id || "a todo", false, status ? `to ${status.replace(/_/g, " ")}` : undefined, []);
  }

  // The server's family draws a plan and a todo list the same way; a replayed call falls back to its name.
  const planRow = item.toolKind !== undefined ? item.toolKind === "plan" || item.toolKind === "todo" : isPlanCall(item.name, item.plan !== undefined);
  if (planRow) {
    const todos = todoCount(args);
    return make("plan", "the plan", false, todos ? `(${plural(todos.total, "step")})` : undefined, todos && todos.total > 0 ? [`${todos.done} of ${todos.total} done`] : []);
  }


  if (item.toolKind !== undefined ? item.toolKind === "ask" : (item.name === "ask" || item.name === "clarify") && item.category === "other") return make("ask", "a question", false, undefined, []);
  if (item.toolKind === "cwd") return make("cwd", "the working directory", false, undefined, []);

  switch (item.category) {
    case "read": {
      // A skill's own name is what it loaded. Only its result is text content, not a file's numbered lines.
      const skill = item.name === "skill" || item.name === "load_skill" || item.name === "skill_view";
      if (skill) {
        const skillArgs = str(args.name) ?? item.summary;
        const rest = path ? `(${rel(path)})` : undefined;
        return make(item.name === "skill_view" ? "read" : "skill", skillArgs, false, rest, []);
      }
      return make("read", path ? rel(path) : item.summary, true, undefined, settled ? readFacts(item) : []);
    }
    case "edit":
    case "write": {
      const stat = item.diffStat ?? item.diff;
      const change = stat ? changeFact(stat.added, stat.removed) : undefined;
      const facts = item.category === "write" ? (stat && stat.added > 0 ? [`+${stat.added}`] : []) : change ? [change] : [];
      return make(item.category, path ? rel(path) : item.summary, true, undefined, settled ? facts : []);
    }
    case "command": {
      // A call that names no command of its own (Claude's `BashOutput {shell_id}`, a tool that fills its
      // command in later) says what it is rather than standing targetless with an empty summary.
      const cmd = str(args.command) ?? str(args.cmd) ?? str(args.script) ?? str(args.code) ?? str(args.input) ?? (item.summary || toolWords(item.name));
      const n = lineCount(item.output);
      // A reported exit code says more than a line count (OpenCode reports one; a parsed test
      // run still wins, since its summary says the most). Success is the expected case, so a
      // clean 0 keeps the line count and only a failure's code — or any nonzero one — is a word.
      const exit = typeof item.exitCode === "number" && (item.status === "error" || item.exitCode !== 0) ? [`exit ${item.exitCode}`] : [];
      // Left running in the background: the row says so, and as which job.
      const background = item.jobs?.[0];
      if (background) return make("command", commandLine(cmd), true, undefined, settled ? [`in background · ${background.id}`] : []);
      return make("command", commandLine(cmd), true, undefined, settled ? (exit.length > 0 ? exit : [n > 0 ? plural(n, "line") : "no output"]) : []);
    }
    case "search": {
      const pattern = str(args.pattern) ?? str(args.query) ?? str(args.regex) ?? str(args.glob) ?? str(args.name) ?? str(args.q) ?? item.summary;
      const dir = str(args.path) ?? str(args.directory) ?? str(args.dir) ?? item.paths[0];
      const where = dir && rel(dir) !== "." && dir !== workspace ? rel(dir) : undefined;
      const n = lineCount(item.output);
      // A cut output cannot be counted, so it shows no count rather than a wrong one.
      const facts = !settled ? [] : n === 0 ? ["no results"] : item.truncated ? [] : [plural(n, "result")];
      return make("search", pattern, true, where ? `in ${where}` : undefined, facts);
    }
    case "web": {
      const url = str(args.url) ?? (Array.isArray(args.urls) ? str(args.urls[0]) : undefined);
      if (url) return make("fetch", hostAndPath(url), true, undefined, []);
      const query = str(args.query) ?? str(args.q) ?? (Array.isArray(args.queries) ? str(args.queries[0]) : undefined) ?? item.summary;
      return make("websearch", query, false, undefined, []);
    }
    case "agent":
      return make("agents", item.summary || toolWords(item.name), false, undefined, []);
    default:
      return make("other", toolWords(item.name), false, undefined, []);
  }
}

/** A call's time as a row shows it: milliseconds under a second, tenths under ten seconds, then the fold's "2m 5s". */
export function callTime(ms: number): string {
  return ms < 1000 ? `${Math.round(Math.max(0, ms))}ms` : formatSpan(ms);
}

/** Under this a duration says nothing ("0.2s" on every quick read is noise): the web row's threshold, shared. */
export const TOOK_AFTER_MS = 1500;

/**
 * A call's duration as a row shows it, or nothing under the threshold: while it runs, how long it has been
 * going by `now`; once it settles, how long it took. `now` is only read for a running call.
 */
export function callDuration(item: ToolItem, now: number): string | undefined {
  if (item.at === undefined) return undefined;
  const running = item.status === "running";
  const ms = running ? Math.max(0, now - item.at) : item.endedAt !== undefined ? item.endedAt - item.at : undefined;
  if (ms === undefined || ms < TOOK_AFTER_MS) return undefined;
  return running ? formatDuration(ms) : callTime(ms);
}

/** How a background task's end is told (jobs.ts `jobEndLine`, Claude Code's own summary): `Background command "Build" completed (exit code 0)`. */
const JOB_END = /^(Background command|Background agent|Agent|Monitor) "([\s\S]+)" (completed|finished|stream ended|failed|was stopped)\b([\s\S]*)$/;

/**
 * That line as a call's sentence, so the end reads as the start did: "Finished Build", with "in background" beside it.
 * Null for any other notice, which keeps its own words. awui-view's `tool_row::job_end` is the same.
 */
export function jobEndSentence(line: string): (ToolSentence & { agent: boolean }) | null {
  const [, who = "", target = "", how = "", tail = ""] = JOB_END.exec(line.trim()) ?? [];
  if (!how) return null;
  const failed = how === "failed";
  const verb = failed ? "Failed" : how === "was stopped" ? "Stopped" : "Finished";
  const exit = /exit code (\d+)/.exec(tail)?.[1];
  const said = tail.replace(/\s*(?:\(exit code \d+\)|with exit code \d+)/, "").trim();
  const reason = said.startsWith(":") ? said.slice(1).trim() : "";
  return {
    verb,
    target,
    ...(said && !reason ? { rest: said } : {}),
    code: false,
    facts: ["in background", ...(exit && exit !== "0" ? [`exit ${exit}`] : [])],
    ...(reason ? { error: reason } : {}),
    ...(failed ? { failed } : {}),
    text: `${verb} ${target}`,
    agent: /agent/i.test(who),
  };
}
