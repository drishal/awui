// Grok 2's session store, read-only. Grok 1 kept `sessions/<cwd>/<id>/updates.jsonl`;
// Grok 2 keeps `agent-host/sessions/<id>/`: a small meta.json, usage.json, and a
// session.sqlite whose rows are content-addressed blobs. The newest root blob names
// the conversation's turns (field 8, kept across a compaction, unlike the model's own
// message list), a turn names its prompt and its steps, and a step is words, a thought
// or a tool call. A tool's name, arguments and result are read from the model messages
// kept beside them as JSON, which say more than the step does.
//
// The answer is the same GrokFold list updates.jsonl gives, so everything after it
// (items, usage, subagents, jobs) is shared with a running chat.
import { existsSync, promises as fs } from "node:fs";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { ToolResultFacts } from "../../shared/protocol.js";
import { isObj, type Obj } from "./agent-events.js";
import { isSessionId, mcpCall, oneLine, type GrokFold, type UsageFold } from "./grok-transcript.js";
import { endedJob } from "./jobs.js";
import { resultDiff, unifiedDiff } from "./tool-diff.js";

const MAX_META_BYTES = 64 * 1024;
const MAX_USAGE_BYTES = 8 * 1024 * 1024;
/** What one read of a session may take in; past it the oldest turns are left out. */
const MAX_READ_BYTES = 8 * 1024 * 1024;
/** One stored message larger than this is not read (a picture, a file read whole). */
const MAX_BLOB_BYTES = 2 * 1024 * 1024;
const SKIPPED = "Earlier turns of this session are not shown: it is too long to read whole.";

export interface HostMeta {
  id: string;
  cwd: string;
  /** Grok's own title, when it wrote one. */
  title: string | null;
  updatedAt: number;
  /** False for an archived session and for a subagent's own, which Grok leaves out of its list too. */
  listed: boolean;
}

export function hostRoot(agentDir: string): string {
  return path.join(agentDir, "agent-host", "sessions");
}

/** meta.json. Null for a session nobody has prompted: Grok makes one at every start and lists none of them. */
export async function readHostMeta(agentDir: string, id: string): Promise<HostMeta | null> {
  if (!isSessionId(id)) return null;
  const raw = await readJson(path.join(hostRoot(agentDir), id, "meta.json"), MAX_META_BYTES);
  if (!isObj(raw) || raw.sessionId !== id || typeof raw.updatedAtMs !== "number") return null;
  const cwd = Array.isArray(raw.workspacePaths) ? raw.workspacePaths[0] : null;
  if (typeof cwd !== "string" || !cwd) return null;
  const title = typeof raw.title === "string" ? raw.title.trim() : "";
  const child = existsSync(path.join(agentDir, "agent-host", "grok-task-depths", id));
  return { id, cwd, title: title || null, updatedAt: raw.updatedAtMs, listed: raw.isArchived !== true && !child };
}

async function readJson(file: string, max: number): Promise<unknown> {
  const stat = await fs.stat(file).catch(() => null);
  if (!stat?.isFile() || stat.size > max) return null;
  try {
    return JSON.parse(await fs.readFile(file, "utf8")) as unknown;
  } catch {
    return null;
  }
}

// ---- protobuf, as much of it as the blobs use ---------------------------------

type Fields = Array<[number, number | Uint8Array]>;

/** A message's fields in order: numbers for varints, bytes for everything else. Throws on a cut message. */
function fieldsOf(bytes: Uint8Array): Fields {
  const out: Fields = [];
  let at = 0;
  const varint = () => {
    let value = 0;
    // Multiplied, not shifted: a time in milliseconds is past 32 bits.
    for (let scale = 1; ; scale *= 128) {
      const byte = bytes[at++];
      if (byte === undefined) throw new Error("cut varint");
      value += (byte & 127) * scale;
      if (byte < 128) return value;
    }
  };
  while (at < bytes.length) {
    const tag = varint();
    const wire = tag % 8;
    if (wire === 0) {
      out.push([Math.floor(tag / 8), varint()]);
      continue;
    }
    const size = wire === 2 ? varint() : wire === 1 ? 8 : wire === 5 ? 4 : -1;
    if (size < 0 || at + size > bytes.length) throw new Error("not a message");
    out.push([Math.floor(tag / 8), bytes.subarray(at, (at += size))]);
  }
  return out;
}

const all = (fields: Fields, no: number): Uint8Array[] => fields.flatMap(([field, value]) => (field === no && typeof value !== "number" ? [value] : []));
const num = (fields: Fields, no: number): number | undefined => fields.find((entry): entry is [number, number] => entry[0] === no && typeof entry[1] === "number")?.[1];
const text = (fields: Fields, no: number): string => Buffer.from(all(fields, no)[0] ?? []).toString("utf8");
const inner = (fields: Fields, no: number): Fields | null => {
  const bytes = all(fields, no)[0];
  return bytes ? fieldsOf(bytes) : null;
};

// ---- the database -------------------------------------------------------------

/** One session's database, open for the length of a read. */
class HostDb {
  read = 0;
  constructor(private readonly db: DatabaseSync) {}

  /** A blob by its 32-byte id. Null when it is missing, or larger than one message may be. */
  blob(id: Uint8Array): Uint8Array | null {
    const row = this.db.prepare("SELECT CASE WHEN length(value) <= ? THEN value END AS value FROM cursorDiskKV WHERE key = ?").get(MAX_BLOB_BYTES, `agentKv:blob:${Buffer.from(id).toString("hex")}`);
    const value = row?.value;
    const bytes = typeof value === "string" ? Buffer.from(value) : value instanceof Uint8Array ? value : null;
    this.read += bytes?.length ?? 0;
    return bytes;
  }

  fields(id: Uint8Array | undefined): Fields | null {
    const bytes = id ? this.blob(id) : null;
    return bytes ? fieldsOf(bytes) : null;
  }

  /** The conversation as it stands: the blob the manifest names. */
  root(): Fields | null {
    const row = this.db.prepare("SELECT value FROM ItemTable WHERE key = 'agentHost:sessionManifest'").get();
    if (!row) return null;
    const manifest = JSON.parse(Buffer.from(row.value as string | Uint8Array).toString("utf8")) as Obj;
    return this.fields(Buffer.from(String(manifest.latestRootBlobIdHex), "hex"));
  }

  /** The stored messages that call these tools or answer them, by call id. */
  tools(wanted: ReadonlySet<string>): Map<string, StoredTool> {
    const found = new Map<string, StoredTool>();
    if (wanted.size === 0) return found;
    const rows = this.db
      .prepare(`SELECT CAST(value AS TEXT) AS value FROM cursorDiskKV WHERE key LIKE 'agentKv:blob:%' AND length(value) <= ? AND CAST(substr(value, 1, 14) AS TEXT) IN ('{"role":"assis', '{"role":"tool"')`)
      .iterate(MAX_BLOB_BYTES);
    for (const row of rows) {
      const message = JSON.parse(row.value as string) as Obj;
      for (const part of Array.isArray(message.content) ? message.content : []) {
        if (!isObj(part) || typeof part.toolCallId !== "string" || !wanted.has(part.toolCallId)) continue;
        const tool: StoredTool = found.get(part.toolCallId) ?? { name: String(part.toolName ?? "tool"), args: {}, output: null, isError: false, success: {} };
        if (part.type === "tool-call") tool.args = isObj(part.args) ? part.args : {};
        else if (part.type === "tool-result") {
          tool.output = typeof part.result === "string" ? part.result : JSON.stringify(part.result ?? "");
          const options = isObj(message.providerOptions) && isObj(message.providerOptions.cursor) ? message.providerOptions.cursor : {};
          const result = isObj(options.highLevelToolCallResult) ? options.highLevelToolCallResult : {};
          tool.isError = result.isError === true;
          const output = isObj(result.outputDigest) ? result.outputDigest : isObj(result.output) ? result.output : {};
          if (isObj(output.success)) tool.success = output.success;
        }
        found.set(part.toolCallId, tool);
      }
    }
    return found;
  }
}

interface StoredTool {
  name: string;
  args: Obj;
  /** Null while the call has no answer. */
  output: string | null;
  isError: boolean;
  /** Grok's structured result, when the call worked: a subagent's id is in it. */
  success: Obj;
}

/** One read of a session's database; null when it is not there or is not a store this knows. */
function withDb<T>(agentDir: string, id: string, read: (db: HostDb) => T | null): T | null {
  if (!isSessionId(id)) return null;
  let db: DatabaseSync;
  try {
    db = new DatabaseSync(path.join(hostRoot(agentDir), id, "session.sqlite"), { readOnly: true });
  } catch {
    return null;
  }
  try {
    return read(new HostDb(db));
  } catch {
    return null;
  } finally {
    db.close();
  }
}

/** A prompt Grok wrote for the agent (a background task ended), not one a person sent. */
const isOwnPrompt = (user: Fields): boolean => num(user, 5) === 1;

/** The first thing a person asked, for a session Grok has not named. */
export function hostFirstPrompt(agentDir: string, id: string): string | null {
  return withDb(agentDir, id, (db) => {
    for (const turnId of all(db.root() ?? [], 8)) {
      const turn = inner(db.fields(turnId) ?? [], 1) ?? [];
      const user = db.fields(all(turn, 1)[0]);
      if (user && !isOwnPrompt(user) && text(user, 1).trim()) return oneLine(text(user, 1), 80);
    }
    return null;
  });
}

/** What fills the model's window now, by Grok's own count. A turn's usage adds up every call it made, so it cannot say. */
export function hostContext(agentDir: string, id: string): { used: number; size: number } | null {
  return withDb(agentDir, id, (db) => {
    const tokens = inner(db.root() ?? [], 5) ?? [];
    const used = num(tokens, 1);
    const size = num(tokens, 2);
    return used && size ? { used, size } : null;
  });
}

/** Whether `parent` started `child` as a subagent: the parent's own record of its children. */
export function hostOwnsChild(agentDir: string, parent: string, child: string): boolean {
  return withDb(agentDir, parent, (db) => all(db.root() ?? [], 16).some((entry) => text(fieldsOf(entry), 1) === child)) ?? false;
}

/** The stored conversation as folds, or null when this is not a Grok 2 session. */
export async function hostFolds(agentDir: string, id: string): Promise<GrokFold[] | null> {
  const folds = withDb(agentDir, id, (db) => conversation(db));
  if (!folds) return null;
  const usage = await hostUsage(agentDir, id);
  // A turn's usage is its end, so it goes before the first thing said after it.
  const out: GrokFold[] = [];
  for (const fold of folds) {
    const starts = fold.type === "user" || fold.type === "self_prompt" || fold.type === "job_end";
    while (starts && usage[0] && usage[0].at <= fold.at) out.push({ type: "usage", usage: usage.shift() as UsageFold, turnEnded: true });
    out.push(fold);
  }
  return [...out, ...usage.map((turn): GrokFold => ({ type: "usage", usage: turn, turnEnded: true }))];
}

/** usage.json's turns, oldest first. A subagent's spend is an entry of its own under the turn that started it. */
async function hostUsage(agentDir: string, id: string): Promise<UsageFold[]> {
  const raw = await readJson(path.join(hostRoot(agentDir), id, "usage.json"), MAX_USAGE_BYTES);
  const turns = new Map<unknown, UsageFold>();
  for (const entry of isObj(raw) && Array.isArray(raw.turns) ? raw.turns : []) {
    if (!isObj(entry) || !count(entry.modelCalls)) continue;
    const at = Date.parse(String(entry.endedAt));
    if (!Number.isFinite(at)) continue;
    const model = typeof entry.primaryModelId === "string" ? entry.primaryModelId : null;
    const turn = turns.get(entry.turnNumber) ?? { at, model, step: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 }, cost: null, steps: 0 };
    turn.at = Math.max(turn.at, at);
    // Two models in one turn: no one name is right, as for a running chat.
    if (turn.model !== model) turn.model = null;
    turn.step.input += count(entry.inputTokens);
    turn.step.output += count(entry.outputTokens);
    turn.step.cacheRead += count(entry.cachedReadTokens);
    turn.step.cacheWrite += count(entry.cacheCreationTokens);
    turn.steps += count(entry.modelCalls);
    turns.set(entry.turnNumber, turn);
  }
  return [...turns.values()].sort((a, b) => a.at - b.at);
}

const count = (value: unknown): number => (typeof value === "number" && Number.isFinite(value) && value > 0 ? value : 0);

const TODO_STATUS = ["", "pending", "in_progress", "completed", "cancelled"];

function conversation(db: HostDb): GrokFold[] | null {
  const root = db.root();
  if (!root) return null;
  const turnIds = all(root, 8);
  const turns: Array<{ user: Fields; steps: Fields[]; at: number }> = [];
  // Newest first, so a very long session keeps the part someone opens it for.
  while (turnIds.length > 0 && db.read < MAX_READ_BYTES) {
    const turn = inner(db.fields(turnIds.pop()) ?? [], 1);
    const user = turn && db.fields(all(turn, 1)[0]);
    if (!turn || !user) continue;
    const steps = all(turn, 2).flatMap((id) => db.fields(id) ?? []).map((field): Fields => [field]);
    turns.unshift({ user, steps, at: num(inner(turn, 17) ?? [], 3) ?? num(user, 25) ?? 0 });
  }
  const tools = db.tools(new Set(turns.flatMap((turn) => turn.steps.flatMap((step) => text(inner(step, 2) ?? [], 57)))));
  const folds: GrokFold[] = turnIds.length > 0 ? [{ type: "notice", text: SKIPPED, at: turns[0]?.at ?? 0 }] : [];
  for (const turn of turns) {
    folds.push(...promptFolds(turn.user, turn.at, tools));
    for (const step of turn.steps) folds.push(...stepFolds(step, turn.at, tools));
  }
  const todos = all(root, 3).flatMap((id) => {
    const todo = db.fields(id) ?? [];
    return text(todo, 2) ? [{ text: text(todo, 2).slice(0, 500), status: TODO_STATUS[num(todo, 3) ?? 0] ?? "" }] : [];
  });
  if (todos.length > 0) folds.push({ type: "todos", todos: todos.slice(0, 100), at: turns.at(-1)?.at ?? 0 });
  return folds;
}

/** A turn's opening: a person's prompt, or Grok's own word to the agent that a background task ended. */
function promptFolds(user: Fields, at: number, tools: Map<string, StoredTool>): GrokFold[] {
  const said = text(user, 1);
  if (!isOwnPrompt(user)) return [{ type: "user", text: said || (all(user, 3).some((images) => images.length > 0) ? "[image]" : ""), at }];
  const task = inner(user, 15) ?? [];
  const callId = text(task, 8);
  const own: GrokFold = { type: "self_prompt", at };
  const shell = inner(user, 1002);
  if (shell && callId) {
    const state = /^Background task "[^"]*" (\w+)/m.exec(said)?.[1] ?? "completed";
    const job = endedJob(callId, state, { label: String(tools.get(callId)?.args.command ?? ""), title: text(shell, 4), exitCode: num(shell, 1001) });
    return [{ type: "job_end", job, at }, own];
  }
  const childId = text(task, 2);
  if (!isSessionId(childId)) return [own];
  const output = /^detail: ([\s\S]*?)\n<\/task>/m.exec(said)?.[1];
  return [{ type: "subagent", phase: "finished", childId, status: ended(/^status: (\w+)/m.exec(said)?.[1]), ...(output ? { output } : {}) }, own];
}

/** Grok's word for how a subagent ended, as the one its live events use. */
const ended = (word: string | undefined): string => (!word || word === "success" ? "completed" : word === "error" ? "failed" : word);

function stepFolds(step: Fields, turnAt: number, tools: Map<string, StoredTool>): GrokFold[] {
  const said = inner(step, 1);
  const thought = said ? null : inner(step, 3);
  if (said || thought) {
    const words = said ?? thought ?? [];
    const at = num(words, said ? 2 : 3) ?? turnAt;
    const field = said ? "text" : "thinking";
    // The empty second one carries when the words ended, which is when the answer did.
    return text(words, 1) ? [{ type: "delta", field, delta: text(words, 1), at }, { type: "delta", field, delta: "", at: num(words, said ? 3 : 4) ?? at }] : [];
  }
  const call = inner(step, 2);
  const toolCallId = text(call ?? [], 57);
  if (!call || !toolCallId) return [];
  const at = num(call, 59) ?? turnAt;
  const tool = tools.get(toolCallId);
  const shown = liveCall(tool?.name ?? "tool", tool?.args ?? {});
  const folds: GrokFold[] = [{ type: "tool_start", toolCallId, name: shown.name, args: shown.args, at }];
  if (!tool || tool.output === null) return folds;
  const end = num(call, 60) ?? at;
  // Around a subagent's answer the store keeps a page of instructions to the model.
  const answer = tool.name === "Task" ? /<response>\n([\s\S]*?)\n<\/response>/.exec(tool.output)?.[1] : undefined;
  const childId = String(tool.success.agentId ?? "");
  if (tool.name === "Task" && isSessionId(childId)) folds.push(...childFolds(childId, tool, answer));
  const facts: ToolResultFacts = {};
  if (tool.name === "Shell" && /^Background command started/.test(tool.output)) {
    facts.jobs = [endedJob(toolCallId, "running", { label: String(tool.args.command ?? ""), title: String(tool.args.description ?? "") })];
  }
  const { path: file, old_string: before, new_string: after, contents } = tool.args;
  const edit = tool.name === "StrReplace" ? [before, after] : tool.name === "Write" ? ["", contents] : null;
  const details = edit && typeof file === "string" ? { diff: unifiedDiff(file, String(edit[0] ?? ""), String(edit[1] ?? "")) } : undefined;
  const diff = details ? resultDiff(details, tool.output) : null;
  if (diff) facts.diff = diff;
  folds.push({ type: "tool_end", toolCallId, output: answer ?? tool.output, isError: tool.isError, ...(details ? { details } : {}), ...(Object.keys(facts).length > 0 ? { facts } : {}), at: end });
  return folds;
}

/** A subagent's start, and its end when the call waited for it; a background one ends in a prompt of Grok's own. */
function childFolds(childId: string, tool: StoredTool, output: string | undefined): GrokFold[] {
  const { subagent_type: agent, description: task, model } = tool.args;
  const spawned: GrokFold = {
    type: "subagent",
    phase: "spawned",
    childId,
    status: "running",
    ...(typeof agent === "string" && agent ? { agent } : {}),
    ...(typeof task === "string" && task ? { task } : {}),
    ...(typeof model === "string" && model ? { model } : {}),
  };
  if (tool.success.isBackground === true) return [spawned];
  const durationMs = count(Number(tool.success.durationMs));
  return [spawned, { type: "subagent", phase: "finished", childId, status: tool.isError ? "failed" : "completed", ...(output ? { output } : {}), ...(durationMs ? { durationMs } : {}) }];
}

/** What the running chat calls each tool: the store keeps the names the model was given. */
const LIVE_NAMES: Record<string, string> = {
  Shell: "run_terminal_command",
  Read: "read_file",
  StrReplace: "search_replace",
  Write: "write",
  Grep: "grep",
  TodoWrite: "todo_write",
  Task: "spawn_subagent",
  GetMcpTools: "search_tool",
};

function liveCall(name: string, args: Obj): { name: string; args: unknown } {
  if (name === "CallMcpTool") return mcpCall("use_tool", { tool_name: `${String(args.server)}__${String(args.toolName)}`, tool_input: args.arguments });
  // Its pattern by the key every other search uses, which is the one a row names it by.
  if (name === "Glob" && typeof args.glob_pattern === "string") {
    const { glob_pattern: pattern, ...rest } = args;
    return { name: "glob", args: { pattern, ...rest } };
  }
  return { name: LIVE_NAMES[name] ?? name, args };
}
