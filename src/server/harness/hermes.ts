// Hermes adapter: the profile gateway is the agent. Every Hermes surface — its Ink
// TUI, the desktop app, the dashboard — runs chats through the one gateway that owns
// the profile home (`~/.hermes/gateway.lock`), and so does awui: it attaches over that
// gateway's canonical WebSocket (hermes-gateway.ts, with hermes-canonical.ts speaking
// its session dialect), starting one with `hermes gateway ensure` when none runs.
// The stdio `python -m tui_gateway.entry` child this used to start per chat remains
// only as the fallback for a home no gateway runs against (Hermes retired that entry
// point as a product surface in 2026.9.24 and it refuses to start beside a live
// owner); probes share the same two paths.
//
// On the wire: client→server requests with an id, `event` notifications from
// the gateway, and server→client requests for human decisions (approval,
// clarify) that arrive as ordinary JSON-RPC requests with `srq-…` ids and are
// answered with ordinary JSON-RPC responses.
import { DatabaseSync } from "node:sqlite";
import { type ChildProcessWithoutNullStreams } from "node:child_process";
import { applyPerChatToolEnv, execHarness, spawnHarness, spawnOwnedHarness } from "../platform-win.js";
import { randomUUID } from "node:crypto";
import { promises as fs } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import readline from "node:readline";
import { promisify } from "node:util";
import {
  asHarnessId,
  type BackgroundJob,
  type ChatConfig,
  type ChatItem,
  type ContextUsage,
  type HarnessCapabilities,
  type ImageAttachment,
  type InteractionAnswer,
  type ModelInfo,
  type QueueState,
  type SlashCommand,
  type TodoItem,
} from "../../shared/protocol.js";
import { boundText, commandOutputEvents, historyToItems, isObj, TOOL_RECORD_MARK, type Obj } from "./agent-events.js";
import { PendingRequests, StderrTail, terminateChild } from "./child-process.js";
import {
  GatewaySocket,
  HermesRpcError,
  gatewayTicket,
  gatewayVerdict,
  grantFromAttach,
  hermesCodec,
  type GatewayEndpoint,
  type GatewayFrame,
  type GatewayGrant,
  type GatewayLink,
  type GatewayVerdict,
} from "./hermes-gateway.js";
import { CanonicalChatLink } from "./hermes-canonical.js";
import { resultDiff } from "./tool-diff.js";
import { seedTranscript, toolRecordText, type HandoffSeed, type SeedEntry } from "./handoff.js";
import { versionLabel } from "./version.js";
import { EventHub } from "./event-hub.js";
import { endedJob, jobEndEvents, jobEndMessage } from "./jobs.js";
import type {
  HarnessAdapter,
  HarnessDiscovery,
  HarnessEvent,
  HarnessEventListener,
  HarnessUsage,
  LiveChat,
  NativeSessionSummary,
  OpenChatRequest,
  RecentNativeSession,
  StepUsage,
  UsageEntry,
} from "./types.js";

const run = execHarness;
const READY_TIMEOUT_MS = 30_000;
const PROBE_TTL_MS = 60_000;
/** How long a discovered gateway endpoint is trusted: its port and instance change only on a restart. */
const ENDPOINT_TTL_MS = 15_000;
/** How long discovery waits out an owner that says it is `starting`, as that owner's own clients do. */
const STARTING_WAIT_MS = 4_000;
/** Rows one transcript read from the store returns: a longer chat is answered by the gateway, which is not cut. */
const STORED_TRANSCRIPT_ROWS = 4000;
/** Hermes's effort ladder (agent/reasoning_effort.py); the route clamps to what it accepts. */
const REASONING_LEVELS = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];

/** The level the route sends for the session's effort, when its clamp changes it (session.info's reasoning_effort_wire). */
function sentEffort(info: Obj): string | null {
  const wire = str(info.reasoning_effort_wire);
  return wire && wire !== str(info.reasoning_effort) ? wire : null;
}


/**
 * A turn's reasoning, when Hermes put it in the answer itself: a surface whose `show_reasoning` is
 * on gets the thought prepended to the final text (`gateway/run_turn_persistence.py::
 * _hmwa_prepend_reasoning`) — `💭 **Reasoning:**` with a fenced block by default, a blockquote, or
 * Discord's `-# ` subtext. awui shows reasoning where omp's goes, on the item's own `thinking`, so
 * the block comes off the answer here; the payload's own (fuller) `reasoning` wins when the gateway
 * names one. Anything that is not one of those shapes is left alone.
 */
export function splitReasoningBlock(text: string, reasoning = ""): { text: string; thinking: string } {
  const shapes: [RegExp, (body: string) => string][] = [
    // display.reasoning_style "code": the thought in a fence, a blank line, then the answer.
    [/^💭 \*\*Reasoning:\*\*\n```[^\n]*\n([\s\S]*?)\n```\n*/, (body) => body],
    // "blockquote": the label and the thought quoted line by line.
    [/^> 💭 \*\*Reasoning:\*\*\n((?:>.*\n)+)/, (body) => body.replace(/^> ?/gm, "").trimEnd()],
    // "subtext" (Discord): the label and the thought as "-" lines.
    [/^-# 💭 Reasoning\n((?:-#.*\n)+)/, (body) => body.replace(/^-# ?/gm, "").trimEnd()],
  ];
  // The payload's own copy is kept verbatim; only the block taken out of the text is trimmed.
  const named = reasoning.trim() ? reasoning : "";
  for (const [shape, unquote] of shapes) {
    const match = shape.exec(text);
    if (!match) continue;
    const block = unquote(match[1] ?? "").trim();
    return { text: text.slice(match[0].length).replace(/^\n+/, ""), thinking: named || block };
  }
  return { text, thinking: named };
}
const str = (v: unknown): string => (typeof v === "string" ? v : "");

const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

/** One seeded transcript row as Hermes's session.create takes it: text only, role user or assistant. */
export interface HermesSeedMessage {
  role: "user" | "assistant";
  content: string;
}

/**
 * A handoff seed as Hermes seed rows: prompts and answers as text, tool records
 * flattened by toolRecordText (so they read back as tool rows), thinking kept as
 * its own paragraph, and pictures as text placeholders (a seed row carries no
 * image blocks). Empty rows are dropped, as Hermes's own coercer drops them.
 */
export function seedMessages(entries: SeedEntry[]): HermesSeedMessage[] {
  const out: HermesSeedMessage[] = [];
  for (const entry of entries) {
    if (entry.role === "user") {
      const images = (entry.images ?? []).map((image) => `[image: ${image.mimeType}]`).join("\n");
      const content = [images, entry.text].filter((part) => part.trim() !== "").join("\n");
      if (content) out.push({ role: "user", content });
    } else if (entry.role === "assistant") {
      const content = [entry.thinking ?? "", entry.text].filter((part) => part.trim() !== "").join("\n\n");
      if (content) out.push({ role: "assistant", content });
    } else {
      out.push({ role: "assistant", content: toolRecordText(entry) });
    }
  }
  return out;
}

/** Epoch seconds (gateway) to epoch ms. */
const atMs = (v: unknown): number | undefined => {
  const seconds = num(v);
  return seconds === null ? undefined : Math.round(seconds * 1000);
};

/**
 * Why Hermes would not take a steer, in words the chat can show. Its refusals are codes
 * (`stale_generation` means the turn moved on between the fence check and the request), so the
 * fence is named rather than quoted.
 */
function steerRefusal(error: unknown): string {
  if (error instanceof HermesRpcError) {
    const reason = str(isObj(error.data) ? error.data.reason : "") || error.message;
    if (reason === "stale_generation" || error.code === 4009) return "the turn moved on";
    return boundText(reason).text || "Hermes refused it";
  }
  const message = error instanceof Error ? error.message : "";
  return boundText(message).text || "Hermes refused it";
}

interface GatewayRuntime {
  /** The interpreter that can import tui_gateway. */
  python: string;
  /** The launcher's own launch command, when it answered for itself (see printedRuntime). */
  argv?: string[];
  /** The environment the gateway runs in. */
  env: NodeJS.ProcessEnv;
  /** How it was found, for discovery warnings. */
  source: "HERMES_PYTHON" | "launcher" | "PATH";
}

/**
 * The Hermes TUI starts its gateway with `{ ...process.env }`, and it runs
 * under the `hermes` launcher, so the gateway inherits what that launcher sets
 * up: on Nix, HERMES_PYTHON, HERMES_BUNDLED_PLUGINS/SKILLS/LOCALES,
 * HERMES_INSTALL_ROOT, and a PYTHONPATH carrying plugin deps (mnemosyne). This
 * server is not started by the launcher, so it replays the launcher's setup
 * (everything before its final `exec`) once and captures the environment, the
 * way the dotfiles' hermes-python wrapper does at build time. An explicit
 * HERMES_PYTHON wins while it can import the gateway; the installer exports a
 * bare tool Python that only finds the checkout through the launcher's own
 * bootstrap, and then the launcher is asked to name the command instead.
 * Anything that is not a shell wrapper falls back to python3, unless the
 * launcher answers `--print-runtime-command` (see printedRuntime).
 */
const runtimeCache = new Map<string, Promise<GatewayRuntime>>();
function gatewayRuntime(cliCommand: string): Promise<GatewayRuntime> {
  // The environment is part of the answer, so HERMES_PYTHON is part of the key.
  const key = `${cliCommand}\0${process.env.HERMES_PYTHON?.trim() ?? ""}`;
  let cached = runtimeCache.get(key);
  if (!cached) {
    cached = launcherRuntime(cliCommand);
    runtimeCache.set(key, cached);
  }
  return cached;
}

/**
 * The interpreter a Python console script runs with (Hermes's own installer,
 * pip, pipx, and uv install `hermes` this way): its shebang, or the line pip
 * writes instead when that path is too long for one (`'''exec' "/…/python"`).
 * Null for anything else (a shell wrapper, a binary).
 */
export function scriptPython(text: string): string | null {
  const lines = text.split("\n", 3);
  const shebang = /^#!\s*(\S+)(?:\s+(\S+))?/.exec(lines[0] ?? "");
  if (!shebang) return null;
  const [, program = "", arg] = shebang;
  const isPython = (p: string) => /(^|\/)python[\d.]*$/.test(p);
  if (isPython(program)) return program;
  if (/(^|\/)env$/.test(program) && arg && isPython(arg)) return arg;
  const pipLong = /^'''exec' "([^"]+)" "\$0"/.exec(lines[1] ?? "");
  if (/(^|\/)sh$/.test(program) && pipLong?.[1] && isPython(pipLong[1])) return pipLong[1];
  return null;
}

/** A `gateway.pid` record's identifying fields, as far as this server needs them. */
export function gatewayRecord(text: string): { pid: number; startTime: number | null } | null {
  try {
    const record = JSON.parse(text) as Obj;
    const pid = num(record.pid);
    if (pid === null || pid <= 0) return null;
    return { pid, startTime: num(record.start_time) };
  } catch {
    return null;
  }
}

/**
 * A process's start-time fingerprint (field 22 of `/proc/<pid>/stat`, in clock
 * ticks since boot), or null where there is no `/proc`. Hermes records the same
 * number in `gateway.pid`, so the pair survives pid reuse.
 */
export async function processStartTime(pid: number): Promise<number | null> {
  const stat = await fs.readFile(`/proc/${pid}/stat`, "utf8").catch(() => null);
  if (stat === null) return null;
  // The comm field is parenthesized and may hold spaces, so the fields count from after it: field 3 (state) is index 0, field 22 (starttime) is index 19.
  const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
  const started = Number(fields[19]);
  return Number.isInteger(started) ? started : null;
}

/**
 * The pid of the gateway that owns `home`, when one is running. Hermes's own
 * `hermes gateway` (the dotfiles' systemd service, the desktop app, a TUI)
 * holds the home's `gateway.lock` for as long as it lives, and the stdio
 * session server awui starts refuses to run beside it — so this is what lets
 * discovery say why a Hermes chat will not start, instead of leaving "exited
 * (code 1)" to speak for itself.
 */
export async function gatewayOwner(home: string): Promise<number | null> {
  const text = await fs.readFile(path.join(home, "gateway.pid"), "utf8").catch(() => null);
  const record = text === null ? null : gatewayRecord(text);
  if (!record) return null;
  try {
    process.kill(record.pid, 0);
  } catch (error) {
    // EPERM is a live process this user does not own; anything else means the pid is gone.
    if ((error as NodeJS.ErrnoException).code !== "EPERM") return null;
  }
  const started = await processStartTime(record.pid);
  // A recycled pid is not the gateway: the recorded start time must still match, where both are known.
  if (record.startTime !== null && started !== null && record.startTime !== started) return null;
  return record.pid;
}

/**
 * The launch command the launcher publishes for itself: `--print-runtime-command`
 * prints a JSON argv that starts a module in the install. The installer's launcher is
 * a shell script with an inline Python bootstrap, so its interpreter sits past `-c` and
 * its `exec` is not the last line — neither shape above can read that. Null for a
 * launcher that does not answer (an old build, or a console script).
 */
async function printedRuntime(bin: string): Promise<GatewayRuntime | null> {
  try {
    const { stdout } = await run(bin, ["--print-runtime-command", "--module", "tui_gateway.entry"], { timeout: 15_000 });
    const parsed: unknown = JSON.parse(stdout);
    if (!Array.isArray(parsed) || parsed.length === 0 || !parsed.every((arg) => typeof arg === "string")) return null;
    const [command, ...args] = parsed as string[];
    return command ? { python: command, argv: [command, ...args], env: { ...process.env }, source: "launcher" } : null;
  } catch {
    return null;
  }
}

async function launcherRuntime(cliCommand: string): Promise<GatewayRuntime> {
  const fallback: GatewayRuntime = { python: process.platform === "win32" ? "python" : "python3", env: { ...process.env }, source: "PATH" };
  // The launcher is read as a POSIX shell script (shebang, inline Python,
  // trailing `exec`); there is no such shape to parse on Windows, so the
  // runtime is whatever Python the launcher itself answers with, else PATH's.
  if (process.platform === "win32") {
    const explicit = process.env.HERMES_PYTHON?.trim();
    if (explicit) return { python: explicit, env: { ...process.env }, source: "HERMES_PYTHON" };
    return (await printedRuntime(cliCommand)) ?? fallback;
  }
  try {
    const { stdout } = await run("sh", ["-c", `command -v -- "$1"`, "sh", cliCommand], { timeout: 5_000 });
    const bin = stdout.trim().split("\n")[0];
    if (!bin) return fallback;
    // HERMES_PYTHON wins while that interpreter can import the gateway. The installer
    // exports its bare tool Python, which only finds tui_gateway through the launcher's
    // `-I -c` bootstrap, so there the launcher names the command instead.
    const explicit = process.env.HERMES_PYTHON?.trim();
    if (explicit) {
      const env = { ...process.env };
      const imports = await run(explicit, ["-c", "import tui_gateway.entry"], { env, timeout: 15_000 }).then(
        () => true,
        () => false,
      );
      if (imports) return { python: explicit, env, source: "HERMES_PYTHON" };
      return (await printedRuntime(bin)) ?? { python: explicit, env, source: "HERMES_PYTHON" };
    }
    const text = await fs.readFile(bin, "utf8");
    const python = scriptPython(text);
    if (python) return { python, env: { ...process.env }, source: "launcher" };
    const lines = text.trimEnd().split("\n");
    const shell = /^#!\s*(\S+)/.exec(lines[0] ?? "")?.[1];
    const last = lines[lines.length - 1] ?? "";
    if (!shell || !/^exec\s/.test(last.trim())) return (await printedRuntime(bin)) ?? fallback;
    const prelude = lines.slice(1, -1).join("\n");
    const { stdout: dump } = await run(shell, ["-c", `${prelude}\nenv -0`], { env: process.env, timeout: 5_000, maxBuffer: 4 * 1024 * 1024 });
    const env: NodeJS.ProcessEnv = {};
    for (const entry of dump.split("\0")) {
      const eq = entry.indexOf("=");
      if (eq > 0) env[entry.slice(0, eq)] = entry.slice(eq + 1);
    }
    const exported = env.HERMES_PYTHON?.trim();
    if (exported) return { python: exported, env, source: "launcher" };
    return (await printedRuntime(bin)) ?? fallback;
  } catch {
    return fallback;
  }
}

/** Every gateway connection this process holds — a child of ours or an attachment — closed on shutdown. */
const liveLinks = new Set<GatewayLink>();
function track<L extends GatewayLink>(link: L): L {
  liveLinks.add(link);
  link.onExit(() => liveLinks.delete(link));
  return link;
}
/** Test seam: how many gateway connections are alive. */
export function liveHermesLinks(): number {
  return liveLinks.size;
}

/** JSON-RPC over one child's stdio: requests we send, events and server requests we receive. */
class HermesRpc implements GatewayLink {
  readonly child: ChildProcessWithoutNullStreams;
  /** A child of our own: the session lives and dies with it. */
  readonly attached = false;
  private readonly calls = new PendingRequests<string>(hermesCodec(), (frame) => this.child.stdin.write(`${JSON.stringify(frame)}\n`));
  private readyResolve!: () => void;
  private readyReject!: (error: Error) => void;
  readonly ready: Promise<void>;
  exited = false;
  private readonly stderr: StderrTail;
  private exitListeners = new Set<(message: string) => void>();

  constructor(
    command: string,
    args: string[],
    env: NodeJS.ProcessEnv,
    cwd: string,
    private readonly onEvent: (params: Obj) => void,
    private readonly onRequest: (frame: GatewayFrame) => void,
  ) {
    this.child = spawnOwnedHarness(command, args, { cwd, env, stdio: ["pipe", "pipe", "pipe"] });
    this.stderr = new StderrTail(this.child);
    this.ready = new Promise((resolve, reject) => {
      this.readyResolve = resolve;
      this.readyReject = reject;
    });
    // `detail`, then Hermes's own last words on stderr: it exits 1 with the reason
    // there (a refusal, a traceback) and nothing but protocol on stdout, so without
    // this every failed start reads as a bare exit code.
    const why = (detail: string) => {
      const reason = this.stderr.reason();
      return reason ? `${detail}: ${reason}` : detail;
    };
    const readyTimer = setTimeout(() => this.readyReject(new Error(why("hermes gateway did not become ready"))), READY_TIMEOUT_MS);
    void this.ready.then(() => clearTimeout(readyTimer), () => clearTimeout(readyTimer));

    const lines = readline.createInterface({ input: this.child.stdout, crlfDelay: Infinity });
    lines.on("line", (line) => {
      if (!line.trim()) return;
      let frame: GatewayFrame;
      try {
        frame = JSON.parse(line) as GatewayFrame;
      } catch {
        return;
      }
      if (frame.method === "event") {
        if (isObj(frame.params) && frame.params.type === "gateway.ready") {
          this.readyResolve();
          return;
        }
        if (isObj(frame.params)) this.onEvent(frame.params);
        return;
      }
      if (this.calls.accept(frame)) return;
      // No pending request matches: a server→client request (approval, clarify, …).
      if (frame.method && frame.id !== undefined) this.onRequest(frame);
    });
    this.child.stdin.on("error", () => undefined);
    const failed = (detail: string) => {
      if (this.exited) return;
      this.exited = true;
      const message = why(detail);
      this.readyReject(new Error(message));
      this.calls.failAll(message);
      for (const listener of this.exitListeners) listener(message);
    };
    this.child.once("error", (error) => failed(`could not start hermes (${error.message})`));
    this.child.once("exit", (code, signal) => failed(`hermes exited (${signal ?? `code ${code}`})`));
  }

  onExit(listener: (message: string) => void): void {
    this.exitListeners.add(listener);
  }

  request<T = unknown>(method: string, params: Obj = {}): Promise<T> {
    if (this.exited) return Promise.reject(new Error("hermes is not running"));
    return this.calls.send<T>({ method, params }, `hermes did not answer ${method}`);
  }

  /** Answer a server→client request (its id is the `srq-…` frame id). */
  respond(id: string | number, result: unknown): void {
    if (this.exited) return;
    this.child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, result })}\n`);
  }

  async kill(): Promise<void> {
    if (this.exited) return;
    await terminateChild(this.child);
  }
}

/** One stored session row, as `projects.tree` reports it. */
interface StoredRow {
  id: string;
  title: string;
  cwd: string;
  lastActive: number | null;
  messageCount: number | null;
}

function toSummary(row: StoredRow): NativeSessionSummary {
  return {
    nativeId: row.id,
    title: row.title || "Untitled",
    updatedAt: row.lastActive === null ? null : new Date(row.lastActive * 1000),
    ...(row.messageCount !== null ? { messageCount: row.messageCount } : {}),
  };
}

function usageOf(raw: unknown): StepUsage | null {
  if (!isObj(raw)) return null;
  return {
    input: num(raw.input) ?? 0,
    output: num(raw.output) ?? 0,
    cacheRead: num(raw.cache_read) ?? 0,
    cacheWrite: num(raw.cache_write) ?? 0,
  };
}

/**
 * Hermes wraps web, browser, and MCP tool results in an `<untrusted_tool_result>` block for the
 * model: a note saying the content is data, not instructions. A chat's output panel shows a tool
 * result as data already, so the note is noise there; only a complete block (the note and its
 * matching close) is removed, and Hermes's neutralized `untrusted-tool-result` tokens stay as they
 * are. A replay can wrap an already wrapped row, so the pair is removed until none is left.
 */
export function unwrapUntrustedToolResult(text: string): string {
  const block = /<untrusted_tool_result(?:\s+source="[^"]*")?>\n[^\n]*\n\n([\s\S]*?)\n<\/untrusted_tool_result>/g;
  let out = text;
  for (let i = 0; i < 4; i++) {
    const next = out.replace(block, "$1");
    if (next === out) break;
    out = next;
  }
  return out;
}

/**
 * A structured result the gateway serialized as a JSON string (its `bounded_result`):
 * a terminal's `{output, exit_code}` or a read's `{content}`. Only an object that
 * names one of those fields is read as one, so a tool that answers with arbitrary
 * JSON keeps its own text.
 */
function resultEnvelope(text: string): Obj | undefined {
  const t = text.trimStart();
  if (!t.startsWith("{")) return undefined;
  let parsed: unknown;
  try {
    parsed = JSON.parse(t);
  } catch {
    return undefined;
  }
  if (!isObj(parsed)) return undefined;
  // Skill and arbitrary plugin results carry their outcome beside their content.
  // Keep that declaration independent from terminal/read output unwrapping.
  return parsed;
}

/** Tool output as hermes stores it: a string, a `{content: […]}` block list, or JSON. */
function toolOutput(result: unknown): string {
  if (typeof result === "string") {
    // A JSON envelope is the result's wrapper, not its output: a terminal's yield rides in
    // `output` and a read's file in `content`, so read the field instead of the one-line JSON.
    const envelope = resultEnvelope(result);
    if (envelope !== undefined) return toolOutput(envelope);
    return unwrapUntrustedToolResult(result);
  }
  if (Array.isArray(result)) return unwrapUntrustedToolResult(result.map((part) => (isObj(part) ? str(part.text) : String(part))).join("\n"));
  if (isObj(result)) {
    const content = result.content;
    if (Array.isArray(content)) return unwrapUntrustedToolResult(content.map((part) => (isObj(part) ? str(part.text) : String(part))).join("\n"));
    if (typeof content === "string") return unwrapUntrustedToolResult(content);
    // `terminal` and `process_manage` put the command's output beside its exit code, and an
    // empty output with an error says why in the error.
    const output = result.output ?? result.text_summary;
    if (typeof output === "string") return unwrapUntrustedToolResult(output || str(result.error));
    return unwrapUntrustedToolResult(JSON.stringify(result, null, 2));
  }
  if (result !== undefined && result !== null) return unwrapUntrustedToolResult(String(result));
  return "";
}

/**
 * The user rows Hermes writes itself: a finished background process, a delegation's results, a turn it
 * picked up again. They read as notices, and are never counted as something the person typed.
 */
const MACHINE_KINDS = new Set(["process_complete", "async_delegation_complete", "internal_notification", "auto_continue", "model_switch"]);

/** One finished process in the message Hermes writes for the agent (agent/completion_notices/rendering.py); a batch holds several. */
const PROCESS_END = /\[IMPORTANT: Background process (proc_\w+) (.+?) \(exit code ([^),]*)[^)]*\)\.\n(?:(?!Command: ).*\n)*Command: ([\s\S]*?)\nOutput:\n([\s\S]*?)\](?=\s*(?:$|\n\n\[(?:IMPORTANT|INTERNAL NOTIFICATION)))/g;

/** The background processes a `process_complete` message says have ended. */
export function processEnds(text: string): BackgroundJob[] {
  return [...text.matchAll(PROCESS_END)].map(([, id = "", how = "", exit = "", command = "", output = ""]) =>
    endedJob(id, how.startsWith("terminated") ? "stopped" : how.startsWith("marked lost") ? "failed" : "completed", { label: command, exitCode: /^-?\d+$/.test(exit) ? Number(exit) : undefined, output }));
}

/** A `terminal` result that left its command running: the id Hermes will report its end by, which its words leave out. */
function startedProcess(name: string, value: unknown): { session_id: string } | undefined {
  const result = typeof value === "string" ? resultEnvelope(value) : isObj(value) ? value : undefined;
  if (name !== "terminal" || !result || !str(result.session_id).startsWith("proc_")) return undefined;
  return result.output === "Background process started" || result.status === "yielded_to_background" ? { session_id: str(result.session_id) } : undefined;
}

/** Hermes's own desktop asks this often while a process runs. */
const PROCESS_POLL_MS = 5_000;

/** How the processes in `watched` stand in a `process.list` answer: the ones that ended, or that Hermes no longer knows. */
export function endedProcesses(processes: unknown[], watched: Iterable<string>): BackgroundJob[] {
  return [...watched].flatMap((id) => {
    const row = processes.filter(isObj).find((one) => one.session_id === id);
    if (row && row.status !== "exited") return [];
    const killed = !row || row.completion_reason === "killed";
    return [endedJob(id, killed ? "stopped" : "completed", { label: str(row?.command), exitCode: row?.exit_code, output: str(row?.output_tail) || str(row?.output_preview) })];
  });
}

/** Whether a transcript row is a prompt the page shows as the person's own. */
const isPrompt = (row: Obj): boolean => row.role === "user" && str(row.text) !== "" && !MACHINE_KINDS.has(str(row.display_kind));

/**
 * A prompt as the page was given it. A compaction writes the rows it keeps again under new ids, and the
 * time is what stays.
 */
interface ShownPrompt {
  rowId: number | null;
  at: number | null;
}

const shownPrompts = (messages: unknown[]): ShownPrompt[] =>
  messages.filter((row): row is Obj => isObj(row) && isPrompt(row)).map((row) => ({ rowId: num(row.row_id), at: num(row.timestamp) }));

/**
 * The gateway's row for the prompt this chat shows as `turn`. `shown` holds the prompts the page was
 * opened with: the gateway's own list can start elsewhere (what a compaction folded away, or a long
 * chat's oldest rows), so counting from its start would cut the wrong conversation.
 */
export function promptRow(users: Obj[], shown: ShownPrompt[], turn: number): Obj | undefined {
  const last = shown.at(-1);
  // A gateway that names no rows can only be counted.
  if (!last || users.every((row) => num(row.row_id) === null)) return users[turn - 1];
  const from = shown[turn - 1] ?? last;
  const past = Math.max(0, turn - shown.length);
  let found = users.findIndex((row) => from.rowId !== null && num(row.row_id) === from.rowId);
  if (found < 0 && from.at !== null) {
    const same = users.flatMap((row, index) => (num(row.timestamp) === from.at ? [index] : []));
    if (same.length === 1) found = same[0] as number;
  }
  return found < 0 ? undefined : users[found + past];
}

/**
 * One stored row as the shared transcript reconstruction (`historyToItems`)
 * expects: user/assistant rows become messages, a tool row becomes a tool call
 * plus its result. Hermes's other roles are not displayable and stay dropped.
 */
function rowToMessages(row: Obj): unknown[] {
  const at = atMs(row.timestamp);
  const stamp = at === undefined ? {} : { timestamp: at };
  switch (str(row.role)) {
    case "user": {
      const text = str(row.text);
      if (!text) return [];
      const ends = row.display_kind === "process_complete" ? processEnds(text) : [];
      // Only the first of a batch opens the run they started.
      if (ends.length > 0) return ends.map((job, n) => jobEndMessage(job, n === 0, stamp));
      return isPrompt(row) ? [{ role: "user", content: text, ...stamp }] : [{ role: "custom", customType: row.display_kind, content: text, display: true, ...stamp }];
    }
    case "system":
      return row.row_kind === "compaction" ? [{ role: "compactionSummary", ...stamp }] : [];
    case "assistant": {
      const text = str(row.text);
      const thinking = str(row.reasoning);
      if (!text && !thinking) return [];
      const content: unknown[] = [];
      if (thinking) content.push({ type: "thinking", thinking });
      if (text) content.push({ type: "text", text });
      return [{ role: "assistant", content, ...(text.startsWith(TOOL_RECORD_MARK) ? { model: "handoff" } : {}), ...stamp }];
    }
    case "tool": {
      const id = str(row.tool_call_id) || randomUUID();
      const name = str(row.name) || "tool";
      const result = toolOutput(row.content ?? row.result);
      const envelope = typeof row.content === "string" ? resultEnvelope(row.content) : isObj(row.content) ? row.content : undefined;
      const failed = envelope?.success === false || envelope?.is_error === true;
      const output = envelope?.success === false ? str(envelope.error) || result : result;
      const started = startedProcess(name, row.content ?? row.result);
      return [
        { role: "assistant", content: [{ type: "toolCall", id, name, arguments: row.args }], ...stamp },
        { role: "toolResult", toolCallId: id, content: [{ type: "text", text: output }], isError: failed, ...(started ? { details: started } : {}), ...stamp },
      ];
    }
    default:
      return [];
  }
}

/**
 * A stored assistant row's tool calls, decoded the way the gateway decodes them when it pairs a result
 * with its call: Hermes keeps `[{id, function: {name, arguments}}]` with the arguments as a JSON string.
 * The arguments are left out when the gateway would leave them out (python's `if args`: an empty object
 * or list is no arguments), so a tool item's wording cannot differ on that edge.
 */
function storedToolCalls(raw: unknown): Array<{ id: string; name: string; args: unknown }> {
  if (typeof raw !== "string" || !raw) return [];
  let list: unknown;
  try {
    list = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(list)) return [];
  const calls: Array<{ id: string; name: string; args: unknown }> = [];
  for (const call of list) {
    if (!isObj(call) || !isObj(call.function)) continue;
    const id = str(call.id);
    const name = str(call.function.name);
    if (!id || !name) continue;
    let args: unknown = {};
    try {
      args = JSON.parse(str(call.function.arguments) || "{}");
    } catch {
      args = {};
    }
    const shipped = isObj(args) ? Object.keys(args).length > 0 : Array.isArray(args) ? args.length > 0 : Boolean(args);
    calls.push({ id, name, args: shipped ? args : undefined });
  }
  return calls;
}

/** Stored transcript rows (role/text/reasoning/tool) as display items. */
function transcriptItems(messages: unknown[]): ChatItem[] {
  const rows: unknown[] = [];
  // A tool row's `context` names what it touched when its args say nothing.
  const contexts = new Map<string, string>();
  for (const raw of messages) {
    if (!isObj(raw)) continue;
    const converted = rowToMessages(raw);
    rows.push(...converted);
    const call = converted[1];
    if (str(raw.role) === "tool" && isObj(call) && str(raw.context)) contexts.set(`t:${str(call.toolCallId)}`, str(raw.context));
  }
  return historyToItems(rows).map((item) =>
    item.kind === "tool" && !item.summary && contexts.has(item.id) ? { ...item, summary: contexts.get(item.id) as string } : item,
  );
}

/** A dangerous-command approval the gateway is waiting on. */
interface PendingApproval {
  kind: "approval";
  requestId: string | number;
  choices: string[];
}
/** A clarify question set; answered once every question is resolved. */
interface PendingClarify {
  kind: "clarify";
  requestId: string | number;
  answers: Map<string, string | null>;
  open: Set<string>;
}
/** A one-string prompt (sudo, a skill secret, a vault unlock or code), answered `{ value }`. */
interface PendingValue {
  kind: "value";
  requestId: string | number;
}
/**
 * A model pick Hermes's selection guard refused until the person confirms it (the data-policy
 * warning: a `-contributor` tier trains on prompts). The refusal wrote nothing and came with a
 * token bound to the fence it was refused at; sending that token back commits the pick.
 */
interface PendingModel {
  kind: "model";
  sessionId: string;
  value: string;
  picked: string;
  token: string;
}
type PendingRequest = PendingApproval | PendingClarify | PendingValue | PendingModel;

/**
 * Whether a one-string prompt names this chat's session: its own runtime id, or
 * no session at all (some frames omit it). A foreign id is never this chat's to
 * answer with a password, and while this chat has no id yet every named session
 * is foreign.
 */
export function promptNamesThisChat(runtimeId: string | null, sessionId: string): boolean {
  return !sessionId || (runtimeId !== null && sessionId === runtimeId);
}

class HermesLiveChat implements LiveChat {
  /** Buffered until the first subscriber, so events raised while starting survive. */
  private hub = new EventHub();
  private rpc: GatewayLink | null = null;
  private runtimeId: string | null = null;
  private storedId: string | null = null;
  /** The prompts the page was opened with, which its turn numbers count from. */
  private shown: ShownPrompt[] = [];
  private sessionTitle: string | null = null;
  private info: Obj = {};
  private usage: Obj = {};
  /** The context gauge, from whichever usage payload last named one (session.usage, session.info, message.complete). */
  private context: ContextUsage | null = null;
  private todos: TodoItem[] = [];
  private models: ModelInfo[] | null = null;
  /** The catalog key a config.set asked for. A proxied pick can read back as the proxy ("litellm/x"),
      outside the catalog; the picker keeps naming what was picked until the catalog resolves it. */
  private pickedKey: string | null = null;
  private turns = 0;
  private running = false;
  /** An ordinary prompt is submitted and its turn has not started: the next start is its own, not a queued follow-up's. */
  private ownStart = false;
  private disposed = false;
  /** The background processes this chat started that have not ended, by Hermes's id. */
  private readonly processes = new Set<string>();
  private processTimer: NodeJS.Timeout | undefined;
  /**
   * What waits behind the running turn: a follow-up Hermes runs as the next turn. A steer is not
   * listed: it shows at once as the person's own row, because Hermes gives no event for the tool
   * boundary where it reads the text, so a "waiting" list could only clear when the turn ends and
   * would still claim a message waits after the model has read it. Hermes keeps the real queue and
   * nothing here can take the text back (`supportsQueueEdit` stays false).
   */
  private queue: QueueState = { steering: [], followUp: [] };
  /**
   * Each queued follow-up's picture count, parallel to `queue.followUp`: the list shows only the text,
   * and the row opens with the pictures that prompt carried.
   */
  private followUpImages: number[] = [];
  private pending = new Map<string, PendingRequest>();
  /** The number of model confirmations raised, for a card id no other request can take. */
  private modelConfirms = 0;

  constructor(
    private readonly adapter: HermesAdapter,
    private readonly cwd: string,
  ) {}

  get nativeId(): string | null {
    return this.storedId;
  }

  get title(): string | null {
    return this.sessionTitle;
  }

  subscribe(listener: HarnessEventListener): () => void {
    return this.hub.subscribe(listener);
  }

  /** Hermes reports a process's end by telling its agent, which it does not do in a chat that was stopped: ask while one runs. */
  private watchProcess(id: string): void {
    this.processes.add(id);
    this.processTimer ??= setInterval(() => void this.pollProcesses(), PROCESS_POLL_MS).unref();
  }

  private async pollProcesses(): Promise<void> {
    if (this.processes.size > 0 && !this.disposed) {
      // One started while Hermes answers is not in the answer.
      const watched = [...this.processes];
      const answer = await this.rpc?.request<Obj>("process.list", { session_id: this.runtimeId }).catch(() => null);
      const jobs = answer && Array.isArray(answer.processes) ? endedProcesses(answer.processes, watched).filter((job) => this.processes.has(job.id)) : [];
      for (const job of jobs) this.processes.delete(job.id);
      if (jobs.length > 0) this.emit({ type: "job_reports", jobs });
    }
    if (this.processes.size > 0 && !this.disposed) return;
    clearInterval(this.processTimer);
    this.processTimer = undefined;
  }

  private emit(event: HarnessEvent): void {
    if (this.disposed) return;
    this.hub.emit(event);
  }

  /** The queue as the chat's snapshot reads it: a copy, so no client can write into the live lists. */
  private emitQueue(): void {
    this.emit({ type: "queue", queue: { steering: [...this.queue.steering], followUp: [...this.queue.followUp] } });
  }

  /**
   * A follow-up the harness took is the next turn's prompt: its user row opens that turn, not the
   * one running now. Its turn starting is the signal, and the oldest queued text is the one that
   * starts first (Hermes runs its queue in order).
   */
  private startFollowUp(): void {
    const text = this.queue.followUp.shift();
    if (text === undefined) return;
    // The pictures the prompt carried, as a prompt echoed at submit time used to say them.
    const imageCount = this.followUpImages.shift() ?? 0;
    this.emit({ type: "user_message", text, ...(imageCount > 0 ? { imageCount } : {}) });
    this.emitQueue();
  }

  private get live(): GatewayLink {
    if (!this.rpc || this.rpc.exited) throw new Error("hermes is not running for this chat");
    return this.rpc;
  }

  async start(resumeNativeId: string | null, seed?: HermesSeedMessage[]): Promise<void> {
    const rpc = await this.adapter.openChatLink(this.cwd, (params) => this.onEvent(params), (frame) => this.onRequest(frame));
    this.rpc = rpc;
    rpc.onExit((message) => {
      if (!this.disposed) this.emit({ type: "fatal", message });
    });
    await rpc.ready;
    // An attached client must say it can answer approvals and questions, or the gateway
    // parks them for some later client instead of asking this one.
    await rpc.request("client.capabilities", { server_requests: true });
    let result: Obj;
    try {
      result = resumeNativeId
        ? // The attached shim asks for display rows itself; a stdio gateway refuses keys it does not declare.
          await rpc.request<Obj>("session.resume", { session_id: resumeNativeId, source: "webui" })
        : await rpc.request<Obj>("session.create", { cwd: this.cwd, source: "webui", ...(seed && seed.length > 0 ? { messages: seed } : {}) });
    } catch (error) {
      // Older awui chats are stored as source `webui`. The gateway lists them and then
      // refuses to mount that source (`not_found`); a bare code is not a reason.
      if (error instanceof HermesRpcError && error.message === "not_found") {
        throw new Error("Hermes refused to reopen this session (not_found). The gateway will not mount chats an older awui saved (source webui). Open it from the Hermes TUI, or start a new chat.");
      }
      throw error;
    }
    // 0.22.2 names no stored id on a lazy resume (only `resumed`) until a turn builds the agent.
    if (resumeNativeId) {
      this.storedId = resumeNativeId;
      this.shown = this.adapter.shownIn(resumeNativeId);
    }
    this.applySnapshot(result);
    await this.requestLiveReasoning(rpc);
  }

  /**
   * Ask the owner to stream this session's reasoning, as the CLI and the ACP editor do.
   *
   * The gateway publishes `reasoning.delta` only when the session's `show_reasoning` flag
   * is on, and a session starts with it off: a reasoning sink changes what the provider
   * is asked for, so a viewer has to ask. `config.set` of that key is the session's own
   * flag, not a write to config.yaml. The stdio child already defaults the flag on and
   * does not have this key. A refusal leaves the chat up, just without the live stream.
   */
  private async requestLiveReasoning(rpc: GatewayLink): Promise<void> {
    if (!rpc.attached || !this.runtimeId) return;
    await rpc.request("config.set", { session_id: this.runtimeId, key: "show_reasoning", value: "1" }).catch(() => undefined);
  }

  private applySnapshot(result: Obj): void {
    this.runtimeId = str(result.session_id) || this.runtimeId;
    this.storedId = str(result.stored_session_id) || str(isObj(result.info) ? result.info.stored_session_id : "") || this.storedId;
    this.applyInfo(isObj(result.info) ? result.info : {});
    if (isObj(result.todo_state)) this.todos = toTodos(result.todo_state.todos);
    if (this.storedId) this.emit({ type: "session", nativeId: this.storedId });
  }

  /**
   * Hermes's context gauge, from any usage payload that names one. The gateway puts the
   * same `tui_usage` projection on `session.usage`, on `session.info`, and on the turn's
   * `message.complete` (`gateway/session_usage.py`), and the turn-ending one arrives after
   * the settle this adapter reports — so reading only `session.info` left the ring a turn
   * behind, or hidden for the whole first turn.
   */
  private noteContext(usage: unknown): void {
    if (!isObj(usage)) return;
    const used = num(usage.context_used);
    const max = num(usage.context_max);
    if (used === null || max === null || max <= 0) return;
    this.context = { tokens: used, window: max, percent: num(usage.context_percent) ?? Math.min(100, (used / max) * 100) };
    // A model switch and a turn's end both send this on their own, after the call they belong to was answered.
    this.emit({ type: "context_changed" });
  }

  private applyInfo(info: Obj): void {
    this.info = { ...this.info, ...info };
    const title = str(info.title);
    if (title && title !== this.sessionTitle) {
      this.sessionTitle = title;
      this.emit({ type: "title", title });
    }
    if (isObj(info.usage)) {
      this.usage = info.usage;
      this.noteContext(info.usage);
    }
    const model = str(info.model);
    const provider = str(info.provider);
    if (model || provider) {
      const qualified = this.modelKey();
      this.emit({
        type: "config",
        config: {
          ...(qualified ? { model: qualified } : {}),
          ...(str(info.reasoning_effort) ? { thinkingLevel: str(info.reasoning_effort), thinkingSent: sentEffort(info) } : {}),
        },
      });
      // The key needs the catalog to tell a real pick from a stranded name; once it is read, say it again.
      if (!this.models) void this.modelList().then(() => this.emit({ type: "config", config: { model: this.modelKey() || null } }), () => undefined);
    }
    // Only a payload that names `running` says anything about it. The canonical gateway's own
    // session.info (gateway/session_local.py::local_session_info: the auto-title republish and the
    // turn's agent inventory, both mid-turn) carries no `running` field at all, and reading that as
    // false settled every turn before its first tool ran: the chat said Idle while Hermes worked.
    // Hermes Desktop reads the field the same way (use-message-stream/gateway-event/session-info.ts).
    if (typeof info.running !== "boolean") return;
    const wasRunning = this.running;
    this.running = info.running;
    if (this.running && !wasRunning) this.emit({ type: "busy" });
    // A turn that ends without `message.complete` (reclaimed session, crash) still settles the UI.
    if (!this.running && wasRunning) {
      this.ownStart = false;
      this.statusLine("");
      this.emit({ type: "settled" });
    }
  }

  private statusText: string | null = null;

  /**
   * Hermes's live status line: each `thinking.delta` replaces it and "" clears
   * it. Its spinner frames ("(´･_･`) musing...": a face and one verb) say only
   * that the model is thinking, which the turn's own spinner already shows, so
   * they are dropped, as Pi and omp show nothing of the kind; anything else (a
   * provider wait, a retry) is a status chip until the turn ends.
   */
  private statusLine(text: string): void {
    const line = text.trim();
    const spinner = /^[^A-Za-z]+?\s+\p{L}+(?:\.\.\.|…)$/u.test(line);
    const next = line && !spinner ? line : null;
    if (next === this.statusText) return;
    this.statusText = next;
    this.emit({ type: "extension_status", key: "hermes:status", text: next });
  }

  /**
   * Lifetime metered totals from per-turn message.complete usage. Snapshots
   * repeat the just-finished turn (or omit cache_read on some proxies), so
   * they cannot reconstruct lifetime counters; summing the per-turn deltas —
   * the same shape state.db accumulates — can. getUsage prefers these once
   * any turn has landed.
   */
  private metered: StepUsage | null = null;

  private accumulateUsage(step: StepUsage): void {
    const m = this.metered ?? { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 };
    m.input += step.input;
    m.output += step.output;
    m.cacheRead += step.cacheRead;
    m.cacheWrite += step.cacheWrite;
    this.metered = m;
  }

  // ---- gateway events ---------------------------------------------------------

  private onEvent(params: Obj): void {
    const type = str(params.type);
    const p = isObj(params.payload) ? params.payload : {};
    switch (type) {
      case "message.start":
        // The turn is live from here whatever session.info says later; its running=false at the end is then
        // the same settle message.complete already made, not a second one.
        this.running = true;
        // A follow-up runs as its own turn: its user row belongs here, before this turn's answer.
        if (!this.ownStart) this.startFollowUp();
        this.ownStart = false;
        this.emit({ type: "busy" });
        // A background command that ended: Hermes tells the agent, which answers in a turn of its own.
        if (p.display_kind === "process_complete") processEnds(str(p.text)).forEach((job, n) => {
          this.processes.delete(job.id);
          for (const event of jobEndEvents(job, n === 0)) this.emit(event);
        });
        this.emit({ type: "assistant_start", ...(str(this.info.model) ? { model: str(this.info.model) } : {}) });
        break;
      case "message.delta": {
        const text = str(p.text);
        if (text) this.emit({ type: "assistant_delta", field: "text", delta: text });
        break;
      }
      case "reasoning.delta": {
        const text = str(p.text);
        if (text) this.emit({ type: "assistant_delta", field: "thinking", delta: text });
        break;
      }
      case "thinking.delta":
        // Not reasoning: the gateway's live status line (spinner, wait notices).
        this.statusLine(str(p.text));
        break;
      // MoA (Hermes's Mixture of Agents): each reference model's advice is the turn's reasoning,
      // so it opens as its own fold with the model's label. The fan-out and the hand to the
      // aggregator read on the status line, as Hermes's own status bar shows them.
      case "moa.reference": {
        const text = str(p.text).trim();
        const label = str(p.label) || "reference";
        const index = num(p.index);
        const count = num(p.count);
        if (text) {
          this.emit({
            type: "notice",
            level: "info",
            title: `MoA · ${label}${index !== null && count !== null ? ` (${index}/${count})` : ""}`,
            text: `MoA reference advice from ${label}`,
            detail: boundText(text).text,
            detailFormat: "markdown",
          });
        }
        break;
      }
      case "moa.progress": {
        const done = num(p.refs_done);
        const total = num(p.refs_total);
        if (done !== null && total !== null) this.statusLine(`MoA · ${done}/${total} references done`);
        break;
      }
      case "moa.phase":
      case "moa.aggregating": {
        const aggregator = str(p.aggregator);
        this.statusLine(aggregator ? `MoA · aggregating with ${aggregator}` : "MoA · aggregating");
        break;
      }
      case "message.interim": {
        // An interim carries the same display text, reasoning block and all.
        const text = splitReasoningBlock(str(p.text)).text;
        if (text && p.already_streamed !== true) this.emit({ type: "assistant_delta", field: "text", delta: text });
        break;
      }
      case "message.complete": {
        this.turns += 1;
        const status = str(p.status);
        const error = status === "error" ? str(p.error) || str(p.failure_reason) || "The run failed" : undefined;
        const step = usageOf(p.usage);
        if (step) this.accumulateUsage(step);
        this.noteContext(p.usage);
        // The gateway may have written the thought into the text itself (see splitReasoningBlock):
        // it belongs on the item's thinking, where this UI renders it as its own row.
        const answer = splitReasoningBlock(str(p.text), str(p.reasoning));
        this.emit({
          type: "assistant_end",
          text: answer.text,
          thinking: answer.thinking,
          ...(error ? { error } : {}),
          ...(step ? { usage: step } : {}),
        });
        this.running = false;
        this.ownStart = false;
        this.statusLine("");
        this.emit({ type: "settled" });
        break;
      }
      case "tool.generating": {
        // The model is still writing a call's arguments (a long patch can take a while, and nothing
        // else arrives meanwhile). It names the tool and nothing more — no id, no args — so, as in
        // Hermes Desktop, it is a status, not a row: a row made from it could never be matched to
        // the tool.start that follows. That start clears it.
        const name = str(p.name);
        if (name) this.statusLine(`Writing a ${name} call`);
        break;
      }
      case "tool.start": {
        if (this.statusText?.startsWith("Writing a ")) this.statusLine("");
        const args = p.args ?? p.args_text ?? {};
        this.emit({ type: "tool_start", toolCallId: str(p.tool_id) || randomUUID(), name: str(p.name) || "tool", args });
        break;
      }
      case "tool.complete": {
        const output = toolOutput(p.result_text ?? p.result ?? p.summary);
        // Hermes' gateway answers with text only; a JSON result may still carry a unified diff.
        const diff = resultDiff(undefined, output);
        const started = startedProcess(str(p.name), p.result ?? p.result_text);
        if (started) this.watchProcess(started.session_id);
        this.emit({
          type: "tool_end",
          toolCallId: str(p.tool_id) || randomUUID(),
          output,
          ...(started ? { details: started } : {}),
          isError: p.is_error === true || (isObj(p.result) && p.result.is_error === true),
          ...(str(p.name) === "clarify" ? { toolKind: "ask" } : {}),
          ...(diff ? { facts: { diff } } : {}),
        });
        break;
      }
      case "todo.updated":
        this.todos = toTodos(p.todos);
        // The list the agent just wrote is the chat's list: the status stack need not ask again.
        if (this.todos.length > 0) this.emit({ type: "todos", todos: this.todos });
        break;
      case "session.info":
        this.applyInfo(p);
        break;
      case "session.usage":
        if (isObj(p.usage)) {
          this.usage = p.usage;
          this.noteContext(p.usage);
        }
        break;
      case "session.title": {
        const title = str(p.title);
        if (title && title !== this.sessionTitle) {
          this.sessionTitle = title;
          this.emit({ type: "title", title });
        }
        break;
      }
      case "status.update": {
        const kind = str(p.kind);
        if (kind === "compacting" || kind === "compressing") this.emit({ type: "compacting", active: true });
        else if (kind === "compacted" || kind === "ready") this.emit({ type: "compacting", active: false });
        else if (kind === "status" && str(p.text)) this.emit({ type: "notice", level: "info", text: str(p.text) });
        break;
      }
      case "error":
        if (str(p.message)) this.emit({ type: "notice", level: "error", text: str(p.message) });
        break;
      case "notice":
        if (str(p.message)) this.emit({ type: "notice", level: "info", text: str(p.message) });
        break;
      case "notification.show":
        if (str(p.text)) this.emit({ type: "notice", level: p.level === "error" ? "error" : p.level === "warn" ? "warning" : "info", text: str(p.text) });
        break;
      case "approval.cancelled": {
        for (const id of Array.isArray(p.request_ids) ? p.request_ids.map(String) : []) {
          const request = this.pending.get(id);
          if (request) {
            this.pending.delete(id);
            this.emit({ type: "request_cancelled", requestId: id, outcome: str(p.reason) || "cancelled" });
          }
        }
        break;
      }
      case "request.cancel": {
        const id = str(p.id);
        const group = this.pending.get(id);
        if (group?.kind === "clarify") {
          // The cards a clarify group raised are keyed `${id}:${qid}`; clear them all.
          this.pending.delete(id);
          for (const qid of group.open) this.emit({ type: "request_cancelled", requestId: `${id}:${qid}`, outcome: str(p.reason) || "cancelled" });
          break;
        }
        if (this.pending.delete(id)) this.emit({ type: "request_cancelled", requestId: id, outcome: str(p.reason) || "cancelled" });
        break;
      }
      case "session.reclaimed":
        this.emit({ type: "notice", level: "warning", text: `Hermes reclaimed this session (${str(p.reason) || "idle"})` });
        break;
      default:
        break;
    }
  }

  // ---- server→client requests -------------------------------------------------

  private onRequest(frame: GatewayFrame): void {
    const id = frame.id as string | number;
    const params = isObj(frame.params) ? frame.params : {};
    switch (frame.method) {
      case "approval": {
        const requestId = str(params.request_id) || String(id);
        const choices = (Array.isArray(params.choices) ? params.choices : ["once", "deny"]).map(String);
        this.pending.set(requestId, { kind: "approval", requestId: id, choices });
        const command = str(params.command);
        const description = str(params.description);
        this.emit({
          type: "request",
          request: {
            id: requestId,
            kind: "select",
            title: `Approve ${str(params.tool_name) || "a command"}?`,
            ...(description || command ? { message: [description, command].filter(Boolean).join("\n\n") } : {}),
            options: choices,
            createdAt: Date.now(),
          },
        });
        break;
      }
      case "clarify": {
        const questions = Array.isArray(params.questions) ? params.questions.filter(isObj) : [];
        const group: PendingClarify = { kind: "clarify", requestId: id, answers: new Map(), open: new Set() };
        for (const question of questions) {
          const qid = str(question.qid);
          if (!qid) continue;
          group.open.add(qid);
          const choices = Array.isArray(question.choices) ? question.choices.map(String) : [];
          this.emit({
            type: "request",
            request: {
              id: `${String(id)}:${qid}`,
              kind: choices.length > 0 ? "select" : "input",
              title: str(question.question) || "Hermes needs an answer",
              ...(choices.length > 0 ? { options: choices } : {}),
              createdAt: Date.now(),
            },
          });
        }
        this.pending.set(String(id), group);
        break;
      }
      default: {
        // A one-string prompt the card can serve: a sudo password, a skill's secret, or a
        // vault unlock/code. It is answered `{ value }`, and an empty value means skipped.
        if (frame.method === "sudo" || frame.method === "secret" || frame.method === "vault.unlock_prompt" || frame.method === "vault.code") {
          const sessionId = str(params.session_id);
          if (!promptNamesThisChat(this.runtimeId, sessionId)) {
            // A request about another session is never this chat's to answer with a password.
            this.live.respond(id, { value: "" });
            this.emit({ type: "notice", level: "warning", text: `Hermes asked for ${frame.method} on another session; the web UI declined` });
            break;
          }
          const requestId = String(id);
          this.pending.set(requestId, { kind: "value", requestId: id });
          const command = str(params.command);
          const envVar = str(params.env_var);
          const site = str(params.site);
          const title =
            frame.method === "sudo"
              ? "Sudo password"
              : frame.method === "secret"
                ? `Secret for ${envVar || "a skill"}`
                : frame.method === "vault.unlock_prompt"
                  ? `Unlock ${str(params.display_name) || "the vault"}`
                  : `One-time code${site ? ` for ${site}` : ""}`;
          const message =
            frame.method === "sudo"
              ? [command ? `Hermes wants to run:\n\n${command}` : "", "The password is sent once to Hermes and is not stored by awui."].filter(Boolean).join("\n\n")
              : frame.method === "secret"
                ? [str(params.prompt), `Hermes stores it as ${envVar || "a skill secret"}; awui does not keep it.`].filter(Boolean).join("\n\n")
                : frame.method === "vault.unlock_prompt"
                  ? "The password unlocks your password manager for this session only."
                  : str(params.hint) || "Read the code from your device. It is sent once to Hermes and is not stored by awui.";
          this.emit({
            type: "request",
            request: { id: requestId, kind: "input", title, message, secret: true, createdAt: Date.now() },
          });
          break;
        }
        // Previews, desktop bridges, … — this client declines.
        this.live.respond(id, { value: "" });
        this.emit({ type: "notice", level: "warning", text: `Hermes asked for ${frame.method}; the web UI declined` });
        break;
      }
    }
  }

  answer(requestId: string, answer: InteractionAnswer): boolean {
    const direct = this.pending.get(requestId);
    if (direct?.kind === "approval") {
      this.pending.delete(requestId);
      this.live.respond(direct.requestId, { choice: approvalChoice(answer, direct.choices) });
      return true;
    }
    if (direct?.kind === "value") {
      this.pending.delete(requestId);
      // Cancel (or any non-text answer) is the wire's own "skipped": an empty value.
      const value = answer.kind === "input" || answer.kind === "editor" ? answer.value : "";
      this.live.respond(direct.requestId, { value });
      return true;
    }
    if (direct?.kind === "model") {
      this.pending.delete(requestId);
      // Anything but Approve keeps the model the chat is on; the refusal wrote nothing to undo.
      if (answer.kind === "confirm" && answer.confirmed) void this.applyModelConfirmation(direct);
      return true;
    }
    const [frameId, qid] = requestId.split(":");
    const group = frameId ? this.pending.get(frameId) : undefined;
    if (group?.kind === "clarify" && qid) {
      group.answers.set(qid, answer.kind === "select" || answer.kind === "input" || answer.kind === "editor" ? answer.value : null);
      group.open.delete(qid);
      if (group.open.size === 0) {
        this.pending.delete(frameId as string);
        this.live.respond(group.requestId, { answers: Object.fromEntries(group.answers) });
      }
      return true;
    }
    return false;
  }

  // ---- LiveChat ---------------------------------------------------------------

  async history(): Promise<ChatItem[]> {
    const id = this.runtimeId;
    if (!id) return [];
    const result = await this.live.request<Obj>("session.history", { session_id: id });
    const messages = await this.adapter.fillOutputs(this.storedId ?? id, Array.isArray(result?.messages) ? result.messages : []);
    this.shown = shownPrompts(messages);
    return transcriptItems(messages);
  }

  async getConfig(): Promise<ChatConfig> {
    const models = await this.modelList();
    return {
      model: this.modelKey() || null,
      thinkingLevel: str(this.info.reasoning_effort) || null,
      models,
      thinkingLevels: REASONING_LEVELS,
      thinkingSent: sentEffort(this.info),
    };
  }

  /** The picker's key for the model this session is on (see hermesModelKey). */
  private modelKey(): string {
    const models = this.models ?? [];
    const key = hermesModelKey(str(this.info.model), str(this.info.provider), models, this.adapter.userDefinedProviders(this.cwd));
    // Hermes reports the proxy over the pick (a pick on "opencode-go/x" comes back "litellm/x"): when the
    // reconstructed key is not in the catalog, name the pick instead, as long as it still ends in the id.
    if (this.pickedKey && !models.some((m) => m.key === key)) {
      const id = this.pickedKey.split("/").pop() ?? "";
      const bare = key.split("/").pop() ?? "";
      if (id && bare === id) return this.pickedKey;
      this.pickedKey = null; // the session moved on
    }
    return key;
  }

  /** Asked of this chat's own gateway: a probe child would cost a second gateway start (~2 s). */
  private async modelList(): Promise<ModelInfo[]> {
    this.models ??= await this.adapter.listModels(this.cwd, false, (params) => this.live.request<Obj>("model.options", params));
    return this.models;
  }

  async getContextUsage(): Promise<ContextUsage | null> {
    return this.context ? { ...this.context } : null;
  }

  async getUsage(): Promise<HarnessUsage | null> {
    const calls = num(this.usage.calls);
    if (calls === null && num(this.usage.input) === null && !this.metered) return null;
    const m = this.metered;
    return {
      turns: this.turns,
      steps: calls ?? 0,
      input: m ? m.input : (num(this.usage.input) ?? 0),
      cachedInput: m ? m.cacheRead : (num(this.usage.cache_read) ?? 0),
      cacheWrite: m ? m.cacheWrite : (num(this.usage.cache_write) ?? 0),
      output: m ? m.output : (num(this.usage.output) ?? 0),
      cost: null,
    };
  }

  async getTodos(): Promise<TodoItem[]> {
    return this.todos;
  }

  async prompt(text: string, images: ImageAttachment[] = [], queued = false): Promise<void> {
    const id = this.requireSession();
    if (images.length === 0 && /^\/\S/.test(text.trim())) return this.slash(id, text.trim());
    for (const image of images) {
      await this.live.request("image.attach_bytes", { session_id: id, content_base64: image.data, filename: `pasted.${image.mimeType.split("/")[1] ?? "png"}` });
    }
    // `queued` says "run after this turn", which Hermes never turns into a live correction. Without it a
    // submit during a run follows the gateway's own `display.busy_input_mode` (redirect, by default).
    if (queued) return this.queuedPrompt(id, text, images.length);
    await this.submitTurn({ session_id: id, text });
    // The gateway never echoes the user row, so the manager learns about it here.
    this.emit({ type: "user_message", text, ...(images.length > 0 ? { imageCount: images.length } : {}) });
  }

  /** Submit a prompt that opens a turn now. A follow-up can be listed before that turn's start is read, and must not be taken by it. */
  private async submitTurn(params: Obj): Promise<void> {
    this.ownStart = !this.running && this.queue.followUp.length === 0;
    try {
      await this.live.request("prompt.submit", params);
    } catch (error) {
      this.ownStart = false;
      throw error;
    }
  }

  /**
   * A submit Hermes holds until this turn ends. Its user row belongs to the turn it opens, not to the
   * one running now, so the text is listed as a follow-up and echoed when that turn starts (unlike a
   * steer, it is not a correction: `chat.ts` reads the late echo as a fresh prompt, not an interjection).
   * The entry is made before the submit: a turn may start before its receipt comes back.
   */
  private async queuedPrompt(id: string, text: string, imageCount: number): Promise<void> {
    this.queue.followUp.push(text);
    this.followUpImages.push(imageCount);
    this.emitQueue();
    try {
      await this.live.request("prompt.submit", { session_id: id, text, queued: true });
    } catch (error) {
      const at = this.queue.followUp.lastIndexOf(text);
      if (at >= 0) {
        this.queue.followUp.splice(at, 1);
        this.followUpImages.splice(at, 1);
      }
      this.emitQueue();
      throw error;
    }
  }

  /**
   * Hermes Desktop's edit: prompt.submit cuts the session before a user
   * message (by its durable row id; Hermes soft-archives what it drops) and
   * runs the new prompt in its place.
   */
  async rewind(turn: number, text: string, images: ImageAttachment[] = []): Promise<void> {
    const id = this.requireSession();
    const result = await this.live.request<Obj>("session.history", { session_id: id });
    const users = (Array.isArray(result?.messages) ? result.messages : []).filter((m): m is Obj => isObj(m) && isPrompt(m));
    // With older rows left out and nothing to line the page up by, a count would name another prompt.
    const target = this.shown.length === 0 && result?.partial === true ? undefined : promptRow(users, this.shown, turn);
    if (!target) throw new Error("That message is no longer in the session");
    for (const image of images) {
      await this.live.request("image.attach_bytes", { session_id: id, content_base64: image.data, filename: `pasted.${image.mimeType.split("/")[1] ?? "png"}` });
    }
    const rowId = num(target.row_id);
    await this.submitTurn({
      session_id: id,
      text,
      confirm_truncate: true,
      ...(rowId !== null ? { truncate_before_row_id: rowId } : { truncate_before_user_ordinal: turn - 1 }),
      ...(turn === 1 ? { confirm_empty_truncate: true } : {}),
    });
    this.shown = this.shown.slice(0, turn - 1);
    this.emit({ type: "user_message", text, ...(images.length > 0 ? { imageCount: images.length } : {}) });
  }

  /**
   * "/" commands never go through prompt.submit; the Hermes TUI runs them as
   * slash.exec (built-ins answer with output), which sends skills and plugins
   * on to command.dispatch (error 4018). A dispatch that returns a message
   * (send, skill) submits it as a normal turn; anything else is output.
   */
  private async slash(id: string, text: string): Promise<void> {
    try {
      const done = await this.live.request<Obj>("slash.exec", { session_id: id, command: text });
      // A pending-input built-in (/moa, /init, /goal) answers with a send directive, not
      // output: the gateway wants its message submitted, and does not return 4018 for a retry.
      if (await this.runDirective(id, done)) return;
      return this.commandOutput(text, str(done?.output));
    } catch (error) {
      if (!(error instanceof HermesRpcError) || error.code !== 4018) throw error;
    }
    const name = text.slice(1).split(/\s+/)[0] ?? "";
    const arg = text.slice(1 + name.length).trim();
    const result = await this.live.request<Obj>("command.dispatch", { session_id: id, name, arg });
    if (await this.runDirective(id, result)) return;
    this.commandOutput(text, str(result?.output) || (result?.type === "prefill" ? str(result?.text) : ""));
  }

  /**
   * A command that becomes a prompt (Hermes's `type: "send"` or `"skill"`: /moa, /init, a
   * skill): submit the message it hands back, and put its notice in the turn. The user row
   * is that message, which is the row the harness stores; the slash itself would vanish on
   * reload. `ambient: false` because the notice is said before the turn's first event, when
   * the chat still reads idle.
   */
  private async runDirective(id: string, result: Obj): Promise<boolean> {
    const type = str(result?.type);
    const message = str(result?.message);
    if ((type !== "send" && type !== "skill") || !message) return false;
    await this.submitTurn({ session_id: id, text: message });
    this.emit({ type: "user_message", text: message });
    const notice = str(result?.notice);
    if (notice) this.emit({ type: "notice", level: "info", text: notice, ambient: false });
    return true;
  }

  /** A command that ran without a model turn: the command as the prompt, its output, then idle. */
  private commandOutput(command: string, output: string): void {
    for (const event of commandOutputEvents(command, output)) this.emit(event);
    this.emit({ type: "settled" });
  }

  /** Hermes's own completion list for "/", the one its TUI shows. */
  async listCommands(): Promise<SlashCommand[]> {
    const result = await this.live.request<Obj>("complete.slash", { text: "/", session_id: this.runtimeId ?? "" });
    const items = Array.isArray(result?.items) ? result.items : [];
    return items.flatMap((item): SlashCommand[] => {
      if (!isObj(item)) return [];
      const name = str(item.text).trim().replace(/^\//, "");
      if (!name) return [];
      const meta = str(item.meta);
      return [{ name, ...(meta ? { description: meta } : {}), source: str(item.kind) || "command" }];
    });
  }

  /**
   * `session.steer`: Hermes puts the text into the running turn's next tool result, with no new user
   * turn and no interruption. The gateway answers `queued` when a live turn took it, and `rejected`
   * when nothing could (the turn ended first, or its agent has no steer).
   *
   * An accepted steer is shown at once as the person's own row inside this run, the way Hermes
   * Desktop shows it (its inline `steer:` note): the harness never echoes the row and has no event
   * for the tool boundary where it reads the text. A "waiting" list instead could only be cleared
   * when the turn ended, so it still claimed the message waited after the model had read it. A
   * refused steer (a fence the turn moved past included) is never dropped quietly into the next
   * prompt: the chat says so, and the text waits as a follow-up. Images and "/" commands cannot be
   * steered (Hermes's steer is text), so they wait for their own turn, as a follow-up does.
   */
  async steer(text: string, images?: ImageAttachment[]): Promise<void> {
    const id = this.requireSession();
    if ((images?.length ?? 0) > 0 || /^\/\S/.test(text.trim())) return this.prompt(text, images ?? [], true);
    let refusal: string | null = null;
    try {
      const result = await this.live.request<Obj>("session.steer", { session_id: id, text });
      if (str(result?.status) !== "queued") refusal = str(result?.status) === "rejected" ? "nothing was running to take it" : "Hermes did not take it";
    } catch (error) {
      refusal = steerRefusal(error);
    }
    if (refusal === null) {
      this.emit({ type: "user_message", text, interjected: true });
      return;
    }
    this.emit({ type: "notice", level: "warning", text: `Could not steer: ${refusal}. The message is queued as a follow-up.` });
    await this.prompt(text, [], true);
  }

  /** Waits in the gateway's queue and runs as the next turn; never a correction of the one running. */
  async followUp(text: string, images?: ImageAttachment[]): Promise<void> {
    await this.prompt(text, images ?? [], true);
  }

  async abort(): Promise<void> {
    const id = this.runtimeId;
    if (!id) return;
    await this.live.request("session.interrupt", { session_id: id });
  }

  async setConfig(patch: { model?: string; thinkingLevel?: string }): Promise<void> {
    const id = this.requireSession();
    if (patch.model !== undefined) {
      const value = await this.switchTarget(patch.model);
      const result = await this.live.request<Obj>("config.set", { session_id: id, key: "model", value, confirm_expensive_model: false });
      // A guarded tier (Hermes's data-policy rule, say a `-contributor` model) is refused until the
      // person says yes. The refusal wrote nothing; ask on the chat's own approval card, and commit
      // the pick with its token when the answer is Approve.
      if (result?.confirm_required === true) {
        const token = str(result.confirm);
        if (!token) throw new Error(str(result.confirm_message) || "That model needs confirmation");
        this.askModelConfirmation(id, value, patch.model, token, result);
        return;
      }
      this.pickedKey = patch.model;
      this.models = null;
      // The canonical mutation's reply names the route now in force (its model and provider). Take it at once:
      // the chat reads the config straight after this call, and the session.info that names the new route comes
      // later, so the picker showed the old model as if the switch had not happened.
      if (str(result?.model)) this.applyInfo({ model: str(result?.model), ...(str(result?.provider) ? { provider: str(result?.provider) } : {}) });
    }
    if (patch.thinkingLevel !== undefined) {
      await this.live.request("config.set", { session_id: id, key: "reasoning", value: patch.thinkingLevel });
    }
  }

  /** Put a guarded model pick on the chat as a yes/no card; its Approve sends the token back. */
  private askModelConfirmation(sessionId: string, value: string, picked: string, token: string, result: Obj): void {
    const requestId = `model-confirm:${++this.modelConfirms}`;
    this.pending.set(requestId, { kind: "model", sessionId, value, picked, token });
    const name = str(result.target_model) || picked;
    this.emit({
      type: "request",
      request: {
        id: requestId,
        kind: "confirm",
        title: `Switch to ${name}?`,
        message: str(result.confirm_message) || "Hermes asks you to confirm this model before it switches.",
        createdAt: Date.now(),
      },
    });
  }

  /** Commit a model pick whose guard the person approved; a moved fence asks again with its new token. */
  private async applyModelConfirmation(pending: PendingModel): Promise<void> {
    try {
      const result = await this.live.request<Obj>("config.set", { session_id: pending.sessionId, key: "model", value: pending.value, confirm: pending.token });
      if (result?.confirm_required === true) {
        const token = str(result.confirm);
        if (!token) throw new Error(str(result.confirm_message) || "That model needs confirmation");
        this.askModelConfirmation(pending.sessionId, pending.value, pending.picked, token, result);
        return;
      }
      this.pickedKey = pending.picked;
      this.models = null;
      if (str(result?.model)) this.applyInfo({ model: str(result?.model), ...(str(result?.provider) ? { provider: str(result.provider) } : {}) });
      else this.emit({ type: "config", config: { model: this.modelKey() || null } });
    } catch (error) {
      this.emit({ type: "notice", level: "error", text: `Model switch failed: ${error instanceof Error ? error.message : String(error)}` });
    }
  }

  /**
   * What config.set's model takes for a picked key ("provider/model"): the
   * model and `--provider`, as Hermes's own picker sends it. Given the bare key,
   * Hermes keeps the provider it is on and takes the whole key as the model's
   * name, so a pick from another provider goes to the old endpoint (a local
   * server, say) under a name it does not know, and the turn retries until it
   * gives up.
   */
  private async switchTarget(key: string): Promise<string> {
    const ask = (params: Obj) => this.live.request<Obj>("model.options", params);
    this.models ??= await this.adapter.listModels(this.cwd, false, ask);
    let picked = this.models.find((m) => m.key === key);
    // A list read before the gateway's providers changed: read it again once.
    if (!picked) {
      this.models = await this.adapter.listModels(this.cwd, true, ask);
      picked = this.models.find((m) => m.key === key);
    }
    return picked?.provider ? `${picked.id} --provider ${picked.provider}` : key;
  }

  async refreshModels(): Promise<void> {
    this.models = await this.adapter.listModels(this.cwd, true, (params) => this.live.request<Obj>("model.options", params));
    this.noteContext(await this.live.request<Obj>("session.usage", { session_id: this.requireSession() }).catch(() => null));
  }

  async rename(name: string): Promise<void> {
    const id = this.requireSession();
    await this.live.request("session.title", { session_id: id, title: name });
    this.sessionTitle = name;
  }

  async compact(instructions?: string): Promise<void> {
    const id = this.requireSession();
    await this.live.request("session.compress", { session_id: id, ...(instructions ? { focus_topic: instructions } : {}) });
  }

  async dispose(): Promise<void> {
    if (this.disposed) return;
    this.disposed = true;
    clearInterval(this.processTimer);
    this.hub.clear();
    const rpc = this.rpc;
    this.rpc = null;
    if (!rpc) return;
    // A child of ours holds a session nobody else can see, so it is ended with the chat.
    // An attached one serves a gateway that keeps the session (another client may hold it
    // too, and its lifetime is the gateway's business): detaching is all this is.
    if (!rpc.attached && this.runtimeId) await rpc.request("session.close", { session_id: this.runtimeId }).catch(() => undefined);
    await rpc.kill().catch(() => undefined);
  }

  private requireSession(): string {
    if (!this.runtimeId) throw new Error("This chat has no hermes session yet");
    return this.runtimeId;
  }
}

/**
 * The catalog key for the model a session is on. Hermes reports the model and
 * its provider apart, and the model may already read "vendor/model" (an
 * endpoint group's models, or a name carried over by a bare switch). A catalog
 * entry counts only when its provider is the one reported, or, for "custom",
 * one of the user-defined endpoints. A name sent to the wrong provider (a
 * "opencode-go/deepseek-v4.1-flash" that went to the local endpoint) gets a key
 * outside the catalog, so the picker shows nothing picked instead of claiming
 * the model the requests are not going to.
 */
export function hermesModelKey(model: string, provider: string, models: readonly ModelInfo[], userDefined: ReadonlySet<string>): string {
  if (!model) return "";
  const plain = model.includes("/") || !provider ? model : `${provider}/${model}`;
  if (!provider) return plain;
  const fits = (m: ModelInfo) => m.provider === provider || (provider === "custom" && m.provider !== undefined && userDefined.has(m.provider));
  const byId = models.filter((m) => m.id === model && fits(m));
  const exact = byId.find((m) => m.provider === provider) ?? byId[0];
  if (exact) return exact.key;
  const byKey = models.find((m) => m.key === model && fits(m));
  if (byKey) return byKey.key;
  return models.some((m) => m.key === plain) ? `${provider}/${model}` : plain;
}

function approvalChoice(answer: InteractionAnswer, choices: string[]): string {
  if (answer.kind === "select") {
    const picked = choices.find((choice) => choice.toLowerCase() === answer.value.trim().toLowerCase());
    if (picked) return picked;
    if (choices.includes("once")) return "once";
    return "deny";
  }
  if (answer.kind === "confirm") return answer.confirmed ? (choices.includes("once") ? "once" : choices[0] ?? "once") : "deny";
  return "deny";
}

function toTodos(raw: unknown): TodoItem[] {
  if (!Array.isArray(raw)) return [];
  const items: TodoItem[] = [];
  for (const entry of raw) {
    if (!isObj(entry)) continue;
    const text = str(entry.text) || str(entry.content) || str(entry.task);
    if (!text) continue;
    const status = str(entry.status);
    items.push({
      text,
      status: status === "completed" || status === "done" ? "completed" : status === "in_progress" || status === "running" ? "in_progress" : "pending",
    });
  }
  return items;
}

export class HermesAdapter implements HarnessAdapter {
  readonly id = asHarnessId("hermes");
  readonly displayName = "Hermes";
  readonly accent = "orange";
  readonly setupCommand = "hermes model";
  readonly cliCommand: string;
  readonly capabilities: HarnessCapabilities = {
    supportsSteer: true,
    supportsFollowUp: true,
    supportsThinkingLevel: true,
    supportsCompact: true,
    supportsExtensions: false,
    supportsInteractiveRequests: true,
    supportsRename: true,
    supportsModelSelection: true,
    supportsFork: false,
    supportsHandoff: true,
    supportsRewind: true,
    supportsHtmlRender: false,
    // A steer lands in the running turn and a follow-up waits in Hermes's own queue, which awui cannot take back.
    supportsQueueEdit: false,
    supportsPermissionMode: false,
    supportsResumeCommand: false,
    readOnlyHarness: false,
    supportsAccountSelection: false,
    jobsSurviveRestart: false,
    supportsProjectFolders: true,
    webOnly: false,
  };
  private probes = new Map<string, { at: number; models: ModelInfo[]; userDefined: Set<string>; defaultKey: string }>();
  /** A catalog read on its way per project: the models route asks for the list and the default at once, which is one probe. */
  private catalogReads = new Map<string, Promise<ModelInfo[]>>();
  private rowCache: { at: number; rows: StoredRow[] } | null = null;

  /**
   * `launcher`: the hermes command (config's, after HERMES_BIN). `command` and
   * `args` start a gateway directly instead of finding it through the
   * launcher (tests point them at a script).
   */
  constructor(private readonly options: { launcher?: string; command?: string; args?: string[] } = {}) {
    this.cliCommand = options.launcher ?? (process.env.HERMES_BIN?.trim() || "hermes");
  }

  /** Hermes has no session-fork API; the capability is false and the UI hides it. */
  async forkSession(): Promise<{ nativeId: string }> {
    throw new Error("Hermes sessions cannot be forked");
  }

  /**
   * A fresh gateway session seeded with the transcript (session.create's `messages`):
   * Hermes persists the rows before the first prompt and runs no turn. The draft the
   * caller sends afterwards is the chat's first real turn.
   */
  async seedChat(req: { cwd: string; seed: HandoffSeed; readOnly?: boolean }): Promise<LiveChat> {
    const chat = new HermesLiveChat(this, req.cwd);
    try {
      await chat.start(null, seedMessages(seedTranscript(req.seed)));
    } catch (error) {
      await chat.dispose().catch(() => undefined);
      throw error;
    }
    if (req.seed.title) await chat.rename(req.seed.title).catch(() => undefined);
    return chat;
  }

  /**
   * The home's owner, cached for a moment: every chat and probe would otherwise ask
   * afresh. The verdict is what discovery reports and what an attach dials, so the two
   * never disagree about which owner they are describing.
   */
  private verdictCache: { at: number; home: string; verdict: GatewayVerdict } | null = null;
  /** Whether this CLI has `gateway attach --json`: null until asked, false once it says no. */
  private attachSupport: boolean | null = null;

  private async verdict(home: string, fresh = false): Promise<GatewayVerdict> {
    const cached = this.verdictCache;
    if (!fresh && cached && cached.home === home && Date.now() - cached.at < ENDPOINT_TTL_MS) return cached.verdict;
    const verdict = await gatewayVerdict(home);
    this.verdictCache = { at: Date.now(), home, verdict };
    return verdict;
  }

  private async endpoint(home: string, fresh = false): Promise<GatewayEndpoint | null> {
    return (await this.verdict(home, fresh)).endpoint;
  }

  /**
   * The connection a probe uses: an attachment to the gateway that owns the home, else a
   * gateway child of our own. Probes are reads (`projects.tree`, `model.options`) and a
   * running owner can serve them, which is also far cheaper than starting a child for each.
   */
  async openProbe(cwd: string, onRequest: (frame: GatewayFrame) => void): Promise<GatewayLink> {
    if (!this.options.command) {
      const home = await this.resolveAgentDir();
      // Probes speak the same verbs on both wires, so a grant's socket serves them as is.
      const link = await this.attachVia(
        home,
        (endpoint, ticket) => GatewaySocket.open(endpoint, ticket, () => undefined, onRequest),
        (grant) => GatewaySocket.openGrant(grant, () => undefined, onRequest),
        false,
      );
      if (link) return link;
    }
    const { command, args, env } = await this.spawnSpec();
    return track(new HermesRpc(command, args, env, cwd, () => undefined, onRequest));
  }

  /**
   * The connection one chat runs on: the home's gateway, which is where its sessions
   * live and what every other Hermes surface sees. When none answers, the CLI's own
   * public attach step (`hermes gateway attach --json --recover`) starts one, or
   * replaces the older code an update left running, and hands back the URL and ticket
   * for it; an older CLI gets `hermes gateway ensure` and the home's control socket
   * instead. Either way a chat never needs the stdio entry point Hermes 2026.9.24
   * retired — a wire change lands in the canonical shim (hermes-canonical.ts), not in
   * every call site. The stdio child remains only for a home no gateway can run
   * against at all.
   */
  async openChatLink(cwd: string, onEvent: (params: Obj) => void, onRequest: (frame: GatewayFrame) => void): Promise<GatewayLink> {
    if (!this.options.command) {
      const home = await this.resolveAgentDir();
      const link = await this.attachVia(
        home,
        (endpoint, ticket) => CanonicalChatLink.open(endpoint, ticket, onEvent, onRequest),
        (grant) => CanonicalChatLink.openGrant(grant, onEvent, onRequest),
        true,
      );
      if (link) return link;
      const owner = await gatewayOwner(home);
      if (owner !== null) throw new Error(`a Hermes gateway (pid ${owner}) owns this Hermes home but is not answering on its control socket yet; awui cannot run a chat against it`);
    }
    const { command, args, env } = await this.spawnSpec();
    return track(new HermesRpc(command, args, env, cwd, onEvent, onRequest));
  }

  /**
   * The home's owner through whichever door is open: the control socket's ticket (cheap,
   * and the documented path on POSIX), else the CLI's grant. Null when neither has one.
   * Only a chat recovers — a start may bring an owner up — while a read (a probe, a
   * transcript) asks the CLI to discover and never to start one.
   *
   * A ticket refusal throws on the socket path's second try (the owner answered, then said
   * no). That must not skip the grant: `hermes gateway attach` is the door for an owner
   * that refuses the ticket verb. The refusal is rethrown only when every door failed.
   */
  private async attachVia(
    home: string,
    dial: (endpoint: GatewayEndpoint, ticket: string) => Promise<GatewayLink>,
    dialGrant: (grant: GatewayGrant) => Promise<GatewayLink>,
    recover: boolean,
  ): Promise<GatewayLink | null> {
    let refused: unknown = null;
    const link = await this.attach(home, dial).catch((error: unknown) => {
      refused = error;
      return null;
    });
    if (link) return link;
    const grant = recover ? await this.ensureGateway() : await this.attachGrant(false);
    if (grant) return track(await dialGrant(grant));
    if (recover) {
      const again = await this.attach(home, dial).catch((error: unknown) => {
        refused = error;
        return null;
      });
      if (again) return again;
    }
    if (refused) throw refused;
    return null;
  }

  /** The status a grant makes: available, its version from the commit it names (attach carries no version line). */
  private availableFromGrant(grant: GatewayGrant, warnings: string[], overrides: HarnessDiscovery["overrides"]): HarnessDiscovery {
    const sha = grant.endpoint.codeSha;
    const label = versionLabel(sha ? sha.slice(0, 8) : "unknown");
    // The command reports the CLI's commit beside the owner's: a difference means a gateway
    // that outlived `hermes update`, running old code until it is restarted.
    if (grant.clientCodeSha && sha && grant.clientCodeSha !== sha) {
      warnings.push("the Hermes gateway is running older code than the install on disk: restart it (`hermes gateway restart`)");
    }
    return { available: true, ...label, ...(sha ? { versionDetail: `gateway ${sha.slice(0, 8)}` } : {}), warnings, overrides };
  }

  /**
   * `hermes gateway attach --json`: the CLI's own public attach step (Hermes 0.23.0+1278
   * and later, and what its TUI and desktop run). One command answers with the owner's
   * URL, the subprotocols, a single-use ticket and its endpoint, so a client that cannot
   * use the home's control socket still gets in — Windows' named pipe (whose SID Python
   * checks and this process cannot), a home whose rendezvous is not the documented shape,
   * or an owner that refuses the ticket verb. `recover` starts a gateway when none serves
   * the home, or replaces one an update left behind.
   */
  private async attachGrant(recover: boolean): Promise<GatewayGrant | null> {
    if (this.options.command) return null;
    if (this.attachSupport === false) return null;
    const args = ["gateway", "attach", "--json", ...(recover ? ["--recover", "--timeout", "60"] : [])];
    try {
      const { stdout } = await run(this.cliCommand, args, { timeout: recover ? 75_000 : 30_000 });
      const grant = grantFromAttach(stdout);
      // A successful run that did not print a grant (extra lines, a shape that moved) is not
      // "this CLI has no such command". Remembering false would skip every later --recover.
      if (grant) this.attachSupport = true;
      return grant;
    } catch (error) {
      // A verdict that is not attachable still prints its JSON line, on a non-zero exit.
      const failure = error as { stdout?: string; stderr?: string };
      const grant = grantFromAttach(failure.stdout ?? "");
      if (grant) {
        this.attachSupport = true;
        return grant;
      }
      // Only "this CLI is older than the verb" is remembered: every other failure may pass.
      if (/not a `hermes gateway` command/.test(String(failure.stderr ?? ""))) this.attachSupport = false;
      return null;
    }
  }

  /**
   * Wait out a `starting` owner, as its own clients do: bounded, so a wedged start still gets a verdict.
   */
  private async awaitReady(home: string): Promise<GatewayVerdict> {
    const deadline = Date.now() + STARTING_WAIT_MS;
    let verdict = await this.verdict(home, true);
    while (verdict.state === "starting" && Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 250));
      verdict = await this.verdict(home, true);
    }
    return verdict;
  }

  /**
   * Start or recover this home's gateway, and hand back the grant when the CLI minted
   * one. `attach --json --recover` is that path on a CLI that has the verb (Hermes
   * 0.23.0+1278): it starts an owner when none serves the home, replaces the older code
   * an update left running, and mints the ticket in the same call. An older CLI says the
   * command does not exist, and gets `ensure` — harmless when another client just started one.
   */
  private async ensureGateway(): Promise<GatewayGrant | null> {
    const grant = await this.attachGrant(true);
    if (grant) {
      this.verdictCache = null;
      return grant;
    }
    // The grant path did not answer: an older CLI without the verb, or a start it could not
    // finish. `ensure` is the fallback that has always worked, and a no-op beside a live owner.
    await run(this.cliCommand, ["gateway", "ensure", "--json", "--timeout", "60"], { timeout: 75_000 }).catch(() => undefined);
    // A new owner may be serving now; the cached "nobody answers" is stale.
    this.verdictCache = null;
    return null;
  }

  /** Attach to the home's owner through `dial`, or null when there is none (or it went away mid-handshake). */
  private async attach(home: string, dial: (endpoint: GatewayEndpoint, ticket: string) => Promise<GatewayLink>): Promise<GatewayLink | null> {
    // Twice, because an owner can be replaced between its identify answer and the dial
    // (an update, a restart) and the old endpoint then points at a closed port.
    for (let attempt = 0; attempt < 2; attempt++) {
      const endpoint = await this.endpoint(home);
      if (!endpoint) return null;
      try {
        const ticket = await gatewayTicket(home, endpoint);
        return track(await dial(endpoint, ticket));
      } catch (error) {
        this.verdictCache = null;
        if (attempt === 1) throw error;
      }
    }
    return null;
  }

  async spawnSpec(): Promise<{ command: string; args: string[]; env: NodeJS.ProcessEnv }> {
    // Hermes mounts awui's tools from its own config, not this chat's variables, so none of
    // the four per-chat names belongs in a gateway child (the server's own are never inherited).
    if (this.options.command) return { command: this.options.command, args: this.options.args ?? [], env: applyPerChatToolEnv({ ...process.env }) };
    const runtime = await gatewayRuntime(this.cliCommand);
    // A launcher that answered for itself hands over the whole argv: the installer's Python
    // needs its `-I -c` bootstrap to put the checkout on sys.path and find tui_gateway.
    if (runtime.argv) {
      const [command = runtime.python, ...args] = runtime.argv;
      return { command, args, env: applyPerChatToolEnv({ ...runtime.env }) };
    }
    return { command: runtime.python, args: ["-m", "tui_gateway.entry"], env: applyPerChatToolEnv({ ...runtime.env }) };
  }

  async discover(): Promise<HarnessDiscovery> {
    const warnings: string[] = [];
    const overrides = { HERMES_HOME: process.env.HERMES_HOME ? ("set" as const) : ("unset" as const) };
    const home = await this.resolveAgentDir();
    // A gateway that owns the home is the authority: chats and session rows both come
    // from it, and it is what upstream's clients attach to (see hermes-gateway.ts).
    let verdict = await this.verdict(home, true);
    // An owner that says it is starting is seconds from answering: its own clients wait for
    // it, and so does this one — long enough to cover a boot, short enough that a wedged
    // start still produces a verdict that says so.
    if (verdict.state === "starting") verdict = await this.awaitReady(home);
    const endpoint = verdict.endpoint;
    if (endpoint) {
      // Attached: its version is the one serving this home, and the CLI on PATH may be older,
      // newer, or absent. Session rows, models, and chats all come from the gateway —
      // the canonical wire is what upstream's own surfaces run on (see hermes-canonical.ts).
      // Not every gateway names its version (`code_version` is optional on the wire). Then the
      // CLI's own line stands in, but only while the install on disk is still the commit the
      // gateway booted from, so the label never describes code the gateway is not running.
      let version = endpoint.version;
      if (!version && !(verdict.installCodeSha && endpoint.codeSha && verdict.installCodeSha !== endpoint.codeSha)) {
        version = await run(this.cliCommand, ["--version"], { timeout: 15_000 }).then(
          ({ stdout }) => stdout.trim().split("\n")[0]?.replace(/^Hermes Agent\s*/i, "") || undefined,
          () => undefined,
        );
      }
      const label = versionLabel(version ?? "unknown");
      const detail = version && endpoint.codeSha ? `${version} · gateway ${endpoint.codeSha.slice(0, 8)}` : undefined;
      // A gateway outlives `hermes update`: it keeps serving the code it booted while the
      // install on disk moves on. Chats still work; the fix is a restart, and only it says so.
      if (verdict.installCodeSha && endpoint.codeSha && verdict.installCodeSha !== endpoint.codeSha) {
        warnings.push("the Hermes gateway is running older code than the install on disk: restart it (`hermes gateway restart`)");
      }
      return { available: true, ...label, ...(detail ? { versionDetail: detail } : {}), warnings, overrides };
    }
    const owner = await gatewayOwner(home);
    // Nothing in the rendezvous answered — a named pipe this process cannot check, a home
    // whose pointer is gone, an owner that refuses the ticket verb. The CLI can still say
    // whether one is attachable and where. `attach --json` without `--recover` only
    // discovers, never starts a gateway, which is what makes this safe in a status check.
    if (!verdict.attachable) {
      const grant = await this.attachGrant(false);
      if (grant) return this.availableFromGrant(grant, warnings, overrides);
    }
    if (owner !== null) {
      // Someone holds the home but does not serve it (wedged, restarting, or an update
      // fence). The owner's own verdict says which when it can; the pid is the last resort.
      // Its `detail` is not repeated: that text can name paths, and a status reason never does.
      // The owner's `message` is `gateway <state>: <reason>` then one line per remedy; the
      // first line is the verdict, and the remedy lines belong in a terminal, not a menu row.
      const said = (verdict.message ?? "").split("\n")[0]?.trim() || (verdict.state !== "absent" ? `gateway ${verdict.state}: ${verdict.reasonCode}` : null);
      return {
        available: false,
        reason: said ? `a Hermes gateway (pid ${owner}) owns the Hermes home but is not serving it: ${said}` : `a Hermes gateway (pid ${owner}) owns the Hermes home but is not answering on its control socket yet`,
        warnings,
        overrides,
      };
    }
    try {
      const { stdout } = await run(this.cliCommand, ["--version"], { timeout: 15_000 });
      const label = versionLabel(stdout.trim().split("\n")[0]?.replace(/^Hermes Agent\s*/i, "") || "unknown");
      const runtime = await gatewayRuntime(this.cliCommand);
      // What matters is that the gateway module imports, wherever the interpreter came from.
      // A launcher that printed its own launch command has already resolved that for us.
      const imports =
        runtime.argv !== undefined ||
        (await run(runtime.python, ["-c", "import tui_gateway.entry"], { env: runtime.env, timeout: 15_000 }).then(
          () => true,
          () => false,
        ));
      if (!imports) {
        const from = runtime.source === "PATH" ? "on PATH (the hermes launcher names no Python)" : runtime.source === "HERMES_PYTHON" ? "from HERMES_PYTHON" : "from the hermes launcher";
        warnings.push(`${runtime.python} ${from} cannot import Hermes's tui_gateway; set HERMES_PYTHON to the Python of the Hermes install`);
      }
      return { available: true, ...label, warnings, overrides };
    } catch (error) {
      return {
        available: false,
        reason: `Cannot run ${this.cliCommand}: ${error instanceof Error ? error.message : String(error)}`,
        warnings,
        overrides: {},
      };
    }
  }

  workspaceProblem(): string | null {
    return null;
  }

  async resolveAgentDir(): Promise<string> {
    return process.env.HERMES_HOME?.trim() || path.join(homedir(), ".hermes");
  }

  async resolveSessionDir(): Promise<string> {
    return path.join(await this.resolveAgentDir(), "sessions");
  }

  /** A throwaway connection — attached when the home has an owner — that touches no chat's session. */
  private async withProbe<T>(cwd: string, fn: (rpc: GatewayLink) => Promise<T>): Promise<T> {
    let link!: GatewayLink;
    link = await this.openProbe(cwd, (frame) => {
      link.respond(frame.id as string | number, { value: "" });
    });
    try {
      await link.ready;
      await link.request("client.capabilities", { server_requests: true });
      return await fn(link);
    } finally {
      await link.kill().catch(() => undefined);
    }
  }

  /**
   * The gateway's model.options, cached per project. `ask` sends it through a
   * gateway that is already running (a live chat's); without one a probe
   * child is started for it.
   */
  async listModels(cwd: string, refresh = false, ask?: (params: Obj) => Promise<Obj>): Promise<ModelInfo[]> {
    const cached = this.probes.get(cwd);
    if (!refresh && cached && Date.now() - cached.at < PROBE_TTL_MS) return cached.models;
    if (refresh || ask) return this.readCatalog(cwd, refresh, ask);
    const inflight = this.catalogReads.get(cwd);
    if (inflight) return inflight;
    const read = this.readCatalog(cwd, false).finally(() => this.catalogReads.delete(cwd));
    this.catalogReads.set(cwd, read);
    return read;
  }

  private async readCatalog(cwd: string, refresh: boolean, ask?: (params: Obj) => Promise<Obj>): Promise<ModelInfo[]> {
    const params = refresh ? { refresh: true } : {};
    const result = ask ? await ask(params) : await this.withProbe(cwd, (rpc) => rpc.request<Obj>("model.options", params));
    const models: ModelInfo[] = [];
    const seen = new Set<string>();
    const userDefined = new Set<string>();
    for (const provider of Array.isArray(result?.providers) ? result.providers : []) {
      if (!isObj(provider)) continue;
      const slug = str(provider.slug);
      // A virtual provider (MoA) names itself to the user; a normal one is its slug.
      const providerName = str(provider.source) === "virtual" ? str(provider.name) || undefined : undefined;
      if (provider.is_user_defined === true) userDefined.add(slug);
      const capabilities = isObj(provider.capabilities) ? provider.capabilities : {};
      for (const model of Array.isArray(provider.models) ? provider.models : []) {
        const id = String(model);
        const capability = capabilities[id];
        const key = `${slug}/${id}`;
        if (seen.has(key)) continue; // several endpoints can expose the same provider/model id
        seen.add(key);
        models.push({ key, provider: slug, ...(providerName ? { providerName } : {}), id, name: id, ...(isObj(capability) && capability.reasoning === true ? { reasoning: true } : {}) });
      }
    }
    // Asked without a session_id, model.options names the model and provider from the profile's config:
    // what a new chat starts on, which the start screen's chip then names instead of "Default model".
    const defaultKey = hermesModelKey(str(result?.model), str(result?.provider), models, userDefined);
    this.probes.set(cwd, { at: Date.now(), models, userDefined, defaultKey });
    return models;
  }

  /** The model a new chat in `cwd` starts on, as a catalog key (the reasoning level is the session's, so not said). */
  async defaultModel(cwd: string): Promise<{ model: string; thinkingLevel: string | null } | null> {
    await this.listModels(cwd);
    const key = this.probes.get(cwd)?.defaultKey;
    return key ? { model: key, thinkingLevel: null } : null;
  }

  /** The providers in the last catalog read for `cwd` that are the user's own endpoints (Hermes's "custom"). */
  userDefinedProviders(cwd: string): ReadonlySet<string> {
    return this.probes.get(cwd)?.userDefined ?? new Set();
  }

  async listThinkingLevels(): Promise<string[]> {
    return REASONING_LEVELS;
  }

  /** Stored session rows across every project (one probe, cached briefly). */
  private rowRefresh: Promise<StoredRow[]> | null = null;

  /**
   * Stored session rows, stale-while-revalidate: a probe gateway takes ~2.4 s
   * to start, and the sidebar list waits for every harness, so once rows are
   * cached an expired cache is served as is while one refresh runs behind it.
   * Only the first listing waits. Live chats reach the list separately, so a
   * session started here shows before the refresh lands.
   */
  private async rows(cwd: string): Promise<StoredRow[]> {
    const cached = this.rowCache;
    if (cached && Date.now() - cached.at < PROBE_TTL_MS) return cached.rows;
    this.rowRefresh ??= this.fetchRows(cwd).finally(() => {
      this.rowRefresh = null;
    });
    if (cached) {
      this.rowRefresh.catch(() => undefined);
      return cached.rows;
    }
    return this.rowRefresh;
  }

  private async fetchRows(cwd: string): Promise<StoredRow[]> {
    const tree = await this.withProbe(cwd, (rpc) => rpc.request<Obj>("projects.tree", { preview_limit: 200 }));
    const rows: StoredRow[] = [];
    for (const project of Array.isArray(tree?.projects) ? tree.projects : []) {
      if (!isObj(project)) continue;
      for (const row of Array.isArray(project.previewSessions) ? project.previewSessions : []) {
        if (!isObj(row) || !str(row.id)) continue;
        const lastActive = num(row.last_active) ?? num(row.started_at);
        rows.push({
          id: str(row.id),
          title: str(row.title),
          cwd: str(row.cwd),
          lastActive,
          messageCount: num(row.message_count),
        });
      }
    }
    this.rowCache = { at: Date.now(), rows };
    return rows;
  }

  async listSessions(cwd: string): Promise<NativeSessionSummary[]> {
    const rows = await this.rows(cwd);
    return rows
      .filter((row) => row.cwd === cwd)
      .sort((a, b) => (b.lastActive ?? 0) - (a.lastActive ?? 0))
      .map(toSummary);
  }

  /**
   * A session's rows, for a chat that opens before its gateway does (the manager's deferred
   * resume: the transcript shows at once and the harness starts behind it). The gateway resolves
   * a session by id alone, so the folder is checked here — a session that belongs to another
   * project is not this workspace's to open, and null sends the manager to its session-list guard,
   * which says exactly that. A session with nothing in it yet answers with no rows, which is what
   * makes a chat opened and left unused reopenable.
   */
  async readTranscript(req: { cwd: string; nativeId: string }): Promise<{ items: ChatItem[]; title: string | null } | null> {
    if (this.options.command) return null;
    // The running gateway's own transcript (a median 6 to 17 ms, the dial included). With none, the store
    // answers for a session its rows show exactly as the gateway would (see storedTranscript).
    const known = await this.storedSession(req.nativeId);
    if (known?.folder && path.resolve(known.folder) !== path.resolve(req.cwd)) return null;
    const home = await this.resolveAgentDir();
    const dialled = await this.attach(home, (endpoint, ticket) => CanonicalChatLink.open(endpoint, ticket, () => undefined, () => undefined)).catch(() => null);
    const stored = dialled ? null : await this.storedTranscript(req, true);
    if (stored) return this.remember(req.nativeId, stored);
    const link = dialled ?? await this.attachVia(
      home,
      (endpoint, ticket) => CanonicalChatLink.open(endpoint, ticket, () => undefined, () => undefined),
      (grant) => CanonicalChatLink.openGrant(grant, () => undefined, () => undefined),
      false,
    );
    if (!link) return null;
    try {
      // The transcript names no folder or title. The store does; a session it lacks is asked of the gateway by opening it.
      const opened = known ? null : await link.request<Obj>("session.resume", { session_id: req.nativeId, source: "webui" });
      const info = isObj(opened?.info) ? opened.info : {};
      const folder = str(info.cwd);
      if (folder && path.resolve(folder) !== path.resolve(req.cwd)) return null;
      const result = await link.request<Obj>("session.history", { session_id: req.nativeId });
      const messages = await this.fillOutputs(req.nativeId, Array.isArray(result?.messages) ? result.messages : []);
      return this.remember(req.nativeId, { messages, title: known ? known.title : str(info.title) || null });
    } catch (error) {
      // The gateway lists these and then refuses to mount them (older awui chats, source
      // `webui`). The rows are still in state.db; show them, and let openChat say why a
      // new turn cannot run here.
      if (!(error instanceof HermesRpcError) || error.message !== "not_found") throw error;
      const rows = await this.storedTranscript(req);
      return rows && this.remember(req.nativeId, rows);
    } finally {
      await link.kill().catch(() => undefined);
    }
  }

  /** The prompts each session's page was last given, which its chat's edits are counted from. */
  private readonly shownBySession = new Map<string, ShownPrompt[]>();

  shownIn(nativeId: string): ShownPrompt[] {
    return this.shownBySession.get(nativeId) ?? [];
  }

  private remember(nativeId: string, read: { messages: unknown[]; title: string | null }): { items: ChatItem[]; title: string | null } {
    this.shownBySession.set(nativeId, shownPrompts(read.messages));
    return { items: transcriptItems(read.messages), title: read.title };
  }

  /** The store's word on a session's folder and title; null when it has no such session, or there is no store. */
  private async storedSession(nativeId: string): Promise<{ folder: string; title: string | null } | null> {
    return this.withStore((db) => {
      const row = db.prepare("SELECT cwd, title FROM sessions WHERE id = ?").get(nativeId) as Record<string, unknown> | undefined;
      return row ? { folder: str(row.cwd), title: str(row.title) || null } : null;
    });
  }

  /** One read of the home's state.db; null when there is none, or it cannot answer. */
  private async withStore<T>(read: (db: DatabaseSync) => T): Promise<T | null> {
    let db: DatabaseSync;
    try {
      db = new DatabaseSync(path.join(await this.resolveAgentDir(), "state.db"), { readOnly: true });
    } catch {
      return null;
    }
    try {
      return read(db);
    } catch {
      return null;
    } finally {
      db.close();
    }
  }

  /**
   * The gateway's transcript leaves a tool's output out (only edits and questions keep theirs). It is
   * looked up in the store by the call's id and time, across the sessions a compaction split this
   * conversation into.
   */
  async fillOutputs(nativeId: string, messages: unknown[]): Promise<unknown[]> {
    const missing = (row: unknown): row is Obj => isObj(row) && row.role === "tool" && row.content === undefined && row.result === undefined && str(row.tool_call_id) !== "";
    if (this.options.command || !messages.some(missing)) return messages;
    const select = "SELECT tool_call_id, timestamp, content FROM messages WHERE role = 'tool' AND session_id";
    const lineage = `WITH RECURSIVE up(id, parent) AS (SELECT id, parent_session_id FROM sessions WHERE id = ?
        UNION SELECT s.id, s.parent_session_id FROM sessions s JOIN up ON s.id = up.parent),
      line(id) AS (SELECT id FROM up UNION SELECT s.id FROM sessions s JOIN line ON s.parent_session_id = line.id WHERE COALESCE(s.source, '') != 'subagent')
      ${select} IN (SELECT id FROM line) ORDER BY id`;
    const rows = await this.withStore((db) => {
      try {
        return db.prepare(lineage).all(nativeId) as Obj[];
      } catch {
        // A store from before these columns has only the session itself.
        return db.prepare(`${select} = ? ORDER BY id`).all(nativeId) as Obj[];
      }
    });
    const byCall = new Map<string, Obj[]>();
    for (const row of rows ?? []) {
      const id = str(row.tool_call_id);
      const calls = byCall.get(id);
      if (calls) calls.push(row);
      else byCall.set(id, [row]);
    }
    return messages.map((row) => {
      const found = missing(row) ? byCall.get(str(row.tool_call_id)) : undefined;
      if (!found) return row;
      // A provider can use one call id twice; without the same time, only an id used once is this call's.
      const at = num((row as Obj).timestamp);
      const same = found.find((call) => at !== null && num(call.timestamp) === at) ?? (found.every((call) => call.content === found[0]?.content) ? found[0] : undefined);
      return same ? { ...(row as Obj), content: same.content } : row;
    });
  }

  /**
   * A session's calls, from the home's own state.db. Hermes keeps one aggregate row per session and
   * model (`session_model_usage`): tokens, the cost it priced, the call count and first/last seen,
   * never one row per call. Each row is divided across the calls Hermes reports (tokens exactly, the
   * last call taking the remainder) and dated across that real span, so the report's totals and call
   * count stay true while the day heatmap is the best read the store allows. Auxiliary calls Hermes
   * records for the chat (title generation, compression, approvals) are that chat's spend and stay in.
   */
  async readUsage(req: { cwd: string; nativeId: string }): Promise<UsageEntry[] | null> {
    const file = path.join(await this.resolveAgentDir(), "state.db");
    let db: DatabaseSync;
    try {
      db = new DatabaseSync(file, { readOnly: true });
    } catch {
      return null;
    }
    try {
      const session = db.prepare("SELECT cwd, model, started_at, last_activity_at FROM sessions WHERE id = ?").get(req.nativeId) as Record<string, unknown> | undefined;
      if (!session) return null;
      const folder = str(session.cwd);
      if (folder && path.resolve(folder) !== path.resolve(req.cwd)) return null;
      const fallback = (num(session.last_activity_at) ?? num(session.started_at) ?? 0) * 1000;
      const rows = db
        .prepare(
          `SELECT model, api_call_count, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                  estimated_cost_usd, actual_cost_usd, cost_status, first_seen, last_seen
             FROM session_model_usage WHERE session_id = ?`,
        )
        .all(req.nativeId) as Array<Record<string, unknown>>;
      const entries: UsageEntry[] = [];
      for (const row of rows) {
        const calls = Math.max(1, Math.round(num(row.api_call_count) ?? 0));
        const first = (num(row.first_seen) ?? 0) * 1000 || fallback;
        const last = Math.max(first, (num(row.last_seen) ?? 0) * 1000 || fallback);
        const input = num(row.input_tokens) ?? 0;
        const output = num(row.output_tokens) ?? 0;
        const cachedInput = num(row.cache_read_tokens) ?? 0;
        const cacheWrite = num(row.cache_write_tokens) ?? 0;
        const status = str(row.cost_status);
        const cost =
          status === "estimated"
            ? num(row.estimated_cost_usd)
            : status === "actual"
              ? (num(row.actual_cost_usd) ?? num(row.estimated_cost_usd))
              : status === "included"
                ? 0
                : null;
        const model = str(row.model) || str(session.model) || null;
        const split = (total: number, i: number) => (i === calls - 1 ? total - Math.floor(total / calls) * (calls - 1) : Math.floor(total / calls));
        for (let i = 0; i < calls; i++) {
          entries.push({
            at: calls === 1 ? first : first + ((last - first) * i) / (calls - 1),
            model,
            input: split(input, i),
            cachedInput: split(cachedInput, i),
            cacheWrite: split(cacheWrite, i),
            output: split(output, i),
            cost: cost === null ? null : cost / calls,
          });
        }
      }
      return entries;
    } catch {
      return null;
    } finally {
      db.close();
    }
  }

  /**
   * A session read from the home's state.db. Read-only, and only the columns the transcript needs:
   * this is the harness's own store, not a second one. Null when the row is missing or belongs to
   * another folder, so the manager's session-list guard still says that.
   *
   * `exact` is readTranscript's read with no gateway to ask: it answers only when these rows are exactly
   * what the gateway's transcript would be, so the two reads can be swapped without a chat changing.
   * Anything the gateway's display projection reshapes answers null instead: a compression lineage,
   * a folded row (compaction archives rows, removes them, or merges them), a typed row (steer,
   * skill invocation, hidden scaffolding — the projection unwraps or drops those), structured
   * content (attachments are rendered, not shown as JSON), codex commentary, or a chat longer than
   * this read's cap. The not-found fallback in readTranscript reads with `exact` off: a session the
   * gateway will not mount shows what the store has.
   */
  private async storedTranscript(req: { cwd: string; nativeId: string }, exact = false): Promise<{ messages: unknown[]; title: string | null } | null> {
    const file = path.join(await this.resolveAgentDir(), "state.db");
    let db: DatabaseSync;
    try {
      db = new DatabaseSync(file, { readOnly: true });
    } catch {
      return null;
    }
    try {
      const session = db.prepare("SELECT cwd, title FROM sessions WHERE id = ?").get(req.nativeId) as { cwd?: unknown; title?: unknown } | undefined;
      if (!session) return null;
      const folder = str(session.cwd);
      if (folder && path.resolve(folder) !== path.resolve(req.cwd)) return null;
      if (exact && !this.plainTranscript(db, req.nativeId)) return null;
      // Indexed on (session_id, id). Enough for a chat; a longer one is cut, as every other transcript read is.
      const rows = db.prepare(`SELECT id, role, content, tool_name, tool_call_id, tool_calls, reasoning, timestamp FROM messages WHERE session_id = ? AND active = 1 ORDER BY id LIMIT ${STORED_TRANSCRIPT_ROWS}`).all(req.nativeId) as Array<Record<string, unknown>>;
      // A tool row keeps no arguments of its own: the call's name and arguments sit on the assistant
      // row that made it, and both projections pair the two in row order. Without the pairing a tool
      // item loses its name, its argument summary and the paths it touched.
      const calls = new Map<string, { name: string; args: unknown }>();
      const messages: unknown[] = [];
      for (const row of rows) {
        if (str(row.role) === "assistant") for (const call of storedToolCalls(row.tool_calls)) calls.set(call.id, call);
        const call = str(row.role) === "tool" ? calls.get(str(row.tool_call_id)) : undefined;
        const name = call?.name || str(row.tool_name);
        messages.push({
          role: str(row.role),
          ...(row.content !== undefined ? { content: row.content } : {}),
          ...(typeof row.content === "string" && row.content ? { text: row.content } : {}),
          ...(name ? { name } : {}),
          ...(call && call.args !== undefined ? { args: call.args } : {}),
          ...(str(row.tool_call_id) ? { tool_call_id: str(row.tool_call_id) } : {}),
          ...(str(row.reasoning) ? { reasoning: str(row.reasoning) } : {}),
          ...(typeof row.timestamp === "number" ? { timestamp: row.timestamp } : {}),
          ...(typeof row.id === "number" ? { row_id: row.id } : {}),
        });
      }
      return { messages, title: str(session.title) || null };
    } catch {
      return null;
    } finally {
      db.close();
    }
  }

  /**
   * Whether this session's stored rows are the gateway's display transcript, row for row (the checks
   * `storedTranscript`'s `exact` path relies on). One aggregate inside one handle, so the fast path
   * costs two indexed reads, and a session it cannot vouch for is left to the gateway.
   */
  private plainTranscript(db: DatabaseSync, nativeId: string): boolean {
    // A store too old to carry the display columns cannot answer "would the gateway reshape this?":
    // the gateway read is the safe answer, and readTranscript's not-found fallback still reads plainly.
    try {
      // A compression child's display set is its whole lineage's rows, not this session's own.
      const session = db.prepare("SELECT parent_session_id FROM sessions WHERE id = ?").get(nativeId) as { parent_session_id?: unknown } | undefined;
      if (str(session?.parent_session_id)) return false;
      const row = db
        .prepare(
          `SELECT COUNT(*) AS total, SUM(active = 1) AS active,
                  SUM(COALESCE(compacted, 0) != 0 OR COALESCE(_compressed_summary, 0) != 0) AS folded,
                  SUM(display_kind IS NOT NULL OR display_metadata LIKE '%"model_only"%') AS typed,
                  SUM(role IN ('user', 'assistant') AND substr(content, 1, 1) = '[') AS structured,
                  SUM(codex_message_items IS NOT NULL) AS commentary
             FROM messages WHERE session_id = ?`,
        )
        .get(nativeId) as Record<string, unknown> | undefined;
      const total = num(row?.total) ?? 0;
      return (
        total <= STORED_TRANSCRIPT_ROWS &&
        (num(row?.active) ?? 0) === total &&
        !num(row?.folded) &&
        !num(row?.typed) &&
        !num(row?.structured) &&
        !num(row?.commentary)
      );
    } catch {
      return false;
    }
  }

  async listRecentSessions(limit: number): Promise<RecentNativeSession[]> {
    const rows = await this.rows(homedir());
    return rows
      .filter((row) => row.cwd)
      .sort((a, b) => (b.lastActive ?? 0) - (a.lastActive ?? 0))
      .slice(0, limit)
      .map((row) => ({ ...toSummary(row), cwd: row.cwd }));
  }

  async openChat(req: OpenChatRequest): Promise<LiveChat> {
    const chat = new HermesLiveChat(this, req.cwd);
    try {
      await chat.start(req.resumeNativeId ?? null);
    } catch (error) {
      await chat.dispose().catch(() => undefined);
      throw error;
    }
    return chat;
  }

  async shutdown(): Promise<void> {
    await Promise.allSettled([...liveLinks].map((link) => link.kill()));
  }
}
