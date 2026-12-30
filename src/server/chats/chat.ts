// One live chat: owns the adapter's LiveChat, folds normalized harness events
// into display state, and fans out a replayable, monotonic event stream. The
// fold (EventReducer), the stream (EventLog), and model-call timing (Timing)
// are collaborators; Chat itself keeps the LiveChat binding and the commands.
import type {
  BackgroundJob,
  AssistantItem,
  ChainStep,
  ChatConfig,
  ChatEvent,
  ChatLineage,
  ChatItem,
  ChatSnapshot,
  ChatStatus,
  ConfigPatch,
  DelegatedTaskView,
  ContextPoint,
  ContextUsage,
  ImageAttachment,
  ImageRef,
  InteractionAnswer,
  InteractionRequest,
  OauthAccountChoice,
  LimitAccount,
  NoticeAction,
  NoticeItem,
  PushNote,
  QueueState,
  SendMode,
  SessionUsage,
  SideChatContextMode,
  SideChatStatus,
  SideChatSummary,
  SlashCommand,
  SubagentRun,
  TodoItem,
  ToolItem,
  ToolKind,
  WorkspaceInfo,
} from "../../shared/protocol.js";
import { MAX_CONTEXT_HISTORY } from "../../shared/protocol.js";
import { carryParts } from "../harness/context-reading.js";
import { promises as fs } from "node:fs";
import { boundText, categoryOf, editShape, exitCodeOf, extensionMessage, historyToItems, isObj, MAX_TOOL_ARGS_CHARS, NO_RESULT_TEXT, stringifyArgs, toolCategory, toolKindOf, toolPaths, toolSummary } from "../harness/agent-events.js";
import { argsDiff, resultDiff } from "../harness/tool-diff.js";
import { applyReports, detailReports, hasAgentCells, runsFromArgs, runsFromDetails, settledRuns, settleRuns, stopRuns, transcriptFile, transcriptRecords, type AgentReport } from "../harness/subagents.js";
import { JOBWATCH_ID, JobFollower } from "../harness/job-files.js";
import { applyJobReports, jobsFromCall, mergeCallJobs, mergeJob } from "../harness/jobs.js";
import { htmlRenderRef, isHtmlRenderCall, splitRenderMarker } from "../harness/render-token.js";
import { planFromArgs, planFromDetails } from "../harness/plans.js";
import { mergeScript, settleScript } from "../harness/codemode.js";
import { toolFacts } from "../../shared/output-facts.js";
import { earlierItems } from "../harness/earlier.js";
import { branchMessages } from "../harness/session-files.js";
import { rememberImage } from "../image-store.js";
import type { HarnessAdapter, HarnessEvent, HarnessUsage, LiveChat } from "../harness/types.js";
import type { Plan } from "../../shared/protocol.js";
import { QueueLinks } from "./queue-links.js";
import type { ChatCheckpoints, CheckpointHost } from "../checkpoints.js";
import { REWIND_COMMAND } from "../harness/rewind-extension.js";
import { SIDE_READ_ONLY_LINE } from "../harness/handoff.js";
import { CONTINUE_TEXT } from "../../shared/limit-stop.js";
import { offerableSuggestion } from "../suggestion.js";
import { ENVELOPE_BEGIN, memoryBlockOf, titleWithoutMemory, visibleOfEnvelope, visibleOfPrompt } from "../envelope.js";
import { approvalTimeoutReason, isDenial } from "../../shared/approval.js";
import { GATE_REQUEST_PREFIX } from "../orchestration/decisions.js";
import { MEM_REQUEST_PREFIX } from "../boards/bot-memory.js";
import { RTN_REQUEST_PREFIX } from "../orchestration/routine-propose.js";
import { noteChat, noteSessionOfChat } from "../overview-events.js";
import type { DecisionContext, NormalizerService, ToolDecisionPatch } from "../normalizer/service.js";
import type { ProgressRules } from "../normalizer/reader.js";

export class ChatError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    /** Extra machine-readable context for the client, under the answer's own `details` key: never a replacement for the message. */
    readonly details?: Record<string, unknown>,
  ) {
    super(message);
  }
}

/**
 * A chat opened from a transcript still carrying background work marked running. Jobs and agents whose
 * process died with the last harness generation do not resume; mark them stopped so the
 * status stack does not keep them ticking. A harness whose jobs live outside the process
 * passes `survivesRestart` and keeps its stored state; an `awui jobwatch` job runs in tmux
 * whatever the harness does (its own files say how it stands), and a pi-subagents run with
 * a `ref` is a process of its own.
 */
function reconcileLoadedJobs(item: ChatItem, survivesRestart: boolean): ChatItem {
  if (survivesRestart || item.kind !== "tool") return item;
  const lost = (job: BackgroundJob): boolean => job.status === "running" && !JOBWATCH_ID.test(job.id);
  return {
    ...item,
    ...(item.jobs ? { jobs: item.jobs.map((job) => (lost(job) ? { ...job, status: "stopped" as const, endedAt: job.endedAt ?? Date.now() } : job)) } : {}),
    ...(item.subagents ? { subagents: stopRuns(item.subagents, (run) => run.ref === undefined) } : {}),
  };
}

export interface ChatSubscriber {
  /** `json` is the event serialized, once for all of a chat's viewers (three tabs and a phone are four subscribers, one stringify). */
  send(id: number, event: ChatEvent, json: () => string): void;
  close(): void;
}

/**
 * Who owns a chat besides the user: Board's rooms drive harness sessions
 * through the manager like any chat — marked so ordinary surfaces (session
 * lists, search, usage, notifications, resume) can keep them out. Server-only;
 * it never reaches the browser. Only the room kind names its owner's own
 * records; the retained peer kind is read by those same surfaces for a chat an
 * older transport opened, and nothing creates one now.
 */
export type ChatOwner =
  | { kind: "room"; roomId: string; membershipId: string }
  | { kind: "peer"; peerId: string; peerName: string; remoteTaskId: string };

/**
 * What makes a chat a side chat, kept server-only: its own durable id, the parent's stable
 * native session, and how it was given that parent's context. The parent's live chat id is
 * here too, as a convenience that changes; the native session is the link that outlives it.
 */
export interface SideAttachment {
  /** The durable side id: the store's key, and what a discard names. */
  id: string;
  /** The parent's stable native session (`harnessId:nativeId`), which outlives the parent's chat id. */
  parentSessionId: string;
  /** The parent's live chat id while the parent is open; null once it is closed. */
  parentChatId: string | null;
  /** True only when the harness enforces read-only; a chat merely asked to change nothing says false. */
  readOnly: boolean;
  contextMode: SideChatContextMode;
  /** The parent turn this side chat was opened on (Ask about this turn); null for a slash-created one. */
  anchorTurn: number | null;
  /** How far into the parent it reads, as a fork counts user turns. */
  throughTurn: number;
  /** How many of its first prompts are the parent's, once they are in; null on a record older than this. */
  inheritedTurns: number | null;
  createdAt: number;
  /** A prompt-only chat's first tool call: its instruction alone no longer holds the worktree still. */
  toolActivity: boolean;
}

/**
 * What a side chat's own status says: a pending request first, then the live run, then what it
 * settled to. Shared with the store's record, so a row and the chat behind it never disagree.
 */
export function sideStatusOf(status: ChatStatus, asking: boolean): SideChatStatus {
  if (asking) return "needs_attention";
  if (status === "starting" || status === "running" || status === "stopping" || status === "compacting") return "running";
  if (status === "error") return "error";
  // Idle is the only other live state, and a closed chat cannot answer: both wait on the person.
  return status === "idle" ? "done" : "needs_attention";
}

/** Past this, a subagent transcript is read as its first and last halves. */
const MAX_TRANSCRIPT_BYTES = 8 * 1024 * 1024;

async function readEnds(file: string, size: number): Promise<string> {
  const half = MAX_TRANSCRIPT_BYTES / 2;
  const handle = await fs.open(file, "r");
  try {
    const head = Buffer.alloc(half);
    const tail = Buffer.alloc(half);
    await handle.read(head, 0, half, 0);
    await handle.read(tail, 0, half, size - half);
    // Cut lines are dropped by the JSONL readers.
    return `${head.toString("utf8")}\n${tail.toString("utf8")}`;
  } finally {
    await handle.close();
  }
}

const MAX_LOG_EVENTS = 5000;
/** A reconnect further behind than this (about half a minute of streaming) gets a snapshot instead of its frames. */
const MAX_REPLAY_FRAMES = 1000;
/** Serialized characters a reconnect may replay; a few large tool updates can outweigh the chat itself. */
const MAX_REPLAY_CHARS = 512 * 1024;
/** How many secret answers one chat keeps in memory, for refusing a memory edit that repeats one. */
const MAX_SECRET_ANSWERS = 8;
const DELTA_FLUSH_MS = 30;
/**
 * The number of attached streams is announced once it has held this long. A page that swaps one stream for another
 * (a reload, Make main) is seen twice until its old socket closes, and Chromium keeps a dropped one up to 5 s to drain it.
 */
const VIEWERS_DEBOUNCE_MS = 6000;

const SETTLE_TIMEOUT_MS = 20_000;

/**
 * Why a limited chat's chain waits. A handoff step is the exception: it copies the turns or writes a summary without
 * calling this chat's model, and "the plan ran out, carry on elsewhere" is a reason to queue one.
 */
const LIMITED_CHAIN = "The provider is limited";
const limitedChainReason = (accounts: readonly string[]): string => `${LIMITED_CHAIN} (${accounts.join(", ")}); queued work waits until expiry or manual Continue`;

export function namespacedSessionId(harnessId: string, nativeId: string | null): string | null {
  return nativeId ? `${harnessId}:${nativeId}` : null;
}

function describeAnswer(request: InteractionRequest, answer: InteractionAnswer): string {
  switch (answer.kind) {
    case "cancel":
      return "Dismissed";
    case "confirm":
      return answer.confirmed ? "Approved" : "Denied";
    case "select":
      return `Chose “${answer.value}”`;
    case "form":
      return "Submitted";
    default:
      return request.kind === "editor" ? "Edited" : "Answered";
  }
}

/**
 * Model timing, measured from the stream because no harness reports it: a
 * call's request starts at the prompt or the last tool result (the hand-off),
 * its first token is its first delta, and it ends at assistant_end.
 */
class Timing {
  private handoffAt = 0;
  private requestAt = 0;
  private firstTokenAt = 0;
  private llmMs = 0;
  private ttftMs = 0;
  private ttftCount = 0;
  private genMs = 0;
  private genTokens = 0;

  /** Close the previous hand-off: the next call's request starts here. */
  markHandoff(at = Date.now()): void {
    this.handoffAt = at;
  }

  /** A model call begins; time-to-first-token is measured once per call. */
  startRequest(at = Date.now()): void {
    this.requestAt = this.handoffAt || at;
    this.firstTokenAt = 0;
  }

  firstToken(at = Date.now()): void {
    if (!this.requestAt || this.firstTokenAt) return;
    this.firstTokenAt = at;
    this.ttftMs += at - this.requestAt;
    this.ttftCount += 1;
  }

  /** Close the current model call; `outputTokens` feeds tokens per second. */
  endStep(outputTokens: number, at = Date.now()): void {
    if (!this.requestAt) return;
    this.llmMs += at - this.requestAt;
    if (this.firstTokenAt && outputTokens > 0 && at > this.firstTokenAt) {
      this.genMs += at - this.firstTokenAt;
      this.genTokens += outputTokens;
    }
    this.requestAt = 0;
    this.firstTokenAt = 0;
    this.handoffAt = at;
  }

  /** The harness's usage plus the timing it never reports. */
  compose(harness: HarnessUsage | null): SessionUsage | null {
    if (!harness) return null;
    return {
      ...harness,
      llmMs: this.llmMs > 0 ? this.llmMs : null,
      ttftMs: this.ttftCount > 0 ? Math.round(this.ttftMs / this.ttftCount) : null,
      tokensPerSecond: this.genMs > 0 ? Math.round((this.genTokens / this.genMs) * 1000) : null,
    };
  }
}

/**
 * The replayable, monotonic ChatEvent stream: event ids, fan-out to
 * subscribers, and the replay window that lets a reconnecting stream catch up.
 */
export class EventLog {
  private entries: Array<{ id: number; event: ChatEvent; json: () => string }> = [];
  private nextEventId = 1;
  private subscribers = new Set<ChatSubscriber>();

  get lastEventId(): number {
    return this.nextEventId - 1;
  }

  get subscriberCount(): number {
    return this.subscribers.size;
  }

  record(event: ChatEvent): void {
    const id = this.nextEventId++;
    // A snapshot stands for everything before it, and each one copies every item:
    // keep only the newest, so the log holds at most one copy of the chat.
    // A stream further behind than it is sent a fresh snapshot, which is the same thing.
    if (event.type === "snapshot") this.entries = [];
    // Serialized once, when the first subscriber or replay asks for it.
    let text: string | undefined;
    const json = () => (text ??= JSON.stringify(event));
    this.entries.push({ id, event, json });
    if (this.entries.length > MAX_LOG_EVENTS) this.entries.splice(0, this.entries.length - MAX_LOG_EVENTS);
    for (const s of this.subscribers) s.send(id, event, json);
  }

  /**
   * Subscribe a stream. With a lastEventId still inside the replay window, and few enough
   * missed events, they are replayed; otherwise the subscriber gets a fresh snapshot.
   */
  subscribe(subscriber: ChatSubscriber, lastEventId: number | undefined, snapshot: () => ChatSnapshot): () => void {
    const oldest = this.entries[0]?.id ?? this.nextEventId;
    const canReplay = lastEventId !== undefined && lastEventId >= oldest - 1 && lastEventId <= this.nextEventId - 1;
    const missed = canReplay && this.nextEventId - 1 - lastEventId <= MAX_REPLAY_FRAMES ? this.entries.slice(lastEventId + 1 - oldest) : null;
    let chars = 0;
    if (missed?.every((entry) => (chars += entry.json().length) <= MAX_REPLAY_CHARS)) {
      for (const entry of missed) subscriber.send(entry.id, entry.event, entry.json);
    } else {
      const fresh: ChatEvent = { type: "snapshot", snapshot: snapshot() };
      subscriber.send(this.nextEventId - 1, fresh, () => JSON.stringify(fresh));
    }
    this.subscribers.add(subscriber);
    return () => this.subscribers.delete(subscriber);
  }

  /** Close every subscriber; the chat is going away. */
  closeAll(): void {
    for (const s of this.subscribers) s.close();
    this.subscribers.clear();
  }
}

/** A run's context is read as its calls end, at most this often: some harnesses count the session to answer. */
const CONTEXT_LIVE_MS = 3000;

/** What the event fold asks of the Chat around it: its side effects. */
interface ReducerEffects {
  /** The chat's current status (guards status transitions and notice ambience). */
  status(): ChatStatus;
  /** Move to a new status; the Chat emits the event and wakes settle waiters. */
  setStatus(status: ChatStatus): void;
  /** Re-read a derived view from the harness (best-effort). */
  refreshContext(settled?: boolean): void;
  /** The same in the middle of a run, a few seconds apart at most. */
  contextSoon(): void;
  refreshUsage(): void;
  refreshTodos(): void;
  /** A whole list the harness stated itself (an ACP agent's plan): show it now, not at the next refresh. */
  applyTodos(todos: TodoItem[]): void;
  /** A session id arrived from the harness: tell the manager. */
  sessionAssigned(): void;
  /** A call just settled and its row was streamed: the optional normalizer may add a decision to it later. */
  toolSettled(item: ToolItem): void;
  /** A running job prints lines no parser knows: how to read them, when a model may be asked. */
  progressRules(label: string, output: string): Promise<ProgressRules | null>;
}

/**
 * The event fold: normalized harness events into display state (items, queue,
 * pending requests, config, title, …) and the outbound ChatEvent stream, with
 * deltas coalesced per item/field and tool updates throttled to the next
 * flush. Side effects — status changes, refreshes, the manager hook — go
 * through `fx`; everything else lives and dies here.
 */
class EventReducer {
  items: ChatItem[] = [];
  queue: QueueState = { steering: [], followUp: [] };
  extensionStatus: Record<string, string> = {};
  title = "";
  nativeId: string | null;
  config: ChatConfig;

  private index = new Map<string, number>();
  private pending = new Map<string, InteractionRequest>();
  /** Running calls that are the render tool, decided from their raw args at tool_start. */
  private renderCalls = new Set<string>();
  /** Each running call's raw arguments: a background job's start is read from them with its result. */
  private toolArgs = new Map<string, unknown>();
  /** The family an adapter declared for a running call, which its later frames must not overwrite. */
  private toolKinds = new Map<string, ToolKind>();
  private counter = 0;
  /** This run's own prompt has echoed; a later user_message while the run goes is an interjection.
   *  The Chat resets it when a run starts (its setStatus). */
  runPromptSeen = false;
  steeringEcho?: string;
  /**
   * Sends waiting to be echoed that are not the user's own (delegation briefs, wakes, a
   * released guest message); each names the next user_message's provenance. Bounded, so a
   * lost echo cannot mark far later ones.
   */
  pendingSources: Array<"agent" | "guest"> = [];
  /** A steer accepted during this run opens an interjection; a follow-up drained into a new turn does not. */
  expectedMessage?: { text: string; mode: SendMode };
  private currentAssistant: string | null = null;
  private currentModel: string | undefined;
  private pendingDeltas: Array<{ itemId: string; field: "text" | "thinking" | "output"; append: string }> = [];
  private dirtyTools = new Set<string>();
  /** How many times the harness has said a run is going: a rejected prompt reads it to know the run is. */
  private busySignals = 0;
  /** A harness can compact the context inside a run and carry on; this remembers the run was going. */
  private ranBeforeCompact = false;
  private flushTimer: NodeJS.Timeout | null = null;
  /** Motion continuity: one queued row's own later user item, never inferred in the browser by matching text. */
  readonly queueLinks = new QueueLinks();

  constructor(
    private readonly log: EventLog,
    private readonly timing: Timing,
    private readonly harnessId: HarnessAdapter["id"],
    config: ChatConfig,
    nativeId: string | null,
    private readonly fx: ReducerEffects,
  ) {
    this.config = config;
    this.nativeId = nativeId;
  }

  get sessionId(): string | null {
    return namespacedSessionId(this.harnessId, this.nativeId);
  }

  /** Counts the harness saying a run is going (its `busy`), so a rejected prompt can tell. */
  busyCount(): number {
    return this.busySignals;
  }
  /** Drop user turn `turn` (1-based, commands not counted) and every item after it. */
  truncateBeforeUserTurn(turn: number): void {
    this.finishStreaming();
    let seen = 0;
    const cut = this.items.findIndex((i) => i.kind === "user" && !i.command && ++seen === turn);
    if (cut < 0) return;
    this.items = this.items.slice(0, cut);
    this.index = new Map(this.items.map((item, i) => [item.id, i]));
    if (this.recalledIn && !this.index.has(this.recalledIn)) this.recalledIn = null;
    this.currentAssistant = null;
    this.dirtyTools.clear();
  }

  /** The user item whose prompt carried the recalled notes the agent still has in context; null asks the next prompt for them. */
  recalledIn: string | null = null;

  /** Show what a prompt brought from the memory book, as pi-book's own recall row is shown (agent-events.ts). */
  private noteRecall(userId: string, sent: string, at?: number): void {
    const block = memoryBlockOf(sent);
    const row = block === null ? null : extensionMessage(undefined, block);
    if (!row) return;
    this.recalledIn = userId;
    // Named by its prompt: a reload draws the same row, and no counted id is taken from the harness's own.
    this.put({ kind: "notice", id: `${userId}-memory`, level: "info", ...row, ...(at !== undefined ? { at } : {}) });
  }

  /** Seed from the harness's stored history: its items and the title it knows. */
  load(items: ChatItem[], title: string | null): void {
    for (const item of items) {
      // The harness keeps what was sent, contract and all: a reload shows the user's own words,
      // exactly as the live echo did (envelope.ts).
      this.upsert(item.kind === "user" ? { ...item, text: visibleOfPrompt(item.text) } : item);
      this.noteLoadedId(item.id);
      if (item.kind === "user") this.noteRecall(item.id, item.text, item.at);
    }
    this.jobFiles.follow(items);
    const stored = this.titleOf(title);
    this.title = stored !== null && stored.trim().length > 0 ? stored : (this.firstUserText() ?? "");
  }

  /**
   * A title a hidden contract touched is no title: a harness that words one from the prompt's
   * own first characters carries only the contract's marker, and the user's words stand in.
   */
  private titleOf(text: string | null): string | null {
    if (text === null) return null;
    const visible = titleWithoutMemory(visibleOfEnvelope(text));
    return visible.includes(ENVELOPE_BEGIN) ? null : visible;
  }

  /**
   * History rows use the same `u1` / `a2` / `n3` ids `nextId` mints, and the
   * counter starts at zero. A prompt sent after a resume would otherwise reuse
   * `u1` and overwrite the first message in place, and the new thought would
   * land in the first assistant row, above that turn's tool calls.
   */
  private noteLoadedId(id: string): void {
    const match = /^[uan](\d+)$/.exec(id);
    if (!match) return;
    const n = Number(match[1]);
    if (Number.isSafeInteger(n) && n > this.counter) this.counter = n;
  }

  apply(event: HarnessEvent): void {
    switch (event.type) {
      case "user_message": {
        this.finishStreaming();
        // A steer echoes mid-run as an interjection. A queued follow-up opens a fresh prompt once the harness drains it.
        const interjected = this.runPromptSeen && !event.command && (event.interjected ??
          (this.steeringEcho === event.text || (this.expectedMessage?.mode === "steer" && this.expectedMessage.text === event.text)));
        this.steeringEcho = undefined;
        this.runPromptSeen = true;
        const expected = this.expectedMessage;
        if (!event.command) this.expectedMessage = undefined;
        // The oldest pending non-user mark names this one (a delegation brief, a wake
        // report, a guest release): its provenance, when there is one.
        const source = event.command ? undefined : this.pendingSources.shift();
        // A prompt that carried a hidden contract (a bot chat's profile, a delegation's assignment)
        // shows the words after it and nothing else: the contract is the agent's business, never the
        // transcript's, and an ordinary prompt is unchanged (envelope.ts).
        const visible = visibleOfPrompt(event.text);
        const queueId = event.command || (expected?.mode === "normal" && expected.text === event.text)
          ? undefined : this.queueLinks.userMessage(event.text, interjected ? "steering" : "followUp");
        const id = this.nextId("u");
        this.put({
          kind: "user",
          id,
          text: visible,
          ...(queueId ? { queueId } : {}),
          ...(event.imageCount ? { imageCount: event.imageCount } : {}),
          ...(event.images?.length ? { images: event.images } : {}),
          ...(event.command ? { command: true as const } : {}),
          ...(interjected ? { interjected: true as const } : {}),
          ...(source ? { source } : {}),
          at: Date.now(),
        });
        this.noteRecall(id, event.text, Date.now());
        if (!this.title && !event.command && visible.trim().length > 0) this.setTitle(visible.slice(0, 80));
        break;
      }
      case "assistant_start":
        this.finishStreaming();
        this.currentModel = event.model;
        this.timing.startRequest();
        break;
      case "assistant_delta": {
        this.timing.firstToken();
        const item = this.ensureAssistant();
        item[event.field] += event.delta;
        this.pendingDeltas.push({ itemId: item.id, field: event.field, append: event.delta });
        this.scheduleFlush();
        break;
      }
      case "assistant_end": {
        this.timing.endStep(event.usage?.output ?? 0);
        const existing = this.currentAssistant ? this.get(this.currentAssistant) : undefined;
        if (!existing && !event.text && !event.thinking && !event.error) {
          this.currentAssistant = null;
          break;
        }
        const item = existing && existing.kind === "assistant" ? existing : this.ensureAssistant();
        this.put({
          ...item,
          text: event.text || item.text,
          thinking: event.thinking || item.thinking,
          streaming: false,
          endedAt: Date.now(),
          ...(event.error ? { error: event.error } : {}),
        });
        this.currentAssistant = null;
        break;
      }
      case "tool_start": {
        // A call shown while its arguments were being written is said again as they arrive: the same row, not a new stretch.
        const shown = this.get(`t:${event.toolCallId}`);
        if (shown?.kind !== "tool" || shown.status !== "running") this.finishStreaming();
        // A harness that says what the call is (ACP's kind, Codex's plan item) wins over its name.
        const category = categoryOf(event.toolKind, event.name);
        // A write to a tool device (`write xd://render_html`) changes no file: no diff, no change count.
        const paths = toolPaths(event.args);
        const edits = (category === "edit" || category === "write") && paths.length > 0;
        const runs = category === "agent" ? runsFromArgs(event.args) : null;
        const plan = planFromArgs(event.name, event.args);
        const tool: ToolItem = {
          kind: "tool",
          id: `t:${event.toolCallId}`,
          name: event.name,
          args: event.toolKind === "script" && isObj(event.args) && typeof event.args.input === "string" ? boundText(event.args.input, MAX_TOOL_ARGS_CHARS).text : stringifyArgs(event.args, category === "edit" ? true : event.name === "codemode" || event.name === "eval" ? "code" : false),
          status: "running",
          output: "",
          truncated: false,
          category,
          summary: toolSummary(event.args, event.name),
          paths,
          ...(edits ? editShape(argsDiff(event.args), null) : {}),
          ...(runs ? { subagents: runs } : {}),
          ...(plan ? { plan } : {}),
          at: Date.now(),
        };
        // The row family from what the call already says; a result that settles it (a test run's
        // summary, a job) is read again at the end.
        if (event.script) {
          tool.script = mergeScript(tool.script, event.script);
          // An exec's `{input}` is implementation detail. Its literal inner call names what it does. An eval states no
          // call before it runs, only its title and language, which the row reads off the record.
          if (event.name !== "eval") {
            tool.summary = event.script.calls[0]?.summary ?? "Run a script";
            tool.paths = event.script.calls[0]?.paths ?? [];
          }
        }
        tool.toolKind = event.toolKind ?? toolKindOf(tool);
        if (isHtmlRenderCall(event.name, event.args)) this.renderCalls.add(event.toolCallId);
        this.toolArgs.set(event.toolCallId, event.args);
        if (event.toolKind) this.toolKinds.set(event.toolCallId, event.toolKind);
        this.put(tool);
        break;
      }
      case "tool_update": {
        const item = this.get(`t:${event.toolCallId}`);
        if (!item || item.kind !== "tool") break;
        // A subagent report after the call has returned must not wipe that result.
        const bounded = event.keepOutput ? null : boundText(event.output);
        // Subagent progress replaces the last snapshot (it is not a patch). An eval
        // call is not a delegation tool, but its cells carry the agents they spawned.
        const runs = event.details !== undefined && (item.category === "agent" || hasAgentCells(event.details)) ? runsFromDetails(event.toolCallId, event.details, item.subagents ?? null) : null;
        // A wait streams the jobs it waits on: their status, and omp's widget of their progress.
        const jobs = event.details !== undefined ? this.callJobs(item, event.details, event.keepOutput ? item.output : event.output) : null;
        // A script's record of the calls it has made so far (Pi's codemode), merged with what its calls' own events said.
        const script = event.script ? mergeScript(item.script, event.script) : null;
        const next: ToolItem = { ...item, ...(bounded ? { output: bounded.text, truncated: bounded.truncated } : {}), ...(runs ? { subagents: runs } : {}), ...(jobs ? { jobs } : {}), ...(script ? { script } : {}) };
        next.toolKind = this.toolKinds.get(event.toolCallId) ?? toolKindOf(next);
        this.upsert(next);
        this.dirtyTools.add(item.id);
        this.scheduleFlush();
        break;
      }
      case "script_call": {
        // A call a script made from inside it: a line in that script's row, never a row of its own.
        const item = this.get(`t:${event.toolCallId}`);
        if (!item || item.kind !== "tool") break;
        const next: ToolItem = { ...item, script: mergeScript(item.script, [event.call]) };
        if (event.facts?.jobs) next.jobs = mergeCallJobs(item.jobs, event.facts.jobs);
        if (event.facts?.htmlRender) next.htmlRender = event.facts.htmlRender;
        next.toolKind = this.toolKinds.get(event.toolCallId) ?? toolKindOf(next);
        this.upsert(next);
        this.dirtyTools.add(item.id);
        if (event.facts?.todoSnapshot) this.fx.applyTodos(event.facts.todos ?? []);
        if (event.call.status === "done" || event.call.status === "error") this.fx.refreshTodos();
        this.scheduleFlush();
        break;
      }
      case "tool_end": {
        this.timing.markHandoff();
        this.fx.contextSoon();
        const id = `t:${event.toolCallId}`;
        this.dirtyTools.delete(id);
        const item = this.get(id);
        // A render call publishes a page: its result's details carry the reference, and a
        // harness that keeps only the tool's text (omp's `write xd://render_html` device)
        // leaves that reference on the result's last line instead.
        const renderCall = this.renderCalls.delete(event.toolCallId);
        const marked = renderCall ? splitRenderMarker(event.output) : null;
        const bounded = "truncated" in event ? { text: event.output, truncated: event.truncated === true } : boundText(marked?.details ? marked.text : event.output);
        const base: ToolItem =
          item && item.kind === "tool"
            ? item
            : {
                kind: "tool",
                id,
                name: "tool",
                args: "",
                status: "running",
                output: "",
                truncated: event.truncated ?? false,
                category: "other",
                summary: "",
                paths: [],
              };
        const edits = (base.category === "edit" || base.category === "write") && base.paths.length > 0;
        // The harness's own diff beats the arguments' one; with neither, its output's own count. What an
        // adapter states as `facts` is read first, and the `details` shape-sniffing stays the fallback.
        // A call that is not an edit by name can still report one (Pi's codemode runs edits inside a script).
        const facts = event.facts;
        const reported = facts?.diff ?? (edits ? resultDiff(event.details, event.output) : null);
        // The result can name the files it changed when the call's arguments did not (a codemode script).
        const paths = facts?.paths && facts.paths.length > 0 ? [...new Set([...base.paths, ...facts.paths])] : null;
        const settled: ToolItem = { ...base, ...(paths ? { paths } : {}), ...(!edits && !reported ? {} : reported ? editShape(reported, null) : base.diff ? {} : editShape(null, bounded.text)) };
        // A result that arrives after the row was closed is the call's own answer: it did finish.
        delete settled.unfinished;
        if (settled.category === "agent" || (event.details !== undefined && hasAgentCells(event.details))) {
          const runs = runsFromDetails(event.toolCallId, event.details, settled.subagents ?? null);
          if (runs) settled.subagents = settleRuns(runs, event.output, event.isError);
        }
        // A render call publishes a page; its result's details carry the reference.
        const page = marked ? htmlRenderRef(event.details) ?? htmlRenderRef(marked.details) : undefined;
        // A failed edit keeps the diff it tried, but changed nothing to count.
        const { diffStat: _attempted, ...uncounted } = settled;
        // A shell call's exit rides on the item when the harness reported one (OpenCode and Codex do).
        const exitCode = settled.category === "command" ? (facts?.exitCode ?? exitCodeOf(event.details)) : null;
        const jobs = facts?.jobs !== undefined ? this.stampJobs(base, facts.jobs) : this.callJobs(base, event.details, event.output);
        // A harness that sends a plan as its own item (Codex's `plan`) hands it over in the result.
        const plan = settled.plan === undefined ? (facts?.plan ?? planFromDetails(event.details)) : null;
        // A list the result itself holds (Pi's todo details, ACP's plan entries) is the list, without a second ask.
        const todos = facts?.todos;
        const adapterKind = event.toolKind ?? this.toolKinds.get(event.toolCallId);
        this.toolArgs.delete(event.toolCallId);
        this.toolKinds.delete(event.toolCallId);
        const done: ToolItem = {
          ...(event.isError ? uncounted : settled),
          output: bounded.text,
          truncated: bounded.truncated,
          status: event.isError ? "error" : "done",
          endedAt: Date.now(),
          ...(page ? { htmlRender: page } : {}),
          ...(plan ? { plan } : {}),
          ...(exitCode !== null ? { exitCode } : {}),
          ...(jobs ? { jobs } : {}),
          ...(event.images && event.images.length > 0 ? { images: event.images } : {}),
        };
        // A script's calls: the result's record over what the live events said, none left running once it ended.
        const script = facts?.script ? mergeScript(base.script, facts.script) : base.script;
        if (script) done.script = settleScript(script);
        // The output sniffers run once, here: their candidates are the call's proposals, and a
        // complete tally settles the family the call started as (a command that ran a test suite).
        const parsed = toolFacts(done);
        if (parsed.candidates) done.candidates = parsed.candidates;
        done.toolKind = adapterKind ?? toolKindOf(done, parsed);
        this.put(done);
        // A wait that saw a job end tells the call that started it too.
        if (jobs) this.applyJobReports(jobs.filter((j) => j.status !== "running"));
        if (jobs) this.jobFiles.follow([done]);
        if (todos && todos.length > 0) this.fx.applyTodos(todos);
        else if (done.toolKind === "todo") this.fx.refreshTodos();
        // A wait or a proc read reports on background runs another call started.
        const reports = detailReports(event.details);
        if (reports.length > 0) this.applyReports(reports);
        // Last, once the row is folded and out: a decision patch re-puts it, so it must not overwrite a field.
        this.fx.toolSettled(done);
        break;
      }
      case "subagent_reports":
        this.applyReports(event.reports);
        break;
      case "job_reports":
        this.applyJobReports(event.jobs);
        break;
      case "todos":
        this.fx.applyTodos(event.todos);
        break;
      case "busy":
        this.busySignals++;
        if (this.fx.status() !== "stopping") this.fx.setStatus("running");
        break;
      case "settled":
        this.finishStreaming();
        this.closeRunningTools();
        this.ranBeforeCompact = false;
        if (this.fx.status() !== "error") this.fx.setStatus("idle");
        this.fx.refreshContext(true);
        this.fx.refreshUsage();
        this.fx.refreshTodos();
        break;
      case "compacting":
        if (event.active) {
          // pi compacts the context inside a run and carries on with it: remember the run was going,
          // since it sends no second start when the compaction ends.
          const at = this.fx.status();
          if (at !== "compacting") this.ranBeforeCompact = at === "running";
          this.fx.setStatus("compacting");
        } else {
          if (this.fx.status() === "compacting") this.fx.setStatus(this.ranBeforeCompact ? "running" : "idle");
          this.ranBeforeCompact = false;
          // The summary may have dropped the notes: the next prompt brings them again.
          this.recalledIn = null;
          this.fx.refreshContext(true);
        }
        break;
      case "queue":
        this.steeringEcho = this.queue.steering.length === event.queue.steering.length + 1 &&
          event.queue.steering.every((text, index) => text === this.queue.steering[index + 1]) ? this.queue.steering[0] : undefined;
        this.queue = this.queueLinks.sync(event.queue);
        this.emit({ type: "queue", queue: this.queue });
        break;
      case "notice":
        this.notice(event.level, event.text, event.ambient, { ...(event.title ? { title: event.title } : {}), ...(event.detail ? { detail: event.detail } : {}), ...(event.detailFormat ? { detailFormat: event.detailFormat } : {}), ...(event.action ? { action: event.action } : {}), ...(event.wakes ? { wakes: true } : {}) });
        break;
      case "config": {
        const model = this.config.model;
        this.config = { ...this.config, ...event.config };
        this.emit({ type: "config", config: this.config });
        // Another model is another window (a switch the harness made itself, or a pick it confirmed late).
        if (this.config.model !== model) this.fx.refreshContext();
        break;
      }
      case "context_changed":
        this.fx.refreshContext();
        break;
      case "title": {
        const title = this.titleOf(event.title);
        if (title !== null) this.setTitle(title);
        break;
      }
      case "session":
        if (this.nativeId !== event.nativeId) {
          this.nativeId = event.nativeId;
          this.fx.sessionAssigned();
          this.emit({ type: "title", title: this.title, sessionId: this.sessionId });
        }
        break;
      case "request":
        this.pending.set(event.request.id, event.request);
        this.put({ kind: "request", id: `r:${event.request.id}`, request: event.request });
        this.emit({ type: "request", request: event.request });
        break;
      case "request_cancelled":
        this.resolveRequest(event.requestId, event.outcome === "cancelled" ? "Cancelled" : event.outcome);
        break;
      case "extension_status":
        if (event.text === null) delete this.extensionStatus[event.key];
        else this.extensionStatus[event.key] = event.text;
        this.emit({ type: "extension_status", key: event.key, text: event.text });
        break;
      case "fatal":
        this.finishStreaming();
        for (const id of [...this.pending.keys()]) this.resolveRequest(id, "Cancelled");
        this.notice("error", event.message);
        this.fx.setStatus("error");
        break;
    }
  }

  /** Coalesce deltas per item/field and throttled tool updates into few events. */
  flushNow(): void {
    if (this.flushTimer) {
      clearTimeout(this.flushTimer);
      this.flushTimer = null;
    }
    const deltas = this.pendingDeltas;
    this.pendingDeltas = [];
    for (const d of deltas) this.log.record({ type: "delta", ...d });
    const tools = [...this.dirtyTools];
    this.dirtyTools.clear();
    for (const id of tools) {
      const item = this.get(id);
      if (item) this.log.record({ type: "item", item: { ...item } });
    }
  }

  emit(event: ChatEvent): void {
    if (event.type !== "delta") this.flushNow();
    this.log.record(event);
  }

  notice(level: "info" | "warning" | "error", text: string, ambient?: boolean, more: { title?: string; detail?: string; detailFormat?: "markdown"; chatId?: string; action?: NoticeAction; wakes?: boolean } = {}): void {
    const status = this.fx.status();
    const busy = status === "running" || status === "stopping" || status === "compacting";
    const between = ambient ?? !busy;
    this.put({
      kind: "notice",
      id: this.nextId("n"),
      level,
      text,
      ...(more.title ? { title: more.title } : {}),
      ...(more.detail ? { detail: more.detail } : {}),
      ...(more.detailFormat ? { detailFormat: more.detailFormat } : {}),
      ...(more.chatId ? { chatId: more.chatId } : {}),
      ...(more.action ? { action: more.action } : {}),
      ...(more.wakes ? { wakes: true } : {}),
      at: Date.now(),
      ...(between ? { ambient: true } : {}),
    });
  }

  setTitle(title: string): void {
    this.title = title;
    this.emit({ type: "title", title, sessionId: this.sessionId });
  }

  replaceConfig(config: ChatConfig): void {
    this.config = config;
    this.emit({ type: "config", config });
  }

  /** The jobs a call started or looked at, a started one stamped with its call's time. */
  private callJobs(item: ToolItem, details: unknown, output: string): BackgroundJob[] | null {
    const id = item.id.slice(2);
    const jobs = jobsFromCall(item.name, this.toolArgs.get(id), details, output);
    return jobs && this.stampJobs(item, jobs);
  }

  private stampJobs(item: ToolItem, jobs: BackgroundJob[]): BackgroundJob[] {
    return mergeCallJobs(item.jobs, jobs).map((merged) => {
      return merged.status === "running" && merged.startedAt === undefined && item.at !== undefined ? { ...merged, startedAt: item.at } : merged;
    });
  }

  /** Background jobs reporting in: every call holding one shows how it stands now. */
  private applyJobReports(reports: BackgroundJob[]): void {
    if (reports.length === 0) return;
    const at = Date.now();
    for (const item of this.items) {
      if (item.kind !== "tool" || !item.jobs) continue;
      const next = applyJobReports(item.jobs, reports, at);
      if (next) this.put({ ...item, jobs: next });
    }
  }

  /** The running jobs that write a file of their own, read as they go. */
  readonly jobFiles = new JobFollower(
    (id) => this.items.flatMap((item) => (item.kind === "tool" ? (item.jobs ?? []) : [])).find((job) => job.id === id)?.status,
    (id, patch) => {
      for (const item of this.items) {
        if (item.kind !== "tool" || !item.jobs?.some((job) => job.id === id)) continue;
        const ends = patch.status !== undefined && patch.status !== "running";
        // Read from the file after the harness said how it ended: only what it printed is news then.
        const { status: _status, exitCode: _exitCode, ...printed } = patch;
        this.put({ ...item, jobs: item.jobs.map((job) => (job.id !== id ? job : job.status === "running" ? { ...job, ...patch, ...(ends ? { endedAt: Date.now() } : {}) } : { ...job, ...printed })) });
      }
    },
    (id, output) => {
      const job = this.items.flatMap((item) => (item.kind === "tool" ? (item.jobs ?? []) : [])).find((one) => one.id === id);
      return job ? this.fx.progressRules(job.label, output) : Promise.resolve(null);
    },
  );

  /** Background runs reporting in: the call that started them shows it. */
  private applyReports(reports: AgentReport[]): void {
    for (const item of this.items) {
      if (item.kind !== "tool" || !item.subagents) continue;
      const next = applyReports(item.subagents, reports);
      if (next) this.put({ ...item, subagents: next });
    }
  }

  item(id: string): ChatItem | undefined {
    return this.get(id);
  }

  pendingIds(): string[] {
    return [...this.pending.keys()];
  }

  pendingRequest(requestId: string): InteractionRequest | undefined {
    return this.pending.get(requestId);
  }

  pendingRequests(): InteractionRequest[] {
    return [...this.pending.values()];
  }

  resolveRequest(requestId: string, outcome: string, denialReason?: string): void {
    const request = this.pending.get(requestId);
    if (!request) return;
    this.pending.delete(requestId);
    // The harness cancelled its own approval timer before a routine's expiry sweep could
    // answer. Retain the timeout's fail-closed reason for the card and run history.
    const reason = outcome === "Timed out" ? denialReason ?? approvalTimeoutReason(request) ?? undefined : denialReason;
    this.put({ kind: "request", id: `r:${requestId}`, request, outcome, ...(reason ? { denialReason: reason } : {}) });
    this.emit({ type: "request_resolved", requestId, outcome, ...(reason ? { denialReason: reason } : {}) });
  }

  private firstUserText(): string | null {
    const first = this.items.find((i) => i.kind === "user");
    return first && first.kind === "user" ? first.text.slice(0, 80) : null;
  }

  private scheduleFlush(): void {
    if (!this.flushTimer) this.flushTimer = setTimeout(() => this.flushNow(), DELTA_FLUSH_MS);
  }

  private get(id: string): ChatItem | undefined {
    const i = this.index.get(id);
    return i === undefined ? undefined : this.items[i];
  }

  private upsert(item: ChatItem): void {
    const i = this.index.get(item.id);
    if (i === undefined) {
      this.index.set(item.id, this.items.length);
      this.items.push(item);
    } else {
      this.items[i] = item;
    }
  }

  put(item: ChatItem): void {
    this.upsert(item);
    this.emit({ type: "item", item: { ...item } });
  }

  /**
   * Re-put a call through a change that reads it as it is now: a decision that lands after another
   * update (a job report, a subagent report) merged into the same row, so it adds its own fields
   * instead of clobbering the newer ones.
   */
  patchTool(id: string, apply: (item: ToolItem) => ToolItem | null): void {
    const item = this.get(id);
    if (!item || item.kind !== "tool") return;
    const next = apply(item);
    if (next) this.put(next);
  }

  private nextId(prefix: string): string {
    return `${prefix}${++this.counter}`;
  }

  private ensureAssistant(): AssistantItem {
    const current = this.currentAssistant ? this.get(this.currentAssistant) : undefined;
    if (current && current.kind === "assistant") return current;
    const item: AssistantItem = {
      kind: "assistant",
      id: this.nextId("a"),
      text: "",
      thinking: "",
      streaming: true,
      at: Date.now(),
      ...(this.currentModel ? { model: this.currentModel } : {}),
    };
    this.currentAssistant = item.id;
    this.put(item);
    return item;
  }

  /** What a settle ends, for a stop the harness took but never confirmed: the streaming reply and every open call. */
  endUnsettled(): void {
    this.finishStreaming();
    this.closeRunningTools();
  }

  private finishStreaming(): void {
    const current = this.currentAssistant ? this.get(this.currentAssistant) : undefined;
    if (current && current.kind === "assistant" && current.streaming) this.put({ ...current, streaming: false, endedAt: Date.now() });
    this.currentAssistant = null;
  }

  /**
   * A run that ends with calls still open leaves no spinner: a cancelled question, or a
   * harness that lost the result, must read as ended once it says the run is over.
   * The same for a task (subagent) a call reported running: its progress comes through the
   * run loop of the session that settled, so with the run over it can never report again.
   * A shell job is not touched: a backgrounded command can still be alive past the settle.
   */
  closeRunningTools(note = NO_RESULT_TEXT): void {
    const now = Date.now();
    for (const item of this.items) {
      if (item.kind !== "tool") continue;
      const orphanedJobs = item.jobs?.some((j) => j.kind === "task" && j.status === "running") ?? false;
      if (item.status !== "running" && !orphanedJobs) continue;
      const jobs = item.jobs?.map((j) => (j.kind === "task" && j.status === "running" ? { ...j, status: "stopped" as const, endedAt: now } : j));
      this.put({
        ...item,
        ...(item.status === "running" ? { status: "done", output: item.output || note, endedAt: item.endedAt ?? now, unfinished: true as const } : {}),
        // A script closed with its row: a call it was still making is cut off with it.
        ...(item.status === "running" && item.script ? { script: settleScript(item.script) } : {}),
        ...(orphanedJobs ? { jobs } : {}),
        ...(item.subagents ? { subagents: settledRuns(item.subagents, item.status === "running", jobs) } : {}),
      });
    }
  }
}

/**
 * The row with a decision added to it, or null when the decision may no longer touch it: only the
 * fallback family is replaced (a family an adapter or a sniffer settled is the truth), the call must
 * still be settled, and a decision that already landed wins.
 */
function decidedRow(item: ToolItem, patch: ToolDecisionPatch): ToolItem | null {
  if (item.status === "running" || item.decided) return null;
  const family = item.toolKind ?? item.category;
  if (family !== "command" && family !== "other") return null;
  return { ...item, toolKind: patch.toolKind, decided: patch.decided };
}

export class Chat implements CheckpointHost {
  readonly createdAt = Date.now();
  status: ChatStatus = "idle";
  /** When the current run was accepted: the client marks the turn whose prompt is not older than this live. */
  runStartedAt: number | null = null;
  generation = 0;
  /** Last real conversation (a prompt sent, a turn finished): sidebar order. */
  lastActivity = Date.now();
  /** When someone last talked in it here (a prompt sent, a turn finished); null until then. */
  talkedAt: number | null = null;
  /** A run started in this chat in this process: its session belongs in the unified inbox (SessionMarks.noteWorked). */
  ranHere = false;
  /** Last sign of use of any kind (events, sends, a viewer leaving): what the reaper's idle clock reads. */
  lastSeen = Date.now();
  /**
   * When this chat last became unviewed (no streams attached), or null while a viewer is
   * attached: what the hibernation scheduler's hidden clock gates on. A chat someone is
   * watching is not the scheduler's to take away.
   */
  unviewedSince: number | null = Date.now();
  onSession?: (chat: Chat) => void;
  onDisposed?: (chat: Chat) => void;
  /** The permission mode a person picked here, followed as the chat's mode changes; null while nobody has. Kept past the harness's process (session-modes.ts). */
  keptMode: string | null = null;
  onKeptMode?: (chat: Chat) => void;
  /** A wake finished: the manager resets the chat's monotonic idle clock. */
  onWoke?: (chat: Chat) => void;
  /** An admitted child command ran: the manager resets the chat's monotonic idle clock. */
  onCommand?: (chat: Chat) => void;
  /** The harness reported its subscription limits. */
  onLimits?: (account: LimitAccount) => void;
  /** A run finished or failed, or the agent asks for an answer: news for devices that want it. */
  onNews?: (chat: Chat, kind: PushNote["kind"], body: string, request?: InteractionRequest) => void;
  /** A run started. */
  onRunStart?: (chat: Chat) => void;
  /** A run just settled from running to idle (never on error, and never for a disposed chat): the memory capture hook. */
  onSettled?: (chat: Chat) => void;
  onLimitSettled?: (chat: Chat) => void;
  fallbackInProgress = false;
  fallbackAwaitingDecision = false;
  private awaitingSettle = false;
  /**
   * A structural change: a session, a title, a run's state, a request or its answer, a tool call,
   * a rename. What a side chat's durable record tracks, and what a parent's Side chats list is
   * re-drawn from; text deltas never come through here.
   */
  onStructural?: (chat: Chat) => void;
  /** A chain's handoff step: the app moves this chat to another harness, `rest` of the chain with it. */
  onChainHandoff?: (chat: Chat, step: Extract<ChainStep, { kind: "handoff" }>, rest: ChainStep[]) => Promise<void>;
  /** Set while a status change is not news (a prompt the harness refused). */
  private quiet = false;
  /** File checkpoints before each prompt, where the project is in a git repository. */
  checkpoints?: ChatCheckpoints;
  /**
   * The optional tool-card normalizer (normalizer/service.ts), stamped by the manager. It is asked
   * about the settled calls the built-in parsers could not place, and answers later with a patch;
   * absent, a chat simply never asks.
   */
  normalizer?: NormalizerService;
  private checkpointTurns: number[] = [];
  /** What runs after this run settles on its own, step by step; kept here, so it goes on with no browser open (not across a restart). */
  private chain: ChainStep[] = [];
  /** Why the chain waits: a run was stopped, or failed, or a step could not start. */
  private chainPaused: string | null = null;
  /** When the user asked this chat to carry on after a usage limit resets: the timer is the server's, so it fires with no browser open. */
  continueAt: number | null = null;
  private continueTimer?: NodeJS.Timeout;
  /**
   * Where this chat's render_html/MCP tool publishes pages. Set by the manager once,
   * before the harness child is spawned; carries the random token this chat's child
   * posts back as `renderToken`, minted here so the child env and the lookup agree.
   */
  render?: { token: string; baseUrl: string };
  /**
   * Where this chat's child calls its orchestration tools, and the token that names this
   * chat. Minted with the spawn and stamped by the manager; it expires (a resume mints a
   * new one) and is never persisted, so a restart drops it.
   */
  orchestration?: { token: string; baseUrl: string; expiresAt: number };
  /**
   * Set when another agent delegated this chat (orchestrator.ts stamps it once, right after
   * the spawn). Deliberately not `owner`: an owned chat is hidden from ordinary routes, and
   * a delegated child is one the user paid for and can open like any other.
   */
  lineage?: ChatLineage;
  /**
   * Set when this chat is a side chat: a conversation asked beside another one, hidden from
   * every session list and never given awui's own tools. Server-only; the snapshot carries the
   * safe summary (`SideChatSummary`) instead.
   */
  side?: SideAttachment;
  /**
   * Set when the server opened this chat for its own work and the user never sees it: a handoff's briefing
   * writer, or the GitHub panel's pull-request writer. It is out of every list and quiet like a side thread, but is no one's side thread (that has its own UI),
   * and it is created with no awui tools. Server-only, never serialized.
   */
  purpose?: "handoff-writer" | "pr-writer" | "card-reader";
  /**
  /**
   * Set when the chat was started as a bot profile (`POST /api/chats` with a `botId`): the
   * profile's id, which tags its session, and — when it has one — the contract every send carries
   * so a native compaction cannot erase the bot's instructions. A delegated child is tagged as its
   * caller's work but carries the target bot's contract or none, never the caller's. Server-only,
   * never serialized, and deliberately not `owner`: a room-owned chat is a different thing, with
   * its own envelope.
   */
  bot?: { id: string; contract?: string; };
  /**
   * This chat's side chats as the snapshot carries them, stamped by the manager when the store
   * is wired. Absent on a chat nobody asked a side question of, which is most of them.
   */
  sideList?: () => SideChatSummary[];
  /**
   * The tasks this chat delegated, newest first and bounded, as the snapshot carries them.
   * Installed by the orchestrator the first time this chat delegates; absent otherwise.
   */
  delegated?: () => DelegatedTaskView[];
  /** This chat's active worker proposal; no cross-chat plan id routes are needed. */
  plan?: () => Plan | null;
  /** Whether this specific live session implements native OAuth pinning (`/session pin` on omp). */
  supportsAccountSelection(): boolean {
    return this.accountSelectionCached;
  }

  /** The bound live child; throws when a parked shell needs a child and none is bound. */
  private get live(): LiveChat {
    if (!this.binding) throw new Error("This chat's harness is parked");
    return this.binding;
  }

  /** Whether this chat currently has a harness child (false while parked). */
  get hasLive(): boolean {
    return this.binding !== null;
  }

  /** Whether this chat is parked (shell open, child released). */
  get parked(): boolean {
    return this.phase === "parked";
  }

  limitedFor?: (source: string) => Promise<string[]>;
  onDenied?: (chat: Chat, request: InteractionRequest, reason: string) => void;
  /**
   * The decision gate behind this chat's `dc-` requests: the orchestrator installs it with the
   * worker's `request_decision` tool, and `answer` hands a gate question's recorded answer to it
   * instead of the harness, which did not ask for one. Returns false when the decision was not
   * this chat's or was already answered. Absent otherwise.
   */
  decisionGate?: (requestId: string, outcome: string, answer: InteractionAnswer, denialReason?: string) => boolean;
  /**
   * The memory gate behind this chat's `mem-` cards: the orchestrator installs it with the
   * bot's `memory_propose` tool, and `answer` hands a Remember-this answer to it instead of
   * the harness, which did not ask for one. It settles the card itself (settleMemory) once the
   * row is saved, so the words it returns are the answer's to the route; false when the card
   * was not this chat's or was already answered. Absent otherwise.
   */
  memoryGate?: (requestId: string, outcome: string, answer: InteractionAnswer, denialReason?: string) => string | false;
  /**
   * The routine gate behind this chat's `rtn-` cards: the orchestrator installs it with the
   * `routine_propose` tool, and `answer` hands the card's Accept, Accept and turn on, Edit, or
   * Decline to it instead of the harness, which did not ask for one. It settles the card itself
   * (settleRoutine) once the routine exists or is refused, so the words it returns are the
   * answer's to the route; false when the card was not this chat's or was already answered.
   */
  routineGate?: (requestId: string, outcome: string, answer: InteractionAnswer, denialReason?: string) => string | false;
  private readonly log = new EventLog();
  /**
   * The last secret values this chat's person typed for the harness, never written anywhere: a
   * memory write that repeats one is refused, because the model that proposes it has already seen
   * it. Bounded, and cleared with the chat.
   */
  private readonly secretAnswers: string[] = [];
  private readonly timing = new Timing();
  private readonly reducer: EventReducer;
  private context: ContextUsage | null = null;
  private contextHistory: ContextPoint[] = [];
  /** When a run last had its context read, and a count of the asks, so a slow answer never replaces a newer one. */
  private contextLiveAt = 0;
  private contextAsked = 0;
  private contextShown = 0;
  /** The viewer count last announced to clients, and the timer that will announce a newer one. */
  private viewers = 0;
  private viewersTimer: ReturnType<typeof setTimeout> | null = null;
  private usage: SessionUsage | null = null;
  private todos: TodoItem[] = [];
  private settleWaiters: Array<() => void> = [];
  private limitedAccounts: string[] = [];
  private unsubscribe: (() => void) | null = null;
  /** The bound child; null while this chat is parked (its shell keeps running without a child). */
  private binding: LiveChat | null = null;
  /** Lifecycle phase for idle suspension: a parked shell keeps its chat, id, transcript and stream open. */
  private phase: "live" | "parking" | "parked" | "waking" | "closing" = "live";
  /** The one parking or waking transition in flight, shared by concurrent commands and disposal. */
  private transition: Promise<void> | null = null;
  /** Open a fresh child for a parked shell; the manager registers this with the chat's tool envelope. */
  wakeFactory?: () => Promise<{ live: LiveChat; commit: () => void; abort: () => void }>;
  /** Whether the chat was spawned with a tool envelope at all: a tool-less seed keeps no tools after wake. */
  hasToolEnvelope = true;
  /** Capabilities that survive parking without touching a child. */
  private accountSelectionCached = false;
  private commandsCache: SlashCommand[] | null = null;
  /** The accepted settings remembered across parking; re-applied and verified on wake. */
  private parkedConfig: { model: string | null; thinkingLevel: string | null; agent: string | null; permissionMode: string | null } | null = null;
  /** Vetoes for automatic parking: a pinned account or a process-scoped permission change cannot be replayed safely. */
  private accountPinned = false;
  private processPermissionChanged = false;
  /** The saved transcript as the released child left it: a wake refuses when another program has written since. */
  private parkedTail: string | null = null;
  /** A child whose wake ran out of time but may still arrive: the next wake waits until it is gone. */
  private lateWake: Promise<void> | null = null;
  /** Test-injectable deadline for admitting a wake command (a blocking spawn is not cancelled). */
  wakeTimeoutMs = 30_000;
  /** Short-lived owner operations (a send, a close, a handoff): work the reaper must not take away. */
  private reservations = 0;

  private constructor(
    readonly chatId: string,
    readonly adapter: HarnessAdapter,
    readonly workspace: WorkspaceInfo,
    live: LiveChat,
    config: ChatConfig,
    /** Set for internally owned chats (Board rooms): server-only, never serialized. */
    readonly owner?: ChatOwner,
  ) {
    this.binding = live;
    this.accountSelectionCached = Boolean(live.pinAccount);
    this.reducer = new EventReducer(this.log, this.timing, adapter.id, config, live.nativeId ?? live.transcriptNativeId ?? null, {
      status: () => this.status,
      setStatus: (status) => this.setStatus(status),
      refreshContext: (settled) => void this.refreshContext(settled),
      contextSoon: () => {
        if (Date.now() - this.contextLiveAt < CONTEXT_LIVE_MS) return;
        this.contextLiveAt = Date.now();
        void this.refreshContext();
      },
      refreshUsage: () => void this.refreshUsage(),
      refreshTodos: () => void this.refreshTodos(),
      applyTodos: (todos) => this.applyTodos(todos),
      sessionAssigned: () => {
        this.onSession?.(this);
        this.checkpoints?.sessionAssigned();
      },
      toolSettled: (item) => this.toolSettled(item),
      progressRules: (label, output) => (this.normalizer && !this.purpose ? this.normalizer.progressRules(label, output, { chatId: this.chatId, workspace: this.workspace.path }) : Promise.resolve(null)),
    });
  }

  /**
   * One call just settled and its row is out. The optional normalizer is asked about it and answers
   * later, so nothing here waits: the request is bounded by its backend's timeout, every failure
   * keeps the row as it is, and a decision arrives as one ordinary item update.
   */
  private toolSettled(item: ToolItem): void {
    const normalizer = this.normalizer;
    // A hidden writer's rows are never seen, and one of them may be this very model at work.
    if (!normalizer || this.purpose) return;
    const where: DecisionContext = { chatId: this.chatId, harness: this.adapter.id, workspace: this.workspace.path, runStartedAt: this.runStartedAt };
    void normalizer
      .decide(item, where)
      .then((patch) => {
        if (patch) this.patchTool(item.id, (current) => decidedRow(current, patch));
      })
      .catch(() => undefined);
  }

  /**
   * Re-put a row with a change read against the item as it is now: the reducer reads it fresh, so a
   * decision that lands after another report merged into the row adds its own fields, never a stale copy.
   */
  patchTool(id: string, apply: (item: ToolItem) => ToolItem | null): void {
    this.reducer.patchTool(id, apply);
  }

  static async open(chatId: string, adapter: HarnessAdapter, workspace: WorkspaceInfo, live: LiveChat, owner?: ChatOwner, side?: SideAttachment): Promise<Chat> {
    const [items, config, context, usage, todos] = await Promise.all([
      live.history(),
      live.getConfig(),
      live.getContextUsage().catch(() => null),
      live.getUsage().catch(() => null),
      live.getTodos().catch(() => []),
    ]);
    const chat = new Chat(chatId, adapter, workspace, live, config, owner);
    // Set before anything can see the chat: an event folded while it loads, the checkpoint rule, and every list.
    if (side) chat.side = side;
    if (live.starting) chat.status = "starting";
    chat.context = context;
    chat.noteContext(context);
    chat.usage = chat.timing.compose(usage);
    chat.todos = todos;
    chat.reducer.load(items.map((item) => reconcileLoadedJobs(item, adapter.capabilities.jobsSurviveRestart)), live.title);
    // A resumed old chat keeps its stored recency until someone talks in it;
    // only a brand-new (empty) history starts at now.
    let latest: number | null = null;
    for (const i of items) {
      const at = i.at ?? (i.kind === "assistant" || i.kind === "tool" ? i.endedAt : undefined) ?? null;
      if (at !== null && (latest === null || at > latest)) latest = at;
    }
    chat.lastActivity = latest ?? Date.now();
    chat.attach();
    return chat;
  }

  get harnessId() {
    return this.adapter.id;
  }

  get sessionId(): string | null {
    return this.reducer.sessionId;
  }

  get nativeId(): string | null {
    return this.reducer.nativeId;
  }

  get title(): string {
    return this.reducer.title;
  }

  /** Requests waiting on an answer. */
  get pendingCount(): number {
    return this.reducer.pendingIds().length;
  }

  /** Steps the chain still holds (queued follow-ups and handoffs): work that a closed chat would lose. */
  get chainLength(): number {
    return this.chain.length;
  }

  /**
   * Whether the harness child alone holds work a parked (hibernated) chat would lose: queued
   * steering and follow-ups, background jobs still running, subagents still out. Past finishes
   * (jobs done, results in) are on the transcript and survive the reopen.
   */
  get hasDeferredWork(): boolean {
    const queue = this.reducer.queue;
    if (queue.steering.length > 0 || queue.followUp.length > 0) return true;
    return this.reducer.items.some((i) => {
      if (i.kind !== "tool") return false;
      if (i.jobs?.some((j) => j.status === "running")) return true;
      return i.subagents?.runs.some((r) => r.status === "running" || r.status === "pending") ?? false;
    });
  }

  get subscriberCount(): number {
    return this.log.subscriberCount;
  }

  /**
   * Side-effect-free: whether the chat still holds work that closing or parking it would lose.
   * Covers what the reducer's pending list and deferred getters miss: a run not yet settled (a
   * prompt between status change and settle), queued instructions, background jobs and subagents,
   * an unanswered request, a chain step, a scheduled continuation, a fallback decision and
   * delegated tasks still in flight.
   */
  get hasOutstandingWork(): boolean {
    if (this.reservations > 0) return true;
    if (this.phase === "parking" || this.phase === "waking" || this.phase === "closing") return true;
    return this.liveWorkOutstanding;
  }

  /** Work held by the run/queue/requests/delegation itself, ignoring lifecycle phases and reservations. */
  private get liveWorkOutstanding(): boolean {
    if (this.status === "running" || this.status === "stopping" || this.status === "compacting" || this.status === "starting") return true;
    if (this.runStartedAt !== null || this.awaitingSettle) return true;
    if (this.pendingCount > 0 || this.hasDeferredWork) return true;
    if (this.continueAt !== null || this.chainLength > 0) return true;
    if (this.fallbackAwaitingDecision || this.fallbackInProgress) return true;
    const tasks = this.delegated?.() ?? [];
    if (tasks.some((t) => t.state === "working" || t.state === "waiting_for_user" || t.state === "waiting_for_children")) return true;
    return false;
  }

  /** Hold the chat from the reaper for the duration of one owner operation. Returns the idempotent release. */
  reserveWork(): () => void {
    this.reservations += 1;
    let released = false;
    return () => {
      if (released) return;
      released = true;
      this.reservations = Math.max(0, this.reservations - 1);
    };
  }

  /** Set while an explicit close is in progress, so a second path does not start another teardown. */
  private closing: Promise<void> | null = null;

  /** Whether automatic idle parking may release this chat's child: ordinary provenance and no unreplayable safety state. */
  get canAutoPark(): boolean {
    if (this.owner || this.purpose || this.side || this.lineage) return false;
    if (this.delegated && this.delegated().length > 0) return false;
    if (this.accountPinned || this.processPermissionChanged) return false;
    if (!this.nativeId || !this.adapter.readTranscript) return false;
    return true;
  }

  /**
   * A fingerprint of the saved session, read from the harness's own store and never from its child,
   * so the read at release and the one before a wake compare like with like. Null when unreadable.
   */
  private async savedTail(): Promise<string | null> {
    const saved = await this.adapter.readTranscript?.({ cwd: this.workspace.path, nativeId: this.nativeId ?? "" }).catch(() => null);
    if (!saved) return null;
    const said = saved.items.filter((item) => item.kind === "user" || item.kind === "assistant");
    return JSON.stringify([said.length, ...said.slice(-2).map((item) => [item.kind, item.text])]);
  }

  /**
   * Park: release the harness child while keeping this chat, its id, transcript, stream and
   * nonsecret cached state open. Commands that arrive meanwhile wait on the shared transition.
   * A refused or failed park leaves the child bound and reports false; a parked shell sets no timer.
   */
  async tryPark(): Promise<boolean> {
    const live = this.binding;
    if (this.phase !== "live" || !live || this.hasOutstandingWork || !this.canAutoPark) return false;
    this.phase = "parking";
    const run = this.release(live);
    this.transition = run.then(() => undefined).finally(() => {
      this.transition = null;
    });
    return run;
  }

  private async release(live: LiveChat): Promise<boolean> {
    let parked = false;
    try {
      if ((await live.canPark?.(this.workspace.path).catch(() => false)) !== true) return false;
      // The menu's list is read while the child can still answer: a parked read serves this copy.
      const commands = await live.listCommands().catch(() => null);
      if (commands) this.commandsCache = commands;
      // The last look, with nothing awaited between it and the detach: a send, a request or a run
      // that came in while the harness was asked keeps the child.
      if (this.isClosing() || this.reservations > 0 || this.liveWorkOutstanding) return false;
      const { model, thinkingLevel, agent, permissionMode } = this.reducer.config;
      this.parkedConfig = { model, thinkingLevel, agent: agent ?? null, permissionMode: permissionMode ?? null };
      this.reducer.flushNow();
      // The generation moves before the child goes: its late events are dropped.
      ++this.generation;
      this.unsubscribe?.();
      this.unsubscribe = null;
      // The child's tool tokens stop working at release; a wake mints new ones.
      const { render, orchestration } = this;
      this.render = undefined;
      this.orchestration = undefined;
      try {
        await live.dispose();
      } catch {
        // It would not close: keep it bound, so a wake never starts a second writer beside it.
        if (!this.isClosing()) {
          this.render = render;
          this.orchestration = orchestration;
          this.attach();
        }
        return false;
      }
      this.binding = null;
      this.parkedTail = await this.savedTail();
      parked = true;
      return true;
    } finally {
      if (!this.isClosing()) this.phase = parked ? "parked" : "live";
    }
  }

  private isClosing(): boolean {
    const phase: Chat["phase"] = this.phase;
    return phase === "closing" || this.status === "disposed";
  }

  /** Open the one transition for a parked shell; concurrent callers share it. */
  private wakeOnce(): Promise<void> {
    this.phase = "waking";
    const run = this.wake().finally(() => {
      if (this.transition === run) this.transition = null;
    });
    this.transition = run;
    return run;
  }

  private async wake(): Promise<void> {
    let opened: { live: LiveChat; commit: () => void; abort: () => void } | null = null;
    try {
      if (!this.wakeFactory) throw new ChatError(502, "harness_init_failed", `${this.adapter.displayName} cannot resume this chat automatically`);
      if (this.lateWake) await this.bounded(this.lateWake);
      // Another program (the harness's own CLI) may have carried the session on: this transcript is old news then.
      if (this.parkedTail !== null) {
        const saved = await this.savedTail();
        if (saved !== null && saved !== this.parkedTail) throw new ChatError(409, "session_changed", "This session went on in another program: open it again to see what was added");
      }
      if (this.isClosing()) return;
      const opening = this.wakeFactory();
      opened = await this.bounded(opening).catch((error: unknown) => {
        // The bound cannot cancel a spawn that is still coming: drop it when it lands, before any other wake.
        this.lateWake = opening
          .then(async (late) => {
            late.abort();
            await late.live.dispose();
          })
          .catch(() => undefined)
          .finally(() => {
            this.lateWake = null;
          });
        throw error;
      });
      const live = opened.live;
      // The harness must have opened this very session: anything else would write someone else's.
      if (live.nativeId && live.nativeId !== this.nativeId) throw new ChatError(409, "session_changed", `${this.adapter.displayName} resumed a different session: open this one again from the session list`);
      const config = await this.bounded(this.restoreConfig(live));
      if (this.isClosing()) throw new ChatError(410, "chat_closed", "This chat was closed");
      opened.commit();
      this.binding = live;
      this.accountSelectionCached = Boolean(live.pinAccount);
      this.phase = "live";
      this.reducer.replaceConfig(config);
      this.attach();
      this.onWoke?.(this);
    } catch (error) {
      if (opened) {
        opened.abort();
        await opened.live.dispose().catch(() => undefined);
      }
      const problem = error instanceof ChatError ? error : new ChatError(502, "harness_init_failed", `${this.adapter.displayName} could not resume this chat: ${errorMessage(error)}`);
      if (!this.isClosing()) {
        this.phase = "parked";
        // A shell that no longer matches its session can never wake: closing it lets a reopen read the real one.
        if (problem.code === "session_changed") void this.dispose(problem.message).catch(() => undefined);
      }
      throw problem;
    }
  }

  /** `work`, or a refusal once the wake's time is up; the work itself is not cancelled. */
  private async bounded<T>(work: Promise<T>): Promise<T> {
    let timer: NodeJS.Timeout | undefined;
    const late = new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new ChatError(502, "harness_init_failed", `${this.adapter.displayName} did not resume in time`)), this.wakeTimeoutMs);
    });
    try {
      return await Promise.race([work, late]);
    } finally {
      clearTimeout(timer);
    }
  }

  /**
   * The woken child's settings, made what this chat last accepted. A model it will not take back refuses the wake, so no
   * prompt runs on one nobody chose; picking another lifts that (setConfig).
   */
  private async restoreConfig(live: LiveChat): Promise<ChatConfig> {
    const actual = await live.getConfig();
    const wanted = this.parkedConfig;
    if (!wanted) return actual;
    // Only a mode the person picked here is put back (the manager's restoreMode, before this). One that is still
    // another is never replayed: a mode is a grant, so such a session is opened afresh.
    if ((actual.permissionMode ?? null) !== wanted.permissionMode) throw new ChatError(409, "session_changed", `${this.adapter.displayName} resumed this session with another permission mode: open it again to check it`);
    const caps = this.adapter.capabilities;
    const patch: ConfigPatch = {};
    if (wanted.model !== null && actual.model !== wanted.model && caps.supportsModelSelection) patch.model = wanted.model;
    if (wanted.agent !== null && (actual.agent ?? null) !== wanted.agent && caps.supportsAgentSelection) patch.agent = wanted.agent;
    let now = actual;
    if (Object.keys(patch).length > 0) {
      const took = await live.setConfig(patch).then(() => true, () => false);
      now = await live.getConfig();
      const refused = patch.model !== undefined && (!took || now.model !== patch.model) ? patch.model : patch.agent !== undefined && (!took || (now.agent ?? null) !== patch.agent) ? patch.agent : null;
      if (refused !== null) throw new ChatError(502, "harness_init_failed", `${this.adapter.displayName} no longer takes ${refused}, which this chat was using: pick another to go on`);
    }
    // The level is the model's own, so it goes after it; one that is not offered any more is left where the harness has it.
    const level = wanted.thinkingLevel;
    if (now.thinkingLevel === level || !(level === null ? caps.supportsThinkingDefault : caps.supportsThinkingLevel)) return now;
    await live.setConfig({ thinkingLevel: level ?? "" }).catch(() => undefined);
    return live.getConfig();
  }

  /** The bound child, waking a parked shell first (once, however many ask); passive reads never call this. */
  async ensureLive(): Promise<LiveChat> {
    for (;;) {
      this.assertOpen();
      if (this.phase === "closing") throw new ChatError(410, "chat_closed", "This chat was closed");
      if (this.phase === "live" && this.binding) return this.binding;
      // Parking or waking: wait it out. A wake's failure is the answer to every command that waited for it.
      await (this.transition ?? this.wakeOnce());
    }
  }

  /** Run a command on a live child. Reserved before the first await, so a park that is under way stands down. */
  private async withLiveCommand<T>(run: (live: LiveChat) => Promise<T>): Promise<T> {
    this.assertOpen();
    const release = this.reserveWork();
    try {
      const live = await this.ensureLive();
      this.onCommand?.(this);
      return await run(live);
    } finally {
      release();
    }
  }

  /** Bind to the LiveChat; events from a previous binding are dropped. */
  private attach(): void {
    this.unsubscribe?.();
    const live = this.binding;
    if (!live) return;
    const generation = ++this.generation;
    this.unsubscribe = live.subscribe((event) => {
      if (generation !== this.generation) return;
      this.apply(event);
    });
  }

  /** Whether one of this chat's tool calls published the page `id`: what lets the chat serve it. */
  ownsHtmlRender(id: string): boolean {
    return this.reducer.items.some((i) => i.kind === "tool" && i.htmlRender?.id === id);
  }

  snapshot(): ChatSnapshot {
    this.reducer.flushNow();
    // Read once: every open side chat's stored row, newest use first; nothing when there are none.
    const sideChats = this.sideList?.() ?? [];
    return {
      chatId: this.chatId,
      harnessId: this.adapter.id,
      sessionId: this.sessionId,
      workspace: this.workspace,
      title: this.title,
      status: this.status,
      runStartedAt: this.runStartedAt,
      items: this.reducer.items.map((i) => ({ ...i })),
      queue: { ...this.reducer.queue, steering: [...this.reducer.queue.steering], followUp: [...this.reducer.queue.followUp] },
      pending: this.reducer.pendingRequests(),
      config: this.reducer.config,
      capabilities: { ...this.adapter.capabilities, supportsAccountSelection: this.accountSelectionCached },
      extensionStatus: { ...this.reducer.extensionStatus },
      ...(this.suggestion !== null ? { suggestion: this.suggestion } : {}),
      context: this.context,
      usage: this.usage,
      todos: [...this.todos],
      checkpoints: [...this.checkpointTurns],
      chain: this.chain.map((s) => ({ ...s })),
      chainPaused: this.chainPaused,
      continueAt: this.continueAt,
      viewers: this.viewers,
      contextHistory: [...this.contextHistory],
      generation: this.generation,
      lastEventId: this.log.lastEventId,
      ...(this.delegated ? { delegated: this.delegated() } : {}),
      ...(this.plan ? { plan: this.plan() ?? undefined } : {}),
      limitedAccounts: [...this.limitedAccounts],
      ...(this.lineage ? { lineage: this.lineage } : {}),
      ...(this.side ? { side: this.sideSummary() } : {}),
      ...(sideChats.length > 0 ? { sideChats } : {}),
    };
  }

  /**
   * This side chat as a client reads it: its own id and title, how it was given context,
   * whether read-only is enforced, and its status. Never the parent's content, and never a
   * path or a question.
   */
  private sideSummary(): SideChatSummary {
    const side = this.side!;
    return {
      id: side.id,
      chatId: this.chatId,
      sessionId: this.sessionId,
      title: this.title,
      status: sideStatusOf(this.status, this.pendingCount > 0),
      anchorTurn: side.anchorTurn,
      throughTurn: side.throughTurn,
      ...(side.inheritedTurns !== null ? { inheritedTurns: side.inheritedTurns } : {}),
      contextMode: side.contextMode,
      readOnly: side.readOnly,
      toolActivity: side.toolActivity,
      createdAt: side.createdAt,
      updatedAt: this.lastActivity,
    };
  }

  /**
   * Put one event on this chat's stream from outside the harness (a delegated task's
   * state): the same fan-out a harness event takes, so a viewer sees it live.
   */
  announce(event: ChatEvent): void {
    if (this.status === "disposed") return;
    this.reducer.emit(event);
  }

  /**
   * Subscribe a stream. With a lastEventId still inside the replay window the
   * missed events are replayed; otherwise the subscriber gets a fresh snapshot.
   */
  subscribe(subscriber: ChatSubscriber, lastEventId?: number): () => void {
    this.reducer.flushNow();
    this.lastSeen = Date.now();
    // Watching the chat: it is not unviewed while a stream is attached.
    this.unviewedSince = null;
    const unsubscribe = this.log.subscribe(subscriber, lastEventId, () => this.snapshot());
    this.noteViewers();
    return () => {
      // The idle clock starts when the last viewer leaves, not at the last message.
      this.lastSeen = Date.now();
      unsubscribe();
      // Hidden again: the hibernation clock starts here.
      this.unviewedSince = Date.now();
      this.noteViewers();
    };
  }

  /** Announce the subscriber count once it has stopped changing (VIEWERS_DEBOUNCE_MS), and only if it ended up different from what clients were told. */
  private noteViewers(): void {
    if (this.status === "disposed") return;
    if (this.viewersTimer) clearTimeout(this.viewersTimer);
    this.viewersTimer = setTimeout(() => {
      this.viewersTimer = null;
      const count = this.log.subscriberCount;
      if (count === this.viewers || this.status === "disposed") return;
      this.viewers = count;
      this.reducer.emit({ type: "viewers", viewers: count });
    }, VIEWERS_DEBOUNCE_MS);
    this.viewersTimer.unref();
  }

  /** Remember a context reading for the sparkline, keeping the newest MAX_CONTEXT_HISTORY. */
  private noteContext(context: ContextUsage | null): void {
    if (!context || (context.percent === null && context.tokens === null)) return;
    this.contextHistory.push({ percent: context.percent, tokens: context.tokens });
    if (this.contextHistory.length > MAX_CONTEXT_HISTORY) this.contextHistory.splice(0, this.contextHistory.length - MAX_CONTEXT_HISTORY);
  }

  /** The context readings kept so far (a copy). */
  get contextReadings(): ContextPoint[] {
    return [...this.contextHistory];
  }

  /** Session-wide usage, for listing and Team spend. */
  get sessionUsage(): SessionUsage | null {
    return this.usage;
  }

  apply(event: HarnessEvent): void {
    if (event.type === "config" && event.config.permissionMode && this.keptMode !== null && event.config.permissionMode !== this.keptMode) this.keepMode(event.config.permissionMode);
    const checkLimit = event.type === "settled" && this.awaitingSettle && this.status !== "stopping" && !this.quiet;
    if (event.type === "settled" || this.status === "stopping") this.awaitingSettle = false;
    if (event.type === "limits") {
      this.onLimits?.(event.account);
      this.limitedAccounts = event.account.limited ? [event.account.id] : [];
      if (event.account.limited && this.chain.length > 0) {
        this.pauseChainLimited(limitedChainReason([event.account.id]));
      } else if (!event.account.limited && this.chainPaused?.startsWith(LIMITED_CHAIN)) {
        this.chainPaused = null;
        this.emitChain();
        this.chainSoon();
      }
      return;
    }
    if (event.type === "prompt_suggestion") {
      this.offerSuggestion(event.text);
      return;
    }
    if (event.type === "request") this.onNews?.(this, "ask", event.request.title, event.request);
    // Viewing must not promote the chat: only real conversation (a prompt sent
    // or a turn finished) counts as activity for sidebar ordering. Replay on
    // open, status flaps, config/title/usage refreshes all stay quiet.
    if (event.type === "user_message" || event.type === "assistant_end") this.lastActivity = this.talkedAt = Date.now();
    this.lastSeen = Date.now();
    this.reducer.apply(event.type === "user_message" ? this.withSentImages(event) : event);
    // What a side chat's record tracks, and what a parent's Side chats list is redrawn from: a
    // session, a title, a request and its answer, and a tool call. Text deltas stay out of it.
    if (event.type === "session" || event.type === "title" || event.type === "request" || event.type === "request_cancelled" || event.type === "tool_start") this.onStructural?.(this);
    if (event.type === "user_message" || event.type === "session" || event.type === "title" || event.type === "request" || event.type === "request_cancelled") noteChat(this);
    if (event.type === "session") noteSessionOfChat(this);
    if (event.type === "user_message") this.checkpoints?.onUserTurn(event.text, event.command === true);
    if (checkLimit) this.onLimitSettled?.(this);
  }

  /**
   * Images sent from here, oldest first, until the harness echoes their prompt.
   * Most harnesses echo only a count; the prompt then gets the images it was sent with.
   */
  private sentImages: ImageRef[][] = [];

  private withSentImages(event: Extract<HarnessEvent, { type: "user_message" }>): HarnessEvent {
    if (!event.imageCount) return event;
    const at = this.sentImages.findIndex((refs) => refs.length === event.imageCount);
    const sent = at >= 0 ? this.sentImages.splice(at, 1)[0] : undefined;
    return event.images?.length || !sent ? event : { ...event, images: sent };
  }

  userTurns(): string[] {
    return this.reducer.items.flatMap((i) => (i.kind === "user" && !i.command ? [i.text] : []));
  }

  /**
   * Whether any tool call has started here: for a prompt-only side chat, the point at which the
   * shared worktree can no longer be trusted to its instruction alone.
   */
  get hasToolCall(): boolean {
    return this.reducer.items.some((i) => i.kind === "tool");
  }

  setCheckpointTurns(turns: number[]): void {
    if (turns.length === this.checkpointTurns.length && turns.every((t, i) => t === this.checkpointTurns[i])) return;
    this.checkpointTurns = turns;
    this.reducer.emit({ type: "checkpoints", turns: [...turns] });
  }

  /** Runs started here: what tells an answer about an earlier run from one about this run. */
  private runs = 0;

  private setStatus(status: ChatStatus): void {
    if (this.status === status || this.status === "disposed") return;
    const before = this.status;
    this.status = status;
    // Whatever comes after this run was guessed from the one before it.
    if (status !== "idle") this.setSuggestion(null);
    // Nothing runs once it settles; an unknown start (a harness's own busy report) stays unknown.
    if (status === "idle" || status === "error" || status === "disposed") this.runStartedAt = null;
    this.reducer.emit({ type: "status", status, runStartedAt: this.runStartedAt });
    noteChat(this);
    this.onStructural?.(this);
    // A fresh run's first echo is its prompt, not an interjection; anything the user sent while
    // this run was already going (a steer, a follow-up that drains) echoes after it.
    if (status === "running") this.reducer.runPromptSeen = false;
    if (status === "running") {
      this.ranHere = true;
      this.runs += 1;
      this.awaitingSettle = true;
      this.onRunStart?.(this);
    }
    // A run that ends on its own moves the chain on; one that fails stops it until you say.
    if (!this.quiet && before === "running" && status === "idle") void this.settleChain();
    else if (status === "error" && before !== "starting") this.pauseChain("The run failed");
    if (!this.quiet && before === "running" && status === "idle") void this.askSuggestion();
    // A run that ends on its own is news; one stopped from here is not.
    if (!this.quiet && before === "running" && status === "idle") this.onNews?.(this, "done", this.lastLine("assistant") ?? "Finished");
    else if (!this.quiet && status === "error" && before !== "starting") this.onNews?.(this, "error", this.lastLine("notice") ?? "Failed");
    // A settled run may be captured into the memory book, a stopped run included; quiet changes (a refused prompt) are not runs.
    if (!this.quiet && (before === "running" || before === "stopping") && status === "idle") this.onSettled?.(this);
    if (status === "idle" || status === "error") {
      const waiters = this.settleWaiters;
      this.settleWaiters = [];
      for (const w of waiters) w();
    }
  }

  /** Whether this chat suggests a next prompt: the setting, and that a person is the one who writes here (the manager stamps it). */
  suggests?: () => boolean;
  /** The next prompt offered for the empty composer, until anything else starts. */
  private suggestion: string | null = null;

  private setSuggestion(text: string | null): void {
    if (text === this.suggestion) return;
    this.suggestion = text;
    this.reducer.emit({ type: "suggestion", text });
  }

  /** Keep a suggestion only where it can be used: the chat is still resting and nothing else is due to run. */
  private offerSuggestion(raw: string): void {
    if (this.status !== "idle" || this.pendingCount > 0 || this.chain.length > 0 || !this.suggests?.()) return;
    const text = offerableSuggestion(raw);
    if (text) this.setSuggestion(text);
  }

  /** Ask a harness that can sample its own session, only while someone has the chat open: the request is on their plan. */
  private async askSuggestion(): Promise<void> {
    const live = this.binding;
    if (!live || !live.suggestPrompt || this.log.subscriberCount === 0 || this.chain.length > 0 || !this.suggests?.()) return;
    const started = this.runs;
    const generation = this.generation;
    const text = await live.suggestPrompt().catch(() => null);
    if (text && started === this.runs && generation === this.generation) this.offerSuggestion(text);
  }

  private async settleChain(): Promise<void> {
    await this.refreshLimits().catch(() => undefined);
    if (this.status === "idle") this.chainSoon();
  }

  // Only a successful fresh report can clear a paused chain. Empty or missing data confirms nothing.
  private async refreshLimits(): Promise<void> {
    if (!this.limitedFor) return;
    const latest = await this.limitedFor(this.adapter.displayName).catch(() => null);
    if (latest === null || this.status === "disposed") return;
    const wasLimited = this.limitedAccounts.length > 0;
    this.limitedAccounts = latest;
    this.reducer.emit({ type: "limits", accounts: [...latest] });
    if (latest.length > 0) {
      if (this.chain.length > 0) this.pauseChainLimited(limitedChainReason(latest));
      return;
    }
    if (wasLimited && this.chainPaused?.startsWith(LIMITED_CHAIN)) {
      this.chainPaused = null;
      this.emitChain();
      this.chainSoon();
    }
  }

  /** Account-selection belongs to a specific attached child, not its adapter's theoretical flag. */
  async accounts(): Promise<OauthAccountChoice[]> {
    if (!this.accountSelectionCached) return [];
    return this.adapter.accounts?.(this.workspace.path) ?? [];
  }

  /** Native account index (1-based) in this session's own auth stakes. Does not edit provider files. */
  /** Choose one of this session's native provider accounts. The operation is a live child /session pin,
   * never one of the undocumented launch flags or global account mutations. */
  async pinAccount(id: string): Promise<void> {
    this.assertOpen();
    if (this.status !== "idle" && this.status !== "error") throw new ChatError(409, "busy", "Wait until this session is idle to choose an account");
    await this.withLiveCommand((live) => this.pinAccountInner(live, id));
  }

  private async pinAccountInner(live: LiveChat, id: string): Promise<void> {
    if (!live.pinAccount) throw new ChatError(400, "unsupported", "This session cannot choose a stored provider account");
    const account = (await this.accounts()).find((candidate) => candidate.id === id && candidate.supported);
    if (!account) throw new ChatError(404, "unknown_account", "That account is not offered by this session");
    const provider = this.snapshot().config.model?.split("/")[0];
    if (provider && provider !== account.provider) throw new ChatError(409, "different_provider", `This session has a ${provider} model; its account must match`);

    // The choice lives in this child alone: from here on it is never released for idleness.
    this.accountPinned = true;
    await live.pinAccount(account.index);
    await this.waitSettled();
  }


  /** The first line of the latest answer (or error notice), without Markdown marks. */
  private lastLine(kind: "assistant" | "notice"): string | null {
    const items = this.reducer.items;
    for (let i = items.length - 1; i >= 0; i--) {
      const item = items[i] as ChatItem;
      if (item.kind === "user") return null;
      const text = item.kind === "assistant" && kind === "assistant" ? item.text : item.kind === "notice" && kind === "notice" && item.level === "error" ? item.text : "";
      const line = text
        .split("\n")
        .map((l) => l.replace(/^[\s>#*+-]+|[*_`]/g, "").trim())
        .find(Boolean);
      if (line) return line.length > 140 ? `${line.slice(0, 139)}…` : line;
    }
    return null;
  }

  /** Ask the harness how full the context is and tell the viewers. `settled`: a turn or a compaction just ended. A reading in the middle of a run, or one of another window over the same tokens, moves the figure and is no point of the per-turn history. */
  private async refreshContext(settled = false): Promise<void> {
    const live = this.binding;
    if (!live) return;
    const generation = this.generation;
    const running = !settled && this.status === "running";
    const asked = ++this.contextAsked;
    try {
      const context = carryParts(this.context, await live.getContextUsage(running));
      if (generation !== this.generation || this.status === "disposed" || asked < this.contextShown) return;
      this.contextShown = asked;
      const last = this.contextHistory.at(-1);
      const figure = context?.tokens ?? context?.percent ?? null;
      const point = !running && figure !== null && (!last || figure !== (context?.tokens === null ? last.percent : last.tokens));
      if (!point && JSON.stringify(context) === JSON.stringify(this.context)) return;
      this.context = context;
      if (point) this.noteContext(context);
      this.reducer.emit({ type: "context", context, ...(point ? {} : { interim: true as const }) });
    } catch {
      // usage is best-effort
    }
  }

  private async refreshUsage(): Promise<void> {
    const live = this.binding;
    if (!live) return;
    const generation = this.generation;
    try {
      const usage = this.timing.compose(await live.getUsage());
      if (generation !== this.generation || this.status === "disposed") return;
      if (JSON.stringify(usage) === JSON.stringify(this.usage)) return;
      this.usage = usage;
      this.reducer.emit({ type: "usage", usage });
    } catch {
      // usage is best-effort
    }
  }

  /** A whole list the harness stated: the status stack and a snapshot both read it from here. */
  private applyTodos(todos: TodoItem[]): void {
    if (JSON.stringify(todos) === JSON.stringify(this.todos)) return;
    this.todos = todos;
    this.reducer.emit({ type: "todos", todos });
  }

  private async refreshTodos(): Promise<void> {
    const live = this.binding;
    if (!live) return;
    const generation = this.generation;
    try {
      const todos = await live.getTodos();
      if (generation !== this.generation || this.status === "disposed") return;
      if (JSON.stringify(todos) === JSON.stringify(this.todos)) return;
      this.todos = todos;
      this.reducer.emit({ type: "todos", todos });
    } catch {
      // todos are best-effort
    }
  }

  /** Wait until the run settles on its own (idle, error, disposed) or the cap passes — what internal callers (Board's bot sessions) wait on, never assistant_end. */
  waitSettled(): Promise<void> {
    if (this.status === "idle" || this.status === "error" || this.status === "disposed") return Promise.resolve();
    let resolve!: () => void;
    const promise = new Promise<void>((r) => {
      resolve = r;
    });
    const timer = setTimeout(resolve, SETTLE_TIMEOUT_MS);
    this.settleWaiters.push(() => {
      clearTimeout(timer);
      resolve();
    });
    return promise;
  }

  private assertOpen(): void {
    if (this.status === "disposed") throw new ChatError(410, "chat_closed", "This chat was closed");
  }

  /** Earlier notes for a prompt (the memory book's `recallFor`), stamped by the manager; "" when there are none. */
  recall?: (prompt: string) => string;

  /**
   * The prompt with the earlier notes it should carry: once, then again after a compaction or a cut took them away.
   * Never for a slash command, for work the server does itself, or beside another chat that has them already.
   */
  private withRecall(text: string): string {
    if (!this.recall || this.reducer.recalledIn !== null || this.owner || this.side || this.purpose) return text;
    const words = visibleOfEnvelope(text).trim();
    if (!words || /^\/[\w:-]+(?:\s|$)/.test(words)) return text;
    const block = this.recall(words);
    return block ? `${text}\n\n${block}` : text;
  }

  // ---- commands -------------------------------------------------------------

  async send(text: string, mode: SendMode, images: ImageAttachment[] = [], options: { compactFirst?: boolean; /** The message is another agent's, the server's, or a guest's release (a delegation brief, a wake), so the item reads as one. */ origin?: "agent" | "guest" } = {}): Promise<void> {
    this.assertOpen();
    await this.withLiveCommand(() => this.sendInner(text, mode, images, options));
  }

  private async sendInner(text: string, mode: SendMode, images: ImageAttachment[], options: { compactFirst?: boolean; origin?: "agent" | "guest" }): Promise<void> {
    if (this.fallbackInProgress) throw new ChatError(409, "handoff_running", "This chat is being handed off");
    // A prompt-only side chat asks for read-only in every prompt it sends (normal, steering, and a
    // queued follow-up alike): the harness has no mode to enforce it, so the one line goes where the
    // work would start. A chat the harness really opens read-only gets none — its badge is enforced.
    if (this.side && !this.side.readOnly) text = `${SIDE_READ_ONLY_LINE}\n\n${text}`;
    // A chat started as a bot profile re-states that profile on every send, in the hidden
    // envelope (envelope.ts): a native compaction can drop what the session was once told, so
    // the identity and instructions go again, after the last marker is the only visible text.
    // Every mode goes through here (normal, steer, follow-up), and a room-owned chat never
    // carries one: a room builds its own envelope. A chat tagged with a bot but carrying no contract
    // (a delegated child) sends its prompt as written.
    if (this.bot?.contract) text = `${this.bot.contract}\n\n${text}`;
    // A prompt of the user's own takes the place of a scheduled continuation.
    this.clearContinue(true);
    // The harness echoes the prompt back as a user_message; remember that this one is not the
    // user's, and which of the two it is, so the item carries the provenance. Bounded: an
    // echo that never comes cannot leave more than a few marks behind.
    if (options.origin) this.reducer.pendingSources = [...this.reducer.pendingSources, options.origin].slice(-4);
    if (options.compactFirst && mode === "normal" && this.adapter.capabilities.supportsCompact && this.status === "idle") {
      // Compaction reports its own failure as a notice; the message goes either way.
      await this.compact();
    }
    if (images.length > 0) {
      const refs = images.map((i) => rememberImage(i.mimeType, i.data)).filter((r): r is ImageRef => r !== null);
      // A handful at most: a prompt the harness never echoes must not pin images forever.
      this.sentImages = [...this.sentImages, refs].slice(-8);
    }
    this.lastActivity = Date.now();
    this.lastSeen = this.lastActivity;
    const caps = this.adapter.capabilities;
    const busy = this.status === "running" || this.status === "stopping" || this.status === "compacting";
    switch (mode) {
      case "steer": {
        if (!caps.supportsSteer) throw new ChatError(400, "unsupported", "This harness cannot steer");
        if (this.status !== "running") throw new ChatError(409, "not_running", "Nothing is running to steer");
        await this.checkpoints?.beforePrompt(text);
        const expected = { text, mode };
        this.reducer.expectedMessage = expected;
        try {
          await this.live.steer(text, images);
        } catch (error) {
          if (this.reducer.expectedMessage === expected) this.reducer.expectedMessage = undefined;
          throw error;
        }
        return;
      }
      case "followUp":
        if (!caps.supportsFollowUp) throw new ChatError(400, "unsupported", "This harness has no follow-up queue");
        if (this.status !== "running") throw new ChatError(409, "not_running", "Nothing is running to follow");
        await this.checkpoints?.beforePrompt(text);
        await this.live.followUp(text, images);
        return;
      case "stopAndSend":
        if (busy) await this.abort();
        break;
      case "normal":
        if (busy) throw new ChatError(409, "busy", "The agent is busy; steer, queue a follow-up, or stop it first");
        break;
    }
    if (this.status === "error") this.status = "idle";
    // The run starts now, before its prompt is echoed: clients use this clock to tell the live turn
    // (whose prompt is newer) from the one before it (which must not open its fold for this gap).
    this.runStartedAt = Date.now();
    this.setStatus("running");
    // The files as they are before this prompt; the status already says busy, so nothing else starts meanwhile.
    await this.checkpoints?.beforePrompt(text);
    if (this.status !== "running") return;
    text = this.withRecall(text);
    this.timing.markHandoff();
    this.reducer.expectedMessage = { text, mode: "normal" };
    const busyBefore = this.reducer.busyCount();
    try {
      await this.live.prompt(text, images);
    } catch (error) {
      this.reducer.expectedMessage = undefined;
      this.reducer.notice("error", `Prompt rejected: ${errorMessage(error)}`, true);
      this.quiet = true;
      // A harness that answered "already processing" says the run is going (its adapter sends the
      // busy event with that answer), so the chat stays running instead of inviting another send.
      if (this.reducer.busyCount() === busyBefore) this.setStatus("idle");
      this.quiet = false;
      throw new ChatError(422, "prompt_rejected", errorMessage(error));
    }
  }

  // ---- the chain: what runs after this run, kept by the server ------------------------

  /** Replace the chain; `resume` lets a paused one go on. On an idle chat its first step runs at once. */
  setChain(steps: ChainStep[], resume = false): void {
    this.assertOpen();
    this.chain = steps;
    if (resume || steps.length === 0) this.chainPaused = null;
    this.emitChain();
    this.chainSoon();
  }

  private emitChain(): void {
    this.reducer.emit({ type: "chain", chain: this.chain.map((s) => ({ ...s })), paused: this.chainPaused });
  }

  private pauseChain(reason: string): void {
    if (this.chain.length === 0 || this.chainPaused) return;
    this.chainPaused = reason;
    this.emitChain();
  }

  /**
   * Pause the chain for a usage limit, unless its next step is a handoff: that step calls no model here, so a limited
   * chat can still continue elsewhere, which is the reason one queues a handoff.
   */
  private pauseChainLimited(reason: string): void {
    if (this.chain[0]?.kind === "handoff") return;
    this.pauseChain(reason);
  }

  /** setTimeout's ceiling; a longer wait re-arms when it fires. */
  private static readonly MAX_TIMER_MS = 2 ** 31 - 1;

  /**
   * Carry this chat on once a usage limit resets (and once the limit's own window
   * has passed, in the caller's read of it). The timer lives here, so it fires with
   * every browser closed; any prompt of the user's own, a stop, or null calls it off.
   */
  scheduleContinue(at: number | null): void {
    this.assertOpen();
    const remaining = at === null ? 0 : at - Date.now();
    if (at !== null && remaining <= 0) throw new ChatError(400, "bad_continue", "That time has passed");
    this.clearContinue(false);
    if (at !== null) {
      this.continueAt = at;
      this.armContinue(at, remaining);
    }
    this.reducer.emit({ type: "snapshot", snapshot: this.snapshot() });
  }

  private armContinue(at: number, remaining: number): void {
    this.continueTimer = setTimeout(() => void this.runContinue(at), Math.min(remaining, Chat.MAX_TIMER_MS));
    // A service that outlives its last browser must not be held open by this timer.
    this.continueTimer.unref?.();
  }

  private async runContinue(at: number): Promise<void> {
    this.continueTimer = undefined;
    if (this.status === "disposed") return;
    // An accepted appointment can cross its deadline while rearming; do not validate it as a new request.
    const remaining = at - Date.now();
    if (remaining > 0) {
      this.armContinue(at, remaining);
      return;
    }
    this.continueAt = null;
    this.reducer.emit({ type: "snapshot", snapshot: this.snapshot() });
    if (this.status !== "idle" && this.status !== "error") return;
    // A run that outlived the reset has no further continuation to schedule here; it may have its own result.
    this.clearContinue(true);
    try {
      await this.send(CONTINUE_TEXT, "normal");
    } catch (error) {
      this.reducer.notice("error", `Could not continue: ${errorMessage(error)}`, true);
    }
  }

  /** Drop a scheduled continuation, telling the clients when one was pending. */
  private clearContinue(notify: boolean): void {
    const pending = this.continueAt !== null || this.continueTimer !== undefined;
    if (this.continueTimer) clearTimeout(this.continueTimer);
    this.continueTimer = undefined;
    this.continueAt = null;
    if (pending && notify) this.reducer.emit({ type: "snapshot", snapshot: this.snapshot() });
  }

  /** The next step, once the events of the run that ended have gone out. */
  private chainSoon(): void {
    setTimeout(() => void this.advanceChain(), 0);
  }

  private async advanceChain(): Promise<void> {
    const [step, ...rest] = this.chain;
    if (!step || this.status !== "idle") return;
    // A pause for a usage limit does not hold a handoff step, which calls no model here (see pauseChainLimited).
    const limitedHandoff = step.kind === "handoff" && this.chainPaused !== null && this.chainPaused.startsWith(LIMITED_CHAIN);
    if (this.chainPaused && !limitedHandoff) return;
    if (this.limitedAccounts.length > 0) {
      // A send would wait for the reset; the handoff goes now, and its own rest of the chain goes with it.
      if (step.kind === "send") {
        this.pauseChain(limitedChainReason(this.limitedAccounts));
        return;
      }
    }
    if (this.chainPaused) {
      this.chainPaused = null;
      this.emitChain();
    }
    if (step.kind === "send") {
      this.chain = rest;
      this.emitChain();
      try {
        await this.send(step.text, "normal", [], { origin: "agent" });
      } catch (error) {
        this.chain = [step, ...this.chain];
        this.chainPaused = `Could not send the next message: ${errorMessage(error)}`;
        this.emitChain();
      }
      return;
    }
    // A handoff ends the chain here: the rest goes with the chat to the other harness (which says where this chat
    // went, in this chat and in the new one).
    this.chain = [];
    this.emitChain();
    try {
      if (!this.onChainHandoff) throw new Error("Handoffs cannot run here");
      await this.onChainHandoff(this, step, rest);
    } catch (error) {
      this.chain = [step, ...rest];
      this.chainPaused = `Could not hand off: ${errorMessage(error)}`;
      this.emitChain();
    }
  }

  /** Replace user turn `turn` and everything after it with `text`, in this same session (capabilities.supportsRewind). */
  async rewind(turn: number, text: string, images: ImageAttachment[] = []): Promise<void> {
    this.assertOpen();
    await this.withLiveCommand(() => this.rewindInner(turn, text, images));
  }

  private async rewindInner(turn: number, text: string, images: ImageAttachment[]): Promise<void> {
    if (!this.adapter.capabilities.supportsRewind || !this.live.rewind) throw new ChatError(400, "unsupported", `${this.adapter.displayName} cannot replace a past message`);
    if (this.status !== "idle" && this.status !== "error") throw new ChatError(409, "busy", "Wait until the agent is idle");
    if (turn > this.userTurns().length) throw new ChatError(400, "bad_turn", "There is no such message");
    if (images.length > 0) {
      const refs = images.map((i) => rememberImage(i.mimeType, i.data)).filter((r): r is ImageRef => r !== null);
      this.sentImages = [...this.sentImages, refs].slice(-8);
    }
    this.lastActivity = Date.now();
    this.lastSeen = this.lastActivity;
    if (this.status === "error") this.status = "idle";
    this.runStartedAt = Date.now();
    this.setStatus("running");
    await this.checkpoints?.beforePrompt(text);
    if ((this.status as ChatStatus) !== "running") return;
    // The cut shows everywhere at once; the new turn then streams in after it.
    this.reducer.truncateBeforeUserTurn(turn);
    this.checkpoints?.forgetFrom(turn);
    this.reducer.emit({ type: "snapshot", snapshot: this.snapshot() });
    this.timing.markHandoff();
    try {
      await this.live.rewind(turn, this.withRecall(text), images);
    } catch (error) {
      // The harness kept its history: show that again.
      const items = await this.live.history().catch(() => null);
      if (items) {
        this.reducer.truncateBeforeUserTurn(1);
        this.reducer.load(items, this.title || null);
      }
      this.reducer.notice("error", `Could not replace the message: ${errorMessage(error)}`, true);
      this.quiet = true;
      this.setStatus("idle");
      this.quiet = false;
      this.reducer.emit({ type: "snapshot", snapshot: this.snapshot() });
      throw new ChatError(422, "rewind_failed", errorMessage(error));
    }
  }

  async abort(): Promise<void> {
    this.assertOpen();
    // A stop calls off a continuation the user scheduled.
    this.clearContinue(true);
    if (this.status !== "running" && this.status !== "compacting" && this.status !== "stopping") return;
    // An idle abort never wakes a parked shell.
    if (!this.binding) return;
    this.reducer.expectedMessage = undefined;
    this.reducer.steeringEcho = undefined;
    this.pauseChain("Stopped");
    this.setStatus("stopping");
    for (const id of this.reducer.pendingIds()) this.reducer.resolveRequest(id, "Cancelled");
    try {
      await this.live.abort();
      this.reducer.queueLinks.reset();
    } catch (error) {
      this.reducer.notice("error", `Stop failed: ${errorMessage(error)}`);
    }
    await this.waitSettled();
    if (this.status === "stopping") {
      // The harness took the stop but never said the run was over (pi stopped inside an ask_user
      // question did this): end what its settle would have, so no row spins on an idle chat.
      this.reducer.endUnsettled();
      this.setStatus("idle");
    }
  }

  async setConfig(patch: ConfigPatch): Promise<void> {
    // A sleeping chat is not asked to take back the choice being replaced: that one may be gone, and then no pick could ever land.
    const slept = this.parkedConfig;
    if (slept) this.parkedConfig = { ...slept, ...(patch.model !== undefined ? { model: null } : {}), ...(patch.agent !== undefined ? { agent: null } : {}) };
    try {
      await this.withLiveCommand((live) => this.setConfigInner(live, patch));
    } catch (error) {
      if (this.parked) this.parkedConfig = slept;
      throw error;
    }
  }

  /** A person's own change from the chat's pickers: a permission mode among it is this session's from now on. */
  async pickConfig(patch: ConfigPatch): Promise<void> {
    await this.setConfig(patch);
    if (patch.permissionMode !== undefined) this.keepMode(patch.permissionMode);
  }

  private keepMode(mode: string): void {
    this.keptMode = mode;
    this.onKeptMode?.(this);
  }

  private async setConfigInner(live: LiveChat, patch: ConfigPatch): Promise<void> {
    // While starting the change waits for the harness, which applies it before any run.
    const idle = this.status === "idle" || this.status === "error" || this.status === "starting";
    // A primary agent affects the next model call, so it follows the model's idle-only rule.
  // A permission mode is the exception: it can change mid-run, as Claude Code's own Shift+Tab does.
    if (!idle && (patch.model !== undefined || patch.thinkingLevel !== undefined || patch.agent !== undefined)) {
      throw new ChatError(409, "busy", "Settings can only change while the agent is idle");
    }
    const caps = this.adapter.capabilities;
    if (patch.permissionMode !== undefined && !caps.supportsPermissionMode) {
      throw new ChatError(400, "unsupported", "This harness has no permission modes");
    }
    if (patch.model !== undefined && !caps.supportsModelSelection) {
      throw new ChatError(400, "unsupported", "This harness cannot change models");
    }
    if (patch.thinkingLevel !== undefined && !caps.supportsThinkingLevel) {
      throw new ChatError(400, "unsupported", "This harness has no thinking levels");
    }
    if (patch.thinkingLevel === "" && !caps.supportsThinkingDefault) throw new ChatError(400, "unsupported", "This harness cannot clear its thinking override");
    if (patch.agent !== undefined && !caps.supportsAgentSelection) {
      throw new ChatError(400, "unsupported", "This harness has no selectable primary agents");
    }
    if (patch.permissionMode !== undefined && patch.permissionMode !== this.reducer.config.permissionMode) this.processPermissionChanged = true;
    try {
      await live.setConfig(patch);
    } catch (error) {
      throw new ChatError(422, "config_rejected", errorMessage(error));
    }
    this.reducer.replaceConfig(await live.getConfig());
    if (patch.model !== undefined) await this.refreshContext();
  }

  /** The harness's "/" commands; an empty list when it cannot say (the menu then offers the app's own). */
  async commands(): Promise<SlashCommand[]> {
    this.assertOpen();
    // /rewind-to is Edit's and Retry's: run by hand it would move the session without this chat knowing.
    // Asked afresh while there is a child to ask: skills and extensions come and go. A parked chat has the last list.
    const live = this.binding;
    const list = live ? await live.listCommands().catch(() => null) : null;
    if (list) this.commandsCache = list;
    return (list ?? (live ? [] : this.commandsCache) ?? []).filter((c) => c.name !== REWIND_COMMAND);
  }

  /** Read the harness's models again, and with them how full the context is: a model's window is part of what the harness says of it. */
  async refreshModels(): Promise<void> {
    this.assertOpen();
    await this.withLiveCommand(async (live) => {
      await live.refreshModels();
      this.reducer.replaceConfig(await live.getConfig());
      await this.refreshContext();
    });
  }

  /**
   * Put this queue in place of the one the harness holds: a queued message
   * edited or removed before it ran. Only while a run is going (nothing waits
   * otherwise); the harness's own queue event then updates every viewer.
   */
  async replaceQueue(queue: QueueState): Promise<void> {
    this.assertOpen();
    if (!this.adapter.capabilities.supportsQueueEdit) throw new ChatError(400, "unsupported", "This harness cannot change its queue");
    if (this.status !== "running") throw new ChatError(409, "not_running", "Nothing is queued: the run has ended");
    await this.ensureLive();
    if (!this.live.replaceQueue) throw new ChatError(400, "unsupported", "This harness cannot change its queue");
    const cancel = this.reducer.queueLinks.revise(queue);
    try {
      await this.live.replaceQueue(queue);
    } catch (error) {
      cancel();
      throw error;
    }
  }

  /** A fallback offer or outcome in this chat's transcript, kept live like every notice. */
  fallbackNotice(id: string, text: string, fallback?: NoticeItem["fallback"], chatId?: string): void {
    if (this.status === "disposed") return;
    this.fallbackAwaitingDecision = fallback !== undefined;
    this.reducer.put({ kind: "notice", id, level: "info", text, ambient: true, ...(fallback ? { fallback } : {}), ...(chatId ? { chatId } : {}) });
  }

  /**
   * A line in this chat's transcript that no harness said: awui's own record of something that happened to the chat
   * (the new chat a handoff went to, which a client can open from it). Live state, like every notice.
   */
  note(text: string, more: { chatId?: string } = {}): void {
    this.assertOpen();
    this.reducer.notice("info", text, undefined, more);
  }

  /**
   * A line in this chat's transcript that no harness said, at the level the client colours it: a
   * server-side refusal the person must read (a credential-shaped memory edit), which arrives after
   * an answer has already been handed in, so a closed chat takes nothing and throws nothing.
   */
  notice(level: "info" | "warning" | "error", text: string): void {
    if (this.status === "disposed") return;
    this.reducer.notice(level, text, true);
  }

  async rename(name: string): Promise<void> {
    this.assertOpen();
    if (!this.adapter.capabilities.supportsRename) throw new ChatError(400, "unsupported", "Rename is not supported");
    await this.withLiveCommand(async (live) => {
      await live.rename(name);
      this.reducer.setTitle(name);
      this.onStructural?.(this);
    });
  }

  async compact(instructions?: string): Promise<void> {
    this.assertOpen();
    if (!this.adapter.capabilities.supportsCompact) throw new ChatError(400, "unsupported", "Compact is not supported");
    if (this.status !== "idle") throw new ChatError(409, "busy", "Compact only while idle");
    await this.withLiveCommand(async () => {
      // Looked at again: two commands can wait on the same child, and only one may start.
      if (this.status !== "idle") throw new ChatError(409, "busy", "Compact only while idle");
      this.setStatus("compacting");
      try {
        await this.live.compact(instructions);
      } catch (error) {
        this.reducer.notice("error", `Compaction failed: ${errorMessage(error)}`);
      } finally {
        // Re-read: events during the await may have moved the status on.
        if ((this.status as ChatStatus) === "compacting") this.setStatus("idle");
      }
    });
  }

  /** What this session's file holds from before the compaction the transcript starts at, never part of its turns. */
  async earlier(): Promise<ChatItem[]> {
    return this.nativeId ? earlierItems(this.adapter, { cwd: this.workspace.path, nativeId: this.nativeId }, this.reducer.items) : [];
  }

  /** A subagent's own transcript, as display items: read from the file its harness wrote. */
  async subagentTranscript(toolId: string, runId: string): Promise<{ run: SubagentRun; items: ChatItem[] }> {
    // A call from before a compaction is read from the same place its row was.
    const tool = this.reducer.item(toolId) ?? (await this.earlier()).find((item) => item.id === toolId);
    const run = tool?.kind === "tool" ? tool.subagents?.runs.find((r) => r.id === runId) : undefined;
    if (!tool || tool.kind !== "tool" || !run) throw new ChatError(404, "no_subagent", "No such subagent in this chat");
    const callId = toolId.replace(/^t:/, "");
    if (this.nativeId && this.adapter.subagentTranscript) {
      const items = await this.adapter.subagentTranscript({ nativeId: this.nativeId, cwd: this.workspace.path }, run).catch(() => null);
      if (items) return { run, items };
    }
    const file =
      transcriptFile(callId, runId) ??
      (this.nativeId && this.adapter.subagentTranscriptFile ? await this.adapter.subagentTranscriptFile({ nativeId: this.nativeId, cwd: this.workspace.path }, run) : null);
    if (!file) return { run, items: [] };
    let text: string;
    try {
      const { size } = await fs.stat(file);
      // Head and tail of an enormous one: its brief and how it ended.
      text = size > MAX_TRANSCRIPT_BYTES ? await readEnds(file, size) : await fs.readFile(file, "utf8");
    } catch {
      return { run, items: [] };
    }
    const messages = transcriptRecords(text) ?? branchMessages(text);
    return { run, items: historyToItems(messages) };
  }

  answer(requestId: string, answer: InteractionAnswer, denialReason?: string): string {
    this.assertOpen();
    // A `dc-` request is this server's own decision gate, not the harness's: the person answers
    // it through the same route, but the recorded answer goes to the gate, never to the harness,
    // which did not ask a question of its own.
    if (requestId.startsWith(GATE_REQUEST_PREFIX)) {
      if (!this.decisionGate) throw new ChatError(409, "request_resolved", "This request was already answered or cancelled");
      const request = this.reducer.pendingRequest(requestId);
      if (!request) throw new ChatError(409, "request_resolved", "This request was already answered or cancelled");
      if (denialReason && !isDenial(request, answer)) throw new ChatError(400, "bad_denial_reason", "A reason belongs only with this approval's Deny answer");
      const outcome = describeAnswer(request, answer);
      // The gate records the verdict and wakes the parked call; false is an already-answered decision.
      if (!this.decisionGate(requestId, outcome, answer, denialReason)) throw new ChatError(409, "request_resolved", "This decision was already answered");
      // The transcript item keeps the answer beside the question, as any request's outcome does.
      this.reducer.resolveRequest(requestId, outcome, denialReason);
      return outcome;
    }
    // A `mem-` or `rtn-` card is this server's own proposal gate, not the harness's: the person
    // answers it through the same route, but the recorded answer goes to the gate, never to the
    // harness, which did not ask a question of its own. A `mem-<id>-edit` input carries the edited
    // row, and an `rtn-<id>-edit` input the routine's edited prompt.
    const proposal = requestId.startsWith(MEM_REQUEST_PREFIX)
      ? { gate: this.memoryGate, word: "memory" }
      : requestId.startsWith(RTN_REQUEST_PREFIX)
        ? { gate: this.routineGate, word: "routine" }
        : null;
    if (proposal !== null) {
      if (!proposal.gate) throw new ChatError(409, "request_resolved", "This request was already answered or cancelled");
      const request = this.reducer.pendingRequest(requestId);
      if (!request) throw new ChatError(409, "request_resolved", "This request was already answered or cancelled");
      if (denialReason && !isDenial(request, answer)) throw new ChatError(400, "bad_denial_reason", "A reason belongs only with this approval's Deny answer");
      const outcome = describeAnswer(request, answer);
      // The gate settles the card itself, once what the answer asks for actually happened: a card
      // resolved here would read as accepted before the write, and a write that fails (a full list,
      // a refused secret, a stale bot) would read as accepted anyway. false is an answered card.
      const settled = proposal.gate(requestId, outcome, answer, denialReason);
      if (settled === false) throw new ChatError(409, "request_resolved", `This ${proposal.word} card was already answered`);
      return settled;
    }
    const request = this.reducer.pendingRequest(requestId);
    if (!request) throw new ChatError(409, "request_resolved", "This request was already answered or cancelled");
    if (denialReason && !isDenial(request, answer)) throw new ChatError(400, "bad_denial_reason", "A reason belongs only with this approval's Deny answer");
    const outcome = describeAnswer(request, answer);
    // A secret the person typed for the harness is kept here, in memory only and bounded, so a bot
    // memory row that repeats it can be refused: the model saw it, and memory never stores secrets.
    this.rememberSecret(request, answer);
    // Synchronous check-deliver-resolve: the first answer wins, later ones see 409.
    const delivered = this.live.answer(requestId, answer);
    if (!delivered) {
      this.reducer.resolveRequest(requestId, "Cancelled");
      throw new ChatError(409, "request_resolved", "The harness no longer waits for this request");
    }
    this.reducer.resolveRequest(requestId, outcome, denialReason);
    if (denialReason) this.onDenied?.(this, request, denialReason);
    return outcome;
  }

  /**
   * Put one of this server's own pending decisions on the chat as a regular request item: the
   * same card, stream, snapshot, and answer route as any harness question, so the person answers
   * a worker's `request_decision` without knowing it came from the orchestrator. Routed through
   * the reducer's request path, so the ask's push note and the overview refresh fire as they do
   * for a harness question; the answer is resolved by `answer` through the installed gate.
   */
  addPendingDecision(request: InteractionRequest): void {
    this.assertOpen();
    if (!request.id.startsWith(GATE_REQUEST_PREFIX)) throw new ChatError(400, "bad_request_id", `A decision gate request's id starts with ${GATE_REQUEST_PREFIX}`);
    this.apply({ type: "request", request });
  }

  /** The `dc-` request still waiting on the chat, or undefined: the gate's question as the person sees it. */
  pendingDecision(requestId: string): InteractionRequest | undefined {
    if (!requestId.startsWith(GATE_REQUEST_PREFIX)) return undefined;
    return this.reducer.pendingRequest(requestId);
  }

  /**
   * Take one of this server's own pending decision cards back with no answer: the parked caller
   * gave up (its wait ended), so the card must not linger as answerable for a pin that will
   * never come. No-op when the card is already gone — answered, cancelled, or the chat closed.
   */
  cancelPendingDecision(requestId: string): void {
    if (!requestId.startsWith(GATE_REQUEST_PREFIX)) return;
    if (!this.reducer.pendingRequest(requestId)) return;
    this.reducer.resolveRequest(requestId, "Cancelled");
  }

  /**
   * Put one of this server's own memory cards on the chat as a regular request item: the
   * same Remember-this card, stream, snapshot, and answer route as any harness question, so
   * the person answers a bot's `memory_propose` without knowing it came from the orchestrator.
   */
  addPendingMemory(request: InteractionRequest): void {
    this.assertOpen();
    if (!request.id.startsWith(MEM_REQUEST_PREFIX)) throw new ChatError(400, "bad_request_id", `A memory gate request's id starts with ${MEM_REQUEST_PREFIX}`);
    this.apply({ type: "request", request });
  }

  /** The `mem-` card still waiting on the chat, or undefined: the gate's question as the person sees it. */
  pendingMemory(requestId: string): InteractionRequest | undefined {
    if (!requestId.startsWith(MEM_REQUEST_PREFIX)) return undefined;
    return this.reducer.pendingRequest(requestId);
  }

  /**
   * Settle one of this server's own memory cards with what its answer came to. The gate calls this
   * after the row is saved (or refused), never the answer route: a card resolved before the save
   * would read as stored. No-op when the card is already gone — answered, cancelled, or closed.
   */
  settleMemory(requestId: string, outcome: string): void {
    if (!requestId.startsWith(MEM_REQUEST_PREFIX)) return;
    if (!this.reducer.pendingRequest(requestId)) return;
    this.reducer.resolveRequest(requestId, outcome);
  }

  /**
   * Put one of this server's own routine cards on the chat as a regular request item: the same
   * card, stream, snapshot, and answer route as any harness question, so the person answers a
   * chat's `routine_propose` without knowing it came from the orchestrator.
   */
  addPendingRoutine(request: InteractionRequest): void {
    this.assertOpen();
    if (!request.id.startsWith(RTN_REQUEST_PREFIX)) throw new ChatError(400, "bad_request_id", `A routine gate request's id starts with ${RTN_REQUEST_PREFIX}`);
    this.apply({ type: "request", request });
  }

  /** The `rtn-` card still waiting on the chat, or undefined: the gate's question as the person sees it. */
  pendingRoutine(requestId: string): InteractionRequest | undefined {
    if (!requestId.startsWith(RTN_REQUEST_PREFIX)) return undefined;
    return this.reducer.pendingRequest(requestId);
  }

  /**
   * Settle one of this server's own routine cards with what its answer came to. The gate calls this
   * after the routine exists (or the create was refused), never the answer route: a card resolved
   * before the save would read as created. No-op when the card is already gone.
   */
  settleRoutine(requestId: string, outcome: string): void {
    if (!requestId.startsWith(RTN_REQUEST_PREFIX)) return;
    if (!this.reducer.pendingRequest(requestId)) return;
    this.reducer.resolveRequest(requestId, outcome);
  }

  /**
   * The secret values this chat's person typed for its harness, newest last: what a memory edit
   * must not repeat. In memory only — the words went to the harness and were never stored here.
   */
  secretValues(): string[] {
    return [...this.secretAnswers];
  }

  /** Keep a secret answer's value, bounded, so a memory write carrying it can be refused. */
  private rememberSecret(request: InteractionRequest, answer: InteractionAnswer): void {
    if (request.secret !== true || answer.kind !== "input") return;
    const value = answer.value.trim();
    if (value.length < 8) return;
    this.secretAnswers.push(value);
    if (this.secretAnswers.length > MAX_SECRET_ANSWERS) this.secretAnswers.shift();
  }

  /** A pending `form` request's own HTML, which the form-document route serves. */
  pendingForm(requestId: string): string | undefined {
    const request = this.reducer.pendingRequest(requestId);
    return request?.kind === "form" ? this.binding?.formHtml?.(requestId) : undefined;
  }

  /** Close the chat once: concurrent and repeated calls share the one close and await its checkpoint flush. */
  dispose(reason: string): Promise<void> {
    if (this.closing) return this.closing;
    if (this.status === "disposed") return Promise.resolve();
    this.phase = "closing";
    this.closing = this.close(reason);
    return this.closing;
  }

  private async close(reason: string): Promise<void> {
    // A closed chat keeps no timer.
    this.clearContinue(false);
    if (this.viewersTimer) clearTimeout(this.viewersTimer);
    this.reducer.jobFiles.stop();
    for (const id of this.reducer.pendingIds()) this.reducer.resolveRequest(id, "Cancelled");
    this.reducer.flushNow();
    this.status = "disposed";
    this.runStartedAt = null;
    this.log.record({ type: "status", status: "disposed", runStartedAt: null });
    this.log.record({ type: "disposed", reason });
    this.unsubscribe?.();
    this.unsubscribe = null;
    const waiters = this.settleWaiters;
    this.settleWaiters = [];
    for (const w of waiters) w();
    this.log.closeAll();
    // Join a parking or waking transition before releasing: a late wake child is disposed exactly once.
    if (this.transition) await this.transition.catch(() => undefined);
    try {
      const live = this.binding;
      this.binding = null;
      if (live) await live.dispose();
    } finally {
      this.phase = "closing";
      // The checkpoint list is written without waiting, and onDisposed is what lets the session be resumed: the
      // resume must read this chat's list. Awaited only here, after the status above, so a second dispose that
      // comes in meanwhile returns at the guard instead of running all of this again.
      await this.checkpoints?.flush().catch(() => undefined);
      this.onDisposed?.(this);
    }
  }
}

export function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  return String(error);
}
