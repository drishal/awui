// Owns every live chat in this process and guarantees one live writer per
// native session: `harnessId + nativeId -> chatId`. Another terminal or
// process running the same harness is NOT locked out (documented in README).
import { randomBytes, randomUUID } from "node:crypto";
import { mkdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import type { ChatConfig, ChatLineage, DelegatedTaskView, InteractionRequest, LimitAccount, Plan, PushNote, SideChatSummary, WorkspaceInfo } from "../../shared/protocol.js";
import { DeferredLiveChat } from "../harness/deferred.js";
import type { HarnessAdapter, LiveChat } from "../harness/types.js";
import { Chat, ChatError, errorMessage, type ChatOwner, type SideAttachment } from "./chat.js";
import { ChatCheckpoints, type Checkpoints } from "../checkpoints.js";
import { prepareSpawnEnv } from "../direnv.js";
import { noteChatDisposed, noteSessionOfChat } from "../overview-events.js";
import { closeRenderPages } from "../render-browser.js";
import type { NormalizerService } from "../normalizer/service.js";
import { ORCH_INSTRUCTIONS, toolsForCaller } from "../orchestration/tools.js";
import type { BookService } from "../book/service.js";
import type { WebTools } from "../web-tools.js";
import { RENDER_INSTRUCTIONS, RENDER_TOOLS } from "../../shared/render-tools.js";

const IDLE_DISPOSE_MS = 30 * 60_000;
const REAP_INTERVAL_MS = 60_000;
/**
 * How long a chat's orchestration token works: long enough for a day's work, short
 * enough that a leaked one goes stale. Restarting the chat (a resume) mints a new one,
 * and an expired token answers a clear error rather than silently failing tool calls.
 */
const ORCH_TOKEN_TTL_MS = 12 * 60 * 60_000;

/** One tool family's token and the environment that carries it to the child. */
interface ChatTools {
  token: string;
  env: NodeJS.ProcessEnv;
}

/**
 * The bot a chat starts or continues as: its tag, its per-send contract, and whether it dispatches.
 * The tag and the contract travel separately: a delegated child is tagged as its caller's work and
 * carries the target bot's contract, or none.
 */
export interface BotAttachment {
  id: string;
  /**
   * The profile's hidden envelope, re-stated on every send. Absent for a chat that is only tagged with
   * a bot: a delegated child's brief is its own task, so no bot's instructions reach it, and a harness
   * or shared-profile target names no bot to have any.
   */
  contract?: string;
  /** A dispatcher bot's threads get the orchestration tools, even on a read-only harness. */
  dispatcher?: boolean;
}

function key(harnessId: string, nativeId: string): string {
  return `${harnessId}\u0000${nativeId}`;
}

/** Write the catalogue a Pi/omp extension registers synchronously at load, before the child starts. */
function writeToolCatalogue(file: string, document: unknown): boolean {
  try {
    mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
    const tmp = `${file}.${process.pid}.${randomUUID()}.tmp`;
    try {
      writeFileSync(tmp, JSON.stringify(document), { mode: 0o600 });
      renameSync(tmp, file);
    } catch (error) {
      rmSync(tmp, { force: true });
      throw error;
    }
    return true;
  } catch {
    return false;
  }
}

/**
 * Both tool families' variables as one environment for the spawn; nothing at all when neither is wired. While awui
 * serves the memory book, pi's own pi-book extension stays off in its children: two recalls would say the notes twice.
 */
function toolEnvFor(tools: { render?: ChatTools; orchestration?: ChatTools } | undefined, memory: boolean): NodeJS.ProcessEnv | undefined {
  const env = { ...tools?.render?.env, ...tools?.orchestration?.env, ...(memory ? { PI_BOOK: "off" } : {}) };
  return Object.keys(env).length > 0 ? env : undefined;
}

/**
 * Put a reopened harness back in the permission mode the person picked, before any prompt can reach it. A mode the
 * harness no longer offers, or refuses (an organisation's policy), leaves it in its own: the picker shows which.
 */
async function restoreMode(live: LiveChat, mode: string | null): Promise<void> {
  if (mode === null) return;
  const config = await live.getConfig().catch(() => null);
  if (!config?.permissionModes?.some((m) => m.id === mode) || config.permissionMode === mode) return;
  await live.setConfig({ permissionMode: mode }).catch(() => undefined);
}

export class ChatManager {
  private chats = new Map<string, Chat>();
  private bySession = new Map<string, string>();
  /** Each live chat's namespaced session as last claimed, so a replaced one is noticed. */
  private sessionOf = new Map<string, string>();
  private opening = new Map<string, Promise<Chat>>();
  /** Disposals still flushing checkpoints, by native key: a resume waits for them before opening again. */
  private closing = new Map<string, Promise<void>>();
  /** The one sweep in flight: a second tick shares it instead of overlapping the first. */
  private sweep: Promise<void> | null = null;
  /** Per-chat monotonic idle timestamp: initialized at successful open and reset on admitted commands, wake, run settle, work clearing. */
  private idleSince = new Map<string, number>();
  private reaper: NodeJS.Timeout;
  /** Any chat's harness reported its subscription limits. */
  onLimits?: (account: LimitAccount) => void;
  /** Return limits for this harness's own registry source, not a global wildcard. */
  limitedSources?: (source: string) => Promise<string[]>;
  checkpoints?: { service: Checkpoints; sessionsDir: string };
  /**
   * The optional tool-card normalizer (normalizer/service.ts). Stamped on every chat, which asks it
   * about each settled call the built-in parsers could not place; the service itself is the one place
   * that knows whether it is turned on and usable, so enabling it needs no chat reopened.
   */
  normalizer?: NormalizerService;
  /** A run started in any chat. */
  onRunStart?: (chat: Chat) => void;
  /**
   * The origin a chat's child POSTs its HTML page to (loopback). When set,
   * `toolsFor` mints each chat a token in `AWUI_RENDER_URL`/`AWUI_RENDER_TOKEN`
   * and stamps it on the chat, so a render POST can be matched back to its chat.
   * `catalogueFile` is written before the spawn and passed as `AWUI_RENDER_TOOLS_FILE`,
   * so the extension registers its tools synchronously at load.
   */
  render?: { baseUrl: string; catalogueFile?: string };
  /**
   * The origin a chat's child calls its orchestration tools on (loopback, as `render`
   * is). When set, every chat that may use them is spawned with its own token in
   * `AWUI_ORCH_URL`/`AWUI_ORCH_TOKEN`, stamped on the chat so a call names one chat.
   * `enabled` reads config.yml's switch at each spawn (index.ts), so turning it off leaves the
   * next child with no tools at all instead of tools that answer orch_off. `catalogueFile` is
   * written before the spawn and passed as `AWUI_ORCH_TOOLS_FILE`, so Pi/omp register the tools
   * synchronously at load rather than waiting for the fallback fetch.
   */
  orchestration?: { baseUrl: string; enabled?: () => boolean; catalogueFile?: string };
  /** The memory book (book/service.ts): a chat's first prompt recalls from it. The service knows whether it is on. */
  memory?: BookService;
  /** Whether chats offer a suggested next prompt (suggestion.ts); read per run, and at each spawn for a harness that writes its own. */
  suggestions?: () => boolean;
  /** The pi-web-access proxy (web-tools.ts): its three web tools are listed per harness at each spawn. */
  web?: WebTools;
  /** Any chat finished a run, failed, or asks for an answer. */
  onNews?: (chat: Chat, kind: PushNote["kind"], body: string, request?: InteractionRequest) => void;
  /** A chat went from running to idle: memory capture hooks here (never owner, side or purpose chats). */
  onSettled?: (chat: Chat) => void;
  /** A chat's chain reached a handoff step (Chat.onChainHandoff). */
  onChainHandoff?: Chat["onChainHandoff"];
  /**
   * The orchestration record a chat belongs to, as the orchestrator knows it: a delegated
   * child keeps its lineage chip across a reap or a restart, and a reopened parent its panel.
   */
  lineageFor?: (chat: Chat) => ChatLineage | undefined;
  /**
   * Whether a session is a delegated child's, for a resume: the chat does not exist yet, so its
   * lineage cannot be read, and the orchestrator's records are what know it.
   */
  delegatedSession?: (harnessId: string, nativeId: string) => boolean;
  /**
   * The saved bot profile a delegated child was given, if any: a resumed child re-attaches that
   * bot's contract, never the one its session is tagged with (its caller's). Null for a child whose
   * target named no saved profile, undefined for a session that is nobody's delegated child.
   */
  delegatedProfile?: (harnessId: string, nativeId: string) => string | null | undefined;
  tasksFor?: (chat: Chat) => DelegatedTaskView[];
  /** The one plan belonging to this chat's stable native session, if any. */
  planFor?: (chat: Chat) => Plan | null;
  /** A denial explanation belongs to this manager's delegated worker, not an arbitrary chat. */
  onDenied?: Chat["onDenied"];
  /**
   * A chat was registered (opened, created, or resumed). The orchestrator delivers reports still
   * owed to a parent here: they were written while it was closed, or by the process before this one.
   */
  onRegistered?: (chat: Chat) => void;
  /**
   * A chat has a native session, first or new: the side-chat store writes a pending record here
   * (S3), so ownership is durable the moment the harness names one.
   */
  onSessionOfChat?: (chat: Chat) => void;
  /** A run settled after a prompt it took: the place to check for a usage-limit stop. */
  onLimitSettled?: (chat: Chat) => void;
  /**
   * A live chat replaced its own native id (a harness /clear, /new, or a session-replacing
   * compaction). Records keyed by the old session follow it, or every side chat detaches.
   */
  onSessionChanged?: (chat: Chat, previousSessionId: string) => void;
  /** A structural change in any chat (a run, a title, a request, a tool call): what a side record tracks. */
  onStructural?: (chat: Chat) => void;
  /**
   * The side chats a parent's snapshot lists, and the session a resume of a side-owned one
   * carries: both answered by the side-chat store, which the manager does not own.
   */
  sideChatsFor?: (chat: Chat) => SideChatSummary[];
  sideForSession?: (harnessId: string, nativeId: string) => SideAttachment | undefined;
  /**
   * The bot a session already belongs to, if any: a resumed or restarted chat re-attaches it, so every send still
   * carries the contract even though the live chat was gone. The contract comes from the live profile when it still
   * exists; a deleted profile keeps its id so the tag stays.
   */
  botForSession?: (sessionId: string) => Promise<BotAttachment | undefined>;
  /** The permission mode a person last picked in a session (session-modes.ts): a reopened chat goes back to it before it takes a prompt. */
  modeForSession?: (sessionId: string) => string | null;
  /** A chat's kept mode changed: picked, or moved on from by the harness. */
  onKeptMode?: (chat: Chat) => void;
  /**
   * A session handed to a native CLI (handover.ts): the exact line that took it over.
   * A resume refuses it — whichever side path asked (a PR watch, a guest poll, a guest
   * message's release) — unless the caller is the owner's own reclaim, so the second
   * writer the lock exists to prevent cannot start from a route nobody watched.
   */
  handedOver?: (sessionId: string) => string | null;
  /**
   * The model list a resumed chat shows while its harness is still starting (the saved catalog's answer
   * for that harness and folder; null when there is none). Only the list: which model the session is on
   * is the harness's to say, so none is named until it is up.
   */
  placeholderConfig?: (adapterId: string, cwd: string) => Promise<ChatConfig | null>;
  /** A resumed chat's harness came up and listed its models: the catalog can keep them for the next resume's placeholder. */
  configLearned?: (adapterId: string, cwd: string, config: ChatConfig) => void;
  /**
   * Hibernation for idle finished chats. When set, the reaper parks (disposes) a chat that has
   * been hidden — unviewed and unread — past `afterMs`: its harness child goes, its session's
   * native id stays, and opening it again resumes the same native session. The hook records the
   * parked mark (session-marks.ts), so lists can say why the live chat is gone.
   */
  hibernate?: {
    /** Idle minutes threshold in epoch ms; 0 disables automatic child parking (and wins over maxLiveChats). */
    afterMs: number;
    /** Soft warm cap: release oldest safe idle children until this many remain (0 disables pressure eviction). */
    maxLiveChats?: number;
    /** Whether the minutes value was explicitly configured: allows early final removal at min(configured,30) min. */
    hibernateAfterExplicit?: boolean;
    /** Final automatic removal of a previously parked shell (or explicit early hibernation): sets the parked mark. */
    onParked?: (chat: Chat) => void;
  };
  /** Test-only sweep instrumentation: reasons and counts per sweep (never exposed on the API). */
  sweepStats?: Array<{ ageReleased: number; pressureReleased: number; finalRemoved: number }>;
  /** Test-injectable clock (monotonic idle timestamp and sweep share it); default Date.now. */
  clock: () => number = () => Date.now();

  constructor(private readonly idleDisposeMs = IDLE_DISPOSE_MS, private readonly reapIntervalMs = REAP_INTERVAL_MS) {
    this.reaper = setInterval(() => void this.reap(), this.reapIntervalMs);
    this.reaper.unref();
  }

  get(chatId: string): Chat {
    const chat = this.chats.get(chatId);
    if (!chat) throw new ChatError(404, "chat_not_found", "No such chat; it may have been closed");
    return chat;
  }

  /** The live chat, or undefined when it was closed: for callers that record a chat they do not own (a race's members). */
  peek(chatId: string): Chat | undefined {
    return this.chats.get(chatId);
  }

  /** The chat whose child was spawned with this render token, when one is live. */
  chatForRenderToken(token: string): Chat | undefined {
    for (const chat of this.chats.values()) {
      if (chat.render?.token === token) return chat;
    }
    return undefined;
  }
  /** The render family's environment, with its catalogue written before the spawn. */
  private renderToolEnv(surface: { baseUrl: string; catalogueFile?: string }, token: string): NodeJS.ProcessEnv {
    const catalogue = surface.catalogueFile && writeToolCatalogue(surface.catalogueFile, { tools: RENDER_TOOLS, instructions: RENDER_INSTRUCTIONS }) ? surface.catalogueFile : undefined;
    return { AWUI_RENDER_TOKEN: token, AWUI_RENDER_URL: `${surface.baseUrl}/api/render`, ...(catalogue ? { AWUI_RENDER_TOOLS_FILE: catalogue } : {}) };
  }

  /** Render alone for a Board-owned room: its other orchestration tools stay off. */
  private renderTools(adapter: HarnessAdapter): { render?: ChatTools; orchestration?: ChatTools } | undefined {
    if (!this.render || !adapter.capabilities.supportsHtmlRender) return undefined;
    const token = this.reserveRender(randomBytes(16).toString("hex"));
    return { render: { token, env: this.renderToolEnv(this.render, token) } };
  }

  /**
   * Tokens minted for a child that is still starting. The child's bridge fetches the tool catalogue
   * the moment it loads, before the chat exists to be stamped, so the catalogue (which names nothing
   * of any chat) is served to a reserved token too. A call still needs the stamped chat.
   */
  private readonly reservedOrch = new Map<string, number>();

  /** Whether this token was minted for a child that has not been stamped yet (or is live): enough to read the catalogue. */
  knowsOrchToken(token: string): boolean {
    const until = this.reservedOrch.get(token);
    if (until !== undefined && until > Date.now()) return true;
    return this.chatForOrchToken(token) !== undefined;
  }

  /** Render tokens for a child still starting, held as the orchestration ones are: an ACP harness (DSH) lists its MCP tools inside `session/new`, before the chat is stamped. */
  private readonly reservedRender = new Map<string, number>();

  private reserveRender(token: string): string {
    this.reservedRender.set(token, Date.now() + 60_000);
    for (const [held, until] of this.reservedRender) if (until <= Date.now()) this.reservedRender.delete(held);
    return token;
  }

  /** Whether this render token was minted for a child that has not been stamped yet (or is live): enough to read the catalogue. */
  knowsRenderToken(token: string): boolean {
    const until = this.reservedRender.get(token);
    if (until !== undefined && until > Date.now()) return true;
    return this.chatForRenderToken(token) !== undefined;
  }

  /** The chat whose child was spawned with this orchestration token, when one is live. */
  chatForOrchToken(token: string): Chat | undefined {
    for (const chat of this.chats.values()) {
      if (chat.orchestration?.token === token) return chat;
    }
    return undefined;
  }

  /**
   * The env a chat's child needs for its tools, and the token that stamps each family:
   * one random token per chat per family, so a call can be matched back to the chat that
   * spawned the caller. A family is left out when its origin is not wired, when the
   * adapter cannot host the tool, or (orchestration) when the harness is a read-only
   * surface that must never be armed with it — unless the chat is a dispatcher bot's
   * thread, which delegates to bots on any harness but still cannot write or execute.
   */
  private toolsFor(adapter: HarnessAdapter, opts?: { dispatcher?: boolean }): { render?: ChatTools; orchestration?: ChatTools } {
    const tools: { render?: ChatTools; orchestration?: ChatTools } = {};
    if (this.render && adapter.capabilities.supportsHtmlRender) {
      const token = this.reserveRender(randomBytes(16).toString("hex"));
      tools.render = { token, env: this.renderToolEnv(this.render, token) };
    }
    // Off in config.yml means no tools at all for the next child, not tools that can only say no.
    const surface = this.orchestration;
    if (surface && (surface.enabled?.() ?? true) && (!adapter.capabilities.readOnlyHarness || opts?.dispatcher === true)) {
      const token = randomBytes(16).toString("hex");
      const catalogue = surface.catalogueFile && writeToolCatalogue(surface.catalogueFile, { tools: toolsForCaller(false, "normal", this.memory?.enabled() ?? false, this.web?.listed(adapter.id) ?? false), instructions: ORCH_INSTRUCTIONS }) ? surface.catalogueFile : undefined;
      tools.orchestration = {
        token,
        env: { AWUI_ORCH_TOKEN: token, AWUI_ORCH_URL: `${surface.baseUrl}/api/orchestration`, ...(catalogue ? { AWUI_ORCH_TOOLS_FILE: catalogue } : {}) },
      };
      // Held for a minute: long enough for the child to start, short enough that a failed spawn leaves nothing.
      this.reservedOrch.set(token, Date.now() + 60_000);
      for (const [held, until] of this.reservedOrch) if (until <= Date.now()) this.reservedOrch.delete(held);
    }
    return tools;
  }

  /** Stamp the tokens on a chat whose child is running: how a call is matched back to it. */
  private stampTools(chat: Chat, tools: { render?: ChatTools; orchestration?: ChatTools } | undefined): void {
    if (!tools) return;
    if (tools.render) this.reservedRender.delete(tools.render.token);
    if (tools.render && this.render) chat.render = { token: tools.render.token, baseUrl: this.render.baseUrl };
    if (tools.orchestration) this.reservedOrch.delete(tools.orchestration.token);
    if (tools.orchestration && this.orchestration) chat.orchestration = { token: tools.orchestration.token, baseUrl: this.orchestration.baseUrl, expiresAt: Date.now() + ORCH_TOKEN_TTL_MS };
  }

  list(): Chat[] {
    return [...this.chats.values()];
  }

  /**
   * Re-state the hidden contract on every live thread that carries a bot tag. The contract is built
   * once when a thread opens, so a saved row, a Forget, the memory toggle, new instructions, or a
   * deleted profile would otherwise keep reaching an open thread as the text it opened with.
   * Every bot-tagged thread is refreshed, not only the changed bot's: a delegated child's contract
   * is its target's, so its tag names its caller and cannot scope the update. The text comes from
   * the same resolver a resume uses, so a child keeps its target's contract and a gone profile
   * keeps its tag.
   */
  async refreshBotContracts(): Promise<void> {
    const resolve = this.botForSession;
    if (!resolve) return;
    for (const chat of [...this.chats.values()]) {
      if (!chat.bot || !chat.sessionId) continue;
      const bot = await resolve(chat.sessionId).catch(() => undefined);
      if (bot) chat.bot = { ...bot };
    }
  }

  liveChatFor(harnessId: string, nativeId: string): Chat | undefined {
    const chatId = this.bySession.get(key(harnessId, nativeId));
    return chatId ? this.chats.get(chatId) : undefined;
  }

  private register(chat: Chat): void {
    this.chats.set(chat.chatId, chat);
    this.idleSince.set(chat.chatId, this.clock());
    chat.wakeFactory = () => this.openWake(chat);
    chat.onKeptMode = () => this.onKeptMode?.(chat);
    const dispose = chat.dispose.bind(chat);
    chat.dispose = (reason: string) => {
      const promise = dispose(reason);
      const k = chat.nativeId ? key(chat.harnessId, chat.nativeId) : null;
      if (k) {
        this.closing.set(k, promise);
        void promise.finally(() => {
          if (this.closing.get(k) === promise) this.closing.delete(k);
        }).catch(() => undefined);
      }
      return promise;
    };
    chat.onSession = (c) => this.claimSession(c);
    chat.onDisposed = (c) => this.forget(c);
    chat.onLimits = (account) => this.onLimits?.(account);
    if (this.limitedSources) chat.limitedFor = (source) => this.limitedSources?.(source) ?? Promise.resolve([]);
    chat.onNews = (c, kind, body, request) => this.onNews?.(c, kind, body, request);
    chat.onSettled = (c) => {
      this.noteActivity(c);
      if (!c.owner && !c.side && !c.purpose) this.onSettled?.(c);
    };
    chat.onWoke = (c) => this.noteActivity(c);
    chat.onCommand = (c) => this.noteActivity(c);
    chat.onDenied = (c, request, reason) => this.onDenied?.(c, request, reason);
    chat.onLimitSettled = (c) => this.onLimitSettled?.(c);
    chat.onRunStart = (c) => this.onRunStart?.(c);
    chat.onStructural = (c) => this.onStructural?.(c);
    chat.onChainHandoff = async (c, step, rest) => {
      if (!this.onChainHandoff) throw new Error("Handoffs cannot run here");
      await this.onChainHandoff(c, step, rest);
    };
    // A delegated child's lineage and a parent's task list live in the orchestrator's records,
    // not in the chat: stamp them here so a resumed chat shows what it is.
    chat.lineage = this.lineageFor?.(chat);
    if (this.tasksFor && this.tasksFor(chat).length > 0) chat.delegated = () => this.tasksFor?.(chat) ?? [];
    if (this.planFor && !chat.plan) chat.plan = () => this.planFor?.(chat) ?? null;
    // A parent lists its side chats from the store; a side chat has none of its own.
    if (this.sideChatsFor && !chat.side) chat.sideList = () => this.sideChatsFor?.(chat) ?? [];
    // Board-owned chats take no ordinary per-prompt checkpoints (a room-level design comes later),
    // and neither does a side thread: it is a look at one block, not a run whose files go back.
    if (this.normalizer) chat.normalizer = this.normalizer;
    chat.suggests = () => !chat.owner && !chat.side && !chat.purpose && !chat.lineage && this.suggestions?.() === true;
    chat.recall = (prompt) => this.memory?.recallFor(prompt, { cwd: chat.workspace.path, nativeId: chat.nativeId }) ?? "";
    if (this.checkpoints && !chat.owner && !chat.side && !chat.purpose) {
      chat.checkpoints = new ChatCheckpoints(this.checkpoints.service, chat, this.checkpoints.sessionsDir);
      void chat.checkpoints.start();
    }
    if (chat.nativeId) this.claimSession(chat);
    // Last, so whatever the chat reads from the records is already stamped on it.
    this.onRegistered?.(chat);
  }

  private claimSession(chat: Chat): void {
    if (!chat.nativeId) return;
    const k = key(chat.harnessId, chat.nativeId);
    const owner = this.bySession.get(k);
    if (owner && owner !== chat.chatId) {
      // Two live instances must never write one session file; close the newcomer.
      void chat.dispose("Session already open in another chat").catch(() => undefined);
      return;
    }
    // A chat can replace its own session (a harness /clear or /new, a session-replacing compaction):
    // the old key goes, and whatever was keyed by that session (a parent's side chats) follows.
    const sessionId = chat.sessionId;
    const previous = this.sessionOf.get(chat.chatId);
    if (previous && previous !== sessionId) {
      const prefix = `${chat.harnessId}:`;
      if (previous.startsWith(prefix)) this.bySession.delete(key(chat.harnessId, previous.slice(prefix.length)));
    }
    this.bySession.set(k, chat.chatId);
    if (sessionId) this.sessionOf.set(chat.chatId, sessionId);
    noteSessionOfChat(chat);
    this.onSessionOfChat?.(chat);
    if (sessionId && previous && previous !== sessionId) this.onSessionChanged?.(chat, previous);
  }

  private forget(chat: Chat): void {
    noteChatDisposed(chat);
    void closeRenderPages(chat.chatId);
    this.idleSince.delete(chat.chatId);
    this.chats.delete(chat.chatId);
    this.sessionOf.delete(chat.chatId);
    for (const [k, id] of this.bySession) if (id === chat.chatId) this.bySession.delete(k);
  }


  async create(adapter: HarnessAdapter, workspace: WorkspaceInfo, owner?: ChatOwner, spawn?: { delegated?: boolean; /** No awui tools (no render page, no delegating): for a chat the server drives itself. */ bare?: boolean; /** Nobody is at the composer (a routine's run): no next prompt is suggested. */ unattended?: boolean; /** Marks the chat as the server's own before anything can list it. */ purpose?: "handoff-writer" | "pr-writer"; /** Opened so it cannot change anything (OpenChatRequest.readOnly); only for an adapter that says supportsReadOnlyOpen. */ readOnly?: boolean; /** The chat is a side chat: attached before it is registered, and never given awui's tools. */ side?: SideAttachment; /** The chat starts as this bot profile: stamped before it is registered, so its session is tagged as it appears. */ bot?: BotAttachment }): Promise<Chat> {
    const problem = adapter.workspaceProblem(workspace.path);
    if (problem) throw new ChatError(422, "workspace_unsupported", problem);
    // A bare or side chat gets neither tool family. A Board room gets render only;
    // no orchestration or peer-owned token changes hands.
    const tools = owner?.kind === "room" ? this.renderTools(adapter) : owner || spawn?.bare || spawn?.side ? undefined : this.toolsFor(adapter, { dispatcher: spawn?.bot?.dispatcher === true });
    // Read-only is a harness's own mode, so only an adapter that declares it is ever opened with it.
    const readOnly = (spawn?.readOnly === true || spawn?.side?.readOnly === true) && adapter.capabilities.supportsReadOnlyOpen;
    const suggest = !owner && !spawn?.delegated && !spawn?.bare && !spawn?.side && !spawn?.unattended && this.suggestions?.() === true;
    let live;
    try {
      // The project's .envrc is evaluated off the event loop first; the spawn then finds it cached.
      await prepareSpawnEnv(workspace.path);
      live = await adapter.openChat({ cwd: workspace.path, toolEnv: toolEnvFor(tools, this.memory?.enabled() ?? false), ...(spawn?.delegated ? { delegated: true } : {}), ...(readOnly ? { readOnly: true } : {}), ...(suggest ? { suggest: true } : {}) });
    } catch (error) {
      throw new ChatError(502, "harness_init_failed", `${adapter.displayName} failed to start: ${errorMessage(error)}`);
    }
    const chat = await this.load(adapter, workspace, live, owner, spawn?.side);
    this.stampTools(chat, tools);
    // Before register: the chat's own session may already exist, and registering is what tags it.
    if (spawn?.bot) chat.bot = spawn.bot;
    if (spawn?.purpose) chat.purpose = spawn.purpose;
    this.register(chat);
    return chat;
  }

  /**
   * Register an already-open seeded chat (handoff target, or a side chat's seed). Unlike
   * create, the LiveChat arrives started; load still attaches history/config the same way.
   * A side attachment or a bot tag is set before register, so no list or checkpoint rule sees it
   * free, and the session is tagged as it appears — a copy keeps the chat it came from's bot.
   */
  async seedOpen(adapter: HarnessAdapter, workspace: WorkspaceInfo, live: LiveChat, options?: { side?: SideAttachment; /** The chat continues as this bot profile, as create's spawn does. */ bot?: BotAttachment }): Promise<Chat> {
    const problem = adapter.workspaceProblem(workspace.path);
    if (problem) throw new ChatError(422, "workspace_unsupported", problem);
    const chat = await this.load(adapter, workspace, live, undefined, options?.side);
    // Before register: registering is what tags the session, here and on a late native id.
    if (options?.bot) chat.bot = options.bot;
    this.register(chat);
    return chat;
  }

  /**
   * Build the chat from a started harness session. If that fails (a history too
   * big for the transport, say), the session is closed again rather than left
   * running with nothing attached to it.
   */
  private async load(adapter: HarnessAdapter, workspace: WorkspaceInfo, live: LiveChat, owner?: ChatOwner, side?: SideAttachment): Promise<Chat> {
    try {
      return await Chat.open(randomUUID(), adapter, workspace, live, owner, side);
    } catch (error) {
      await live.dispose().catch(() => undefined);
      throw new ChatError(502, "harness_load_failed", `${adapter.displayName} could not load this session: ${errorMessage(error)}`);
    }
  }

  /**
   * Open the session's one live chat, or hand back the one already open. A session
   * locked by a handover is refused here rather than in each caller: `reclaim` is the
   * owner's own resume after taking the lock, and nothing else passes it.
   */
  async resume(adapter: HarnessAdapter, workspace: WorkspaceInfo, nativeId: string, owner?: ChatOwner, options?: { reclaim?: boolean; /** No awui tools, as for a chat the server opened bare and is reopening. */ bare?: boolean; /** The session is a side chat's: attached before it is registered, and never given awui's tools. */ side?: SideAttachment; /** The chat continues as this bot profile, as create/seedOpen do. */ bot?: BotAttachment }): Promise<Chat> {
    const k = key(adapter.id, nativeId);
    // A close still flushing checkpoints would race the reopen: wait it out, then look again.
    const closing = this.closing.get(k);
    if (closing) await closing.catch(() => undefined);
    const existing = this.liveChatFor(adapter.id, nativeId);
    if (existing) return existing;
    const inFlight = this.opening.get(k);
    if (inFlight) return inFlight;
    // One live writer (rule 2): a session handed to a terminal CLI stays locked even when
    // the caller never asked about handovers, so a poll or a release cannot respawn it.
    if (options?.reclaim !== true) {
      const command = this.handedOver?.(`${adapter.id}:${nativeId}`) ?? null;
      if (command !== null) throw new ChatError(409, "session_handed", `This session was handed to a terminal (${command || "its command is no longer retained"}); reclaim it before resuming it here`);
    }
    const problem = adapter.workspaceProblem(workspace.path);
    if (problem) throw new ChatError(422, "workspace_unsupported", problem);
    const open = (async () => {
      // A Board room receives render only; a side
      // chat gets neither either: the read-only badge it carries must hold when the chat is reopened.
      // The store knows a session is a side chat's even when this call did not carry its attachment: such a
      // resume gets no tools either, so a reopen cannot quietly make a read-only side chat full-capability.
      const side = options?.side ?? this.sideForSession?.(adapter.id, nativeId);
      // The bot this session already belongs to, resolved before the tools: a resume/restart loses the
      // live chat, but the tag, the per-send contract, and the dispatcher flag must survive so a dispatcher
      // bot's thread is re-armed with the orchestration tools it was spawned with.
      const bot = options?.bot ?? await this.botForSession?.(`${adapter.id}:${nativeId}`);
      const tools = owner?.kind === "room" ? this.renderTools(adapter) : owner || options?.bare || side ? undefined : this.toolsFor(adapter, { dispatcher: bot?.dispatcher === true });
      // A resume is a chat restart, so its orchestration token is minted afresh with a new lifetime.
      // A delegated child's session is still one (the orchestrator's record names it), so the child
      // respawns the way it was spawned.
      const delegated = this.delegatedSession?.(adapter.id, nativeId) === true;
      // Read-only is re-applied on every open, deferred included: only an adapter that declares it gets it.
      const readOnly = side?.readOnly === true && adapter.capabilities.supportsReadOnlyOpen;
      const req = { cwd: workspace.path, resumeNativeId: nativeId, toolEnv: toolEnvFor(tools, this.memory?.enabled() ?? false), ...(delegated ? { delegated: true } : {}), ...(readOnly ? { readOnly: true } : {}), ...(!owner && !options?.bare && !side && !delegated && this.suggestions?.() ? { suggest: true } : {}) };
      // Never over a read-only open, which is a mode of its own, nor in a chat the server drives itself.
      const keptMode = owner || readOnly || options?.bare ? null : (this.modeForSession?.(`${adapter.id}:${nativeId}`) ?? null);
      // From the file when the adapter can read it: the chat shows now and the
      // harness starts behind it; the file read also proves the session is this project's.
      const transcript = adapter.readTranscript ? await adapter.readTranscript({ cwd: workspace.path, nativeId }).catch(() => null) : null;
      let live: LiveChat;
      if (transcript) {
        const placeholder = await this.placeholderConfig?.(adapter.id, workspace.path).catch(() => null);
        live = new DeferredLiveChat(nativeId, transcript, async () => {
          await prepareSpawnEnv(workspace.path);
          const real = await adapter.openChat(req);
          await restoreMode(real, keptMode);
          void real.getConfig().then((config) => this.configLearned?.(adapter.id, workspace.path, config), () => undefined);
          return real;
        }, (error) => `${adapter.displayName} failed to resume: ${errorMessage(error)}`, placeholder ?? null);
      } else {
        const known = await adapter.listSessions(workspace.path);
        if (!known.some((s) => s.nativeId === nativeId)) {
          throw new ChatError(404, "session_not_found", "That session is not in this workspace's session list");
        }
        try {
          await prepareSpawnEnv(workspace.path);
          live = await adapter.openChat(req);
          await restoreMode(live, keptMode);
        } catch (error) {
          throw new ChatError(502, "harness_init_failed", `${adapter.displayName} failed to resume: ${errorMessage(error)}`);
        }
      }
      const chat = await this.load(adapter, workspace, live, owner, side);
      this.stampTools(chat, tools);
      chat.hasToolEnvelope = tools !== undefined || owner?.kind === "room";
      // Re-attach the bot resolved above: the tag and the per-send contract must survive the restart.
      if (bot && !chat.bot) chat.bot = bot;
      chat.keptMode = keptMode;
      this.register(chat);
      return chat;
    })();
    this.opening.set(k, open);
    try {
      return await open;
    } finally {
      this.opening.delete(k);
    }
  }

  private reap(): Promise<void> {
    if (this.sweep) return this.sweep;
    this.sweep = this.reapNow().finally(() => {
      this.sweep = null;
    });
    return this.sweep;
  }

  /**
   * Reopen a parked shell's harness child directly: the same workspace checks, tool envelope,
   * read-only/delegated/suggest flags as a resume, but no new chat, id, claim or checkpoint setup.
   * Native store, handover and external lease are rechecked even though liveChatFor finds this shell.
   */
  private async openWake(chat: Chat): Promise<{ live: LiveChat; commit: () => void; abort: () => void }> {
    const adapter = chat.adapter;
    const nativeId = chat.nativeId;
    if (!nativeId) throw new ChatError(409, "not_started", "This chat has no saved session to reopen");
    const problem = adapter.workspaceProblem(chat.workspace.path);
    if (problem) throw new ChatError(422, "workspace_unsupported", problem);
    const sessionId = chat.sessionId ?? `${adapter.id}:${nativeId}`;
    const command = this.handedOver?.(sessionId) ?? null;
    if (command !== null) throw new ChatError(409, "session_handed", `This session was handed to a terminal (${command || "its command is no longer retained"}); reclaim it before resuming it here`);
    if (await adapter.heldElsewhere?.(nativeId)) {
      throw new ChatError(409, "session_held", `This session is open in another ${adapter.displayName}: close that one first, or opening it here would run a second ${adapter.displayName} on the same session`);
    }
    // Validate the native store still holds this session in this project before spawning.
    const transcript = adapter.readTranscript ? await adapter.readTranscript({ cwd: chat.workspace.path, nativeId }).catch(() => null) : null;
    if (!transcript) {
      const known = await adapter.listSessions(chat.workspace.path).catch(() => []);
      if (!known.some((s) => s.nativeId === nativeId)) throw new ChatError(404, "session_not_found", "That session is not in this workspace's session list");
    }
    const side = chat.side;
    const bot = chat.bot;
    const delegated = chat.lineage !== undefined || this.delegatedSession?.(adapter.id, nativeId) === true;
    const toolLess = Boolean(chat.owner || side) || (chat.hasToolEnvelope === false);
    const tools = toolLess ? undefined : this.toolsFor(adapter, { dispatcher: bot?.dispatcher === true });
    const readOnly = side?.readOnly === true && adapter.capabilities.supportsReadOnlyOpen;
    const req = {
      cwd: chat.workspace.path,
      resumeNativeId: nativeId,
      toolEnv: toolEnvFor(tools, this.memory?.enabled() ?? false),
      ...(delegated ? { delegated: true } : {}),
      ...(readOnly ? { readOnly: true } : {}),
      ...(!chat.owner && !side && !delegated && this.suggestions?.() ? { suggest: true } : {}),
    };
    const releaseReserved = () => {
      if (tools?.render) this.reservedRender.delete(tools.render.token);
      if (tools?.orchestration) this.reservedOrch.delete(tools.orchestration.token);
    };
    await prepareSpawnEnv(chat.workspace.path);
    let live: LiveChat;
    try {
      live = await adapter.openChat(req);
      if (!readOnly) await restoreMode(live, chat.keptMode);
    } catch (error) {
      releaseReserved();
      throw new ChatError(502, "harness_init_failed", `${adapter.displayName} failed to resume: ${errorMessage(error)}`);
    }
    return {
      live,
      commit: () => this.stampTools(chat, tools),
      abort: releaseReserved,
    };
  }

  /** Whether `chat` is still the one mapped in this manager, so a stale candidate is never disposed over its replacement. */
  private isCurrent(chat: Chat): boolean {
    if (this.chats.get(chat.chatId) !== chat) return false;
    if (chat.nativeId) return this.liveChatFor(chat.harnessId, chat.nativeId) === chat;
    return true;
  }

  private idleAgeOf(chat: Chat, now: number): number {
    const since = this.idleSince.get(chat.chatId) ?? chat.createdAt;
    return Math.max(0, now - since);
  }

  /** Reset a chat's monotonic idle timestamp (admitted child command, wake completion, actual run settle, work clearing). */
  noteActivity(chat: Chat, at = this.clock()): void {
    this.idleSince.set(chat.chatId, at);
  }

  /** Test helper: set a chat's monotonic idle timestamp. */
  setIdleSinceForTest(chatId: string, at: number): void {
    this.idleSince.set(chatId, at);
  }

  /** Refresh idle timestamps where outstanding work just cleared (checked each sweep, deterministic). */
  private refreshIdleTimestamps(now: number): void {
    for (const chat of this.chats.values()) {
      if (chat.hasOutstandingWork) {
        // While work is held, the idle clock is not running: keep the timestamp at now so the age starts when work ends.
        this.idleSince.set(chat.chatId, now);
      }
    }
  }

  /** Whether automatic release/park may touch this chat at all (policy enabled, provenance and adapter opt-in). */
  private parkEligible(chat: Chat): boolean {
    if (chat.owner || chat.purpose || chat.side || chat.lineage) return false;
    if (this.delegatedSession?.(chat.harnessId, chat.nativeId ?? "") === true) return false;
    const adapter = chat.adapter as { supportsIdleResume?: boolean };
    if (adapter.supportsIdleResume === false) return false;
    return true;
  }

  private async reapNow(): Promise<void> {
    const now = this.clock();
    const stats = { ageReleased: 0, pressureReleased: 0, finalRemoved: 0 };
    this.refreshIdleTimestamps(now);
    const surface = this.hibernate;
    const minutesMs = surface?.afterMs ?? 0;
    const policyOn = minutesMs > 0;

    // 1. Age-based release (only when hibernate_after_minutes > 0): park eligible idle chats past the threshold.
    if (policyOn) {
      const candidates = [...this.chats.values()]
        .filter((chat) => this.isCurrent(chat) && this.parkEligible(chat) && chat.status === "idle" && !chat.hasOutstandingWork && chat.hasLive && !chat.parked && this.idleAgeOf(chat, now) > minutesMs)
        .sort((a, b) => this.idleAgeOf(b, now) - this.idleAgeOf(a, now) || a.chatId.localeCompare(b.chatId));
      for (const chat of candidates) {
        if (!this.isCurrent(chat)) continue;
        const released = await chat.tryPark();
        if (released) stats.ageReleased += 1;
      }
    }

    // 2. Soft cap (only when policy enabled and maxLiveChats > 0; 0 hibernate minutes wins over any cap):
    // count ordinary attached runtimes including busy ones, release oldest safe idle ones >= 60 s idle until cap remains.
    const cap = surface?.maxLiveChats ?? 0;
    if (policyOn && cap > 0) {
      const ordinary = [...this.chats.values()].filter((chat) => this.isCurrent(chat) && !chat.owner && !chat.purpose && !chat.side && !chat.lineage && chat.hasLive && !chat.parked);
      let excess = ordinary.length - cap;
      if (excess > 0) {
        const oldest = ordinary
          .filter((chat) => this.parkEligible(chat) && chat.status === "idle" && !chat.hasOutstandingWork && this.idleAgeOf(chat, now) >= 60_000)
          .sort((a, b) => this.idleSince.get(a.chatId)! - this.idleSince.get(b.chatId)! || a.chatId.localeCompare(b.chatId));
        for (const chat of oldest) {
          if (excess <= 0) break;
          if (!this.isCurrent(chat) || chat.hasOutstandingWork) continue;
          const released = await chat.tryPark();
          if (released) {
            stats.pressureReleased += 1;
            excess -= 1;
          }
        }
      }
    }

    // 3. Final automatic removal: no subscribers continuously for 30 minutes since the later
    // of last disconnect and work ending (unviewedSince, which suspend clears and leave sets).
    // A parked shell starts no new 30-minute clock at park. Explicit positive minutes also permit
    // early removal at min(configured, 30) min for verified parkable chats only. True removal
    // sets the parked mark; a child release never does.
    const retentionMs = this.idleDisposeMs;
    const earlyMs = surface?.hibernateAfterExplicit && minutesMs > 0 ? Math.min(minutesMs, retentionMs) : retentionMs;
    for (const chat of [...this.chats.values()]) {
      if (!this.isCurrent(chat)) continue;
      if (chat.status === "disposed" || chat.subscriberCount > 0) continue;
      if (chat.hasOutstandingWork) continue;
      const unviewedFor = chat.unviewedSince === null ? 0 : now - chat.unviewedSince;
      const idleFor = chat.status === "idle" || chat.status === "error";
      // The earlier of continuous absence since the last disconnect and the idle age: the
      // existing 30-minute abandoned cleanup measures from the last disconnect or quiet end.
      const absenceMs = Math.min(unviewedFor, this.idleAgeOf(chat, now));
      const ordinary = idleFor && absenceMs > retentionMs;
      const early = idleFor && chat.parked && surface?.hibernateAfterExplicit === true && minutesMs > 0 && this.parkEligible(chat) && absenceMs > earlyMs;
      if (!ordinary && !early) continue;
      if (!this.isCurrent(chat) || chat.subscriberCount > 0 || chat.hasOutstandingWork) continue;
      const wasParked = chat.parked;
      try {
        await chat.dispose("Closed after being idle with no viewers");
      } catch {
        continue;
      }
      // Only true automatic removal of a parked shell / explicit early hibernation sets the mark.
      if (wasParked || early) {
        stats.finalRemoved += 1;
        surface?.onParked?.(chat);
      }
    }
    this.sweepStats?.push(stats);
  }

  async shutdown(): Promise<void> {
    clearInterval(this.reaper);
    await Promise.allSettled([...this.chats.values()].map((c) => c.dispose("Server shutting down")));
  }
}
