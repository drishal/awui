// Pi's codemode: the model writes one JavaScript body that calls other tools from inside a sandbox
// (`await tools.read(…)`), so one call on the transcript stands for many. Pi tells awui about those inner
// calls three ways, and this module folds all of them into one bounded `ScriptInfo` on the script's row:
//   - live, each inner call's own `tool_execution_*` events, marked with the script's `parentToolCallId`;
//   - live and in the result, `details.calls`: id, name, a 200-character argument preview, status, time;
//   - in the stored result, `nestedCalls.calls`: the same calls with their arguments as an object.
// None of them carries an inner call's result (Pi hands that only to the script), so nothing here invents one.
// The script's own output opens with Pi's report header ("Script completed / Wall time / Output:"), which the
// row already says through its status and time; it is taken off so the output starts with what the script said.
// omp's `eval` is the same kind of call in its own shape, read here too (`ompStart`, `ompScript`): a cell of
// Python or JavaScript with a title, the steps it took as `statusEvents`, and the values it showed as `views`.
// Pure, apart from the `describe` callback that words a call the way agent-events.ts words a row.
import type { ScriptCall, ScriptInfo, ScriptView, ToolCategory } from "../../shared/protocol.js";

/** How many inner calls a row keeps (the newest); Pi records up to 256. */
export const MAX_SCRIPT_CALLS = 64;
/** An inner call's arguments as the row keeps them: enough to word it and to show it, not a second transcript. */
const ARGS_CUT = 1000;
const ERROR_CUT = 500;

/** How agent-events.ts words a call: its family, its one-line summary, the files it names. */
export type DescribeCall = (name: string, args: unknown) => { category: ToolCategory; summary: string; paths: string[] };

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

function cut(text: string, max: number): string {
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

/** Pi's statuses (`ok`, `error`, `cancelled`, `running`, `unfinished`) in a row's words. */
function statusOf(status: unknown): ScriptCall["status"] {
  if (status === "ok" || status === "done") return "done";
  if (status === "error") return "error";
  if (status === "running") return "running";
  return "stopped";
}

/** The arguments as an object when they parse, so the call can be worded from them; a cut preview may not. */
function argsObject(args: unknown): unknown {
  if (typeof args !== "string") return args;
  try {
    return JSON.parse(args) as unknown;
  } catch {
    return undefined;
  }
}

function callFrom(raw: Record<string, unknown>, describe: DescribeCall): ScriptCall | null {
  if (typeof raw.id !== "string" || typeof raw.name !== "string") return null;
  const parsed = argsObject(raw.arguments ?? raw.args);
  const text = typeof raw.args === "string" && parsed === undefined ? raw.args : parsed === undefined ? "" : JSON.stringify(parsed);
  const { category, summary, paths } = describe(raw.name, parsed ?? {});
  return {
    id: raw.id,
    name: raw.name,
    args: cut(text, ARGS_CUT),
    category,
    // A preview that no longer parses still names its target in its first characters.
    summary: summary || (parsed === undefined && typeof raw.args === "string" ? cut(raw.args, 120) : ""),
    paths,
    status: statusOf(raw.status),
    ...(typeof raw.durationMs === "number" && Number.isFinite(raw.durationMs) ? { durationMs: Math.round(raw.durationMs) } : {}),
    ...(typeof raw.error === "string" && raw.error.trim() ? { error: cut(raw.error.trim(), ERROR_CUT) } : {}),
  };
}

/** The newest `MAX_SCRIPT_CALLS`, with how many older ones were dropped on top of any already dropped. */
function bound(calls: ScriptCall[], dropped = 0, incomplete = false): ScriptInfo {
  const over = Math.max(0, calls.length - MAX_SCRIPT_CALLS);
  return { calls: over > 0 ? calls.slice(over) : calls, ...(dropped + over > 0 ? { dropped: dropped + over } : {}), ...(incomplete ? { incomplete: true } : {}) };
}

/**
 * A script's calls from its result: the stored `nestedCalls` (whole arguments) when it has them, else the
 * `details.calls` record (a preview of each). Null when the call made none or is not a script.
 */
export function scriptInfo(details: unknown, nested: unknown, describe: DescribeCall): ScriptInfo | null {
  const record = isObj(nested) && Array.isArray(nested.calls) ? nested.calls : isObj(details) && Array.isArray(details.calls) ? details.calls : null;
  if (!record) return null;
  const calls = record.filter(isObj).map((raw) => callFrom(raw, describe)).filter((c): c is ScriptCall => c !== null);
  if (calls.length === 0) return null;
  // The record's own times are richer in `details.calls` (fractional) and its errors are there too; fill the gaps from it.
  if (isObj(nested) && isObj(details) && Array.isArray(details.calls)) {
    const preview = new Map(details.calls.filter(isObj).map((c) => [c.id, c] as const));
    for (const call of calls) {
      const more = preview.get(call.id);
      if (!more) continue;
      if (call.error === undefined && typeof more.error === "string" && more.error.trim()) call.error = cut(more.error.trim(), ERROR_CUT);
      if (call.durationMs === undefined && typeof more.durationMs === "number") call.durationMs = Math.round(more.durationMs);
    }
  }
  return bound(calls, 0, isObj(nested) && nested.complete === false);
}

/** omp's `eval`: each recorded tool invocation, in its recorded order.
 * Its `changes` is not a diff: each entry states the inner tool and its arguments.
 */
export function ompChanges(details: unknown, describe: DescribeCall): ScriptCall[] {
  if (!isObj(details)) return [];
  return (Array.isArray(details.changes) ? details.changes : []).filter(isObj).flatMap((raw, i) => {
    if (typeof raw.tool !== "string" || !isObj(raw.args) || typeof raw.exitCode !== "number") return [];
    const call = callFrom({ id: `change-${i}`, name: raw.tool, arguments: raw.args, status: raw.exitCode === 0 ? "ok" : "error" }, describe);
    if (!call) return [];
    const error = isObj(raw.inner) && typeof raw.inner.error === "string" ? raw.inner.error : undefined;
    return [{ ...call, ...(error ? { error: cut(error, ERROR_CUT) } : {}) }];
  });
}

/** The harness objects an omp cell calls methods on; every other step is a tool it ran, named by its `op`. */
const SCOPE_OBJECTS = new Set(["browser", "commit"]);
/** What a status event says of a tool's result rather than of its arguments. */
const RESULT_KEYS = new Set(["op", "error", "hasError", "chars", "bytes", "preview"]);
const TITLE_CUT = 120;
const STEP_CUT = 200;
/** Values kept as data beside the output, and how long one may be: past it the output's own text is the record. */
const MAX_VIEWS = 8;
const VIEW_TEXT_CUT = 4000;
const VIEW_JSON_CUT = 8000;

/** What an eval cell is written in, as the highlighter names it. */
function languageOf(raw: unknown): string | undefined {
  const name = typeof raw === "string" ? raw.toLowerCase() : "";
  if (name === "py" || name === "python") return "py";
  if (name === "js" || name === "javascript") return "js";
  return name ? cut(name, 20) : undefined;
}

/** What an eval call's own arguments say before anything ran: its title and its language. */
export function ompStart(args: unknown): ScriptInfo {
  const title = isObj(args) && typeof args.title === "string" ? args.title.replace(/\s+/g, " ").trim() : "";
  const language = isObj(args) ? languageOf(args.language) : undefined;
  return { calls: [], ...(title ? { title: cut(title, TITLE_CUT) } : {}), ...(language ? { language } : {}) };
}

/**
 * The steps an eval cell took, from its `statusEvents`. omp states each as `{ op, detail }` for a call on an object
 * in scope (`commit.take(**)`, `tab.click(…)`), else as the tool's name with its arguments; `error` when it failed.
 * An `agent` step is a subagent, which the row draws as one (subagents.ts).
 */
function ompSteps(details: Record<string, unknown>, describe: DescribeCall): ScriptCall[] {
  const cells = Array.isArray(details.cells) ? details.cells.filter(isObj) : [];
  return cells.flatMap((cell, c) =>
    (Array.isArray(cell.statusEvents) ? cell.statusEvents : []).flatMap((event: unknown, i): ScriptCall[] => {
      if (!isObj(event) || typeof event.op !== "string" || !event.op || event.op === "agent") return [];
      const id = `step-${c}-${i}`;
      const error = typeof event.error === "string" && event.error.trim() ? event.error : undefined;
      const failed = error !== undefined || event.hasError === true;
      if (SCOPE_OBJECTS.has(event.op)) {
        const summary = cut((typeof event.detail === "string" ? event.detail.replace(/\s+/g, " ").trim() : "") || event.op, STEP_CUT);
        // Stated as a command as well, so a client that does not know a step still words it as one.
        return [{ id, name: event.op, args: JSON.stringify({ command: summary }), category: "command", summary, paths: [], status: failed ? "error" : "done", ...(error ? { error: cut(error.trim(), ERROR_CUT) } : {}), step: true }];
      }
      const args = Object.fromEntries(Object.entries(event).filter(([key]) => !RESULT_KEYS.has(key)));
      const call = callFrom({ id, name: event.op, arguments: args, status: failed ? "error" : "ok", error }, describe);
      return call ? [call] : [];
    }),
  );
}

/** The values an eval cell showed, kept as data where they are short enough to be kept whole. */
function ompViews(details: Record<string, unknown>): ScriptView[] {
  const cells = Array.isArray(details.cells) ? details.cells.filter(isObj) : [];
  return cells
    .flatMap((cell) => (Array.isArray(cell.views) ? cell.views : []))
    .flatMap((raw: unknown): ScriptView[] => {
      if (!isObj(raw) || typeof raw.text !== "string" || !raw.text.trim() || !isObj(raw.view) || raw.view.kind !== "json") return [];
      // Only a container is worth a tree: a number or a word reads the same as it was printed.
      if (typeof raw.view.value !== "object" || raw.view.value === null) return [];
      const json = JSON.stringify(raw.view.value, null, 2);
      return raw.text.length <= VIEW_TEXT_CUT && json.length <= VIEW_JSON_CUT ? [{ text: raw.text, json }] : [];
    })
    .slice(0, MAX_VIEWS);
}

/**
 * omp's `eval` from its result's details: the tools it ran (`changes`), the steps it took, the values it showed.
 * An older omp recorded `changes`; where it did, its tools are not counted a second time from the status events.
 */
export function ompScript(details: unknown, describe: DescribeCall): ScriptInfo {
  if (!isObj(details)) return { calls: [] };
  const changes = ompChanges(details, describe);
  const steps = ompSteps(details, describe).filter((step) => step.step || changes.length === 0);
  const language = languageOf(details.language);
  const views = ompViews(details);
  return { ...bound([...changes, ...steps]), ...(language ? { language } : {}), ...(views.length > 0 ? { views } : {}) };
}

/** One inner call from its own live event (`tool_execution_start|update|end` with a `parentToolCallId`). */
export function scriptCallFromEvent(event: Record<string, unknown>, describe: DescribeCall): ScriptCall | null {
  const end = event.type === "tool_execution_end";
  const error = end && event.isError === true ? errorText(event.result) : undefined;
  return callFrom(
    {
      id: event.toolCallId,
      name: event.toolName,
      arguments: event.args,
      status: end ? (event.isError === true ? "error" : "ok") : "running",
      ...(typeof event.durationMs === "number" ? { durationMs: event.durationMs } : {}),
      ...(error ? { error } : {}),
    },
    describe,
  );
}

function errorText(result: unknown): string | undefined {
  if (!isObj(result) || !Array.isArray(result.content)) return undefined;
  const text = result.content
    .filter(isObj)
    .map((b) => (b.type === "text" && typeof b.text === "string" ? b.text : ""))
    .join("\n")
    .trim();
  return text || undefined;
}

/**
 * What a row holds, updated with what just arrived: calls keyed by id in first-seen order, a later word on a call
 * replacing an earlier one's fields, except that a settled call never goes back to running (a live event can
 * arrive after the record that settled it) and an argument preview never replaces whole arguments.
 */
export function mergeScript(prev: ScriptInfo | undefined, next: ScriptInfo | ScriptCall[]): ScriptInfo {
  const incoming = Array.isArray(next) ? next : next.calls;
  // Pi 1.10 calls a still-running preview `<script>/?`. When its real id arrives,
  // they are one call, not a read plus a second stopped row named the same tool.
  const realIds = new Set([...(prev?.calls ?? []), ...incoming].map((call) => call.id));
  const earlier = (prev?.calls ?? []).filter((call) => !call.id.endsWith("/?") || ![...realIds].some((id) => id.startsWith(`${call.id.slice(0, -2)}/`) && !id.endsWith("/?")));
  const byId = new Map(earlier.map((c) => [c.id, c] as const));
  for (const call of incoming) {
    if (call.id.endsWith("/?") && [...realIds].some((id) => id.startsWith(`${call.id.slice(0, -2)}/`) && !id.endsWith("/?"))) continue;
    const old = byId.get(call.id);
    if (!old) {
      byId.set(call.id, call);
      continue;
    }
    const status = old.status !== "running" && call.status === "running" ? old.status : call.status;
    const args = call.args.length > 0 && (call.args.length >= old.args.length || call.args.endsWith("}")) ? call.args : old.args;
    byId.set(call.id, { ...old, ...call, args, status, ...(call.summary ? {} : { summary: old.summary }), ...(call.paths.length > 0 ? {} : { paths: old.paths }) });
  }
  const dropped = (prev?.dropped ?? 0) + (Array.isArray(next) ? 0 : (next.dropped ?? 0));
  const said = Array.isArray(next) ? undefined : next;
  const title = said?.title ?? prev?.title;
  const language = said?.language ?? prev?.language;
  const views = said?.views ?? prev?.views;
  return {
    ...bound([...byId.values()], dropped, prev?.incomplete === true || said?.incomplete === true),
    ...(title ? { title } : {}),
    ...(language ? { language } : {}),
    ...(views ? { views } : {}),
  };
}

/** A settled script's calls: one still running when the script ended was cut off with it. */
export function settleScript(info: ScriptInfo): ScriptInfo {
  return info.calls.some((c) => c.status === "running") ? { ...info, calls: info.calls.map((c) => (c.status === "running" ? { ...c, status: "stopped" } : c)) } : info;
}

/** Pi's report header on a script's output ("Script completed\nWall time 0.1 seconds\nOutput:\n"). */
const REPORT_HEADER = /^Script (?:completed|failed)\s*\n(?:Wall time [^\n]*\n)?(?:Output:[ \t]*\n?)?/;

/** A script's output without Pi's report header: the row's status and time already say it. */
export function scriptOutput(text: string): string {
  return text.replace(REPORT_HEADER, "").replace(/^\n+/, "");
}
