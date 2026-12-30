// Grok adapter: one `grok agent --no-leader stdio` child per live chat, speaking
// the Agent Client Protocol (JSON-RPC over stdio). The installed CLI stays the
// source of truth for models, login, permissions, and session files; this module
// translates its frames into HarnessEvents and reads `~/.grok` read-only (a chat
// is a child of its own, never a second writer on the leader's session).
// Grok's `session/update` payloads are folded in grok-transcript.ts, shared with
// the file reader, so a resumed chat and a running one cannot drift.
import { applyPerChatToolEnv, execHarness } from "../platform-win.js";
import { promises as fs } from "node:fs";
import path from "node:path";
import { promisify } from "node:util";
import {
  asHarnessId,
  type BackgroundJob,
  type ChatConfig,
  type ChatItem,
  type ConfigPatch,
  type SubagentRun,
  type ContextUsage,
  type HarnessCapabilities,
  type ImageAttachment,
  type InteractionAnswer,
  type InteractionRequest,
  type ModelInfo,
  type SlashCommand,
  type TodoItem,
} from "../../shared/protocol.js";
import { embeddedVersion } from "../embedded.js";
import { AcpClient, killAcpChildren, liveAcpChildren } from "./acp-client.js";
import { boundText, isObj, type Obj } from "./agent-events.js";
import { ContextReading, wholePercent } from "./context-reading.js";
import { DialogTracker, EventHub } from "./event-hub.js";
import { hostContext, hostFirstPrompt, hostFolds, hostOwnsChild, hostRoot, readHostMeta, type HostMeta } from "./grok-host.js";
import { jobEndEvents } from "./jobs.js";
import { nodeForMcpServers, orchestrateMcpServer, ORCH_MCP_SERVER, renderHtmlMcpServer } from "./render-extension.js";
import { HTML_RENDER_MCP_SERVER } from "./render-token.js";
import {
  addTurn,
  contextTokens,
  emptyUsage,
  encodedCwd,
  firstPrompt,
  lastSaid,
  foldSessionUpdate,
  foldsFromJsonl,
  GrokSubagentBook,
  isSessionId,
  itemsFromFolds,
  parseSummary,
  updateOf,
  usageFromFolds,
  type GrokFold,
  type ParsedSummary,
  type UsageFold,
} from "./grok-transcript.js";
import { versionLabel } from "./version.js";
import type {
  HarnessAdapter,
  HarnessDiscovery,
  HarnessEventListener,
  HarnessUsage,
  LiveChat,
  NativeSessionSummary,
  OpenChatRequest,
  RecentNativeSession,
  StepUsage,
  UsageEntry,
} from "./types.js";

/** How long the initialize or session handshake may take. */
const READY_TIMEOUT_MS = 60_000;
const MODEL_CACHE_MS = 60_000;
/** How long abort waits for the cancelled turn's own result before settling it itself. */
const ABORT_WAIT_MS = 30_000;
/** Session files are read whole below this bound, as their first and last halves above it. */
const MAX_SESSION_BYTES = 8 * 1024 * 1024;
/** A session with no generated title takes its first prompt from this much of the jsonl head. */
const HEAD_BYTES = 64 * 1024;
/** How much of a session's log is read back for its last message; a load adds a few kilobytes after it. */
const TAIL_BYTES = 256 * 1024;
/** `agent --no-leader`: a child of its own, so no other Grok surface shares this session's writer. */
const AGENT_ARGS = ["agent", "--no-leader"];
const MODE = "stdio";
const CLIENT_VERSION = embeddedVersion ?? "dev";

const str = (v: unknown): string => (typeof v === "string" ? v : "");
const delay = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

function oneLine(text: string, max: number): string {
  return text.replace(/\s+/g, " ").trim().slice(0, max);
}

/** The tool input as one bounded line, for the approval card. */
function inputLine(raw: unknown): string {
  let text: string;
  try {
    text = JSON.stringify(raw ?? {});
  } catch {
    text = "";
  }
  return oneLine(text ?? "", 500);
}

export function liveGrokChildren(): number {
  return liveAcpChildren("grok");
}

/** One grok child: the shared ACP transport, under this adapter's child count. */
class GrokRpc extends AcpClient {
  constructor(command: string, args: string[], env: NodeJS.ProcessEnv, cwd: string, onFrame: (frame: Obj) => void, onAnswered: (frame: Obj) => void) {
    super({ key: "grok", label: "grok", command, args, env, cwd, onFrame, onAnswered });
  }
}

interface ModelTable {
  models: ModelInfo[];
  /** Each model's own context window, from `_meta.totalContextTokens`. */
  windows: Map<string, number>;
  /** `_meta.contextWindows`, for a build that gives the window no model. */
  windowsList: number[];
  current: string | null;
}

/**
 * `models` on session/new and session/load, and `modelState` on initialize:
 * the same shape either way. The listed order is kept: Grok lists a model's
 * reasoning efforts strongest first, and the picker shows them as given.
 */
function modelsFrom(raw: Obj): ModelTable {
  const models: ModelInfo[] = [];
  const windows = new Map<string, number>();
  const windowsList: number[] = [];
  for (const entry of Array.isArray(raw.availableModels) ? raw.availableModels : []) {
    if (!isObj(entry)) continue;
    const id = str(entry.modelId) || str(entry.id);
    if (!id) continue;
    const meta = isObj(entry._meta) ? entry._meta : {};
    const levels = (Array.isArray(meta.reasoningEfforts) ? meta.reasoningEfforts : [])
      .map((effort) => (isObj(effort) ? str(effort.value) || str(effort.id) : ""))
      .filter(Boolean);
    if (typeof meta.totalContextTokens === "number" && Number.isFinite(meta.totalContextTokens)) windows.set(id, meta.totalContextTokens);
    for (const size of Array.isArray(meta.contextWindows) ? meta.contextWindows : []) {
      if (typeof size === "number" && Number.isFinite(size)) windowsList.push(size);
    }
    models.push({ key: id, provider: "grok", id, name: str(entry.name) || id, ...(levels.length > 0 ? { reasoning: true, levels } : {}) });
  }
  return { models, windows, windowsList, current: str(raw.currentModelId) || null };
}

/** One session config option Grok offered (model, reasoning_effort). */
interface ConfigOption {
  currentValue: string;
  options: Array<{ value: string; name: string; description?: string }>;
}

function optionsFrom(raw: unknown): Map<string, ConfigOption> {
  const out = new Map<string, ConfigOption>();
  for (const entry of Array.isArray(raw) ? raw : []) {
    if (!isObj(entry) || entry.type !== "select") continue;
    const id = str(entry.id);
    if (!id) continue;
    const options = (Array.isArray(entry.options) ? entry.options : [])
      .filter(isObj)
      .map((option) => ({
        value: str(option.value),
        name: str(option.name) || str(option.value),
        ...(str(option.description) ? { description: str(option.description) } : {}),
      }))
      .filter((option) => option.value);
    out.set(id, { currentValue: str(entry.currentValue), options });
  }
  return out;
}

interface SessionMeta {
  id: string;
  cwd: string;
  /** What Grok generated, or null: the first prompt is a fallback, not a title. */
  generatedTitle: string | null;
  title: string;
  updatedAt: Date;
  messageCount?: number;
}

async function realpathOr(target: string): Promise<string> {
  return fs.realpath(target).catch(() => path.resolve(target));
}

/** The first complete lines of a cut text (a bounded read's head). */
const cutHead = (text: string): string => {
  const at = text.lastIndexOf("\n");
  return at >= 0 ? text.slice(0, at) : "";
};
/** The lines after the first cut (a bounded read's tail). */
const cutTail = (text: string): string => {
  const at = text.indexOf("\n");
  return at >= 0 ? text.slice(at + 1) : text;
};

/** A session file's text: whole below the bound, else its first and last halves with the cut lines dropped. */
async function readSessionText(file: string): Promise<string | null> {
  const stat = await fs.stat(file).catch(() => null);
  if (!stat?.isFile()) return null;
  if (stat.size <= MAX_SESSION_BYTES) return fs.readFile(file, "utf8").catch(() => null);
  const half = MAX_SESSION_BYTES / 2;
  const handle = await fs.open(file, "r").catch(() => null);
  if (!handle) return null;
  try {
    const head = Buffer.alloc(half);
    const tail = Buffer.alloc(half);
    const headRead = await handle.read(head, 0, half, 0);
    const tailRead = await handle.read(tail, 0, half, stat.size - half);
    return `${cutHead(head.subarray(0, headRead.bytesRead).toString("utf8"))}\n${cutTail(tail.subarray(0, tailRead.bytesRead).toString("utf8"))}`;
  } finally {
    await handle.close().catch(() => undefined);
  }
}

class GrokLiveChat implements LiveChat {
  private hub = new EventHub();
  private dialogs = new DialogTracker(this.hub);
  private rpc: GrokRpc | null = null;
  private disposed = false;
  private sessionId: string | null = null;
  /** Set in the line handler when the session response lands; until then every update is a replay. */
  private accepting = false;
  private awaitingSession = false;
  private model: string | null = null;
  private level: string | null = null;
  private models: ModelInfo[] = [];
  private windows = new Map<string, number>();
  private windowsList: number[] = [];
  private options = new Map<string, ConfigOption>();
  /** A build that does not say `promptCapabilities.image === true` cannot take one. */
  private imageCapable = false;
  private usage: HarnessUsage = emptyUsage();
  /** One unpriced turn makes the session total unpriced from then on. */
  private incomplete = { value: false };
  private lastTurn: UsageFold | null = null;
  /** ACP `usage_update`, when the CLI sends one: it names the window itself. */
  private readonly reading = new ContextReading();
  /** The finished turn's tokens, for the empty assistant_end that closes it. */
  private turnStep: StepUsage | null = null;
  private turnOpen = false;
  /** Ends a turn Grok started itself, which has no prompt request to answer for it. */
  private ownTurnDone: (() => void) | null = null;
  /** Background commands that ended while idle: shown when the turn they start does. */
  private readonly endedJobs: BackgroundJob[] = [];
  private promptRpc: Promise<unknown> | null = null;
  /** Prompts whose request was answered, by Grok's id, while their `turn_completed` is still to come. */
  private readonly answeredPrompts = new Set<string>();
  private assistantOpen = false;
  private readonly openTools = new Set<string>();
  /** Which spawn_subagent call each child belongs to, including ones loaded from the file. */
  private readonly subagents = new GrokSubagentBook();
  private readonly permissionOptions = new Map<string, string[]>();
  /** The list the agent's `plan` update last stated, so a reopened chat shows it. */
  private planTodos: TodoItem[] = [];

  /** awui's own MCP servers for this chat, sent with both session handshakes and with neither token empty. */
  private readonly mcpServers: unknown[];

  constructor(
    private readonly adapter: GrokAdapter,
    private readonly cwd: string,
    private readonly resumeId: string | null,
    toolEnv?: NodeJS.ProcessEnv,
  ) {
    this.mcpServers = adapter.mcpServers(toolEnv);
  }

  get nativeId(): string | null {
    return this.sessionId;
  }

  get title(): string | null {
    return null;
  }

  private get live(): GrokRpc {
    if (!this.rpc || this.rpc.exited) throw new Error("grok is not running for this chat");
    return this.rpc;
  }

  private emit(event: Parameters<HarnessEventListener>[0]): void {
    this.hub.emit(event);
  }

  async start(): Promise<void> {
    // Before the child starts: its load replay repeats the file's turn_completed
    // lines, and those must not be counted on top of the ones seeded here.
    if (this.resumeId) await this.seedUsage(this.resumeId);
    const rpc = new GrokRpc(this.adapter.cliCommand, this.adapter.chatArgs, this.adapter.childEnv(), this.cwd, (frame) => this.onFrame(frame), (frame) => this.onSessionFrame(frame));
    this.rpc = rpc;
    rpc.onExit((message) => {
      if (this.disposed) return;
      this.dialogs.cancelAll();
      this.emit({ type: "fatal", message: `grok stopped unexpectedly (${message})` });
    });
    try {
      const init = await rpc.request<Obj>("initialize", { protocolVersion: 1, clientCapabilities: {}, clientInfo: { name: "awui", version: CLIENT_VERSION } }, READY_TIMEOUT_MS);
      this.readInitialize(init);
      this.awaitingSession = true;
      const params: Obj = { cwd: this.cwd, mcpServers: this.mcpServers };
      const result = this.resumeId
        ? await rpc.request<Obj>("session/load", { ...params, sessionId: this.resumeId }, READY_TIMEOUT_MS)
        : await rpc.request<Obj>("session/new", params, READY_TIMEOUT_MS);
      // A load answers without an id: the one asked for is the session's.
      const nativeId = this.applySession(result, this.resumeId ?? str(result.sessionId));
      this.emit({ type: "session", nativeId });
      this.emit({ type: "config", config: await this.getConfig() });
    } catch (error) {
      await rpc.kill().catch(() => undefined);
      throw error;
    }
  }

  private readInitialize(init: Obj): void {
    const version = init.protocolVersion;
    if (typeof version === "number" && version !== 1) this.emit({ type: "notice", level: "warning", text: `Grok spoke ACP protocol ${version}; awui expects 1.` });
    this.imageCapable = isObj(init.promptCapabilities) && init.promptCapabilities.image === true;
  }

  private applySession(result: Obj, sessionId: string): string {
    if (!isSessionId(sessionId)) throw new Error("Grok did not name a session");
    this.sessionId = sessionId;
    const table = isObj(result.models) ? modelsFrom(result.models) : null;
    if (table) this.applyModels(table);
    this.options = optionsFrom(result.configOptions);
    this.model = this.options.get("model")?.currentValue || table?.current || null;
    this.level = this.options.get("reasoning_effort")?.currentValue || null;
    return sessionId;
  }

  private applyModels(table: ModelTable): void {
    this.models = table.models;
    this.windows = table.windows;
    this.windowsList = table.windowsList;
  }

  /** Runs synchronously in the stdout line handler; the session response makes updates live. */
  private onSessionFrame(frame: Obj): void {
    if (!this.awaitingSession || !isObj(frame.result)) return;
    this.awaitingSession = false;
    this.accepting = true;
  }

  /** The session's own jsonl file, with everything before the first prompt dropped as history. */
  private async seedUsage(nativeId: string): Promise<void> {
    const folds = await this.adapter.sessionFolds(this.cwd, nativeId);
    if (!folds) return;
    const seeded = usageFromFolds(folds);
    this.usage = seeded.usage;
    this.incomplete = { value: seeded.usage.cost === null };
    this.lastTurn = seeded.last;
    // A background child can finish after resume. The replay is ignored, so the
    // join between that child and its call has to come from the file.
    for (const fold of folds) {
      this.subagents.ingest(fold);
      if (fold.type === "todos") this.planTodos = fold.todos;
    }
  }

  // ---- the child's frames -------------------------------------------------------

  private onFrame(frame: Obj): void {
    const method = typeof frame.method === "string" ? frame.method : null;
    if (method === null) return;
    if (method === "_x.ai/session/setup" || method === "_x.ai/mcp/servers_updated") return;
    const update = updateOf(frame);
    if (update) {
      // During session/load Grok replays the conversation; history() already read it. A child's own session is not this chat.
      const session = isObj(frame.params) ? str(frame.params.sessionId) : "";
      if (this.accepting && (!session || session === this.sessionId)) this.onUpdate(update);
      return;
    }
    if (method === "session/request_permission") {
      this.onPermission(frame);
      return;
    }
    if (frame.id !== undefined) {
      // An unanswered request leaves the agent waiting forever.
      this.rpc?.respondError(frame.id, -32601, `awui does not implement ${method}`);
    }
  }

  private onUpdate(update: Obj): void {
    const fold = foldSessionUpdate(update, Date.now());
    switch (fold.type) {
      case "user":
        // Grok does not echo the prompt (the documented updates start at the
        // agent's own chunks). The user row is emitted when the request is
        // written, so a chunk here would paint it a second time.
        return;
      case "delta": {
        if (!this.assistantOpen) {
          this.assistantOpen = true;
          this.emit({ type: "assistant_start", ...(this.model ? { model: this.model } : {}) });
        }
        this.emit({ type: "assistant_delta", field: fold.field, delta: fold.delta });
        return;
      }
      case "tool_start": {
        // The tool call closes the text bubble; later words start a new one.
        this.assistantOpen = false;
        this.openTools.add(fold.toolCallId);
        this.subagents.ingest(fold);
        this.emit({ type: "tool_start", toolCallId: fold.toolCallId, name: fold.name, args: fold.args });
        return;
      }
      case "tool_update":
        this.emit({ type: "tool_update", toolCallId: fold.toolCallId, output: boundText(fold.output).text });
        return;
      case "tool_end": {
        this.openTools.delete(fold.toolCallId);
        this.subagents.ingest(fold);
        this.emit({ type: "tool_end", toolCallId: fold.toolCallId, output: boundText(fold.output).text, isError: fold.isError, ...(fold.details ? { details: fold.details } : {}), ...(fold.facts ? { facts: fold.facts } : {}) });
        return;
      }
      case "subagent": {
        // The call may already hold its own result (a background child finishes
        // later). The report updates the card and leaves that result in place.
        const linked = this.subagents.ingest(fold);
        if (linked) this.emit({ type: "tool_update", toolCallId: linked.toolCallId, output: "", keepOutput: true, details: linked.details });
        return;
      }
      case "job_end":
        if (this.turnOpen) for (const event of jobEndEvents(fold.job, false)) this.emit(event);
        else {
          this.emit({ type: "job_reports", jobs: [fold.job] });
          this.endedJobs.push(fold.job);
        }
        return;
      case "self_prompt":
        if (!this.turnOpen) {
          this.turnOpen = true;
          this.promptRpc = new Promise<void>((done) => (this.ownTurnDone = done));
          this.emit({ type: "busy" });
        }
        this.showEndedJobs(true);
        return;
      case "usage":
        this.lastTurn = fold.usage;
        this.turnStep = fold.usage.step;
        this.usage = addTurn(this.usage, fold.usage, this.incomplete);
        // turn_completed: the harness's own end of the turn. The prompt RPC's answer
        // is the other path here and may never arrive; completeTurn is idempotent.
        // It can also come after that answer, with the next prompt already running: not that one's end.
        if (fold.turnEnded && !this.answeredPrompts.delete(str(update.prompt_id))) this.completeTurn();
        return;
      case "context":
        this.reading.report(fold.used, fold.size, this.model);
        this.emit({ type: "context_changed" });
        return;
      case "notice":
        this.emit({ type: "notice", level: "info", text: fold.text });
        return;
      case "todos":
        this.planTodos = fold.todos;
        this.emit({ type: "todos", todos: fold.todos });
        return;
      default:
        return;
    }
  }

  /** The commands that ended while idle; `wakes` when their end is what began the turn that is starting. */
  private showEndedJobs(wakes: boolean): void {
    this.endedJobs.splice(0).forEach((job, n) => jobEndEvents(job, wakes && n === 0).forEach((event) => this.emit(event)));
  }

  // ---- permissions --------------------------------------------------------------

  private onPermission(frame: Obj): void {
    const rpc = this.rpc;
    const id = frame.id;
    if (!rpc || id === undefined || id === null) return;
    const params = isObj(frame.params) ? frame.params : {};
    const toolCall = isObj(params.toolCall) ? params.toolCall : {};
    const options = (Array.isArray(params.options) ? params.options : [])
      .filter(isObj)
      .map((option) => ({ optionId: str(option.optionId), name: str(option.name) || str(option.optionId) }))
      .filter((option) => option.optionId);
    const requestId = `perm:${String(id)}`;
    if (options.length === 0) {
      // Nothing to pick from: Grok's own refusal is the only honest answer.
      rpc.respond(id, { outcome: { outcome: "cancelled" } });
      return;
    }
    this.permissionOptions.set(requestId, options.map((option) => option.name));
    const request: InteractionRequest = {
      id: requestId,
      kind: "select",
      title: str(toolCall.title) || "Allow this?",
      message: inputLine(toolCall.rawInput),
      // Grok's own words for its options; awui never renames them Approve/Deny.
      options: options.map((option) => option.name),
      createdAt: Date.now(),
    };
    void this.dialogs.open(request).then((answer) => {
      this.permissionOptions.delete(requestId);
      const name = answer && answer.kind === "select" ? answer.value : null;
      const chosen = name === null ? undefined : options.find((option) => option.name === name);
      if (chosen) rpc.respond(id, { outcome: { outcome: "selected", optionId: chosen.optionId } });
      else rpc.respond(id, { outcome: { outcome: "cancelled" } });
    });
  }

  // ---- LiveChat -----------------------------------------------------------------

  subscribe(listener: HarnessEventListener): () => void {
    return this.hub.subscribe(listener);
  }

  async history(): Promise<ChatItem[]> {
    if (!this.sessionId) return [];
    return itemsFromFolds((await this.adapter.sessionFolds(this.cwd, this.sessionId)) ?? []);
  }

  async getConfig(): Promise<ChatConfig> {
    return { model: this.model, thinkingLevel: this.level, models: this.models, thinkingLevels: this.levelsFor(this.model) };
  }

  /** Grok lists thinking levels on each model, not once for the harness. */
  private levelsFor(model: string | null): string[] {
    return this.models.find((entry) => entry.key === model)?.levels ?? [];
  }

  async getContextUsage(): Promise<ContextUsage | null> {
    // The CLI's own occupancy wins: its `size` is the window in force, which a
    // model with two windows (256k and 500k) would otherwise leave us guessing.
    const own = this.model === null ? undefined : this.windows.get(this.model);
    const stored = this.sessionId && !this.reading.heard ? hostContext(this.adapter.agentDir(), this.sessionId) : null;
    if (stored && stored.size > 0) this.reading.stored(stored.used, stored.size, this.model);
    this.reading.on(this.model, own);
    if (this.reading.reported) return wholePercent(this.reading.usage());
    const window = own ?? (this.windowsList.length > 0 ? Math.max(...this.windowsList) : null);
    if (window === null || window <= 0) return null;
    const turn = this.lastTurn;
    const tokens = turn === null ? null : contextTokens(turn.step);
    return { tokens, window, percent: tokens === null ? null : Math.round((100 * tokens) / window) };
  }

  async getUsage(): Promise<HarnessUsage | null> {
    return { ...this.usage };
  }

  async getTodos(): Promise<TodoItem[]> {
    // Grok states its plan as a session update, not through a tool call.
    return [...this.planTodos];
  }

  async listCommands(): Promise<SlashCommand[]> {
    return [];
  }

  async prompt(text: string, images?: ImageAttachment[]): Promise<void> {
    const rpc = this.live;
    if (images?.length && !this.imageCapable) throw new Error("This Grok build cannot take images");
    const blocks: unknown[] = [];
    for (const image of images ?? []) blocks.push({ type: "image", mimeType: image.mimeType, data: image.data });
    blocks.push({ type: "text", text });
    this.turnOpen = true;
    this.turnStep = null;
    // session/prompt returns when the turn ends, so writing it is the acceptance.
    let result: Promise<Obj>;
    try {
      result = rpc.request<Obj>("session/prompt", { sessionId: this.sessionId, prompt: blocks }, null);
    } catch (error) {
      this.turnOpen = false;
      throw error instanceof Error ? error : new Error(String(error));
    }
    this.promptRpc = result;
    void result.then(
      // An answer that comes after `turn_completed` closed its turn must not close the next one.
      (answer) => {
        if (this.promptRpc !== result) return;
        const id = isObj(answer._meta) ? str(answer._meta.promptId) : "";
        if (id) this.answeredPrompts.add(id);
        this.completeTurn();
      },
      (error: unknown) => {
        if (this.promptRpc === result) this.failTurn(error);
      },
    );
    this.emit({ type: "user_message", text, ...(images?.length ? { imageCount: images.length } : {}) });
    this.emit({ type: "busy" });
  }

  private failTurn(error: unknown): void {
    const message = error instanceof Error ? error.message : String(error);
    this.promptRpc = null;
    // The chat is gone, or this turn was already closed (a late error after Stop).
    if (this.disposed || !this.turnOpen) return;
    this.emit({ type: "notice", level: "error", text: message });
    this.completeTurn();
  }

  /** The prompt RPC's result: one settled per turn, whichever path gets here first. */
  private completeTurn(): void {
    this.promptRpc = null;
    this.ownTurnDone?.();
    this.ownTurnDone = null;
    if (!this.turnOpen) return;
    this.turnOpen = false;
    const step = this.turnStep;
    this.turnStep = null;
    for (const id of [...this.openTools]) {
      this.subagents.ingest({ type: "tool_end", toolCallId: id, output: "", isError: true, at: Date.now() });
      this.emit({ type: "tool_end", toolCallId: id, output: "", isError: true });
    }
    this.openTools.clear();
    this.assistantOpen = false;
    // Empty text: the streamed bubble stays; this only closes the turn and counts it.
    this.emit({ type: "assistant_end", text: "", thinking: "", ...(step ? { usage: step } : {}) });
    this.emit({ type: "settled" });
  }

  async abort(): Promise<void> {
    const rpc = this.rpc;
    if (!rpc || rpc.exited) return;
    rpc.notify("session/cancel", { sessionId: this.sessionId ?? "" });
    // Every open approval goes back cancelled, on the wire, before the child is torn down.
    this.dialogs.cancelAll();
    if (!this.turnOpen) return;
    const prompt = this.promptRpc;
    const settled = prompt ? await Promise.race([prompt.then(() => true, () => true), delay(ABORT_WAIT_MS).then(() => false)]) : false;
    if (!settled && this.turnOpen) {
      this.emit({ type: "notice", level: "warning", text: "Grok is still stopping; the chat is idle." });
      this.completeTurn();
    }
  }

  async setConfig(patch: ConfigPatch): Promise<void> {
    const rpc = this.live;
    // Checked against the model the change lands on, and before either request: a refused
    // level must not leave the model already switched.
    const nextModel = patch.model ?? this.model;
    if (patch.thinkingLevel !== undefined && !this.levelsFor(nextModel).includes(patch.thinkingLevel)) {
      throw new Error(`${patch.thinkingLevel} is not a reasoning level of ${nextModel ?? "this model"}`);
    }
    if (patch.model !== undefined) {
      await this.getContextUsage(); // a resumed chat's figure is read under the model it ran on
      this.reading.on(patch.model, this.windows.get(patch.model));
      await this.setOption(rpc, "model", patch.model);
    }
    if (patch.thinkingLevel !== undefined) await this.setOption(rpc, "reasoning_effort", patch.thinkingLevel);
  }

  private async setOption(rpc: GrokRpc, configId: string, value: string): Promise<void> {
    // A bare string: a `{value:{value}}` wrapper is an invalid option to Grok.
    const result = await rpc.request<Obj>("session/set_config_option", { sessionId: this.sessionId, configId, value });
    const options = optionsFrom(isObj(result) ? result.configOptions : undefined);
    if (options.size > 0) {
      this.options = options;
      const model = options.get("model")?.currentValue;
      const effort = options.get("reasoning_effort")?.currentValue;
      if (model) this.model = model;
      if (effort) this.level = effort;
    } else if (configId === "model") this.model = value;
    else this.level = value;
    this.emit({ type: "config", config: await this.getConfig() });
  }

  async refreshModels(): Promise<void> {
    this.adapter.dropModelCache();
    this.applyModels(await this.adapter.fetchModels(this.cwd));
    this.emit({ type: "config", config: await this.getConfig() });
  }

  async steer(): Promise<void> {
    throw new Error("Grok cannot do that");
  }

  async followUp(): Promise<void> {
    throw new Error("Grok cannot do that");
  }

  async rename(): Promise<void> {
    throw new Error("Grok cannot do that");
  }

  async compact(): Promise<void> {
    throw new Error("Grok cannot do that");
  }

  answer(requestId: string, answer: InteractionAnswer): boolean {
    if (!this.rpc || this.rpc.exited) return false;
    if (answer.kind === "select") {
      const names = this.permissionOptions.get(requestId);
      if (!names || !names.includes(answer.value)) return false;
    }
    return this.dialogs.answer(requestId, answer);
  }

  async dispose(): Promise<void> {
    this.disposed = true;
    this.dialogs.cancelAll();
    this.hub.clear();
    const rpc = this.rpc;
    this.rpc = null;
    await rpc?.kill().catch(() => undefined);
  }
}

export interface GrokOptions {
  /** The executable (tests point this at a script). */
  command?: string;
  /** config.yml's extra arguments, before the mode name `stdio`. */
  args?: string[];
  /** The user's home directory; the agent dir is GROK_HOME when set, else `<home>/.grok`. */
  home: string;
  env?: NodeJS.ProcessEnv;
}

export class GrokAdapter implements HarnessAdapter {
  readonly id = asHarnessId("grok");
  readonly displayName = "Grok";
  readonly accent = "info";
  readonly setupCommand = "grok login";
  readonly cliCommand: string;
  readonly capabilities: HarnessCapabilities = {
    // ACP has no steer or follow-up; Grok neither renames nor compacts a session here.
    supportsSteer: false,
    supportsFollowUp: false,
    supportsThinkingLevel: true,
    supportsCompact: false,
    supportsExtensions: false,
    supportsInteractiveRequests: true,
    supportsRename: false,
    supportsModelSelection: true,
    supportsFork: false,
    supportsHandoff: false,
    supportsRewind: false,
    // render_html reaches Grok as awui's MCP server, mounted on the session when the chat has its token.
    supportsHtmlRender: renderHtmlMcpServer() !== null && nodeForMcpServers() !== null,
    supportsQueueEdit: false,
    // Grok's permission mode is its own config, which awui never writes.
    supportsPermissionMode: false,
    supportsResumeCommand: true,
    readOnlyHarness: false,
    supportsAccountSelection: false,
    jobsSurviveRestart: false,
    supportsProjectFolders: true,
    webOnly: false,
  };
  private modelCache: { at: number; models: ModelInfo[]; current: string | null } | null = null;
  /** The listing child on its way: the list and the default are asked together, and share it. */
  private modelRead: Promise<{ at: number; models: ModelInfo[]; current: string | null }> | null = null;
  private metaCache = new Map<string, { mtimeMs: number; size: number; meta: SessionMeta | null }>();
  /** First prompts of Grok 2 sessions with no title, by id. */
  private hostPrompts = new Map<string, string>();

  constructor(private readonly options: GrokOptions) {
    this.cliCommand = options.command ?? (process.env.GROK_BIN?.trim() || "grok");
  }

  get extraArgs(): string[] {
    return this.options.args ?? [];
  }

  /** The child's command line: the agent, no leader, config.yml's arguments, then the mode. */
  get chatArgs(): string[] {
    return [...AGENT_ARGS, ...this.extraArgs, MODE];
  }

  /** The child's environment: the user's own, so their `~/.grok` login applies, minus the self-updater. */
  childEnv(): NodeJS.ProcessEnv {
    // This chat's tools ride its ACP `mcpServers` entry, so the server's own AWUI_* never belong here.
    return applyPerChatToolEnv({ ...(this.options.env ?? process.env), GROK_DISABLE_AUTOUPDATER: "1" });
  }

  agentDir(): string {
    return this.childEnv().GROK_HOME || path.join(this.options.home, ".grok");
  }

  /**
   * The MCP servers a chat's session mounts: awui's render_html, and the
   * orchestration tools, each when the chat was given that family's token. stdio,
   * run by a real Node (the MCP server files are Node programs, and a compiled
   * awui binary is Bun), so nothing is asked of Grok's own HTTP client.
   */
  mcpServers(toolEnv: NodeJS.ProcessEnv | undefined): unknown[] {
    const node = nodeForMcpServers();
    if (!node) return [];
    const servers: unknown[] = [];
    const render = renderHtmlMcpServer();
    if (render && toolEnv?.AWUI_RENDER_URL && toolEnv.AWUI_RENDER_TOKEN) {
      servers.push({
        type: "stdio",
        name: HTML_RENDER_MCP_SERVER,
        command: node,
        args: [render],
        env: [
          { name: "AWUI_RENDER_URL", value: toolEnv.AWUI_RENDER_URL },
          { name: "AWUI_RENDER_TOKEN", value: toolEnv.AWUI_RENDER_TOKEN },
        ],
      });
    }
    const orchestrate = orchestrateMcpServer();
    if (orchestrate && toolEnv?.AWUI_ORCH_URL && toolEnv.AWUI_ORCH_TOKEN) {
      servers.push({
        type: "stdio",
        name: ORCH_MCP_SERVER,
        command: node,
        args: [orchestrate],
        env: [
          { name: "AWUI_ORCH_URL", value: toolEnv.AWUI_ORCH_URL },
          { name: "AWUI_ORCH_TOKEN", value: toolEnv.AWUI_ORCH_TOKEN },
        ],
      });
    }
    return servers;
  }

  async discover(): Promise<HarnessDiscovery> {
    const overrides = { GROK_HOME: this.childEnv().GROK_HOME ? "set" : "unset" } as const;
    try {
      const { stdout } = await execHarness(this.cliCommand, ["--version"], { timeout: 15_000, env: this.childEnv() });
      const label = versionLabel(stdout);
      return { available: true, ...(label.version ? label : {}), warnings: [], overrides };
    } catch {
      return { available: false, reason: "The grok CLI is not installed. Install Grok Build, run `grok` once, and log in.", warnings: [], overrides };
    }
  }

  workspaceProblem(): string | null {
    return null;
  }

  async resolveAgentDir(): Promise<string> {
    return this.agentDir();
  }

  async resolveSessionDir(cwd: string): Promise<string> {
    return path.join(this.agentDir(), "sessions", encodedCwd(cwd));
  }

  /**
   * The group directories holding a project's sessions: the one named for the
   * encoded cwd, and any sibling whose `.cwd` file names the project — Grok
   * falls back to a slug and hash when that encoded name is too long.
   */
  private async groups(cwd: string): Promise<string[]> {
    const root = path.join(this.agentDir(), "sessions");
    const resolved = await realpathOr(cwd);
    const out = new Set<string>([path.join(root, encodedCwd(cwd))]);
    for (const entry of await fs.readdir(root, { withFileTypes: true }).catch(() => [])) {
      if (!entry.isDirectory()) continue;
      const dir = path.join(root, entry.name);
      const marker = await fs.readFile(path.join(dir, ".cwd"), "utf8").catch(() => null);
      if (marker && (await realpathOr(marker.trim())) === resolved) out.add(dir);
    }
    return [...out];
  }

  /** The session's own folder, or null when the id is not one of Grok's or not this project's. */
  private async findSession(cwd: string, nativeId: string): Promise<string | null> {
    if (!isSessionId(nativeId)) return null;
    for (const group of await this.groups(cwd)) {
      const dir = path.join(group, nativeId);
      if ((await fs.stat(dir).catch(() => null))?.isDirectory()) return dir;
    }
    return null;
  }

  /** A Grok 2 session of this project. Grok 1's store is asked only when there is none. */
  private async hostSession(cwd: string, nativeId: string): Promise<HostMeta | null> {
    const meta = await readHostMeta(this.agentDir(), nativeId);
    return meta && (await realpathOr(meta.cwd)) === (await realpathOr(cwd)) ? meta : null;
  }

  /** What a stored session says, from whichever store holds it: a chat's history, its usage, and its subagents. */
  async sessionFolds(cwd: string, nativeId: string): Promise<GrokFold[] | null> {
    if (await this.hostSession(cwd, nativeId)) return hostFolds(this.agentDir(), nativeId);
    const dir = await this.findSession(cwd, nativeId);
    const text = dir ? await readSessionText(path.join(dir, "updates.jsonl")) : null;
    return text === null ? null : foldsFromJsonl(text);
  }

  /**
   * A subagent's conversation. The child is its own session beside the parent,
   * and the parent's record of it (its root blob, or Grok 1's `subagents/<id>/meta.json`)
   * is what proves this chat spawned it. Anything else is refused, including another
   * session of the same project.
   */
  async subagentTranscript(chat: { nativeId: string; cwd: string }, run: SubagentRun): Promise<ChatItem[] | null> {
    if (!isSessionId(chat.nativeId) || !isSessionId(run.id)) return null;
    if (await this.hostSession(chat.cwd, chat.nativeId)) {
      const folds = hostOwnsChild(this.agentDir(), chat.nativeId, run.id) ? await hostFolds(this.agentDir(), run.id) : null;
      return folds && itemsFromFolds(folds);
    }
    const parent = await this.findSession(chat.cwd, chat.nativeId);
    if (!parent) return null;
    const metaFile = path.join(parent, "subagents", run.id, "meta.json");
    // The proof of ownership is a small record. A huge stand-in is not one.
    const metaStat = await fs.stat(metaFile).catch(() => null);
    if (!metaStat?.isFile() || metaStat.size > 64 * 1024) return null;
    const metaText = await fs.readFile(metaFile, "utf8").catch(() => null);
    if (metaText === null) return null;
    let meta: unknown;
    try {
      meta = JSON.parse(metaText);
    } catch {
      return null;
    }
    if (!isObj(meta) || meta.parent_session_id !== chat.nativeId || meta.child_session_id !== run.id) return null;
    const folds = await this.sessionFolds(chat.cwd, run.id);
    return folds && itemsFromFolds(folds);
  }

  /** The first prompt of a session with no generated title, from the jsonl head only. */
  private async promptHead(dir: string): Promise<string | null> {
    const handle = await fs.open(path.join(dir, "updates.jsonl"), "r").catch(() => null);
    if (!handle) return null;
    try {
      const buffer = Buffer.alloc(HEAD_BYTES);
      const read = await handle.read(buffer, 0, HEAD_BYTES, 0);
      return firstPrompt(buffer.subarray(0, read.bytesRead).toString("utf8"));
    } finally {
      await handle.close().catch(() => undefined);
    }
  }

  private async lastSaid(dir: string): Promise<number | null> {
    const handle = await fs.open(path.join(dir, "updates.jsonl"), "r").catch(() => null);
    if (!handle) return null;
    try {
      const { size } = await handle.stat();
      const buffer = Buffer.alloc(Math.min(size, TAIL_BYTES));
      const read = await handle.read(buffer, 0, buffer.length, size - buffer.length);
      return lastSaid(buffer.subarray(0, read.bytesRead).toString("utf8"));
    } finally {
      await handle.close().catch(() => undefined);
    }
  }

  /** summary.json's metadata, reparsed only when the file's size or mtime changes. */
  private async meta(dir: string): Promise<SessionMeta | null> {
    const file = path.join(dir, "summary.json");
    const stat = await fs.stat(file).catch(() => null);
    if (!stat?.isFile()) return null;
    const cached = this.metaCache.get(file);
    if (cached && cached.mtimeMs === stat.mtimeMs && cached.size === stat.size) return cached.meta;
    const meta = await this.readMeta(dir, stat.mtimeMs);
    if (this.metaCache.size >= 5000) this.metaCache.clear();
    this.metaCache.set(file, { mtimeMs: stat.mtimeMs, size: stat.size, meta });
    return meta;
  }

  private async readMeta(dir: string, mtimeMs: number): Promise<SessionMeta | null> {
    const text = await fs.readFile(path.join(dir, "summary.json"), "utf8").catch(() => null);
    if (text === null) return null;
    let raw: unknown;
    try {
      raw = JSON.parse(text);
    } catch {
      return null;
    }
    const parsed: ParsedSummary | null = parseSummary(raw);
    if (!parsed) return null;
    const named = parsed.generatedTitle ?? (await this.promptHead(dir));
    const title = named ?? "New chat";
    // Grok rewrites the summary, its dates included, whenever a session is loaded: the log's last message says
    // when it was talked in, so a chat only opened does not jump to Today.
    // An empty one has no message, so it keeps the date it was started.
    const written = named === null ? parsed.createdAt ?? parsed.updatedAt : parsed.updatedAt;
    const at = (await this.lastSaid(dir)) ?? (written ? Date.parse(written) : NaN);
    return {
      id: parsed.id,
      cwd: parsed.cwd,
      generatedTitle: parsed.generatedTitle,
      title,
      updatedAt: Number.isFinite(at) ? new Date(at) : new Date(mtimeMs),
      ...(parsed.messageCount !== undefined ? { messageCount: parsed.messageCount } : {}),
    };
  }

  private summary(meta: SessionMeta): NativeSessionSummary {
    return { nativeId: meta.id, title: meta.title, updatedAt: meta.updatedAt, ...(meta.messageCount !== undefined ? { messageCount: meta.messageCount } : {}) };
  }

  /** Every Grok 2 session Grok itself would list, newest first. */
  private async hostSessions(): Promise<HostMeta[]> {
    const names = await fs.readdir(hostRoot(this.agentDir())).catch(() => [] as string[]);
    const metas = await Promise.all(names.map((name) => readHostMeta(this.agentDir(), name)));
    return metas.flatMap((meta) => (meta?.listed ? [meta] : [])).sort((a, b) => b.updatedAt - a.updatedAt);
  }

  private hostSummary(meta: HostMeta): NativeSessionSummary {
    return { nativeId: meta.id, title: meta.title ?? this.hostPrompt(meta) ?? "New chat", updatedAt: new Date(meta.updatedAt) };
  }

  /** The first prompt of a session Grok has not named: it opens the database, and never changes once there is one. */
  private hostPrompt(meta: HostMeta): string | null {
    const known = this.hostPrompts.get(meta.id) ?? hostFirstPrompt(this.agentDir(), meta.id);
    if (known) this.hostPrompts.set(meta.id, known);
    return known;
  }

  async listSessions(cwd: string): Promise<NativeSessionSummary[]> {
    const resolved = await realpathOr(cwd);
    const out: NativeSessionSummary[] = [];
    for (const meta of await this.hostSessions()) if ((await realpathOr(meta.cwd)) === resolved) out.push(this.hostSummary(meta));
    // Grok 2 takes a Grok 1 session over under its own id: one row, the newer store's.
    const host = new Set(out.map((row) => row.nativeId));
    for (const group of await this.groups(cwd)) {
      for (const name of await fs.readdir(group).catch(() => [] as string[])) {
        if (!isSessionId(name) || host.has(name)) continue;
        const meta = await this.meta(path.join(group, name));
        // A group directory can hold another project's session (Grok's own moves), so the summary's cwd decides.
        if (meta && (await realpathOr(meta.cwd)) === resolved) out.push(this.summary(meta));
      }
    }
    return out.sort((a, b) => (b.updatedAt?.getTime() ?? 0) - (a.updatedAt?.getTime() ?? 0));
  }

  async listRecentSessions(limit: number): Promise<RecentNativeSession[]> {
    const root = path.join(this.agentDir(), "sessions");
    const found: Array<{ mtimeMs: number; dir: string } | { mtimeMs: number; meta: HostMeta }> = (await this.hostSessions()).map((meta) => ({ meta, mtimeMs: meta.updatedAt }));
    const host = new Set(found.map((entry) => ("meta" in entry ? entry.meta.id : "")));
    for (const group of await fs.readdir(root, { withFileTypes: true }).catch(() => [])) {
      if (!group.isDirectory()) continue;
      for (const name of await fs.readdir(path.join(root, group.name)).catch(() => [] as string[])) {
        if (!isSessionId(name) || host.has(name)) continue;
        const dir = path.join(root, group.name, name);
        const stat = await fs.stat(path.join(dir, "summary.json")).catch(() => null);
        if (stat?.isFile()) found.push({ dir, mtimeMs: stat.mtimeMs });
      }
    }
    // Newest first; only that many summaries are parsed.
    found.sort((a, b) => b.mtimeMs - a.mtimeMs);
    const out: RecentNativeSession[] = [];
    for (const entry of found) {
      if (out.length >= limit) break;
      if ("meta" in entry) {
        out.push({ ...this.hostSummary(entry.meta), cwd: entry.meta.cwd });
        continue;
      }
      const meta = await this.meta(entry.dir);
      if (meta) out.push({ ...this.summary(meta), cwd: meta.cwd });
    }
    return out;
  }

  /** A stored session of this project, with the title Grok gave it. */
  private async stored(req: { cwd: string; nativeId: string }): Promise<{ folds: GrokFold[]; title: string | null } | null> {
    const host = await this.hostSession(req.cwd, req.nativeId);
    const dir = host ? null : await this.findSession(req.cwd, req.nativeId);
    const meta = dir ? await this.meta(dir) : null;
    if (!host && (!meta || (await realpathOr(meta.cwd)) !== (await realpathOr(req.cwd)))) return null;
    const folds = await this.sessionFolds(req.cwd, req.nativeId);
    return folds && { folds, title: host ? host.title : (meta?.generatedTitle ?? null) };
  }

  async readTranscript(req: { cwd: string; nativeId: string }): Promise<{ items: ChatItem[]; title: string | null } | null> {
    const stored = await this.stored(req);
    // The named title only: Chat falls back to the first user text, never to a first prompt here.
    return stored && { items: itemsFromFolds(stored.folds), title: stored.title };
  }

  async readUsage(req: { cwd: string; nativeId: string }): Promise<UsageEntry[] | null> {
    const stored = await this.stored(req);
    return stored && usageFromFolds(stored.folds).entries;
  }

  /** The terminal's own `grok`, never cliCommand: that may be a path clients are not told. */
  async resumeCommand(req: { cwd: string; nativeId: string }): Promise<string[] | null> {
    return (await this.hostSession(req.cwd, req.nativeId)) || (await this.findSession(req.cwd, req.nativeId)) ? ["grok", "--resume", req.nativeId] : null;
  }

  /** The listed models and their context windows, from a short-lived child's handshake. */
  async fetchModels(cwd: string): Promise<ModelTable> {
    // Listings stay on the plain agent command: config.yml's args are for chat children only.
    const rpc = new GrokRpc(this.cliCommand, [...AGENT_ARGS, MODE], this.childEnv(), cwd, () => undefined, () => undefined);
    try {
      const init = await rpc.request<Obj>("initialize", { protocolVersion: 1, clientCapabilities: {}, clientInfo: { name: "awui", version: CLIENT_VERSION } }, READY_TIMEOUT_MS);
      // Grok 1.0 moved the table under `_meta`, where ACP keeps an agent's own fields.
      const state = isObj(init.modelState) ? init.modelState : isObj(init._meta) ? init._meta.modelState : null;
      return modelsFrom(isObj(state) ? state : {});
    } finally {
      await rpc.kill().catch(() => undefined);
    }
  }

  async listModels(cwd: string): Promise<ModelInfo[]> {
    return (await this.readModels(cwd)).models;
  }

  /** The model a new chat starts on: the handshake's currentModelId (Grok's own config), when it lists that model. */
  async defaultModel(cwd: string): Promise<{ model: string; thinkingLevel: string | null } | null> {
    const { models, current } = await this.readModels(cwd);
    return current && models.some((m) => m.key === current) ? { model: current, thinkingLevel: null } : null;
  }

  private readModels(cwd: string): Promise<{ at: number; models: ModelInfo[]; current: string | null }> {
    if (this.modelCache && Date.now() - this.modelCache.at < MODEL_CACHE_MS) return Promise.resolve(this.modelCache);
    // initialize alone: session/new would create a session directory for a model list.
    this.modelRead ??= this.fetchModels(cwd)
      .then((table) => (this.modelCache = { at: Date.now(), models: table.models, current: table.current }))
      .finally(() => (this.modelRead = null));
    return this.modelRead;
  }

  forgetModels(): void {
    this.dropModelCache();
  }

  dropModelCache(): void {
    this.modelCache = null;
  }

  /** Reasoning levels are per model (ModelInfo.levels). */
  async listThinkingLevels(): Promise<string[]> {
    return [];
  }

  async forkSession(): Promise<{ nativeId: string }> {
    throw new Error("Grok cannot do that");
  }

  async seedChat(): Promise<LiveChat> {
    throw new Error("Grok cannot do that");
  }

  async openChat(req: OpenChatRequest): Promise<LiveChat> {
    const chat = new GrokLiveChat(this, req.cwd, req.resumeNativeId ?? null, req.toolEnv);
    await chat.start();
    return chat;
  }

  async shutdown(): Promise<void> {
    await killAcpChildren("grok");
  }
}
