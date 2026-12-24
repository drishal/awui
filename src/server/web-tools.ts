/**
 * Proxies the user's installed `pi-web-access` MCP server (dist/mcp-cli.js) over stdio,
 * one lazy child for the whole server, so every harness gets `web_search`, `fetch_content`
 * and `get_search_content` through awui's orchestration catalogue. Locating the package
 * and deciding which harnesses get the tools are pure functions; the class only owns the
 * child, bounded JSON-RPC lines, per-chat rate limits, concurrency and timeouts.
 */
import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import * as fs from "node:fs";
import path from "node:path";
import { ChatError } from "./chats/chat.js";
import { terminateChild } from "./harness/child-process.js";
import { PER_CHAT_ENV_KEYS } from "./platform-win.js";
import { piAgentDir } from "./book/service.js";
import { looksSecret } from "./book/privacy.js";
import type { UserConfig } from "./user-config.js";

/** How long one search or fetch may run before awui cancels it. */
export const WEB_TIMEOUT_MS = 30_000;
/** A batch call (several queries or URLs) gets twice as long. */
export const WEB_BATCH_TIMEOUT_MS = 60_000;
/** A child with no call for this long is stopped; the next call starts it again. */
export const WEB_IDLE_MS = 10 * 60_000;
/** Result text awui hands the model, past which the rest is cut with a note. */
export const WEB_MAX_RESULT_CHARS = 20_000;
export const WEB_MAX_QUERIES = 4;
export const WEB_MAX_URLS = 4;
/** Most web calls one chat may make a minute. */
export const WEB_RATE_PER_MINUTE = 20;
/** Most web calls the shared child runs at once; others queue within their timeout. */
export const WEB_MAX_CONCURRENT = 4;
/** One stdout line longer than this is not an MCP frame; the child is killed rather than buffered further. */
export const WEB_MAX_LINE_CHARS = 8 * 1024 * 1024;

const MCP_PROTOCOL_VERSION = "2025-06-18";
const INIT_TIMEOUT_MS = 10_000;
const CLIENT_NAME = "awui";
const CLIENT_VERSION = "1";

export type WebHarnessChoice = "auto" | "on" | "off";

/** The pi-web-access MCP entry script, or null when the package is not installed. */
export function findWebAccess(env: NodeJS.ProcessEnv, home: string): string | null {
  const override = env.AWUI_WEB_ACCESS?.trim();
  if (override) {
    const resolved = override.startsWith("~") ? path.join(home, override.slice(1)) : override;
    return fs.existsSync(resolved) ? resolved : null;
  }
  const agentDir = piAgentDir(env, home);
  for (const candidate of [path.join(agentDir, "npm", "node_modules", "pi-web-access", "dist", "mcp-cli.js"), path.join(agentDir, "node_modules", "pi-web-access", "dist", "mcp-cli.js")]) {
    if (fs.existsSync(candidate)) return candidate;
  }
  return null;
}

/** Whether Pi's own terminal has pi-web-access loaded: its settings.json lists it, or its npm folder exists. */
export function piHasWebAccess(env: NodeJS.ProcessEnv, home: string): boolean {
  const agentDir = piAgentDir(env, home);
  try {
    const raw = JSON.parse(fs.readFileSync(path.join(agentDir, "settings.json"), "utf8")) as { packages?: unknown };
    if (Array.isArray(raw.packages)) {
      for (const entry of raw.packages) {
        const name = typeof entry === "string" ? entry : typeof entry === "object" && entry !== null && typeof (entry as { source?: unknown }).source === "string" ? (entry as { source: string }).source : "";
        if (name === "npm:pi-web-access" || name === "pi-web-access" || name.startsWith("npm:pi-web-access@")) return true;
      }
    }
  } catch {
    // No readable settings.json: fall through to the npm folder.
  }
  return fs.existsSync(path.join(agentDir, "npm", "node_modules", "pi-web-access"));
}

/** Auto skips harnesses with their own web tools (and Pi when its package is loaded); overrides force on or off. */
export function webAllowed(harnessId: string, override: WebHarnessChoice | undefined, piHas: boolean): boolean {
  if (override === "on") return true;
  if (override === "off") return false;
  if (harnessId === "claude" || harnessId === "hermes" || harnessId === "opencode") return false;
  if (harnessId === "pi") return !piHas;
  return true;
}

/** Only http and https URLs are fetched; anything else is refused with one sentence. */
function checkedUrl(value: string): string {
  const url = value.trim();
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    throw new ChatError(400, "invalid_request", `Not a valid URL: ${value}`);
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") throw new ChatError(400, "invalid_request", `Only http and https URLs are allowed: ${value}`);
  return url;
}

/** What the MCP child receives: only the declared fields, validated and bounded. Also says whether the call is a batch. */
export function forwardWebArgs(tool: string, raw: Record<string, unknown>): { args: Record<string, unknown>; batch: boolean } {
  const out: Record<string, unknown> = {};
  const pick = (key: string) => {
    const value = raw[key];
    return value === undefined ? undefined : value;
  };
  if (tool === "web_search") {
    const query = pick("query");
    const queries = pick("queries");
    if (typeof query === "string" && query.trim()) out.query = query.trim();
    if (Array.isArray(queries) && queries.length > 0) {
      if (queries.length > WEB_MAX_QUERIES) throw new ChatError(400, "invalid_request", `At most ${WEB_MAX_QUERIES} queries per call`);
      const list = queries.map((q) => (typeof q === "string" ? q.trim() : "")).filter(Boolean);
      if (list.length !== queries.length) throw new ChatError(400, "invalid_request", "Each query must be a non-empty string");
      out.queries = list;
    }
    if (out.query === undefined && out.queries === undefined) throw new ChatError(400, "invalid_request", "web_search needs a query or queries");
    const numResults = pick("numResults");
    if (numResults !== undefined) {
      if (typeof numResults !== "number" || !Number.isInteger(numResults) || numResults < 1 || numResults > 20) throw new ChatError(400, "invalid_request", "numResults must be an integer from 1 to 20");
      out.numResults = numResults;
    }
    const recencyFilter = pick("recencyFilter");
    if (recencyFilter !== undefined) {
      if (!["day", "week", "month", "year"].includes(String(recencyFilter))) throw new ChatError(400, "invalid_request", "recencyFilter must be day, week, month, or year");
      out.recencyFilter = recencyFilter;
    }
    const domainFilter = pick("domainFilter");
    if (domainFilter !== undefined) {
      if (!Array.isArray(domainFilter) || domainFilter.length > 16 || domainFilter.some((d) => typeof d !== "string" || !d.trim())) throw new ChatError(400, "invalid_request", "domainFilter must be a short list of domains");
      out.domainFilter = domainFilter.map((d) => (d as string).trim());
    }
    return { args: out, batch: Array.isArray(out.queries) && out.queries.length > 1 };
  }
  if (tool === "fetch_content") {
    const url = pick("url");
    const urls = pick("urls");
    if (typeof url === "string" && url.trim()) out.url = checkedUrl(url);
    if (Array.isArray(urls) && urls.length > 0) {
      if (urls.length > WEB_MAX_URLS) throw new ChatError(400, "invalid_request", `At most ${WEB_MAX_URLS} URLs per call`);
      out.urls = urls.map((u) => (typeof u === "string" ? checkedUrl(u) : (() => { throw new ChatError(400, "invalid_request", "Each url must be a string"); })()));
    }
    if (out.url === undefined && out.urls === undefined) throw new ChatError(400, "invalid_request", "fetch_content needs a url or urls");
    const mode = pick("mode");
    if (mode !== undefined) {
      if (mode !== "readable" && mode !== "raw") throw new ChatError(400, "invalid_request", "mode must be readable or raw");
      out.mode = mode;
    }
    return { args: out, batch: Array.isArray(out.urls) && out.urls.length > 1 };
  }
  if (tool === "get_search_content") {
    const responseId = pick("responseId");
    if (typeof responseId !== "string" || !responseId.trim()) throw new ChatError(400, "invalid_request", "get_search_content needs a responseId");
    out.responseId = responseId.trim();
    const offset = pick("offset");
    if (offset !== undefined) {
      if (typeof offset !== "number" || !Number.isInteger(offset) || offset < 0) throw new ChatError(400, "invalid_request", "offset must be a non-negative integer");
      out.offset = offset;
    }
    const limit = pick("limit");
    if (limit !== undefined) {
      if (typeof limit !== "number" || !Number.isInteger(limit) || limit < 1) throw new ChatError(400, "invalid_request", "limit must be a positive integer");
      out.limit = Math.min(limit, WEB_MAX_RESULT_CHARS);
    }
    const findText = pick("findText");
    if (findText !== undefined) {
      if (typeof findText !== "string" || !findText.trim()) throw new ChatError(400, "invalid_request", "findText must be a non-empty string");
      out.findText = findText;
    }
    return { args: out, batch: false };
  }
  throw new ChatError(400, "unknown_tool", `No such web tool: ${tool}`);
}

/** The package's own reason for a failure: one short line, and none when it carries what looks like a key. */
function reasonOf(text: string): string {
  const reason = text.replace(/\s+/g, " ").trim().slice(0, 500);
  return !reason || looksSecret(reason) ? "no reason given" : reason;
}

/** Cut a result to the model's bound, saying it was cut. */
export function clipWebResult(text: string): string {
  if (text.length <= WEB_MAX_RESULT_CHARS) return text;
  return `${text.slice(0, WEB_MAX_RESULT_CHARS)}\n\n(cut at ${WEB_MAX_RESULT_CHARS} characters)`;
}

/** One child's pending request, as WebTools keeps it until its answer or timeout. */
interface PendingCall {
  resolve: (value: string) => void;
  reject: (error: Error) => void;
  timer: NodeJS.Timeout;
  tool: string;
}

interface RunningChild {
  proc: ChildProcessWithoutNullStreams;
  ready: Promise<void>;
  pending: Map<number, PendingCall>;
  buffer: string;
  dead: boolean;
  tooLong: boolean;
}

export interface WebToolsOptions {
  /** config.yml as it is now (re-read per request); undefined when no settings folder. */
  config: () => UserConfig | undefined;
  /** The server's startup environment; the child gets it minus AWUI_* and per-chat keys. */
  env: NodeJS.ProcessEnv;
  home: string;
  log?: (message: string) => void;
  /** Override the request timeout (tests use a few milliseconds instead of 30 s). */
  timeoutMs?: number;
  /** Override how long the child may take to answer the handshake (tests). */
  initTimeoutMs?: number;
  /** Override the batch request timeout (tests). */
  batchTimeoutMs?: number;
}

export class WebTools {
  private child: RunningChild | null = null;
  private counter = 1;
  private idleTimer: NodeJS.Timeout | null = null;
  private readonly rates = new Map<string, number[]>();
  private active = 0;
  private waiters: Array<{ resolve: () => void; timer: NodeJS.Timeout }> = [];
  private disposed = false;

  constructor(private readonly options: WebToolsOptions) {}

  enabled(): boolean {
    return this.options.config()?.memory?.web?.enabled === true;
  }

  /** The child script, or null when the package is absent. */
  find(): string | null {
    return findWebAccess(this.options.env, this.options.home);
  }

  /** Whether this harness is served the three web tools right now. */
  listed(harnessId: string): boolean {
    if (!this.enabled() || this.disposed) return false;
    if (!this.find()) return false;
    const override = this.options.config()?.memory?.web?.harnesses?.[harnessId];
    const piHas = harnessId === "pi" ? piHasWebAccess(this.options.env, this.options.home) : true;
    return webAllowed(harnessId, override, piHas);
  }

  /** Run one web tool call for a chat, bounded and clipped; resolves to the text the model reads. */
  async call(chatId: string, harnessId: string, tool: string, rawArgs: unknown): Promise<string> {
    if (!this.enabled()) throw new ChatError(409, "unsupported", "Web tools are off (config.yml's memory.web.enabled)");
    if (!this.find()) throw new ChatError(409, "unsupported", "Web tools need pi-web-access installed under the Pi agent folder");
    if (!this.listed(harnessId)) throw new ChatError(409, "unsupported", `Web tools are off for ${harnessId} (config.yml's memory.web.harnesses)`);
    this.countCall(chatId);
    const { args, batch } = forwardWebArgs(tool, typeof rawArgs === "object" && rawArgs !== null ? (rawArgs as Record<string, unknown>) : {});
    const timeoutMs = batch ? (this.options.batchTimeoutMs ?? WEB_BATCH_TIMEOUT_MS) : (this.options.timeoutMs ?? WEB_TIMEOUT_MS);
    const deadline = Date.now() + timeoutMs;
    await this.acquire(deadline);
    try {
      return await this.request(tool, args, deadline, timeoutMs);
    } finally {
      this.release();
    }
  }

  /** Stop the child and release timers; ends with the server. */
  async dispose(): Promise<void> {
    this.disposed = true;
    if (this.idleTimer) {
      clearTimeout(this.idleTimer);
      this.idleTimer = null;
    }
    for (const waiter of this.waiters.splice(0)) {
      clearTimeout(waiter.timer);
      waiter.resolve();
    }
    const child = this.child;
    this.child = null;
    if (child) {
      this.failChild(child, "Web tools stopped");
      await terminateChild(child.proc).catch(() => undefined);
    }
  }

  private countCall(chatId: string): void {
    const now = Date.now();
    const recent = (this.rates.get(chatId) ?? []).filter((at) => now - at < 60_000);
    if (recent.length >= WEB_RATE_PER_MINUTE) {
      this.rates.set(chatId, recent);
      const wait = Math.max(1, Math.ceil(((recent[0] ?? now) + 60_000 - now) / 1000));
      throw new ChatError(429, "too_many_calls", `This chat has made ${WEB_RATE_PER_MINUTE} web calls in the last minute; try again in ${wait}s`);
    }
    recent.push(now);
    this.rates.set(chatId, recent);
    if (this.rates.size > 200) for (const [id, times] of this.rates) if (!times.some((at) => now - at < 60_000)) this.rates.delete(id);
  }

  /** At most WEB_MAX_CONCURRENT calls run at once; the rest wait until a slot frees or their deadline passes. */
  private acquire(deadline: number): Promise<void> {
    if (this.active < WEB_MAX_CONCURRENT) {
      this.active += 1;
      return Promise.resolve();
    }
    return new Promise<void>((resolve, reject) => {
      const waiter = {
        resolve: () => {
          clearTimeout(waiter.timer);
          resolve();
        },
        timer: setTimeout(() => {
          this.waiters = this.waiters.filter((w) => w !== waiter);
          reject(new ChatError(504, "web_timeout", "Timed out waiting for a free web tools slot"));
        }, Math.max(1, deadline - Date.now())),
      };
      this.waiters.push(waiter);
    });
  }

  private release(): void {
    const next = this.waiters.shift();
    if (next) next.resolve();
    else this.active = Math.max(0, this.active - 1);
  }

  private childEnv(): NodeJS.ProcessEnv {
    const env: NodeJS.ProcessEnv = { ...this.options.env };
    // Never hand the child awui's own tokens or per-chat endpoint names.
    for (const key of Object.keys(env)) if (key.startsWith("AWUI_")) delete env[key];
    for (const key of PER_CHAT_ENV_KEYS) delete env[key];
    return env;
  }

  private startChild(script: string): RunningChild {
    const proc = spawn(process.execPath, [script], { stdio: ["pipe", "pipe", "pipe"], env: this.childEnv() });
    const pending = new Map<number, PendingCall>();
    let resolveReady!: () => void;
    let rejectReady!: (error: Error) => void;
    const ready = new Promise<void>((resolve, reject) => {
      resolveReady = resolve;
      rejectReady = reject;
    });
    void ready.catch(() => undefined);
    const child: RunningChild = { proc, ready, pending, buffer: "", dead: false, tooLong: false };
    this.child = child;
    // stderr is never kept or shown: the child may print configuration that names keys.
    proc.stderr.on("data", () => undefined);
    proc.stdin.on("error", () => undefined);
    proc.stdout.setEncoding("utf8");
    proc.stdout.on("data", (chunk: string) => {
      if (child.dead || child.tooLong) return;
      let start = 0;
      for (;;) {
        const at = chunk.indexOf("\n", start);
        child.buffer += chunk.slice(start, at < 0 ? chunk.length : at);
        if (child.buffer.length > WEB_MAX_LINE_CHARS) {
          child.tooLong = true;
          this.killTooLong(child);
          return;
        }
        if (at < 0) return;
        const line = child.buffer;
        child.buffer = "";
        start = at + 1;
        if (line.trim()) this.readLine(child, line);
      }
    });
    const onGone = () => {
      if (child.dead) return;
      child.dead = true;
      const message = "Web tools stopped unexpectedly; the next call starts them again.";
      rejectReady(new ChatError(502, "web_failed", message));
      this.failChild(child, message);
      if (this.child === child) this.child = null;
    };
    proc.once("error", onGone);
    proc.once("exit", onGone);
    // Handshake: initialize, then notifications/initialized; calls wait for this to settle.
    const initId = this.counter++;
    const timer = setTimeout(() => rejectReady(new ChatError(504, "web_timeout", "Web tools did not start in time")), this.options.initTimeoutMs ?? INIT_TIMEOUT_MS);
    pending.set(initId, {
      tool: "initialize",
      timer,
      reject: (error) => rejectReady(error instanceof ChatError ? error : new ChatError(502, "web_failed", error.message)),
      resolve: () => {
        clearTimeout(timer);
        try {
          proc.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" })}\n`);
        } catch {
          // The child is gone; its exit handler fails anything waiting.
        }
        resolveReady();
      },
    });
    this.write(child, { jsonrpc: "2.0", id: initId, method: "initialize", params: { protocolVersion: MCP_PROTOCOL_VERSION, capabilities: {}, clientInfo: { name: CLIENT_NAME, version: CLIENT_VERSION } } });
    return child;
  }

  private write(child: RunningChild, message: Record<string, unknown>): void {
    if (child.dead) throw new ChatError(502, "web_failed", "Web tools stopped unexpectedly; the next call starts them again.");
    child.proc.stdin.write(`${JSON.stringify(message)}\n`);
  }

  private readLine(child: RunningChild, line: string): void {
    let frame: { id?: unknown; result?: unknown; error?: unknown };
    try {
      frame = JSON.parse(line) as { id?: unknown; result?: unknown; error?: unknown };
    } catch {
      return;
    }
    if (typeof frame !== "object" || frame === null) return;
    const id = typeof frame.id === "number" ? frame.id : typeof frame.id === "string" && /^\d+$/.test(frame.id) ? Number(frame.id) : null;
    if (id === null) return;
    const entry = child.pending.get(id);
    if (!entry) return;
    child.pending.delete(id);
    clearTimeout(entry.timer);
    if (frame.error !== undefined) {
      const message = typeof frame.error === "object" && frame.error !== null && typeof (frame.error as { message?: unknown }).message === "string" ? (frame.error as { message: string }).message : "unknown error";
      entry.reject(new ChatError(502, "web_failed", `Web tool ${entry.tool} failed: ${reasonOf(message)}`));
      return;
    }
    const result = typeof frame.result === "object" && frame.result !== null ? (frame.result as { content?: unknown; isError?: boolean }) : {};
    const parts = Array.isArray(result.content) ? result.content.filter((p): p is { type: string; text: string } => typeof p === "object" && p !== null && (p as { type?: unknown }).type === "text" && typeof (p as { text?: unknown }).text === "string").map((p) => p.text) : [];
    const text = parts.join("\n");
    if (result.isError === true) {
      entry.reject(new ChatError(502, "web_failed", `${entry.tool} failed: ${reasonOf(text)}`));
      return;
    }
    entry.resolve(text);
  }

  /** Fail every pending request with one plain sentence (never the child's stderr or env). */
  private failChild(child: RunningChild, message: string): void {
    for (const [id, entry] of child.pending) {
      child.pending.delete(id);
      clearTimeout(entry.timer);
      entry.reject(new ChatError(502, "web_failed", message));
    }
  }

  private killTooLong(child: RunningChild): void {
    const message = `Web tools wrote a line over ${WEB_MAX_LINE_CHARS} characters and were stopped; the next call starts them again.`;
    this.failChild(child, message);
    if (this.child === child) this.child = null;
    void terminateChild(child.proc).catch(() => undefined);
  }

  private async ensureChild(): Promise<RunningChild> {
    if (this.disposed) throw new ChatError(409, "unsupported", "Web tools are stopped");
    const script = this.find();
    if (!script) throw new ChatError(409, "unsupported", "Web tools need pi-web-access installed under the Pi agent folder");
    if (this.idleTimer) {
      clearTimeout(this.idleTimer);
      this.idleTimer = null;
    }
    let child = this.child;
    if (!child || child.dead) child = this.startChild(script);
    try {
      await child.ready;
    } catch (error) {
      // A child that never answered the handshake is not kept: the next call starts a fresh one.
      if (this.child === child) this.child = null;
      void terminateChild(child.proc).catch(() => undefined);
      throw error;
    }
    return child;
  }

  private scheduleIdle(): void {
    if (this.idleTimer) clearTimeout(this.idleTimer);
    this.idleTimer = setTimeout(() => {
      this.idleTimer = null;
      const child = this.child;
      if (!child || child.pending.size > 0 || this.active > 0) return;
      this.child = null;
      this.failChild(child, "Web tools went idle and stopped; the next call starts them again.");
      void terminateChild(child.proc).catch(() => undefined);
    }, WEB_IDLE_MS);
    this.idleTimer.unref?.();
  }

  private async request(tool: string, args: Record<string, unknown>, deadline: number, timeoutMs: number): Promise<string> {
    const child = await this.ensureChild();
    const remaining = Math.max(1, deadline - Date.now());
    const id = this.counter++;
    return await new Promise<string>((resolve, reject) => {
      const timer = setTimeout(() => {
        if (!child.pending.has(id)) return;
        child.pending.delete(id);
        try {
          if (!child.dead) this.write(child, { jsonrpc: "2.0", method: "notifications/cancelled", params: { requestId: id, reason: "timeout" } });
        } catch {
          // The child is gone; the timeout still settles this call.
        }
        this.scheduleIdle();
        reject(new ChatError(504, "web_timeout", `${tool} timed out after ${Math.round(timeoutMs / 1000)} s`));
      }, remaining);
      child.pending.set(id, {
        tool,
        timer,
        resolve: (text) => {
          this.scheduleIdle();
          resolve(clipWebResult(text));
        },
        reject: (error) => {
          this.scheduleIdle();
          reject(error);
        },
      });
      try {
        this.write(child, { jsonrpc: "2.0", id, method: "tools/call", params: { name: tool, arguments: args } });
      } catch (error) {
        child.pending.delete(id);
        clearTimeout(timer);
        reject(error instanceof Error ? error : new Error(String(error)));
      }
    });
  }
}
