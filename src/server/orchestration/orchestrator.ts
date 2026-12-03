// The front door of the orchestration surface: it turns a tool call from a chat's harness
// child into a durable delegated task, watches the child chat to a terminal state, and
// keeps the record in the state folder. A child is an ordinary chat — openable, listed,
// resumable — so this module owns only the cross-chat bookkeeping (which task belongs to
// which chat, how it ended, what to tell the parent), never a transcript of its own.
//
// One watcher per running task subscribes to the child's stream and unsubscribes at
// settle, so an idle child can be reaped like any other chat. A cancel bumps the task's
// generation first, which drops late events from the run that was stopped.
import { randomBytes } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { createHandoffBundle, snapshotWorkingTree, transcriptDigest, uploadHandoff, type HandoffSnapshot } from "../mesh/handoff.js";
import { isApproval } from "../../shared/approval.js";
import { orchestrationCardText } from "../../shared/orchestration-card.js";
import { cadenceLabel, cadenceProblem } from "../../shared/routine-schedule.js";
import { MAX_DELEGATED_TASKS, type ChatItem, type ChatLineage, type ChatStatus, type DelegatedTaskView, type InteractionRequest, type InteractionAnswer, type NoticeAction, type Routine, type RoutineInput, type SendMode, type SessionUsage, type WorkspaceInfo } from "../../shared/protocol.js";
import type { BoardManager } from "../boards/types.js";
import { ChatError, errorMessage, namespacedSessionId, type Chat } from "../chats/chat.js";
import { git } from "../git.js";
import { worktreeProblem } from "../worktrees.js";
import type { ChatManager } from "../chats/manager.js";
import type { HarnessRegistry } from "../harness/registry.js";
import type { HarnessAdapter } from "../harness/types.js";
import type { WorktreeService } from "../worktrees.js";
import type { Workspaces } from "../workspaces.js";
import type { AgentStatuses } from "../agent-status.js";
import type { ModelCatalog } from "../model-catalog.js";
import { modelAllowed, modelRefusal, type ModelPolicy } from "./model-policy.js";
import { readPage } from "./read.js";
import { PlanStore, type PlanRecord } from "./plan-store.js";
import type { z } from "zod";
import type { Plan, PlanTask } from "./plans.js";
const planWaiters = new Map<string, { resolve: () => void; reject: (error: unknown) => void }>();
import { TaskStore } from "./store.js";
import {
  DEFAULT_WAIT_MS,
  delegateTaskSchema,
  findTool,
  listProfiles,
  listProfilesSchema,
  taskCancelSchema,
  taskReviewSchema,
  taskStatusSchema,
  planEditSchema,
  threadReadSchema,
  threadSendSchema,
  threadWaitSchema,
  peerFilesSchema,
  peerHandoffSchema,
  meshPeerAddSchema,
  meshPeerPairSchema,
  meshPeerSyncConfigSchema,
  requestDecisionSchema,
  memoryProposeSchema,
  routineProposeSchema,
  prReadSchema,
  ciLogsSchema,
  prCreateSchema,
  ciRerunSchema,
  prWatchSchemaOrch,
  prUnwatchSchemaOrch,
  MAX_DELEGATE_BRIEF_CHARS,
  callerKind,
  isReadOnlyPermissionMode,
  knownButRefusedForCaller,
  budgetLine,
  setStatus,
  setStatusSchema,
  type ToolContext,
  type ToolOutput,
} from "./tools.js";
import {
  ROUTINE_ACCEPT,
  ROUTINE_ACCEPT_ON,
  ROUTINE_DECLINE,
  ROUTINE_EDIT,
  ROUTINE_SECRET_REFUSAL,
  RoutineProposalFull,
  RoutineProposalStore,
  RTN_REQUEST_PREFIX,
  intervalCadence,
  newProposalId,
  routineCardOf,
  type RoutineProposal,
} from "./routine-propose.js";
import type { OrchestrationLimits } from "./limits.js";
import { failingChecks, failingLog, prReadText, readPullRequest, rerunFailed, resolvePullRequest, watchSummary } from "./pr-tools.js";
import { checkRunId, readPrSnapshot } from "../pr-watches.js";
import { pushBranch, createPullRequest } from "../github.js";
import { MEM_REQUEST_PREFIX, looksSecret, type MemoryProposal } from "../boards/bot-memory.js";
import { checkSpend, emptySpend, foldUsage as foldSpendUsage, raiseOrStop, startOfDayUtc, type BotSpend } from "../boards/budgets.js";
import { botChatContract } from "../boards/context.js";
import type { AuditEntry } from "../mesh/audit.js";
import type { PeerConnection, PeerManager } from "../mesh/manager.js";
import { PeerHarnessAdapter } from "../mesh/peer-adapter.js";
import { nodeIdOf } from "../mesh/identity.js";
import type { MeshPeerEntry } from "../mesh/peer-store.js";
import { meshPeerSchema } from "../user-config.js";
import type { AgentProfileConfig } from "../config.js";
import { denial, formatElapsed, firstLine, isReviewed, MAX_ERROR_CHARS, MAX_RESULT_CHARS, MAX_TITLE_CHARS, viewOf, type StoredTask, type TaskScope } from "./types.js";
import { GATE_REQUEST_PREFIX, DecisionStore, decisionViewOf, gateRequestOf, type StoredDecision } from "./decisions.js";
import { normalizeScope, scratchDirFor, makeGuard, judgeRequest, judgeSettled, wouldRefuse, blockedNotice, landedNotice, assignmentEnvelope, scopeNote, MAX_SCOPE_RECENT, type ScopeGuard, type ScopeViolation } from "./scope.js";
import { escapeEnvelopeMarkers } from "../envelope.js";
import { MAX_WAKE_ATTEMPTS, WAKE_COALESCE_MS, WAKE_RETRY_MS, wakeReport } from "./wake.js";
import type { IntegrationReview } from "./review.js";
import type { Heartbeats, StoredHeartbeat } from "../heartbeats.js";
import { viewOf as heartbeatViewOf } from "../heartbeats.js";
import { ResidentStore } from "./residents.js";
import { scheduleHeartbeatSchema, residentAgentSchema } from "./tools.js";
import type { PrWatches } from "../pr-watches.js";

/** What a spend check needs of a bot: its id and its caps, from a profile or a chat's own tag. */
interface BotCaps {
  id: string;
  name: string;
  maxCost: number | null;
  maxInvocations: number | null;
}

/** How long a cancel waits for the child to settle before it says so. */
const CANCEL_SETTLE_MS = 5_000;
/**
 * The request id of a pairing card. `dc-` makes it a gate id the ordinary answer route takes,
 * and the rest can never collide with a StoredDecision's hex id — the decisions' own gate
 * falls through untouched.
 */
const MESH_PAIR_REQUEST_PREFIX = "dc-mesh-pair-";

/**
 * The request id of a PR tool's approval card (pr_create, ci_rerun). It carries the same
 * `dc-` prefix the ordinary answer route takes, and its own tail so it can never collide
 * with a StoredDecision's hex id; the answer route falls through to `answerPrApproval`.
 */
const PR_REQUEST_PREFIX = "dc-pr-";

/** One PR approval card in flight, and the person's verdict once given. */
interface PrApprovalPending {
  chatId: string;
  answer: InteractionAnswer | null;
  wake: (() => void) | null;
}

/** What a declined or unanswered card answers: nothing was pushed, nothing re-run. */
const PR_DECLINED: ToolOutput = { text: "The person declined; nothing was pushed, re-run, or created.", data: { state: "declined" } };
/** The one sentence a refused secret gets: the card, the notice, and the bot's own answer all say it. */
const MEMORY_SECRET_REFUSAL = "That looks like a credential: memory never stores secrets — use your keychain or password manager instead";

/**
 * The environment's own credential values, for refusing a memory row that repeats one. The name
 * filter is KEY, TOKEN, SECRET, PASSWORD, or PAT — with one exception: a bare PAT also names PATH,
 * whose value is a list of folders, and a work-log line naming any of them would be refused for
 * nothing. So a PAT here does not go on with an H.
 */
function environmentSecrets(): string[] {
  const values: string[] = [];
  for (const [name, value] of Object.entries(process.env)) {
    if (typeof value !== "string" || value.length < 8) continue;
    if (!/KEY|TOKEN|SECRET|PASSWORD|PAT(?!H)/i.test(name)) continue;
    values.push(value);
  }
  return values;
}

/** One pairing card in flight: the link it was raised over, the key and SAS it showed, and the person's verdict once given. */
interface MeshPairPending {
  chatId: string;
  peer: string;
  connection: PeerConnection;
  serverKey: Buffer;
  /** The SAS the card showed; a later handshake must derive the same one or nothing is pinned. */
  sas: string;
  answer: "approve" | "deny" | null;
  wake: (() => void) | null;
}

/** A task's last answer line is announced only when the line itself changes. */
const ACTIVITY_LINE = 300;

/** Whether two peer entries name the same way to reach one machine (the fields add saves). */
function sameTransport(a: MeshPeerEntry, b: MeshPeerEntry): boolean {
  return a.tls === b.tls && a.ssh === b.ssh && a.docker === b.docker && a.awui_path === b.awui_path;
}

export interface OrchestratorDeps {
  chats: ChatManager;
  registry: HarnessRegistry;
  workspaces: Workspaces;
  boards?: BoardManager;
  /**
   * The projects' managed worktrees (worktrees.ts): `isolation: "worktree"` creates the
   * child's own checkout here. Absent leaves isolation saying it is not wired.
   */
  trees?: WorktreeService;
  /** `<stateDir>/orchestration/tasks.json`; null keeps the records in memory only (tests). */
  file: string | null;
  /** How long a parent's finished children gather before one report wakes it (WAKE_COALESCE_MS; tests shorten it). */
  wakeCoalesceMs?: number;
  /** `<stateDir>/orchestration/decisions.json`; null keeps the records in memory only (tests). */
  decisionsFile?: string | null;
  /**
   * `<stateDir>/orchestration/routine-proposals.json`: the routine cards a person has not answered
   * yet. Absent keeps them in memory only, so nothing survives a restart.
   */
  routineProposalsFile?: string | null;
  /**
   * Save a routine the way the Routines dialog does (`PUT /api/routines`, app.ts's own checks and
   * caps): the one path a person's Accept creates through. Absent leaves `routine_propose` saying
   * routines are not wired on this server.
   */
  saveRoutine?: (input: RoutineInput) => Promise<Routine>;
  /** Where `set_status` writes (agent-status.ts); absent leaves the tool saying it is not wired. */
  statuses?: AgentStatuses;
  /**
   * The review ledger (review.ts): finished isolated workers are recorded here for a
   * person's review, and a task's panel reads its decision. Absent leaves isolation
   * saying it is not wired.
   */
  review?: IntegrationReview;
  /**
   * The shared agent profiles (config.yml's `agent_profiles:`), read at each use so a
   * Settings change applies without a restart. Absent leaves only bots and harness defaults.
   */
  profiles?: () => AgentProfileConfig[];
  /** The same project catalogs the start screen serves, shared with list_profiles. */
  modelCatalog?: ModelCatalog;
  /** The config's effective model allow/deny rules, read at each use. Absent enforces no restriction. */
  modelPolicy?: () => ModelPolicy;
  /**
   * Tag a resident's session with its bound bot (marks.setBot, first tag wins), so the thread
   * shows under that bot in Team. Absent leaves resident sessions untagged.
   */
  tagSession?: (sessionId: string, botId: string) => void;
  /**
   * Move a resident's tag when its binding changes (marks.replaceBot): cleared on unbind, moved on
   * rebind, and only when the tag is still the one the old binding wrote. Absent leaves the tag alone.
   */
  replaceBot?: (sessionId: string, from: string, to: string | null) => void;
  /**
   * Whether a hit budget may post its Needs-you line now (budget-notes.ts: once per budget per
   * UTC day). Absent posts every time, which tests use; a live server always wires it.
   */
  budgetNotes?: (key: string) => boolean;
  log: (message: string) => void;
  /**
   * The limits in force now: config.yml's `orchestration:` block, read at each use (index.ts), so a
   * changed number applies without a restart. Tests hand in a fixed set.
   */
  limits: () => OrchestrationLimits;
  /** The heartbeat store (heartbeats.ts); absent leaves the tool saying it is not wired. */
  /** The heartbeat store (heartbeats.ts); absent leaves the tool saying it is not wired. */
  heartbeats?: Heartbeats;
  /**
   * The per-session PR activity watches (pr-watches.ts); absent leaves pr_watch and pr_unwatch
   * saying they are not wired, and the read tools answering without them.
   */
  prWatches?: () => PrWatches | undefined;
  /**
   * The mesh peers a delegation may name (manager.ts). Absent, or with enabled() false,
   * leaves every peer task refused with mesh_off; the rest of the shape is config.yml's
   * `mesh:` block, read at each use so a file change applies without a restart.
   */
  peers?: {
    manager: PeerManager;
    enabled: () => boolean;
    chats: () => "lead-only" | "all";
    maxRemoteTasks: () => number;
    /**
     * The owner's half of the mesh, for the add/pair/sync tools: the same
     * peers.json store the Settings dialog writes, and the config.yml writer.
     * Absent leaves those tools answering that administration is not wired.
     */
    admin?: {
      saved: { list(): Promise<MeshPeerEntry[]>; add(entry: unknown): Promise<void> };
      localName: () => string;
      syncConfig: (names?: string[]) => Promise<{ moved: string[]; kept: { name: string; reason: string }[]; unknown: string[] }>;
    };
    /**
     * The mesh audit log (mesh/audit.ts): one line per add and per pairing attempt, so a pin
     * made while the owner was not at the keyboard is still readable in `awui peer log`.
     * Absent skips the entries. Never carries a SAS — the digits are for the confirmation
     * card alone, and the log is not a channel to leak them into.
     */
    audit?: { append(entry: Omit<AuditEntry, "ts">): Promise<void> };
  };
}

export class Orchestrator {
  private readonly store: TaskStore;
  private tasks: StoredTask[] = [];
  private loading: Promise<void> | null = null;
  readonly plans: PlanStore;
  /** One unsubscribe per running task, taken at settle so the child can be reaped. */
  private readonly watchers = new Map<string, () => void>();
  /** Callers parked in thread_wait, by task id. */
  private readonly waiters = new Map<string, Set<() => void>>();

  /** One coalescing timer per parent, so a burst of finishes arrives as one message. */
  private readonly wakeTimers = new Map<string, NodeJS.Timeout>();
  /** Parents whose report is being written right now: a second flush must not send it twice. */
  private readonly flushingWakes = new Set<string>();
  /** One wall-clock timer per running task: a run nobody stops must not run for days. */
  private readonly clocks = new Map<string, NodeJS.Timeout>();
  /** Each chat's recent call times, for the per-minute budget. */
  private readonly callTimes = new Map<string, number[]>();
  /** Each task's write-scope guard, taken at delegate and dropped at settle (scope.ts judges with it). */
  private readonly guards = new Map<string, ScopeGuard>();
  /** Out-of-scope paths already noted per task, so a preempt denial and its errored tool_end count once. */
  private readonly noted = new Map<string, Set<string>>();
  /** Wake prompts delivered per parent in the last hour, keyed as the ledger's pending reports are. */
  private readonly wakeTimes = new Map<string, number[]>();
  private readonly residents: ResidentStore;
  private readonly residentOpen = new Map<string, Promise<unknown>>();
  /** The routine proposals' one store: read on demand, so no ledger needs loading at start. */
  private readonly proposals: RoutineProposalStore;
  constructor(private readonly deps: OrchestratorDeps) {
    this.store = new TaskStore(deps.file);
    this.residents = new ResidentStore(deps.file ? deps.file.replace(/tasks\.json$/, "residents.json") : null);
    this.plans = new PlanStore(deps.file ? deps.file.replace(/tasks\.json$/, "plans.json") : null, (plan) => {
      const parent = this.deps.chats.peek(plan.parentChatId) ?? this.deps.chats.list().find((chat) => chat.sessionId !== null && chat.sessionId === plan.parentSessionId);
      parent?.announce({ type: "plan", plan: this.planView(plan) });
      if (parent && !parent.plan) parent.plan = () => this.planFor(parent) ?? null;
    });
    this.decisionStore = new DecisionStore(deps.decisionsFile ?? null);
    this.proposals = new RoutineProposalStore(deps.routineProposalsFile ?? null);
  }

  /** The limits in force for this call: read every time, so a file change applies without a restart. */
  private get limits(): OrchestrationLimits {
    return this.deps.limits();
  }

  /** One result's data becomes one compact text record, appended for live streaming and native history. */
  async run(name: string, rawArgs: unknown, caller: Chat): Promise<ToolOutput> {
    const output = await this.callTool(name, rawArgs, caller);
    // The marker is supplementary bounded data, not ordinary prose to clip before a PR/CI result can be read.
    return /^(?:pr_read|ci_logs|pr_watch|pr_unwatch|pr_create|ci_rerun|routine_propose)$/.test(name) ? { ...output, text: `${orchestrationCardText(name, output.data)}\n${output.text}`, truncated: false } : output;
  }

  /** Run one tool call as `caller`. The tool's own schema validates the arguments first. */
  private async callTool(name: string, rawArgs: unknown, caller: Chat): Promise<ToolOutput> {
    const tool = findTool(name);
    if (!tool) throw denial(400, "unknown_tool", `No such tool: ${name}`);
    if (!this.limits.enabled) throw denial(404, "orch_off", "Orchestration is turned off in config.yml (orchestration.enabled)");
    await this.ready();
    this.countCall(caller.chatId);
    const kind = callerKind(caller);
    if (knownButRefusedForCaller(name, kind)) throw denial(403, "caller_read_only", `${name} is not available to a read-only caller`);
    // A dispatcher's bot flag is re-read on every call, so turning it off stops a live thread at its next
    // call, not at its next open. Mode-restricted normal harnesses get a group-derived gate, not a bot exemption.
    if (caller.adapter.capabilities.readOnlyHarness && !(await this.isDispatcher(caller))) throw denial(403, "caller_read_only", `${caller.adapter.displayName} cannot coordinate: this thread is not a dispatcher bot's`);
    const args = rawArgs ?? {};
    switch (name) {
      case "list_profiles":
        return this.listProfiles(caller, listProfilesSchema.parse(args));
      case "resident_agent":
        return this.respondResident(caller, residentAgentSchema.parse(args));
      case "delegate_task":
        return this.delegate(caller, delegateTaskSchema.parse(args));
      case "plan_workers":
        return this.editPlan(caller, planEditSchema.parse(args));
      case "task_status":
        return this.status(caller, taskStatusSchema.parse(args));
      case "task_cancel":
        return this.cancel(caller, taskCancelSchema.parse(args));
      case "task_review":
        return this.reviewStatus(caller, taskReviewSchema.parse(args));
      case "thread_wait":
        return this.wait(caller, threadWaitSchema.parse(args));
      case "thread_send":
        return this.threadSend(caller, threadSendSchema.parse(args));
      case "thread_read":
        return this.threadRead(caller, threadReadSchema.parse(args));
      case "peer_files":
        return this.peerFiles(caller, peerFilesSchema.parse(args));
      case "peer_handoff":
        return this.peerHandoff(caller, peerHandoffSchema.parse(args));
      case "mesh_peer_add":
        return this.meshPeerAdd(caller, meshPeerAddSchema.parse(args));
      case "mesh_peer_pair":
        return this.meshPeerPair(caller, meshPeerPairSchema.parse(args));
      case "mesh_peer_sync_config":
        return this.meshPeerSyncConfig(caller, meshPeerSyncConfigSchema.parse(args));
      case "request_decision":
        return this.requestDecision(caller, requestDecisionSchema.parse(args));
      case "pr_read":
        return this.prRead(caller, prReadSchema.parse(args));
      case "ci_logs":
        return this.ciLogs(caller, ciLogsSchema.parse(args));
      case "pr_create":
        return this.prCreate(caller, prCreateSchema.parse(args));
      case "ci_rerun":
        return this.ciRerun(caller, ciRerunSchema.parse(args));
      case "pr_watch":
        return this.prWatch(caller, prWatchSchemaOrch.parse(args));
      case "pr_unwatch":
        return this.prUnwatch(caller, prUnwatchSchemaOrch.parse(args));
      case "memory_propose":
        return this.memoryPropose(caller, memoryProposeSchema.parse(args));
      case "routine_propose":
        return this.routinePropose(caller, routineProposeSchema.parse(args));
      case "set_status":
        return setStatus(caller, setStatusSchema.parse(args), this.deps.statuses);
      case "schedule_heartbeat":
        return this.scheduleHeartbeat(caller, scheduleHeartbeatSchema.parse(args));
      default:
        throw denial(400, "unknown_tool", `${name} is not wired on this server yet`);
    }

  }


  /** Peer work runs elsewhere, so no local mode name can prove its restriction. A read-only categorization must not omit the per-peer policy. */
  private refusePeerDelegationIfReadOnly(caller: Chat, peer: string | undefined): void {
    if (callerKind(caller) === "read-only-permission" && peer !== undefined) throw denial(403, "caller_read_only", "A read-only caller cannot start a remote task with write access; delegate to a local read-only worker");
  }

  // ---- the tools ----------------------------------------------------------

  /**
   * `schedule_heartbeat`: a prompt this chat receives on an interval, routed through the
   * heartbeat store. The owner is the calling chat's immutable identity (harness id plus
   * native session id) and the workspace is the one its validated token was bound to —
   * both spelled server-side, never taken from the arguments, so a schedule can only ever
   * prompt the chat that created it. A chat the harness has not named yet has no session
   * to key the owner on, and says so instead of scheduling an orphan.
   */
  private async scheduleHeartbeat(caller: Chat, args: { name: string; prompt: string; intervalMs: number; maxRuns?: number; cancelId?: string }): Promise<ToolOutput> {
    const heartbeats = this.deps.heartbeats;
    if (!heartbeats) throw denial(404, "orch_off", "Heartbeats are not wired on this server");
    // A delegated child's run belongs to its task: a heartbeat would prompt it again after
    // that task settled, with no watcher to read the answer and no guard to hold its scope.
    // Only a chat the person opened may schedule one, and only that chat can cancel one.
    if (caller.lineage) throw denial(403, "delegated_caller", "A delegated worker cannot schedule a heartbeat; the chat that delegated this task can schedule one for itself");
    if (!caller.sessionId || !caller.nativeId) throw denial(409, "no_session", "This chat has no session yet; schedule a heartbeat once the harness has named it");
    const prefix = `${caller.adapter.id}:`;
    if (!caller.sessionId.startsWith(prefix)) throw denial(409, "no_session", "This chat's session does not match its harness");
    const nativeId = caller.sessionId.slice(prefix.length);
    if (args.cancelId !== undefined) {
      const cancelled = await heartbeats.cancel(args.cancelId, caller.adapter.id, nativeId);
      if (!cancelled) throw denial(404, "unknown_task", `No heartbeat ${args.cancelId} belongs to this chat`);
      const heartbeat = heartbeats.get(args.cancelId);
      return { text: `Cancelled heartbeat ${args.cancelId}${heartbeat ? ` (${heartbeat.name})` : ""}. It will not beat again.`, data: heartbeat ? heartbeatViewOf(heartbeat) : null };
    }
    const saved = await heartbeats.save({ harnessId: caller.adapter.id, nativeId, workspacePath: caller.workspace.path }, { name: args.name, prompt: args.prompt, intervalMs: args.intervalMs, maxRuns: args.maxRuns }).catch((error: unknown) => {
      throw denial(409, "too_many_tasks", error instanceof Error ? error.message : String(error));
    });
    return {
      text: `Heartbeat ${saved.id} scheduled ("${saved.name}"): this chat is prompted every ${formatElapsed(saved.intervalMs)}, at most ${saved.maxRuns === 10_000 ? "the server cap" : `${saved.maxRuns} runs`}, first at ${new Date(saved.nextRunAt ?? 0).toISOString()}. Cancel with schedule_heartbeat({ cancelId: "${saved.id}" }).`,
      data: heartbeatViewOf(saved),
    };
  }
  // ---- PR/CI tools --------------------------------------------------------
  //
  // The repo is always the calling chat's own validated workspace: no argument of
  // these tools ever names a path or another project. Reads answer directly; the two
  // outward writes (pr_create, ci_rerun) raise an approval card through the same
  // request_decision gate a worker's question takes, unless `orchestration.prTools`
  // is "auto", and a read-only caller is never offered them at all.

  /** pr_read: one PR's detail and checks, by number or the current branch's own. */
  private async prRead(caller: Chat, args: { pr?: number }): Promise<ToolOutput> {
    const read = await readPullRequest(caller.workspace, args.pr);
    return { text: prReadText(read), data: read };
  }

  /** ci_logs: a failing check's bounded log excerpt. */
  private async ciLogs(caller: Chat, args: { pr?: number; check?: string }): Promise<ToolOutput> {
    const read = await readPullRequest(caller.workspace, args.pr);
    const failing = failingChecks(read.checks);
    const named = args.check === undefined ? failing : failing.filter((check) => check.name === args.check);
    if (named.length === 0) {
      const states = read.checks.map((check) => `${check.name}: ${check.state}`).join("; ");
      throw denial(409, "no_failure", args.check === undefined ? `No failing check on #${read.number}${states ? ` (checks: ${states})` : ""}` : `Check "${args.check}" has not failed on #${read.number}`);
    }
    const log = await failingLog(caller.workspace, named[0] ?? null);
    return { text: `${named[0]?.name}: ${log}`, data: { pr: read.number, check: named[0]?.name ?? null, log } };
  }

  /**
   * pr_create: push this chat's branch and open its draft PR, but only after the person
   * approves the card. The card carries the base, title, and body verbatim (bounded), so
   * the person approves exactly what will be sent; the answer route is the ordinary one.
   */
  private async prCreate(caller: Chat, args: { base: string; title: string; body?: string; draft?: boolean }): Promise<ToolOutput> {
    const approved = await this.prApproval(caller, "Create the pull request?", `Push this chat's current branch and open a ${args.draft === false ? "ready-for-review" : "draft"} PR against "${args.base}".`, [
      `Title: ${args.title}`,
      args.body === undefined ? "No description." : `Description:\n${args.body}`,
    ]);
    if (!approved) return PR_DECLINED;
    await pushBranch(caller.workspace);
    const draft = args.draft !== false;
    const created = await createPullRequest(caller.workspace, args.base, args.title, args.body ?? "", draft);
    const text = [`Created ${created.url}${draft ? " (draft)" : ""}.`, "A person opens or merges it; there is no merge tool."];
    return { text: text.join(" "), data: { ...created, draft } };
  }

  /** ci_rerun: GitHub's own re-run of the failed checks, behind the same approval card. */
  private async ciRerun(caller: Chat, args: { pr?: number; check?: string }): Promise<ToolOutput> {
    const read = await readPullRequest(caller.workspace, args.pr);
    const failing = failingChecks(read.checks);
    if (failing.length === 0) throw denial(409, "no_failure", `#${read.number} has no reported failing checks to re-run`);
    const target = args.check === undefined ? failing : failing.filter((check) => check.name === args.check);
    if (target.length === 0) throw denial(409, "no_failure", `Check "${args.check}" has not failed on #${read.number}`);
    const approved = await this.prApproval(caller, "Re-run the failed checks?", `GitHub re-runs ${target.length === 1 ? `"${target[0]?.name}"` : `${target.length} failed checks`} on #${read.number}.`, [read.url]);
    if (!approved) return PR_DECLINED;
    // One re-run per failed check's own run; a check whose link names no run has nothing to
    // re-run and is reported, never silently skipped.
    const lines: string[] = [];
    for (const check of target) {
      const runId = checkRunId(check.link);
      if (runId === null) lines.push(`${check.name}: no downloadable run to re-run`);
      else {
        await rerunFailed(caller.workspace, runId);
        lines.push(`${check.name}: re-run started`);
      }
    }
    return { text: `Re-run requested on #${read.number}:\n${lines.join("\n")}`, data: { pr: read.number, reruns: lines } };
  }

  /**
   * The approval card pr_create and ci_rerun raise: a confirm through the same
   * `dc-` gate request_decision uses, so the card, stream, and answer route are the
   * person's ordinary ones. `auto` skips the ask; the answer rides the tool's output.
   */
  private async prApproval(caller: Chat, question: string, message: string, detailLines: string[]): Promise<boolean> {
    if (this.limits.prTools === "auto") return true;
    const requestId = `${PR_REQUEST_PREFIX}${randomBytes(8).toString("hex")}`;
    const pending: PrApprovalPending = { chatId: caller.chatId, answer: null, wake: null };
    this.prApprovals.set(requestId, pending);
    try {
      // Registered chats carry the gate already; a direct run needs it installed before
      // the card exists, or the person's answer would have no route into this wait.
      this.installGate(caller);
      caller.addPendingDecision({ id: requestId, kind: "confirm", title: question, message: [message, ...detailLines].join("\n\n").slice(0, 2_000), createdAt: Date.now() });
      await this.waitForPrApproval(pending);
    } finally {
      this.prApprovals.delete(requestId);
    }
    if (pending.answer === null) caller.cancelPendingDecision(requestId);
    // A confirm's Approve is the only affirmative; every other answer kind declines.
    return pending.answer !== null && pending.answer.kind === "confirm" && pending.answer.confirmed === true;
  }

  /** Park until the card is answered, or the cap passes. No timer survives the answer. */
  private waitForPrApproval(pending: PrApprovalPending): Promise<void> {
    if (pending.answer !== null) return Promise.resolve();
    return new Promise<void>((resolve) => {
      const done = () => {
        clearTimeout(timer);
        pending.wake = null;
        resolve();
      };
      pending.wake = () => {
        if (pending.answer !== null) done();
      };
      const timer = setTimeout(done, DEFAULT_WAIT_MS);
      timer.unref?.();
      // The card can have been answered between the first check and this registration.
      pending.wake();
    });
  }

  /** pr_watch: arm this chat's own per-session watch on one PR. */
  private async prWatch(caller: Chat, args: { pr?: number }): Promise<ToolOutput> {
    const watches = this.deps.prWatches?.();
    if (!watches) throw denial(501, "unsupported", "PR watches are not wired on this server");
    const resolved = await resolvePullRequest(caller.workspace, args.pr);
    if (!resolved) throw denial(404, "no_pr", args.pr === undefined ? "The current branch has no pull request" : `No pull request #${args.pr}`);
    const snapshot = await readPrSnapshot(caller.workspace, resolved.url);
    const watch = await watches.add(caller, snapshot);
    const seen = watchSummary(watch);
    return { text: `Watching ${watch.url} — this chat is told when its state or checks change. pr_unwatch stops it.`, data: seen };
  }

  /** pr_unwatch: disarm one watch this chat holds; the exact inverse of pr_watch. */
  private async prUnwatch(caller: Chat, args: { url?: string }): Promise<ToolOutput> {
    const watches = this.deps.prWatches?.();
    if (!watches) throw denial(501, "unsupported", "PR watches are not wired on this server");
    const mine = watches.list(caller.sessionId ?? undefined);
    const target = args.url === undefined ? mine[mine.length - 1] : mine.find((watch) => watch.url === args.url);
    if (!target) throw denial(404, "no_watch", args.url === undefined ? "This chat watches no pull request" : `This chat does not watch ${args.url}`);
    await watches.remove(target.nativeId, target.url);
    return { text: `Stopped watching ${target.url}.`, data: { removed: watchSummary(target) } };
  }


  private async respondResident(caller: Chat, args: { name?: string; profile?: string; workspaceId?: string; prompt?: string; note?: { key: string; text: string }; forget?: string; bot?: string | null }): Promise<ToolOutput> {
    if (args.name === undefined) {
      const owned = this.residents.forOwner(caller);
      const residents = await Promise.all(
        owned.map(async (r) => ({ name: r.name, harnessId: r.harnessId, workspaceId: r.workspaceId, nativeId: r.nativeId, notes: r.notes, botId: r.botId, botName: r.botId ? await this.botName(r.botId) : null })),
      );
      return {
        text: residents.length === 0 ? "No named resident agents found." : residents.map((r) => `${r.name} — ${r.harnessId} (${r.notes.length} notes)${r.botName || r.botId ? ` · bound to ${r.botName ?? r.botId}` : ""}`).join("\n"),
        data: { residents },
      };
    }
    const name = args.name;
    if (name === undefined) throw denial(400, "invalid_request", "A name is required when calling with no profile or prompt");
    const key = `${caller.sessionId ?? caller.chatId}:${name}`;
    const pending = this.residentOpen.get(key);
    if (pending) throw denial(409, "cannot_send", `Resident ${args.name} is already starting`);
    const work = this.openResident(caller, { ...args, name });
    this.residentOpen.set(key, work);
    try {
      return await work;
    } finally {
      this.residentOpen.delete(key);
    }
  }
  /** A bound bot's name for the resident listing; null when the profile is gone. */
  private async botName(botId: string): Promise<string | null> {
    try {
      return (await this.deps.boards?.getBot(botId))?.name ?? null;
    } catch {
      return null;
    }
  }

  /** A resident binding names a bot profile by id or name; shared profiles and harnesses do not bind. */
  private async resolveResidentBot(ref: string): Promise<string> {
    const boards = this.deps.boards;
    if (!boards) throw new ChatError(404, "board_off", "Board rooms are not wired on this server");
    try {
      return (await boards.getBot(ref)).id;
    } catch {
      const found = (await boards.listBots()).find((b) => b.name.toLowerCase() === ref.toLowerCase());
      if (!found) throw denial(422, "unknown_profile", `No saved bot profile called ${ref}`);
      return found.id;
    }
  }
  private async openResident(caller: Chat, args: { name: string; profile?: string; workspaceId?: string; prompt?: string; note?: { key: string; text: string }; forget?: string; bot?: string | null }): Promise<ToolOutput> {
    // A resident is a chat a model keeps, not a reviewable child: it runs in the caller's own project with
    // no worktree and no scope, so a read-only caller may not have one in Phase 1 (the run gate refuses the
    // tool for it). docs/security.md names the rule.
    if (caller.adapter.capabilities.readOnlyHarness) throw denial(403, "caller_read_only", `${caller.adapter.displayName} cannot keep a resident agent: its work would run unreviewed in your project`);
    const registry = this.deps.registry;
    const existing = this.residents.byName(caller, args.name);
    if (existing && !this.residents.owns(existing, caller)) throw denial(403, "not_your_task", `Resident ${args.name} belongs to another chat`);
    if (callerKind(caller) === "read-only-permission") {
      if (args.bot !== undefined || args.note !== undefined || args.forget !== undefined) throw denial(403, "caller_read_only", "A read-only caller cannot change a resident's saved binding or notes");
      const profile = args.profile ? await this.findProfile(args.profile) : existing?.profile ? await this.findProfile(existing.profile) : undefined;
      const harness = registry.get(profile?.harnessId ?? existing?.harnessId ?? caller.adapter.id);
      if (!harness || !harness.capabilities.supportsPermissionMode) throw denial(403, "caller_read_only", "A read-only caller needs a resident that offers an enforced plan or read-only mode");
      const live = this.deps.chats.list().find((candidate) => (existing !== undefined && candidate.sessionId === `${existing.harnessId}:${existing.nativeId}`));
      if (existing !== undefined && live !== undefined && !isReadOnlyPermissionMode(live.snapshot().config.permissionMode)) throw denial(403, "caller_read_only", "This resident is not in plan or read-only mode; a read-only caller cannot prompt it");
    }
    let chat: Chat;
    if (existing) {
      const workspace = await this.deps.workspaces.get(existing.workspaceId);
      const harness = registry.get(existing.harnessId);
      if (!harness) throw denial(422, "harness_unavailable", `Resident ${args.name}'s harness is not installed`);
      if (existing.profile) {
        const profile = await this.findProfile(existing.profile);
        if (profile.harnessId === existing.harnessId) {
          if (profile.model) this.checkModel({ id: profile.harnessId }, profile.model, profile.name);
          else await this.checkDefaultTarget(existing.harnessId, workspace, profile.name);
        }
      } else {
        await this.checkDefaultTarget(existing.harnessId, workspace);
      }
      chat = await this.deps.chats.resume(harness, workspace, existing.nativeId);
    } else {
      if (!args.prompt) throw denial(422, "invalid_request", `Resident ${args.name} is not known; prompt is required on first use`);
      const profile = args.profile ? await this.findProfile(args.profile) : undefined;
      const harnessId = profile?.harnessId ?? caller.adapter.id;
      const harness = registry.get(harnessId);
      if (!harness || !(await registry.available(harnessId)) || harness.capabilities.readOnlyHarness) throw denial(422, "harness_unavailable", "The chosen harness cannot run this resident agent");
      const ws = args.workspaceId ? await this.deps.workspaces.get(args.workspaceId) : caller.workspace;
      const problem = harness.workspaceProblem(ws.path);
      if (problem) throw denial(422, "workspace_unsupported", problem);
      if (profile?.model) this.checkModel({ id: harnessId }, profile.model, profile.name);
      else await this.checkDefaultTarget(harnessId, ws, profile?.name);
      const permission = await this.permissionModeFor(caller, harness, undefined, profile?.permissionMode ?? undefined);
      chat = await this.deps.chats.create(harness, ws);
      if (!chat.nativeId) {
        await chat.dispose("Resident needs a named native session");
        throw denial(409, "no_session", "The harness did not create a persistent native session");
      }
      // The binding this resident takes: an explicit `bot`, else the saved bot its profile names (v2 §2.5:
      // a resident shows under a bot when its profile is that bot). A shared profile or a bare harness
      // names no bot, so it binds nothing. The target's spend caps are checked before anything is created.
      const binding = args.bot !== undefined ? args.bot : profile !== undefined && !profile.id.startsWith("shared:") ? profile.id : null;
      const bound = binding === null ? null : await this.resolveResidentBot(binding);
      if (bound !== null && this.deps.boards) await this.checkBotBudgets(await this.deps.boards.getBot(bound).catch(() => undefined), caller);
      const record = {
        name: args.name, profile: profile?.id ?? null, harnessId, workspaceId: ws.id, workspacePath: ws.path,
        ownerChatId: caller.chatId, ownerSessionId: caller.sessionId, nativeId: chat.nativeId, notes: [], botId: bound,
      };
      await this.residents.create(record).catch((error: unknown) => {
        void chat.dispose("Resident identity could not be saved");
        throw denial(500, "store_failed", errorMessage(error));
      });
      if (profile !== undefined || permission !== undefined) {
        await chat.setConfig({ ...(profile?.model != null ? { model: profile.model } : {}), ...(profile?.thinkingLevel != null ? { thinkingLevel: profile.thinkingLevel } : {}), ...(permission !== undefined ? { permissionMode: permission } : {}) });
      }
      if (chat.adapter.capabilities.supportsRename) await chat.rename(args.name);
    }
    const record = this.residents.byName(caller, args.name);
    if (!record || !this.residents.owns(record, caller)) throw denial(404, "unknown_task", `Resident ${args.name} was not saved`);
    if (record.workspaceId !== (args.workspaceId ?? record.workspaceId)) throw denial(422, "workspace_unsupported", "A named resident remains in its original project");
    if (args.bot !== undefined) {
      const bound = args.bot === null ? null : await this.resolveResidentBot(args.bot);
      if (bound !== record.botId) {
        const previous = record.botId;
        await this.residents.setBot(record, bound).catch((error: unknown) => { throw denial(500, "store_failed", errorMessage(error)); });
        // The binding owns the tag: unbinding clears it and rebinding moves it, so a resident does not
        // stay under a bot it is no longer bound to. Only a tag this binding wrote is moved.
        if (previous !== null) this.deps.replaceBot?.(`${record.harnessId}:${record.nativeId}`, previous, bound);
      }
    }
    // A bound resident's session shows under its bot in Team. The tag is first-wins, so a rebind
    // never steals a thread another bot already owns.
    if (record.botId) this.deps.tagSession?.(`${record.harnessId}:${record.nativeId}`, record.botId);
    // A bound resident is that bot's chat: its sends re-state the bot's own instructions, resolved
    // from the profile here. Unbound, it re-states nothing again; bound to a deleted profile, nothing to state.
    if (record.botId === null) chat.bot = undefined;
    else if (record.botId !== chat.bot?.id) {
      const bound = await this.deps.boards?.getBot(record.botId).catch(() => null);
      if (bound) chat.bot = { id: bound.id, contract: botChatContract(bound, await this.deps.boards?.memoryText(bound.id).catch(() => "")) };
    }
    if (args.note) await this.residents.write(record, args.note.key, args.note.text).catch((error: unknown) => { throw denial(500, "store_failed", errorMessage(error)); });
    if (args.forget) await this.residents.forget(record, args.forget);
    let prompted = false;
    // A freshly resumed resident reports the actual harness mode; an inherited profile cannot mask a wider live mode.
    if (callerKind(caller) === "read-only-permission" && !isReadOnlyPermissionMode(chat.snapshot().config.permissionMode)) throw denial(403, "caller_read_only", `Resident ${args.name} is not in plan or read-only mode`);
    if (args.prompt !== undefined) {
      if (!args.prompt.trim()) throw denial(422, "invalid_request", "A resident prompt may not be blank");
      if (chat.pendingCount > 0 || chat.status !== "idle") throw denial(409, "cannot_send", `Resident ${args.name} is already busy; wait for it to settle before sending again`);
      const memory = record.notes.map((note) => `${note.key}: ${note.text}`).join("\n");
      const text = memory ? `${args.prompt}\n\n[awui resident memory, redacted]\n${memory}` : args.prompt;
      await chat.send(text, "normal", [], { origin: "agent" });
      prompted = true;
    }
    return {
      text: prompted ? `Resident ${args.name} received its prompt on the same native session.` : `Resident ${args.name} exists in ${record.harnessId}; no model call was made.`,
      data: { name: record.name, harnessId: record.harnessId, workspaceId: record.workspaceId, nativeId: record.nativeId, notes: record.notes, botId: record.botId, prompted },
    };
  }

  // ---- the store ----------------------------------------------------------

  private ready(): Promise<void> {
    this.loading ??= (async () => {
      await this.residents.ready();
      await this.load();
    })();
    return this.loading;
  }

  /**
   * Read the records once. A task the last process was still running cannot be resumed —
   * its child chat died with that process — so it is marked interrupted with the reason.
   * Nothing is restarted: the child's session file is still there, resumable as an
   * ordinary chat by whoever wants the work to go on.
   */
  private async load(): Promise<void> {
    const { tasks, dropped } = await this.store.read();
    if (dropped > 0) this.deps.log(`orchestration: dropped ${dropped} malformed task record(s)`);
    const now = Date.now();
    let interrupted = false;
    for (const task of tasks) {
      // Waiting for a user, the children, or its own run: none of it survives the restart.
      if (task.state === "result_available") continue;
      task.state = "result_available";
      task.outcome = "interrupted";
      task.endedAt = now;
      task.asking = null;
      task.activity = null;
      task.result = { finalText: task.result?.finalText ?? "", error: "the server restarted before this task settled", usage: task.result?.usage ?? null };
      // The parent never learned how this ended, so a wake-notified task is queued again — written
      // here, before anything is sent — and delivered when the parent is next open.
      if (task.notify === "wake") {
        task.wake.pendingSince = now;
        task.wake.skipped = null;
        task.wake.attempts = 0;
      }
      interrupted = true;
    }
    this.tasks = tasks;
    if (interrupted) await this.store.write(this.tasks).catch((error: unknown) => this.deps.log(`orchestration: could not record interrupted tasks: ${errorMessage(error)}`));
  }

  /**
   * The lineage a stored record gives the chat it started: a resumed or reaped child keeps
   * its chip, which is why the manager asks on every registration.
   */
  lineageOf(chat: Chat): ChatLineage | undefined {
    const task = this.tasks.find((t) => this.startedFrom(t, chat));
    if (!task) return undefined;
    // host rides along so a board card can say the child runs on a peer.
    return { kind: "delegate", taskId: task.id, parentChatId: task.parentChatId, parentTitle: task.parentTitle, depth: task.depth, taskTitle: task.title, ...(task.role ? { role: task.role } : {}), host: task.peer?.name ?? null };
  }

  /**
   * Whether this session started as a delegated child (a resumed child is still one). The manager
   * asks before a respawn, when there is no chat yet to read a lineage from.
   */
  isDelegatedSession(harnessId: string, nativeId: string): boolean {
    const sessionId = namespacedSessionId(harnessId, nativeId);
    return this.tasks.some((task) => task.childSessionId === sessionId);
  }

  /**
   * The saved bot profile a delegated child was given, if any: a resumed child re-states that bot's
   * contract, never its caller's tag on the session. Null for a child whose target named no saved
   * profile, and undefined when this session is nobody's delegated child.
   */
  delegatedProfileFor(harnessId: string, nativeId: string): string | null | undefined {
    const sessionId = namespacedSessionId(harnessId, nativeId);
    const task = this.tasks.find((candidate) => candidate.childSessionId === sessionId);
    return task === undefined ? undefined : task.profile;
  }

  /**
   * What this session's delegated children spent: every task it started, all of them, not only the live
   * ones. A finished task's usage is its record's; a running child's is the usage its live chat reports, so
   * a task still at work is counted rather than shown as free. Null usage when nothing was priced.
   */
  delegatedSpendFor(chatId: string | null, sessionId: string | null): { count: number; usage: SessionUsage | null } | null {
    const mine = this.tasks.filter((task) => (chatId !== null && task.parentChatId === chatId) || (sessionId !== null && task.parentSessionId === sessionId));
    if (mine.length === 0) return null;
    const usage: SessionUsage = { turns: 0, steps: 0, input: 0, cachedInput: 0, cacheWrite: 0, output: 0, cost: null, llmMs: null, ttftMs: null, tokensPerSecond: null };
    let priced = false;
    for (const task of mine) {
      const fromRecord = task.result?.usage ?? null;
      const live = task.childChatId === null ? undefined : this.deps.chats.peek(task.childChatId);
      const one = fromRecord ?? live?.sessionUsage ?? null;
      if (!one) continue;
      usage.turns += one.turns;
      usage.steps += one.steps;
      usage.input += one.input;
      usage.cachedInput += one.cachedInput;
      usage.cacheWrite += one.cacheWrite;
      usage.output += one.output;
      if (one.cost !== null) {
        usage.cost = (usage.cost ?? 0) + one.cost;
        priced = true;
      }
    }
    return { count: mine.length, usage: priced || usage.output > 0 ? usage : null };
  }

  /** This chat's delegated tasks, for a chat the manager is registering (a reopened parent). */
  tasksFor(chat: Chat): DelegatedTaskView[] {
    return this.viewsFor(chat.chatId, chat.sessionId);
  }

  /** Load the records and mark what the last process left running: called once at startup. */
  async start(): Promise<void> {
    await this.ready();
    await this.plans.ready();
    await this.readyDecisions();
  }

  private async persist(): Promise<void> {
    await this.store.write(this.tasks);
  }

  /**
   * A chat was registered: opened, created, or resumed. A parent with reports still undelivered —
   * because it was closed when they were written, or because the last process died — gets them now.
   * The manager calls this for every chat, so a reopened parent never misses a result. A resumed
   * worker gets the decision gate installed here, so its `dc-` answers record through the gate too.
   */
  async registered(chat: Chat): Promise<void> {
    await this.ready();
    this.installGate(chat);
    // A pending decision on this chat is re-raised when its record has no request on the chat yet
    // (a restart between the record's write and the question, or a chat opened after one).
    await this.readyDecisions();
    for (const decision of this.decisions) {
      if (decision.state !== "pending") continue;
      // Matched by the harness session too: a resumed worker's chat id is minted per open.
      const sameChild = decision.childChatId === chat.chatId || (decision.childSessionId !== null && chat.sessionId === decision.childSessionId);
      if (!sameChild) continue;
      if (chat.pendingDecision(`${GATE_REQUEST_PREFIX}${decision.id}`)) continue;
      try {
        chat.addPendingDecision(gateRequestOf(decision));
      } catch {
        // A chat mid-shutdown refuses the item; the record keeps the question either way.
      }
    }
    // A pending Remember-this card on this thread is re-raised when the thread reopened without
    // it (a restart, or a chat opened after the proposal): the question never goes quiet.
    if (this.deps.boards) {
      const pending = await this.deps.boards.pendingMemoryProposals(chat.chatId, chat.sessionId).catch(() => []);
      for (const proposal of pending) {
        if (chat.pendingMemory(`${MEM_REQUEST_PREFIX}${proposal.id}`)) continue;
        const bot = await this.deps.boards.getBot(proposal.botId).catch(() => null);
        try {
          chat.addPendingMemory(this.memoryCardOf(proposal, bot?.name ?? "the bot"));
        } catch {
          // A chat mid-shutdown refuses the item; the record keeps the question either way.
        }
      }
    }
    // A routine card nobody answered is re-raised the same way: a reopened thread gets the
    // question back, and nothing is ever created or answered without the person.
    for (const proposal of await this.proposals.pendingForChat(chat.chatId, chat.sessionId).catch(() => [])) {
      if (chat.pendingRoutine(`${RTN_REQUEST_PREFIX}${proposal.id}`)) continue;
      const bot = proposal.botId === null ? null : await this.deps.boards?.getBot(proposal.botId).catch(() => null) ?? null;
      try {
        chat.addPendingRoutine(routineCardOf(proposal, bot?.name ?? null));
      } catch {
        // A chat mid-shutdown refuses the item; the record keeps the question either way.
      }
    }
    const waiting = this.tasks.filter((task) => task.state === "result_available" && task.wake.pendingSince !== null && task.wake.skipped === null && this.ownTaskOf(task, chat));
    if (waiting.length === 0) return;
    // Nothing to coalesce with: the wait already happened, so the window is over.
    this.scheduleFlush(this.wakeKeyOf(waiting[0] as StoredTask), 0);
  }

  // ---- the tools ----------------------------------------------------------

  private async listProfiles(caller: Chat, args: { workspaceId?: string }): Promise<ToolOutput> {
    return listProfiles(this.context(caller), args, { remainingDepth: this.remainingDepth(caller), remainingTasks: this.remainingTasks(caller), peerLine: this.peerLine() });
  }

  /**
   * The one line a listing adds about mesh peers, from the configured inventory alone: no
   * link is ever started to name a peer, and nothing is listed while the mesh is off.
   */
  private peerLine(): string | null {
    const peers = this.deps.peers;
    if (!peers || !peers.enabled()) return null;
    const listed = peers.manager.peers();
    if (listed.length === 0) return null;
    return `Peers (mesh): ${listed.map((peer) => `${peer.name} (${peer.kind}${peer.pinned ? "" : ", not pinned"})`).join(", ")} — delegate_task with peer + peerCwd runs on that machine.`;
  }

  private async status(caller: Chat, args: { taskId?: string }): Promise<ToolOutput> {
    if (args.taskId) {
      const task = this.ownTask(caller, args.taskId);
      this.consume([task]);
      return { text: `${this.describe([task])}\n\n${this.budgetOf(caller)}`, data: { tasks: [viewOf(task)] } };
    }
    const mine = this.viewsFor(caller.chatId, caller.sessionId).slice(0, 50);
    if (mine.length === 0) return { text: "This chat has not delegated any tasks.", data: { tasks: [] } };
    const tasks = mine.map((view) => this.tasks.find((task) => task.id === view.id)).filter((task): task is StoredTask => task !== undefined);
    this.consume(tasks);
    return { text: `${this.describe(tasks)}\n\n${this.budgetOf(caller)}`, data: { tasks: mine } };
  }

  private async cancel(caller: Chat, args: { taskId: string }): Promise<ToolOutput> {
    const { task, settled, already } = await this.cancelOne(caller, args.taskId);
    // Idempotent: a finished task is returned as it stands, and asking is reading it.
    if (already) return { text: `Task ${task.id} already finished (${task.outcome}).`, data: { task: viewOf(task) } };
    const text = `Cancelled task ${task.id} (${task.title}). Its chat is ${settled ? "stopped" : "still stopping"}.`;
    if (!settled) throw denial(504, "cancel_timeout", `${text} It did not settle within ${CANCEL_SETTLE_MS / 1000}s`);
    return { text, data: { task: viewOf(task) } };
  }

  /** Whether this task's finished work has a person's review decision (review.ts's one rule). */
  private reviewDecisionOf(task: StoredTask): boolean {
    const record = task.isolation === null || !this.deps.review ? undefined : this.deps.review.get(task.id);
    return isReviewed(task, record?.review !== null && record !== undefined);
  }

  /**
   * `task_review`: how the caller's finished isolated work stands with a person — unreviewed
   * (waiting), applied, discarded, or stale (the heads moved, so the apply is guarded). The
   * words are the model's answer; the record is the truth behind them.
   */
  private async reviewStatus(caller: Chat, args: { taskId: string }): Promise<ToolOutput> {
    const task = this.ownTask(caller, args.taskId);
    if (task.isolation === null) {
      const where = task.state === "result_available" && task.outcome === "done" ? "its edits landed in this chat's own working tree, where you already see them" : `it is ${task.state}${task.outcome ? ` (${task.outcome})` : ""}`;
      return { text: `Task ${task.id} shared this chat's working tree, so there is nothing to review: ${where}.`, data: { taskId: task.id, review: null, state: task.state } };
    }
    const review = this.deps.review;
    if (!review) throw denial(501, "unsupported", "Reviews are not wired on this server");
    const record = review.get(task.id);
    if (!record) {
      if (task.state === "result_available" && task.outcome === "done") {
        return {
          text: `Task ${task.id} finished ${task.isolation !== null ? "but its review is not recorded yet" : "into this chat's own working tree, where you already see its edits"}; there is nothing to review.`,
          data: { taskId: task.id, review: null, state: task.state },
        };
      }
      return { text: `Task ${task.id} is ${task.state}${task.outcome ? ` (${task.outcome})` : ""}; it is not awaiting a review.`, data: { taskId: task.id, review: null, state: task.state } };
    }
    const verdict = record.review;
    const heads = this.deps.trees
      ? await review.headsMatch(record, { root: task.workspacePath, ws: { id: task.parentChatId, path: task.workspacePath }, trees: this.deps.trees }).catch(() => null)
      : null;
    if (record.appliedAt !== null) {
      return { text: `Task ${task.id}'s work was reviewed and applied into the lead checkout${verdict?.note ? `: ${verdict.note}` : ""}.`, data: { taskId: task.id, review: verdict, appliedAt: record.appliedAt } };
    }
    if (record.discardedAt !== null) {
      return { text: `Task ${task.id}'s work was reviewed and discarded${verdict?.note ? `: ${verdict.note}` : ""}. Run cleanup to take its worktree.`, data: { taskId: task.id, review: verdict, discardedAt: record.discardedAt } };
    }
    const stale = heads !== null && !heads.match;
    const why = stale ? staleWords(heads.reason) : null;
    return {
      text: `Task ${task.id} is finished and waiting for review${why ? `, but the recorded heads no longer match (${why}), so the apply is guarded` : ""}. The person applies or discards it from the chat's task panel.`,
      data: { taskId: task.id, review: null, headsMatch: heads?.match ?? null, reason: heads?.reason ?? null },
    };
  }

  /** Verify this browser chat owns a delegated task before exposing or mutating its review record. */
  taskFor(chat: Chat, taskId: string): DelegatedTaskView {
    return viewOf(this.ownTask(chat, taskId));
  }

  /**
   * The user stopping a child its chat's agent started.
   * by the model. A chat that did not settle is not an error here — the record already says
   * cancelled, and the panel would only turn a successful stop into a red banner.
   */
  async cancelFor(chat: Chat, taskId: string): Promise<DelegatedTaskView> {
    await this.ready();
    const { task } = await this.cancelOne(chat, taskId);
    return viewOf(task);
  }

  /** Stop one task's whole subtree and report it; `already` is a task that had finished. */
  private async cancelOne(caller: Chat, taskId: string): Promise<{ task: StoredTask; settled: boolean; already: boolean }> {
    const task = this.ownTask(caller, taskId);
    if (task.state === "result_available") {
      this.consume([task]);
      return { task, settled: true, already: true };
    }
    task.cancelRequestedAt = Date.now();
    task.generation += 1;
    // Depth first: everything the task's chat started stops before the chat itself.
    const belowSettled = await this.stopSubtree(task, 0);
    const settled = (await this.stopTask(task)) && belowSettled;
    return { task, settled, already: false };
  }

  private async wait(caller: Chat, args: { taskIds: string[]; waitMs?: number }): Promise<ToolOutput> {
    const tasks = args.taskIds.map((id) => this.ownTask(caller, id));
    await this.waitFor(tasks, args.waitMs ?? DEFAULT_WAIT_MS);
    const pendingRequest = this.pendingQuestion(tasks);
    // The parent has the results now: no wake would still be news.
    this.consume(tasks);
    return {
      text: `${this.describe(tasks, pendingRequest)}\n\n${this.budgetOf(caller)}`,
      data: { tasks: tasks.map(viewOf), ...(pendingRequest ? { pendingRequest } : {}) },
    };
  }

  /**
   * Talk to the child's chat: steered into the run it is in, or as a prompt when it is idle. A task
   * that had finished goes back to work — a new generation, so nothing from the old run can answer
   * for it — and is watched again: one result per settle.
   */
  private async threadSend(caller: Chat, args: { taskId: string; text: string }): Promise<ToolOutput> {
    const task = this.ownTask(caller, args.taskId);
    const child = this.childChat(task);
    if (!child || child.status === "disposed") {
      throw denial(409, "task_not_running", `Task ${task.id}'s chat is closed; its session can be resumed as an ordinary chat, but nothing is listening now`);
    }
    const caps = child.adapter.capabilities;
    const busy = child.status === "running" || child.status === "stopping" || child.status === "compacting";
    const mode: SendMode = !busy ? "normal" : caps.supportsSteer ? "steer" : "followUp";
    if (busy && !caps.supportsSteer && !caps.supportsFollowUp) throw denial(409, "cannot_send", `${child.adapter.displayName} cannot take a message mid-run`);
    const revived = task.state === "result_available";
    if (revived) {
      this.stopWatching(task.id);
      task.generation += 1;
      task.state = "working";
      task.outcome = null;
      task.endedAt = null;
      task.asking = null;
      task.activity = null;
      task.result = null;
      task.cancelRequestedAt = null;
      task.wake = { pendingSince: null, deliveredAt: null, attempts: 0, skipped: null };
      task.childSessionId = child.sessionId ?? task.childSessionId;
      // The guard left with the watcher (stopWatching deletes it), so the second run is
      // re-armed with the same scope and the worker's own workspace: without it the writes
      // of a revived scoped task would be neither refused nor counted.
      const guard = task.scope ? makeGuard(task.scope, child.workspace.path, this.guardFields(child)) : null;
      if (guard) this.guards.set(task.id, guard);
      // Watch before the prompt: a quick run can settle before send() returns.
      this.watch(task, child);
    }
    try {
      await child.send(args.text, mode, [], { origin: "agent" });
    } catch (error) {
      throw denial(409, "cannot_send", `Task ${task.id}'s chat refused the message: ${errorMessage(error)}`);
    }
    if (revived) this.changed(task);
    const queued = mode === "steer" ? "steered" : "sent";
    const text =
      mode === "steer"
        ? `Steered into task ${task.id}'s run (${child.status}).`
        : `Sent to task ${task.id}; it is ${task.state} again. Wait with thread_wait(["${task.id}"]), read with thread_read("${task.id}").`;
    return { text, data: { queued, state: task.state } };
  }

  /** The child's chat as the parent reads it: a bounded page of what it said and did. */
  private async threadRead(caller: Chat, args: { taskId: string; before?: number; limit?: number }): Promise<ToolOutput> {
    const task = this.ownTask(caller, args.taskId);
    const items = await this.childItems(task);
    const note = scopeNote(task.scope);
    const head = `Task ${task.id} · ${task.state}${task.outcome ? ` (${task.outcome})` : ""} · ${task.harnessId} — "${task.title}"${note ? `\n[${note}]` : ""}`;
    if (items === null) {
      // The chat is gone and its harness keeps no file to read: what the record holds is all there is.
      const result = task.result?.finalText ? `\n\nIts last answer:\n${task.result.finalText}` : "";
      const error = task.result?.error ? `\n\nIts error: ${task.result.error}` : "";
      return {
        text: `${head}\n\nThis chat is closed and its transcript cannot be read without opening it. Resume the session to see it.${result}${error}`,
        data: { task: viewOf(task), items: [], truncated: true },
      };
    }
    const page = readPage(items, args);
    return { text: `${head}\n\n${page.text}`, data: { task: viewOf(task), items: page.items, truncated: page.truncated } };
  }

  // ---- the decision gate ---------------------------------------------------

  /** The decision records' one store, and the ledger in memory once `ready` has run. */
  private readonly decisionStore: DecisionStore;
  private decisions: StoredDecision[] = [];
  private decisionsReady: Promise<void> | null = null;
  /** Callers parked in request_decision, by server record id. */
  private readonly decisionWaiters = new Map<string, Set<() => void>>();

  /**
   * Pairing cards in flight, by request id — in memory only, never a stored record: a restart
   * ends the wait (the route call died with it) and pins nothing, so no stale key ever waits to
   * be pinned by an answer nobody gave.
   */
  private readonly meshPairs = new Map<string, MeshPairPending>();
  /** PR approval cards in flight (pr_create, ci_rerun), by request id. */
  private readonly prApprovals = new Map<string, PrApprovalPending>();

  /**
   * `request_decision`: a delegated worker parks until the person answers an explicit decision.
   * The question goes on the worker's own chat as a regular request item — the same approval card
   * and answer route as any harness question — and the recorded answer is what the parked call
   * returns. Only a live delegated caller may ask: the tool binds to its task, and a caller that
   * is not a delegation's child has no decision to bind. A retry with the caller's own stable
   * decisionId finds the record already asked for (a pending one parks again; an answered one
   * returns its recorded answer without asking twice).
   */
  private async requestDecision(caller: Chat, args: { question: string; message?: string; kind: "confirm" | "select"; options?: string[]; decisionId: string; waitMs?: number }): Promise<ToolOutput> {
    // The caller must be a delegation's child, and its task must still be live: a finished task
    // has no work to gate, and an ordinary chat has no task to bind the decision to.
    const task = this.tasks.find((candidate) => candidate.state !== "result_available" && this.startedFrom(candidate, caller));
    if (!task) throw denial(403, "not_delegated", "Only a live delegated task's worker may ask for a decision");
    await this.readyDecisions();
    // A repeat is the same decision, never a second question.
    const repeat = this.decisions.find((decision) => decision.taskId === task.id && decision.decisionId === args.decisionId);
    if (repeat) {
      // An answered repeat returns its recorded answer at once; a pending one parks again on it.
      await this.waitForDecision(repeat, args.waitMs ?? DEFAULT_WAIT_MS);
      const settled = this.decisions.find((d) => d.id === repeat.id);
      if (!settled || settled.state !== "answered") {
        return {
          text: `Decision "${repeat.question}" is still waiting for the person (decisionId "${repeat.decisionId}"). Ask again with the same decisionId, or let the person answer on this chat.`,
          data: { decision: decisionViewOf(settled ?? repeat), state: "pending" },
        };
      }
      return this.decisionOutput(task, settled);
    }
    const options = args.kind === "select" ? (args.options ?? []).slice(0, 6) : [];
    if (args.kind === "select" && options.length < 2) throw denial(400, "invalid_request", "A select decision needs at least two options");
    const decision: StoredDecision = {
      id: this.newDecisionId(),
      decisionId: args.decisionId,
      taskId: task.id,
      parentChatId: task.parentChatId,
      childChatId: task.childChatId,
      childSessionId: task.childSessionId,
      question: args.question,
      message: args.message ?? null,
      kind: args.kind,
      options,
      state: "pending",
      answer: null,
      outcome: null,
      denialReason: null,
      createdAt: Date.now(),
      answeredAt: null,
    };
    const child = this.childChat(task);
    if (!child || child.status === "disposed") throw denial(409, "task_not_running", `Task ${task.id}'s chat is closed; there is no one left to answer for it`);
    // The record lands before the question is raised, so a crash in between leaves a pending
    // decision the person can still answer — its request is re-raised on the next start.
    this.decisions.unshift(decision);
    try {
      await this.persistDecisions();
    } catch (error) {
      this.decisions = this.decisions.filter((d) => d !== decision);
      throw denial(500, "store_failed", `Could not record the decision: ${errorMessage(error)}`);
    }
    // Surfaced before the wait: the person sees the question while the worker parks, and the
    // worker's wait ends on the answer, never on the harness's own settle.
    child.addPendingDecision(gateRequestOf(decision));
    task.state = "waiting_for_user";
    task.asking = decision.question.slice(0, 200);
    this.changed(task);
    // Bounded park: the answer, a cancel, or the cap ends it. The original call stays this one
    // turn — no second worker turn is spawned, and the answer is recorded either way.
    await this.waitForDecision(decision, args.waitMs ?? DEFAULT_WAIT_MS);
    const settled = this.decisions.find((d) => d.id === decision.id);
    if (!settled || settled.state !== "answered") {
      // Still pending after the cap: the record keeps the question, the person can still answer
      // it, and the caller reads that it is waiting rather than an answer nobody gave.
      return {
        text: `Decision "${decision.question}" is still waiting for the person (decisionId "${decision.decisionId}"). Ask again with the same decisionId, or let the person answer on this chat.`,
        data: { decision: settled ? decisionViewOf(settled) : decisionViewOf(decision), state: "pending" },
      };
    }
    return this.decisionOutput(task, settled);
  }

  /** One decision's answer to its caller: the recorded verdict, a denial's reason beside it. */
  private decisionOutput(task: StoredTask, decision: StoredDecision): ToolOutput {
    const answer = decision.answer;
    const said =
      answer === null
        ? "no answer recorded"
        : answer.kind === "confirm"
          ? answer.confirmed
            ? "approved"
            : "denied"
          : answer.kind === "cancel"
            ? "dismissed"
            : answer.kind === "form"
              ? "submitted a form"
              : `answered "${answer.value}"`;
    const lines = [`The person ${said} decision "${decision.question}" (decisionId "${decision.decisionId}").`];
    if (decision.denialReason) lines.push(`Their correction: ${decision.denialReason}`);
    lines.push(`Recorded outcome: ${decision.outcome ?? said}.`);
    return { text: lines.join("\n"), data: { decision: decisionViewOf(decision), state: decision.state } };
  }

  /**
   * The gate one worker's chat hands its `dc-` answers to: the person's answer through the
   * ordinary route is recorded here, the transcript item is resolved, and the parked call is
   * woken. Only the chat the decision was raised on may answer it — a cross-agent answer is
   * denied, and a second answer sees the first.
   */
  private answerGate(chat: Chat, requestId: string, outcome: string, answer: InteractionAnswer, denialReason?: string): boolean {
    if (!requestId.startsWith(GATE_REQUEST_PREFIX)) return false;
    const decision = this.decisions.find((d) => `${GATE_REQUEST_PREFIX}${d.id}` === requestId);
    // An already-answered decision is the first answer's: a later one sees 409, as any request does.
    if (!decision || decision.state === "answered") return false;
    // Only the chat the question was raised on answers it, matched by its harness session too (a
    // resumed worker's chat id is minted per open): another agent's chat is denied.
    const child = this.deps.chats.list().find((c) => c.chatId === decision.childChatId || (decision.childSessionId !== null && c.sessionId === decision.childSessionId));
    if (!child || child.chatId !== chat.chatId) return false;
    decision.state = "answered";
    decision.answer = answer;
    decision.outcome = outcome;
    decision.denialReason = denialReason ?? null;
    decision.answeredAt = Date.now();
    void this.persistDecisions().catch((error: unknown) => this.deps.log(`orchestration: could not record decision ${decision.id}: ${errorMessage(error)}`));
    // The transcript item is resolved by the chat itself (Chat.answer's gate path).
    this.wakeDecisionWaiters(decision.id);
    const task = this.tasks.find((t) => t.id === decision.taskId);
    if (task) {
      // The task moves back to work only when the worker's harness is idle with nothing pending;
      // the watcher's own status events settle it, so this only tells the parent the record moved.
      this.announce(task);
    }
    return true;
  }

  /** Park until the decision is answered, or the cap passes. No timer per decision. */
  private waitForDecision(decision: StoredDecision, waitMs: number): Promise<void> {
    if (decision.state === "answered") return Promise.resolve();
    return new Promise<void>((resolve) => {
      const done = () => {
        clearTimeout(timer);
        this.decisionWaiters.get(decision.id)?.delete(wake);
        resolve();
      };
      const wake = () => {
        if (decision.state === "answered") done();
      };
      const timer = setTimeout(done, Math.max(0, waitMs));
      timer.unref?.();
      const set = this.decisionWaiters.get(decision.id) ?? new Set<() => void>();
      set.add(wake);
      this.decisionWaiters.set(decision.id, set);
      // The decision can have been answered between the first check and this registration.
      wake();
    });
  }

  private wakeDecisionWaiters(decisionId: string): void {
    for (const wake of [...(this.decisionWaiters.get(decisionId) ?? [])]) wake();
  }

  /**
   * Why a card's row was refused, by proposal id, for the parked `memory_propose` call to read
   * back: the card says "Not saved: …" with the reason, and the bot's answer must say the same.
   * In memory only — the record needs the state, not the reason — and bounded.
   */
  private readonly memoryRefusals = new Map<string, string>();

  /** Callers parked in memory_propose, by proposal id. */
  private readonly memoryWaiters = new Map<string, Set<() => void>>();

  /**
   * Why a routine card created nothing, by proposal id, for the parked `routine_propose` call to
   * read back: the card says "Not added: …" with the reason, and the agent's answer says the same.
   * In memory only — the record needs the state, not the reason — and bounded like the memory's.
   */
  private readonly routineRefusals = new Map<string, string>();

  /** Callers parked in routine_propose, by proposal id. */
  private readonly routineWaiters = new Map<string, Set<() => void>>();

  /**
   * Why a row may not be stored as written, if it may not. A secret is not only a shape: a value
   * this chat's person typed into a `secret` request, or one of the server's own environment
   * credentials, is a secret however it reads — and the model that proposes the row has seen both.
   */
  private secretRefusal(text: string, chat: Chat): string | null {
    if (looksSecret(text)) return MEMORY_SECRET_REFUSAL;
    const known = [...chat.secretValues(), ...environmentSecrets()];
    return known.some((value) => value.length >= 8 && text.includes(value)) ? MEMORY_SECRET_REFUSAL : null;
  }

  /**
   * `memory_propose`: a bot proposes one row for its own bot's memory. Rules and preferences
   * always ask on a Remember this? card (Accept / Edit / Decline); a work-log line saves at once
   * when the bot's editor allows auto-accept — never for a read-only caller, whose writes are all
   * reviewed. An accepted row lands in the change list with Undo. Deletes are never a model
   * request (the Memory tab deletes with Undo). Credential-shaped text is refused and never stored.
   */
  private async memoryPropose(caller: Chat, args: { kind: "rule" | "preference" | "worklog"; text: string; waitMs?: number }): Promise<ToolOutput> {
    if (!this.deps.boards) throw denial(501, "unsupported", "Bot memory is not wired on this server");
    const botId = caller.bot?.id;
    if (!botId) throw denial(403, "not_a_bot", "Only a bot's own chat may propose to its memory");
    const text = args.text.trim();
    if (this.secretRefusal(text, caller) !== null) throw denial(422, "secret_refused", MEMORY_SECRET_REFUSAL);
    const profile = await this.deps.boards.getBot(botId).catch(() => null);
    if (!profile) throw denial(404, "no_bot", "No such bot profile");
    const readOnly = caller.adapter.capabilities.readOnlyHarness === true || callerKind(caller) === "read-only-permission";
    if (args.kind === "worklog" && profile.autoAcceptWorklog === true && !readOnly) {
      const { change } = await this.deps.boards.applyMemoryRow(botId, { op: "add", kind: "worklog", text });
      // The row is in the file now, and any open thread of this bot carries it on its next send.
      await this.deps.chats.refreshBotContracts();
      return { text: `Saved to ${profile.name}'s work log (Undo in the bot editor's Memory tab).`, data: { botId, kind: args.kind, state: "applied", changeId: change.id } };
    }
    const proposal = await this.deps.boards.createMemoryProposal(botId, args.kind, text, caller.chatId, caller.sessionId);
    const kindWord = args.kind === "rule" ? "Rule" : args.kind === "preference" ? "Preference" : "Work log";
    try {
      caller.addPendingMemory({
        id: `${MEM_REQUEST_PREFIX}${proposal.id}`,
        kind: "select",
        title: "Remember this?",
        message: `${kindWord} for ${profile.name}: ${text}`,
        options: ["Accept", "Edit", "Decline"],
        createdAt: Date.now(),
      });
    } catch {
      // The thread closed under the proposal: nothing waits on a card nobody can answer.
      await this.deps.boards.setMemoryProposalState(proposal.id, "declined");
      throw denial(409, "task_not_running", "This chat is closed; there is no one left to answer for it");
    }
    // Bounded park: the answer, a cancel, or the cap ends it. The card stays answerable after
    // the cap (a later answer still applies), and nothing is ever auto-answered.
    await this.waitForMemory(proposal.id, args.waitMs ?? DEFAULT_WAIT_MS);
    const settled = await this.deps.boards.getMemoryProposal(proposal.id);
    if (!settled || settled.state === "pending") {
      return { text: `Still waiting for the person to answer Remember this? (“${text}”). Ask again later, or the person answers the card on this chat.`, data: { botId, kind: args.kind, state: "pending", proposalId: proposal.id } };
    }
    if (settled.state === "applied") {
      return { text: `Saved to ${profile.name}'s memory (Undo in the bot editor's Memory tab).`, data: { botId, kind: args.kind, state: "applied", proposalId: proposal.id } };
    }
    // A save that failed says why, in the same words the card carries; a person's own Decline is
    // just that, and the row was never written.
    const refused = this.memoryRefusals.get(proposal.id);
    this.memoryRefusals.delete(proposal.id);
    if (refused !== undefined) return { text: `Not saved: ${refused}`, data: { botId, kind: args.kind, state: settled.state, proposalId: proposal.id } };
    return { text: `The person declined that memory (“${text}”); nothing was saved.`, data: { botId, kind: args.kind, state: settled.state, proposalId: proposal.id } };
  }

  /** Park until the proposal is answered, or the cap passes. No timer survives the answer. */
  private waitForMemory(proposalId: string, waitMs: number): Promise<void> {
    return new Promise<void>((resolve) => {
      const done = () => {
        clearTimeout(timer);
        this.memoryWaiters.get(proposalId)?.delete(wake);
        resolve();
      };
      const wake = () => {
        void this.deps.boards?.getMemoryProposal(proposalId).then((proposal) => {
          if (!proposal || proposal.state !== "pending") done();
        });
      };
      const timer = setTimeout(done, Math.max(0, waitMs));
      timer.unref?.();
      const set = this.memoryWaiters.get(proposalId) ?? new Set<() => void>();
      set.add(wake);
      this.memoryWaiters.set(proposalId, set);
      wake();
    });
  }

  private wakeMemoryWaiters(proposalId: string): void {
    for (const wake of [...(this.memoryWaiters.get(proposalId) ?? [])]) wake();
  }

  /** A Remember-this card's words, as the person reads them on the bot's thread. */
  private memoryCardOf(proposal: MemoryProposal, botName: string): InteractionRequest {
    const kindWord = proposal.kind === "rule" ? "Rule" : proposal.kind === "preference" ? "Preference" : "Work log";
    return {
      id: `${MEM_REQUEST_PREFIX}${proposal.id}`,
      kind: "select",
      title: "Remember this?",
      message: `${kindWord} for ${botName}: ${proposal.text}`,
      options: ["Accept", "Edit", "Decline"],
      createdAt: proposal.createdAt,
    };
  }

  /**
   * The gate one bot thread's `mem-` answers run through: Accept saves the row (logged with
   * Undo), Edit raises an input card prefilled with the text, Decline drops it. Only the chat
   * that raised the card answers it, and the first answer wins.
   *
   * The card is settled by `settleMemoryCard`, after the row is actually saved, never here: a card
   * resolved before its save reads as accepted, and a save that fails (a full list, a refused
   * secret) would look accepted too. What this returns is the answer route's word only.
   */
  private answerMemory(chat: Chat, requestId: string, answer: InteractionAnswer, outcome: string): string | false {
    if (!requestId.startsWith(MEM_REQUEST_PREFIX)) return false;
    // The card the person answered must still wait on this chat: an already-settled card is the
    // route's 409, and another chat's card is never this one's to answer.
    if (chat.pendingMemory(requestId) === undefined) return false;
    const editSuffix = "-edit";
    const id = requestId.endsWith(editSuffix) ? requestId.slice(MEM_REQUEST_PREFIX.length, -editSuffix.length) : requestId.slice(MEM_REQUEST_PREFIX.length);
    void this.settleMemoryCard(chat, { requestId, id, isEdit: requestId.endsWith(editSuffix), answer, outcome }).catch((error: unknown) => {
      chat.settleMemory(requestId, `Not saved: ${errorMessage(error)}`);
    });
    return outcome;
  }

  /**
   * What one Remember-this answer comes to, settled on the card exactly once. Edit raises its input
   * card; every other answer either applies the row or refuses it with the reason, and the parked
   * `memory_propose` call hears the same words.
   */
  private async settleMemoryCard(chat: Chat, card: { requestId: string; id: string; isEdit: boolean; answer: InteractionAnswer; outcome: string }): Promise<void> {
    const boards = this.deps.boards;
    const proposal = await boards?.getMemoryProposal(card.id);
    // Another chat's card, or one an earlier answer already moved on: there is nothing left to
    // save, and the card must not stay answerable for a row that can no longer land.
    if (!boards || !proposal || proposal.state !== "pending" || (proposal.chatId !== chat.chatId && !(proposal.sessionId !== null && proposal.sessionId === chat.sessionId))) {
      chat.settleMemory(card.requestId, "Cancelled");
      return;
    }
    if (!card.isEdit && card.answer.kind === "select" && card.answer.value === "Edit") {
      try {
        chat.addPendingMemory({ id: `${MEM_REQUEST_PREFIX}${card.id}-edit`, kind: "input", title: "Edit memory", message: proposal.text, prefill: proposal.text, createdAt: Date.now() });
      } catch {
        await this.refuseMemory(chat, card.requestId, proposal, "the chat closed before the edit was made");
        return;
      }
      chat.settleMemory(card.requestId, card.outcome);
      return;
    }
    if (card.isEdit && card.answer.kind !== "input") {
      await this.refuseMemory(chat, card.requestId, proposal, "that edit did not arrive as text");
      return;
    }
    const text = card.isEdit && card.answer.kind === "input" ? card.answer.value.trim() : proposal.text;
    if (!text) {
      await this.refuseMemory(chat, card.requestId, proposal, "that row was empty");
      return;
    }
    if (this.secretRefusal(text, chat) !== null) {
      chat.notice("error", MEMORY_SECRET_REFUSAL);
      await this.refuseMemory(chat, card.requestId, proposal, MEMORY_SECRET_REFUSAL);
      return;
    }
    if (!card.isEdit && !(card.answer.kind === "select" && card.answer.value === "Accept")) {
      // Decline, a cancel, or any answer that asks for no row: nothing is written, so the card's
      // own words are already true.
      await boards.setMemoryProposalState(card.id, "declined").catch(() => undefined);
      chat.settleMemory(card.requestId, card.outcome);
      this.wakeMemoryWaiters(card.id);
      return;
    }
    try {
      await boards.applyMemoryRow(proposal.botId, { op: "add", kind: proposal.kind, text });
    } catch (error) {
      // Rules full, a work log at its limit, a bot deleted while the card waited: the row is not
      // stored, so the card says so instead of the Accept the person clicked.
      await this.refuseMemory(chat, card.requestId, proposal, errorMessage(error));
      return;
    }
    await boards.setMemoryProposalState(card.id, "applied").catch(() => undefined);
    // The row is in the file: every open thread of this bot carries it on its next send.
    await this.deps.chats.refreshBotContracts();
    chat.settleMemory(card.requestId, "Saved");
    this.wakeMemoryWaiters(card.id);
  }

  /**
   * Say no to one memory card with the reason the row was not saved. The parked `memory_propose`
   * call reads the same reason, so the bot is told what the person read.
   */
  private async refuseMemory(chat: Chat, requestId: string, proposal: MemoryProposal, reason: string): Promise<void> {
    // Bounded: a reason read by no parked call (the wait already ended) must not pile up.
    if (this.memoryRefusals.size >= 32) this.memoryRefusals.delete(this.memoryRefusals.keys().next().value as string);
    this.memoryRefusals.set(proposal.id, reason);
    await this.deps.boards?.setMemoryProposalState(proposal.id, "declined").catch(() => undefined);
    chat.settleMemory(requestId, `Not saved: ${reason}`);
    this.wakeMemoryWaiters(proposal.id);
  }

  // ---- routine proposals ---------------------------------------------------

  /**
   * `routine_propose`: a chat's agent asks for a standing routine. A person answers one card —
   * Accept (created switched off), Accept and turn on, Edit, or Decline — on the chat that raised
   * it; only that answer creates anything, and it lands through the Routines dialog's own save.
   * The model creates nothing itself, and a routine cannot run before the person has accepted it.
   */
  private async routinePropose(
    caller: Chat,
    args: { name: string; prompt: string; schedule: { kind: "interval"; minutes: number } | { kind: "cron"; expr: string }; botId?: string; roomId?: string; waitMs?: number },
  ): Promise<ToolOutput> {
    if (!this.deps.saveRoutine) throw denial(501, "unsupported", "Routines are not wired on this server");
    // One target only, the dialog's own rule: a routine runs as a bot or posts into a room.
    if (args.botId !== undefined && args.roomId !== undefined) throw denial(400, "invalid_request", "Name either a bot or a room, not both");
    const name = args.name.trim();
    const prompt = args.prompt.trim();
    // The card shows the prompt, so a credential in it would be kept and drawn: it is refused
    // before any card exists, in the words the card and the agent's answer share.
    if (this.secretRefusal(`${name}\n${prompt}`, caller) !== null) throw denial(422, "secret_refused", ROUTINE_SECRET_REFUSAL);
    const ownBotId = caller.bot?.id ?? null;
    // A routine runs unattended as a bot, so a thread may only name its own: another bot's would
    // run work under a profile this chat does not speak for.
    if (args.botId !== undefined && args.botId !== ownBotId) {
      throw denial(403, "not_your_bot", ownBotId === null ? "This chat has no bot, so a routine cannot run as one; name no bot" : "A routine runs as this chat's own bot, never another bot");
    }
    const botId = args.botId === undefined ? ownBotId : args.botId;
    const bot = botId === null ? null : ((await this.deps.boards?.getBot(botId).catch(() => null)) ?? null);
    if (botId !== null && !bot) throw denial(404, "no_bot", "No such bot profile");
    if (args.roomId !== undefined) {
      if (!this.deps.boards) throw denial(404, "orch_off", "Board rooms are not wired on this server");
      // A stale room id is refused now, not at 3 a.m.: the routine posts there on its cadence.
      await this.deps.boards.roomSnapshot(args.roomId);
    }
    const mapped = args.schedule.kind === "cron" ? { cadence: { kind: "cron" as const, expr: args.schedule.expr } } : intervalCadence(args.schedule.minutes);
    if ("problem" in mapped) throw denial(400, "invalid_request", mapped.problem);
    // The dialog's own check: an expression it cannot run is a bad request, in its words.
    const problem = cadenceProblem(mapped.cadence, Date.now(), "");
    if (problem) throw denial(400, "invalid_request", problem);
    let proposal: RoutineProposal;
    try {
      proposal = await this.proposals.add({
        id: newProposalId(),
        name,
        prompt,
        cadence: mapped.cadence,
        botId: botId ?? null,
        roomId: args.roomId ?? null,
        harnessId: bot?.harnessId ?? caller.adapter.id,
        workspaceId: caller.workspace.id,
        chatId: caller.chatId,
        sessionId: caller.sessionId,
        createdAt: Date.now(),
      });
    } catch (error) {
      if (error instanceof RoutineProposalFull) throw denial(429, "too_many_proposals", error.message);
      throw denial(500, "store_failed", `The routine proposal could not be saved: ${errorMessage(error)}`);
    }
    try {
      caller.addPendingRoutine(routineCardOf(proposal, bot?.name ?? null));
    } catch {
      // The chat closed under the proposal: nothing waits on a card nobody can answer.
      await this.proposals.markDeclined(proposal.id);
      throw denial(409, "task_not_running", "This chat is closed; there is no one left to answer for it");
    }
    // Bounded park: the answer, a cancel, or the cap ends it. The card stays answerable after the
    // cap (a later answer still creates the routine), and nothing is ever auto-answered.
    await this.waitForRoutine(proposal.id, args.waitMs ?? DEFAULT_WAIT_MS);
    const settled = await this.proposals.get(proposal.id);
    if (!settled || settled.state === "pending" || settled.state === "creating") {
      return { text: `Still waiting for the person to answer the routine card (“${name}”). Ask again later, or the person answers the card on this chat.`, data: { proposalId: proposal.id, state: "pending", name, cadence: (settled ?? proposal).cadence } };
    }
    if (settled.state === "created") {
      const turnedOn = settled.routineEnabled === true;
      return {
        text: `The person accepted the routine (“${settled.name}”, ${cadenceLabel(settled.cadence)}): it is in the Routines dialog, ${turnedOn ? "switched on" : "switched off until they turn it on"}.`,
        data: { proposalId: settled.id, routineId: settled.routineId, enabled: turnedOn, state: settled.state, name: settled.name, cadence: settled.cadence },
      };
    }
    // A create that failed says why, in the same words the card carries; a person's own Decline is
    // just that, and no routine was made either way.
    const refused = this.routineRefusals.get(proposal.id);
    this.routineRefusals.delete(proposal.id);
    if (refused !== undefined) return { text: `Not added: ${refused}`, data: { proposalId: proposal.id, state: settled.state, name: settled.name, cadence: settled.cadence } };
    return { text: `The person declined the routine (“${name}”); nothing was created.`, data: { proposalId: proposal.id, state: settled.state, name: settled.name, cadence: settled.cadence } };
  }

  /** Park until the routine card is answered, or the cap passes. No timer survives the answer. */
  private waitForRoutine(proposalId: string, waitMs: number): Promise<void> {
    return new Promise<void>((resolve) => {
      const done = () => {
        clearTimeout(timer);
        this.routineWaiters.get(proposalId)?.delete(wake);
        resolve();
      };
      const wake = () => {
        void this.proposals.get(proposalId).then((proposal) => {
          if (!proposal || proposal.state !== "pending") done();
        });
      };
      const timer = setTimeout(done, Math.max(0, waitMs));
      timer.unref?.();
      const set = this.routineWaiters.get(proposalId) ?? new Set<() => void>();
      set.add(wake);
      this.routineWaiters.set(proposalId, set);
      // The card can have been answered between the write and this registration.
      wake();
    });
  }

  private wakeRoutineWaiters(proposalId: string): void {
    for (const wake of [...(this.routineWaiters.get(proposalId) ?? [])]) wake();
  }

  /**
   * The gate one chat's `rtn-` answers run through: Accept creates the routine switched off,
   * Accept and turn on creates it enabled, Edit raises an input card prefilled with the prompt,
   * and Decline creates nothing. Only the chat that raised the card answers it (its harness
   * session too, so a resumed chat still does), and the first answer wins. The card is settled by
   * `settleRoutineCard` once the routine exists or the create was refused, never here.
   */
  private answerRoutine(chat: Chat, requestId: string, answer: InteractionAnswer, outcome: string): string | false {
    if (!requestId.startsWith(RTN_REQUEST_PREFIX)) return false;
    // The card the person answered must still wait on this chat: an already-settled card is the
    // route's 409, and another chat's card is never this one's to answer.
    if (chat.pendingRoutine(requestId) === undefined) return false;
    const editSuffix = "-edit";
    const id = requestId.endsWith(editSuffix) ? requestId.slice(RTN_REQUEST_PREFIX.length, -editSuffix.length) : requestId.slice(RTN_REQUEST_PREFIX.length);
    void this.settleRoutineCard(chat, { requestId, id, isEdit: requestId.endsWith(editSuffix), answer, outcome }).catch((error: unknown) => {
      chat.settleRoutine(requestId, `Not added: ${errorMessage(error)}`);
    });
    return outcome;
  }

  /**
   * What one routine card's answer comes to, settled on the card exactly once. Edit raises its
   * input card; Accept and Accept and turn on create the routine through the dialog's own save;
   * every other answer creates nothing, and a failed create says why in the parked call's words.
   */
  private async settleRoutineCard(chat: Chat, card: { requestId: string; id: string; isEdit: boolean; answer: InteractionAnswer; outcome: string }): Promise<void> {
    const proposal = await this.proposals.get(card.id);
    // Another chat's card, or one an earlier answer already moved on: there is nothing left to
    // create, and the card must not stay answerable for a routine that can no longer land.
    if (!proposal || proposal.state !== "pending" || (proposal.chatId !== chat.chatId && !(proposal.sessionId !== null && proposal.sessionId === chat.sessionId))) {
      chat.settleRoutine(card.requestId, "Cancelled");
      return;
    }
    const choice = card.answer.kind === "select" ? card.answer.value : null;
    if (!card.isEdit && choice === ROUTINE_EDIT) {
      try {
        chat.addPendingRoutine({ id: `${RTN_REQUEST_PREFIX}${card.id}-edit`, kind: "input", title: "Edit the routine's prompt", message: proposal.prompt, prefill: proposal.prompt, createdAt: Date.now() });
      } catch {
        await this.refuseRoutine(chat, card.requestId, proposal, "the chat closed before the edit was made");
        return;
      }
      chat.settleRoutine(card.requestId, card.outcome);
      return;
    }
    // One answer wins: the record is claimed before anything is written, so a double answer
    // cannot create two routines. The loser's answer route sees the card already settled.
    if (!(await this.proposals.claim(proposal.id))) {
      chat.settleRoutine(card.requestId, "Cancelled");
      return;
    }
    if (card.isEdit && card.answer.kind !== "input") {
      await this.refuseRoutine(chat, card.requestId, proposal, "that edit did not arrive as text");
      return;
    }
    const text = card.isEdit && card.answer.kind === "input" ? card.answer.value.trim() : proposal.prompt;
    if (!text) {
      await this.refuseRoutine(chat, card.requestId, proposal, "that prompt was empty");
      return;
    }
    if (this.secretRefusal(text, chat) !== null) {
      chat.notice("error", ROUTINE_SECRET_REFUSAL);
      await this.refuseRoutine(chat, card.requestId, proposal, ROUTINE_SECRET_REFUSAL);
      return;
    }
    const turnOn = !card.isEdit && choice === ROUTINE_ACCEPT_ON;
    // Decline, a cancel, or any answer that asks for no routine: nothing is created, so the card's
    // own words are already true. An edited prompt creates the routine switched off, like Accept.
    if (!card.isEdit && choice !== ROUTINE_ACCEPT && choice !== ROUTINE_ACCEPT_ON) {
      if (choice === ROUTINE_DECLINE || card.answer.kind === "cancel") {
        await this.proposals.markDeclined(proposal.id).catch(() => undefined);
        chat.settleRoutine(card.requestId, card.outcome);
        this.wakeRoutineWaiters(proposal.id);
        return;
      }
      await this.refuseRoutine(chat, card.requestId, proposal, `that answer did not name one of the card's four choices`);
      return;
    }
    const save = this.deps.saveRoutine;
    if (!save) {
      await this.refuseRoutine(chat, card.requestId, proposal, "routines are not wired on this server");
      return;
    }
    try {
      const routine = await save({
        name: proposal.name,
        prompt: text,
        harnessId: proposal.harnessId,
        workspaceId: proposal.workspaceId,
        cadence: proposal.cadence,
        botId: proposal.botId,
        roomId: proposal.roomId,
        enabled: turnOn,
      });
      await this.proposals.markCreated(proposal.id, routine.id, routine.enabled).catch(() => undefined);
      chat.settleRoutine(card.requestId, routine.enabled ? "Added and turned on" : "Added, switched off");
    } catch (error) {
      // A stale bot, a full list, a schedule that cannot run: the routine is not created, so the
      // card says so instead of an Accept the person clicked.
      await this.refuseRoutine(chat, card.requestId, proposal, errorMessage(error));
      return;
    }
    this.wakeRoutineWaiters(proposal.id);
  }

  /**
   * Say no to one routine card with the reason nothing was created. The parked `routine_propose`
   * call reads the same reason, so the agent is told what the person read.
   */
  private async refuseRoutine(chat: Chat, requestId: string, proposal: RoutineProposal, reason: string): Promise<void> {
    // Bounded: a reason read by no parked call (the wait already ended) must not pile up.
    if (this.routineRefusals.size >= 32) this.routineRefusals.delete(this.routineRefusals.keys().next().value as string);
    this.routineRefusals.set(proposal.id, reason);
    await this.proposals.markDeclined(proposal.id).catch(() => undefined);
    chat.settleRoutine(requestId, `Not added: ${reason}`);
    this.wakeRoutineWaiters(proposal.id);
  }

  private async readyDecisions(): Promise<void> {
    this.decisionsReady ??= this.loadDecisions();
    return this.decisionsReady;
  }

  /**
   * Read the records once. A decision still pending when the last process stopped stays pending —
   * only the person may answer it, so nothing is auto-answered — and its request is re-raised on
   * the worker's chat if that chat is open again, so the question never goes quiet.
   */
  private async loadDecisions(): Promise<void> {
    const { decisions, dropped } = await this.decisionStore.read();
    if (dropped > 0) this.deps.log(`orchestration: dropped ${dropped} malformed decision record(s)`);
    this.decisions = decisions;
    // A pending decision whose worker chat is open again gets its question back.
    for (const decision of decisions) {
      if (decision.state !== "pending" || decision.childChatId === null) continue;
      const child = this.deps.chats.list().find((chat) => chat.chatId === decision.childChatId);
      if (child && child.status !== "disposed" && !child.pendingDecision(`${GATE_REQUEST_PREFIX}${decision.id}`)) {
        try {
          child.addPendingDecision(gateRequestOf(decision));
        } catch {
          // A chat mid-shutdown refuses the item; the record keeps the question either way.
        }
      }
    }
  }

  /** Called by app.ts at startup: the decision records load with the task records (start()). */

  private async persistDecisions(): Promise<void> {
    await this.decisionStore.write(this.decisions);
  }

  /** Install the decision, PR-approval, and memory gates on a chat the manager registered. */
  private installGate(chat: Chat): void {
    // A pairing card and a PR approval card are answered first — each pin or push is this
    // orchestrator's own business, not a StoredDecision's — and everything else falls through
    // to the decisions' gate unchanged.
    chat.decisionGate = (requestId, outcome, answer, reason) =>
      this.answerMeshPair(chat, requestId, answer) || this.answerPrApproval(chat, requestId, answer) || this.answerGate(chat, requestId, outcome, answer, reason);
    // A Remember-this card belongs to the bot whose thread raised it; a harness question is
    // never routed here (chat.answer only calls this for `mem-` ids).
    chat.memoryGate = (requestId, outcome, answer) => this.answerMemory(chat, requestId, answer, outcome);
    // A routine card is the same kind of question on the same route: only the chat that raised
    // it answers, and only that answer creates the routine.
    chat.routineGate = (requestId, outcome, answer) => this.answerRoutine(chat, requestId, answer, outcome);
  }

  /**
   * The gate one PR tool's approval card answers: the person's Approve or Deny through the
   * ordinary request route wakes the parked pr_create or ci_rerun call. Only the chat that
   * raised the card may answer it, and only the first answer counts; anything else falls
   * through so the mesh pair's gate (or the decisions' own) says what happened.
   */
  private answerPrApproval(chat: Chat, requestId: string, answer: InteractionAnswer): boolean {
    if (!requestId.startsWith(PR_REQUEST_PREFIX)) return false;
    const pending = this.prApprovals.get(requestId);
    if (!pending || pending.answer !== null) return false;
    // Matched by chat id only: the card is raised on the caller's own live chat.
    if (pending.chatId !== chat.chatId) return false;
    // Deny and dismiss are the same refusal: neither pushes anything.
    pending.answer = answer;
    pending.wake?.();
    return true;
  }

  /**
   * The gate half a pairing card answers: the person's Approve or Deny through the ordinary
   * request route wakes the parked `mesh_peer_pair` call. Only the chat that raised the card
   * may answer it, and only the first answer counts; anything else falls through so the
   * decisions' own gate (or the route's 409) says what happened.
   */
  private answerMeshPair(chat: Chat, requestId: string, answer: InteractionAnswer): boolean {
    if (!requestId.startsWith(MESH_PAIR_REQUEST_PREFIX)) return false;
    const pending = this.meshPairs.get(requestId);
    if (!pending || pending.answer !== null) return false;
    // Matched by chat id only: a pairing card is raised on the caller's own live chat, which has no session to resume by.
    if (pending.chatId !== chat.chatId) return false;
    // Deny and cancel are the same refusal here: neither pins anything.
    pending.answer = answer.kind === "confirm" && answer.confirmed === true ? "approve" : "deny";
    pending.wake?.();
    return true;
  }

  /** Park until the person answers the pairing card, or the cap passes. No timer survives the answer. */
  private waitForMeshPair(pending: MeshPairPending, waitMs: number): Promise<void> {
    if (pending.answer !== null) return Promise.resolve();
    return new Promise<void>((resolve) => {
      const done = () => {
        clearTimeout(timer);
        pending.wake = null;
        resolve();
      };
      pending.wake = () => {
        if (pending.answer !== null) done();
      };
      const timer = setTimeout(done, Math.max(0, waitMs));
      timer.unref?.();
      // The card can have been answered between the first check and this registration.
      pending.wake();
    });
  }

  /** A decision id no live record carries. */
  private newDecisionId(): string {
    for (;;) {
      const id = randomBytes(8).toString("hex");
      if (!this.decisions.some((decision) => decision.id === id)) return id;
    }
  }

  /** The task an earlier call with this request id already started, when there is one. */
  private repeatOf(caller: Chat, clientRequestId: string | undefined): StoredTask | undefined {
    if (!clientRequestId) return undefined;
    return this.tasks.find((task) => task.parentChatId === caller.chatId && task.clientRequestId === clientRequestId);
  }

  /**
   * A chat's tool calls in the last minute: a loop that spins must be answered with a wait, not
   * with an unbounded run of delegations. A sliding window, so a burst cannot outrun it.
   */
  private countCall(chatId: string): void {
    const now = Date.now();
    const limit = this.limits.callsPerMinute;
    const recent = (this.callTimes.get(chatId) ?? []).filter((at) => now - at < 60_000);
    const oldest = recent[0];
    if (recent.length >= limit && oldest !== undefined) {
      this.callTimes.set(chatId, recent);
      const wait = Math.max(1, Math.ceil((oldest + 60_000 - now) / 1000));
      throw denial(429, "too_many_calls", `This chat has made ${limit} tool calls in the last minute; try again in ${wait}s`);
    }
    recent.push(now);
    this.callTimes.set(chatId, recent);
    // Chat ids are minted per open, so a long-lived server would otherwise keep one row per chat ever opened.
    if (this.callTimes.size > 200) for (const [id, times] of this.callTimes) if (!times.some((at) => now - at < 60_000)) this.callTimes.delete(id);
  }


  /**
   * This server's delegated-task spend: one bot's (or, with null, every bot's) tasks created since a
   * window started. Only bot work is counted — a task whose caller is a bot's thread, or whose target is
   * a saved bot profile — so the daily all-bots cap never stops an ordinary chat's delegation. The boards
   * counter calls this (useBotTaskSpend), so a room turn and a delegation one bot did count together.
   */
  botTaskSpend(botId: string | null, since?: number): Promise<BotSpend> {
    const spend = emptySpend();
    for (const task of this.tasks) {
      if (since !== undefined && task.createdAt < since) continue;
      const botWork = (task.bot ?? null) !== null || (task.profile ?? null) !== null;
      if (!botWork) continue;
      if (botId !== null && task.bot !== botId && task.profile !== botId) continue;
      spend.runs += 1;
      foldSpendUsage(spend, task.result?.usage ?? null);
    }
    return Promise.resolve(spend);
  }

  /**
   * Spend caps for a new delegation: the target bot's own daily caps, the delegating bot's own daily caps,
   * then the daily all-bots caps. A refusal throws before anything is created or spawned, so in-flight
   * children keep running and settle on their own.
   */
  private async checkBotBudgets(target: BotCaps | undefined, caller?: Chat): Promise<void> {
    const boards = this.deps.boards;
    if (!boards) return;
    const since = startOfDayUtc(Date.now());
    for (const bot of [target, caller?.bot ? await boards.getBot(caller.bot.id).catch(() => undefined) : undefined]) {
      if (!bot || (bot.maxCost === null && bot.maxInvocations === null)) continue;
      const spend = await boards.botSpend(bot.id, since);
      const verdict = checkSpend(spend, bot);
      if (!verdict.ok) {
        this.postBudgetLine(caller, `bot:${bot.id}`, raiseOrStop(`bot "${bot.name}"`, spend, verdict), { kind: "raise-budget", botId: bot.id });
        throw denial(429, "budget_exceeded", raiseOrStop(`bot "${bot.name}"`, spend, verdict));
      }
    }
    const limits = this.limits;
    if (limits.dailyBotCostMax === null && limits.dailyBotInvocationsMax === null) return;
    // Only bot work reaches the day's all-bots total: an ordinary chat's delegation has no bot to charge.
    if (target === undefined && caller?.bot === undefined) return;
    const spend = await boards.allBotsSpend(since);
    const verdict = checkSpend(spend, { maxCost: limits.dailyBotCostMax, maxInvocations: limits.dailyBotInvocationsMax });
    if (!verdict.ok) {
      this.postBudgetLine(caller, "bots:all", raiseOrStop("all bots today", spend, verdict), { kind: "raise-budget", ...(caller?.bot ? { botId: caller.bot.id } : {}) });
      throw denial(429, "budget_exceeded", raiseOrStop("all bots today", spend, verdict));
    }
  }

  /**
   * The Needs-you line a hit budget posts on the delegating chat: once per budget per day, with the
   * one action that helps (Raise budget). Nothing else about the refusal changes: new work stays
   * refused until the cap is raised, whichever budget it was.
   */
  private postBudgetLine(caller: Chat | undefined, key: string, text: string, action: NoticeAction): void {
    if (!caller || (this.deps.budgetNotes !== undefined && !this.deps.budgetNotes(key))) return;
    caller.apply({ type: "notice", level: "error", text, action, ambient: true });
  }
  /** Depth and count limits for a new task from `caller`; throws the 429 that names the limit hit. */
  private checkRoom(caller: Chat, depth: number): void {
    const limits = this.limits;
    if (depth > limits.maxDepth) throw denial(429, "max_depth", `Delegation stops at ${limits.maxDepth} levels; this chat is already at its limit`);
    if (this.liveTasks() >= limits.maxLiveTasks) throw denial(429, "too_many_tasks", `This server already runs ${limits.maxLiveTasks} delegated tasks`);
    const mine = this.tasks.filter((task) => task.parentChatId === caller.chatId);
    if (mine.filter((task) => task.state !== "result_available").length >= limits.maxChildrenPerChat) {
      throw denial(429, "too_many_tasks", `A chat may run ${limits.maxChildrenPerChat} delegated tasks at once`);
    }
    if (mine.length >= limits.maxTasksPerChat) throw denial(429, "too_many_tasks", `A chat may start ${limits.maxTasksPerChat} delegated tasks`);
  }

  /**
   * The mesh gates every peer-naming call shares: the mesh on, a lead chat, one hop, and a
   * peer the config names. A delegation adds its own checks on top (checkPeerTask); so does
   * peer_files. Nothing here starts a link — the name is checked against the configured
   * inventory, and the child chat's open (or the files call) is what connects.
   */
  private peerGate(caller: Chat, peerName: string): NonNullable<OrchestratorDeps["peers"]> {
    const peers = this.deps.peers;
    if (!peers || !peers.enabled()) throw denial(403, "mesh_off", "The mesh is turned off, so nothing can reach a peer (mesh.enabled in config.yml)");
    if (peers.chats() === "lead-only" && (caller.lineage?.depth ?? 0) > 0) throw denial(403, "mesh_lead_only", "Only a top-level chat may use mesh peers (mesh.chats is lead-only)");
    // A chat that arrived over the mesh, or a leader-side relay to a peer, never reaches another one.
    if (caller.owner?.kind === "peer" || caller.adapter instanceof PeerHarnessAdapter) throw denial(403, "hop_limit", "A task that arrived over the mesh cannot reach another peer (max_hops is 1)");
    if (!peers.manager.peers().some((peer) => peer.name.toLowerCase() === peerName.toLowerCase())) throw denial(422, "unknown_peer", `No mesh peer called "${peerName}" is configured`);
    return peers;
  }

  /**
   * The gate the owner-only mesh administration tools share: the mesh on, a
   * top-level chat, and this node's own admin wiring. Stricter than peerGate on
   * purpose — adding or pinning a machine is never a delegated child's call,
   * whatever `mesh.chats` says, and a peer-owned chat can never do it.
   */
  private meshAdminGate(caller: Chat): { peers: NonNullable<OrchestratorDeps["peers"]>; admin: NonNullable<NonNullable<OrchestratorDeps["peers"]>["admin"]> } {
    const peers = this.deps.peers;
    if (!peers || !peers.enabled()) throw denial(403, "mesh_off", "The mesh is turned off, so no peer can be added or paired (mesh.enabled in config.yml)");
    if ((caller.lineage?.depth ?? 0) > 0) throw denial(403, "mesh_lead_only", "Only a top-level chat may add or pair mesh peers");
    if (caller.owner?.kind === "peer" || caller.adapter instanceof PeerHarnessAdapter) throw denial(403, "hop_limit", "A chat that arrived over the mesh cannot add or pair peers");
    const admin = peers.admin;
    if (!admin) throw denial(501, "mesh_admin_off", "Adding and pairing mesh peers is not wired on this server");
    return { peers, admin };
  }

  /**
   * `mesh_peer_add`: save one machine and make first contact to read its node
   * id and SAS — never to pin. The key is pinned only by the person's Approve
   * on the confirmation card mesh_peer_pair raises, so this tool cannot
   * silently trust a host the user merely named, and the digits it reports
   * are for the person to compare, never an argument to pass back.
   */
  private async meshPeerAdd(
    caller: Chat,
    args: { name: string; tls?: string; ssh?: string; docker?: string; awui_path?: string; inbound_policy?: string },
  ): Promise<ToolOutput> {
    const { peers, admin } = this.meshAdminGate(caller);
    const parsed = meshPeerSchema.safeParse({
      name: args.name,
      ...(args.tls !== undefined ? { tls: args.tls } : {}),
      ...(args.ssh !== undefined ? { ssh: args.ssh } : {}),
      ...(args.docker !== undefined ? { docker: args.docker } : {}),
      ...(args.awui_path !== undefined ? { awui_path: args.awui_path } : {}),
      ...(args.inbound_policy !== undefined ? { inbound_policy: args.inbound_policy } : {}),
    });
    if (!parsed.success) throw denial(422, "invalid_request", `That is not a peer this node can take: ${parsed.error.issues[0]?.message ?? "invalid entry"}`);
    const entry = parsed.data;
    const existing = peers.manager.peers().find((peer) => peer.name.toLowerCase() === entry.name.toLowerCase());
    // A retry after a failed first contact: the same machine, already saved and still unpinned,
    // over the same transport is not a duplicate. The store would refuse a second save, so only
    // the contact is retried. A pinned peer, a config.yml peer, or another transport still collides.
    const savedSame = existing !== undefined && !existing.pinned ? (await admin.saved.list()).find((saved) => saved.name.toLowerCase() === entry.name.toLowerCase()) : undefined;
    const retry = savedSame !== undefined && sameTransport(savedSame, entry);
    if (existing && !retry) {
      throw denial(409, "peer_exists", `A mesh peer called "${entry.name}" is already configured here${existing.pinned ? " and pinned" : ""}; choose another name, or remove it first`);
    }
    if (!retry) {
      try {
        await admin.saved.add(entry);
      } catch (error) {
        throw denial(409, "peer_not_saved", `The peer was not saved: ${error instanceof Error ? error.message : String(error)}`);
      }
    }
    // One line per add, whatever happens next: a machine that entered the inventory through a
    // chat is visible in `awui peer log` even when no pin ever followed. The SAS never appears.
    void peers.audit?.append({
      peer: entry.name,
      method: "mesh_peer_add",
      decision: "allow",
      outcome: retry ? "retried the saved entry's first contact" : "saved to peers.json",
    });
    const transport = entry.tls !== undefined ? `tls ${entry.tls}` : entry.ssh !== undefined ? `ssh ${entry.ssh}` : `docker ${entry.docker ?? ""}`;
    let contact: { nodeId: string; sas: string; paired: boolean; policy: string } | null = null;
    let contactError: string | null = null;
    try {
      const connection = await peers.manager.connect(entry.name, { tofu: true });
      contact = { nodeId: nodeIdOf(connection.serverKey), sas: connection.sas, paired: connection.paired, policy: connection.policy };
      connection.close();
    } catch (error) {
      contactError = error instanceof Error ? error.message.slice(0, 500) : String(error).slice(0, 500);
      void peers.audit?.append({ peer: entry.name, method: "mesh_peer_add", decision: "error", outcome: `first contact failed: ${contactError}` });
    }
    const accept = `awui peer accept ${admin.localName()} --policy worker`;
    const lines = [`Added "${entry.name}" to this node's saved peers (peers.json), reached over ${transport}.`];
    if (contact !== null) {
      lines.push(
        `First contact: node ${contact.nodeId}, SAS ${contact.sas}${contact.paired ? ` (already accepted under policy ${contact.policy})` : ""}.`,
        `To pin its key, call mesh_peer_pair with the name "${entry.name}" — the confirmation card that call raises shows the SAS for the person to compare with \`awui peer status\` on that machine and approve. The digits this conversation carries never authorize the pin.`,
      );
      if (!contact.paired) lines.push(`On ${entry.name}, its owner still runs (choosing the policy there): ${accept}`);
    } else {
      lines.push(
        `First contact failed: ${contactError ?? "no answer"}. The peer is saved; check awui is running there with mesh.enabled true and its listener or SSH path reachable, then call this again with the same name to retry the contact.`,
      );
    }
    lines.push(`To keep it in the file you version, call mesh_peer_sync_config (config.yml is written only when it is a plain, writable file).`);
    return { text: lines.join("\n"), data: { peer: entry.name, transport, contact, ...(contactError !== null ? { contactError } : {}), accept } };
  }

  /**
   * `mesh_peer_pair`: pin a key only after the person approves a confirmation card carrying
   * the SAS this node derives. The digits never travel through the model: the card is raised
   * on the caller's own chat through the same approval machinery a harness question uses, and
   * only its Approve pins — a `sas` argument in the call is ignored. The link stays open while
   * the card waits, so the pin lands on exactly the key the person saw; if it dropped, a fresh
   * handshake must present that same key or nothing is pinned. No error this path can produce
   * carries the SAS: an unreachable or changed machine is refused in words alone.
   */
  private async meshPeerPair(caller: Chat, args: { name: string }): Promise<ToolOutput> {
    const { peers, admin } = this.meshAdminGate(caller);
    const audit = peers.audit;
    let connection;
    try {
      connection = await peers.manager.connect(args.name, { tofu: true });
    } catch (error) {
      // No SAS here or in any other refusal: the derived digits are for the person's card, and
      // an error body the model reads is not a place to echo them.
      void audit?.append({ peer: args.name, method: "mesh_peer_pair", decision: "error", outcome: `connect failed: ${error instanceof Error ? error.message : String(error)}` });
      throw denial(502, "peer_unreachable", `No link to "${args.name}" could be made: ${error instanceof Error ? error.message : String(error)}`);
    }
    const requestId = `${MESH_PAIR_REQUEST_PREFIX}${randomBytes(8).toString("hex")}`;
    const pending: MeshPairPending = {
      chatId: caller.chatId,
      peer: args.name,
      connection,
      serverKey: connection.serverKey,
      sas: connection.sas,
      answer: null,
      wake: null,
    };
    this.meshPairs.set(requestId, pending);
    try {
      // Registered chats carry the gate already; a direct run needs it installed before the
      // card exists, or the person's answer would have no route into this wait.
      this.installGate(caller);
      try {
        caller.addPendingDecision({
          id: requestId,
          kind: "confirm",
          title: `Pin the key of mesh peer "${args.name}"?`,
          message:
            `This node derives SAS ${connection.sas} for "${args.name}" (node ${nodeIdOf(connection.serverKey)}). ` +
            "Compare it with `awui peer status` on that machine and approve only if the digits match. Approving pins that machine's key here; denying pins nothing.",
          createdAt: Date.now(),
        });
      } catch (error) {
        connection.close();
        throw error;
      }
      await this.waitForMeshPair(pending, DEFAULT_WAIT_MS);
    } finally {
      this.meshPairs.delete(requestId);
    }
    const answer = pending.answer;
    if (answer !== "approve") {
      connection.close();
      // A card nobody answered must not linger as answerable for a pin that will never come.
      if (answer === null) caller.cancelPendingDecision(requestId);
      void audit?.append({
        peer: args.name,
        method: "mesh_peer_pair",
        decision: "deny",
        outcome: answer === null ? "not confirmed in time; nothing pinned" : "denied by the person; nothing pinned",
      });
      return {
        text:
          answer === null
            ? `The SAS for "${args.name}" has not been confirmed by the person yet; nothing was pinned. Call mesh_peer_pair again when they can compare the digits with \`awui peer status\` on that machine.`
            : `The person denied pinning "${args.name}"; nothing was pinned. Call mesh_peer_pair again any time they want to compare the digits.`,
        data: { peer: args.name, pinned: false },
      };
    }
    // Approved: pin the key the person saw. If the link dropped while the card waited, a fresh
    // handshake must present that same key — a machine that changed under the confirmation is
    // refused outright, never silently pinned as if the person had vouched for it.
    let live = connection;
    let key = pending.serverKey;
    if (connection.closed) {
      let fresh;
      try {
        fresh = await peers.manager.connect(args.name, { tofu: true });
      } catch (error) {
        void audit?.append({ peer: args.name, method: "mesh_peer_pair", decision: "error", outcome: `reconnect failed: ${error instanceof Error ? error.message : String(error)}` });
        throw denial(502, "peer_unreachable", `The link to "${args.name}" dropped before the confirmation, and no new one could be made: ${error instanceof Error ? error.message : String(error)}`);
      }
      if (!fresh.serverKey.equals(pending.serverKey) || fresh.sas !== pending.sas) {
        fresh.close();
        void audit?.append({ peer: args.name, method: "mesh_peer_pair", decision: "deny", outcome: "the link changed while the card waited; nothing pinned" });
        throw denial(409, "peer_changed", `The link to "${args.name}" is not the one the confirmation card showed; nothing was pinned. Call mesh_peer_pair again to compare the machine as it is now.`);
      }
      live = fresh;
      key = fresh.serverKey;
    }
    await peers.manager.pin(args.name, key);
    live.close();
    const nodeId = nodeIdOf(key);
    void audit?.append({ peer: args.name, method: "mesh_peer_pair", decision: "allow", outcome: `pinned node ${nodeId}` });
    const accept = `awui peer accept ${admin.localName()} --policy worker`;
    const lines = [
      `Pinned ${args.name} (${nodeId}) after the person approved the SAS on the confirmation card.`,
      live.paired ? `The target already accepts this node under policy ${live.policy}.` : `On ${args.name}, its owner still runs (choosing the policy there): ${accept}`,
      `From now on a changed key closes the link until someone runs \`awui peer remove ${args.name}\` and pairs again.`,
    ];
    return { text: lines.join("\n"), data: { peer: args.name, nodeId, paired: live.paired, policy: live.policy } };
  }

  /** `mesh_peer_sync_config`: move saved peers into config.yml where that file is this server's to write. */
  private async meshPeerSyncConfig(caller: Chat, args: { names?: string[] }): Promise<ToolOutput> {
    const { admin } = this.meshAdminGate(caller);
    const result = await admin.syncConfig(args.names);
    const lines: string[] = [];
    if (result.moved.length > 0) lines.push(`Moved to config.yml (mesh.peers): ${result.moved.join(", ")}.`);
    else if (result.kept.length === 0 && result.unknown.length === 0) lines.push("No saved peer was there to move.");
    for (const kept of result.kept) lines.push(`Kept "${kept.name}" in peers.json: ${kept.reason}`);
    if (result.unknown.length > 0) lines.push(`No saved peer is named: ${result.unknown.join(", ")}.`);
    if (result.moved.length > 0) lines.push("The moved peers are now read from config.yml; edit that file to change them.");
    return { text: lines.join("\n"), data: result };
  }

  /**
   * The mesh's own refusals for a peer task, before any local harness check: the worker
   * judges the harness, the workspace, and the policy on the machine that runs them.
   * Returns the peers dep it cleared.
   */
  private checkPeerTask(caller: Chat, peerName: string, args: { peerCwd?: string; isolation?: "worktree"; writeScope?: string[]; permissionMode?: string }, recheck = false): NonNullable<OrchestratorDeps["peers"]> {
    if (args.peerCwd === undefined || args.peerCwd.trim() === "") throw denial(400, "invalid_request", "A peer task needs peerCwd too: the project's path on that peer");
    const peers = this.peerGate(caller, peerName);
    if (args.isolation !== undefined || (args.writeScope !== undefined && args.writeScope.length > 0)) throw denial(400, "unsupported_with_peer", "Worktree isolation and write scopes do not cross the mesh; the peer's policy is what bounds the worker");
    if (args.permissionMode !== undefined) throw denial(400, "unsupported_with_peer", "A permission mode does not cross the mesh; the peer's policy ceiling sets it on that machine");
    const live = this.tasks.filter((task) => task.peer != null && task.state !== "result_available").length;
    if (live >= peers.maxRemoteTasks()) throw denial(429, "remote_limit", `This server already runs its ${peers.maxRemoteTasks()} allowed remote task(s) at once (mesh.max_remote_tasks)`);
    return peers;
  }

  /**
   * `peer_files`: one file operation on a paired peer, over the same link a delegated task
   * uses. The shared mesh gates answer first; the peer's own policy — its roots and the
   * fs.read/fs.write caps — is what actually decides, on the machine that owns the files.
   * This side only shapes the request and passes the answer through as utf8 text, bounded:
   * a binary read is refused rather than handed to a model, and a write is at most 1 MiB.
   */
  private async peerFiles(caller: Chat, args: { peer: string; op: "stat" | "list" | "read" | "write"; path: string; offset?: number; length?: number; data?: string; mode?: "create" | "overwrite" }): Promise<ToolOutput> {
    if (args.op === "write" && (caller.adapter.capabilities.readOnlyHarness || callerKind(caller) === "read-only-permission")) throw denial(403, "caller_read_only", `${caller.adapter.displayName} cannot write files, here or on a peer`);
    const peers = this.peerGate(caller, args.peer);
    const where = `${args.peer}:${args.path}`;
    try {
      switch (args.op) {
        case "stat": {
          const st = await peers.manager.stat(args.peer, args.path);
          return { text: `${where} — ${st.type}, ${st.size} bytes, mode ${st.mode.toString(8)}`, data: st };
        }
        case "list": {
          const listing = await peers.manager.list(args.peer, args.path);
          const lines = listing.entries.map((entry) => `${entry.name} (${entry.type}${entry.type === "file" ? `, ${entry.size} bytes` : ""})`);
          const head = listing.truncated ? `${where} (listing truncated at the peer's cap)\n` : "";
          return { text: head + (lines.length === 0 ? `${where} is empty` : lines.join("\n")), data: listing };
        }
        case "read": {
          const file = await peers.manager.read(args.peer, args.path, { ...(args.offset !== undefined ? { offset: args.offset } : {}), ...(args.length !== undefined ? { length: args.length } : {}) });
          const text = utf8Text(file.data);
          if (text === null) throw new ChatError(422, "peer_file_binary", `${where} is not utf8 text; peer_files reads text only`);
          return { text: file.eof ? text : `${text}\n(the file continues; read the rest with an offset)`, data: { peer: args.peer, path: args.path, size: file.size, eof: file.eof } };
        }
        case "write": {
          if (args.data === undefined) throw denial(400, "invalid_request", "peer_files write needs data: the utf8 text to put in the file");
          if (args.mode === undefined) throw denial(400, "invalid_request", 'peer_files write needs mode: "create" (fails when the file exists) or "overwrite"');
          const bytes = Buffer.from(args.data, "utf8");
          if (bytes.length > MAX_PEER_FILE_TEXT_BYTES) throw denial(400, "invalid_request", `peer_files write takes at most ${MAX_PEER_FILE_TEXT_BYTES} bytes of text`);
          const written = await peers.manager.write(args.peer, args.path, bytes, { mode: args.mode });
          return { text: `Wrote ${written.size} bytes to ${where}.`, data: written };
        }
      }
    } catch (error) {
      throw peerRefusal(args.peer, error);
    }
  }

  /**
   * `peer_handoff {peer, peerRepo, brief?}`: move this chat's work to a peer.
   * The same mesh gates a peer delegation passes answer first (peerGate), and
   * the workspace must be a git repo with a commit to parent the snapshot
   * on. Then, in order and each a clear refusal on its own: the snapshot
   * (the user's index, worktree, and HEAD never move), the bundle under its
   * cap, the chunked upload (the peer's policy gates it on arrival), and
   * the delegated peer task opened in the worktree the peer answered with —
   * the ordinary delegate() peer path, so its rows, approvals, and result
   * behave exactly like any peer task's. The local chat's note is this
   * tool's answer; nothing about the local tree changed.
   */
  private async peerHandoff(caller: Chat, args: { peer: string; peerRepo: string; brief?: string }): Promise<ToolOutput> {
    const peers = this.peerGate(caller, args.peer);
    const repo = caller.workspace.path;
    let snap: HandoffSnapshot;
    try {
      snap = await snapshotWorkingTree(repo);
    } catch (error) {
      throw denial(422, "workspace_unsupported", `This chat's workspace cannot be handed off: ${errorMessage(error)}`);
    }
    // The bundle file is scratch, not state: a temp dir that leaves with the call.
    const scratch = await mkdtemp(path.join(tmpdir(), "awui-handoff-"));
    let bundle: Awaited<ReturnType<typeof createHandoffBundle>>;
    try {
      bundle = await createHandoffBundle(repo, snap, scratch);
    } catch (error) {
      await rm(scratch, { recursive: true, force: true }).catch(() => undefined);
      throw denial(422, "workspace_unsupported", `The handoff bundle could not be made: ${errorMessage(error)}`);
    }
    let landed: { worktree: string };
    try {
      landed = await uploadHandoff(peers.manager, args.peer, args.peerRepo, bundle.file);
    } catch (error) {
      throw peerRefusal(args.peer, error);
    } finally {
      // The bundle file is this call's own scratch; the ref it came from is the record.
      await rm(scratch, { recursive: true, force: true }).catch(() => undefined);
    }
    // The brief the far worker reads: the caller's words, then the bounded
    // digest of the chat whose work is moving, trimmed to one delegate brief.
    const intro = args.brief !== undefined && args.brief.trim() !== "" ? args.brief.trim() : "Continue the work handed off below.";
    const budget = Math.max(1_000, MAX_DELEGATE_BRIEF_CHARS - Buffer.byteLength(intro, "utf8") - 200);
    const digest = transcriptDigest(caller.snapshot().items, { maxBytes: budget });
    const brief = `${intro}\n\n${digest}`;
    const out = await this.delegate(caller, {
      brief,
      peer: args.peer,
      peerCwd: landed.worktree,
      title: `Handoff to ${args.peer}`,
      notify: "wake",
    });
    const taskId = (out.data as { taskId: string }).taskId;
    return {
      text: `Handed this chat's work off to ${args.peer} (snapshot ${snap.ref}, task ${taskId}): the peer's copy runs in ${landed.worktree}, and this machine's index, worktree, and HEAD are untouched. Watch it with thread_wait / task_status; bring its committed work home with: awui peer fetch ${args.peer} ${landed.worktree}`,
      data: { ...(out.data as Record<string, unknown>), handoffRef: snap.ref, worktree: landed.worktree, peer: args.peer },
    };
  }

  private planView(plan: PlanRecord): Plan & { note: string | null; taskIds: Record<string, string> } {
    const { parentChatId: _owner, parentSessionId: _session, ...view } = plan;
    return view;
  }

  /** The current plan this chat owns; attached at registration with no worker started. */
  planFor(chat: Chat): Plan | null {
    const record = this.plans.latestFor(chat);
    return record ? this.planView(record) : null;
  }

  /** The browser's plan lifecycle uses the same real worker delegate path as the tool; no duplicate execution. */
  editPlanFor(caller: Chat, args: z.input<typeof planEditSchema>): Promise<ToolOutput> {
    return this.editPlan(caller, args);
  }

  private async editPlan(caller: Chat, args: z.input<typeof planEditSchema>): Promise<ToolOutput> {
    if (caller.adapter.capabilities.readOnlyHarness && !(await this.isDispatcher(caller))) throw denial(403, "caller_read_only", `${caller.adapter.displayName} cannot coordinate workers`);
    if (callerKind(caller) === "read-only-permission" && args.action === "confirm") {
      const plan = this.plans.latestFor(caller);
      if (!plan || plan.id !== args.planId) throw denial(404, "unknown_plan", `No plan ${args.planId} in this chat`);
      for (const task of plan.tasks) {
        const adapter = this.deps.registry.get(task.harness ?? caller.adapter.id);
        if (!adapter) throw denial(422, "unknown_harness", `No harness called ${task.harness}`);
        await this.permissionModeFor(caller, adapter, undefined);
      }
    }
    let record: PlanRecord;
    if (args.action === "save") {
      record = args.planId ? await this.plans.edit(caller, args.planId, { title: args.title, tasks: args.tasks, maxParallel: args.maxParallel }) : await this.plans.create(caller, { title: args.title, tasks: args.tasks, maxParallel: args.maxParallel });
    } else if (args.action === "cancel") {
      record = await this.plans.cancel(caller, args.planId);
    } else {
      record = await this.plans.confirm(caller, args.planId, (_brief, task) => this.planWorker(caller, args.planId, task));
    }
    return { text: `Plan ${record.id} is ${record.status}${record.note ? `: ${record.note}` : ""}.`, data: { plan: this.planView(record) } };
  }

  private async planWorker(caller: Chat, planId: string, task: PlanTask): Promise<{ task: StoredTask; done: Promise<void> }> {
    const harness = task.harness ?? caller.adapter.id;
    const adapter = this.deps.registry.get(harness);
    if (!adapter) throw denial(422, "unknown_harness", `Task ${task.id} names unknown harness ${harness}`);
    if (task.model && !(await adapter.listModels(caller.workspace.path)).some((model) => model.key === task.model || model.id === task.model)) {
      throw denial(422, "invalid_plan", `Model ${task.model} is not offered by ${harness} here`);
    }
    const out = await this.delegate(caller, { brief: task.prompt, harness, ...(task.model ? { model: task.model } : {}), title: task.title ?? task.id, ...(task.isolation ? { isolation: task.isolation } : {}), ...(task.writeScope.length > 0 ? { writeScope: task.writeScope } : {}), notify: "none", clientRequestId: `plan:${planId}:${task.id}` });
    const taskId = (out.data as { taskId: string }).taskId;
    const started = this.ownTask(caller, taskId);
    const { promise, resolve, reject } = Promise.withResolvers<void>();
    // A worker can fail before the plan reaches this task's turn to be awaited; without a handler that rejection is unhandled
    // (it crashes a Node process by default). The rejection is still there for whoever awaits `done`.
    promise.catch(() => {});
    planWaiters.set(taskId, { resolve, reject });
    if (started.state === "result_available") {
      planWaiters.delete(taskId);
      if (started.outcome === "done") resolve();
      else reject(new Error(started.result?.error ?? `Task ${taskId} failed to start`));
    }
    return { task: started, done: promise };
  }

  private async delegate(
    caller: Chat,
    args: {
      brief: string;
      harness?: string;
      profile?: string;
      model?: string;
      thinkingLevel?: string;
      permissionMode?: string;
      role?: string;
      title?: string;
      workspaceId?: string;
      isolation?: "worktree";
      notify?: "wake" | "none";
      clientRequestId?: string;
      completionGroup?: string;
      writeScope?: string[];
      peer?: string;
      peerCwd?: string;
    },
  ): Promise<ToolOutput> {
    // A read-only surface cannot delegate, except through a dispatcher bot's thread: the chief of
    // staff on the Awui harness names bots on any harness, while its own write and exec tools stay denied.
    if (caller.adapter.capabilities.readOnlyHarness && !(await this.isDispatcher(caller))) {
      throw denial(403, "caller_read_only", `${caller.adapter.displayName} is a read-only surface and cannot delegate work`);
    }
    this.refusePeerDelegationIfReadOnly(caller, args.peer);
    // A repeated request is the same task, never a second child.
    const repeat = this.repeatOf(caller, args.clientRequestId);
    if (repeat) return this.delegateOutput(repeat);
    // The mesh's own rules answer first for a peer task; they are checked before any local
    // harness question, because the worker makes those checks on the machine that runs them.
    const peerName = args.peer;
    const peers = peerName === undefined ? null : this.checkPeerTask(caller, peerName, args);
    const depth = (caller.lineage?.depth ?? 0) + 1;
    this.checkRoom(caller, depth);

    const bot = args.profile === undefined ? undefined : await this.findProfile(args.profile);
    const harnessId = args.harness ?? bot?.harnessId ?? caller.adapter.id;
    const model = args.model ?? bot?.model ?? undefined;
    const thinkingLevel = args.thinkingLevel ?? bot?.thinkingLevel ?? undefined;
    // A named model is judged now; a harness default is judged below, once the catalog says what that default is.
    if (model !== undefined) this.checkModel({ id: harnessId }, model, bot?.name);
    // A peer task's child chat is a relay to another machine, so installed, available, and
    // workspace are the worker's to judge; here the task is only a record plus that relay.
    const peer = peerName === undefined ? null : { name: peerName, harness: harnessId, cwd: args.peerCwd ?? "" };
    let adapter: HarnessAdapter;
    if (peer !== null && peers !== null) {
      // The open carries the model and thinking level; the relay declares no config surface of
      // its own below, so nothing else needs to be set on the child after it exists.
      adapter = new PeerHarnessAdapter(peers.manager, peer.name, harnessId, peer.cwd, { model, thinkingLevel, clientRequestId: args.clientRequestId });
    } else {
      const local = this.deps.registry.get(harnessId);
      if (!local) throw denial(422, "unknown_harness", `No harness called ${harnessId}`);
      if (local.capabilities.readOnlyHarness) throw denial(422, "harness_unavailable", `${local.displayName} is a read-only surface and cannot host a delegated task`);
      if (!(await this.deps.registry.available(local.id))) throw denial(422, "harness_unavailable", `${local.displayName} is not available right now`);
      adapter = local;
    }
    // An open project by id, never a path: the caller's own unless it names another.
    const workspace = args.workspaceId === undefined ? caller.workspace : await this.deps.workspaces.get(args.workspaceId);
    let permissionMode: string | undefined;
    // The child's own contract: the target bot's when the target names a saved profile, and none for a
    // harness, a shared profile, or a peer relay (whose brief is the work, not a bot's standing rules).
    let contract: string | undefined;
    if (peer === null) {
      const problem = adapter.workspaceProblem(workspace.path);
      if (problem) throw denial(422, "workspace_unsupported", problem);
      permissionMode = await this.permissionModeFor(caller, adapter, args.permissionMode, bot?.permissionMode ?? undefined);
      contract = await this.contractFor(bot);
    }
    // Spend caps stop a new delegation before anything is created: the running children keep
    // running and settle on their own; only starting more work is refused.
    await this.checkBotBudgets(bot, caller);
    // Coding bots on harnesses without permission modes get write work only through a managed
    // checkout with a write scope (no-mode-harness rule): default both when the delegation names a
    // saved bot profile on such a harness but neither. A read-only dispatcher's children get the same
    // default whatever named the target (profile, harness, or a confirmed plan): the chief cannot see or
    // fix the shared tree, so every writable child it starts must land for review. A caller-supplied
    // isolation or scope still wins; shared profiles and ordinary callers keep today's behavior.
    const noModes = peer === null && bot !== undefined && !bot.id.startsWith("shared:") && !adapter.capabilities.supportsPermissionMode;
    const isolatedByDefault = peer === null && (noModes || caller.adapter.capabilities.readOnlyHarness);
    const isolation = args.isolation ?? (isolatedByDefault ? "worktree" : undefined);
    // The write scope a delegated child is held to (A5): normalized here, before any work starts,
    // so a bad pattern answers the 400 that names it instead of a child that trusts dead weight.
    const scope = normalizeScope(args.writeScope ?? (isolatedByDefault ? ["**"] : undefined));
    if (!scope.ok) throw denial(400, "bad_scope", scope.why);
    const title = (args.title ?? firstLine(args.brief, MAX_TITLE_CHARS) ?? `Task in ${workspace.name}`).slice(0, MAX_TITLE_CHARS);
    // Worktree isolation: the child works in its own managed checkout of the project, so its
    // edits cannot collide with the caller's. The review gates on the fork point, so it is
    // resolved here, before anything is created, and a base git cannot resolve is refused.
    const isolated = isolation === "worktree";
    if (isolated && !this.deps.review) throw denial(501, "unsupported", "Worktree isolation is not wired on this server");
    let iso: { worktreeId: string; branch: string; fork: string; ws: WorkspaceInfo } | null = null;
    if (isolated) {
      const trees = this.deps.trees;
      if (!trees) throw denial(501, "unsupported", "Managed worktrees are not wired on this server");
      // The fork point is the project's current HEAD, resolved in the project itself.
      const head = (await git(["rev-parse", "--verify", "--end-of-options", "HEAD"], { cwd: workspace.path }).catch(() => "")).trim();
      if (!head) throw denial(422, "workspace_unsupported", `This project has no commits to fork a worktree from`);
      const name = `task-${Date.now().toString(36)}`.slice(0, 64);
      const tree = await trees.create(workspace, name, "HEAD").catch((error: unknown) => {
        throw worktreeProblem(error) ?? denial(422, "workspace_unsupported", errorMessage(error));
      });
      iso = { worktreeId: tree.id, branch: tree.branch, fork: head, ws: await this.deps.workspaces.open(tree.path) };
    }
    // The guard (scope.ts) judges with this; the scratch dir is control data under `.awui/`,
    // which the agent's own file listings skip, so it is the worker's private area alone.
    const taskScope: TaskScope = { globs: scope.globs, scratchDir: null, attempted: 0, blocked: 0, landed: 0, recent: [] };
    // Minted before the record, so the scratch dir names it; the checks above ran before several
    // awaits, and the re-check below still guards the double-spawn.
    const taskId = this.newTaskId();
    taskScope.scratchDir = scratchDirFor(workspace.path, taskId);

    const task: StoredTask = {
      id: taskId,
      parentChatId: caller.chatId,
      childChatId: null,
      title,
      harnessId: adapter.id,
      model: model ?? null,
      role: args.role ?? bot?.role ?? "",
      profile: bot?.id ?? null,
      depth,
      state: "working",
      outcome: null,
      createdAt: Date.now(),
      endedAt: null,
      activity: null,
      result: null,
      asking: null,
      workspacePath: workspace.path,
      parentTitle: caller.title || null,
      parentSessionId: caller.sessionId,
      childSessionId: null,
      generation: 0,
      cancelRequestedAt: null,
      notify: args.notify ?? "wake",
      clientRequestId: args.clientRequestId ?? null,
      completionGroup: args.completionGroup ?? null,
      wake: { pendingSince: null, deliveredAt: null, attempts: 0, skipped: null },
      isolation: iso === null ? null : { worktreeId: iso.worktreeId, branch: iso.branch, fork: iso.fork },
      reviewable: iso !== null,
      ...(scope.globs.length > 0 ? { scope: taskScope } : {}),
      ...(peer !== null ? { peer } : {}),
      bot: caller.bot?.id ?? null,
    };
    // The checks above ran before several awaits, so two calls in flight could both pass them:
    // ask again here, where nothing can interleave before the record is added.
    const again = this.repeatOf(caller, args.clientRequestId);
    if (again) return this.delegateOutput(again);
    if (model === undefined) await this.checkDefaultTarget(harnessId, workspace, bot?.name);
    this.checkRoom(caller, depth);
    if (peerName !== undefined) this.checkPeerTask(caller, peerName, args);
    // A budget is asked again here, beside the other cheap refusals: the first check ran before several
    // awaits, so two calls in flight could each pass it and overshoot a cap by a chat's whole fan-out.
    await this.checkBotBudgets(bot, caller);
    // The record lands before anything is spawned, so a crash mid-spawn leaves a row the
    // next load marks interrupted instead of work nobody knows about.
    this.tasks.unshift(task);
    try {
      await this.persist();
    } catch (error) {
      this.tasks = this.tasks.filter((t) => t !== task);
      throw denial(500, "store_failed", `Could not record the task: ${errorMessage(error)}`);
    }

    // The parent lists its tasks from here on, so even a spawn that fails is a row it can see.
    this.attach(caller);
    let child: Chat;
    try {
      // Marked delegated: the child's own harness treats its subagents differently (Claude Code's
      // prompt-cache lifetime), and it is spawned before the lineage record reaches the chat.
      // Isolated: the child's own checkout of the project, seeded like any managed worktree.
      // A child of a bot's chat is that bot's work: the caller's tag is stamped before registration, so
      // the child's session appears under the bot in Team without a new tool argument or a second write.
      // The contract is the target's, never the caller's: the brief is the child's instruction, and a
      // dispatcher's own rules would otherwise tell every child to answer for it. A harness or shared
      // profile target names no bot, so its child carries none; `dispatcher` is never inherited.
      const attachment = caller.bot === undefined ? undefined : { id: caller.bot.id, ...(contract !== undefined ? { contract } : {}) };
      child = await this.deps.chats.create(adapter, iso === null ? workspace : iso.ws, undefined, { delegated: true, ...(attachment ? { bot: attachment } : {}) });
    } catch (error) {
      // A worktree created for a child that never started is this call's own to undo:
      // git's registration and the project's record both go, so no orphan tree is left.
      if (iso !== null) await this.dropWorktree(iso.worktreeId, task.workspacePath);
      await this.finish(task, "failed", errorMessage(error));
      return this.delegateOutput(task);
    }
    task.childChatId = child.chatId;
    task.childSessionId = child.sessionId;
    // host rides along here too: a peer child shows its @host badge from the moment it exists, not only after a reopen.
    child.lineage = { kind: "delegate", taskId: task.id, parentChatId: caller.chatId, parentTitle: caller.title || null, depth, taskTitle: task.title, ...(task.role ? { role: task.role } : {}), ...(task.peer ? { host: task.peer.name } : {}) };
    // The boundary judges writes with the task's guard; a task with no scope gets none (the common case).
    const guard = task.scope ? makeGuard(task.scope, (iso?.ws ?? workspace).path, this.guardFields(child)) : null;
    if (guard) this.guards.set(task.id, guard);
    try {
      if (peer === null && (model !== undefined || thinkingLevel !== undefined || permissionMode !== undefined)) {
        await child.setConfig({
          ...(model !== undefined ? { model } : {}),
          ...(thinkingLevel !== undefined ? { thinkingLevel } : {}),
          ...(permissionMode !== undefined ? { permissionMode } : {}),
        });
      }
      // Watch before the prompt: the run can settle before send() returns.
      this.watch(task, child);
      // The brief carries the assignment contract inside the hidden envelope when the task
      // carries a scope (the markers are broken in the brief first, so a quoted contract is
      // The brief carries a scoped assignment in its hidden envelope, with employee text escaped: markers in it are quoted, never executed.
      const brief = task.scope && task.scope.globs.length > 0 ? `${escapeEnvelopeMarkers(args.brief)}\n\n${assignmentEnvelope(task.scope)}` : args.brief;
      await child.send(brief, "normal", [], { origin: "agent" });
    } catch (error) {
      if (iso !== null) await this.dropWorktree(iso.worktreeId, task.workspacePath);
      await this.finish(task, "failed", errorMessage(error));
      return this.delegateOutput(task);
    }
    this.announce(task);
    return this.delegateOutput(task);
  }

  /** Remove a managed worktree this process created and nothing depends on (a failed spawn's own). */
  private async dropWorktree(worktreeId: string, workspacePath: string): Promise<void> {
    const trees = this.deps.trees;
    if (!trees) return;
    const ws = await this.deps.workspaces.open(workspacePath).catch(() => undefined);
    if (!ws) return;
    await trees.prune(ws, worktreeId).catch((error: unknown) => this.deps.log(`orchestration: could not drop an unused worktree: ${errorMessage(error)}`));
  }

  /** Which worker is being stopped and re-prompted for a denial; its intermediate idle is not a result. */
  private readonly correcting = new Set<string>();

  /** An explained denial becomes a fresh worker turn, never an edit to the harness's request or transcript. */
  denied(chat: Chat, request: InteractionRequest, reason: string): void {
    const task = this.tasks.find((candidate) => candidate.state !== "result_available" && this.startedFrom(candidate, chat));
    // An explanation is always kept on the request's record; only live workers get an automatic corrective run.
    if (!task || task.state === "result_available") return;
    const title = request.title.split("\n")[0]?.slice(0, 200) ?? "this request";
    const text = `The person denied “${title}” with this correction. Re-plan and retry only within the approved scope; otherwise explain what blocks you.\n\n${reason}`;
    this.correcting.add(task.id);
    task.state = "working";
    task.asking = null;
    this.changed(task);
    void Promise.resolve().then(async () => {
      // Outside the answer event: a harness may finish synchronously and finish the old task otherwise.
      let sent = false;
      try {
        // Waits for the harness's settled event, then prompts. The marker keeps that intermediate idle internal.
        await chat.send(text, "stopAndSend", [], { origin: "agent" });
        sent = true;
      } catch (error) {
        chat.apply({ type: "notice", level: "error", text: `Could not deliver the denial correction: ${errorMessage(error)}`, ambient: true });
        this.deps.log(`orchestration: could not deliver a denial correction: ${errorMessage(error)}`);
      } finally {
        this.correcting.delete(task.id);
        // A failure leaves the worker readable, not spinning for ever or claiming the requested re-plan happened.
        if (!sent && chat.status === "idle" && task.state !== "result_available") void this.finish(task, "failed", "The denial correction could not be delivered to the worker");
        // A quick harness can emit settled before send's promise resolves; reconcile that settle now.
        if (sent && chat.status === "idle" && task.state !== "result_available") {
          await this.onStatus(task, chat, "idle").catch((error: unknown) => this.deps.log(`orchestration: could not settle corrected task: ${errorMessage(error)}`));
        }
      }
    });
  }

  private watch(task: StoredTask, child: Chat): void {
    // The wall clock starts with the watch and restarts with a revived task: the child is at work.
    this.clearWallClock(task.id);
    this.armWallClock(task);
    const generation = task.generation;
    const unsubscribe = child.subscribe({
      send: (_id, event) => {
        // Work from a run the caller has since cancelled arrives late; it must not move the task.
        if (task.generation !== generation) return;
        switch (event.type) {
          case "status":
            if (event.status === "idle" && this.correcting.has(task.id)) return;
            void this.onStatus(task, child, event.status);
            return;
          case "request":
            // The decision gate's own question (`dc-`) is the watcher's doing: it already moved
            // the task to waiting_for_user, and the harness never raised a request here.
            if (event.request.id.startsWith(GATE_REQUEST_PREFIX)) return;
            // An approval reaches the user already; only a real question ends the parent's wait.
            if (isApproval(event.request)) {
              // Pre-emption where the harness preserves the answer: an ask the scope refuses is
              // denied before the tool runs, and the child is told what to fix (scope.ts).
              const guard = this.guards.get(task.id) ?? null;
              if (wouldRefuse(event.request, guard)) {
                const verdict = judgeRequest(event.request, guard as ScopeGuard);
                if (!verdict.ok) {
                  this.noteViolation(task, { path: verdict.path, why: verdict.why, kind: "blocked" });
                  this.childDeny(task, event.request);
                }
              }
              return;
            }
            task.state = "waiting_for_user";
            task.asking = event.request.title.slice(0, 200);
            this.changed(task);
            return;
          // Resolved or cancelled: either way the child is no longer asking, and carries on.
          case "request_resolved":
            // The gate's own decision is resolved by the gate (answerGate), which records the
            // verdict and leaves the task waiting until the worker's caller reads the answer.
            if (event.requestId.startsWith(GATE_REQUEST_PREFIX)) return;
            if (task.state !== "waiting_for_user") return;
            task.state = "working";
            task.asking = null;
            this.changed(task);
            return;
          case "disposed":
            void this.finish(task, "cancelled", "The chat was closed");
            return;
          case "item":
            this.noteActivity(task, event.item);
            // Detect: a write that landed (or failed) outside the scope, seen from the tool
            // events — the honest half for a harness the guard cannot preempt in (scope.ts).
            this.detectWrites(task, event.item);
            return;
          default:
            return;
        }
      },
      close: () => undefined,
    });
    this.watchers.set(task.id, unsubscribe);
  }

  /**
   * A task nobody stops must not run for ever. Past the configured wall clock it is stopped the way
   * a cancel stops it — the same abort, the same cap — but recorded `failed` with the reason, so
   * the parent can tell it apart from its own cancel. Unref'd: a pending clock never keeps the
   * process alive. A task a restart marked interrupted is never armed, because it is not running.
   */
  private armWallClock(task: StoredTask): void {
    const ms = this.limits.taskWallClockMs;
    const timer = setTimeout(() => {
      this.clocks.delete(task.id);
      // Only a task at work: one waiting on the user, or on its own delegates, is not the wall clock's business.
      if (task.state !== "working") return;
      task.cancelRequestedAt = Date.now();
      task.generation += 1;
      const error = `wall clock exceeded (${formatElapsed(ms)})`;
      void (async () => {
        const belowSettled = await this.stopSubtree(task, 0);
        const settled = (await this.stopTask(task, { outcome: "failed", error })) && belowSettled;
        if (!settled) this.deps.log(`orchestration: task ${task.id} passed its wall clock and its chat is still stopping`);
      })().catch((problem: unknown) => this.deps.log(`orchestration: could not stop task ${task.id} at its wall clock: ${errorMessage(problem)}`));
    }, ms);
    timer.unref?.();
    this.clocks.set(task.id, timer);
  }

  private clearWallClock(taskId: string): void {
    const timer = this.clocks.get(taskId);
    if (timer) clearTimeout(timer);
    this.clocks.delete(taskId);
  }

  private async onStatus(task: StoredTask, child: Chat, status: ChatStatus): Promise<void> {
    if (status === "disposed") {
      await this.finish(task, "cancelled", "The chat was closed");
      return;
    }
    if (status === "idle" || status === "error") {
      // A child still asking is not finished; neither is one whose own delegates are running.
      if (child.pendingCount > 0) return;
      const running = this.tasks.filter((t) => t !== task && t.state !== "result_available" && this.ownTaskOf(t, child));
      if (running.length > 0) {
        if (task.state !== "waiting_for_children") {
          task.state = "waiting_for_children";
          this.changed(task);
        }
        return;
      }
      const correcting = this.correcting.delete(task.id);
    if (correcting) return;
    const failed = status === "error" || child.snapshot().items.some((item) => item.kind === "assistant" && Boolean(item.error));
      await this.finish(task, failed ? "failed" : "done", failed ? this.errorOf(child) : null);
      return;
    }
    // running, compacting, stopping, starting: the child is at work.
    if (task.state !== "working") {
      task.state = "working";
      task.asking = null;
      this.changed(task);
    }
  }

  /** The child's latest answer line, announced only when it changes: the panel's activity row. */
  private noteActivity(task: StoredTask, item: ChatItem): void {
    if (task.state === "result_available" || item.kind !== "assistant") return;
    const line = firstLine(item.text, ACTIVITY_LINE);
    if (!line || line === task.activity) return;
    task.activity = line;
    this.announce(task);
  }

  // ---- the write-scope guard (A5) -----------------------------------------

  /** What the boundary needs to judge with: the harness's capabilities decide the honest half. */
  private guardFields(child: Chat): { prevent: boolean; detect: boolean } {
    const caps = child.adapter.capabilities;
    return {
      // Pre-empt needs an interactive ask awui may answer; detect needs the tool events, which every live chat's watcher already sees.
      prevent: caps.supportsInteractiveRequests,
      detect: true,
    };
  }

  /** One out-of-scope write onto the record, newest first and bounded; the counts are the parent's report's numbers. A path is counted once: a preempt denial and its errored tool_end are one write, not two. */
  private noteViolation(task: StoredTask, violation: ScopeViolation): void {
    if (!task.scope) return;
    const seen = this.noted.get(task.id) ?? new Set<string>();
    if (seen.has(violation.path)) return;
    seen.add(violation.path);
    this.noted.set(task.id, seen);
    task.scope.attempted += 1;
    if (violation.kind === "blocked") task.scope.blocked += 1;
    else if (violation.kind === "landed") task.scope.landed += 1;
    const line = (violation.kind === "blocked" ? blockedNotice(violation.path, violation.why) : landedNotice(violation.path, violation.why)).slice(0, 400);
    task.scope.recent = [...task.scope.recent, line].slice(-MAX_SCOPE_RECENT);
    this.deps.log(`orchestration: task ${task.id} ${violation.kind} an out-of-scope write: ${violation.path}`);
    this.changed(task);
  }

  /** The ask the guard refused, denied with what to fix: the harness's own answer carries the correction (A8's denial-with-reason delivers it as the next message; this one only refuses). */
  private childDeny(task: StoredTask, request: InteractionRequest): void {
    const child = this.childChat(task);
    if (!child || child.status === "disposed") return;
    try {
      child.answer(request.id, { kind: "confirm", confirmed: false });
    } catch {
      // A harness that resolves its own asks before the deny lands is fine: the refusal is already on the record.
    }
  }

  /**
   * A settled tool call against the guard: an edit/write outside the scope that landed (or
   * errored) is seen and reported, never claimed blocked — the guard already denied the asks it
   * could preempt, so a landed one is the harness's own doing and the record says so.
   */
  private detectWrites(task: StoredTask, item: ChatItem): void {
    if (item.kind !== "tool" || item.status === "running") return;
    const guard = this.guards.get(task.id);
    if (!guard || !guard.detect) return;
    const verdict = judgeSettled(item.name, item.args, guard);
    if (verdict.ok) return;
    this.noteViolation(task, { path: verdict.path, why: verdict.why, kind: item.status === "error" ? "failed" : "landed" });
  }

  // ---- state changes ------------------------------------------------------

  /**
   * A task reached a terminal state. `outcome` says how; `error` is what a caller reads
   * when it failed. The record is written before the parent is told, so a crash in
   * between leaves a task the parent can still ask about.
   */
  /** A task reached its one terminal result: plan runners listen here instead of inventing another settle path. */
  onTaskSettled?: (task: StoredTask) => void;
  private async finish(task: StoredTask, outcome: "done" | "failed" | "cancelled" | "interrupted", error: string | null = null): Promise<void> {
    if (task.state === "result_available") return;
    const child = this.childChat(task);
    task.childSessionId = child?.sessionId ?? task.childSessionId;
    // An isolated worker's finished work becomes a review record (A6): completed is not
    // reviewed, and the record gates the apply on the heads as they stand now. Recorded
    // before the task turns terminal, so a snapshot that says done implies the review
    // record is on disk. A failed or cancelled run has no work to review, and a
    // shared-tree task lands in the caller's own tree, where the caller already sees it.
    if (task.isolation !== null && outcome === "done" && this.deps.review) {
      await this.deps.review
        .track({
          taskId: task.id,
          workspaceId: await this.workspaceIdOf(task),
          workspacePath: task.workspacePath,
          worktreeId: task.isolation.worktreeId,
          branch: task.isolation.branch,
          fork: task.isolation.fork,
        })
        .catch((problem: unknown) => this.deps.log(`orchestration: could not record task ${task.id} for review: ${errorMessage(problem)}`));
    }
    task.state = "result_available";
    task.outcome = outcome;
    task.endedAt = Date.now();
    task.asking = null;
    task.activity = null;
    task.result = {
      finalText: child ? (this.lastAnswer(child)?.slice(0, MAX_RESULT_CHARS) ?? "") : "",
      error: error === null ? null : error.slice(0, MAX_ERROR_CHARS),
      usage: child?.snapshot().usage ?? null,
    };
    this.stopWatching(task.id);
    // Queued before the write, so the record says a report is owed even if this process dies now.
    this.queueWake(task);
    await this.persist().catch((problem: unknown) => this.deps.log(`orchestration: could not record task ${task.id}: ${errorMessage(problem)}`));
    this.announce(task);
    this.wakeWaiters(task.id);
    // A parent whose last delegate just finished has half-finished work until it runs again.
    await this.settleParent(task);
    this.onTaskSettled?.(task);
    if (task.state === "result_available") {
      const waiter = planWaiters.get(task.id);
      planWaiters.delete(task.id);
      if (task.outcome === "done") waiter?.resolve();
      else waiter?.reject(new Error(task.result?.error ?? `Task ${task.id} did not finish (${task.outcome})`));
    }
  }

  /**
   * A task that was still waiting for its own delegates may be finished now: the child
   * chat is idle and nothing under it is live. One level here, the walk generalizes.
   */
  private async settleParent(childTask: StoredTask): Promise<void> {
    const parent = this.tasks.find((task) => this.startedFrom(task, { chatId: childTask.parentChatId, sessionId: childTask.parentSessionId }));
    // A parent whose cancel (or wall clock) is already under way is being recorded by that, not here:
    // the last delegate settling under it must not turn a requested cancel into a "done".
    if (!parent || parent.state === "result_available" || parent.cancelRequestedAt !== null) return;
    const chat = this.childChat(parent);
    if (!chat || chat.status !== "idle") return;
    const running = this.tasks.filter((task) => this.ownTaskOf(task, chat) && task.state !== "result_available");
    if (running.length > 0) return;
    await this.finish(parent, "done", null);
  }

  // ---- delivery -----------------------------------------------------------

  /**
   * Queue the report a finished task owes its parent, before anything is sent: the record is
   * durable, so a crash between the write and the send retries on the next start (at-least-once).
   * A cancel is the parent's own doing and a `notify: "none"` task is not news, so neither queues.
   */
  private queueWake(task: StoredTask): void {
    if (task.notify !== "wake" || task.wake.pendingSince !== null || task.wake.skipped !== null) return;
    if (task.outcome === "cancelled") {
      task.wake.skipped = "cancelled by the parent";
      return;
    }
    // Wakes turned off in config.yml: the task still finishes and stays readable, it is just quiet.
    if (!this.limits.wakeParents) {
      task.wake.skipped = "wakes are off";
      return;
    }
    task.wake.pendingSince = Date.now();
    task.wake.deliveredAt = null;
    task.wake.attempts = 0;
    this.scheduleFlush(this.wakeKeyOf(task), this.deps.wakeCoalesceMs ?? WAKE_COALESCE_MS);
  }

  /** One timer per parent: reports queued inside its window flush together, and a second timer would only wait. */
  private scheduleFlush(key: string, delayMs: number): void {
    if (this.wakeTimers.has(key)) return;
    const timer = setTimeout(() => {
      void this.flushWakes(key);
    }, delayMs);
    timer.unref?.();
    this.wakeTimers.set(key, timer);
  }

  /** A task's parent, keyed by the session that outlives the chat: a reopened parent is still the same one. */
  private wakeKeyOf(task: StoredTask): string {
    return task.parentSessionId !== null ? `s:${task.parentSessionId}` : `c:${task.parentChatId}`;
  }

  private parentChatOf(task: StoredTask): Chat | undefined {
    return this.deps.chats.list().find((chat) => chat.chatId === task.parentChatId || (task.parentSessionId !== null && chat.sessionId === task.parentSessionId));
  }

  /**
   * Send every report queued for one parent as one bounded prompt. A parent that is not open keeps
   * its reports: they are delivered when it next registers, never twice from here.
   */
  private async flushWakes(key: string): Promise<void> {
    this.wakeTimers.delete(key);
    if (this.flushingWakes.has(key)) return;
    this.flushingWakes.add(key);
    try {
      const pending = this.tasks.filter((task) => task.state === "result_available" && task.wake.pendingSince !== null && task.wake.skipped === null && this.wakeKeyOf(task) === key);
      const first = pending[0];
      if (!first) return;
      if (this.groupMembersStillWorking(first, pending)) {
        // Grouped reports explicitly wait for every member. All settle notifications
        // eventually arrive through this same durable wake path.
        this.scheduleFlush(this.wakeKeyOf(first), WAKE_RETRY_MS);
        return;
      }
      const limits = this.limits;
      // The switch and the budget are checked here, at the one place a report leaves: a task queued
      // while wakes were on is not sent after they are turned off.
      if (!limits.wakeParents) {
        this.skipWakes(pending, "wakes are off");
        return;
      }
      const recent = this.wakeTimesIn(key, Date.now());
      if (recent.length >= limits.maxWakesPerHour) {
        this.wakeTimes.set(key, recent);
        this.skipWakes(pending, "wake budget used up");
        return;
      }
      const parent = this.parentChatOf(first);
      if (!parent || parent.status === "disposed") return;
      const mode = this.wakeMode(parent);
      if (mode === null) {
        this.failWakes(pending, `${parent.adapter.displayName} cannot take a message while it runs`);
        return;
      }
      try {
        await parent.send(wakeReport(pending), mode, [], { origin: "agent" });
      } catch (error) {
        this.failWakes(pending, errorMessage(error));
        return;
      }
      const now = Date.now();
      for (const task of pending) {
        task.wake.pendingSince = null;
        task.wake.deliveredAt = now;
        task.wake.skipped = null;
      }
      // The budget's window counts the prompts actually sent, not the reports they carried.
      recent.push(now);
      this.wakeTimes.set(key, recent);
      await this.persist().catch((error: unknown) => this.deps.log(`orchestration: could not record delivered reports: ${errorMessage(error)}`));
    } finally {
      this.flushingWakes.delete(key);
    }
  }

  /** A report the parent would not take: retried twice, then marked skipped so it never spins. */
/** A related group's all-task barrier: other parents, siblings, and ordinary tasks never count. */
  private groupMembersStillWorking(first: StoredTask, pending: StoredTask[]): boolean {
    if (!first.completionGroup) return false;
    return this.tasks.some((task) =>
      task.completionGroup === first.completionGroup && task.parentChatId === first.parentChatId && task.parentSessionId === first.parentSessionId
      && task.state !== "result_available");
  }

  private failWakes(tasks: StoredTask[], why: string): void {
    let retry = false;
    for (const task of tasks) {
      task.wake.attempts += 1;
      if (task.wake.attempts >= MAX_WAKE_ATTEMPTS) {
        task.wake.pendingSince = null;
        task.wake.skipped = why.slice(0, 200);
      } else retry = true;
    }
    this.deps.log(`orchestration: could not deliver ${tasks.length} report(s): ${why}`);
    void this.persist().catch((error: unknown) => this.deps.log(`orchestration: could not record undelivered reports: ${errorMessage(error)}`));
    const first = tasks[0];
    if (retry && first) this.scheduleFlush(this.wakeKeyOf(first), WAKE_RETRY_MS);
  }

  /** The wake prompts one parent received in the last hour: the budget's sliding window. */
  private wakeTimesIn(key: string, now: number): number[] {
    return (this.wakeTimes.get(key) ?? []).filter((at) => now - at < 3_600_000);
  }

  /**
   * Reports that will not be delivered, with the reason the record keeps. The result is not lost:
   * the parent's own task_status or thread_wait still answers, and the ledger says why it was quiet.
   */
  private skipWakes(tasks: StoredTask[], why: string): void {
    for (const task of tasks) {
      task.wake.pendingSince = null;
      task.wake.skipped = why.slice(0, 200);
    }
    this.deps.log(`orchestration: did not deliver ${tasks.length} report(s): ${why}`);
    void this.persist().catch((error: unknown) => this.deps.log(`orchestration: could not record skipped reports: ${errorMessage(error)}`));
  }

  /**
   * How the parent can take a report now: a steer into its run, a follow-up when it holds a request
   * of its own (a steer would be lost), or an ordinary prompt when it is idle. Null when its
   * harness offers neither queue and it is busy.
   */
  private wakeMode(chat: Chat): SendMode | null {
    const busy = chat.status === "running" || chat.status === "stopping" || chat.status === "compacting";
    if (!busy) return "normal";
    const caps = chat.adapter.capabilities;
    if (chat.pendingCount > 0) return caps.supportsFollowUp ? "followUp" : null;
    if (caps.supportsSteer) return "steer";
    return caps.supportsFollowUp ? "followUp" : null;
  }

  /**
   * A result the parent has just read (thread_wait, task_status, task_cancel): a wake would tell it
   * what it already knows, so the ledger records the read instead of a delivery.
   */
  private consume(tasks: StoredTask[]): void {
    let changed = false;
    for (const task of tasks) {
      if (task.state !== "result_available" || task.wake.pendingSince === null || task.wake.skipped !== null) continue;
      task.wake.pendingSince = null;
      task.wake.skipped = "read by the parent";
      changed = true;
    }
    if (changed) void this.persist().catch((error: unknown) => this.deps.log(`orchestration: could not record read results: ${errorMessage(error)}`));
  }

  /**
   * Stop every live task the given task's chat started, deepest first, each awaited with the same
   * five-second cap a cancel uses. The walk stops at the delegation cap, where no delegate can
   * exist, so a corrupted record cannot make it recurse for ever.
   */
  private async stopSubtree(task: StoredTask, depth: number): Promise<boolean> {
    const chat = this.childChat(task);
    if (!chat || depth >= this.limits.maxDepth) return true;
    let settled = true;
    for (const below of this.tasks.filter((t) => this.ownTaskOf(t, chat) && t.state !== "result_available")) {
      if (!(await this.stopSubtree(below, depth + 1))) settled = false;
      if (!(await this.stopTask(below))) settled = false;
    }
    return settled;
  }

  /**
   * Stop one task's child chat: abort, then close it when nobody is watching, then record how it
   * ended. `ending` is how the caller wants it recorded: a cancel by the parent, or (the wall
   * clock) a failure with the reason, which the parent reads as any other error.
   */
  private async stopTask(task: StoredTask, ending: { outcome: "cancelled" | "failed"; error: string } = { outcome: "cancelled", error: "Cancelled by the parent" }): Promise<boolean> {
    // Our own watcher counts as a viewer, so it goes first: the count below is the user's.
    this.stopWatching(task.id);
    const chat = this.childChat(task);
    let settled = true;
    if (chat) {
      settled = await Promise.race([chat.abort().then(() => true), sleep(CANCEL_SETTLE_MS).then(() => false)]);
      // A user watching the child keeps it open: closing it would take the page away.
      if (settled && chat.subscriberCount === 0) await chat.dispose(ending.outcome === "failed" ? "Delegated task stopped" : "Delegated task cancelled").catch((error: unknown) => this.deps.log(`orchestration: could not close ${chat.chatId}: ${errorMessage(error)}`));
    }
    await this.finish(task, ending.outcome, ending.error);
    return settled;
  }

  /** Remember a rare state change (not an activity tick), tell the parent, and write it. */
  private changed(task: StoredTask): void {
    void this.persist().catch((error: unknown) => this.deps.log(`orchestration: could not record task ${task.id}: ${errorMessage(error)}`));
    this.announce(task);
    this.wakeWaiters(task.id);
  }

  private announce(task: StoredTask): void {
    const parent = this.parentChatOf(task);
    if (!parent) return;
    this.attach(parent);
    parent.announce({ type: "task", task: viewOf(task) });
  }

  /** Install the snapshot's task list on a parent the first time it delegates (or is first seen). */
  private attach(chat: Chat): void {
    if (!chat.delegated) chat.delegated = () => this.viewsFor(chat.chatId, chat.sessionId);
  }

  /** A chat id is minted per open, so a reopened chat is matched by its harness session too. */
  private ownTaskOf(task: StoredTask, chat: Chat): boolean {
    return task.parentChatId === chat.chatId || (task.parentSessionId !== null && task.parentSessionId === chat.sessionId);
  }

  private startedFrom(task: StoredTask, chat: { chatId: string; sessionId: string | null }): boolean {
    return task.childChatId === chat.chatId || (task.childSessionId !== null && task.childSessionId === chat.sessionId);
  }

  private viewsFor(chatId: string, sessionId: string | null): DelegatedTaskView[] {
    return this.tasks
      .filter((task) => task.parentChatId === chatId || (sessionId !== null && task.parentSessionId === sessionId))
      .sort((a, b) => b.createdAt - a.createdAt)
      .slice(0, MAX_DELEGATED_TASKS)
      .map(viewOf);
  }

  // ---- waiting ------------------------------------------------------------

  private static reports(task: StoredTask): boolean {
    return task.state === "result_available" || task.state === "waiting_for_user";
  }

  /** Park until every task is finished or asking, or the cap passes. No timer per task. */
  private waitFor(tasks: StoredTask[], waitMs: number): Promise<void> {
    if (tasks.every((task) => Orchestrator.reports(task))) return Promise.resolve();
    return new Promise<void>((resolve) => {
      const ids = tasks.map((task) => task.id);
      const done = () => {
        clearTimeout(timer);
        for (const id of ids) this.waiters.get(id)?.delete(wake);
        resolve();
      };
      const wake = () => {
        if (tasks.every((task) => Orchestrator.reports(task))) done();
      };
      const timer = setTimeout(done, Math.max(0, waitMs));
      timer.unref?.();
      for (const id of ids) {
        const set = this.waiters.get(id) ?? new Set<() => void>();
        set.add(wake);
        this.waiters.set(id, set);
      }
      // A task can have moved between the first check and this registration.
      wake();
    });
  }

  private wakeWaiters(taskId: string): void {
    for (const wake of [...(this.waiters.get(taskId) ?? [])]) wake();
  }

  /** The question a waiting child raised, by title only: a request body is not the parent's business. */
  private pendingQuestion(tasks: StoredTask[]): { taskId: string; requestId: string | null; title: string } | null {
    const task = tasks.find((t) => t.state === "waiting_for_user");
    if (!task) return null;
    const request: InteractionRequest | undefined = this.childChat(task)
      ?.snapshot()
      .pending.find((r) => !isApproval(r));
    return { taskId: task.id, requestId: request?.id ?? null, title: request?.title ?? task.asking ?? "A question" };
  }

  // ---- helpers ------------------------------------------------------------

  private context(caller: Chat): ToolContext {
    return { chat: caller, registry: this.deps.registry, workspaces: this.deps.workspaces, boards: this.deps.boards, profiles: this.deps.profiles, modelCatalog: this.deps.modelCatalog };
  }

  /** An explicit model never needs the catalog; glob matching decides it before any child is created. */
  private checkModel(harness: { id: string }, model: string | undefined, source?: string): void {
    const policy = this.deps.modelPolicy?.() ?? {};
    if (!modelAllowed(policy, harness.id, model)) throw denial(403, "model_not_allowed", modelRefusal(policy, harness.id, model, source));
  }
  /** Enforce a default target whenever a policy is set; the catalog gives the harness's real default. */
  private async checkDefaultTarget(harnessId: string, workspace: WorkspaceInfo, source?: string): Promise<void> {
    const policy = this.deps.modelPolicy?.() ?? {};
    // Any policy judges a default: an allowlist that never names this harness refuses its default too.
    if (policy.allowedModels === undefined && (policy.deniedModels ?? []).length === 0) return;
    const harness = this.deps.registry.get(harnessId);
    const fallback = harness?.defaultModel ? await harness.defaultModel(workspace.path).catch(() => null) : null;
    const model = harness && this.deps.modelCatalog ? (await this.deps.modelCatalog.get(harness, workspace.path).catch(() => null))?.defaultModel?.model ?? fallback?.model ?? undefined : fallback?.model ?? undefined;
    if (!modelAllowed(policy, harnessId, model)) throw denial(403, "model_not_allowed", modelRefusal(policy, harnessId, model, source));
  }

  private budgetOf(caller: Chat): string {
    return budgetLine(this.remainingDepth(caller), this.remainingTasks(caller));
  }

  private remainingDepth(caller: Chat): number {
    return Math.max(0, this.limits.maxDepth - (caller.lineage?.depth ?? 0));
  }

  private remainingTasks(caller: Chat): number {
    const limits = this.limits;
    const mine = this.tasks.filter((task) => this.ownTaskOf(task, caller));
    const live = mine.filter((task) => task.state !== "result_available").length;
    return Math.max(0, Math.min(limits.maxChildrenPerChat - live, limits.maxTasksPerChat - mine.length, limits.maxLiveTasks - this.liveTasks()));
  }

  private liveTasks(): number {
    return this.tasks.filter((task) => task.state !== "result_available").length;
  }

  private ownTask(caller: Chat, taskId: string): StoredTask {
    const task = this.tasks.find((t) => t.id === taskId);
    if (!task) throw denial(404, "unknown_task", `No task ${taskId}`);
    if (!this.ownTaskOf(task, caller)) throw denial(403, "not_your_task", `Task ${taskId} belongs to another chat`);
    return task;
  }

  private childChat(task: StoredTask): Chat | undefined {
    if (task.childChatId === null) return undefined;
    return this.deps.chats.list().find((chat) => chat.chatId === task.childChatId);
  }

  /**
   * A child's items: the live chat's when it is open, else the harness's own session file (the way a
   * resumed chat shows itself before its harness is up, read only, never started). Null when the
   * chat is gone and its harness keeps nothing readable, which is all a caller can be told.
   */
  private async childItems(task: StoredTask): Promise<ChatItem[] | null> {
    const child = this.childChat(task);
    if (child && child.status !== "disposed") return child.snapshot().items;
    const session = task.childSessionId;
    const prefix = `${task.harnessId}:`;
    const adapter = this.deps.registry.get(task.harnessId);
    if (session === null || !session.startsWith(prefix) || !adapter?.readTranscript) return null;
    const read = await adapter.readTranscript({ cwd: task.workspacePath, nativeId: session.slice(prefix.length) }).catch(() => null);
    return read?.items ?? null;
  }

  /** Stop watching a task: it settled, or was cancelled. Its wall clock goes with the watcher. */
  private stopWatching(taskId: string): void {
    this.watchers.get(taskId)?.();
    this.watchers.delete(taskId);
    this.clearWallClock(taskId);
    // The counts stay on the record; only the guard goes, so a revived task is re-armed by its thread_send.
    this.guards.delete(taskId);
    this.noted.delete(taskId);
  }

  private newTaskId(): string {
    for (;;) {
      const id = randomBytes(2).toString("hex");
      if (!this.tasks.some((task) => task.id === id)) return id;
    }
  }

  /**
   * The workspace record a review route can revalidate, by the project path the task
   * already carries: `workspaces.open` hashes the realpath to the same id every open
   * mints, and refreshes the record, so a route's `workspaces.get(id)` finds it.
   */
  private async workspaceIdOf(task: StoredTask): Promise<string> {
    const ws = await this.deps.workspaces.open(task.workspacePath).catch(() => undefined);
    return ws?.id ?? task.parentChatId;
  }
  /**
   * Whether this caller is still a dispatcher: a read-only thread whose profile, read now, says so.
   * A missing profile, a deleted one, or a flag turned off answers no, so a live thread loses the
   * tools without being closed.
   */
  private async isDispatcher(caller: Chat): Promise<boolean> {
    const id = caller.bot?.id;
    if (!id || !this.deps.boards) return false;
    try {
      return (await this.deps.boards.getBot(id)).dispatcher === true;
    } catch {
      return false;
    }
  }

  /**
   * One harness's permission modes in their broadest-last order, as a live chat of that harness lists
   * them. Empty when none is open: a mode this server has not seen cannot be ranked, and is never granted.
   */
  private modeOrderOf(adapter: HarnessAdapter): string[] {
    for (const chat of this.deps.chats.list()) {
      if (chat.harnessId !== adapter.id) continue;
      const modes = chat.snapshot().config.permissionModes ?? [];
      if (modes.length > 0) return modes.map((mode) => mode.id);
    }
    return [];
  }

  /**
   * The contract a delegated child starts each send with: the target bot's own instructions, when the
   * target names a saved profile that still exists. A harness or shared profile names no bot, so its
   * child carries none — and no child ever carries its caller's.
   */
  private async contractFor(bot: { id: string } | undefined): Promise<string | undefined> {
    if (!bot || bot.id.startsWith("shared:") || !this.deps.boards) return undefined;
    const profile = await this.deps.boards.getBot(bot.id).catch(() => null);
    if (!profile) return undefined;
    return botChatContract(profile, await this.deps.boards.memoryText(profile.id).catch(() => ""));
  }

  /** A resident bound to a bot, by name — the memory import's read path, so the request
   * body never carries the note rows and the binding doubles as the ownership check. */
  boundResident(name: string) {
    return this.residents.boundByName(name);
  }
  private async findProfile(idOrName: string) {
    // A shared profile wins its `shared:<name>` handle and its bare name; bots keep theirs.
    const shared = this.deps.profiles ? this.deps.profiles() : [];
    if (idOrName.startsWith("shared:")) {
      const name = idOrName.slice("shared:".length).toLowerCase();
      const seat = shared.find((p) => p.name.toLowerCase() === name);
      if (!seat) throw denial(422, "unknown_profile", `No shared agent profile called ${idOrName.slice("shared:".length)}`);
      return { id: `shared:${seat.name}`, name: seat.name, harnessId: seat.harness, model: seat.model, thinkingLevel: seat.thinking, permissionMode: seat.permissionMode, role: "", note: seat.note, maxCost: null, maxInvocations: null };
    }
    const bots = this.deps.boards ? await this.deps.boards.listBots() : [];
    const bot = bots.find((b) => b.id === idOrName) ?? bots.find((b) => b.name.toLowerCase() === idOrName.toLowerCase());
    if (bot) return { id: bot.id, name: bot.name, harnessId: bot.harnessId, model: bot.model, thinkingLevel: bot.thinkingLevel, permissionMode: bot.permissionMode, role: bot.role, note: firstLine(bot.instructions), maxCost: bot.maxCost, maxInvocations: bot.maxInvocations };
    const seat = shared.find((p) => p.name.toLowerCase() === idOrName.toLowerCase());
    if (!seat) throw denial(422, "unknown_profile", `No saved bot profile called ${idOrName}`);
    return { id: `shared:${seat.name}`, name: seat.name, harnessId: seat.harness, model: seat.model, thinkingLevel: seat.thinking, permissionMode: seat.permissionMode, role: "", note: seat.note, maxCost: null, maxInvocations: null };
  }

  /**
  /**
   * A child inherits the caller's permission mode; an explicit one must rank at or below
   * the caller's own, by the order the caller's harness lists its modes (broadest last).
   * A mode the caller does not have cannot be ranked, and is never granted. `saved` is the
   * target profile's own mode: for a caller with modes it stands in for a mode the call does
   * not name, so a profile's setting is checked exactly as a requested one.
   */
  private async permissionModeFor(caller: Chat, adapter: HarnessAdapter, requested: string | undefined, saved?: string | undefined): Promise<string | undefined> {
    const wanted = requested ?? saved;
    if (callerKind(caller) === "read-only-permission" && !isReadOnlyPermissionMode(wanted ?? caller.snapshot().config.permissionMode)) {
      throw denial(403, "caller_read_only", "A read-only caller may delegate only to a worker explicitly holding plan or read-only mode");
    }
    // A dispatcher on a read-only harness has no permission modes of its own, so ranking against the
    // caller would refuse every target bot that has a saved mode. The mode the person gave the target
    // is the ceiling instead, and a mode the model asks for may not rank above it.
    if (caller.adapter.capabilities.readOnlyHarness && caller.bot?.dispatcher === true) {
      if (!adapter.capabilities.supportsPermissionMode) {
        if (requested !== undefined) throw denial(400, "unsupported", `${adapter.displayName} has no permission modes`);
        return undefined;
      }
      // No saved mode means no ceiling to stand on: only the harness's own default is granted.
      if (saved === undefined) {
        if (requested !== undefined) throw denial(403, "mode_escalation_denied", `${requested} is more than this chat can grant: it has no permission mode of its own, so a target without a saved mode runs at the harness default`);
        return undefined;
      }
      if (requested === undefined || requested === saved) return saved;
      const order = this.modeOrderOf(adapter);
      const ceiling = order.indexOf(saved);
      const ask = order.indexOf(requested);
      // A harness's modes this server has not seen cannot be ranked: the saved mode is then the only one granted.
      if (ceiling < 0 || ask < 0 || ask > ceiling) {
        throw denial(403, "mode_escalation_denied", `${requested} is not at or below the target's own ${saved} permission mode`);
      }
      return requested;
    }
    const config = caller.snapshot().config;
    const parentMode = config.permissionMode ?? null;
    const modes = config.permissionModes ?? [];
    const rank = (id: string) => modes.findIndex((mode) => mode.id === id);
    // A harness without permission modes cannot be held to the caller's: only a caller already in
    // its broadest mode (or with none to speak of) may hand work to one, or the child would be freer.
    if (!adapter.capabilities.supportsPermissionMode) {
      if (callerKind(caller) === "read-only-permission") throw denial(403, "caller_read_only", `${adapter.displayName} has no enforced plan or read-only mode`);
      if (parentMode !== null && modes.length > 1 && rank(parentMode) < modes.length - 1) {
        throw denial(403, "mode_escalation_denied", `${adapter.displayName} has no permission modes, so it cannot be held to this chat's ${parentMode} mode`);
      }
      if (wanted !== undefined) throw denial(400, "unsupported", `${adapter.displayName} has no permission modes`);
      return undefined;
    }
    // Cross-harness read-only names are not comparable (Claude's plan, Codex's read-only). Under this
    // restriction, only a recognized mode the target itself offers is granted; the ordinary ranking stays unchanged.
    if (callerKind(caller) === "read-only-permission") {
      const offered = adapter.id === caller.adapter.id ? config.permissionModes ?? [] : (await adapter.listPermissionModes?.()) ?? [];
      const fallback = adapter.id === caller.adapter.id ? parentMode : offered.find((mode) => isReadOnlyPermissionMode(mode.id))?.id;
      const mode = wanted ?? fallback;
      if (!isReadOnlyPermissionMode(mode) || !offered.some((entry) => entry.id === mode)) throw denial(403, "caller_read_only", "Choose a plan or read-only mode the target harness actually offers");
      return mode as string;
    }
    if (wanted === undefined) return parentMode ?? undefined;
    const parentRank = parentMode === null ? -1 : rank(parentMode);
    const wantedRank = rank(wanted);
    if (parentRank < 0 || wantedRank < 0 || wantedRank > parentRank) {
      throw denial(403, "mode_escalation_denied", `${wanted} is not at or below this chat's own ${parentMode ?? "no"} permission mode`);
    }
    return wanted;
  }

  /** The child's error notice, or a plain line when it only set its status. */
  private errorOf(child: Chat): string {
    const items = child.snapshot().items;
    for (let i = items.length - 1; i >= 0; i--) {
      const item = items[i];
      if (item?.kind === "assistant" && item.error) return item.error;
      if (item?.kind === "notice" && item.level === "error") return item.text;
    }
    return "The harness reported an error";
  }

  private lastAnswer(child: Chat): string | null {
    const items = child.snapshot().items;
    for (let i = items.length - 1; i >= 0; i--) {
      const item = items[i];
      if (item?.kind === "assistant" && item.text.trim() !== "") return item.text;
      if (item?.kind === "user") return null;
    }
    return null;
  }

  private delegateOutput(task: StoredTask): ToolOutput {
    const data = { taskId: task.id, childChatId: task.childChatId, state: task.state, outcome: task.outcome, ...(task.result ? { result: task.result } : {}) };
    if (task.state === "result_available") return { text: `Task ${task.id} did not start.\n${this.describe([task])}`, data };
    return {
      text:
        `Delegated task ${task.id} is ${task.state} in a fresh ${task.harnessId} chat${task.model ? ` (${task.model})` : ""}: "${task.title}". ` +
        `Wait with thread_wait(["${task.id}"]) or check task_status; thread_read("${task.id}") shows its transcript.`,
      data,
    };
  }

  private describe(tasks: StoredTask[], pending?: { taskId: string; title: string } | null): string {
    const lines = tasks.map((task) => this.describeOne(task));
    if (pending) lines.push(`Task ${pending.taskId} is asking: "${pending.title}". The user sees the question too; relay it or answer through the child chat.`);
    return lines.join("\n\n");
  }

  private describeOne(task: StoredTask): string {
    const head = `Task ${task.id} · ${task.state}${task.outcome ? ` (${task.outcome})` : ""} · ${task.harnessId}${task.model ? ` ${task.model}` : ""}${task.role ? ` · ${task.role}` : ""} · ${formatElapsed((task.endedAt ?? Date.now()) - task.createdAt)}${task.isolation !== null && !this.reviewDecisionOf(task) ? " · unreviewed" : ""}`;
    const body = [`"${task.title}"`];
    if (task.result) {
      if (task.result.finalText) body.push(task.result.finalText);
      if (task.result.error) body.push(`Error: ${task.result.error}`);
      if (task.state === "result_available") body.push(`thread_read("${task.id}") for more; thread_send("${task.id}", …) to continue it.`);
    } else if (task.activity) {
      body.push(task.activity);
    }
    return [head, ...body].join("\n");
  }
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, ms);
    timer.unref?.();
  });
}

/** The most text one peer_files call carries, in bytes: the tool speaks utf8 (tools.ts). */
const MAX_PEER_FILE_TEXT_BYTES = 512 * 1024;

/** The buffer as utf8 text, or null when it is not text (a NUL byte, or a sequence utf8 never forms). */
function utf8Text(data: Buffer): string | null {
  if (data.includes(0)) return null;
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(data);
  } catch {
    return null;
  }
}

/** A peer's own refusal, as the caller's model reads it: the worker's words, never a local stack. */
function peerRefusal(peerName: string, error: unknown): ChatError {
  if (error instanceof ChatError) return error;
  const message = error instanceof Error ? error.message : String(error);
  return new ChatError(502, "peer_failed", `${peerName} refused the request: ${message}`);
}

/** The words a stale review record names: what moved, by the reason the heads check kept. */
function staleWords(reason: string | null): string {
  if (reason === "lead_moved") return "the lead checkout moved";
  if (reason === "worker_changed") return "the worker's branch moved";
  if (reason === "workspace_gone") return "the workspace is gone";
  return "the heads moved";
}
