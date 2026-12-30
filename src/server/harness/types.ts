// The server-side harness contract. Routes, the chat manager, and tests talk
// only to these types; SDK- or protocol-specific shapes stay inside adapters.
import type {
  BackgroundJob,
  BranchInfo,
  AgentInfo,
  ChatConfig,
  ChatItem,
  ConfigPatch,
  ContextUsage,
  HarnessCapabilities,
  HarnessId,
  ImageAttachment,
  HtmlRenderRef,
  ImageRef,
  InteractionAnswer,
  InteractionRequest,
  LimitAccount,
  ModelInfo,
  PermissionModeInfo,
  NoticeAction,
  QueueState,
  SlashCommand,
  SubagentRun,
  TodoItem,
  ToolKind,
  ScriptCall,
  ScriptInfo,
  ToolResultFacts,
  OauthAccountChoice,
} from "../../shared/protocol.js";

import type { HandoffSeed } from "./handoff.js";
import type { AgentReport } from "./subagents.js";

export interface HarnessDiscovery {
  available: boolean;
  /** Short and comparable (versionLabel): 1.0.2, 2026.9.24. */
  version?: string;
  /** The CLI's full version line, when it says more. */
  versionDetail?: string;
  reason?: string;
  warnings: string[];
  overrides: Record<string, "set" | "unset">;
}

export interface NativeSessionSummary {
  /** Adapter-native, opaque to everything outside the adapter. */
  nativeId: string;
  title: string;
  updatedAt: Date | null;
  messageCount?: number;
}

/** One model call's tokens, as the provider reported them. */
export interface StepUsage {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
}

/** Session totals the harness keeps (Pi getSessionStats, omp get_session_stats). */
export interface HarnessUsage {
  turns: number;
  steps: number;
  input: number;
  cachedInput: number;
  cacheWrite: number;
  output: number;
  cost: number | null;
  /** How long the provider keeps this session's cached prompt prefix (Claude Code's 5m or 1h), when it says. */
  promptCacheTtlMs?: number;
  /** When that prefix runs out: the last request's time plus the lifetime (epoch ms). */
  promptCacheExpiresAt?: number;
}

export interface RecentNativeSession extends NativeSessionSummary {
  /** The project the session belongs to. */
  cwd: string;
}

/** One model call's tokens, from a session's file. */
export interface UsageEntry {
  /** Epoch ms. */
  at: number;
  model: string | null;
  input: number;
  /** Input read from the provider's cache. */
  cachedInput: number;
  cacheWrite: number;
  output: number;
  /** USD, where the harness priced the call; null where it did not. */
  cost: number | null;
}

/**
 * How a harness's CLI is started, from config.yml's `harnesses:` block: the
 * executable (else its name on PATH) and arguments added to each live chat's
 * command line. A file setting, never the browser's: a command path is a
 * program the server runs.
 */
export interface HarnessLaunch {
  command?: string;
  args?: string[];
  /**
   * The whole environment the harness's children start from: the server's own with config.yml's `harnesses.<id>.env`
   * laid over it and pinned (platform-win.ts's withHarnessEnv), so a project's .envrc cannot move it. Absent: the
   * server's own.
   */
  env?: NodeJS.ProcessEnv;
}

export interface OpenChatRequest {
  cwd: string;
  /** Native id from this adapter's own listSessions(). */
  resumeNativeId?: string;
  /**
   * Extra environment for the spawned child, one variable pair per tool family:
   * AWUI_RENDER_URL/AWUI_RENDER_TOKEN arm awui's render tool, and
   * AWUI_ORCH_URL/AWUI_ORCH_TOKEN its orchestration tools (extension for
   * Pi/omp, MCP server for Claude). Absent or empty means the tool is not
   * wired for this chat.
   */
  toolEnv?: NodeJS.ProcessEnv;
  /**
   * Spawned for a task another agent delegated (an orchestration child), not by the user: a
   * harness that treats its own subagents differently then does so here too (Claude Code's
   * subagent prompt-cache lifetime).
   */
  delegated?: boolean;
  /**
   * Open the chat so that it cannot change anything: the writing and running tools are off, or the harness starts in
   * its read-only mode. For a chat the server drives with no one watching (a handoff's briefing writer). A harness
   * honours it only if it says `supportsReadOnlyOpen`; one that does not must never be opened with it.
   */
  readOnly?: boolean;
  /** Ask a harness that writes its own next-prompt suggestions (Claude Code) for them: a person's chat, with the setting on. */
  suggest?: boolean;
}

/** Normalized events every adapter emits. */
export type HarnessEvent =
  | { type: "user_message"; text: string; imageCount?: number; images?: ImageRef[]; command?: true; interjected?: boolean }
  | { type: "assistant_start"; model?: string }
  | { type: "assistant_delta"; field: "text" | "thinking"; delta: string }
  | { type: "assistant_end"; text: string; thinking: string; error?: string; usage?: StepUsage }
  /** A call began. Said again for one still running, it replaces what the row said: a harness that shows a call while its arguments are being written says it once more when they are whole. */
  | { type: "tool_start"; toolCallId: string; name: string; args: unknown; /** What the harness itself says the call is (ACP's kind, Codex's plan item), when it says so at the start. */ toolKind?: ToolKind; /** Static inner calls a script's source states (Codex's exec); the reducer merges them like Pi's record. */ script?: ScriptInfo }
  | { type: "tool_update"; toolCallId: string; output: string; details?: unknown; /** Leave the call's own output alone. A subagent's report can arrive after that result is already on the row. */ keepOutput?: boolean; /** The calls a script has made so far (Pi's codemode's live record), merged by id into what the row holds. */ script?: ScriptInfo }
  /** A call a script made from inside itself (Pi's nested `tool_execution_*` with a `parentToolCallId`), folded into that script's row, never a row of its own. */
  | { type: "script_call"; toolCallId: string; call: ScriptCall; /** Facts read from the inner result, applied to its caller, not a second top-level call. */ facts?: { todos?: TodoItem[]; todoSnapshot?: boolean; jobs?: BackgroundJob[]; /** The page an inner render call published. */ htmlRender?: HtmlRenderRef } }
  /** Background subagents reporting back (omp's async-result): which runs finished, and how. */
  | { type: "subagent_reports"; reports: AgentReport[] }
  /** Background jobs reporting in (omp's async-result, Claude's task_notification, bg_task's exit event): every call holding one shows it. */
  | { type: "job_reports"; jobs: BackgroundJob[] }
  /** A whole todo list the harness stated outside a tool call (an ACP agent's `plan` update, with its entries' statuses). */
  | { type: "todos"; todos: TodoItem[] }
  | {
      type: "tool_end";
      toolCallId: string;
      output: string;
      isError: boolean;
      /** A result's own pre-bound metadata is complete; no second harness-output cut applies. */
      truncated?: boolean;
      /** The result's structured side (Pi/omp `details`, Claude Code's tool_use_result): kept as the fallback for anything not yet normalized. */
      details?: unknown;
      /** What the result says, normalized by the adapter. The fold prefers it over `details`. */
      facts?: ToolResultFacts;
      /** What the harness says the call is, which wins over the name map. */
      toolKind?: ToolKind;
      /** Pictures the result carried (a read of a screenshot), already in the image store. */
      images?: ImageRef[];
    }
  | { type: "busy" }
  | { type: "settled" }
  /** The harness's own guess at the person's next prompt, sent after the run settled (Claude Code). */
  | { type: "prompt_suggestion"; text: string }
  | { type: "compacting"; active: boolean }
  | { type: "queue"; queue: QueueState }
  | { type: "notice"; level: "info" | "warning" | "error"; text: string; title?: string; detail?: string; /** The detail is Markdown (Hermes's MoA reference advice). */ detailFormat?: "markdown"; /** Awui's own line with one action (a hit budget): a harness never sends this. */ action?: NoticeAction; /** Say where it belongs instead of guessing from the status (a one-shot command's notice lands before its turn starts). */ ambient?: boolean; /** It woke an idle agent: the work after it is a turn of its own. */ wakes?: boolean }
  | { type: "config"; config: Partial<ChatConfig> }
  /** The adapter holds a newer context figure: ask it again (`getContextUsage`). */
  | { type: "context_changed" }
  | { type: "title"; title: string }
  | { type: "session"; nativeId: string }
  | { type: "request"; request: InteractionRequest }
  | { type: "request_cancelled"; requestId: string; outcome: string }
  | { type: "extension_status"; key: string; text: string | null }
  /** The subscription's rate limits, as the harness last heard them (Claude Code's rate_limit_event). */
  | { type: "limits"; account: LimitAccount }
  | { type: "fatal"; message: string };

export type HarnessEventListener = (event: HarnessEvent) => void;

export interface LiveChat {
  /** Known once the harness has assigned a session; stable afterwards. */
  readonly nativeId: string | null;
  /** Saved transcript already read for a resume. Reserve its writer while the harness starts. */
  readonly transcriptNativeId?: string;
  readonly title: string | null;
  /** True while the harness behind it is still starting (a resumed chat shown from its file). */
  readonly starting?: boolean;
  subscribe(listener: HarnessEventListener): () => void;
  /** Active branch only, rebuilt through the harness's public API. */
  history(): Promise<ChatItem[]>;
  getConfig(): Promise<ChatConfig>;
  /** Context window occupancy for the model in force, or null when the harness cannot tell. `quick`: asked in the middle of a run, so the total is enough where the parts cost a read of the whole session. */
  getContextUsage(quick?: boolean): Promise<ContextUsage | null>;
  /** Allowed credential index carried verbatim into native `/session pin`, an action scoped to this attached session. */
  pinAccount?(index: number): Promise<void>;
  /** Session token totals, or null when the harness cannot tell. */
  getUsage(): Promise<HarnessUsage | null>;
  /** The harness's own todo list, if it keeps one. */
  getTodos(): Promise<TodoItem[]>;
  /**
   * The model's guess at the person's next prompt, read off this session without adding to it; null for none.
   * Only a harness that can sample its own thread has it, and it costs one (cached) request.
   */
  suggestPrompt?(): Promise<string | null>;
  /** The "/" commands this session understands; sending "/name args" as a prompt runs one. */
  listCommands(): Promise<SlashCommand[]>;
  /** Resolves once the harness accepted the prompt; the run streams as events. */
  prompt(text: string, images?: ImageAttachment[]): Promise<void>;
  steer(text: string, images?: ImageAttachment[]): Promise<void>;
  /**
   * Drop user turn `turn` (1-based) and everything after it from the session,
   * then run `text` as the new turn, in this same session. Only harnesses with
   * capabilities.supportsRewind implement it.
   */
  rewind?(turn: number, text: string, images?: ImageAttachment[]): Promise<void>;
  followUp(text: string, images?: ImageAttachment[]): Promise<void>;
  /** Aborts the run, clears queues where supported, resolves when idle. */
  abort(): Promise<void>;
  /**
   * Take back every queued steering and follow-up message and queue these in
   * their place, in order (an edited or removed one). Text only: a queued
   * message's images do not survive. Only harnesses with
   * capabilities.supportsQueueEdit implement it.
   */
  replaceQueue?(queue: QueueState): Promise<void>;
  /** Model, primary agent, and thinking only while idle (Chat checks); a permission mode, on a harness that declares them, at any time. */
  setConfig(patch: ConfigPatch): Promise<void>;
  /** Drop cached models and primary agents so the next getConfig() reads the harness anew. */
  refreshModels(): Promise<void>;
  rename(name: string): Promise<void>;
  compact(instructions?: string): Promise<void>;
  /** Returns false when the request is unknown or already resolved. */
  answer(requestId: string, answer: InteractionAnswer): boolean;
  /**
   * A waiting `form` request's own HTML, for the opaque-origin page the person
   * fills in. Only harnesses that ask by form (omp's `ask`) implement it.
   */
  formHtml?(requestId: string): string | undefined;
  dispose(): Promise<void>;
  /**
   * Internal idle-resume check, asked before parking this chat: whether the harness can
   * reopen this session durably in this folder with no prompt and lose no work that lives
   * only in the child. Absent means false: an adapter opts in, never a CLI capability or
   * name check. A prompt to probe is never sent. A failed check refuses parking.
   */
  canPark?(cwd: string): Promise<boolean>;
}

export interface HarnessAdapter {
  readonly id: HarnessId;
  /** Whether idle child release may opt in to this adapter (absent: no). */
  readonly supportsIdleResume?: boolean;
  readonly displayName: string;
  readonly cliCommand: string;
  readonly capabilities: HarnessCapabilities;
  /** Its colour, one of HARNESS_ACCENTS; without one the registry assigns a free one. */
  readonly accent?: string;
  /** The built-in this is a named copy of (config.yml's `harnesses.instances`), set by the registry; absent for a built-in itself. */
  readonly baseId?: HarnessId;
  /** What to run in a terminal to log in to a provider, for the "No models" hint; without one the hint names no command. */
  readonly setupCommand?: string | undefined;
  discover(): Promise<HarnessDiscovery>;
  /** Why this harness cannot open the workspace, or null. */
  workspaceProblem(cwd: string): string | null;
  // Server-only path resolution; never serialized to the browser.
  resolveAgentDir(): Promise<string>;
  resolveSessionDir(cwd: string): Promise<string>;
  /** A harness's visible primary roles for the initial catalog (OpenCode plugins contribute them), if it exposes one. */
  listAgents?(cwd: string): Promise<AgentInfo[]>;
  listModels(cwd: string): Promise<ModelInfo[]>;
  /** Permission modes the adapter knows a chat can switch to. An open chat may narrow them for its model. */
  listPermissionModes?(): Promise<PermissionModeInfo[]>;
  /**
   * Drop what listModels has cached for `cwd`, so the next call asks the harness
   * again (a Refresh after logging into a provider). Only adapters that cache.
   */
  forgetModels?(cwd: string): void;
  listThinkingLevels(cwd: string): Promise<string[]>;
  /**
   * The model and thinking level a fresh chat in `cwd` would start on, so the
   * start screen can name the harness's own default instead of a generic
   * "Default model". Null when the harness does not expose one. Display only;
   * it never overrides an explicit pick.
   */
  defaultModel?(cwd: string): Promise<{ model: string; thinkingLevel: string | null } | null>;
  listSessions(cwd: string): Promise<NativeSessionSummary[]>;
  /** The newest sessions across every project, newest first. */
  listRecentSessions(limit: number): Promise<RecentNativeSession[]>;
  /**
   * Copy the session's conversation through its Nth user turn (1-based) into a
   * new session of the harness's own store, and return the new native id. The
   * copy is listed and resumable like any other session. Callers gate on
   * capabilities.supportsFork.
   */
  forkSession(req: { cwd: string; nativeId: string; throughTurns: number }): Promise<{ nativeId: string }>;
  /**
   * The branches of the session's tree, the active one first, as its file keeps them
   * (an edit or retry leaves the old path behind). Null when the file is not readable
   * here. Callers gate on capabilities.supportsBranches.
   */
  listBranches?(req: { cwd: string; nativeId: string }): Promise<BranchInfo[] | null>;
  /** A new session holding the path to `leafId`, resumable like any other; the source file is never touched. */
  forkBranch?(req: { cwd: string; nativeId: string; leafId: string }): Promise<{ nativeId: string }>;
  /**
   * Start a fresh session seeded with a portable transcript (cross-harness
   * handoff). Tool records arrive as plain transcript text, never live tool
   * state; the caller sends any draft as a normal turn afterwards. Returns the live
   * chat directly (unlike forkSession, the session is already open). Callers
   * gate on capabilities.supportsHandoff.
   */
  seedChat(req: { cwd: string; seed: HandoffSeed; /** Open the seeded chat so it cannot change anything (a side chat that must not touch the shared tree); said only to an adapter that declares supportsReadOnlyOpen. */ readOnly?: boolean; suggest?: boolean }): Promise<LiveChat>;
  openChat(req: OpenChatRequest): Promise<LiveChat>;
  /**
   * The session's transcript read straight from its file, without starting
   * the harness, so a resumed chat shows at once while the harness starts
   * behind it. Null when the session is not this project's (or has no file
   * yet). Harnesses whose history lives only behind their process omit it.
   */
  readTranscript?(req: { cwd: string; nativeId: string }): Promise<{ items: ChatItem[]; title: string | null } | null>;
  /**
   * What the session's file holds from before the compaction its transcript starts at (the notice stamped `at`), for a
   * harness whose transcript starts there. A harness that keeps the compaction in its place omits it.
   */
  readEarlier?(req: { cwd: string; nativeId: string; at: number | null }): Promise<ChatItem[] | null>;
  /**
   * The command (program and arguments, unquoted) that resumes this session
   * in the harness's own CLI when run from its project folder, for
   * capabilities.supportsResumeCommand. Null when nothing is saved to resume
   * yet, or the session is not this project's.
   */
  resumeCommand?(req: { cwd: string; nativeId: string }): Promise<string[] | null>;
  /**
   * Every model call a stored session made, with its tokens (side branches
   * too: what they spent was spent), read without starting the harness; for
   * usage across sessions. Null when the session cannot be read.
   */
  readUsage?(req: { cwd: string; nativeId: string }): Promise<UsageEntry[] | null>;
  usageLimits?(): Promise<LimitAccount[]>;
  /** Stored provider OAuth accounts as opaque provider/index pairs with no identity or token text. */
  accounts?(cwd: string): Promise<OauthAccountChoice[]>;
  /** Read or pin a live child session's own provider credential, e.g. omp's `/session pin`. */
  /**
   * Whether another process of this harness holds the session right now (omp's session
   * lease), so a resume here would make a second writer. False when it cannot tell.
   */
  heldElsewhere?(nativeId: string): Promise<boolean>;
  /** Kill helper processes; called on server shutdown. */
  /** Where a subagent's transcript lives when its result did not say (omp's runs; pi-subagents' background ones), or null. */
  subagentTranscriptFile?(chat: { nativeId: string; cwd: string }, run: SubagentRun): Promise<string | null>;
  /** A subagent's conversation where it lives behind the harness rather than in a file (OpenCode's child sessions), or null. */
  subagentTranscript?(chat: { nativeId: string; cwd: string }, run: SubagentRun): Promise<ChatItem[] | null>;
  shutdown(): Promise<void>;
}
