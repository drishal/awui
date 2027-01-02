import { speak, speaks, transcribeVoice, voiceModeOf, voiceQuery } from "./voice.js";
import { randomBytes, randomUUID } from "node:crypto";
import { existsSync, promises as fsp, readFileSync } from "node:fs";
import path from "node:path";
import express, { type NextFunction, type Request, type RequestHandler, type Response } from "express";
import helmet from "helmet";
import { ZodError, type ZodType } from "zod";
import { buildIdOf } from "./build-id.js";
import { embeddedWeb } from "./embedded.js";
import { compressApi, gzipEventStream } from "./compress.js";
import { bootHtml, bootThemeOf, compressedStatic, embeddedHandler, setStaticHeaders, type BootTheme } from "./static-web.js";
import {
  answerSchema,
  VOICE_MAX_BYTES,
  speakVoiceSchema,
  workerPlanSaveSchema,
  workerPlanConfirmSchema,
  botCreateSchema,
  botMemorySchema,
  memoryImportSchema,
  memoryRowOpSchema,
  aboutYouSchema,
  botPatchSchema,
  botRestoreSchema,
  memberAddSchema,
  memberPatchSchema,
  roomAnswerSchema,
  roomCreateSchema,
  roomHistoryQuery,
  roomMessageSchema,
  roomPatchSchema,
  type Bootstrap,
  chainSchema,
  type ConfigPatch,
  type ChatEvent,
  type ChatSnapshot,
  chatSearchSchema,
  checkpointCompareSchema,
  type CheckpointComparison,
  continueAtSchema,
  fallbackAnswerSchema,
  type FallbackEntry,
  type FallbackSettings,
  orchCallSchema,
  compactSchema,
  createChatSchema,
  fileViewSchema,
  fileUploadSchema,
  forkChatSchema,
  branchChatSchema,
  handoffSchema,
  type HandoffResult,
  MAX_IMAGE_BYTES,
  MAX_IMAGES,
  MAX_MESSAGE_CHARS,
  openWorkspaceSchema,
  patchConfigSchema,
  renameSchema,
  acpTestSchema,
  acpDetectSchema,
  inviteCreateSchema,
  invitePatchSchema,
  settingsPatchSchema,
  themeCreateSchema,
  themeUpdateSchema,
  type ThemeEntry,
  type ThemeList,
  terminalCreateSchema,
  terminalWriteSchema,
  terminalResizeSchema,
  type HtmlRenderPreviewInput,
  htmlRenderPreviewSchema,
  renderActionSchema,
  renderCallSchema,
  worktreeCreateSchema,
  prTourRequestSchema,
  prRepairSchema,
  accountSelectionSchema,
  prCheckoutSchema,
  prWatchSchema,
  prUnwatchSchema,
  prStackCreateSchema,
  prStackMergeSchema,
  projectConfigTrustSchema,
  compareStartSchema,
  raceCleanupSchema,
  raceDiffQuery,
  raceWinnerSchema,
  taskReviewDecisionSchema,
  gitHubPrSchema,
  prDraftSchema,
  resumeChatSchema,
  herdrFocusSchema,
  rewindSchema,
  runCommandSchema,
  gitPathsSchema,
  gitCommitSchema,
  savedPromptSchema,
  agentPresetsSchema,
  sessionMarkSchema,
  serverMarkKeyIn,
  routineSchema,
  routineRunsQuerySchema,
  type Routine,
  type RoutineInput,
  type RoutineOutcome,
  sessionBulkMarkSchema,
  sessionOrderSchema,
  pushSubscriptionSchema,
  pushTestSchema,
  presenceSchema,
  createThreadSchema,
  replySchema,
  mcpInventorySchema,
  threadStatusSchema,
  type AttributionSnapshot,
  reanchorSchema,
  secondOpinionSchema,
  sideThreadSchema,
  type SecondOpinionResult,
  type SideThreadResult,
  type ProjectIcon,
  projectIconPickSchema,
  type SideChatContextMode,
  type SideChatList,
  type SideChatSummary,
  type SideDiscardResult,
  sendThreadsSchema,
  type ReviewSendResult,
  type RotateResult,
  type ReviewThread,
  putBackSchema,
  type AcpAgentProbe,
  restoreSchema,
  type CheckpointPreview,
  type CheckpointRestored,
  type Checkout,
  type ProjectSession,
  sendMessageSchema,
  sessionBrowserSchema,
  fileSearchSchema,
  projectSearchSchema,
  queueSchema,
  sessionPreviewSchema,
  type SessionPreview,
  resumeCommandSchema,
  type ResumeCommand,
  type HandoverReclaim,
  type GitStatus,
  uploadPasteSchema,
  usageReportSchema,
  type SessionsOverview,
  type SessionSummary,
  type WorkspaceInfo,
  pinPageSchema,
  pageOwnerSchema,
  type PageOwner,
  type PinnedPage,
} from "../shared/protocol.js";
import { approvalAnswers } from "../shared/approval.js";
import { ChatError, errorMessage, sideStatusOf, type Chat, type SideAttachment } from "./chats/chat.js";
import type { BoardManager } from "./boards/types.js";
import { foldInto } from "./boards/budgets.js";
import { BudgetNotes } from "./budget-notes.js";
import { botChatContract } from "./boards/context.js";
import { MEM_REQUEST_PREFIX } from "./boards/bot-memory.js";
import { RTN_REQUEST_PREFIX } from "./orchestration/routine-propose.js";
import { botStartConfig } from "./boards/bot-start.js";
import { storedImage, rememberImage } from "./image-store.js";
import { isHtmlRenderId, readHtmlRender, saveHtmlRender } from "./html-render.js";
import { interactionFormDocument } from "../shared/interaction-form.js";
import { PinnedPages } from "./pinned-pages.js";
import { AcpRegistry, registryIconHeaders } from "./acp-registry.js";
import { HarnessMarkStore, markRevision, markUrl } from "./harness-marks.js";
import { ACP_AGENT_ID } from "../shared/protocol.js";
import type { Scheme } from "../shared/theme-scheme.js";
import { MAX_THEMES, type LibraryTheme } from "./theme-library.js";

import { Idempotency } from "./idempotency.js";
import type { ChatManager } from "./chats/manager.js";
import type { HarnessRegistry } from "./harness/registry.js";
import type { HarnessAdapter, LiveChat, NativeSessionSummary } from "./harness/types.js";
import { earlierItems } from "./harness/earlier.js";
import { briefFrameChars, briefPrompt, isEmptySeed, isHandoffUnsupported, recordPrompt, wholeSeed, sideBriefPrompt, sideCut, sideCutThrough, sideDigest, toSeed, turnBrief, WRITER_RECENT_TURNS, writerPrompt, writtenBriefPrompt, writtenBriefRoom, type HandoffSeed } from "./harness/handoff.js";
import { runWriter, writeBriefing, WRITER_TIMEOUT_MS } from "./handoff-writer.js";
import { conversationNotes, gatherPrContext, parsePrDraft, prWriterPrompt } from "./pr-writer.js";
import { BRIEFING_MIN_CHARS, copiesNatively, defaultWriter, handoffModelName, handoffNotice, handoffWhere, howAllowed, howFor, type HandoffDone, type HandoffHow, type WriterChoice } from "../shared/handoff.js";
import { sniffImage } from "./images.js";
import { deletePaste, resolvePaste, storePaste } from "./paste-store.js";
import { prepareImages } from "./prompt-images.js";
import { projectFiles, searchFiles } from "./project-files.js";
import { searchProject } from "./project-search.js";
import type { Security } from "./security.js";
import { makeRequireGrant, InviteStore, invitesFileOf, isGrant, GRANTS, type Grant, type GrantsOf as GrantsOfFn } from "./grants.js";
import type { ThemeStore } from "./theme.js";
import { normalizerSettings, readSettings, savedAcpAgent, savedAcpAgents, savedHarnessPrefs, writeSettings, type Requester, type SettingsContext } from "./settings.js";
import { BookService } from "./book/service.js";
import { WebTools } from "./web-tools.js";
import { CaptureQueue } from "./book/capture-queue.js";
import { titleWithoutMemory, visibleItems } from "./envelope.js";
import { memoryAppendixBodySchema, memoryAppendixDeleteSchema, memoryChapterQuerySchema, memoryNoteSchema, memoryProjectQuerySchema, memoryQuerySchema } from "../shared/protocol.js";
import { NormalizerService } from "./normalizer/service.js";
import { AcpAdapter } from "./harness/acp.js";
import { commandsFound } from "./acp-command-detection.js";
import { readAwuiConfig, writeAwuiConfig } from "./awui-settings.js";
import { breakdownRules, modelPrefsOf, readUserConfig, uiSettings } from "./user-config.js";
import { agentProfiles, fallbacksOf, orchestrationModelPolicy, voiceConfigOf } from "./config.js";
import { gatherMcpInventory } from "./mcp-inventory.js";
import type { ModelPolicy } from "./orchestration/model-policy.js";
import { HerdrError, type Herdr } from "./herdr.js";
import type { DeviceHost } from "./device-host.js";
import { SessionMarks } from "./session-marks.js";
import { Handovers } from "./handover.js";
import { SessionModes } from "./session-modes.js";
import { AgentStatuses } from "./agent-status.js";
import { HandoffGrants } from "./handoff-grants.js";
import { SessionOrder } from "./session-order.js";
import { checkoutOf } from "./checkouts.js";
import { AgentPresets } from "./agent-presets.js";
import { SavedPrompts } from "./saved-prompts.js";
import { MAX_LOGO_BYTES, ProjectIcons, rasterType } from "./project-icons.js";
import { Routines } from "./routines.js";
import { Heartbeats, viewOf as heartbeatViewOf } from "./heartbeats.js";
import { RoutineRuns } from "./routine-runs.js";
import { MAX_SIDE_CHATS, MAX_SIDE_CHATS_PER_PARENT, SideChats, type SideChatRecord } from "./side-chats.js";
import { promptSuggestionsEnabled } from "./suggestion.js";
import { autoResumeEnabled, RESUME_TEXT, ResumeIntents } from "./resume-intent.js";
import { failRoutineRun, resolveRoutineTarget, routineNote, runRoutine } from "./routine-runner.js";
import { cadenceProblem } from "../shared/routine-schedule.js";
import { deliveryKey, GITHUB_SIGNATURE_HEADER, HookGate, hookMatches, hookPrompt, MAX_HOOK_BODY, MAX_HOOKS_PER_HOUR, SIGNATURE_HEADER, signatureMatches } from "./routine-webhook.js";
import { ReviewProblem, ReviewThreads } from "./review-threads.js";
import { SecondOpinions, reportExcerpt } from "./second-opinions.js";
import { attributionSnapshot } from "./attribution.js";
import { batchPrompt } from "../shared/review.js";
import { Limits } from "./limits.js";
import { Notifier, pushEndpointProblem } from "./notify.js";
import { PresenceTable } from "./presence.js";
import { ChatSearcher, METADATA_QUERY, type SearchTarget } from "./chat-search.js";
import { readMedia, viewFile } from "./file-view.js";
import { writeProjectFile } from "./project-upload.js";
import { UsageReader, type UsageTarget } from "./usage-report.js";
import { Checkpoints } from "./checkpoints.js";
import { cachedGitStatus, gitFileDiff, gitStatus, invalidateGitStatus } from "./git-status.js";
import { git } from "./git.js";
import { commitStaged, GitActionError, stageFiles, unstageFiles } from "./git-actions.js";
import { runCommand, runShellCommand } from "./run-command.js";
import { PrWatches, readPrSnapshot, repairPrompt, clipRepairLog } from "./pr-watches.js";
import type { ImageAttachment, PermissionModeInfo, PrDraft, RunResult, ServerSettings, WorktreeInfo } from "../shared/protocol.js";

/** A setup command's limits: a real install can take minutes, and its output is read in a dialog. */
const SETUP_TIMEOUT_MS = 5 * 60_000;
const SETUP_MAX_OUTPUT = 32_000;
import { shellLine } from "./shell-line.js";
import type { Workspaces } from "./workspaces.js";
import { allowEnvrc, direnvState, direnvStateAsync, prepareSpawnEnv } from "./direnv.js";
import { ModelCatalog } from "./model-catalog.js";
import { ModelScores, modelScoresEnabled } from "./model-scores.js";
import { notePressure, overviewEvents } from "./overview-events.js";
import { PressureMonitor } from "./pressure.js";
import type { TerminalManager } from "./terminal.js";
import { outputEvent, replayEvents } from "./terminal-events.js";
import { ManagedWorktrees, worktreeProblem } from "./worktrees.js";
import { limitStop, type LimitStop } from "../shared/limit-stop.js";
import { FALLBACK_PROMPT, fallbackChoices, fallbackDestination, fallbackHop, type FallbackLineage } from "./fallbacks.js";
import { PROJECT_CONFIG_FILE, projectConfigStatus, ProjectConfigTrust, readProjectConfig } from "./project-config.js";
import { Races, raceChatsFor, type RaceRecord } from "./races.js";
import { githubStatus, pushBranch, createPullRequest, pullRequestChecks, currentPullRequest, pullRequestDetail, mergePullRequest, runGh } from "./github.js";
import { closeRenderPage } from "./render-browser.js";
import { PrStacks } from "./stacks.js";
import { readTour } from "./pr-tour.js";
import { previewHtmlRender, PreviewError } from "./render-preview.js";
import { performRenderAction } from "./render-browser.js";
import { callRenderTool } from "./render-call.js";
import { RENDER_INSTRUCTIONS, RENDER_TOOLS } from "../shared/render-tools.js";
import { GuestStore } from "./guests.js";
import { Orchestrator } from "./orchestration/orchestrator.js";
import { IntegrationReview, type IntegrationRecord, type ReviewProject } from "./orchestration/review.js";
import { ORCH_INSTRUCTIONS, callerKind, toolsForCaller } from "./orchestration/tools.js";
import { DEFAULT_ORCHESTRATION_LIMITS, type OrchestrationLimits } from "./orchestration/limits.js";
import { orchestrationSkills } from "./orchestration/skills.js";
import { answerMcp, isToolCall } from "./orchestration/mcp.js";
import { denial, type OrchDenialCode } from "./orchestration/types.js";


/** How many of each harness's newest sessions the sidebar sees across projects. */
export const RECENT_SESSIONS_PER_HARNESS = 200;
/** How many the usage report adds up per harness: a month of work is often more than the sidebar lists. */
const USAGE_SESSIONS_PER_HARNESS = 1000;

/** The most of a chat's earlier conversation one read answers, in characters of JSON. */
const EARLIER_CHARS = 4_000_000;

export interface AppDeps {
  version: string;
  home: string;
  registry: HarnessRegistry;
  manager: ChatManager;
  workspaces: Workspaces;
  security: Security;
  theme: ThemeStore;
  pairingUrls: string[];
  webDir: string | null;
  /** Interactive PTYs share server lifetime; tests intentionally have none unless requested. */
  terminals?: TerminalManager;
  /** Where config.yml lives; its browser settings are re-read on every page load. */
  configDir?: string | null;
  /** The Settings dialog's view of config.yml; without it the settings routes answer 404. */
  settings?: SettingsContext;
  /** The server state folder, where agent-rendered pages and invites live. */
  stateDir?: string | null;
  /** A hit budget's once-a-day line (budget-notes.ts); a test may hand its own, else the state folder's. */
  budgetNotes?: BudgetNotes;
  /** Limited-session invitations (grants.ts); in memory when absent. */
  invites?: InviteStore;
  /** Expiring guest invitations, including the read-only page target. */
  guests?: GuestStore;
  /** Team page pins and their bounded version lists. Shared with the room runner. */
  pages?: PinnedPages;
  heartbeatMs?: number;
  /** Pinned and archived sessions; in memory when absent. */
  marks?: SessionMarks;
  /** Review threads (comments on diff lines); in memory when absent. */
  reviewThreads?: ReviewThreads;
  /** Turns sent to another harness for a second opinion; in memory when absent. */
  secondOpinions?: SecondOpinions;
  /** Comparisons of one prompt in several worktree chats; in memory when absent. */
  races?: Races;
  /** Stacked pull requests per project (stacks.ts); in memory when absent (tests). */
  prStacks?: PrStacks;
  /** Hand-made session orders; in memory when absent. */
  order?: SessionOrder;
  /** Saved prompts, for every device; in memory when absent (tests). */
  prompts?: SavedPrompts;
  /** Projects' icons: picks for every device, and what each folder holds (project-icons.ts); in memory when absent. */
  projectIcons?: ProjectIcons;
  agentPresets?: AgentPresets;
  /** Scheduled runs; in memory when absent. */
  routines?: Routines;
  /** Agent-scoped heartbeats (heartbeats.ts); in memory when absent. */
  heartbeats?: Heartbeats;
  /** The opt-in PR watchers, persistent per native session (pr-watches.ts); absent files are memory only. */
  prWatches?: PrWatches;
  /** Routines' run history (a run's verdict, and the sessions it opened); in memory when absent. */
  routineRuns?: RoutineRuns;
  /** Side chats' durable records (which parent session each child belongs to); in memory when absent. */
  sideChats?: SideChats;
  /** Sessions that were running when the last process stopped; in memory when absent (nothing to resume). */
  resumeIntents?: ResumeIntents;
  /** Sessions handed off to a terminal (the exact resume line, a lock against a second writer); in memory when absent. */
  handovers?: Handovers;
  /** Subscription limits; in memory when absent. */
  limits?: Limits;
  fallbacks?: FallbackSettings;
  /** Notes and Web Push for devices that turned notifications on; in memory when absent. */
  notifier?: Notifier;
  /** Which connected client visibly focuses which chat or room, so its notifications are not sent; in memory when absent. */
  presence?: PresenceTable;
  /** Where file checkpoints live (shadow repositories, and each session's list of them); none when absent. */
  checkpointsDir?: string | null;
  /** The start screen's model answers per harness and project; saved in the state folder when absent and one is set. */
  modelCatalog?: ModelCatalog;
  /** The optional tool-card normalizer; built over this server's settings and state folder when absent. */
  normalizer?: NormalizerService;
  /** The memory book service; built over this server's config and state folder when absent. */
  book?: BookService;
  /** The pi-web-access proxy; built over this server's config and environment when absent. */
  web?: WebTools;
  /** The memory capture queue; built beside the book service when absent (a test may pass its own). */
  capture?: CaptureQueue;
  /** Per-call capture model timeout (tests shorten it; default 60 s). */
  captureTimeoutMs?: number;
  /** Retry delay for capture on 429/5xx (tests shorten it; default 300 ms). */
  captureRetryDelayMs?: number;
  /** Herdr's panes, to mark the sessions they run; none when absent (tests that do not ask for it). */
  herdr?: Herdr;
  /** Device hosts (emulators/simulators, device-host.ts); none when absent — the route answers 404. */
  deviceHosts?: DeviceHost[];
  /** Board rooms; without one the board routes answer 404 and ownership filtering is a no-op. */
  boards?: BoardManager;
  /** Agent-set status lines (agent-status.ts); in memory when absent (tests). */
  agentStatuses?: AgentStatuses;
  /** The permission mode picked in each session; absent, kept in memory only. */
  sessionModes?: SessionModes;
  /** Which projects' `awui.yml` versions a person trusted (project-config.ts); in memory when absent (tests). */
  projectConfigTrust?: ProjectConfigTrust;
  /** The orchestration surface's bounds, read at each use; config.yml's `orchestration:` (none: the defaults). */
  orchestrationLimits?: () => OrchestrationLimits;
  /** The model allow/deny policy, read at each use; absent enforces no restriction. */
  orchestrationModelPolicy?: () => ModelPolicy;
  /** How long a handoff's briefing writer may run before the summary from code goes instead (default 120 s; tests shorten it). */
  handoffWriterTimeoutMs?: number;
  /** How long a repeat of a handoff request with the same Idempotency-Key waits for the first (default a writer's timeout and a little more). */
  handoffWaitMs?: number;
  /** How long a parent's finished delegated tasks gather before one report wakes it (default 2.5 s; tests shorten it). */
  orchestrationWakeCoalesceMs?: number;
  /**
   * Idle child release threshold, as config.yml's `hibernate_after_minutes` states it (epoch ms;
   * 0 disables automatic parking). A parked shell keeps its chat open and wakes on send; the mark
   * is set only on final automatic removal.
   */
  hibernateAfterMs?: number;
  /** Whether the minutes value was explicitly set in config.yml: allows early finally-unviewed removal at min(configured, 30) min. */
  hibernateAfterExplicit?: boolean;
  /** Soft warm cap: release the oldest safe idle children until this many remain (0 disables). */
  maxLiveChats?: number;
  /** The server's own resource-pressure monitor; a fresh one, sampled on a cadence, when absent. A test passes its own quiet one. */
  pressure?: PressureMonitor;
  log?: (message: string) => void;
}

/** What a render frame shows when its page is gone: a line in the frame, in system colours (no theme reaches it). */
const RENDER_GONE_PAGE =
  '<!doctype html><meta charset="utf-8"><meta name="color-scheme" content="light dark">' +
  '<body style="margin:0;display:grid;place-items:center;min-height:100vh;font:14px system-ui,sans-serif;color:GrayText;background:transparent">' +
  "<p>This page is no longer stored on the server.</p>";

function body<T>(schema: ZodType<T>, req: Request): T {
  return schema.parse(req.body ?? {});
}

/** A route's bot or room id, shape-checked before an owner lookup. */
function pageOwnerOf(req: Request): PageOwner {
  return pageOwnerSchema.parse({ kind: req.params.kind, id: req.params.ownerId });
}

/** Stored documents stay in an opaque-origin frame, under either an owner or a guest. */
function sendPageDocument(res: Response, html: string | null): void {
  res.setHeader("X-Content-Type-Options", "nosniff");
  res.setHeader("Content-Security-Policy", "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'self'; sandbox allow-scripts allow-forms");
  if (html === null) {
    res.status(404).setHeader("Cache-Control", "no-store").type("html").send(RENDER_GONE_PAGE);
    return;
  }
  res.setHeader("Content-Type", "text/html; charset=utf-8").setHeader("Cache-Control", "private, max-age=31536000, immutable").send(html);
}

/**
 * One `form` request's document: the harness's own HTML form in an
 * opaque-origin frame. The per-response nonce is the only script/style permit,
 * so nothing inside the harness's HTML runs; the frame can only post its
 * submitted data back to the app.
 */
function sendInteractionFormDocument(res: Response, html: string): void {
  const nonce = randomBytes(16).toString("hex");
  res.setHeader(
    "Content-Security-Policy",
    `default-src 'none'; img-src 'self' data:; style-src 'nonce-${nonce}'; script-src 'nonce-${nonce}'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'; sandbox allow-scripts allow-forms`,
  );
  // Helmet is skipped for this path (the page must be framed by the app), so the
  // headers it would otherwise set are set here: no remote images, which is the
  // one outbound channel a script-less page still has, and no referrer.
  res.setHeader("Referrer-Policy", "no-referrer");
  res.setHeader("X-Content-Type-Options", "nosniff");
  res.setHeader("Cache-Control", "no-store");
  res.type("html").send(interactionFormDocument(html, nonce));
}

function parseLastEventId(value: unknown): number | undefined {
  const raw = Array.isArray(value) ? value[0] : value;
  if (typeof raw !== "string" || !/^\d{1,15}$/.test(raw)) return undefined;
  return Number(raw);
}

/**
 * One file of a worker's worktree, against its fork point: the same bounded diff a race
 * member's route answers. The record carries the worktree path it revalidated; the project
 * is the one the caller just got through workspaces.get(), so a tree that has left it is
 * refused before any read.
 */
function reviewFileDiff(record: IntegrationRecord, file: string, project: ReviewProject): Promise<{ path: string; diff: string }> {
  const READ = { timeoutMs: 20_000 };
  return git(["--literal-pathspecs", "diff", "-U3", "--no-color", "--no-ext-diff", "--no-textconv", "--no-relative", "--src-prefix=a/", "--dst-prefix=b/", record.fork, "--", file], {
    cwd: record.workspacePath,
    ...READ,
    okExit: [1],
  }).then(
    (text) => ({ path: file, diff: text }),
    (error: unknown) => {
      throw new ChatError(422, "git_failed", errorMessage(error));
    },
  );
}


/**
 * One native session as a sidebar row: ids, ISO timestamps, and the live chat
 * when one is open. Pass `ws` to attach the owning project — the all-projects
 * list carries `workspaceId`; the per-harness list intentionally does not.
 */
function toSession(adapter: HarnessAdapter, s: NativeSessionSummary, ws: WorkspaceInfo, live?: Chat | null): ProjectSession;
function toSession(adapter: HarnessAdapter, s: NativeSessionSummary, ws: null, live?: Chat | null): SessionSummary;
function toSession(
  adapter: HarnessAdapter,
  s: NativeSessionSummary,
  ws: WorkspaceInfo | null,
  live?: Chat | null,
): SessionSummary | ProjectSession {
  const summary: SessionSummary = {
    id: `${adapter.id}:${s.nativeId}`,
    harnessId: adapter.id,
    title: titleWithoutMemory(s.title),
    updatedAt: latest(s.updatedAt, live?.talkedAt ?? null),
    ...(s.messageCount !== undefined ? { messageCount: s.messageCount } : {}),
    ...(live ? { liveChatId: live.chatId, status: live.status, ...(live.pendingCount > 0 ? { asking: true as const } : {}), ...(live.lineage ? { lineage: live.lineage } : {}), ...(live.sessionUsage ? { usage: live.sessionUsage } : {}), ...(live.delegated && live.delegated().length > 0 ? { delegatedCount: live.delegated().length } : {}) } : {}),
  };
  return ws ? { ...summary, workspaceId: ws.id } : summary;
}

/** A session's last activity: its file's, or a live chat's newer conversation here. */
function latest(saved: Date | null, talkedAt: number | null): string | null {
  const at = Math.max(saved?.getTime() ?? 0, talkedAt ?? 0);
  return at > 0 ? new Date(at).toISOString() : null;
}

export async function createApp(deps: AppDeps) {
  const { registry, manager, workspaces, security, theme } = deps;
  /** An instance's resume line runs its CLI on its own folder (`env CLAUDE_CONFIG_DIR=… claude --resume …`): `env`, so the quoted word stays an assignment. */
  const withResumeEnv = (harnessId: string, argv: string[]): string[] => {
    const vars = Object.entries(registry.resumeEnv(harnessId));
    return vars.length > 0 && argv.length > 0 ? ["env", ...vars.map(([name, value]) => `${name}=${value}`), ...argv] : argv;
  };
  const marks = deps.marks ?? SessionMarks.inMemory();
  // Two seconds of reuse for the sidebar's list; concurrent identical reads share one run. Whatever changes a
  // row (a live chat, a mark, the order, an icon, a handover) clears it, so a list read after a change shows it.
  const SESSIONS_CACHE_MS = 2_000;
  const sessionsCache = new Map<string, { at: number; value: SessionsOverview }>();
  const sessionsInFlight = new Map<string, Promise<SessionsOverview>>();
  let sessionsGeneration = 0;
  const invalidateSessions = (): void => {
    sessionsGeneration += 1;
    sessionsCache.clear();
    sessionsInFlight.clear();
  };
  marks.onChange = invalidateSessions;
  // One store for a hit budget's Needs-you line, shared by the room path and the delegate path, so a
  // budget that keeps refusing new work posts once a day rather than on every refused call.
  const budgetNotes = deps.budgetNotes ?? (deps.stateDir ? await BudgetNotes.open(deps.stateDir) : BudgetNotes.inMemory());
  const claimBudgetLine = (key: string): boolean => budgetNotes.claim(key);
  const agentStatuses = deps.agentStatuses ?? AgentStatuses.inMemory();
  const sessionModes = deps.sessionModes ?? SessionModes.inMemory();
  const keepMode = (chat: Chat): void => {
    if (chat.sessionId && chat.keptMode !== null) sessionModes.set(chat.sessionId, chat.keptMode);
  };
  manager.modeForSession = (sessionId) => sessionModes.get(sessionId);
  manager.onKeptMode = keepMode;
  // Where each handed-off chat came from, for its agent's handoff_read.
  const handoffGrants = HandoffGrants.open(deps.stateDir ? path.join(deps.stateDir, "handoff-grants.json") : null);
  const projectTrust = deps.projectConfigTrust ?? ProjectConfigTrust.inMemory();
  const reviewThreads = deps.reviewThreads ?? ReviewThreads.inMemory();
  const secondOpinions = deps.secondOpinions ?? SecondOpinions.inMemory();
  const races = deps.races ?? Races.inMemory(raceChatsFor(manager));
  const order = deps.order ?? SessionOrder.inMemory();
  const prompts = deps.prompts ?? SavedPrompts.inMemory();
  const projectIcons = deps.projectIcons ?? ProjectIcons.inMemory(deps.home);
  const agentPresets = deps.agentPresets ?? AgentPresets.inMemory();
  const routines = deps.routines ?? deps.routineRuns?.routines ?? Routines.inMemory();
  const heartbeats = deps.heartbeats ?? Heartbeats.inMemory();
  const routineRuns = deps.routineRuns ?? RoutineRuns.inMemory(routines);
  const resumeIntents = deps.resumeIntents ?? ResumeIntents.inMemory();
  const handovers = deps.handovers ?? Handovers.inMemory();
  // The manager's own resume refuses a handed session (H2): every side path — a PR
  // watch's wake, a guest's history poll, a released guest message — goes through
  // `manager.resume`, so the lock cannot be sidestepped by a route that forgot it.
  manager.handedOver = (sessionId) => handovers.get(sessionId);
  // A resumed or restarted session re-attaches the bot it already belongs to, so every send still carries
  // its envelope. The profile may be gone; the id still stays, so the tag and its "Deleted bot" words hold.
  // A delegated child is the exception: its session is tagged as its caller's work, but the contract it
  // re-states is its target's (or none), never the caller's — its brief is its own instruction.
  manager.botForSession = async (sessionId) => {
    const botId = marks.get(sessionId)?.bot;
    if (!botId) return undefined;
    const cut = sessionId.indexOf(":");
    const target = manager.delegatedProfile?.(sessionId.slice(0, cut), sessionId.slice(cut + 1));
    if (target !== undefined) {
      if (target === null || target.startsWith("shared:")) return { id: botId };
      const profile = await board().getBot(target).catch(() => null);
      if (!profile) return { id: botId };
      return { id: botId, contract: botChatContract(profile, await board().memoryText(profile.id).catch(() => "")) };
    }
    try {
      const profile = await board().getBot(botId);
      return { id: profile.id, contract: botChatContract(profile, await board().memoryText(profile.id).catch(() => "")) };
    } catch {
      return { id: botId, contract: botChatContract({ id: botId, name: "Deleted bot", harnessId: "", model: null, thinkingLevel: null, instructions: "", role: "", accent: null, permissionMode: null, dispatcher: false, preferredBotIds: [], maxCost: null, maxInvocations: null, revision: 0, createdAt: 0, updatedAt: 0 }) };
    }
  };
  // Side chats: a question asked beside a chat, in a child hidden from every list. The store
  // records which parent session each child belongs to (a chat id does not survive a reopen) and
  // what its last run came to; the hooks below keep a record in step with its live chat.
  const sideChats = deps.sideChats ?? SideChats.inMemory();
  /** The live chat of one side record, if one is open here: an open attaches, never a second writer. */
  const liveSideChat = (id: string): Chat | undefined => manager.list().find((chat) => chat.side?.id === id && chat.status !== "disposed");
  /** The live parent of a side chat's records, found by its stable native session, not a chat id. */
  const liveParent = (parentSessionId: string): Chat | undefined => manager.list().find((chat) => !chat.side && chat.sessionId === parentSessionId && chat.status !== "disposed");
  const sideSummaries = (parentSessionId: string): SideChatSummary[] => sideChats.of(parentSessionId).map((record) => sideChats.summary(record, liveSideChat(record.id)?.chatId ?? null));
  /** Replace a parent's viewers' whole list; a closed parent has no viewer to tell. */
  const announceSideChats = (parentSessionId: string): void => {
    const parent = liveParent(parentSessionId);
    if (parent) parent.announce({ type: "side_chats", sideChats: sideSummaries(parentSessionId) });
  };
  /**
   * What a side chat's record should say now, derived from the live chat: a request first, then
   * the run, then what it settled to. A disposed chat keeps what it last said.
   */
  const sideFacts = (chat: Chat): { status: SideChatSummary["status"]; title: string; toolActivity: boolean; interrupted: boolean } | null => {
    const record = chat.side ? sideChats.get(chat.side.id) : undefined;
    if (!record) return null;
    const status = chat.status === "disposed" ? record.lastStatus : sideStatusOf(chat.status, chat.pendingCount > 0);
    return {
      status,
      title: (chat.title || record.title).slice(0, 80),
      // Every tool counts, a read included: the guard is about the shared worktree, and a read is not proof either way.
      toolActivity: record.toolActivity || (!record.readOnly && chat.hasToolCall),
      // A run in progress is not interrupted; anything else keeps the load-time mark until a turn starts.
      interrupted: status === "running" ? false : record.interrupted,
    };
  };
  manager.onStructural = (chat) => {
    // A tool call may have changed the work tree: the git row's cached status is refreshed on its next look.
    if (!chat.owner && !chat.side && !chat.purpose) invalidateGitStatus(chat.workspace.path);
    const side = chat.side;
    const facts = sideFacts(chat);
    if (!side || !facts) return;
    void sideChats
      .update(side.id, { lastStatus: facts.status, title: facts.title, toolActivity: facts.toolActivity, interrupted: facts.interrupted })
      .then((changed) => {
        if (changed) announceSideChats(side.parentSessionId);
      })
      .catch(() => undefined);
  };
  // A person's run in a session puts it in the unified inbox for every device. Most harnesses name a new
  // session on its first prompt, after the run started, so the session's assignment records it too.
  // Only a person's own chat: Board rooms, side threads, hidden writers, a delegated child (its parent lists it)
  // and a routine's run (its verdict is the news) stay out.
  const inboxEligible = (chat: Chat): boolean =>
    chat.ranHere && !chat.owner && !chat.side && !chat.purpose && chat.lineage === undefined && !routineRuns.ownsChat(chat.chatId) && !(chat.sessionId !== null && routineRuns.ownsSession(chat.sessionId));
  const noteInbox = (chat: Chat): void => {
    if (!chat.sessionId || !inboxEligible(chat)) return;
    void marks.noteWorked(chat.sessionId).catch((error: unknown) => log(`inbox mark for ${chat.sessionId}: ${errorMessage(error)}`));
  };
  // Routine ownership, bot tags, and pending side records become durable on assignment.
  manager.onSessionOfChat = (chat) => {
    if (fallbackLineage.has(chat)) void handoffGrants.then((grants) => grants.forChat(chat));
    const sessionId = chat.sessionId;
    if (!sessionId) return;
    noteInbox(chat);
    // A mode picked before the harness named its session, or in a chat that has moved on to a new one.
    keepMode(chat);
    // A chat started as a bot profile tags its session here: the id can appear long after the
    // chat did (on its first prompt, on most harnesses), and this hook runs for both the case
    // where it was already there at registration and the one where it arrived later. First tag
    // wins, so a re-tag can never move work to another bot.
    if (routineRuns.ownsChat(chat.chatId)) void marks.setOrigin(sessionId, "routine").catch((error: unknown) => log(`routine mark for ${sessionId}: ${errorMessage(error)}`));
    if (chat.bot) void marks.setBot(sessionId, chat.bot.id).catch((error: unknown) => log(`bot tag for ${sessionId}: ${errorMessage(error)}`));
    const side = chat.side;
    if (!side) return;
    void sideChats
      .assignSession(side.id, sessionId)
      .then((changed) => {
        if (changed) announceSideChats(side.parentSessionId);
      })
      .catch(() => undefined);
  };
  // A chat that replaced its own session (a harness /clear or /new): its record follows it, or a
  // parent's children follow the parent; either way the store is never left keyed by a dead id.
  manager.onSessionChanged = (chat, previousSessionId) => {
    const next = chat.sessionId;
    const side = chat.side;
    if (!next) return;
    if (side) {
      void sideChats
        .rekey(side.id, next)
        .then((changed) => {
          if (changed) announceSideChats(side.parentSessionId);
        })
        .catch(() => undefined);
      return;
    }
    void sideChats
      .reparent(previousSessionId, next)
      .then((changed) => {
        if (changed) announceSideChats(next);
      })
      .catch(() => undefined);
  };
  manager.sideChatsFor = (chat) => (chat.sessionId ? sideSummaries(chat.sessionId) : []);
  // A resume nobody passed an attachment to still learns the session is a side chat's.
  manager.sideForSession = (harnessId, nativeId) => {
    const record = sideChats.forSession(`${harnessId}:${nativeId}`);
    return record ? sideChats.attachment(record, liveParent(record.parentSessionId)?.chatId ?? null) : undefined;
  };
  /**
   * Why a native session is not the user's own chat, or null: a Board membership's, a routine's,
   * or a side chat's (active or discarded). One place, because a surface that forgets one lists
   * a transcript the user never meant to see there.
   */
  const hiddenKind = (harnessId: string, nativeId: string): "board" | "routine" | "side" | null => {
    if (deps.boards?.ownsNativeSession(harnessId, nativeId)) return "board";
    const id = `${harnessId}:${nativeId}`;
    if (routineRuns.ownsSession(id)) return "routine";
    return sideChats.ownsSession(id) ? "side" : null;
  };
  /** What a route says when it is asked for a session that is not the user's own chat. */
  const hiddenSessionText = (kind: "board" | "routine" | "side"): string =>
    kind === "board" ? "That session belongs to a Board room" : kind === "routine" ? "That session belongs to a routine's run" : "That session belongs to a side chat";

  /** A side chat's one-line title: the question's opening words, which it also gives the harness. */
  const sideTitle = (question: string): string => question.replace(/\s+/g, " ").trim().slice(0, 80);

  const limits = deps.limits ?? Limits.inMemory(registry);
  let fallbackSettings = deps.fallbacks ?? fallbacksOf();
  type Offer = { stop: LimitStop; entry: FallbackEntry; how: HandoffHow; lineage: FallbackLineage; target: string };
  const offers = new WeakMap<Chat, Offer>();
  const fallbackLineage = new WeakMap<Chat, FallbackLineage>();
  const offerId = (stop: LimitStop) => `fallback:${stop.id}`;
  manager.onLimits = (account) => limits.report(account);
  manager.limitedSources = async (source) => [...await limits.limitedSources(source)];
  const notifier = deps.notifier ?? Notifier.inMemory();
  const presence = deps.presence ?? PresenceTable.inMemory();
  // The server's own machine, sampled on a cadence: a warning or a recovery is one quiet
  // overview event (the client toasts it), and /api/health carries the state for the doctor.
  // A test passes its own monitor, so nothing samples then.
  const pressure = deps.pressure ?? new PressureMonitor();
  const pressureTimer = deps.pressure
    ? null
    : setInterval(() => {
        const verdict = pressure.push(PressureMonitor.read(), Date.now());
        if (verdict) notePressure(verdict === "warn" ? "warn" : "ok");
      }, 15_000);
  pressureTimer?.unref();
  const modelCatalog = deps.modelCatalog ?? new ModelCatalog(deps.stateDir ? path.join(deps.stateDir, "model-catalog.json") : null);
  const modelScores = new ModelScores(deps.stateDir);
  // The tool-card normalizer: off unless config.yml turns it on, and inert without a settings folder
  // (a test's app). Its config is read at each decision, so a saved change needs no restart.
  const normalizer =
    deps.normalizer ??
    new NormalizerService({
      config: () => (deps.settings ? normalizerSettings(deps.settings) : null),
      home: () => deps.home,
      cacheFile: deps.stateDir ? path.join(deps.stateDir, "normalizer-cache.json") : null,
      // "This chat's model" and "Another agent": a hidden read-only chat of the one harness or the other.
      ask: async ({ chatId, harness, model, prompt, timeoutMs }) => {
        // The Test has no chat of its own, so it borrows the one last worked in.
        const ordinary = manager.list().filter((c) => !c.owner && !c.side && !c.purpose && c.status !== "disposed").sort((a, b) => b.lastActivity - a.lastActivity);
        const chat = ordinary.find((c) => c.chatId === chatId) ?? (chatId === null ? ordinary[0] : manager.peek(chatId));
        const adapter = harness ? registry.get(harness) : chat?.adapter;
        if (!adapter || (harness && !registry.isAvailable(adapter.id))) return { ok: false, reason: harness ? `${harness} is not available here` : "Open a chat first: this source uses its model" };
        const workspace = chat?.workspace ?? workspaces.opened().at(-1);
        if (!workspace) return { ok: false, reason: "Open a project first" };
        return runWriter(
          { chats: manager, hide: (sessionId) => routineRuns.hideSession(sessionId), timeoutMs },
          { adapter, model: harness ? model : (chat?.snapshot().config.model ?? null), workspace, prompt, purpose: "card-reader", noun: "tool cards", stoppedReason: "Stopped", sessionName: "Tool card" },
        );
      },
    });
  manager.normalizer = normalizer;
  manager.placeholderConfig = async (adapterId, cwd) => {
    const saved = await modelCatalog.peek(adapterId, cwd);
    return saved && saved.models.length > 0 ? { model: null, thinkingLevel: null, models: saved.models, thinkingLevels: saved.thinkingLevels } : null;
  };
  manager.configLearned = (adapterId, cwd, config) => void modelCatalog.learn(adapterId, cwd, config).catch(() => undefined);
  const chatSearcher = new ChatSearcher();
  const usageReader = new UsageReader();
  if (deps.checkpointsDir) manager.checkpoints = { service: new Checkpoints(deps.checkpointsDir), sessionsDir: path.join(deps.checkpointsDir, "sessions") };
  manager.onNews = (chat, kind, text, request) => {
    // A finished run's edits settle the work tree: the git row must not keep the status cached mid-run.
    invalidateGitStatus(chat.workspace.path);
    // A board-owned chat's runs are the room's business: the room sends its own notes. A side
    // thread's too: it is a question asked beside its parent, not a run that needs a phone.
    // A side chat's finished or failed run is nobody's phone news, and its own transcript says so.
    // An approval is the exception: the pane may be closed, and only the person can answer it. The
    // title names its side relationship, never the side question itself.
    if (chat.side) {
      if (kind !== "ask" || !request) return;
      if (presence.viewed({ chatId: chat.chatId })) return;
      const answers = approvalAnswers(request);
      const parentTitle = liveParent(chat.side.parentSessionId)?.title ?? sideChats.get(chat.side.id)?.title ?? "";
      notifier.notify({
        kind: "ask",
        chatId: chat.chatId,
        sessionId: chat.sessionId,
        title: `Side chat · ${parentTitle || "another chat"}`,
        body: request.title,
        ...(answers ? { approval: { requestId: request.id, ...answers } } : {}),
      });
      return;
    }
    if (chat.owner || chat.purpose) return;
    // A delegated child's finished or failed run is the parent agent's news, not the phone's: the
    // orchestrator wakes the parent with it. An ask (a question or an approval) still reaches the
    // user, who is the only one who can answer it.
    if (chat.lineage !== undefined && kind !== "ask") return;
    // A routine's run is the routine's news: one note when the run ends with something to
    // say (routine-runner.ts posts it), not one per finished turn of a chat nobody opened.
    if (chat.sessionId && routineRuns.ownsSession(chat.sessionId) && kind !== "ask") return;
    // The user already watches this chat on some connected client, visibly focused: the note would reach for a screen it is on.
    if (presence.viewed({ chatId: chat.chatId })) return;
    // An approval's note carries its two answers, so the notification's own buttons can send one.
    const answers = request ? approvalAnswers(request) : null;
    notifier.notify({
      kind,
      chatId: chat.chatId,
      sessionId: chat.sessionId,
      title: chat.title || "New chat",
      body: text,
      ...(request && answers ? { approval: { requestId: request.id, ...answers } } : {}),
    });
    if ((kind === "ask" || kind === "error") && chat.sessionId) marks.wake(chat.sessionId);
  };
  // A run starting brings a settled session back to the list (that is what settled meant), but
  // not a snoozed one: a snooze that keeps working stays quiet until it fails or asks for
  // something, when the note above wakes it. A run also takes a parked chat back: its mark
  // said the live chat was gone, and a chat that works is not parked any more.
  manager.onRunStart = (chat) => {
    const offer = offers.get(chat);
    if (offer) {
      offers.delete(chat);
      chat.fallbackNotice(offerId(offer.stop), "Fallback offer closed.");
    }
    if (chat.owner || chat.side || chat.purpose) return;
    if (chat.sessionId) {
      marks.unsettle(chat.sessionId);
      void marks.set(chat.sessionId, { parked: false }).catch(() => undefined);
      noteInbox(chat);
    }
  };
  // Hibernation: the manager parks (disposes) an idle chat that has stayed hidden — unviewed
  // and unread — past config.yml's `hibernate_after_minutes`, and this records why the live
  // chat is gone. The session id is the mark's key, so the same chat reopens as the same
  // native session; the mark goes when a run starts (above) or the session is read.
  // The mark callback is separate from enabling the policy: it records a parked mark only when
  // final automatic removal of a parked shell actually happens, never on child release under readers.
  manager.hibernate = {
    afterMs: deps.hibernateAfterMs ?? 0,
    maxLiveChats: deps.maxLiveChats ?? 0,
    hibernateAfterExplicit: deps.hibernateAfterExplicit === true,
    onParked: (chat) => {
      if (chat.owner || chat.side || chat.purpose || !chat.sessionId) return;
      void marks.set(chat.sessionId, { parked: true }).catch(() => undefined);
    },
  };
  const log = deps.log ?? ((m: string) => console.error(m));
  // The memory book: config.yml's `memory:` block is re-read per request; off means nothing is created.
  const book = deps.book ?? new BookService({
    config: () => userConfig(),
    env: process.env,
    home: deps.home,
    stateDir: deps.stateDir ?? null,
    log,
  });
  manager.memory = book;
  manager.suggestions = () => promptSuggestionsEnabled(deps.settings?.configDir ?? deps.configDir ?? null);
  // The web tools: one lazy pi-web-access MCP child, shared by every chat, proxied through the catalogue.
  const web = deps.web ?? new WebTools({ config: () => userConfig(), env: process.env, home: deps.home, log });
  manager.web = web;
  // Automatic capture runs beside the book service: on each settled run, and once per project for old digests.
  const captureQueue =
    deps.capture ??
    new CaptureQueue({
      book,
      config: () => userConfig(),
      env: process.env,
      knowsSecret: (text, chat) => orchestration.holdsKnownSecret(text, chat),
      ...(deps.captureTimeoutMs !== undefined ? { timeoutMs: deps.captureTimeoutMs } : {}),
      ...(deps.captureRetryDelayMs !== undefined ? { retryDelayMs: deps.captureRetryDelayMs } : {}),
      log,
    });
  book.captureStatus = () => captureQueue.status();
  book.onProjectUsed = (project) => captureQueue.expireOnce(project);
  manager.onSettled = (chat) => captureQueue.noteSettled(chat);
  const prWatchesPromise = deps.prWatches ?? Promise.resolve(PrWatches.open(deps.stateDir ?? null, async (watch, report) => {
    const ws = await workspaces.get(watch.workspaceId);
    const nativeId = watch.nativeId.startsWith(`${watch.harnessId}:`) ? watch.nativeId.slice(watch.harnessId.length + 1) : watch.nativeId;
    // A reaped chat's stable native session is the one owner. No peer in the same project is a substitute.
    let chat = manager.liveChatFor(watch.harnessId, nativeId) ?? null;
    const adapter = await availableAdapter(watch.harnessId);
    chat ??= await manager.resume(adapter, ws, nativeId);
    if (!chat) throw new ChatError(404, "session_not_found", "This watched session is no longer available");
    const mode = chat.status === "running" ? chat.snapshot().capabilities.supportsSteer ? "steer" : chat.snapshot().capabilities.supportsFollowUp ? "followUp" : null : "normal";
    if (mode === null) throw new ChatError(409, "chat_busy", "The owner chat has no queue: retain the activity for a later poll");
    await chat.send(report, mode, [], { origin: "agent" });
  }, (id) => workspaces.get(id)));
  // A broken config.yml keeps the defaults here; the server logged why at startup.
  const userConfig = () => {
    try {
      return readUserConfig(deps.configDir ?? null)?.config;
    } catch {
      return undefined;
    }
  };
  /** config.yml as the Settings dialog writes it (its folder), for what that dialog and the model pickers save. */
  const settingsFileConfig = (dir: string) => {
    try {
      return readUserConfig(dir)?.config;
    } catch {
      return undefined;
    }
  };
  // Limited-session invitations (grants.ts): in the state folder when one exists, in
  // memory when absent (tests). The per-route gate resolves the session's list at each
  // use, so a revocation or an edit applies without a restart; only the secret's hash
  // is kept, and a failed save is logged rather than left to reject unattended.
  const invites = deps.invites ?? new InviteStore(deps.stateDir ? invitesFileOf(deps.stateDir) : null, log);
  const guests = deps.guests ?? new GuestStore(deps.stateDir ? `${deps.stateDir}/guest-sessions.json` : null);
  const pages = deps.pages ?? PinnedPages.open(deps.stateDir ?? null);
  // The store reads its file once, at construction; the first request awaits that read
  // (express 5 runs async middlewares), so no gate resolves before the list is loaded.
  const grantsOf: GrantsOfFn = async (req, res) => {
    // A guest link's cookie is never a session: it has no grants at all, and requireAuth
    // refuses it on every owner route (even on a local server without a password).
    if (security.guestBrowserKey(req, res.locals.authority as string) !== null) return [];
    // A limited session names one invitation; anything else is the owner's full session.
    // An id that no longer exists — revoked, or from before invitations had a secret —
    // resolves to an empty list, so every gate refuses with 403 missing_grant.
    const invite = security.inviteId(req, res.locals.authority as string);
    return invite === null ? null : (await invites.getAfterLoad(invite))?.grants ?? [];
  };
  const requireGrant = makeRequireGrant(grantsOf);

  /**
   * A proposal card's Edit answer carries free text, and that text becomes what is written: a
   * memory row, or a routine's prompt. That is a write, not an approval, so it also needs
   * `boards.manage`. Accepting the model's own proposal stays an approval. A room namespaces its
   * card ids by invocation (`<invocation>:mem-…`), so the check reads the id's last segment.
   */
  const freeTextCardGrant = (req: Request<{ id: string; requestId: string }>, res: Response, next: NextFunction): void => {
    const id = req.params.requestId;
    const raw = id.slice(id.lastIndexOf(":") + 1);
    const edit = raw.endsWith("-edit") && (raw.startsWith(MEM_REQUEST_PREFIX) || raw.startsWith(RTN_REQUEST_PREFIX));
    if (!edit) return next();
    return requireGrant("boards.manage")(req, res, next);
  };
  // Delegated tasks: one record store in the state folder, shared by every chat in this process.
  // The limits come from config.yml, read at each use, so a changed number needs no restart.
  const orchestrationLimits = deps.orchestrationLimits ?? (() => DEFAULT_ORCHESTRATION_LIMITS);
  const modelPolicy = deps.orchestrationModelPolicy ?? (() => orchestrationModelPolicy(userConfig()));
  // Review-gated integration (review.ts): finished isolated workers are recorded here for a
  // person's review; the apply is races.ts's own head-checked patch. Created before the
  // orchestrator, which hands it the finished isolated workers and reads the decisions back.
  const projectTrees = deps.stateDir ? new ManagedWorktrees() : undefined;
  const integrationLedger = await IntegrationReview.open(deps.stateDir, reviewFileDiff).catch((error: unknown) => {
    log(`orchestration: could not open the review ledger: ${errorMessage(error)}`);
    return undefined;
  });
  // The PR watch store opens asynchronously (just below the orchestrator); the PR tools read it
  // through this lazy ref, so a watch call before the open completes answers "not wired" rather
  // than racing the store. A test's injected store is used directly.
  const injectedWatches = deps.prWatches;
  let prWatchesReady: PrWatches | undefined;
  void (prWatchesPromise as Promise<PrWatches>).then((store) => {
    prWatchesReady = store;
  });
  const orchestration = new Orchestrator({
    chats: manager,
    registry,
    workspaces,
    ...(deps.boards ? { boards: deps.boards } : {}),
    ...(projectTrees ? { trees: projectTrees } : {}),
    ...(integrationLedger ? { review: integrationLedger } : {}),
    file: deps.stateDir ? path.join(deps.stateDir, "orchestration", "tasks.json") : null,
    ...(deps.orchestrationWakeCoalesceMs !== undefined ? { wakeCoalesceMs: deps.orchestrationWakeCoalesceMs } : {}),
    decisionsFile: deps.stateDir ? path.join(deps.stateDir, "orchestration", "decisions.json") : null,
    routineProposalsFile: deps.stateDir ? path.join(deps.stateDir, "orchestration", "routine-proposals.json") : null,
    // A person's Accept on a `routine_propose` card creates through the dialog's own save, below.
    saveRoutine: (input) => saveRoutine(input),
    statuses: agentStatuses,
    memory: book,
    web,
    // A handed-off chat reads where it came from: the source chat while it is open, else its session's file.
    handoffSource: async (caller) => {
      const g = (await handoffGrants).forChat({ chatId: caller.chatId, harnessId: caller.adapter.id, nativeId: caller.nativeId });
      if (!g) return null;
      const live = manager.liveChatFor(g.sourceHarness, g.sourceNativeId);
      // Numbered as the handoff numbered them: with the turns from before a compaction.
      if (live) return { from: g.from, items: [...(await live.earlier()), ...live.snapshot().items] };
      const source = registry.get(g.sourceHarness);
      const session = { cwd: g.cwd, nativeId: g.sourceNativeId };
      const read = await source?.readTranscript?.(session).catch(() => null);
      return read ? { from: g.from, items: [...(await earlierItems(source, session, read.items)), ...visibleItems(read.items)] } : "gone";
    },
    // A bound resident's session is tagged with its bot (first tag wins, as bot threads are),
    // so it shows under that bot in Team; residents and bots keep their own stores.
    tagSession: (sessionId, botId) => {
      void marks.setBot(sessionId, botId).catch((error: unknown) => log(`bot tag for ${sessionId}: ${errorMessage(error)}`));
    },
    // A resident's binding owns its tag: unbinding clears it, rebinding moves it (never steals another's).
    replaceBot: (sessionId, from, to) => {
      void marks.replaceBot(sessionId, from, to).catch((error: unknown) => log(`bot tag for ${sessionId}: ${errorMessage(error)}`));
    },
    // The shared agent profiles come from config.yml, read at each use, so a Settings
    // change lists them (and applies to a delegation) without a restart.
    // Shared profiles are agents now (Board bots, folded in at startup), so the orchestrator lists and finds them as bots.
    modelCatalog,
    limits: orchestrationLimits,
    modelPolicy,
    budgetNotes: claimBudgetLine,
    // The PR watches resolve asynchronously (just below); the tool reads them lazily, so a
    // watch call before the open completes says so rather than racing the store.
    ...(injectedWatches ? { prWatches: () => injectedWatches } : { prWatches: () => prWatchesReady }),
    heartbeats,
    log,
  });
  // Chats read their lineage and their tasks from the records, so a resumed chat still knows
  // what it is; the load starts here and marks what the last process left running.
  manager.lineageFor = (chat) => orchestration.lineageOf(chat);
  manager.delegatedSession = (harnessId, nativeId) => orchestration.isDelegatedSession(harnessId, nativeId);
  manager.delegatedProfile = (harnessId, nativeId) => orchestration.delegatedProfileFor(harnessId, nativeId);
  manager.tasksFor = (chat) => orchestration.tasksFor(chat);
  manager.planFor = (chat) => orchestration.planFor(chat);
  // A parent that was closed when a report was written (or when the last process died) gets it here.
  manager.onRegistered = (chat) => {
    invalidateSessions();
    void orchestration.registered(chat).catch((error: unknown) => log(`orchestration: could not deliver a report: ${errorMessage(error)}`));
  };
  manager.onDenied = (chat, request, reason) => orchestration.denied(chat, request, reason);
  void orchestration.start().catch((error: unknown) => log(`orchestration: could not load task records: ${errorMessage(error)}`));
  // What this process serves as the web bundle: a page compares it with the build
  // it loaded to notice a deploy (the binary embeds the bundle; a source run has
  // dist/web). "dev" when neither exists, which the client then ignores.
  const build = buildIdOf(embeddedWeb()?.get("/index.html")?.text ?? (deps.webDir ? readIndexHtml(deps.webDir) : null));
  // Retried mutating requests: one answer per Idempotency-Key, kept for ten minutes in this
  // process only. A key belongs to the session that sent it (local use is its own session).
  const idempotency = new Idempotency({
    // A handoff may wait on a model writing its briefing: a repeat of it waits that long (and a little more), no other route longer.
    waitFor: (req) => (req.method === "POST" && /^\/chats\/[^/]+\/handoff$/.test(req.path) ? (deps.handoffWaitMs ?? (deps.handoffWriterTimeoutMs ?? WRITER_TIMEOUT_MS) + 5_000) : undefined),
    // A handoff's answer holds a whole chat, more than a key may keep: its replay keeps the small fields and reads the chat back.
    rehydrate: async (kept) => {
      const note = kept as { kind?: string; chatId?: string; how?: HandoffDone; turns?: number; fallback?: string | null; writer?: HandoffResult["writer"] };
      if (note.kind !== "handoff" || !note.chatId || !note.how || note.turns === undefined) return null;
      const moved = manager.peek(note.chatId);
      if (!moved) return { status: 409, body: { error: "That handoff went through, but its new chat has since been closed; open it from the session list", code: "handoff_chat_gone", chatId: note.chatId } };
      return { status: 201, body: { chatId: note.chatId, snapshot: moved.snapshot(), how: note.how, turns: note.turns, fallback: note.fallback ?? null, ...(note.writer ? { writer: note.writer } : {}) } satisfies HandoffResult };
    },
    who: (req, res) => (res.locals.local === true ? "local" : (security.sessionId(req, res.locals.authority as string) ?? "remote")),
  });

  const app = express();
  app.locals.webTools = web;
  app.locals.captureQueue = captureQueue;
  app.disable("x-powered-by");
  app.set("etag", false);
  // The render-doc page serves its own CSP header (see the route below); the global
  // helmet CSP would add a *second* one and the browser enforces the stricter, which
  // would forbid that page's own framing from the same origin. So helmet skips it.
  app.use((req, res, next) => {
    if ((req.path.startsWith("/api/render/") && req.path.endsWith("/doc")) || req.path === "/terminal-shell.html" || /^\/api\/(?:chats|rooms)\/[^/]+\/requests\/[^/]+\/form$/.test(req.path)) return next();
    helmet({
      contentSecurityPolicy: {
        useDefaults: false,
        directives: {
          "default-src": ["'self'"],
          "script-src": ["'self'"],
          "style-src": ["'self'"],
          "img-src": ["'self'", "data:"],
          "font-src": ["'self'"],
          "connect-src": ["'self'"],
          "media-src": ["'self'", "blob:"],
          "object-src": ["'none'"],
          "base-uri": ["'none'"],
          "form-action": ["'self'"],
          "frame-ancestors": ["'none'"],
        },
      },
      referrerPolicy: { policy: "no-referrer" },
      crossOriginEmbedderPolicy: false,
      strictTransportSecurity: false,
    })(req, res, next);
  });
  /** Page guests get their own small API; chat history and a composer stay closed. */
  const pageTarget = async (req: Request, res: Response): Promise<PinnedPage> => {
    const key = security.guestBrowserKey(req, res.locals.authority as string);
    if (!key) throw new ChatError(401, "guest_required", "No active guest session admitted");
    const guest = await guests.session(key);
    const target = await guests.target(guest.id);
    if (target.kind !== "page") throw new ChatError(403, "wrong_guest", "This guest link opens a chat, not a pinned page");
    return pages.view(target.owner, guests, target.renderId).catch(() => {
      throw new ChatError(410, "guest_expired", "This page was unpinned; its guest link has been revoked");
    });
  };
  app.use(security.trust);
  app.post("/api/page-guest/redeem", express.json({ limit: "8kb" }), async (req, res) => {
    const token = typeof req.body?.token === "string" ? req.body.token : "";
    const old = security.guestBrowserKey(req, res.locals.authority as string) ?? undefined;
    const active = await guests.redeem(token, old);
    if (!active.view.page) throw new ChatError(403, "wrong_guest", "This guest link opens a chat");
    res.setHeader("Set-Cookie", security.issueGuestCookie(res.locals.authority as string, res.locals.hostKind === "remote", active.browserKey));
    res.json({ guest: active.view });
  });

  app.get("/api/health", (_req, res) => {
    // The pressure state rides here (no auth needed, nothing secret): `awui doctor` reads
    // it while probing the port, as the machine's own view of the running server.
    res.json({ ok: true, build, pressure: pressure.status() });
  });

  // Sign-in for other devices; reachable without a session. A password sign-in is
  // full access, as it always was. A limited session never uses that password: it
  // presents one invitation's own secret (grants.ts), shown once at creation and kept
  // only as a hash, and the cookie then carries that invitation's id — every request
  // resolves the id's allow list, so a revocation or an edit applies at once and a
  // revoked invitation has no secret left to sign in with.
  app.post("/api/login", express.json({ limit: "8kb" }), async (req, res, next) => {
    const invite = typeof req.body?.invite === "string" ? req.body.invite.slice(0, 64) : "";
    const secret = typeof req.body?.inviteSecret === "string" ? req.body.inviteSecret.slice(0, 128) : "";
    if (secret === "") return next();
    if (invite === "") throw new ChatError(400, "invite_incomplete", "An invitation sign-in names the invitation and its secret");
    if (!(await invites.verifySecret(invite, secret))) throw new ChatError(401, "bad_invite", "That invitation's secret is wrong, or the invitation has been revoked");
    res.setHeader("Cache-Control", "no-store");
    res.setHeader("Set-Cookie", security.issueCookie(res.locals.authority as string, res.locals.hostKind === "remote", invite));
    res.json({ ok: true, limited: true });
  }, security.login);
  app.post("/api/logout", security.logout);

  // The render tool in a chat's harness child posts its page here. It is not a
  // browser session, so it authenticates with the random token the child was
  // spawned with (`AWUI_RENDER_TOKEN`) instead of a cookie; the token names the
  // one live chat the page belongs to. Mounted before requireAuth, and only
  // ever from loopback (the bind is authenticated by the token, not the host).
  app.post("/api/render", express.json({ limit: "600kb" }), async (req, res) => {
    const stateDir = deps.stateDir;
    if (!stateDir) throw new ChatError(404, "render_off", "HTML render is not wired on this server");
    const token = req.get("x-awui-render-token") ?? "";
    const chat = token !== "" ? manager.chatForRenderToken(token) : undefined;
    if (!chat) throw new ChatError(403, "bad_render_token", "Not a live chat's render token");
    // A room's child may publish: its valid chat-scoped token saves the page,
    // and its projected run record decides whether a pinned room receives it.
    if (chat.owner && chat.owner.kind !== "room") throw new ChatError(403, "bad_render_token", "Not a live chat's render token");
    const html = typeof req.body?.html === "string" ? req.body.html : "";
    const saved = await saveHtmlRender(stateDir, { html, title: req.body?.title, height: req.body?.height });
    // Only an existing pin receives this new document; rendering never silently creates one.
    const routine = routineRuns.routineForChat(chat.chatId);
    const botId = routine?.botId ?? (routine ? null : chat.bot?.id);
    if (saved && botId) await pages.add({ kind: "bot", id: botId }, saved, routine ? "routine" : "chat", Date.now(), true).catch((error: unknown) => log(`page version: ${errorMessage(error)}`));
    if (!saved) throw new ChatError(400, "bad_render", "Empty or oversized HTML document");
    res.json({ id: saved.id, url: `/api/chats/${chat.chatId}/html-render/${saved.id}` });
  });

  // Per-page agent actions use the render HTML tool's own chat-scoped token,
  // not the orchestrator's task namespace. Every action serves locally stored
  // HTML for an id the authenticated chat itself produces, never an arbitrary URL.
  app.post("/api/render/action", express.json({ limit: "16kb" }), async (req, res) => {
    const stateDir = deps.stateDir;
    if (!stateDir) throw new ChatError(404, "render_off", "The page driver is not wired on this server");
    const token = req.get("x-awui-render-token") ?? "";
    const chat = token !== "" ? manager.chatForRenderToken(token) : undefined;
    if (!chat || chat.owner) throw new ChatError(403, "bad_render_token", "Not this chat's render token");
    const result = await performRenderAction(stateDir, chat, renderActionSchema.parse(req.body));
    const response: { renderId: string; action: string; elements: unknown[]; console: string[]; image?: { id: string; url: string } } = {
      renderId: result.renderId,
      action: result.action,
      elements: result.elements,
      console: result.console,
    };
    const image = result.image?.length ? rememberImage("image/png", result.image.toString("base64")) : undefined;
    if (image) response.image = { id: image.id, url: `/api/images/${image.id}` };
    res.json(response);
  });

  // The orchestration tools in a chat's harness child call back here to delegate, watch, or  // read another chat. Like /api/render these routes sit before requireAuth and
  // authenticate with the random token the child was spawned with (`AWUI_ORCH_TOKEN`,
  // a header) rather than a cookie: the token names the one chat the call speaks for, so a
  // signed-in device elsewhere cannot mint one or reach another chat's tasks through it.
  /**
   * The surface answers only when it is wired and config.yml has not turned it off. The switch is
   * read now, not at startup: the Settings dialog's checkbox takes effect within a couple of seconds.
   */
  const orchOn = (): void => {
    if (!manager.orchestration) throw denial(404, "orch_off", "Orchestration is not wired on this server");
    if (!orchestrationLimits().enabled) throw denial(404, "orch_off", "Orchestration is turned off in config.yml (orchestration.enabled)");
  };
  const orchCaller = (req: Request): Chat => {
    orchOn();
    const token = req.get("x-awui-orch-token") ?? "";
    const chat = token !== "" ? manager.chatForOrchToken(token) : undefined;
    if (!chat) throw denial(401, "bad_orch_token", "Not a live chat's orchestration token");
    // Board-owned and side chats never get a token, and must not borrow one through this route either.
    if (chat.owner || chat.side) throw denial(401, "bad_orch_token", "Not a live chat's orchestration token");
    // A token is good for 12 hours; a chat restart (a resume) mints a fresh one.
    if ((chat.orchestration?.expiresAt ?? 0) <= Date.now()) throw denial(401, "orch_token_expired", "This chat's tool token expired; restart the chat to get a new one");
    return chat;
  };

  /**
   * The bridges read `{ ok: false, code, message }`, not the server's `{ error, code }`, so
   * both routes answer a ChatError in their own shape: same status and code, one field
   * named for the model that will read it. Anything else goes to the server's mapping.
   */
  const orchFailed = (res: Response, error: unknown): boolean => {
    if (!(error instanceof ChatError)) return false;
    res.status(error.status).json({ ok: false, code: error.code, message: error.message });
    return true;
  };

  /** The tool catalogue, fetched once by each bridge: one description, one parameter schema. */
  app.get("/api/orchestration/tools", async (req, res) => {
    try {
      // The catalogue is the same for every chat and a starting child asks for it before its chat
      // exists, so a token minted for a child that is still starting is enough here (calls are not).
      const token = req.get("x-awui-orch-token") ?? "";
      orchOn();
      if (token === "" || !manager.knowsOrchToken(token)) throw denial(401, "bad_orch_token", "Not a live chat's orchestration token");
      // A caller's actual read-only harness or plan/read-only mode leaves its writes out. A reserved token
      // from a starting child has no chat to classify yet and receives the ordinary bridge catalogue.
      // The gateway and both bridges derive their catalogue from the caller's current actual mode.
      const caller = manager.chatForOrchToken(token);
      const tools = toolsForCaller(false, caller ? callerKind(caller) : "normal", book.enabled(), web.listed(caller?.adapter.id ?? ""));
      res.json({ tools: tools.map(({ name, description, parameters }) => ({ name, description, parameters })), instructions: ORCH_INSTRUCTIONS });
    } catch (error) {
      if (!orchFailed(res, error)) throw error;
    }
  });
  /**
   * The orchestration skills as MCP prompts (council, advisor, handoff). The words come from
   * skills/<name>/SKILL.md — read by orchestration/skills.ts, from the repo or the binary's
   * embedded copy — so the file an agent can read and the prompt a client offers cannot drift.
   * Same token rule as the catalogue: a starting child may read them before its chat exists.
   */
  app.get("/api/orchestration/prompts", async (req, res) => {
    try {
      const token = req.get("x-awui-orch-token") ?? "";
      orchOn();
      if (token === "" || !manager.knowsOrchToken(token)) throw denial(401, "bad_orch_token", "Not a live chat's orchestration token");
      const all = await orchestrationSkills();
      // `?name=council` narrows the answer to one skill, for an agent that reads it with curl (Pi and omp have no prompt mechanism).
      const only = typeof req.query.name === "string" ? req.query.name : null;
      const skills = only === null ? all : all.filter((skill) => skill.name === only);
      if (only !== null && skills.length === 0) throw denial(400, "invalid_request", `No skill named ${only}; they are ${all.map((skill) => skill.name).join(", ")}`);
      res.json({ prompts: skills.map(({ name, description, text }) => ({ name, description, text })) });
    } catch (error) {
      if (!orchFailed(res, error)) throw error;
    }
  });

  app.post("/api/orchestration/call", express.json({ limit: "512kb" }), async (req, res) => {
    try {
      const chat = orchCaller(req);
      const input = body(orchCallSchema, req);
      const out = await orchestration.run(input.tool, input.args ?? {}, chat);
      res.json({ ok: true, text: out.text, data: out.data, ...(out.truncated !== undefined ? { truncated: out.truncated } : {}) });
    } catch (error) {
      if (!orchFailed(res, error)) throw error;
    }
  });
  /**
   * The same tools as an MCP server over streamable HTTP: what a harness that can mount an HTTP
   * MCP server connects to per chat, so no Node child is spawned for it. Stateless — every POST is
   * one JSON-RPC message and one answer, and a notification is answered 202 — so it needs no
   * session bookkeeping and a reconnecting client starts clean. The chat token travels in
   * `Authorization: Bearer` (what MCP clients send, and the one header a harness can point at an
   * environment variable), and is never echoed in a message, a header, or a log.
   */
  const orchMcpToken = (req: Request): string => {
    const match = /^Bearer\s+(\S+)$/.exec((req.get("authorization") ?? "").trim());
    return match?.[1] ?? "";
  };
  /**
   * The chat this message speaks for. A tool call needs the live chat itself; a handshake, the
   * catalogue, and the skills need only a token this server minted, because a starting child asks
   * for them before its chat is stamped onto the token (the same rule as the GET routes here).
   */
  const orchMcpCaller = (req: Request, needsChat: boolean): Chat | undefined => {
    orchOn();
    const token = orchMcpToken(req);
    if (token === "") throw denial(401, "bad_orch_token", "Not a live chat's orchestration token");
    const chat = manager.chatForOrchToken(token);
    if (chat) {
      if (chat.owner || chat.side) throw denial(401, "bad_orch_token", "Not a live chat's orchestration token");
      if ((chat.orchestration?.expiresAt ?? 0) <= Date.now()) throw denial(401, "orch_token_expired", "This chat's tool token expired; restart the chat to get a new one");
      return chat;
    }
    if (manager.knowsOrchToken(token) && !needsChat) return undefined;
    throw denial(401, "bad_orch_token", "Not a live chat's orchestration token");
  };
  /**
   * A body no JSON parser can read, answered as JSON-RPC's parse error rather than the route map's
   * generic envelope: an MCP client reads one or the other, and only this one tells it the message
   * was not a message. Any other body failure (too large) stays the map's.
   */
  const mcpBody = (req: Request, res: Response, next: NextFunction): void => {
    express.json({ limit: "512kb" })(req, res, (error?: unknown) => {
      if (!error) {
        next();
        return;
      }
      if ((error as { type?: unknown }).type !== "entity.parse.failed") {
        next(error);
        return;
      }
      res.status(400).json({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "Parse error" } });
    });
  };
  app.post("/api/orchestration/mcp", mcpBody, async (req, res) => {
    try {
      const chat = orchMcpCaller(req, isToolCall(req.body));
      const answered = await answerMcp(req.body, {
        tools: () => toolsForCaller(false, chat ? callerKind(chat) : "normal", book.enabled(), web.listed(chat?.adapter.id ?? "")),
        instructions: ORCH_INSTRUCTIONS,
        prompts: orchestrationSkills,
        call: async (name, args) => {
          // The chat was checked above for a call; this only satisfies the type when it was not.
          if (!chat) throw denial(401, "bad_orch_token", "Not a live chat's orchestration token");
          try {
            const out = await orchestration.run(name, args, chat);
            return { text: out.text };
          } catch (error) {
            // A refused call is a result the model reads, worded as the stdio bridge words it,
            // with the typed denial code carried beside the sentence.
            if (error instanceof ChatError) return { text: `${error.code}: ${error.message}`, failed: true, code: error.code as OrchDenialCode, message: error.message };
            // The tool's own schema refused the arguments: the same code the REST route answers, with
            // the issue the model has to fix instead of the route map's generic line.
            if (error instanceof ZodError) return { text: `invalid_request: ${error.issues[0]?.message ?? "Invalid request"}`, failed: true, code: "invalid_request", message: error.issues[0]?.message ?? "Invalid request" };
            throw error;
          }
        },
      });
      if (answered.body === null) {
        res.status(answered.status).end();
        return;
      }
      res.status(answered.status).json(answered.body);
    } catch (error) {
      if (!orchFailed(res, error)) throw error;
    }
  });
  // Streamable HTTP lets a server offer a GET stream back to the client. awui never sends a request
  // of its own, so it declines the way the spec asks — `405` with `Allow` — instead of a 404 that a
  // client reads as a broken endpoint and retries.
  const mcpNoStream = (_req: Request, res: Response): void => {
    res.setHeader("Allow", "POST");
    res.status(405).end();
  };
  app.get("/api/orchestration/mcp", mcpNoStream);
  app.delete("/api/orchestration/mcp", mcpNoStream);

  /**
   * A routine's webhook (routine-webhook.ts). The one /api route with no browser session:
   * a sender holds the routine's own secret and signs the body with it (HMAC-SHA256, as
   * GitHub does). It sits before requireAuth for that reason, answers 404 for a routine
   * that has no hook (so a scan learns nothing), is rate limited per routine, bounded to
   * one event's JSON, and only runs a routine whose filters the delivery passes.
   */
  const hookGate = new HookGate();
  app.post("/api/hooks/:id", express.json({ limit: MAX_HOOK_BODY, verify: (req, _res, buf) => void ((req as Request & { rawBody?: string }).rawBody = buf.toString("utf8")) }), async (req, res) => {
    const routine = routines.get(req.params.id);
    const hook = routine?.hook ?? null;
    if (!routine || !hook) throw new ChatError(404, "no_hook", "No such webhook");
    const raw = (req as Request & { rawBody?: string }).rawBody ?? "";
    const signature = req.get(SIGNATURE_HEADER) ?? req.get(GITHUB_SIGNATURE_HEADER);
    if (!signatureMatches(hook.secret, raw, signature)) throw new ChatError(401, "bad_signature", "The signature does not match this body and secret");
    if (!hookGate.allow(routine.id)) throw new ChatError(429, "hook_flood", `At most ${MAX_HOOKS_PER_HOUR} deliveries an hour for one routine`);
    const header = (name: string) => req.get(name);
    if (!hookMatches(hook, header, req.body)) {
      res.status(204).end();
      return;
    }
    if (!hookGate.first(routine.id, deliveryKey(hook, header, req.body))) {
      res.json({ ok: true, duplicate: true });
      return;
    }
    const prompted = { ...routine, prompt: hookPrompt(routine.prompt, req.body) };
    const ran = await runRoutineSlot(prompted);
    if (prompted.roomId) {
      if (ran.detail) throw new ChatError(409, "routine_failed", ran.detail);
      res.status(202).json({ ok: true, roomId: prompted.roomId, runId: ran.run?.id ?? null });
      return;
    }
    if (!ran.chat) throw new ChatError(409, "routine_skipped", ran.detail ?? "The precheck skipped this run");
    res.status(202).json({ ok: true, chatId: ran.chat.chatId, runId: ran.run?.id ?? null });
  });

  // Guest links are not logins. A redeemed token becomes one browser-scoped,
  // signed invitation whose chat is immutable and whose history is text-only.
  // Owner-only operations still require semantic grants elsewhere, so visitors can't make
  // themselves owners by knowing a URL or a shared invitation id. These routes sit above the
  // `/api` auth gate (the visitor's own routes below must), so the owner ones (list, create, send,
  // dismiss, revoke: everything under /api/guests but redeem) are signed in here: a request with
  // no cookie at all resolves to "full access" in grantsOf and would otherwise pass.
  // Page-only routes are beside the chat guest's: the global gate must not keep a
  // redeemed page browser out before its own target check, and no owner route gets it.
  app.get("/api/page-guest", async (req, res) => {
    const key = security.guestBrowserKey(req, res.locals.authority as string);
    if (!key) throw new ChatError(401, "guest_required", "No active guest session admitted");
    const page = await pageTarget(req, res);
    res.json({ title: page.title, expiresAt: (await guests.session(key)).expiresAt, page });
  });
  app.get("/api/page-guest/document/:renderId", async (req, res) => {
    const page = await pageTarget(req, res);
    const version = page.versions.find((row) => row.id === req.params.renderId);
    if (!version || !deps.stateDir) throw new ChatError(404, "page_not_found", "That version does not belong to this shared page");
    res.setHeader("Cache-Control", "no-store");
    sendPageDocument(res, (await readHtmlRender(deps.stateDir, version.id)) ?? null);
  });
  app.use("/api/guests", (req, res, next) => (req.path === "/redeem" ? next() : security.requireAuth(req, res, next)));

  app.get("/api/guests/:harnessId/:nativeId", requireGrant("chat.read"), async (req, res) => {
    res.json({ guests: await guests.list(req.params.harnessId, req.params.nativeId) });
  });
  app.post("/api/guests/:harnessId/:nativeId", requireGrant("chat.write"), express.json({ limit: "8kb" }), async (req, res) => {
    const source = req.body as Record<string, unknown> | undefined;
    if (typeof source?.workspaceId !== "string") throw new ChatError(400, "invalid_target", "The selected chat's project is required");
    const nativeId = Array.isArray(req.params.nativeId) ? req.params.nativeId[0] : req.params.nativeId;
    if (nativeId.length < 1 || nativeId.length > 512) throw new ChatError(400, "invalid_target", "This is not a signed-in native session");
    const harnessId = typeof req.params.harnessId === "string" ? req.params.harnessId : "";
    const adapter = registry.get(harnessId);
    if (!adapter) throw new ChatError(404, "unknown_harness", "The selected harness is not available");
    const workspace = await workspaces.get(source.workspaceId);
    const chat = manager.peek(`${harnessId}:${nativeId}`) ?? manager.list().find((candidate) => candidate.harnessId === harnessId && candidate.nativeId === nativeId) ?? await manager.resume(adapter, workspace, nativeId);
    if (chat.owner || chat.side || chat.purpose) throw new ChatError(403, "board_owned", "Board or side chats cannot be shared externally");
    const out = await guests.create({ harnessId, nativeId, workspace, title: chat.title });
    res.json({ guest: out.record, url: `/guest/${out.token}` });
  });
  app.post("/api/guests/redeem", express.json({ limit: "8kb" }), async (req, res) => {
    const token = typeof req.body?.token === "string" ? req.body.token : "";
    const activeCookie = security.guestBrowserKey(req, res.locals.authority as string) ?? undefined;
    const active = await guests.redeem(token, activeCookie ?? undefined);
    const sessionKey = active.browserKey;
    res.setHeader("Set-Cookie", security.issueGuestCookie(res.locals.authority as string, res.locals.hostKind === "remote", sessionKey));
    res.json({ guest: active.view });
  });
  app.get("/api/guest", async (req, res) => {
    const id = security.guestBrowserKey(req, res.locals.authority as string);
    if (!id) throw new ChatError(401, "guest_required", "No active guest session admitted");
    const guest = await guests.session(id);
    res.json(guest);
  });
  app.get("/api/guest/history", async (req, res) => {
    const id = security.guestBrowserKey(req, res.locals.authority as string);
    if (!id) throw new ChatError(401, "guest_required", "No active guest session admitted");
    const guest = await guests.session(id);
    const info = await guests.target(guest.id);
    if (info.kind === "page") throw new ChatError(403, "page_read_only", "A pinned-page link opens only that page");
    const adapter = registry.get(info.harnessId);
    if (!adapter) throw new ChatError(404, "unknown_harness", "No such harness");
    const workspace = await workspaces.get(info.workspace.id);
    const live = manager.liveChatFor(info.harnessId, info.nativeId);
    // A poll never starts a harness. A session handed to a terminal CLI has no live chat
    // here, and resuming it would be the second writer the handover lock forbids; the
    // stored transcript is all a text-only projection needs.
    const transcript = !live && adapter.readTranscript ? await adapter.readTranscript({ cwd: workspace.path, nativeId: info.nativeId }).catch(() => null) : null;
    const items = live ? live.snapshot().items : visibleItems(transcript?.items ?? []);
    res.json({ title: info.title, harnessId: info.harnessId, workspaceName: info.workspace.name, history: GuestStore.history(items), expiresAt: guest.expiresAt });
  });
  app.post("/api/guest/messages", express.json({ limit: "16kb" }), async (req, res) => {
    const id = security.guestBrowserKey(req, res.locals.authority as string);
    if (!id) throw new ChatError(401, "guest_required", "No active guest session admitted");
    if (typeof req.body?.text !== "string" || typeof req.body.requestId !== "string") throw new ChatError(400, "invalid_request", "Guest needs bounded text and a retry id");
    if ((await guests.session(id)).page) throw new ChatError(403, "page_read_only", "A pinned-page link has no message box");
    await guests.offer(id, req.body.requestId, req.body.text);
    res.status(202).json({ accepted: "owner_review" });
  });
  app.post("/api/guests/:id/messages/:messageId/send", requireGrant("chat.write"), async (req, res) => {
    const text = await guests.claim(req.params.id, req.params.messageId);
    if (text === null) throw new ChatError(404, "guest_message_missing", "No queued guest message to release");
    const ref = await guests.target(req.params.id);
    if (ref.kind === "page") throw new ChatError(403, "page_read_only", "A pinned-page link has no messages to release");
    await workspaces.get(ref.workspace.id);
    try {
      // A handed-over session is refused inside the resume, and the message goes back to
      // the queue like any other refusal: the owner can release it after reclaiming.
      const chat = await manager.resume(registry.get(ref.harnessId)!, ref.workspace, ref.nativeId);
      await chat.send(text, "normal", [], { origin: "guest" });
      await guests.markSent(req.params.id, req.params.messageId);
      res.json({ ok: true });
    } catch (error) {
      await guests.requeue(req.params.id, req.params.messageId);
      throw error;
    }
  });
  app.post("/api/guests/:id/messages/:messageId/dismiss", requireGrant("chat.write"), async (req, res) => {
    const result = await guests.dismiss(req.params.id, req.params.messageId);
    if (!result) throw new ChatError(404, "guest_message_missing", "No queued guest message to dismiss");
    res.json({ ok: true });
  });
  app.delete("/api/guests/:id", requireGrant("chat.write"), async (req, res) => {
    if ((await guests.target(req.params.id)).kind === "page") throw new ChatError(403, "page_read_only", "Revoke a pinned-page link from its Team page");
    if (!(await guests.revoke(req.params.id))) throw new ChatError(404, "guest_not_found", "No active guest invitation is available to revoke");
    res.json({ ok: true });
  });

  app.use("/api", security.requireAuth, (_req, res, next) => {
    // Session-bearing JSON must never be cached by a browser or proxy.
    res.setHeader("Cache-Control", "no-store");
    next();
  });
  // Large JSON answers go out compressed (compress.ts), whichever route sent them.
  app.use("/api", compressApi());
  // The render tool pair's server-side surface: harness children authenticate with their chat's
  // render token, like the legacy /api/render routes, while normal requireAuth and trust apply.
  const renderCaller = (req: Request): { stateDir: string; chat: Chat } => {
    const stateDir = deps.stateDir;
    if (!stateDir) throw new ChatError(404, "render_off", "HTML render is not wired on this server");
    const token = req.get("x-awui-render-token") ?? "";
    const chat = token !== "" ? manager.chatForRenderToken(token) : undefined;
    if (!chat || (chat.owner && chat.owner.kind !== "room")) throw new ChatError(403, "bad_render_token", "Not a live chat's render token");
    return { stateDir, chat };
  };
  app.get("/api/render/tools", async (req, res) => {
    // The catalogue names no chat, so a token minted for a child still starting may read it (as orchestration's does).
    const token = req.get("x-awui-render-token") ?? "";
    if (!deps.stateDir || token === "" || !manager.knowsRenderToken(token)) renderCaller(req);
    res.json({ tools: RENDER_TOOLS, instructions: RENDER_INSTRUCTIONS });
  });
  app.post("/api/render/call", express.json({ limit: "600kb" }), async (req, res) => {
    const { stateDir, chat } = renderCaller(req);
    const input = body(renderCallSchema, req);
    const routine = routineRuns.routineForChat(chat.chatId);
    const botId = routine?.botId ?? (routine ? null : chat.bot?.id);
    const outcome = await callRenderTool(stateDir, chat, input.tool, input.args ?? {}, {
      onPage: async (saved) => {
        // Only an existing pin receives this new document; rendering never silently creates one.
        if (botId) await pages.add({ kind: "bot", id: botId }, saved, routine ? "routine" : "chat", Date.now(), true).catch((error: unknown) => log(`page version: ${errorMessage(error)}`));
      },
    });
    res.json(outcome);
  });
  const voiceConfig = () => voiceConfigOf(
    deps.settings?.configDir ? settingsFileConfig(deps.settings.configDir) : userConfig(),
  );

  // This route reads raw audio after authentication and before the JSON parsers.
  const readVoiceAudio = express.raw({ type: () => true, limit: VOICE_MAX_BYTES, inflate: false });
  app.post("/api/voice/transcribe", requireGrant("chat.write"), async (req, res) => {
    const query = voiceQuery(req.query, req.get("content-type"));
    await new Promise<void>((resolve, reject) => readVoiceAudio(req, res, (error?: { status?: number }) => {
      if (!error) resolve();
      else if (error.status === 413) reject(new ChatError(413, "audio_too_large", "Recordings can be up to 12 MB"));
      else if (error.status === 415) reject(new ChatError(415, "unsupported_audio", "Unsupported audio type"));
      else reject(new ChatError(400, "invalid_request", "Malformed recording upload"));
    }));
    const controller = new AbortController();
    const abort = () => controller.abort();
    res.once("close", abort);
    try {
      const audio = Buffer.isBuffer(req.body) ? req.body : Buffer.alloc(0);
      res.json(await transcribeVoice(voiceConfig(), audio, query, controller.signal));
    } finally {
      res.off("close", abort);
    }
  });

  // Only a message and a side question may carry images; every other body stays small.
  const textJson = express.json({ limit: `${Math.ceil((MAX_MESSAGE_CHARS * 4) / 1024) + 64}kb` });
  const messageJson = express.json({
    limit: `${Math.ceil((MAX_MESSAGE_CHARS * 4 + MAX_IMAGES * Math.ceil(MAX_IMAGE_BYTES / 3) * 4) / 1024) + 64}kb`,
  });
  app.use("/api", (req, res, next) => {
    // An upload's body is the file itself, whatever type the browser names; its route reads it raw.
    if (req.method === "POST" && /^\/workspaces\/[^/]+\/upload$/.test(req.path)) return next();
    // Same for a harness mark: the browser sends the PNG's bytes with a content type of
    // its own choosing, so the PUT is matched before the JSON parsers and its route
    // reads the body raw (64 KiB limit on the route, which is the only one that takes it).
    if (req.method === "PUT" && /^\/settings\/harness-marks\/[^/]+$/.test(req.path)) return next();
    return (req.method === "POST" && /^\/(?:(?:chats|rooms)\/[^/]+\/messages|chats\/[^/]+\/side)$/.test(req.path) ? messageJson : textJson)(req, res, next);
  });

  app.post("/api/voice/speak", requireGrant("chat.write"), async (req, res) => {
    const { text, format } = body(speakVoiceSchema, req);
    const controller = new AbortController();
    const abort = () => controller.abort();
    res.once("close", abort);
    try {
      const { audio, type } = await speak(voiceConfig(), text, controller.signal, format);
      res.setHeader("Content-Type", type);
      res.setHeader("Cache-Control", "no-store");
      res.send(audio);
    } finally {
      res.off("close", abort);
    }
  });

  // A retried request whose answer was lost (a phone on a train) must not run twice: an
  // `Idempotency-Key` on a mutating call replays the first answer (idempotency.ts). It comes
  // after the body parsers, since the body it hashes is the parsed one, and it belongs to the
  // device whose session sent the key rather than to the whole server.
  app.use("/api", idempotency.handle);

  const browserSettings = () => uiSettings(userConfig());

  /** The theme a page boots with; the client's themeModeOf follows the same rule over the same two values. */
  const bootThemes = async (): Promise<BootTheme> => bootThemeOf(browserSettings().theme, await theme.get());
  /**
   * Whether this request would pass requireAuth: a guest link's cookie never does, and a local peer or a live
   * session does. The shell uses it, so an unauthenticated visitor is told no more than /api/theme tells them.
   */
  const signedIn = (req: Request, res: Response): boolean =>
    security.guestBrowserKey(req, res.locals.authority as string) === null && (res.locals.local === true || security.hasSession(req, res.locals.authority as string));

  const harnessMarks = new HarnessMarkStore(deps.stateDir);
  // The "Add an ACP agent" dialog's registry feed (acp-registry.ts). Its constructor only names a
  // folder: the CDN is asked when the dialog opens, never at startup.
  const acpRegistryFeed = new AcpRegistry(deps.stateDir ?? null);
  let statusAt = 0;
  /** A background status refresh already on its way, so a minute's rollover has one set of probes, not one per tab. */
  let statusRefresh: Promise<void> | null = null;
  const refreshStatusInBackground = (): Promise<void> => {
    statusRefresh ??= registry
      .refreshStatus()
      .then(() => {
        statusAt = Date.now();
      })
      .catch(() => undefined)
      .finally(() => {
        statusRefresh = null;
      });
    return statusRefresh;
  };
  /** Every harness's status in the person's order, a custom ACP agent's uploaded icon riding on its row (built-ins draw the web's own mark). */
  const harnessStatuses = () =>
    registry.status().map((h) => {
      const bytes = harnessMarks.read(h.id);
      return bytes ? { ...h, icon: `${markUrl(h.id)}?v=${markRevision(bytes)}` } : h;
    });

  app.get("/api/bootstrap", async (req, res) => {
    // Stale-while-revalidate: a page load past the minute is answered from the last status at once, and
    // the harnesses are probed behind it; one nobody has checked for ten minutes is waited for
    // (the paths that apply a settings change await their own recheck).
    const age = Date.now() - statusAt;
    if (req.query.refresh === "1" || age > 10 * 60_000) await refreshStatusInBackground();
    else if (age > 60_000) void refreshStatusInBackground();
    const t = await theme.get();
    const payload: Bootstrap = {
      version: deps.version,
      build,
      auth: {
        mode: res.locals.local === true ? "local" : "password",
        username: security.username,
        remoteEnabled: security.username !== null,
      },
      grants: await grantsOf(req, res),
      // A custom ACP agent's uploaded icon rides on its status row; built-ins draw the
      // web's own mark and carry none (the state folder decides, per id).
      harnesses: harnessStatuses(),
      roots: workspaces.rootList,
      home: deps.home,
      theme: { active: t.name ?? "built-in", ...(t.problem ? { problem: t.problem } : {}) },
      ui: browserSettings(),
      breakdown: breakdownRules(userConfig()),
      agentProfiles: agentProfiles(userConfig()),
      // Only where a save can land (a settings folder): elsewhere the pickers offer no star, Hide, or Add.
      ...(deps.settings?.configDir ? { modelPrefs: modelPrefsOf(settingsFileConfig(deps.settings.configDir)) } : {}),
      startHarness: registry.arranged() ? (registry.status().find((h) => h.enabled !== false && h.available)?.id ?? null) : null,
      pairing: { urls: deps.pairingUrls },
      limits: { maxMessageChars: MAX_MESSAGE_CHARS },
      voiceMode: voiceModeOf(voiceConfig()),
      ...(speaks(voiceConfig()) ? { voiceSpeak: true as const } : {}),
      // What an older terminal client may rely on: `/btw` and `/side` exist here.
      features: { sideChats: true, sideChatPick: true, sideChatAttachments: true },
    };
    res.json(payload);
  });

  // Settings: any signed-in device may read and change them (a save that would lock that device out is refused) and restart.
  const settingsCtx = (): SettingsContext => {
    if (!deps.settings) throw new ChatError(404, "no_settings", "Settings are not available on this server");
    return deps.settings;
  };
  const requester = (req: Request, res: Response): Requester => ({
    local: res.locals.local === true,
    kind: res.locals.hostKind as Requester["kind"],
    authority: String(res.locals.authority ?? ""),
    tailscaleUser: res.locals.hostKind === "remote" ? String(req.headers["tailscale-user-login"] ?? "").toLowerCase() || null : null,
  });
  /**
   * Plain reads are open to a signed-in device elsewhere; changing this machine's git
   * checkout — staging, committing, pushing, merging a stack, checking out a PR, or
   * applying a reviewed worker into the lead checkout — is not. Tailscale Serve arrives
   * via loopback but is still a remote device, so it needs the machine itself too.
   */
  const onThisMachine = (req: Request, res: Response): boolean => requester(req, res).local && res.locals.hostKind !== "remote" && !req.headers["tailscale-user-login"];
  const requireThisMachine = (req: Request, res: Response): void => {
    if (!onThisMachine(req, res)) throw new ChatError(403, "local_only", "Changing this machine's git checkout or pull requests needs the machine itself");
  };
  // The harnesses' own order rides along: the agent list's "Use the default order" goes back to it, and the
  // statuses the page holds already come in the person's order.
  const withDefaultOrder = (settings: ServerSettings): ServerSettings => ({ ...settings, harnessDefaultOrder: registry.list().map((a) => String(a.id)) });
  app.get("/api/settings", requireGrant("settings.manage"), (req, res) => {
    res.json({ ...withDefaultOrder(readSettings(settingsCtx(), true)), launchEditable: onThisMachine(req, res) });
  });
  app.put("/api/settings", requireGrant("settings.manage"), async (req, res) => {
    const ctx = settingsCtx();
    const patch = body(settingsPatchSchema, req);
    // Voice writes pick the trusted audio destination, executable model and provider credential.
    if (Object.keys(patch).some((key) => key.startsWith("voice")) && !onThisMachine(req, res)) {
      throw new ChatError(403, "local_only", "Voice settings can only be changed on the machine running the server");
    }
    // Memory capture settings pick an outbound endpoint and its key: this machine only.
    if (Object.keys(patch).some((key) => key.startsWith("memoryCapture")) && !onThisMachine(req, res)) {
      throw new ChatError(403, "local_only", "Memory capture settings can only be changed on the machine running the server");
    }
    // A harness's command, arguments and environment, and an instance, are a program this server runs: the machine itself
    // only (Tailscale Serve arrives over loopback but is another device). writeSettings refuses it again for any other caller.
    if ((patch.harnessLaunch !== undefined || patch.harnessInstances !== undefined || patch.acpAgents !== undefined) && !onThisMachine(req, res)) {
      throw new ChatError(403, "local_only", "A harness's command, arguments, environment and instances can only be changed on the machine running the server");
    }
    const who = requester(req, res);
    const saved = writeSettings(ctx, patch, req.headers["tailscale-user-login"] ? { ...who, tailscaleUser: String(req.headers["tailscale-user-login"]) } : who);
    if (patch.fallbacks !== undefined) fallbackSettings = saved.values.fallbacks;
    if (patch.autoResume === false) await resumeIntents.clear();
    // The agent list applies at once: a harness turned off stops being offered, and one turned back on is asked again
    // before the answer, so the list the dialog reads next already says whether it is available.
    if (patch.harnessOrder !== undefined || patch.harnessesOff !== undefined) {
      const back = registry.setPrefs(savedHarnessPrefs(ctx));
      await Promise.all(back.map((id) => registry.recheck(id, true)));
    }
    // A changed ACP list applies live when every changed entry is idle: an adapter
    // with a live child keeps its old command and the save stays restart-pending.
    if (patch.acpAgents !== undefined) {
      const { applied } = registry.syncAcpAgents({ home: ctx.home, stateDir: deps.stateDir ?? ctx.home }, savedAcpAgents(ctx));
      await Promise.all(applied.map((id) => registry.recheck(String(id), true)));
    }
    if (patch.harnessCheckMinutes !== undefined) registry.watch(savedHarnessPrefs(ctx).checkMinutes);
    res.json({ ...withDefaultOrder(saved), launchEditable: onThisMachine(req, res) });
  });

  // Every harness's status in the person's order (turned-off ones marked), as the bootstrap carries it: what the
  // Settings dialog reads back after the agent list changes, so menus redraw without a reload.
  app.get("/api/harnesses", requireGrant("chat.read"), (_req, res) => {
    res.json(harnessStatuses());
  });

  // The awui harness's own providers (its isolated agent dir's models.json).
  // Server-side only edits; an apiKey is never returned (redacted to a flag).
  app.get("/api/awui/settings", requireGrant("settings.manage"), async (_req, res) => {
    res.json(await readAwuiConfig(registry));
  });
  app.put("/api/awui/settings", requireGrant("settings.manage"), async (req, res) => {
    res.json(await writeAwuiConfig(registry, req.body));
  });
  // The Settings dialog's Connectors section: which MCP servers each harness is configured with,
  // read from the user-level file that harness already reads, and the Awui harness's own list apart
  // (its isolated agent folder is where a bot's chat finds connectors). Read-only and bounded: no
  // server is started, no credential, argument, env value, or header is returned, and a link that
  // leaves the folders awui reads is refused (mcp-inventory.ts). Signed-in devices may read it.
  app.get("/api/mcp/inventory", requireGrant("chat.read"), async (_req, res) => {
    const harnesses = registry.list().map((adapter) => ({ id: String(adapter.id), displayName: adapter.displayName, installed: registry.isAvailable(adapter.id) }));
    const inventory = await gatherMcpInventory({ home: deps.home, stateDir: deps.stateDir ?? null, harnesses });
    res.json(mcpInventorySchema.parse(inventory));
  });
  // The known-agent picker asks which static command names are executable. The
  // same local-only control as adding one: a remote device could otherwise map
  // programs on this machine. The response returns no path and starts nothing.
  app.post("/api/settings/acp/detect", requireGrant("settings.manage"), (req, res) => {
    if (!onThisMachine(req, res)) throw new ChatError(403, "local_only", "Detecting this machine's commands can only be done on the machine running the server");
    const { commands } = body(acpDetectSchema, req);
    res.json(commandsFound(commands, deps.home));
  });

  // The Add dialog's registry: this server's own copy of the ACP Registry (acp-registry.ts), fetched
  // on the first ask and then once a day, and never at startup. Local only, like the command detection
  // beside it: a remote device would otherwise make this machine reach the CDN on its behalf. A failed
  // fetch is not an error here — the stale copy, or an empty `offline` list, is the answer, and the
  // dialog falls back to the static presets.
  app.get("/api/settings/acp/registry", requireGrant("settings.manage"), async (req, res) => {
    if (!onThisMachine(req, res)) throw new ChatError(403, "local_only", "The ACP registry can only be read on the machine running the server");
    res.json(await acpRegistryFeed.list());
  });

  // A registry agent's icon, proxied from the registry's own CDN: the page's `img-src 'self' data:`
  // cannot load the CDN directly, and this route is the only place an SVG from elsewhere is copied in.
  // It serves bytes the sanitiser accepted (an `<svg` root, no script, no foreignObject, no event
  // attribute, no external href) as an inert image: nosniff, a sandboxing CSP, and a one-day private
  // cache. Anything else — a foreign id, another host, an unsafe file — is a 404.
  app.get("/api/settings/acp/registry/icons/:id.svg", requireGrant("settings.manage"), async (req, res) => {
    if (!onThisMachine(req, res)) throw new ChatError(403, "local_only", "ACP registry icons can only be read on the machine running the server");
    const bytes = await acpRegistryFeed.icon(req.params.id);
    if (!bytes) throw new ChatError(404, "no_registry_icon", "No icon is cached for that agent");
    res.set(registryIconHeaders());
    res.send(bytes);
  });

  // The Settings dialog's Test for a saved ACP agent: one `initialize` handshake,
  // then one session attempt with no MCP servers and no prompt. No live chat is
  // mounted. Its stored environment is used server-side only.
  app.post("/api/settings/acp/test", requireGrant("settings.manage"), async (req, res) => {
    const ctx = settingsCtx();
    const { id } = body(acpTestSchema, req);
    const agent = savedAcpAgent(ctx, id);
    if (!agent) throw new ChatError(404, "unknown_acp_agent", `config.yml has no ACP agent "${id}"`);
    const adapter = new AcpAdapter(agent, { home: ctx.home, stateDir: deps.stateDir ?? ctx.home });
    try {
      const { probe, warnings, needsSignIn, ready } = await adapter.probeAgent(ctx.home, true);
      // What it advertises, in awui's words: no path, no token, no stderr.
      res.json({
        agentName: probe.agentName,
        version: probe.version,
        resume: probe.loadSession || probe.resumeSession,
        replay: probe.loadSession,
        images: probe.image,
        mcpHttp: probe.mcpHttp,
        authMethods: probe.authMethods,
        warnings,
        ready,
        needsSignIn,
        signInMethods: probe.signInMethods,
      } satisfies AcpAgentProbe);
    } catch (error) {
      // The reason is the agent's own words or how its child ended: probeAgent never repeats a stderr
      // tail, and shutdown is not called here — that would stop the live chats of the agent it tested.
      throw new ChatError(502, "acp_handshake_failed", error instanceof Error ? error.message : String(error));
    }
  });

  // The tool-card normalizer's Test: one canned request (a fixed two-line example, never stored tool
  // output) through the saved settings' backend — so the key, the User-Agent and the reply shape are
  // checked with one cheap call. It answers 200 with `ok: false` when the feature is off.
  app.post("/api/settings/normalizer/test", requireGrant("settings.manage"), async (_req, res) => {
    // A server with no settings folder has no normalizer to test (404, as /api/settings answers).
    if (!deps.settings) throw new ChatError(404, "no_settings", "Settings are not available on this server");
    res.json(await normalizer.probe());
  });

  app.post("/api/settings/restart", requireGrant("settings.manage"), (_req, res) => {
    const ctx = settingsCtx();
    if (!ctx.canRestart) throw new ChatError(409, "no_supervisor", "Nothing would start the server again: restart it yourself");
    res.status(202).json({ restarting: true });
    // The same graceful stop as a SIGTERM from systemd, which then starts it again (Restart=always).
    setTimeout(() => process.kill(process.pid, "SIGTERM"), 300);
  });

  // ---- Custom icons for config.yml's ACP agents (harness-marks.ts) ----
  // One store per app: its state folder is this server's, and the settings context is
  // resolved at each call so a config.yml the dialog just saved is what the whitelist reads.
  // An upload names an id the URL carries: the id is checked against the slug and the
  // saved ACP list (never a built-in), so one entry cannot overwrite another's mark or
  // a path outside the store's folder.
  const savedMarkAgent = (id: string): { id: string } => {
    const ctx = settingsCtx();
    if (!ACP_AGENT_ID.test(id)) throw new ChatError(400, "bad_mark_id", "A harness id is a slug: lowercase letters, digits, or '-', at most 32 characters");
    if (savedAcpAgent(ctx, id) === null) throw new ChatError(404, "unknown_acp_agent", `config.yml has no ACP agent "${id}"`);
    return { id };
  };
  app.put(
    "/api/settings/harness-marks/:id",
    requireGrant("settings.manage"),
    // The body is the PNG itself, read raw: the browser names its own content type, so
    // the JSON parsers are bypassed for this PUT only (see the /api body matcher above).
    express.raw({ type: () => true, limit: "64kb" }),
    (req, res) => {
      const { id } = savedMarkAgent(req.params.id);
      if (!Buffer.isBuffer(req.body) || req.body.length === 0) throw new ChatError(400, "bad_mark", "An icon must be a 64 × 64 PNG");
      harnessMarks.save(id, req.body);
      res.json({ icon: `${markUrl(id)}?v=${markRevision(req.body)}` });
    },
  );
  app.delete("/api/settings/harness-marks/:id", requireGrant("settings.manage"), (req, res) => {
    const { id } = savedMarkAgent(req.params.id);
    harnessMarks.remove(id);
    res.json({ icon: null });
  });

  // The mesh's REST surface is retired in favour of linked computers: every old path
  // answers the owner with 410 after the same auth and settings.manage gate, so an
  // unauthenticated remote still gets 401 and a limited session still needs the grant.
  // The brace pattern matches both `/api/mesh` and every `/api/mesh/...` below it.
  app.all("/api/mesh{/*splat}", requireGrant("settings.manage"), (_req, res) => {
    res.status(410).json({ error: "Retired mesh API; use /api/computers", code: "mesh_retired" });
  });
  // The stored bytes: an authenticated read (chat.read, the same grant the session lists
  // take), served as image/png with nosniff. The id is slug-checked, so a path in the URL
  // cannot climb out of the store's folder; a 1-hour private cache bounds it.
  app.get("/api/harness-marks/:id.png", requireGrant("chat.read"), (req, res) => {
    const id = req.params.id;
    const bytes = harnessMarks.read(id);
    if (bytes === null) throw new ChatError(404, "no_mark", "No icon is stored for that harness");
    res.setHeader("Content-Type", "image/png");
    res.setHeader("Cache-Control", "private, max-age=3600");
    res.setHeader("X-Content-Type-Options", "nosniff");
    res.send(bytes);
  });

  // ---- Limited-session invitations (grants.ts): who may hold one, and what it allows ----
  // Managing them needs settings.manage: a limited session must not mint itself a wider
  // invitation, and existing full password accounts keep managing them as they always did.
  // The list answers no secrets: a name, its grants, and the id a signed-in client sends
  // with the invitation's own secret. The secret comes back once, at creation, and is
  // never readable again.
  app.get("/api/invites", requireGrant("settings.manage"), (req, res) => {
    res.json({ invites: invites.list(), all: [...GRANTS] });
  });
  app.post("/api/invites", requireGrant("settings.manage"), async (req, res) => {
    const input = body(inviteCreateSchema, req);
    const made = await invites.create(input.name, input.grants);
    res.status(201).json({ invite: made.invite, secret: made.secret, url: `/login?invite=${encodeURIComponent(made.invite.id)}&key=${encodeURIComponent(made.secret)}` });
  });
  app.patch("/api/invites/:id", requireGrant("settings.manage"), (req, res) => {
    const input = body(invitePatchSchema, req);
    const invite = invites.update(req.params.id, input.name ?? null, input.grants ?? null);
    if (!invite) throw new ChatError(404, "no_invite", "No such invitation");
    res.json({ invite });
  });
  app.delete("/api/invites/:id", requireGrant("settings.manage"), async (req, res) => {
    // Revocation is immediate: the next request whose cookie names this invitation
    // resolves to an empty allow list and is refused with 403 `missing_grant` — never
    // a silent fall back to full access. The holder signs in again only with the secret
    // it was created with, which a revoked invitation no longer has.
    if (!(await invites.remove(req.params.id))) throw new ChatError(404, "no_invite", "No such invitation");
    res.json({ ok: true });
  });

  app.get("/api/theme", async (_req, res) => {
    res.json(await theme.get());
  });

  // The scheme a booting page paints with, before its script is running (static-web.ts's bootHtml links it). It
  // answers what /api/theme already tells a signed-in device, so it takes the same gate: an unauthenticated
  // visitor's shell names no theme at all. The URL carries the stylesheet's hash, so it may be kept for good.
  app.get("/theme.css", security.requireAuth, async (_req, res) => {
    const css = (await bootThemes()).css;
    if (!css) {
      res.status(404).type("text").end();
      return;
    }
    res.setHeader("Cache-Control", "private, max-age=31536000, immutable");
    res.type("text/css").send(css);
  });

  // ---- The theme library (theme-library.ts): ~/.config/awui/themes/<id>.yml ----
  // Listing is a plain read, like /api/theme: every signed-in device draws the picker.
  // Adding, editing, and removing files beside config.yml needs what saving Settings
  // does. The id in a URL is slug-checked by the library, so it never names a path.
  const library = () => {
    if (!theme.library) throw new ChatError(404, "no_theme_library", "This server keeps no theme library");
    return theme.library;
  };
  const wireTheme = ({ scheme: _scheme, ...entry }: LibraryTheme): ThemeEntry => entry;
  const schemeOf = (input: { name: string; variant: "dark" | "light"; palette: Record<string, string>; fonts?: { sans?: string | undefined; mono?: string | undefined } | undefined }): Scheme => ({
    name: input.name,
    polarity: input.variant,
    palette: input.palette,
    fonts: { ...(input.fonts?.sans ? { sans: input.fonts.sans } : {}), ...(input.fonts?.mono ? { mono: input.fonts.mono } : {}) },
  });
  app.get("/api/themes", async (_req, res) => {
    const themes: ThemeEntry[] = [];
    // theme.yml first: stylix's or home-manager's, read-only here, id null.
    const file = await theme.fileEntry();
    if (file.info.source === "file" && file.scheme) {
      themes.push({ id: null, name: file.scheme.name, polarity: file.scheme.polarity, palette: file.scheme.palette, vars: file.info.vars, themeColor: file.info.themeColor, fonts: file.info.fonts, readOnly: true });
    } else if (file.info.problem) {
      themes.push({ id: null, name: "theme.yml", polarity: "dark", palette: {}, vars: {}, themeColor: null, fonts: {}, readOnly: true, problem: file.info.problem });
    }
    for (const entry of (await theme.library?.list()) ?? []) themes.push(wireTheme(entry));
    res.json({ themes, selected: browserSettings().themeScheme, writable: theme.library?.writable ?? false, max: MAX_THEMES } satisfies ThemeList);
  });
  app.post("/api/themes", requireGrant("settings.manage"), async (req, res) => {
    const input = body(themeCreateSchema, req);
    const made = "yaml" in input ? await library().create({ text: input.yaml }, input.id) : await library().create({ scheme: schemeOf(input) }, input.id);
    res.status(201).json(wireTheme(made));
  });
  app.put("/api/themes/:id", requireGrant("settings.manage"), async (req, res) => {
    res.json(wireTheme(await library().update(req.params.id, schemeOf(body(themeUpdateSchema, req)))));
  });
  // The answer carries the YAML the file held, so the client's Undo can POST it back under the same id.
  app.delete("/api/themes/:id", requireGrant("settings.manage"), async (req, res) => {
    res.json(await library().remove(req.params.id));
  });
  // Export: the normalized file as a download, never rendered (nosniff, attachment, text only).
  app.get("/api/themes/:id/file", async (req, res) => {
    const { text } = await library().read(req.params.id);
    res.setHeader("Content-Type", "text/yaml; charset=utf-8");
    res.setHeader("Content-Disposition", `attachment; filename="${req.params.id}.yml"`);
    res.setHeader("X-Content-Type-Options", "nosniff");
    res.send(text);
  });

  app.get("/api/workspaces/browse", requireGrant("workspaces.manage"), async (req, res) => {
    const p = typeof req.query.path === "string" ? req.query.path : undefined;
    res.json(await workspaces.browse(p));
  });

  app.post("/api/workspaces/open", requireGrant("workspaces.manage"), async (req, res) => {
    const { path: p } = body(openWorkspaceSchema, req);
    res.json(await workspaces.open(p));
  });

  // Approve a project's .envrc (direnv allow): the composer/start screen offer this when the
  // workspace's tree has a blocked one. Goes to someone signed in from anywhere — it writes to
  // the user's direnv state (~/.local/share/direnv/allow), the same consent `direnv allow` asks
  // for in a terminal, and the user just read what they are allowing in the prompt's file link.
  app.post("/api/workspaces/:id/direnv-allow", requireGrant("workspaces.manage"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    if (!direnvState(ws.path).blocked) throw new ChatError(409, "not_blocked", "No blocked .envrc here");
    if (!allowEnvrc(ws.path)) throw new ChatError(500, "direnv_failed", "direnv allow did not run");
    res.json(await workspaces.get(ws.id));
  });

  // A project's files for a client's @mention picker, relative to the project.
  // Read-only and confined to an opened workspace (by id, never a path).
  app.get("/api/workspaces/:id/files", requireGrant("chat.read"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const { q } = fileSearchSchema.parse(req.query);
    res.json({ files: searchFiles(await projectFiles(ws.path), q) });
  });

  // A file dropped into the project: new files only, one name, bounded by the body.
  app.post("/api/workspaces/:id/upload", requireGrant("chat.write"), express.raw({ type: () => true, limit: "8mb" }), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const { name } = fileUploadSchema.parse(req.query);
    const bytes = Buffer.isBuffer(req.body) ? req.body : Buffer.alloc(0);
    if (bytes.length === 0) throw new ChatError(400, "empty_file", "That file is empty");
    res.status(201).json(await writeProjectFile(ws.path, name, bytes));
  });

  // The trusted terminal renderer is deliberately its own document: its screen engine is WebAssembly, so its scripts
  // alone may compile it ('wasm-unsafe-eval' allows WebAssembly and still refuses eval); the main page's CSP never
  // gets that. Its styles come from its own stylesheet and from CSSOM writes (el.style.x = ..., which a CSP does not
  // block); there is no inline <style> or style="" attribute, so style-src is 'self' like the app's. Keep it away
  // from agent output.
  app.get("/terminal-shell.html", (_req, res, next) => {
    res.setHeader("Content-Security-Policy", "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; frame-ancestors 'self'; sandbox allow-scripts allow-same-origin");
    next();
  });

  // Workspace tools: every operation goes through Workspaces.get(), which
  // revalidates a project that may have been renamed or replaced by a symlink.
  const trees = new ManagedWorktrees();

  // Stacked pull requests (stacks.ts): the ordered stack per project, kept in the
  // state folder so a stack outlives its open panels. Without state wiring the
  // store is in memory, like the races store beside it.
  const prStacks = deps.prStacks ?? PrStacks.inMemory(workspaces);

  // A project's icon (project-icons.ts). The logo is a raster file the server found at a fixed place inside the
  // project and checked by its first bytes; the browser names only the workspace, never a path. Served as the
  // type its bytes say, with nosniff, so a file named .png that is not one is never handed over as anything.
  app.get("/api/workspaces/:id/logo", requireGrant("chat.read"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const logo = await projectIcons.logoOf(ws.path);
    if (!logo) throw new ChatError(404, "no_logo", "This project has no logo");
    const bytes = await fsp.readFile(logo.file);
    if (bytes.length > MAX_LOGO_BYTES || rasterType(bytes.subarray(0, 12)) !== logo.type) throw new ChatError(404, "no_logo", "This project has no logo");
    res.setHeader("Content-Type", logo.type);
    res.setHeader("Cache-Control", "private, max-age=300");
    res.setHeader("X-Content-Type-Options", "nosniff");
    res.send(bytes);
  });
  // A person's pick for a project's icon, the same on every device. Cosmetic, but it changes what every device
  // shows, so it takes the grant that manages projects rather than chat.read.
  app.put("/api/workspaces/:id/icon", requireGrant("workspaces.manage"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const pick = await projectIcons.setPick(ws.id, body(projectIconPickSchema, req));
    invalidateSessions();
    res.json({ icon: await projectIcons.iconOf(ws), pick });
  });
  app.delete("/api/workspaces/:id/icon", requireGrant("workspaces.manage"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    await projectIcons.setPick(ws.id, null);
    invalidateSessions();
    res.json({ icon: await projectIcons.iconOf(ws) });
  });

  // A project's own `awui.yml` (project-config.ts) is untrusted input from the repository: its
  // hash is recorded here only when a person trusts that exact version, and its setup command
  // runs only on an explicit request after that. Reading it names no paths.
  app.get("/api/workspaces/:id/project-config", requireGrant("chat.read"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    res.json({ config: await projectConfigStatus(ws.path, projectTrust) });
  });
  // A project's prompt skills (awui.yml `skills:`): text only, served only once this exact
  // file version is trusted — an untrusted file's prompts are never shown as runnable.
  app.get("/api/workspaces/:id/project-skills", requireGrant("chat.read"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const read = await readProjectConfig(ws.path);
    if (!read) throw new ChatError(404, "no_config", `This project has no ${PROJECT_CONFIG_FILE}`);
    if (read.problem) throw new ChatError(422, "config_invalid", read.problem);
    if (!projectTrust.isTrusted(ws.path, read.hash)) throw new ChatError(409, "config_untrusted", `This version of ${PROJECT_CONFIG_FILE} has not been trusted yet`);
    const skills = read.config.skills ?? {};
    res.json({ hash: read.hash, skills });
  });
  app.post("/api/workspaces/:id/project-config/trust", requireGrant("workspaces.manage"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const { hash } = body(projectConfigTrustSchema, req);
    const read = await readProjectConfig(ws.path);
    if (!read) throw new ChatError(404, "no_config", `This project has no ${PROJECT_CONFIG_FILE}`);
    if (read.hash !== hash) throw new ChatError(409, "config_changed", "That file changed since it was shown; read it again before trusting it");
    if (read.problem) throw new ChatError(422, "bad_config", read.problem);
    await projectTrust.trust(ws.path, hash);
    res.json({ trusted: true, hash });
  });

  /** The one setup command a trusted `awui.yml` names, run in one of this project's own worktrees. */
  const runSetup = async (ws: WorkspaceInfo, treeId: string): Promise<RunResult> => {
    const read = await readProjectConfig(ws.path);
    if (read?.problem) throw new ChatError(422, "bad_config", read.problem);
    if (!read?.config.setup) throw new ChatError(404, "no_setup", `This project's ${PROJECT_CONFIG_FILE} has no setup command`);
    if (!projectTrust.isTrusted(ws.path, read.hash)) throw new ChatError(409, "untrusted", `Trust this ${PROJECT_CONFIG_FILE} before running its setup command`);
    // The tree comes from the project's own records, never from a path the client sends.
    const tree = (await trees.list(ws)).find((t) => t.id === treeId);
    if (!tree) throw new ChatError(404, "unknown_id", "That managed worktree is not in this project");
    return runShellCommand(read.config.setup, tree.path, { timeoutMs: SETUP_TIMEOUT_MS, maxOutput: SETUP_MAX_OUTPUT });
  };

  app.get("/api/workspaces/:id/worktrees", requireGrant("chat.read"), async (req, res) => {
    res.json({ worktrees: await trees.list(await workspaces.get(req.params.id)) });
  });
  app.post("/api/workspaces/:id/worktrees", requireGrant("workspaces.manage"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const input = body(worktreeCreateSchema, req);
    // The config's shared entries seed the tree; its setup command needs both the trust and
    // this request's own consent, checked before anything is created.
    const read = await readProjectConfig(ws.path);
    const config = read && !read.problem ? read.config : {};
    if (input.setup === true && (!read?.config.setup || read.problem || !projectTrust.isTrusted(ws.path, read.hash))) {
      throw new ChatError(409, "untrusted", `Trust this ${PROJECT_CONFIG_FILE} before running its setup command`);
    }
    try {
      const info = await trees.create(ws, input.name, input.base, { shared: config.shared ?? [] });
      const setup = input.setup === true ? await runSetup(ws, info.id) : undefined;
      res.status(201).json({ ...info, workspace: await workspaces.open(info.path), ...(setup ? { setup } : {}) });
    } catch (error) {
      throw worktreeProblem(error) ?? error;
    }
  });
  app.post("/api/workspaces/:id/worktrees/:treeId/setup", requireGrant("workspaces.manage"), async (req, res) => {
    res.json(await runSetup(await workspaces.get(req.params.id), req.params.treeId));
  });
  app.delete("/api/workspaces/:id/worktrees/:treeId", requireGrant("workspaces.manage"), async (req, res) => {
    await trees.prune(await workspaces.get(req.params.id), req.params.treeId).catch((error: unknown) => {
      throw worktreeProblem(error) ?? error;
    });
    res.json({ ok: true });
  });

  // A managed isolated checkout of an existing pull request (a checkout-pr tree):
  // the head branch is looked up server-side with gh, so the client names only the
  // number and a task name, and the tree runs through the ordinary workspace flow.
  app.post("/api/workspaces/:id/worktrees/checkout-pr", requireGrant("workspaces.manage"), async (req, res) => {
    requireThisMachine(req, res);
    const ws = await workspaces.get(req.params.id);
    const input = body(prCheckoutSchema, req);
    const read = await readProjectConfig(ws.path);
    const config = read && !read.problem ? read.config : {};
    const detail = await pullRequestDetail(ws, input.pr);
    if (!detail) throw new ChatError(404, "bad_pr", `GitHub has no pull request #${input.pr} in this repository`);
    try {
      const info = await trees.checkoutPr(ws, input.name, input.pr, detail.headRefOid, { shared: config.shared ?? [] });
      res.status(201).json({ ...info, workspace: await workspaces.open(info.path) });
    } catch (error) {
      throw worktreeProblem(error) ?? error;
    }
  });

  // Archive one checkout-pr tree whose pull request merged: the worktree refuses a
  // dirty or moved-off tree itself, and the refusal is the actionable error.
  app.post("/api/workspaces/:id/worktrees/:treeId/archive", requireGrant("workspaces.manage"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const detail = await pullRequestDetail(ws, Number(req.query.pr ?? NaN));
    if (!detail) throw new ChatError(404, "bad_pr", `GitHub has no pull request like that in this repository`);
    if (detail.state !== "MERGED") throw new ChatError(409, "not_merged", `#${req.query.pr ?? ""} is ${detail.state}, not MERGED; archive only runs on a merged pull request`);
    await trees.archiveMerged(ws, req.params.treeId, Number(req.query.pr)).catch((error: unknown) => {
      throw worktreeProblem(error) ?? error;
    });
    res.json({ ok: true });
  });

  // Stacked pull requests (stacks.ts): one ordered stack per project, per-layer
  // status from the same bounded gh calls the panel reads, merges bottom-up.
  app.get("/api/workspaces/:id/pr-stack", requireGrant("chat.read"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const stacks = prStacks.list(ws.id);
    res.json({ stacks: await Promise.all(stacks.map((stack) => prStacks.view(stack))) });
  });
  app.post("/api/workspaces/:id/pr-stack", requireGrant("workspaces.manage"), async (req, res) => {
    // A stack layer may push its branch and open a pull request: not a remote device's call.
    requireThisMachine(req, res);
    const ws = await workspaces.get(req.params.id);
    const input = body(prStackCreateSchema, req);
    const stack = prStacks.list(ws.id)[0] ?? (await prStacks.create(ws.id, ws.name, input.base ?? "main"));
    const result = input.above !== undefined
      ? await prStacks.stackAbove(stack.id, input.above, input.title, input.body, input.push)
      : await prStacks.start(stack.id, input.base ?? "main", input.title, input.body, input.push);
    res.status(201).json({ stack: await prStacks.view(result.stack), layer: result.layer });
  });
  app.post("/api/workspaces/:id/pr-stack/:stackId/merge", requireGrant("workspaces.manage"), async (req, res) => {
    requireThisMachine(req, res);
    const ws = await workspaces.get(req.params.id);
    const input = body(prStackMergeSchema, req);
    prStacks.required(req.params.stackId);
    const result = await prStacks.merge(req.params.stackId, input.archive
      ? async (treeWs, pr, worktreeId) => {
          if (!worktreeId) return;
          await trees.archiveMerged(treeWs, worktreeId, pr);
        }
      : undefined);
    res.json({ stack: await prStacks.view(result.stack), mergedThrough: result.mergedThrough ?? null, refusal: result.refusal ?? null, archiveRefusals: result.archiveRefusals });
  });
  app.delete("/api/workspaces/:id/pr-stack/:stackId", requireGrant("workspaces.manage"), async (req, res) => {
    await workspaces.get(req.params.id);
    prStacks.required(req.params.stackId);
    await prStacks.forget(req.params.stackId);
    res.json({ ok: true });
  });

  // Races (races.ts): the group a comparison starts, what git says about each member,
  // and the two things it may do — copy the winner's changes in, or remove a loser
  // git agrees to drop. Every route re-validates the project through workspaces.get().
  const raceOf = (id: string): RaceRecord => {
    const race = races.get(id);
    if (!race) throw new ChatError(404, "no_race", "No such comparison; it may have been pruned");
    return race;
  };
  const raceProject = async (race: RaceRecord) => {
    const ws = await workspaces.get(race.workspaceId);
    return { root: ws.path, ws, trees };
  };
  app.get("/api/races", requireGrant("chat.read"), async (_req, res) => {
    // The record and each member's live status: no git per row, so fifty of them stay one cheap call.
    res.json({ races: await Promise.all(races.list().map((race) => races.view(race))) });
  });
  app.get("/api/races/:id", requireGrant("chat.read"), async (req, res) => {
    const race = raceOf(req.params.id);
    // A project that was closed or moved is not this race's to read: the record's bare view still answers.
    const project = await workspaces.get(race.workspaceId).then((ws) => ({ root: ws.path, ws, trees })).catch(() => undefined);
    res.json(await races.view(race, project));
  });
  app.get("/api/races/:id/members/:chatId/diff", requireGrant("chat.read"), async (req, res) => {
    const race = raceOf(req.params.id);
    const { path: file } = raceDiffQuery.parse(req.query);
    // The project is revalidated here too, so a member's tree must still sit inside it.
    res.json(await races.diff(race, req.params.chatId, file, await raceProject(race)));
  });
  app.post("/api/races/:id/winner", requireGrant("chat.write"), async (req, res) => {
    const input = body(raceWinnerSchema, req);
    // Only `apply` writes: it puts the winner's changes into the checkout, so it is the
    // git panel's write class, not a remote device's call.
    if (input.mode === "apply") requireThisMachine(req, res);
    const race = raceOf(req.params.id);
    res.json(await races.pickWinner(race, input.chatId, input.mode, await raceProject(race)));
  });
  app.post("/api/races/:id/cleanup", requireGrant("chat.write"), async (req, res) => {
    const race = raceOf(req.params.id);
    const input = body(raceCleanupSchema, req);
    res.json(await races.cleanup(race, input.discard, await raceProject(race)));
  });

  // Backend previews are requested by a signed-in contributor of an owning chat.
  // No free-form URL is accepted and external network is blocked in the renderer.
  // A stored page as a picture, for a client that cannot host the live document: the caller has checked it may be read.
  const sendPreview = async (res: Response, id: string, theme: HtmlRenderPreviewInput): Promise<void> => {
    if (!deps.stateDir) throw new ChatError(404, "render_off", "HTML preview is not wired on this server");
    const html = await readHtmlRender(deps.stateDir, id);
    if (!html) throw new ChatError(404, "render_missing", "That page is no longer in the render store");
    const preview = await previewHtmlRender(html, theme.theme, theme.appearance, theme.width === undefined ? undefined : { width: theme.width, scale: theme.scale ?? 1 }).catch((error: unknown) => {
      if (error instanceof PreviewError) throw new ChatError(error.code === "browser_missing" ? 503 : 422, error.code, error.message);
      throw error;
    });
    const stored = rememberImage("image/png", preview.image.toString("base64"));
    if (!stored) throw new ChatError(422, "preview_failed", "The browser produced no image for this page");
    res.json({ id: stored.id, url: `/api/images/${stored.id}`, console: preview.console, width: preview.width, height: preview.height });
  };
  app.post("/api/chats/:id/html-render/:renderId/preview", requireGrant("chat.read"), async (req, res) => {
    const chat = manager.get(req.params.id);
    const id = req.params.renderId;
    if (!isHtmlRenderId(id) || !chat.ownsHtmlRender(id)) throw new ChatError(404, "render_missing", "That page is not in this chat");
    await sendPreview(res, id, body(htmlRenderPreviewSchema, req));
  });

  // A signed-in project's interactive terminal. The input route has no command
  // parameter at all: a PTY is not a shell-exec API, and every create spawns the
  // user's own interactive shell in their validated project.
  app.post("/api/workspaces/:id/terminal", requireGrant("workspaces.manage"), async (req, res) => {
    if (!deps.terminals) throw new ChatError(404, "terminal_off", "The interactive terminal is not wired on this server");
    const ws = await workspaces.get(req.params.id);
    const input = body(terminalCreateSchema, req);
    // Linked-computer terminals belong to the linked-computers server. This retained
    // TypeScript server hosts local PTYs only, and refuses rather than opening the wrong machine.
    if (input.computer !== undefined) {
      throw new ChatError(501, "computers_unported", "Linked-computer terminals are served by the primary server; this server hosts local terminals only");
    }
    const session = await deps.terminals.create(ws, input.cols, input.rows);
    res.status(201).json(session);
  });
  for (const action of ["write", "resize"] as const) {
    app.post(`/api/workspaces/:id/terminal/:termId/${action}`, requireGrant("workspaces.manage"), async (req, res) => {
      if (!deps.terminals) throw new ChatError(404, "terminal_off", "The interactive terminal is not wired");
      const ws = await workspaces.get(req.params.id);
      if (action === "write") {
        const input = body(terminalWriteSchema, req);
        deps.terminals.write(ws, req.params.termId, input.data);
      } else {
        const input = body(terminalResizeSchema, req);
        deps.terminals.resize(ws, req.params.termId, input.cols, input.rows);
      }
      res.json({ ok: true });
    });
  }
  app.get("/api/workspaces/:id/terminal/:termId/events", requireGrant("workspaces.manage"), async (req, res) => {
    const terminals = deps.terminals;
    if (!terminals) throw new ChatError(404, "terminal_off", "The interactive terminal is not wired");
    let closed = false;
    res.on("close", () => void (closed = true));
    const ws = await workspaces.get(req.params.id);
    if (closed) return;
    // Headers go out with the first frame, not before: an unknown or evicted terminal
    // must answer a plain 404 (EventSource then stops), not an empty stream it retries forever.
    let started = false;
    const start = () => {
      if (started) return;
      started = true;
      res.writeHead(200, { "Content-Type": "text/event-stream; charset=utf-8", "Cache-Control": "no-cache, no-store, no-transform", Connection: "keep-alive", "X-Accel-Buffering": "no" });
      res.write("retry: 2000\n\n");
    };
    let heartbeat: NodeJS.Timeout | undefined;
    const unsubscribe = terminals.subscribe(ws, req.params.termId, {
      onOutput: (text) => {
        if (closed) return;
        start();
        res.write(outputEvent(text));
      },
      // What this stream missed, marked as such (the frame must not answer its queries again on a reconnect).
      onReplay: (text) => {
        if (closed) return;
        start();
        for (const event of replayEvents(text)) res.write(event);
      },
      onExit: (code, signal) => {
        if (closed) return;
        closed = true;
        clearInterval(heartbeat);
        start();
        res.write(`event: exit\ndata: ${JSON.stringify({ code, signal })}\n\n`);
        res.end();
      },
    });
    const stop = () => {
      closed = true;
      clearInterval(heartbeat);
      unsubscribe();
    };
    if (closed) {
      stop();
      return;
    }
    start();
    heartbeat = setInterval(() => { if (!closed) res.write("event: heartbeat\ndata: {}\n\n"); }, deps.heartbeatMs ?? 20_000);
    res.on("close", stop);
  });
  app.delete("/api/workspaces/:id/terminal/:termId", requireGrant("workspaces.manage"), async (req, res) => {
    if (!deps.terminals) throw new ChatError(404, "terminal_off", "The interactive terminal is not wired");
    deps.terminals.close(await workspaces.get(req.params.id), req.params.termId);
    res.json({ ok: true });
  });

  // GitHub status plus an opt-in PR activity surface: a chat is an owner, not arbitrary object returned by another session.
  const prWatches = await prWatchesPromise;
  app.locals.prWatchStore = prWatches;
  app.get("/api/chats/:id/pr-watches", requireGrant("chat.read"), (req, res) => {
    const chat = manager.get(req.params.id);
    const nativeId = chat.sessionId;
    res.json({ watches: nativeId ? prWatches.list(nativeId) : [] });
  });
  app.post("/api/chats/:id/pr-watch", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    const input = body(prWatchSchema, req);
    const snapshot = await readPrSnapshot(chat.workspace, input.url);
    const watch = await prWatches.add(chat, snapshot);
    res.status(201).json({ watch });
  });
  // "Write with <agent>" in the GitHub panel: the chat's own harness and model draft the branch's pull request in a
  // hidden read-only writer (pr-writer.ts). It spends the user's model, so it needs the write grant; it changes nothing.
  // A closed request stops the writer.
  app.post("/api/chats/:id/pr-draft", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    if (chat.owner || chat.side || chat.purpose) throw new ChatError(403, "board_owned", "Draft a pull request from an ordinary chat");
    const { base } = body(prDraftSchema, req);
    const adapter = chat.adapter;
    if (!adapter.capabilities.supportsReadOnlyOpen) throw new ChatError(409, "writer_unavailable", `${adapter.displayName} cannot write a pull request read-only`);
    const stop = new AbortController();
    res.on("close", () => { if (!res.writableEnded) stop.abort(); });
    const snap = chat.snapshot();
    const context = { ...(await gatherPrContext(chat.workspace, base)), conversation: conversationNotes(snap.items) };
    if (!context.base && !context.uncommitted && !context.conversation) throw new ChatError(409, "nothing_to_describe", `No branch called ${base} was found, and there is nothing else to describe`);
    const run = await runWriter(
      { chats: manager, hide: (sessionId) => routineRuns.hideSession(sessionId), timeoutMs: deps.handoffWriterTimeoutMs ?? WRITER_TIMEOUT_MS },
      { adapter, model: snap.config.model, workspace: chat.workspace, prompt: prWriterPrompt(context), purpose: "pr-writer", noun: "a pull request", stoppedReason: "The draft was stopped", sessionName: `Pull request draft · ${context.branch ?? chat.workspace.name}`, signal: stop.signal },
    );
    if (!run.ok) throw new ChatError(run.stopped ? 409 : 502, run.stopped ? "stopped" : "writer_failed", run.reason);
    const draft = parsePrDraft(run.text);
    if (!draft) throw new ChatError(502, "writer_failed", `${adapter.displayName} did not answer with a title and a description`);
    const answer: PrDraft = { ...draft, writer: { harness: adapter.id, harnessName: adapter.displayName, model: run.model }, base: context.base, diffCut: context.diffCut };
    res.json(answer);
  });
  app.delete("/api/chats/:id/pr-watch", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    if (!chat.sessionId) throw new ChatError(404, "no_watch", "This chat has no session bound to a watch");
    const { url } = body(prUnwatchSchema, req);
    res.json({ removed: await prWatches.remove(chat.sessionId, url) });
  });


  // A failing CI run offers an explicit bounded repair conversation. The full log lives in
  // the harness session (not the wire) and the chat is marked as repair work, not an ordinary user message.
  app.post("/api/workspaces/:id/pr-repair", requireGrant("chat.write"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const input = body(prRepairSchema, req);
    const snapshot = await readPrSnapshot(ws, input.url);
    const failed = snapshot.checks.filter((check) => /fail|error|cancel|timeout/i.test(check.state));
    if (failed.length === 0) throw new ChatError(409, "no_repair", "This PR has no reported failing checks right now");
    if (!input.harnessId) throw new ChatError(400, "unsupported", "A repair chat must name its owning chat's harness");
    const harness = await availableAdapter(input.harnessId);
    const chat = await manager.create(harness, ws);
    const logs: string[] = [];
    for (const check of failed) {
      const runId = snapshot.failingRuns.find((run) => run.name === check.name)?.runId ?? null;
      if (runId !== null) {
        const log = await runGh(["run", "view", runId, "--log-failed"], ws.path);
        logs.push(`${check.name}\n${clipRepairLog(log)}`);
      }
    }
    const prompt = repairPrompt(snapshot.title, snapshot.url, failed, logs.length > 0 ? logs.join("\n\n") : (snapshot.reviewExcerpts.length > 0 ? snapshot.reviewExcerpts.join("\n") : "No log was available for these failing checks."));
    await chat.send(prompt, "normal", [], { origin: "agent" });
    if (snapshot.failingRuns.length > 0) await prWatches.recordRepair(chat.sessionId as string, chat.chatId, snapshot.url);
    res.status(201).json({ chat: chat.snapshot() });
  });

  app.get("/api/workspaces/:id/github", requireGrant("chat.read"), async (req, res) => {
    res.json(await githubStatus(await workspaces.get(req.params.id)));
  });

  app.post("/api/workspaces/:id/github/push", requireGrant("chat.write"), async (req, res) => {
    requireThisMachine(req, res);
    res.json(await pushBranch(await workspaces.get(req.params.id)));
  });
  app.post("/api/workspaces/:id/github/pr", requireGrant("chat.write"), async (req, res) => {
    requireThisMachine(req, res);
    const ws = await workspaces.get(req.params.id);
    const input = body(gitHubPrSchema, req);
    res.status(201).json(await createPullRequest(ws, input.base, input.title, input.body));
  });
  app.get("/api/workspaces/:id/github", requireGrant("chat.read"), async (req, res) => {
    res.json(await githubStatus(await workspaces.get(req.params.id)));
  });
  app.get("/api/workspaces/:id/pr-tour", requireGrant("chat.read"), async (req, res) => {
    const input = prTourRequestSchema.parse(req.query);
    res.json(await readTour(await workspaces.get(req.params.id), input.pr, input.regenerate));
  });

  app.get("/api/workspaces/:id/github/pr", requireGrant("chat.read"), async (req, res) => {
    res.json({ pr: await currentPullRequest(await workspaces.get(req.params.id)) });
  });
  app.get("/api/workspaces/:id/github/checks", requireGrant("chat.read"), async (req, res) => {
    res.json({ checks: await pullRequestChecks(await workspaces.get(req.params.id)) });
  });

  app.post("/api/compare", requireGrant("chat.write"), async (req, res) => {
    const input = body(compareStartSchema, req);
    const parent = await workspaces.get(input.workspaceId);
    const availableChoices = input.choices.filter((choice) => registry.isAvailable(choice.harnessId));
    if (availableChoices.length !== input.choices.length) throw new ChatError(422, "harness_unavailable", "Every chosen harness must be available before a comparison starts");
    // Everything that can be checked up front is, so a bad request starts nothing.
    // Past that, a partial fan-out is a useful result: each failure is reported
    // beside the chats that did start, never as a 500 that orphans them.
    if (!/^[a-z0-9][a-z0-9-]*$/.test(input.name)) throw new ChatError(400, "bad_name", "The task prefix takes lowercase letters, digits, and hyphens");
    const planned = input.choices.map((choice, index) => {
      const adapter = registry.get(choice.harnessId);
      if (!adapter) throw new ChatError(404, "unknown_harness", "Unknown harness");
      // An agent's second run is `claude-2`: the branch says which it is before anything opens it.
      const nth = input.choices.slice(0, index + 1).filter((other) => other.harnessId === choice.harnessId).length;
      const suffix = `${choice.harnessId.replace(/[^a-z0-9-]/g, "-")}${nth > 1 ? `-${nth}` : ""}`;
      return { choice, adapter, slug: `${input.name.slice(0, Math.max(1, 63 - suffix.length))}-${suffix}`.slice(0, 64) };
    });
    const results: Array<{ harnessId: string; tree: WorktreeInfo | null; workspace: WorkspaceInfo | null; chat?: Chat; error?: string }> = [];
    /** The started members, in the order they started: what the comparison's record keeps. */
    const members: RaceRecord["members"] = [];
    for (const { choice, adapter, slug } of planned) {
      let tree: WorktreeInfo | null = null;
      let ws: WorkspaceInfo | null = null;
      try {
        tree = await trees.create(parent, slug, input.base).catch((error: unknown) => {
          throw worktreeProblem(error) ?? error;
        });
        // The fork point is the base as a commit, resolved in the project: the ref every
        // member of one comparison shares, so counts and an apply have one exact point.
        const fork = await git(["rev-parse", "--verify", "--end-of-options", `${tree.base}^{commit}`], { cwd: parent.path }).then((sha) => sha.trim()).catch(() => "");
        ws = await workspaces.open(tree.path);
        const chat = await manager.create(adapter, ws);
        // A run on another model than the one asked for would be compared as something it is not: a refused pick is that run's failure.
        if (choice.model || choice.thinkingLevel) {
          await chat.setConfig({ ...(choice.model ? { model: choice.model } : {}), ...(choice.thinkingLevel ? { thinkingLevel: choice.thinkingLevel } : {}) }).catch(async (error: unknown) => {
            await chat.dispose("The chosen model or thinking level was refused").catch(() => undefined);
            throw error;
          });
        }
        await chat.send(input.prompt, "normal");
        results.push({ harnessId: choice.harnessId, tree, workspace: ws, chat });
        members.push({ chatId: chat.chatId, worktreeId: tree.id, worktree: path.basename(tree.path), path: tree.path, branch: tree.branch, harnessId: choice.harnessId, startedAt: Date.now(), ...(choice.model ? { model: choice.model } : {}), ...(choice.thinkingLevel ? { thinkingLevel: choice.thinkingLevel } : {}), fork });
      } catch (error) {
        results.push({ harnessId: choice.harnessId, tree, workspace: ws, error: errorMessage(error) });
      }
    }
    // The record is best-effort: the started chats are the answer, so a state-folder
    // failure must not turn a useful fan-out into an error that orphans them.
    const raceId = members.length > 0
      ? await races.create({ workspaceId: parent.id, workspacePath: parent.path, workspaceName: parent.name, prompt: input.prompt, base: input.base, members }).then((race) => race.id).catch((error: unknown) => {
          log(`race: could not record the comparison: ${errorMessage(error)}`);
          return null;
        })
      : null;
    res.status(201).json({ raceId, results: results.map(({ harnessId, tree, workspace, chat, error }) => ({ harnessId, tree, workspace, snapshot: chat?.snapshot() ?? null, error })) });
  });

  // Usage across sessions (usage-report.ts): the sidebar's sessions' calls, read from the harnesses' files.
  app.get("/api/usage", requireGrant("chat.read"), async (req, res) => {
    const { days, tz, refresh } = usageReportSchema.parse(req.query);
    const overview = await listSessions(null, true);
    const byId = new Map(overview.workspaces.map((w) => [w.id, w]));
    const unreadable = new Set<string>();
    const targets: UsageTarget[] = overview.sessions.map((session) => {
      const adapter = registry.get(session.harnessId);
      const ws = byId.get(session.workspaceId);
      const prefix = `${session.harnessId}:`;
      if (!adapter?.readUsage || !ws || !session.id.startsWith(prefix)) {
        if (adapter && !adapter.readUsage) unreadable.add(adapter.displayName);
        return { session, read: null };
      }
      return { session, read: () => adapter.readUsage?.({ cwd: ws.path, nativeId: session.id.slice(prefix.length) }) ?? Promise.resolve(null) };
    });
    res.json(await usageReader.report(targets, { days, tz, workspaces: overview.workspaces, unreadable: [...unreadable], refresh: refresh === "1" }));
  });

  // Saved prompts (saved-prompts.ts): every device and atui share them.
  app.get("/api/prompts", requireGrant("chat.read"), (_req, res) => {
    res.json({ prompts: prompts.list() });
  });
  app.post("/api/prompts", requireGrant("chat.write"), async (req, res) => {
    res.json(await prompts.save(body(savedPromptSchema, req)));
  });
  app.delete("/api/prompts/:id", requireGrant("chat.write"), async (req, res) => {
    await prompts.remove(req.params.id);
    res.json({ ok: true });
  });

  // Agent presets (agent-presets.ts): atui's named harness + model + level bundles, shared by every client; the list is replaced whole.
  app.get("/api/presets", requireGrant("chat.read"), (_req, res) => {
    // Presets are agents that are only a seat (shared/agents.ts); without Board rooms the older store still answers.
    res.json({ presets: deps.boards ? deps.boards.presets() : agentPresets.list() });
  });
  app.put("/api/presets", requireGrant("chat.write"), async (req, res) => {
    const list = body(agentPresetsSchema, req).presets;
    const names = new Set(list.map((preset) => preset.name.toLowerCase()));
    if (names.size !== list.length) throw new ChatError(409, "name_taken", "Two presets have the same name");
    res.json({ presets: deps.boards ? await deps.boards.replacePresets(list) : await agentPresets.replace(list) });
  });

  // The file viewer: one of the project's own files, read-only and bounded (file-view.ts).
  // An image's bytes for the viewer's preview: same confinement as the text view,
  // typed by magic bytes, with nosniff so the browser takes the type we send.
  app.get("/api/workspaces/:id/media", requireGrant("chat.read"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const { path: wanted } = fileViewSchema.parse(req.query);
    const { bytes, mimeType } = await readMedia(ws.path, wanted);
    res.setHeader("Content-Type", mimeType);
    res.setHeader("X-Content-Type-Options", "nosniff");
    res.setHeader("Content-Disposition", "inline");
    res.setHeader("Cache-Control", "private, max-age=60");
    res.send(bytes);
  });
  app.get("/api/workspaces/:id/file", requireGrant("chat.read"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const { path: wanted } = fileViewSchema.parse(req.query);
    res.json(await viewFile(ws.path, wanted));
  });

  // Search in project: lines holding a fixed string (never a pattern), bounded
  // (project-search.ts). Only inside an opened workspace, as the file list is.
  app.get("/api/workspaces/:id/search", requireGrant("chat.read"), async (req, res) => {
    const ws = await workspaces.get(req.params.id);
    const { q, case: matchCase } = projectSearchSchema.parse(req.query);
    try {
      res.json(await searchProject(ws.path, q, matchCase === "1"));
    } catch (error) {
      throw new ChatError(500, "search_failed", `Search failed: ${errorMessage(error)}`);
    }
  });

  const adapterOr404 = (id: string) => {
    const adapter = registry.get(id);
    if (!adapter) throw new ChatError(404, "unknown_harness", "Unknown harness");
    return adapter;
  };
  // A harness can be installed and still unavailable (a Hermes gateway owning its home,
  // say), and it can also come back after this server booted. So a cached "unavailable"
  // is asked again before it refuses — the registry throttles that (registry.ts).
  const availableAdapter = async (id: string) => {
    const adapter = adapterOr404(id);
    if (await registry.available(adapter.id)) return adapter;
    const status = registry.status().find((s) => s.id === adapter.id);
    throw new ChatError(422, "harness_unavailable", `${adapter.displayName} is unavailable${status?.reason ? `: ${status.reason}` : ""}`);
  };

  // One harness's status, asked again. The harness menu asks about the rows it shows as
  // blocked, so a gateway that finished starting (or a CLI just installed) stops being
  // greyed out without a page reload. The registry throttles that ask (registry.ts): a
  // signed-in device cannot force a discovery, including a Hermes CLI spawn, per request.
  // Settings' Check again: this harness asked now, past the routes' throttle (registry.checkAgain bounds it to one
  // ask per harness every two seconds). settings.manage, since a forced ask spawns the harness's CLI.
  app.post("/api/harnesses/:id/check", requireGrant("settings.manage"), async (req, res) => {
    const adapter = adapterOr404(req.params.id);
    const status = await registry.checkAgain(adapter.id);
    if (!status) throw new ChatError(404, "unknown_harness", "Unknown harness");
    const bytes = harnessMarks.read(status.id);
    res.json(bytes ? { ...status, icon: `${markUrl(status.id)}?v=${markRevision(bytes)}` } : status);
  });

  app.get("/api/harnesses/:id/status", requireGrant("chat.read"), async (req, res) => {
    const adapter = adapterOr404(req.params.id);
    const status = await registry.recheck(adapter.id);
    if (!status) throw new ChatError(404, "unknown_harness", "Unknown harness");
    res.json(status);
  });

  app.get("/api/harnesses/:id/sessions", requireGrant("chat.read"), async (req, res) => {
    const adapter = await availableAdapter(req.params.id);
    const ws = await workspaces.get(String(req.query.workspaceId ?? ""));
    const problem = adapter.workspaceProblem(ws.path);
    if (problem) throw new ChatError(422, "workspace_unsupported", problem);
    // A room's, a routine's, and a side chat's sessions are theirs: none belongs in a picker of ordinary chats.
    const native = (await adapter.listSessions(ws.path)).filter((s) => hiddenKind(adapter.id, s.nativeId) === null && !manager.liveChatFor(adapter.id, s.nativeId)?.purpose);
    const seen = new Set<string>();
    const sessions: SessionSummary[] = native.map((s) => {
      seen.add(s.nativeId);
      // No workspaceId: this route is already project-scoped.
      return toSession(adapter, s, null, manager.liveChatFor(adapter.id, s.nativeId));
    });
    // Live chats whose session the harness has not persisted yet.
    for (const chat of manager.list()) {
      if (chat.owner || chat.side || chat.purpose || chat.harnessId !== adapter.id || chat.workspace.id !== ws.id || chat.status === "disposed") continue;
      if (routineRuns.ownsChat(chat.chatId)) continue;
      if (chat.nativeId && seen.has(chat.nativeId)) continue;
      sessions.unshift({
        id: chat.sessionId ?? `${adapter.id}:live-${chat.chatId}`,
        harnessId: adapter.id,
        title: chat.title || "New chat",
        updatedAt: new Date(chat.lastActivity).toISOString(),
        liveChatId: chat.chatId,
        status: chat.status,
      });
    }
    res.json({ sessions });
  });

  // Scores and prices for the Compare chart (model-scores.ts): off, nothing is fetched and the answer says so.
  app.get("/api/model-scores", requireGrant("chat.read"), async (_req, res) => {
    res.json(modelScoresEnabled(deps.settings?.configDir ?? deps.configDir ?? null) ? await modelScores.list() : { enabled: false, models: [] });
  });

  // The models a chat in this workspace could start on, so the start screen can
  // offer one before any session exists. The same call a chat's own config makes.
  app.get("/api/harnesses/:id/models", requireGrant("chat.read"), async (req, res) => {
    const adapter = await availableAdapter(req.params.id);
    const ws = await workspaces.get(String(req.query.workspaceId ?? ""));
    const problem = adapter.workspaceProblem(ws.path);
    if (problem) throw new ChatError(422, "workspace_unsupported", problem);
    // The answer is served from the catalog at any age, saved across restarts and refreshed behind
    // the request once stale (model-catalog.ts: a cold probe costs seconds); Refresh asks the harness now.
    // A cold probe spawns the harness in the project: evaluate its .envrc off the event loop first.
    await prepareSpawnEnv(ws.path);
    try {
      const catalog = await modelCatalog.get(adapter, ws.path, req.query.refresh === "1");
      // The permission modes a fresh chat could start in, so the start screen can offer them before any child exists.
      const permissionModes = (await adapter.listPermissionModes?.().catch(() => [] as PermissionModeInfo[])) ?? [];
      res.json({ ...catalog, ...(permissionModes.length > 0 ? { permissionModes, defaultPermissionMode: (permissionModes.find((m) => m.isDefault) ?? permissionModes[0])?.id } : {}) });
    } catch (error) {
      throw new ChatError(502, "models_unavailable", `${adapter.displayName} could not list its models: ${errorMessage(error)}`);
    }
    // The other harnesses' answers for this project, filled in behind it, so switching harness here is instant.
    const others = registry.list().filter((other) => other.id !== adapter.id && registry.isAvailable(other.id) && !other.workspaceProblem(ws.path));
    void modelCatalog.warm(others, ws.path);
  });

  // A session's last prompt and answer, for a history picker's preview: from
  // the live chat when one is open, else the harness's own file (read only,
  // the harness is not started). Cut short: a preview, not a transcript.
  app.get("/api/sessions/preview", requireGrant("chat.read"), async (req, res) => {
    const input = sessionPreviewSchema.parse(req.query);
    const adapter = adapterOr404(input.harnessId);
    const prefix = `${adapter.id}:`;
    if (!input.sessionId.startsWith(prefix)) throw new ChatError(400, "wrong_harness", "Session belongs to another harness");
    const nativeId = input.sessionId.slice(prefix.length);
    // A room's, a routine's, or a side chat's session is never an ordinary preview target.
    const hidden = hiddenKind(adapter.id, nativeId);
    if (hidden) throw new ChatError(404, "no_preview", hiddenSessionText(hidden));
    const ws = await workspaces.get(input.workspaceId);
    const live = manager.liveChatFor(adapter.id, nativeId);
    const stored = live ? null : await adapter.readTranscript?.({ cwd: ws.path, nativeId }).catch(() => null);
    const items = live ? live.snapshot().items : stored ? visibleItems(stored.items) : null;
    if (!items) throw new ChatError(404, "no_preview", "That session cannot be read without opening it");
    const cut = (text: string, n: number) => (text.length > n ? `${text.slice(0, n - 1).trimEnd()}…` : text);
    const prompts = items.filter((i) => i.kind === "user" && !i.command);
    const lastPrompt = prompts[prompts.length - 1];
    const after = lastPrompt ? items.slice(items.indexOf(lastPrompt) + 1) : items;
    const answer = [...after].reverse().find((i) => i.kind === "assistant" && i.text.trim());
    const modelled = [...items].reverse().find((i) => i.kind === "assistant" && i.model);
    const files: string[] = [];
    for (const item of items) {
      if (item.kind !== "tool" || item.status === "error" || (item.category !== "edit" && item.category !== "write")) continue;
      for (const p of item.paths) {
        const rel = path.isAbsolute(p) ? path.relative(ws.path, p) : p;
        if (rel.startsWith("..") || !rel) continue;
        const at = files.indexOf(rel);
        if (at >= 0) files.splice(at, 1);
        files.push(rel);
      }
    }
    const preview: SessionPreview = {
      prompt: lastPrompt && lastPrompt.kind === "user" ? cut(lastPrompt.text.trim(), 400) : null,
      answer: answer && answer.kind === "assistant" ? cut(answer.text.trim(), 1500) : null,
      turns: prompts.length,
      model: modelled && modelled.kind === "assistant" ? (modelled.model ?? null) : null,
      files: files.slice(-8),
    };
    res.json(preview);
  });

  // "Copy resume command": the line that resumes a session in its harness's own
  // CLI, from a terminal outside awui. Only the adapter knows its CLI, and session
  // ids are opaque to clients, so the line is made here. `live` lets the client
  // say to close the chat here first: awui keeps one writer per session, and a
  // terminal running the same session would be a second.
  app.get("/api/sessions/resume-command", requireGrant("chat.read"), async (req, res) => {
    const input = resumeCommandSchema.parse(req.query);
    const adapter = adapterOr404(input.harnessId);
    if (!adapter.capabilities.supportsResumeCommand || !adapter.resumeCommand) throw new ChatError(400, "unsupported", "This harness has no resume command");
    const prefix = `${adapter.id}:`;
    if (!input.sessionId.startsWith(prefix)) throw new ChatError(400, "wrong_harness", "Session belongs to another harness");
    const nativeId = input.sessionId.slice(prefix.length);
    // A room's, a routine's, or a side chat's session resumes only through its own surface, never in a terminal as an ordinary chat.
    const hidden = hiddenKind(adapter.id, nativeId);
    if (hidden) throw new ChatError(404, "not_saved", hiddenSessionText(hidden));
    const ws = await workspaces.get(input.workspaceId);
    const argv = await adapter.resumeCommand({ cwd: ws.path, nativeId });
    if (!argv) throw new ChatError(404, "not_saved", "That session has nothing saved to resume yet");
    const command = shellLine(ws.path, withResumeEnv(adapter.id, argv));
  // Copy resume command is read-only: only the explicit hand-over action closes a live writer.
    const live = manager.liveChatFor(adapter.id, nativeId) !== undefined;
    const body: ResumeCommand = { command, live, ...(handovers.has(input.sessionId) ? { held: true as const } : {}) };
    res.json(body);
  });

  /** Explicitly hand a session to its native CLI: stop awui's live writer before recording the lock. */
  app.post("/api/sessions/handover", requireGrant("chat.write"), async (req, res) => {
    const input = sessionPreviewSchema.parse(req.body ?? {});
    const adapter = adapterOr404(input.harnessId);
    if (!adapter.capabilities.supportsResumeCommand || !adapter.resumeCommand) throw new ChatError(400, "unsupported", "This harness cannot hand a session to its own CLI");
    const prefix = `${adapter.id}:`;
    if (!input.sessionId.startsWith(prefix)) throw new ChatError(400, "wrong_harness", "Session belongs to another harness");
    const nativeId = input.sessionId.slice(prefix.length);
    // A side chat's session is not the user's to run in a terminal: it would be handed a hidden
    // child's transcript and appear there as an ordinary session (S4).
    if (sideChats.ownsSession(input.sessionId)) throw new ChatError(409, "side_chat_action", "Not available in a side chat.");
    const ws = await workspaces.get(input.workspaceId);
    const command = shellLine(ws.path, withResumeEnv(adapter.id, (await adapter.resumeCommand({ cwd: ws.path, nativeId })) ?? []));
    const live = manager.liveChatFor(adapter.id, nativeId);
    if (live && live.status !== "idle" && live.status !== "error") throw new ChatError(409, "busy", "Stop the run before handing this session to the terminal");
    if (live) {
      // The handover keeps the chat alive through its disposal: the reaper must not close it alongside.
      const release = live.reserveWork();
      try {
        await live.dispose("Handed to the harness CLI");
      } finally {
        release();
      }
    }
    await handovers.set(input.sessionId, command);
    invalidateSessions();
    res.json({ command, live: false });
  });

  // Reclaiming a handed-off session: the lock goes, and the client learns the line
  // the handover held (to paste again, or to see what took the session over). The
  // reclaim is one click and never runs anything.
  app.post("/api/sessions/reclaim", requireGrant("workspaces.manage"), async (req, res) => {
    const input = sessionPreviewSchema.parse(req.body ?? {});
    const adapter = adapterOr404(input.harnessId);
    const prefix = `${adapter.id}:`;
    if (!input.sessionId.startsWith(prefix)) throw new ChatError(400, "wrong_harness", "Session belongs to another harness");
    const live = manager.liveChatFor(adapter.id, input.sessionId.slice(prefix.length)) !== undefined;
    const body: HandoverReclaim = { command: await handovers.take(input.sessionId), live };
    invalidateSessions();
    res.json(body);
  });

  // The sidebar's list: each harness's newest sessions across projects, every
  // session of the current project (`?path=`), and live chats not saved yet.
  // Projects outside WORKSPACE_ROOTS, or that a harness cannot open, are left out.
  // `includeRoutine` is for Usage, which counts the tokens a routine's run spent; the
  // sidebar asks without it, because a routine's session is not the user's chat.
  const listSessions = async (path: string | null, includeRoutine = false): Promise<SessionsOverview> => {
    /**
     * A room's, a routine's, or a side chat's session: hidden from the user's list. Usage asks
     * with `includeRoutine`, which lifts only routine ownership (its runs are what it counts).
     */
    const hiddenOwned = (harnessId: string, nativeId: string): boolean => {
      const kind = hiddenKind(harnessId, nativeId);
      return kind !== null && !(includeRoutine && kind === "routine");
    };
    const resolved = new Map<string, Promise<WorkspaceInfo | null>>();
    const workspaceFor = (cwd: string) => {
      let ws = resolved.get(cwd);
      if (!ws) {
        ws = workspaces.open(cwd).catch(() => null);
        resolved.set(cwd, ws);
      }
      return ws;
    };
    const current = path ? await workspaceFor(path) : null;
    const projects = new Map<string, WorkspaceInfo>(current ? [[current.id, current]] : []);
    const sessions = new Map<string, ProjectSession>();
    const add = (adapter: HarnessAdapter, s: NativeSessionSummary, ws: WorkspaceInfo) => {
      const id = `${adapter.id}:${s.nativeId}`;
      if (sessions.has(id)) return;
      const live = manager.liveChatFor(adapter.id, s.nativeId);
      // A side thread's session is the harness's, saved like any other; the list leaves it
      // out while this server holds it, the same way a room's sessions never appear here.
      if (live?.side || live?.purpose) return;
      projects.set(ws.id, ws);
      sessions.set(id, toSession(adapter, s, ws, live));
    };
    const errors: string[] = [];
    const adapters = registry.list().filter((a) => registry.isAvailable(a.id));
    await Promise.all(
      adapters.map(async (adapter) => {
        try {
          const here = current && !adapter.workspaceProblem(current.path) ? await adapter.listSessions(current.path) : [];
          if (current) for (const s of here) if (!hiddenOwned(adapter.id, s.nativeId)) add(adapter, s, current);
          for (const s of await adapter.listRecentSessions(includeRoutine ? USAGE_SESSIONS_PER_HARNESS : RECENT_SESSIONS_PER_HARNESS)) {
            if (hiddenOwned(adapter.id, s.nativeId)) continue;
            const ws = await workspaceFor(s.cwd);
            if (ws && !adapter.workspaceProblem(ws.path)) add(adapter, s, ws);
          }
        } catch (error) {
          errors.push(`${adapter.displayName}: ${errorMessage(error)}`);
        }
      }),
    );
    for (const chat of manager.list()) {
      if (chat.owner || chat.side || chat.purpose || chat.status === "disposed") continue;
      // A routine's run stays out of the user's list while it works; an approval (or question)
      // it raised waits in Needs you instead of expiring silently, so a waiting routine chat lists.
      if (routineRuns.ownsChat(chat.chatId) && chat.pendingCount === 0) continue;
      // Recording session ownership before settle must not preempt the unanswered-request check:
      // a routine's session stays out except while it explicitly needs an answer.
      if (chat.sessionId && routineRuns.ownsSession(chat.sessionId) && chat.pendingCount === 0) continue;
      const id = chat.sessionId ?? `${chat.harnessId}:live-${chat.chatId}`;
      if (sessions.has(id)) continue;
      projects.set(chat.workspace.id, chat.workspace);
      sessions.set(id, {
        id,
        harnessId: chat.harnessId,
        title: chat.title || "New chat",
        updatedAt: new Date(chat.lastActivity).toISOString(),
        liveChatId: chat.chatId,
        status: chat.status,
        workspaceId: chat.workspace.id,
        ...(chat.pendingCount > 0 ? { asking: true as const } : {}),
        ...(chat.lineage ? { lineage: chat.lineage } : {}),
        ...(chat.delegated && chat.delegated().length > 0 ? { delegatedCount: chat.delegated().length } : {}),
        ...(inboxEligible(chat) ? { inbox: true as const } : {}),
      });
    }
    const inHerdr = deps.herdr ? await deps.herdr.bySession() : null;
    for (const [id, s] of sessions) {
      const mark = marks.get(id);
      const pane = inHerdr?.get(id);
      const handed = handovers.has(id) && s.liveChatId === undefined;
      // A routine's origin is the mark; a delegated child's is in the orchestrator's records,
      // so it survives a reap. Either one is metadata only: the sidebar hides by it.
      const origin = mark?.origin ?? (manager.delegatedSession?.(s.harnessId, s.id.slice(s.harnessId.length + 1)) ? "agent" : undefined);
      // The bot a session belongs to is the mark's alone, and it reads the same on any harness.
      const bot = mark?.bot;
      // The line its own agent set (the orchestration tool surface's set_status).
      const agentStatus = agentStatuses.get(id);
      if (mark || pane || origin || agentStatus || handed) sessions.set(id, { ...s, ...mark, ...(origin ? { origin } : {}), ...(bot ? { bot } : {}), ...(agentStatus ? { agentStatus } : {}), ...(pane ? { herdr: { paneId: pane.paneId, status: pane.status } } : {}), ...(handed ? { handover: true as const, handoverCommand: handovers.get(id) ?? undefined } : {}) });
    }
    // What each chat's delegated children spent, from the orchestration records: every task it started, so
    // the figure survives children finishing, and kept out of the session's own window.
    for (const [id, s] of sessions) {
      const delegated = orchestration.delegatedSpendFor(s.liveChatId ?? null, id);
      if (delegated) sessions.set(id, { ...s, delegated });
    }
    // Lifetime usage for Team spend and session summaries: live chat first, then the harness's file, bounded.
    try {
      const byWs = new Map([...projects.values()].map((ws) => [ws.id, ws]));
      const targets: UsageTarget[] = [];
      for (const [id, s] of sessions) {
        const live = manager.liveChatFor(s.harnessId, s.id.slice(s.harnessId.length + 1));
        const liveUsage = live?.sessionUsage ?? null;
        if (liveUsage) {
          sessions.set(id, { ...s, usage: liveUsage });
          continue;
        }
        const adapter = registry.get(s.harnessId);
        const ws = byWs.get(s.workspaceId);
        const prefix = `${s.harnessId}:`;
        if (!adapter?.readUsage || !ws || !s.id.startsWith(prefix)) continue;
        targets.push({ session: s, read: () => adapter.readUsage?.({ cwd: ws.path, nativeId: s.id.slice(prefix.length) }) ?? Promise.resolve(null) });
      }
      if (targets.length > 0) {
        const usageById = await usageReader.sessionUsage(targets, { budgetMs: 2000 });
        for (const [id, s] of sessions) {
          const usage = usageById.get(id);
          if (usage) sessions.set(id, { ...s, usage });
        }
      }
    } catch {
      // Usage is best-effort: a read failure must not fail the session list.
    }
    const checkouts: Record<string, Checkout> = {};
    const icons: Record<string, ProjectIcon> = {};
    await Promise.all(
      [...projects.values()].map(async (ws) => {
        const [checkout, icon] = await Promise.all([checkoutOf(ws.path), projectIcons.iconOf(ws).catch(() => null)]);
        if (checkout) checkouts[ws.id] = checkout;
        if (icon) icons[ws.id] = icon;
      }),
    );
    return {
      workspaces: [...projects.values()],
      sessions: [...sessions.values()].sort((a, b) => (b.updatedAt ?? "").localeCompare(a.updatedAt ?? "")),
      errors,
      checkouts,
      icons,
      orders: order.all(),
    };
  };
  const cachedSessions = (path: string | null): Promise<SessionsOverview> => {
    const key = path ?? "";
    const hit = sessionsCache.get(key);
    // herdr's panes are cached for 1 s and expected gone within that: while herdr is wired, do not hold the list longer.
    const ttl = deps.herdr ? Math.min(SESSIONS_CACHE_MS, 1_000) : SESSIONS_CACHE_MS;
    if (hit && Date.now() - hit.at < ttl) return Promise.resolve(hit.value);
    const pending = sessionsInFlight.get(key);
    if (pending) return pending;
    const generation = sessionsGeneration;
    const run = listSessions(path)
      .then((value) => {
        if (generation === sessionsGeneration) {
          sessionsCache.set(key, { at: Date.now(), value });
          if (sessionsCache.size > 64) sessionsCache.delete(sessionsCache.keys().next().value as string);
        }
        return value;
      })
      .finally(() => {
        if (sessionsInFlight.get(key) === run) sessionsInFlight.delete(key);
      });
    sessionsInFlight.set(key, run);
    return run;
  };
  // The overview log announces every live chat's status, title, session and disposal, and an agent's status line.
  overviewEvents.subscribe({ send: (_id, event) => { if (event.type !== "pressure") invalidateSessions(); }, close: () => undefined }, undefined);
  app.get("/api/sessions", requireGrant("chat.read"), async (req, res) => {
    res.json(await cachedSessions(typeof req.query.path === "string" && req.query.path ? req.query.path : null));
  });

  // The board's bot counters, both halves in one place: delegated tasks from the orchestrator's records, plus
  // the usage of the bot's own tagged threads (Start-a-task chats, residents), which is where most of a bot's
  // spend happens and which no room record carries. A thread counts when it was active in the window: a
  // harness reports a session's lifetime usage, not a day's. A delegated child is its task, already counted,
  // so its tag does not count it twice. Best-effort: a read failure leaves the record half alone.
  deps.boards?.useBudgetNotes(claimBudgetLine);
  deps.boards?.useBotTaskSpend(async (botId, since) => {
    const spend = await orchestration.botTaskSpend(botId, since);
    const tagged = new Set(marks.tagged(botId ?? undefined));
    if (tagged.size === 0) return spend;
    try {
      const overview = await listSessions(null, true);
      for (const session of overview.sessions) {
        if (!tagged.has(session.id) || session.lineage) continue;
        const active = session.updatedAt ? Date.parse(session.updatedAt) : Number.NaN;
        if (since !== undefined && (!Number.isFinite(active) || active < since)) continue;
        foldInto(spend, { cost: session.usage?.cost ?? null, runs: 1 });
      }
    } catch (error) {
      log(`budgets: could not read bot threads: ${errorMessage(error)}`);
    }
    return spend;
  });

  // Only live metadata: titles/status/pending count and the room summary.
  // A replay gap sends one snapshot marker; the client then takes the ordinary
  // full lists. No transcripts or board records are fused into this stream.
  app.get("/api/overview/events", requireGrant("chat.read"), (req, res) => {
    const last = parseLastEventId(req.headers["last-event-id"] ?? req.query.lastEventId);
    res.writeHead(200, {
      "Content-Type": "text/event-stream; charset=utf-8",
      "Cache-Control": "no-cache, no-store, no-transform",
      Connection: "keep-alive",
      "X-Accel-Buffering": "no",
    });
    res.write("retry: 2000\n\n");
    let closed = false;
    const unsubscribe = overviewEvents.subscribe({
      send: (id, event) => {
        if (!closed) res.write(`id: ${id}\nevent: chat\ndata: ${JSON.stringify(event)}\n\n`);
      },
      close: () => {
        if (!closed) {
          closed = true;
          res.end();
        }
      },
    }, last);
    const heartbeat = setInterval(() => {
      if (!closed) res.write("event: heartbeat\ndata: {}\n\n");
    }, deps.heartbeatMs ?? 20_000);
    req.on("close", () => {
      closed = true;
      clearInterval(heartbeat);
      unsubscribe();
    });
  });

  // Search every chat (chat-search.ts): the sidebar's sessions, newest first,
  // read from the live chat or the harness's own file; never starts a harness.
  app.get("/api/sessions/search", requireGrant("chat.read"), async (req, res) => {
    const input = chatSearchSchema.parse(req.query);
    const overview = await listSessions(null);
    const byId = new Map(overview.workspaces.map((w) => [w.id, w]));
    const targets: SearchTarget[] = overview.sessions
      .filter((s) => !input.harnessId || s.harnessId === input.harnessId)
      .map((session) => ({
        session,
        read: async () => {
          const live = session.liveChatId ? manager.list().find((c) => c.chatId === session.liveChatId) : undefined;
          if (live) return live.snapshot().items;
          const adapter = registry.get(session.harnessId);
          const ws = byId.get(session.workspaceId);
          const prefix = `${session.harnessId}:`;
          if (!adapter?.readTranscript || !ws || !session.id.startsWith(prefix)) return null;
          const read = await adapter.readTranscript({ cwd: ws.path, nativeId: session.id.slice(prefix.length) });
          return read ? visibleItems(read.items) : null;
        },
        unreadable: session.harnessId === "hermes" && session.liveChatId === undefined,
      }));
    res.json(await chatSearcher.search(input.q, targets, overview.workspaces));
  });

  // Browse sessions: the same native rows and honest transcript availability, with optional metadata filters.
  app.get("/api/sessions/browse", requireGrant("chat.read"), async (req, res) => {
    const input = sessionBrowserSchema.parse(req.query);
    const overview = await listSessions(null);
    const byId = new Map(overview.workspaces.map((w) => [w.id, w]));
    const targets: SearchTarget[] = overview.sessions
      .filter((s) => !input.harnessId || s.harnessId === input.harnessId)
      .filter((s) => !input.workspaceId || s.workspaceId === input.workspaceId)
      .filter((s) => !input.status || input.status === "all" || (input.status === "needs" ? s.asking === true && !s.archived && !s.settled && (s.snoozedUntil ?? 0) <= Date.now() : input.status === "working" ? s.status !== "idle" && s.status !== "error" && s.status !== undefined && !s.asking && !s.archived && !s.settled && (s.snoozedUntil ?? 0) <= Date.now() : input.status === "snoozed" ? (s.snoozedUntil ?? 0) > Date.now() : s[input.status] === true))
      .filter((s) => !input.age || input.age === "all" || (() => { const at = s.updatedAt ? Date.parse(s.updatedAt) : 0; const today = new Date(); today.setHours(0, 0, 0, 0); return input.age === "today" ? at >= today.getTime() : input.age === "week" ? Date.now() - at <= 7 * 86_400_000 : input.age === "month" ? Date.now() - at <= 30 * 86_400_000 : at < today.getTime(); })())
      .map((session) => ({
        session,
        read: async () => {
          const live = session.liveChatId ? manager.list().find((c) => c.chatId === session.liveChatId) : undefined;
          if (live) return live.snapshot().items;
          const adapter = registry.get(session.harnessId);
          const ws = byId.get(session.workspaceId);
          if (!adapter?.readTranscript || !ws) return null;
          const read = await adapter.readTranscript({ cwd: ws.path, nativeId: session.id.slice(session.harnessId.length + 1) });
          return read ? visibleItems(read.items) : null;
        },
        unreadable: session.harnessId === "hermes" && session.liveChatId === undefined,
      }));
    const summarize = (s: ProjectSession) => `${s.title} ${byId.get(s.workspaceId)?.name ?? ""} ${registry.get(s.harnessId)?.displayName ?? s.harnessId} ${s.model ?? ""}`;
    // Browse is always metadata only; unread transcripts stay distinct from no matches.
    res.json(await chatSearcher.search(`${METADATA_QUERY}${input.q ?? ""}`, targets, overview.workspaces, undefined, summarize));
  });

  // Notifications. A push only wakes the device's service worker, which then reads the notes here.
  app.get("/api/push/key", requireGrant("chat.read"), (_req, res) => {
    res.json({ key: notifier.applicationServerKey });
  });
  app.post("/api/push/subscribe", requireGrant("chat.write"), async (req, res) => {
    const { endpoint } = body(pushSubscriptionSchema, req);
    const problem = pushEndpointProblem(endpoint);
    if (problem) throw new ChatError(422, "bad_push_endpoint", problem);
    await notifier.subscribe(endpoint);
    res.json({ ok: true });
  });
  app.post("/api/push/unsubscribe", requireGrant("chat.write"), async (req, res) => {
    await notifier.unsubscribe(body(pushSubscriptionSchema, req).endpoint);
    res.json({ ok: true });
  });
  app.post("/api/push/test", requireGrant("chat.write"), (req, res) => {
    const { endpoint } = body(pushTestSchema, req);
    res.json(notifier.notify({ kind: "done", chatId: "", sessionId: null, title: "awui", body: "Notifications work on this device" }, endpoint));
  });
  /** Notes after `since` (epoch ms, as `now` last said); without it, the last two minutes. */
  app.get("/api/notifications", requireGrant("chat.read"), (req, res) => {
    const raw = typeof req.query.since === "string" && /^\d{1,15}$/.test(req.query.since) ? Number(req.query.since) : null;
    const now = Date.now();
    res.json({ notes: notifier.since(raw ?? now - 120_000), now });
  });
  // Presence: which chat or room each connected client visibly focuses, so a note for
  // a target the user already watches is not sent (presence.ts). Ids and flags only.
  app.post("/api/presence", requireGrant("chat.read"), (req, res) => {
    const report = body(presenceSchema, req);
    presence.report(report.clientId, { chatId: report.chatId ?? null, roomId: report.roomId ?? null }, report.visible, report.focused);
    res.json({ ok: true });
  });

  app.get("/api/limits", requireGrant("chat.read"), async (req, res) => {
    res.json(await limits.get(req.query.refresh === "1"));
  });

  /**
   * A mark only the server keeps, named in a client's body: refused with 400, never silently
   * stripped, since a client that sent one meant it to take effect.
   */
  const refuseServerMark = (req: Request): void => {
    const named = serverMarkKeyIn(req.body);
    if (named) throw new ChatError(400, "server_mark", `\`${named}\` is the server's own mark; a client cannot set it`);
  };

  app.post("/api/sessions/marks", requireGrant("chat.write"), async (req, res) => {
    refuseServerMark(req);
    const { sessionId, ...change } = body(sessionMarkSchema, req);
    if (change.snoozedUntil !== undefined && change.snoozedUntil !== null && change.snoozedUntil <= Date.now()) throw new ChatError(400, "bad_snooze", "Snooze until a time to come");
    res.json(await marks.set(sessionId, change));
  });
  /** The same change for several sessions at once: one write, and one undo for the selection. */
  app.post("/api/sessions/marks/bulk", requireGrant("chat.write"), async (req, res) => {
    refuseServerMark(req);
    const { ids, ...change } = body(sessionBulkMarkSchema, req);
    if (change.snoozedUntil !== undefined && change.snoozedUntil !== null && change.snoozedUntil <= Date.now()) throw new ChatError(400, "bad_snooze", "Snooze until a time to come");
    res.json({ marks: await marks.setMany(ids, change) });
  });

  // Routines: a prompt on a cadence, in a project, on a harness. The timer that
  // starts them is index.ts's; these are the dialog's reads and writes.
  app.get("/api/routines", requireGrant("chat.read"), (_req, res) => {
    res.json({ routines: routines.all() });
  });
  // A routine's run history, newest first: what each run came to, and the chat it opened
  // while this process still has it (the session it opened is not in the session lists).
  app.get("/api/routines/runs", requireGrant("chat.read"), (req, res) => {
    const { routineId, limit } = routineRunsQuerySchema.parse(req.query);
    const runs = routineRuns.list(routineId, limit).map((run) => ({
      ...run,
      chatId: run.chatId && manager.peek(run.chatId) ? run.chatId : null,
    }));
    res.json({ runs });
  });
  /**
   * One routine slot, however it was triggered: resolve the bot's own harness when the
   * routine names one (else the routine's own), then run with the room post, the bot
   * contract, and the budget gate wired. A resolution failure records a failed run and
   * throws the original error, so a stale bot or harness reads as it always did.
   */
  const runRoutineSlot = async (routine: Routine) => {
    const markOutcome = (id: string, outcome: RoutineOutcome, detail: string | null) => routines.markOutcome(id, outcome, detail);
    const hooks = {
      runs: routineRuns,
      markOutcome,
      post: (r: Routine, chat: Chat, text: string) => routineNote(notifier, r, chat, text),
      roomPost: async (roomId: string, text: string) => {
        await board().postMessage(roomId, { text, mentions: [] });
        return { roomName: (await board().roomSnapshot(roomId)).room.name };
      },
      memoryText: (botId: string) => board().memoryText(botId),
      budgetGate: async () => {
        const reason = await board().checkRoutineBudgets({ botId: routine.botId ?? null, roomId: routine.roomId ?? null });
        return reason === null ? { ok: true } as const : { ok: false, reason } as const;
      },
    };
    let target;
    try {
      target = await resolveRoutineTarget(routine, { getBot: (id) => board().getBot(id), adapterFor: availableAdapter, workspaceFor: (id) => workspaces.get(id) });
    } catch (error) {
      await failRoutineRun(routine, routineRuns, { markOutcome }, error instanceof Error ? error.message : String(error));
      if (error instanceof ChatError) throw error;
      throw new ChatError(409, "routine_failed", error instanceof Error ? error.message : String(error));
    }
    return runRoutine(routine, target.workspace, target.adapter, manager, { ...hooks, bot: target.bot });
  };
  /**
   * One routine saved through the dialog's own checks: a schedule that cannot run, stale ids, and
   * the store's caps are refused in the dialog's words. A routine a person accepts on a
   * `routine_propose` card comes through here too, so an agent cannot create one by another path.
   */
  const saveRoutine = async (input: RoutineInput): Promise<Routine> => {
    // A schedule that cannot run is a bad request, said in the dialog's words (the shape
    // cannot check a cron expression's meaning, only its length).
    const problem = cadenceProblem(input.cadence ?? { kind: "daily", hour: 9, minute: 0 }, Date.now(), input.timezone ?? "");
    if (problem) throw new ChatError(400, "bad_cadence", problem);
    if (input.until != null && input.until <= Date.now()) throw new ChatError(400, "bad_expiry", "The expiry has already passed");
    // One target only: posting into a room while silently ignoring the bot is not meaningful.
    if (input.botId && input.roomId) throw new ChatError(400, "bot_and_room", "Choose either a bot or a room, not both");
    await workspaces.get(input.workspaceId);
    await availableAdapter(input.harnessId);
    // A bot routine runs on the bot's own harness and project: the save names both, and a
    // room routine needs a room that still exists. Stale ids are refused here, not at 3 a.m.
    if (input.botId) {
      const bot = await board().getBot(input.botId).catch(() => null);
      if (!bot) throw new ChatError(404, "no_bot", "No such bot profile");
      if (bot.harnessId !== input.harnessId) throw new ChatError(400, "bot_harness_mismatch", `"${bot.name}" runs on ${bot.harnessId}; the routine names ${input.harnessId}`);
    }
    if (input.roomId) await board().roomSnapshot(input.roomId);
    try {
      return await routines.save(input);
    } catch (error) {
      const text = errorMessage(error);
      if (/^At most /.test(text)) throw new ChatError(409, "too_many_routines", text);
      throw new ChatError(400, "bad_routine", text);
    }
  };
  app.put("/api/routines", requireGrant("routines.manage"), async (req, res) => {
    res.json(await saveRoutine(body(routineSchema, req)));
  });
  /**
   * Run a routine now, outside its cadence: the same run the next tick would make, and
   * (like a scheduled one) it does not move the routine's own next slot. What it came to
   * is in the run history; a precheck that says "nothing to do" answers 409 with its why.
   */
  app.post("/api/routines/:id/run", requireGrant("routines.manage"), async (req, res) => {
    const routine = routines.get(req.params.id);
    if (!routine) throw new ChatError(404, "no_routine", "No such routine");
    const ran = await runRoutineSlot(routine);
    if (routine.roomId) {
      // A room routine posts instead of opening a chat: the roomId answers instead of a chatId.
      if (ran.detail) throw new ChatError(409, "routine_failed", ran.detail);
      res.status(202).json({ roomId: routine.roomId, routineId: routine.id, runId: ran.run?.id ?? null });
      return;
    }
    if (!ran.chat) throw new ChatError(409, "routine_skipped", ran.detail ?? "The precheck skipped this run");
    res.status(202).json({ chatId: ran.chat.chatId, routineId: routine.id });
  });
  app.delete("/api/routines/:id", requireGrant("routines.manage"), async (req, res) => {
    if (!(await routines.remove(req.params.id))) throw new ChatError(404, "no_routine", "No such routine");
    await routineRuns.forget(req.params.id);
    res.json({ ok: true });
  });

  app.get("/api/heartbeats", requireGrant("routines.manage"), (_req, res) => {
    res.json({ heartbeats: heartbeats.all().map(heartbeatViewOf) });
  });
  app.delete("/api/heartbeats/:id", requireGrant("routines.manage"), async (req, res) => {
    const heartbeat = heartbeats.get(req.params.id);
    if (!heartbeat) throw new ChatError(404, "no_heartbeat", "No such heartbeat");
    await heartbeats.cancel(req.params.id, heartbeat.ownerHarnessId, heartbeat.ownerNativeId);
    res.json({ cancelled: true });
  });

  app.post("/api/sessions/order", requireGrant("chat.write"), async (req, res) => {
    const { harnessId, workspaceId, ids } = body(sessionOrderSchema, req);
    const saved = await order.set(harnessId, workspaceId, ids);
    invalidateSessions();
    res.json({ ids: saved });
  });

  // ---- Board: reusable bot profiles, rooms, and their streams -----------------
  // All of it sits behind the same requireAuth as every other /api route. A
  // server without board wiring answers 404 rather than pretending.
  const board = (): BoardManager => {
    if (!deps.boards) throw new ChatError(404, "board_off", "Board rooms are not wired on this server");
    return deps.boards;
  };

  // A rendered page becomes a Team pin only from the chat whose transcript owns it.
  // Its immutable stored document and original chat stay intact; the pin is the inverse-able state.
  app.get("/api/team-pages/:kind/:ownerId", requireGrant("chat.read"), async (req, res) => {
    const owner = pageOwnerOf(req);
    if (owner.kind === "bot") await board().getBot(owner.id);
    else await board().roomSnapshot(owner.id);
    res.json({ pages: await pages.forOwner(owner, guests) });
  });
  app.post("/api/pages", requireGrant("boards.manage"), express.json({ limit: "8kb" }), async (req, res) => {
    const input = body(pinPageSchema, req);
    if (input.owner.kind === "bot") await board().getBot(input.owner.id);
    else await board().roomSnapshot(input.owner.id);
    const chat = manager.get(input.chatId);
    if (chat.owner || chat.side || chat.purpose || routineRuns.ownsChat(chat.chatId)) throw new ChatError(403, "page_source_private", "Pin a page from an ordinary bot chat, not an internal room or routine session");
    const ref = chat.snapshot().items.find((item) => item.kind === "tool" && item.htmlRender?.id === input.renderId);
    if (!ref || ref.kind !== "tool" || !ref.htmlRender || !deps.stateDir) throw new ChatError(404, "page_not_found", "That page does not belong to this chat");
    if ((await readHtmlRender(deps.stateDir, ref.htmlRender.id)) === null) throw new ChatError(404, "page_not_found", "The page is no longer stored");
    res.status(201).json(await pages.pin(input.owner, ref.htmlRender, guests));
  });
  app.delete("/api/pages/:kind/:ownerId/:renderId", requireGrant("boards.manage"), async (req, res) => {
    const owner = pageOwnerOf(req);
    if (!(await pages.unpin(owner, req.params.renderId))) throw new ChatError(404, "page_not_pinned", "That page is not pinned here");
    for (const link of await guests.listForPage(owner, req.params.renderId)) await guests.revoke(link.id);
    res.json({ ok: true });
  });
  app.get("/api/pages/:kind/:ownerId/document/:renderId", requireGrant("chat.read"), async (req, res) => {
    const page = pages.list(pageOwnerOf(req), req.params.renderId);
    if (!page.versions.some((version) => version.id === req.params.renderId) || !deps.stateDir) throw new ChatError(404, "page_not_found", "That version does not belong to this pin");
    sendPageDocument(res, (await readHtmlRender(deps.stateDir, req.params.renderId)) ?? null);
  });
  app.post("/api/pages/:kind/:ownerId/document/:renderId/preview", requireGrant("chat.read"), async (req, res) => {
    const page = pages.list(pageOwnerOf(req), req.params.renderId);
    if (!page.versions.some((version) => version.id === req.params.renderId)) throw new ChatError(404, "page_not_found", "That version does not belong to this pin");
    await sendPreview(res, req.params.renderId, body(htmlRenderPreviewSchema, req));
  });
  app.post("/api/pages/:kind/:ownerId/:renderId/guests", requireGrant("boards.manage"), express.json({ limit: "8kb" }), async (req, res) => {
    const owner = pageOwnerOf(req);
    const page = await pages.view(owner, guests, req.params.renderId);
    const out = await guests.create({ kind: "page", owner, renderId: req.params.renderId, title: page.title });
    res.status(201).json({ guest: out.record, url: `/page-guest/${out.token}` });
  });
  app.delete("/api/pages/:kind/:ownerId/:renderId/guests/:guestId", requireGrant("boards.manage"), async (req, res) => {
    const owner = pageOwnerOf(req);
    const link = (await guests.listForPage(owner, req.params.renderId)).find((row) => row.id === req.params.guestId);
    if (!link || !(await guests.revoke(link.id))) throw new ChatError(404, "guest_not_found", "No active page guest link can be revoked");
    res.json({ ok: true });
  });
  app.get("/api/bots", requireGrant("chat.read"), async (_req, res) => {
    res.json(await board().listBots());
  });
  app.post("/api/bots", requireGrant("boards.manage"), async (req, res) => {
    res.status(201).json(await board().createBot(body(botCreateSchema, req)));
  });
  // A profile change — instructions, tone, the memory toggle — reaches the threads that are already
  // open: each send carries a contract built when the thread opened, and one frozen there would keep
  // the old words forever.
  app.patch("/api/bots/:id", requireGrant("boards.manage"), async (req, res) => {
    const bot = await board().patchBot(req.params.id, body(botPatchSchema, req));
    await manager.refreshBotContracts();
    res.json(bot);
  });
  app.get("/api/bots/:id/revisions", requireGrant("chat.read"), async (req, res) => {
    res.json(await board().botRevisions(req.params.id));
  });
  app.post("/api/bots/:id/revisions/:revision/restore", requireGrant("boards.manage"), async (req, res) => {
    const { baseRevision } = body(botRestoreSchema, req);
    const bot = await board().restoreBot(req.params.id, Number(req.params.revision), baseRevision);
    await manager.refreshBotContracts();
    res.json(bot);
  });
  // The sessions a bot started keep their `bot` tag after it is deleted: the tag is a fact
  // about the work, and the client words one whose profile is gone.
  app.delete("/api/bots/:id", requireGrant("boards.manage"), async (req, res) => {
    // A routine running as this bot would fail at 3 a.m.: remove the bot there first, like a room.
    const usedBy = routines.all().filter((routine) => routine.botId === req.params.id);
    if (usedBy.length > 0) throw new ChatError(409, "bot_in_use", `"${usedBy[0]?.name ?? "A routine"}" still runs as this bot; remove the bot from the routine first`);
    await board().deleteBot(req.params.id);
        await orchestration.forgetBot(req.params.id);
    // Its threads keep the tag, and their next send says "Deleted bot" with no memory text.
    await manager.refreshBotContracts();
    res.json({ ok: true });
  });

  // Per-bot memory (GRO-44 Phase 2): one file per bot, injected with every invocation.
  // Reading takes chat.read; writing takes boards.manage. Credential-shaped rows are refused.
  app.get("/api/bots/:id/memory", requireGrant("chat.read"), async (req, res) => {
    res.json(await board().readMemory(req.params.id));
  });
  app.put("/api/bots/:id/memory", requireGrant("boards.manage"), async (req, res) => {
    const memory = await board().saveMemory(req.params.id, body(botMemorySchema, req));
    await manager.refreshBotContracts();
    res.json(memory);
  });
  // One-way import of a resident's notes into a bot's memory. The stores stay separate:
  // the body only names a resident bound to this bot, and the server reads the notes itself.
  app.post("/api/bots/:id/memory/import", requireGrant("boards.manage"), express.json({ limit: "32kb" }), async (req, res) => {
    const { residentName } = body(memoryImportSchema, req);
    const report = await board().importResidentNotes(req.params.id, residentName, (name) => orchestration.boundResident(name)?.notes);
    // An import adds Rules/Preferences, so open threads of this bot must see them (S1).
    await manager.refreshBotContracts();
    res.json(report);
  });
  // The global About you: user-edited only, shared by every bot's injection.
  app.get("/api/bot-memory/about", requireGrant("chat.read"), async (_req, res) => {
    res.json(await board().readAbout());
  });
  app.put("/api/bot-memory/about", requireGrant("boards.manage"), async (req, res) => {
    const about = await board().saveAbout(body(aboutYouSchema, req));
    // About you sits inside every bot's injection, so every open bot thread is re-stated.
    await manager.refreshBotContracts();
    res.json(about);
  });

  // One row change in the Memory tab; "Forget" is a delete here with Undo, never a model request.
  app.post("/api/bots/:id/memory/rows", requireGrant("boards.manage"), express.json({ limit: "32kb" }), async (req, res) => {
    const result = await board().applyMemoryRow(req.params.id, body(memoryRowOpSchema, req));
    await manager.refreshBotContracts();
    res.json(result);
  });
  // Every accepted change lands here, each undoable once.
  app.get("/api/bots/:id/memory/changes", requireGrant("chat.read"), async (req, res) => {
    res.json({ changes: await board().listMemoryChanges(req.params.id) });
  });
  app.post("/api/bots/:id/memory/changes/:changeId/undo", requireGrant("boards.manage"), async (req, res) => {
    const memory = await board().undoMemoryChange(req.params.id, req.params.changeId);
    await manager.refreshBotContracts();
    res.json(memory);
  });

  app.get("/api/rooms", requireGrant("chat.read"), async (_req, res) => {
    res.json(await board().listRooms());
  });
  app.post("/api/rooms", requireGrant("boards.manage"), async (req, res) => {
    const info = await board().createRoom(body(roomCreateSchema, req));
    // The snapshot opens the room immediately, instead of a refetch from the client.
    res.status(201).json(await board().roomSnapshot(info.id));
  });
  app.get("/api/rooms/:id", requireGrant("chat.read"), async (req, res) => {
    res.json(await board().roomSnapshot(req.params.id));
  });
  app.patch("/api/rooms/:id", requireGrant("boards.manage"), async (req, res) => {
    res.json(await board().patchRoom(req.params.id, body(roomPatchSchema, req)));
  });
  app.post("/api/rooms/:id/members", requireGrant("boards.manage"), async (req, res) => {
    res.json(await board().addMember(req.params.id, body(memberAddSchema, req)));
  });
  app.patch("/api/rooms/:id/members/:memberId", requireGrant("boards.manage"), async (req, res) => {
    res.json(await board().patchMember(req.params.id, req.params.memberId, body(memberPatchSchema, req)));
  });
  app.delete("/api/rooms/:id/members/:memberId", requireGrant("boards.manage"), async (req, res) => {
    res.json(await board().removeMember(req.params.id, req.params.memberId));
  });
  app.post("/api/rooms/:id/members/:memberId/reset", requireGrant("boards.manage"), async (req, res) => {
    res.json(await board().resetMemberSession(req.params.id, req.params.memberId));
  });

  // Persist and queue: the turn runs on its own, with no request holding it open.
  app.post("/api/rooms/:id/messages", requireGrant("boards.manage"), async (req, res) => {
    res.status(202).json(await board().postMessage(req.params.id, body(roomMessageSchema, req)));
  });
  app.post("/api/rooms/:id/stop", requireGrant("boards.manage"), async (req, res) => {
    await board().stop(req.params.id);
    res.json({ ok: true });
  });
  app.delete("/api/rooms/:id/queue/:turnId", requireGrant("boards.manage"), async (req, res) => {
    res.json({ queued: await board().cancelQueued(req.params.id, req.params.turnId) });
  });
  app.get("/api/rooms/:id/requests/:requestId/form", requireGrant("chat.read"), async (req, res) => {
    const html = board().pendingForm(req.params.id, req.params.requestId);
    if (!html) throw new ChatError(404, "form_gone", "That form is no longer waiting for an answer");
    sendInteractionFormDocument(res, html);
  });

  app.post("/api/rooms/:id/requests/:requestId/answer", requireGrant("chat.approve"), freeTextCardGrant, async (req, res) => {
    const { answer, denialReason } = body(roomAnswerSchema, req);
    await board().answerRequest(req.params.id, req.params.requestId, answer, denialReason);
    res.json({ ok: true });
  });
  app.get("/api/rooms/:id/history", requireGrant("chat.read"), async (req, res) => {
    const query = roomHistoryQuery.parse(req.query);
    res.json({ records: await board().roomHistory(req.params.id, query) });
  });
  app.get("/api/rooms/:id/usage", requireGrant("chat.read"), async (req, res) => {
    res.json(await board().roomUsage(req.params.id));
  });
  app.get("/api/rooms/:id/export", requireGrant("chat.read"), async (req, res) => {
    const markdown = await board().exportRoom(req.params.id);
    const info = await board().roomSnapshot(req.params.id);
    const slug = info.room.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 40) || "room";
    res.setHeader("Content-Type", "text/markdown; charset=utf-8");
    res.setHeader("Content-Disposition", `attachment; filename="${slug}-${new Date().toISOString().slice(0, 10)}.md"`);
    res.send(markdown);
  });

  // The room stream: same snapshot/replay semantics as a chat's.
  app.get("/api/rooms/:id/events", requireGrant("chat.read"), async (req, res) => {
    const manager = board();
    const last = parseLastEventId(req.headers["last-event-id"] ?? req.query.lastEventId);
    res.writeHead(200, {
      "Content-Type": "text/event-stream; charset=utf-8",
      "Cache-Control": "no-cache, no-store, no-transform",
      Connection: "keep-alive",
      "X-Accel-Buffering": "no",
    });
    res.write("retry: 2000\n\n");
    let closed = false;
    const write = (chunk: string) => {
      if (!closed) res.write(chunk);
    };
    let unsubscribe: () => void;
    try {
      // subscribe validates the room before it sends anything, so an unknown id ends the stream cleanly.
      unsubscribe = await manager.subscribe(
        req.params.id,
        {
          send: (id: number, event) => write(`id: ${id}\nevent: room\ndata: ${JSON.stringify(event)}\n\n`),
          close: () => {
            if (!closed) {
              closed = true;
              res.end();
            }
          },
        },
        last,
      );
    } catch {
      closed = true;
      res.end();
      return;
    }
    const heartbeat = setInterval(() => write("event: heartbeat\ndata: {}\n\n"), deps.heartbeatMs ?? 20_000);
    req.on("close", () => {
      closed = true;
      clearInterval(heartbeat);
      unsubscribe();
    });
  });

  // A board-owned chat is driven only by its room scheduler. Ordinary chat routes
  // must not read it, answer its requests, or open a second writer on it.
  app.use("/api/chats/:id", (req, _res, next) => {
    const owned = deps.boards !== undefined && manager.list().some((chat) => chat.chatId === req.params.id && chat.owner);
    if (owned) throw new ChatError(404, "chat_not_found", "No such chat");
    next();
  });

  // ---- Review threads: comments pinned to a chat's diff lines ---------------------
  // A thread keys on the chat id alone, so a review outlives the chat being open (its
  // comments are the record it happened) and only the send needs a live chat. The
  // anchors carry the line's text and hash, so no route reads a diff.
  const review = async <T>(run: () => Promise<T>): Promise<T> => {
    try {
      return await run();
    } catch (error) {
      if (error instanceof ReviewProblem) throw new ChatError(error.status, error.code, error.message);
      throw error;
    }
  };

  /**
   * Where a chat's edited lines stand now: each edited file's present lines as hashes,
   * bounded, for the diff gutter's attribution marks. The lines themselves came from the
   * chat's own tool diffs, which a client already has; this only says which of them are
   * still in the file.
   */
  app.get("/api/chats/:id/attribution", requireGrant("chat.read"), async (req, res) => {
    res.json((await attributionSnapshot(manager.get(req.params.id))) satisfies AttributionSnapshot);
  });

  app.get("/api/chats/:id/review-threads", requireGrant("chat.read"), (req, res) => {
    res.json({ threads: reviewThreads.list(req.params.id) });
  });
  app.post("/api/chats/:id/review-threads", requireGrant("chat.write"), async (req, res) => {
    const { anchor, text } = body(createThreadSchema, req);
    res.status(201).json(await review(() => reviewThreads.create(req.params.id, anchor, text)));
  });
  /** Line moves one client's reconciliation pass found: the pin's hash matched at another line. */
  app.post("/api/chats/:id/review-threads/reanchor", requireGrant("chat.write"), async (req, res) => {
    const { moves } = body(reanchorSchema, req);
    res.json({ moved: await reviewThreads.move(req.params.id, moves) });
  });
  /**
   * Every open thread of this chat as one prompt, to this chat, another chat of the
   * same project, or a new one. While the target runs, the prompt queues as a
   * follow-up where the harness has them; otherwise the send waits for an idle chat.
   */
  app.post("/api/chats/:id/review-threads/send", requireGrant("chat.write"), async (req, res) => {
    const source = manager.get(req.params.id);
    const input = body(sendThreadsSchema, req);
    const threads = reviewThreads.list(source.chatId);
    const open = threads.filter((t) => t.status === "open");
    if (open.length === 0) throw new ChatError(400, "nothing_to_send", "There are no open comments to send");
    const prompt = batchPrompt(threads, new Set(input.stale));
    if (prompt.length > MAX_MESSAGE_CHARS) throw new ChatError(413, "prompt_too_long", `Those comments are ${prompt.length.toLocaleString("en-US")} characters; the limit is ${MAX_MESSAGE_CHARS.toLocaleString("en-US")}`);
    let target: Chat;
    let mode: "normal" | "followUp" = "normal";
    if (input.target.kind === "chat") {
      target = manager.get(input.target.chatId);
      const busy = target.status !== "idle" && target.status !== "error";
      // A follow-up only exists inside a run, so a stopping or compacting chat is still a wait.
      if (busy) {
        if (input.mode === "normal" || target.status !== "running" || !target.adapter.capabilities.supportsFollowUp) throw new ChatError(409, "chat_busy", "Wait until the agent is idle");
        mode = "followUp";
      }
    } else {
      const adapter = await availableAdapter(input.target.harnessId);
      target = await manager.create(adapter, await workspaces.get(source.workspace.id));
    }
    await target.send(prompt, mode);
    await reviewThreads.markSent(source.chatId, open.map((t) => t.id), Date.now());
    res.status(202).json({ accepted: true, targetChatId: target.chatId, sent: open.length } satisfies ReviewSendResult);
  });
  app.post("/api/chats/:id/review-threads/:threadId/notes", requireGrant("chat.write"), async (req, res) => {
    const { text } = body(replySchema, req);
    res.status(201).json(await review(() => reviewThreads.addNote(req.params.id, req.params.threadId, text)));
  });
  app.post("/api/chats/:id/review-threads/:threadId/status", requireGrant("chat.write"), async (req, res) => {
    const { status } = body(threadStatusSchema, req);
    res.json(await review(() => reviewThreads.setStatus(req.params.id, req.params.threadId, status)));
  });
  app.delete("/api/chats/:id/review-threads/:threadId", requireGrant("chat.write"), async (req, res) => {
    if (!(await reviewThreads.remove(req.params.id, req.params.threadId))) throw new ChatError(404, "no_thread", "No such comment thread");
    res.json({ ok: true });
  });

  app.post("/api/chats", requireGrant("chat.write"), async (req, res) => {
    const input = body(createChatSchema, req);
    // A bot profile first: an unknown one is a 404, and one that names another harness is a
    // refusal in words rather than a chat quietly moved to the harness the request asked for.
    // The profile's model, modes, and instructions belong to the harness it was made for.
    const bot = input.botId ? await board().getBot(input.botId) : null;
    if (bot && bot.harnessId !== input.harnessId) {
      throw new ChatError(400, "wrong_harness", `${bot.name} runs on ${bot.harnessId}; start this chat on that harness`);
    }
    const adapter = await availableAdapter(input.harnessId);
    const ws = await workspaces.get(input.workspaceId);
    const chat = await manager.create(adapter, ws, undefined, bot ? { bot: { id: bot.id, contract: botChatContract(bot, await board().memoryText(bot.id).catch(() => "")) } } : undefined);
    // The start screen's own picks win; what the request did not pick comes from the profile.
    const config = {
      ...botStartConfig(bot, adapter),
      ...(input.model !== undefined ? { model: input.model } : {}),
      ...(input.thinkingLevel !== undefined ? { thinkingLevel: input.thinkingLevel } : {}),
      ...(input.agent ? { agent: input.agent } : {}),
    };
    if (Object.keys(config).length > 0) {
      // A start-screen pick applies now, before any model call—including a primary role alone.
      try {
        // A profile's permission mode is the person's own pick, so a reopened chat keeps it as one made here.
        await chat.pickConfig(config);
      } catch (error) {
        await chat.dispose("The chosen model, thinking level, or primary agent was refused").catch(() => undefined);
        throw error;
      }
    }
    res.status(201).json(chat.snapshot());
  });

  app.post("/api/chats/resume", requireGrant("chat.write"), async (req, res) => {
    const input = body(resumeChatSchema, req);
    const adapter = await availableAdapter(input.harnessId);
    const prefix = `${adapter.id}:`;
    if (!input.sessionId.startsWith(prefix)) throw new ChatError(400, "wrong_harness", "Session belongs to another harness");
    const ws = await workspaces.get(input.workspaceId);
    const nativeId = input.sessionId.slice(prefix.length);
    // Refuse a room's session before any resume: a second writer outside the room scheduler is never allowed.
    if (deps.boards?.ownsNativeSession(adapter.id, nativeId)) throw new ChatError(404, "not_found", "That session belongs to a Board room");
    // A side chat's own session resumes here (it is how a closed tab comes back), but only through
    // its record and only with what it was opened with: a discarded one never returns, and an
    // enforced read-only one is never silently downgraded.
    const sideRecord = sideChats.forSession(input.sessionId);
    if (!sideRecord && sideChats.ownsSession(input.sessionId)) throw new ChatError(409, "side_discarded", "This side chat was discarded; start a new one with /btw");
    if (sideRecord?.readOnly && !adapter.capabilities.supportsReadOnlyOpen) {
      throw new ChatError(409, "side_read_only_unavailable", `${adapter.displayName} can no longer open a session read-only, so this side chat cannot be reopened safely`);
    }
    // A herdr pane runs this session's harness already: a second one here would write the same session file.
    if (deps.herdr && !input.ignoreHerdr && !manager.liveChatFor(adapter.id, nativeId)) {
      const pane = (await deps.herdr.bySession()).get(input.sessionId);
      if (pane) {
        throw new ChatError(409, "open_in_herdr", `This session is open in herdr (pane ${pane.paneId}, ${pane.status}): opening it here as well would run a second ${adapter.displayName} on the same session`);
      }
    }
    if (!manager.liveChatFor(adapter.id, nativeId) && handovers.has(input.sessionId) && !input.reclaim) {
      throw new ChatError(409, "session_handed", `This session was handed to a terminal (${handovers.get(input.sessionId) ?? "its command is no longer retained"}); reclaim it before resuming it here`);
    }
    // Reclaim may happen only when a native lease no longer holds the session; otherwise keep the lock and never start a second writer.
    if (!manager.liveChatFor(adapter.id, nativeId) && (await adapter.heldElsewhere?.(nativeId))) {
      throw new ChatError(409, "session_held", `This session is open in another ${adapter.displayName}: close that one first, or opening it here would run a second ${adapter.displayName} on the same session`);
    }
    if (input.reclaim && handovers.has(input.sessionId)) await handovers.take(input.sessionId);
    const chat = await manager.resume(adapter, ws, nativeId, undefined, {
      reclaim: input.reclaim === true,
      ...(sideRecord ? { side: sideChats.attachment(sideRecord, liveParent(sideRecord.parentSessionId)?.chatId ?? null) } : {}),
    });
    if (sideRecord) await sideChats.opened(sideRecord.id).catch(() => undefined);
    // Opening it read the session: a parked chat's mark said the live chat was gone, and this
    // one is back — the same native session, a new chat id, no second writer.
    void marks.set(`${adapter.id}:${nativeId}`, { parked: false }).catch(() => undefined);
    // A run was going when the last process stopped: its child died with it, so this
    // session carries the intent to carry on. One prompt, once, on the first open after
    // the restart — a chat nobody reopens starts nothing.
    if (chat.sessionId && (await resumeIntents.take(chat.sessionId)) && autoResumeEnabled(deps.settings?.configDir ?? deps.configDir ?? null)) {
      void chat.send(RESUME_TEXT, "normal").catch((error: unknown) => log(`resume working: ${errorMessage(error)}`));
    }
    res.json(chat.snapshot());
  });

  /**
   * Restart a chat's harness on the same session: the settings, tools, skills, and
   * extensions it loads are read again while the conversation stays. The old chat is
   * disposed and a new one resumes the session, so the answer carries the new chat id.
   */
  app.post("/api/chats/:id/restart", requireGrant("chat.write"), async (req, res) => {
    const old = manager.get(req.params.id);
    if (old.status !== "idle" && old.status !== "error") throw new ChatError(409, "busy", "Wait until the agent is idle");
    const prefix = `${old.adapter.id}:`;
    if (!old.sessionId?.startsWith(prefix)) throw new ChatError(409, "no_session", "This chat has no saved session to restart yet");
    const nativeId = old.sessionId.slice(prefix.length);
    const { workspace, adapter } = old;
    await old.dispose("Restarted");
    const chat = await manager.resume(adapter, workspace, nativeId);
    res.json(chat.snapshot());
  });

  // Show a herdr pane (a session open there). Only this machine: herdr's socket controls its terminals,
  // and a pane switched from another device would change a screen nobody there is looking at.
  app.post("/api/herdr/focus", async (req, res) => {
    if (res.locals.local !== true) throw new ChatError(403, "local_only", "Only this machine can switch herdr's panes");
    if (!deps.herdr?.on) throw new ChatError(404, "herdr_off", "The herdr integration is turned off");
    const { paneId } = body(herdrFocusSchema, req);
    try {
      await deps.herdr.focus(paneId);
    } catch (error) {
      if (error instanceof HerdrError) throw new ChatError(error.code === "not_running" || error.code === "timeout" ? 503 : 422, "herdr_failed", `herdr: ${error.message}`);
      throw error;
    }
    res.json({ ok: true });
  });

  // Device hosts (G13's interface, device-host.ts): what emulator/simulator farms hold,
  // read-only. No host is configured without one; nothing here starts or stops a device,
  // and a real adb/xcrun integration is documented as outstanding.
  app.get("/api/devices", requireGrant("chat.read"), async (_req, res) => {
    if (!deps.deviceHosts || deps.deviceHosts.length === 0) throw new ChatError(404, "no_device_hosts", "No device hosts are configured");
    const lists = await Promise.all(deps.deviceHosts.map(async (host) => ({ host: host.id, ...(await host.list()) })));
    res.json({ hosts: lists });
  });

  // An image under a prompt (see image-store): the id is the hash of its bytes, so it never changes.
  app.get("/api/images/:id", requireGrant("chat.read"), (req, res) => {
    const image = /^[0-9a-f]{32}$/.test(req.params.id) ? storedImage(req.params.id) : null;
    if (!image) throw new ChatError(404, "no_image", "That image is no longer held; reload the chat");
    res.setHeader("Content-Type", image.mimeType);
    res.setHeader("Cache-Control", "private, max-age=31536000, immutable");
    res.setHeader("X-Content-Type-Options", "nosniff");
    res.send(image.bytes);
  });

  // An agent-rendered HTML page, shown in a sandboxed frame. The id addresses
  // the bytes the chat's render tool stored; the chat in the path must be one
  // whose transcript carries that id, so one chat cannot read another's page.
  // Served as HTML, but to an opaque-origin frame (never allow-same-origin),
  // so its scripts cannot reach the app's session.
  app.get("/api/chats/:id/html-render/:renderId", requireGrant("chat.read"), async (req, res) => {
    const stateDir = deps.stateDir;
    if (!stateDir) throw new ChatError(404, "render_off", "HTML render is not wired on this server");
    const chat = manager.get(req.params.id);
    const id = req.params.renderId;
    const html = isHtmlRenderId(id) && chat.ownsHtmlRender(id) ? await readHtmlRender(stateDir, id) : null;
    res.setHeader("X-Content-Type-Options", "nosniff");
    // The chat embeds this page in a sandboxed iframe on the same origin; the
    // global helmet CSP (`frame-ancestors 'none'`) would block that framing.
    // A missing page is framed too: a JSON error under 'none' shows as the
    // browser's own "can't open this page" instead of saying what happened.
    res.setHeader("Content-Security-Policy", "default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'self'; sandbox allow-scripts allow-forms");
    if (html === null) {
      res.status(404).setHeader("Cache-Control", "no-store");
      res.type("html").send(RENDER_GONE_PAGE);
      return;
    }
    res.setHeader("Content-Type", "text/html; charset=utf-8");
    res.setHeader("Cache-Control", "private, max-age=31536000, immutable");
    res.send(html);
  });

  // A deep link's key (chat-stream.ts): a live chat's id, or the stable namespaced session id
  // (`pi:<native>`), which survives the reopen that mints a new chat id. Answers what opens it;
  // a key nothing knows is a 404 the client renders inert (the hash cleared, no error).
  app.get("/api/chats/link/:key", requireGrant("chat.read"), async (req, res) => {
    const key = String(req.params.key);
    if (!/^[\w.:+-]{1,160}$/.test(key)) throw new ChatError(400, "bad_link", "Not a chat link key");
    const direct = manager.peek(key);
    if (direct && direct.status !== "disposed") return void res.json({ chatId: key });
    const at = key.indexOf(":");
    if (at > 0) {
      const live = manager.liveChatFor(key.slice(0, at), key.slice(at + 1));
      if (live && live.status !== "disposed") return void res.json({ chatId: live.chatId });
    }
    const session = (await listSessions(null)).sessions.find((s) => s.id === key);
    if (session) return void res.json({ session: { id: session.id, harnessId: session.harnessId, workspaceId: session.workspaceId, title: session.title, liveChatId: session.liveChatId ?? null } });
    throw new ChatError(404, "unknown_chat", "No chat or session answers to that link");
  });

  app.get("/api/chats/:id", requireGrant("chat.read"), (req, res) => {
    res.json(manager.get(req.params.id).snapshot());
  });

  app.get("/api/chats/:id/events", requireGrant("chat.read"), (req, res) => {
    const chat = manager.get(req.params.id);
    const last = parseLastEventId(req.headers["last-event-id"] ?? req.query.lastEventId);
    const out = gzipEventStream(req, res);
    res.writeHead(200, {
      "Content-Type": "text/event-stream; charset=utf-8",
      "Cache-Control": "no-cache, no-store, no-transform",
      Connection: "keep-alive",
      "X-Accel-Buffering": "no",
      ...out.headers,
    });
    let closed = false;
    const write = (chunk: string) => {
      if (!closed) out.write(chunk);
    };
    write("retry: 2000\n\n");
    const unsubscribe = chat.subscribe(
      {
        send: (id: number, _event: ChatEvent, json: () => string) => write(`id: ${id}\nevent: chat\ndata: ${json()}\n\n`),
        close: () => {
          if (!closed) {
            closed = true;
            out.end();
          }
        },
      },
      last,
    );
    const heartbeat = setInterval(() => write("event: heartbeat\ndata: {}\n\n"), deps.heartbeatMs ?? 20_000);
    req.on("close", () => {
      closed = true;
      clearInterval(heartbeat);
      unsubscribe();
      out.end();
    });
  });

  app.post("/api/chats/:id/pastes", requireGrant("chat.write"), express.json({ limit: "1100kb" }), async (req, res) => {
    const chat = manager.get(req.params.id);
    const { text } = body(uploadPasteSchema, req);
    res.status(201).json(await storePaste(chat.chatId, text));
  });
  app.delete("/api/chats/:id/pastes/:pasteId", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    await deletePaste(chat.chatId, req.params.pasteId);
    res.json({ ok: true });
  });

  const checkImages = (images: ImageAttachment[]): void => {
    for (const image of images) {
      if (sniffImage(image.data) !== image.mimeType) throw new ChatError(400, "bad_image", "An attachment is not the image type it claims to be");
    }
  };
  /** What tells the agent where each parked paste is: the message itself carries only their ids. */
  const pasteLines = async (chatId: string, attachments: Array<{ id: string }>): Promise<string[]> =>
    (await Promise.all(attachments.map((a) => resolvePaste(chatId, a.id)))).map((p) => `[Pasted content is saved as ${p.path} (${p.lines.toLocaleString("en-US")} lines). Read that file with your tools rather than asking me to resend it.]`);

  app.post("/api/chats/:id/messages", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    const { text, images, mode, compactFirst, attachments } = body(sendMessageSchema, req);
    checkImages(images);
    // The session was handed to a terminal (its resume line copied) and not reclaimed: writing
    // here alongside the pasted line would be a second writer, so the send waits until the
    // chat is closed (completing the handover) or reclaimed in the session list.
    if (mode === "normal" && chat.sessionId && handovers.has(chat.sessionId)) {
      throw new ChatError(409, "session_handed", `This session was handed to a terminal: reclaim it in the session list, or close the chat here first, so only one process writes it`);
    }
    // Wake a parked chat before consuming attachments: a failed wake sends nothing and saves no image.
    await chat.ensureLive();
    const pastes = await pasteLines(chat.chatId, attachments);
    const config = chat.snapshot().config;
    // One preparation applies to normal sends, steering, follow-ups, and stop-and-send alike.
    const prepared = await prepareImages(chat.chatId, text, images, config.models, config.model);
    const prompt = [...pastes, prepared.text].filter(Boolean).join("\n\n");
    if (mode === "stopAndSend") {
      // Retain the harness's exact remaining list (including its order), not a fabricated duplicate queue.
      const rest = { steering: [...chat.snapshot().queue.steering], followUp: [...chat.snapshot().queue.followUp] };
      await chat.send(prompt, mode, prepared.images, compactFirst ? { compactFirst } : {});
      if (rest.steering.length > 0 || rest.followUp.length > 0) {
        // A promoted sibling begins the next run in order after this explicit stop-and-send request settles.
        for (const text of rest.steering) await chat.send(text, "steer");
        for (const text of rest.followUp) await chat.send(text, "followUp");
      }
    } else {
      await chat.send(prompt, mode, prepared.images, compactFirst ? { compactFirst } : {});
    }
    res.status(202).json({ accepted: true, mode });
  });

  app.post("/api/chats/:id/rewind", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    const { turn, text, images } = body(rewindSchema, req);
    // Wake before saving images: a failed wake must not mutate the session.
    await chat.ensureLive();
    const config = chat.snapshot().config;
    const prepared = await prepareImages(chat.chatId, text, images, config.models, config.model);
    await chat.rewind(turn, prepared.text, prepared.images);
    res.status(202).json({ accepted: true });
  });

  app.post("/api/chats/:id/abort", requireGrant("chat.write"), (req, res) => {
    const chat = manager.get(req.params.id);
    chat.abort().catch((error: unknown) => log(`abort failed: ${errorMessage(error)}`));
    res.status(202).json({ accepted: true });
  });

  app.get("/api/chats/:id/accounts", requireGrant("chat.read"), async (req, res) => {
    res.json({ accounts: await manager.get(req.params.id).accounts() });
  });
  app.post("/api/chats/:id/account", requireGrant("chat.write"), async (req, res) => {
    const { id } = body(accountSelectionSchema, req);
    await manager.get(req.params.id).pinAccount(id);
    res.json({ ok: true });
  });

  app.patch("/api/chats/:id/config", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    await chat.pickConfig(body(patchConfigSchema, req));
    res.json(chat.snapshot().config);
  });

  // A subagent's own transcript, for the viewer: read from the file its harness wrote.
  app.get("/api/chats/:id/tools/:toolId/agents/:runId", requireGrant("chat.read"), async (req, res) => {
    res.json(await manager.get(req.params.id).subagentTranscript(req.params.toolId, req.params.runId));
  });

  // What came before the compaction a transcript starts at, for reading only: the newest of it, up to a bound.
  app.get("/api/chats/:id/earlier", requireGrant("chat.read"), async (req, res) => {
    const items = await manager.get(req.params.id).earlier();
    let room = EARLIER_CHARS;
    const from = items.findLastIndex((item) => (room -= JSON.stringify(item).length) < 0) + 1;
    res.json({ items: items.slice(from), truncated: from > 0 });
  });

  app.get("/api/chats/:id/commands", requireGrant("chat.read"), async (req, res) => {
    res.json({ commands: await manager.get(req.params.id).commands() });
  });

  // A chat's delegated tasks, for the panel above its composer: the same bounded rows its
  // snapshot carries (`task` events keep them current), read fresh for a panel opened late.
  app.get("/api/chats/:id/tasks", requireGrant("chat.read"), (req, res) => {
    res.json({ tasks: orchestration.tasksFor(manager.get(req.params.id)) });
  });

  /** Editable worker proposals are owned by this chat; a different browser chat cannot confirm them. */
  app.get("/api/chats/:id/plans", requireGrant("chat.read"), (req, res) => {
    const snap = manager.get(req.params.id).snapshot();
    res.json({ plan: snap.plan ?? null });
  });
  app.post("/api/chats/:id/plans", requireGrant("chat.write"), async (req, res) => {
    const input = body(workerPlanSaveSchema, req);
    const args = { ...input, action: "save" as const };
    res.status(201).json(await orchestration.editPlanFor(manager.get(req.params.id), args));
  });
  app.post("/api/chats/:id/plans/:action", requireGrant("chat.write"), async (req, res) => {
    const input = body(workerPlanConfirmSchema, req);
    const action = req.params.action;
    if (action !== "confirm" && action !== "cancel") throw new ChatError(404, "not_found", "No such plan action");
    res.json(await orchestration.editPlanFor(manager.get(req.params.id), { planId: input.planId, action }));
  });

  // The user stopping a child its chat's agent started. The tool's own cancel answers the model;
  // this one answers the panel, so a child that is slow to settle still comes back cancelled
  // rather than as a 504. Refusals are the tool's: unknown_task, not_your_task.
  app.post("/api/chats/:id/tasks/:taskId/cancel", requireGrant("chat.write"), async (req, res) => {
    res.json({ task: await orchestration.cancelFor(manager.get(req.params.id), req.params.taskId) });
  });

  // A finished isolated worker is only reviewed by the person's explicit decision; apply never
  // races a moved lead or worker head. Cleanup still refuses unreviewed changes.
  const integrationOf = (chatId: string, id: string): IntegrationRecord => {
    // Every browser action passes through the existing parent ownership check first.
    void orchestration.taskFor(manager.get(chatId), id);
    const record = integrationLedger?.get(id);
    if (!record) throw new ChatError(404, "no_integration", `No review record for task ${id}`);
    return record;
  };
  app.get("/api/chats/:id/tasks/:taskId/review", requireGrant("chat.read"), async (req, res) => {
    const record = integrationOf(req.params.id, req.params.taskId);
    const ws = await workspaces.get(record.workspaceId);
    const heads = integrationLedger
      ? await integrationLedger.headsMatch(record, { root: ws.path, ws, trees: projectTrees as never }).catch(() => null)
      : null;
    res.json({ record, headsMatch: heads?.match ?? null, reason: heads?.reason ?? null });
  });
  app.post("/api/chats/:id/tasks/:taskId/review", requireGrant("workspaces.manage"), async (req, res) => {
    // An apply writes the reviewed worker's changes into the lead checkout: the same
    // bound as the git panel's own writes, checked before the record or the project.
    requireThisMachine(req, res);
    if (!integrationLedger) throw new ChatError(501, "review_off", "Reviews are not wired on this server");
    const input = body(taskReviewDecisionSchema, req);
    // The chat must own the task, and the record's project must be the one the request
    // names: an apply writes the lead checkout, so a foreign chat or a swapped workspace
    // is refused here rather than trusted from the body.
    const record = integrationOf(req.params.id, req.params.taskId);
    if (record.workspaceId !== input.workspaceId) throw new ChatError(409, "wrong_workspace", "This task's review belongs to another project");
    const ws = await workspaces.get(record.workspaceId);
    const by = requester(req, res);
    const who = by.local ? "local" : by.authority || by.kind;
    const result = await integrationLedger.reviewTask(req.params.taskId, input.decision, input.note, who, {
      root: ws.path,
      ws,
      trees: projectTrees as never,
    });
    res.json(result);
  });
  app.post("/api/chats/:id/tasks/:taskId/unreview", requireGrant("workspaces.manage"), async (req, res) => {
    if (!integrationLedger) throw new ChatError(501, "review_off", "Reviews are not wired on this server");
    // The inverse needs the project: an applied patch is reversed in the lead checkout there.
    const record = integrationOf(req.params.id, req.params.taskId);
    const ws = await workspaces.get(record.workspaceId);
    res.json({ record: await integrationLedger.unreview(req.params.taskId, { root: ws.path, ws, trees: projectTrees as never }) });
  });
  app.get("/api/chats/:id/tasks/:taskId/review/diff", requireGrant("chat.read"), async (req, res) => {
    if (!integrationLedger) throw new ChatError(501, "review_off", "Reviews are not wired on this server");
    const record = integrationOf(req.params.id, req.params.taskId);
    const { path: file } = raceDiffQuery.parse(req.query);
    const ws = await workspaces.get(record.workspaceId);
    res.json(await integrationLedger.diff(req.params.taskId, file, { root: ws.path, ws, trees: projectTrees as never }));
  });
  app.post("/api/chats/:id/tasks/:taskId/review/cleanup", requireGrant("workspaces.manage"), async (req, res) => {
    if (!integrationLedger) throw new ChatError(501, "review_off", "Reviews are not wired on this server");
    const record = integrationOf(req.params.id, req.params.taskId);
    const ws = await workspaces.get(record.workspaceId);
    res.json(await integrationLedger.cleanup(req.params.taskId, { root: ws.path, ws, trees: projectTrees as never }));
  });

  app.post("/api/chats/:id/models/refresh", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    await chat.refreshModels();
    res.json(chat.snapshot().config);
  });

  // An edited or removed queued message: the whole queue, as it should now be.
  app.put("/api/chats/:id/queue", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    await chat.replaceQueue(body(queueSchema, req));
    res.json({ accepted: true });
  });

  app.post("/api/chats/:id/rename", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    await chat.rename(body(renameSchema, req).name);
    res.json({ title: chat.title });
  });

  app.post("/api/chats/:id/compact", requireGrant("chat.write"), (req, res) => {
    const chat = manager.get(req.params.id);
    const { instructions } = body(compactSchema, req);
    if (chat.status !== "idle") throw new ChatError(409, "busy", "Compact only while idle");
    chat.compact(instructions).catch((error: unknown) => log(`compact failed: ${errorMessage(error)}`));
    res.status(202).json({ accepted: true });
  });

  /**
   * Carry a chat on after a usage limit resets. The timer is the server's, so it
   * fires with every browser closed; the route is bounded a little under
   * setTimeout's own ceiling (24.8 days), which is longer than any limit window.
   */
  app.post("/api/chats/:id/continue-at", requireGrant("chat.write"), (req, res) => {
    const chat = manager.get(req.params.id);
    const { at } = body(continueAtSchema, req);
    if (at !== null && at > Date.now() + 24 * 86_400_000) throw new ChatError(400, "bad_continue", "That is further away than a month");
    chat.scheduleContinue(at);
    const offer = offers.get(chat);
    if (at !== null && offer) {
      offers.delete(chat);
      chat.fallbackNotice(offerId(offer.stop), "Waiting until the usage limit resets.");
    }
    res.json({ ok: true, continueAt: chat.continueAt });
  });
  app.post("/api/chats/:id/run", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    const { command, shell } = body(runCommandSchema, req);
    log(`run: a ${shell} command in ${chat.workspace.name}`);
    await prepareSpawnEnv(chat.workspace.path);
    res.json(await runCommand(command, shell, chat.workspace.path));
  });

  // The project's git status (the composer's git row) and a listed file's diff.
  app.get("/api/chats/:id/git", requireGrant("chat.read"), async (req, res) => {
    const chat = manager.get(req.params.id);
    res.json({ status: await cachedGitStatus(chat.workspace.path).catch(() => null), direnv: await direnvStateAsync(chat.workspace.path) });
  });
  app.get("/api/chats/:id/git/diff", requireGrant("chat.read"), async (req, res) => {
    const chat = manager.get(req.params.id);
    const file = typeof req.query.path === "string" ? req.query.path : "";
    if (!file || file.length > 4096) throw new ChatError(400, "bad_path", "Name a changed file");
    const side = req.query.side === "staged" || req.query.side === "untracked" ? req.query.side : "unstaged";
    const diff = await gitFileDiff(chat.workspace.path, file, side).catch((error: unknown) => {
      throw new ChatError(422, "git_failed", errorMessage(error));
    });
    if (!diff) throw new ChatError(404, "not_changed", "That file has no changes now");
    res.json(diff);
  });

  const gitWrite = async (req: Request<{ id: string }>, res: Response, run: (cwd: string) => Promise<GitStatus>) => {
    const chat = manager.get(req.params.id);
    // A remote device may read the project's git status but cannot change it; even a
    // full session has this bound (the same check gates every other checkout write).
    requireThisMachine(req, res);
    try {
      return await run(chat.workspace.path);
    } catch (error) {
      if (error instanceof GitActionError) throw new ChatError(error.status, error.code, error.message);
      throw error;
    }
  };
  /** Stage, unstage, or commit from the git panel: every write this app makes to a repository, by hand. */
  app.post("/api/chats/:id/git/stage", requireGrant("chat.write"), async (req, res) => {
    const { paths } = body(gitPathsSchema, req);
    res.json({ status: await gitWrite(req, res, (cwd) => stageFiles(cwd, paths)) });
  });
  app.post("/api/chats/:id/git/unstage", requireGrant("chat.write"), async (req, res) => {
    const { paths } = body(gitPathsSchema, req);
    res.json({ status: await gitWrite(req, res, (cwd) => unstageFiles(cwd, paths)) });
  });
  app.post("/api/chats/:id/git/commit", requireGrant("chat.write"), async (req, res) => {
    const { message } = body(gitCommitSchema, req);
    res.json({ status: await gitWrite(req, res, (cwd) => commitStaged(cwd, message)) });
  });

  // File checkpoints: what restoring a turn would do, doing it, and putting the files back again.
  const checkpointsOf = (chat: Chat, write: boolean) => {
    if (!chat.checkpoints) throw new ChatError(404, "no_checkpoints", "This chat keeps no file checkpoints");
    if (write && chat.status !== "idle" && chat.status !== "error") throw new ChatError(409, "busy", "Wait until the agent is idle");
    // A prompt-only side chat shares this worktree without a checkpoint of its own: while it runs or
    // has used a tool, putting the parent's files back could undo work nothing here recorded. The
    // refusal names the chats, and discard is the way out (S10).
    const untracked = write && chat.sessionId ? sideChats.untrackedFor(chat.sessionId) : [];
    if (untracked.length > 0) {
      throw new ChatError(409, "side_worktree_untracked", "A side chat may have changed files that are not checkpointed. Discard it from the Side chats list in the web app, then try again.", {
        sideChats: untracked.map((record) => ({ id: record.id, title: record.title })),
      });
    }
    return chat.checkpoints;
  };
  const turnOf = (raw: string) => {
    const turn = Number(raw);
    if (!Number.isInteger(turn) || turn < 1) throw new ChatError(400, "bad_turn", "Not a turn");
    return turn;
  };
  const checkpointFailure = (error: unknown): never => {
    throw error instanceof ChatError ? error : new ChatError(422, "checkpoint_failed", errorMessage(error));
  };
  // The file timeline: each prompt's checkpoint, and what changed between any two of them (or now).
  app.get("/api/chats/:id/checkpoints", requireGrant("chat.read"), async (req, res) => {
    const cp = checkpointsOf(manager.get(req.params.id), false);
    await cp.start();
    res.json({ points: cp.points() });
  });
  app.get("/api/chats/:id/checkpoints/compare", requireGrant("chat.read"), async (req, res) => {
    const cp = checkpointsOf(manager.get(req.params.id), false);
    const { from, to } = checkpointCompareSchema.parse(req.query);
    res.json((await cp.compare(from, to).catch(checkpointFailure)) satisfies CheckpointComparison);
  });
  app.get("/api/chats/:id/checkpoints/:turn", requireGrant("chat.read"), async (req, res) => {
    const cp = checkpointsOf(manager.get(req.params.id), false);
    const { files } = await cp.preview(turnOf(req.params.turn)).catch(checkpointFailure);
    res.json({ files } satisfies CheckpointPreview);
  });
  app.post("/api/chats/:id/checkpoints/:turn/restore", requireGrant("chat.write"), async (req, res) => {
    const cp = checkpointsOf(manager.get(req.params.id), true);
    const { paths } = body(restoreSchema, req);
    res.json((await cp.restore(turnOf(req.params.turn), paths).catch(checkpointFailure)) satisfies CheckpointRestored);
  });
  app.post("/api/chats/:id/checkpoints/put-back", requireGrant("chat.write"), async (req, res) => {
    const cp = checkpointsOf(manager.get(req.params.id), true);
    const { tree, paths } = body(putBackSchema, req);
    const all = paths ?? (await cp.previewTree(tree).catch(checkpointFailure)).files.map((f) => f.path);
    if (all.length === 0) {
      res.json({ files: [], undo: tree } satisfies CheckpointRestored);
      return;
    }
    res.json((await cp.restore(null, all, tree).catch(checkpointFailure)) satisfies CheckpointRestored);
  });

  app.post("/api/chats/:id/fork", requireGrant("chat.write"), async (req, res) => {
    const { through } = body(forkChatSchema, req);
    const chat = manager.get(req.params.id);
    // A fork of a side chat would be an ordinary chat holding its transcript: refuse rather than promote it.
    if (chat.side) throw new ChatError(409, "side_chat_action", "Not available in a side chat.");
    if (!chat.adapter.capabilities.supportsFork) throw new ChatError(400, "unsupported", `${chat.adapter.displayName} sessions cannot be forked`);
    if (!chat.nativeId) throw new ChatError(409, "not_started", "This chat has no session to fork yet");
    const forked = await chat.adapter.forkSession({ cwd: chat.workspace.path, nativeId: chat.nativeId, throughTurns: through });
    // An edited or retried prompt carries on as the chat it came from: the same mode, not the harness's default.
    if (chat.keptMode !== null) sessionModes.set(`${chat.harnessId}:${forked.nativeId}`, chat.keptMode);
    res.status(201).json((await manager.resume(chat.adapter, chat.workspace, forked.nativeId, undefined, chat.bot ? { bot: chat.bot } : undefined)).snapshot());
  });

  // The tree of a Pi-family session: what an edit or retry left behind beside the path the chat is on. Read from the file, never
  // started; a fork of a branch is a new session in the harness's own store (the source file is not touched).
  app.get("/api/chats/:id/branches", requireGrant("chat.read"), async (req, res) => {
    const chat = manager.get(req.params.id);
    const { adapter } = chat;
    if (!adapter.capabilities.supportsBranches || !adapter.listBranches) throw new ChatError(400, "unsupported", `${adapter.displayName} sessions keep no branches`);
    if (!chat.nativeId) return res.json({ branches: [] });
    res.json({ branches: (await adapter.listBranches({ cwd: chat.workspace.path, nativeId: chat.nativeId })) ?? [] });
  });
  app.post("/api/chats/:id/branch", requireGrant("chat.write"), async (req, res) => {
    const { leafId } = body(branchChatSchema, req);
    const chat = manager.get(req.params.id);
    const { adapter } = chat;
    if (!adapter.capabilities.supportsBranches || !adapter.forkBranch) throw new ChatError(400, "unsupported", `${adapter.displayName} sessions keep no branches`);
    if (!chat.nativeId) throw new ChatError(409, "not_started", "This chat has no session to branch yet");
    const forked = await adapter.forkBranch({ cwd: chat.workspace.path, nativeId: chat.nativeId, leafId }).catch((error: unknown) => {
      throw new ChatError(404, "no_branch", errorMessage(error));
    });
    if (chat.keptMode !== null) sessionModes.set(`${chat.harnessId}:${forked.nativeId}`, chat.keptMode);
    res.status(201).json((await manager.resume(adapter, chat.workspace, forked.nativeId, undefined, chat.bot ? { bot: chat.bot } : undefined)).snapshot());
  });

  /**
   * A summary a model wrote, as the first message the target gets, or why it could not be had. Who writes it is
   * the request's choice when that harness is available and not limited, else the default (shared/handoff.ts:
   * the source's own, or the target's once the source is limited); with no one, nothing is started.
   */
  /**
   * Briefings a writer finished and no new chat has taken yet, by the request that asked for them: the writer runs
   * before the target chat exists, so a target that then fails to start answers 502, which an idempotency key does
   * not keep and a client retries, and a retry must not pay for a second writer. A few minutes, a few entries.
   */
  const unclaimedBriefings = new Map<string, { at: number; text: string; writer: WriterChoice }>();
  const BRIEFING_KEEP_MS = 5 * 60_000;
  const writeSummary = async (
    chat: Chat,
    target: HarnessAdapter,
    snap: ChatSnapshot,
    o: { seed: HandoffSeed; draft: string | null; through: number | undefined; model: string | undefined; writer: { harness?: string | undefined; model?: string | undefined }; running: { stop: AbortController } },
  ): Promise<{ ok: true; text: string; writer: WriterChoice; /** The new chat exists: the briefing is spent. */ claim: () => void } | { ok: false; reason: string; stopped?: true }> => {
    if (isEmptySeed(o.seed)) return { ok: false, reason: "There is nothing in this chat to summarise" };
    return await writeSummaryWithin(chat, target, snap, o);
  };
  const writeSummaryWithin = async (
    chat: Chat,
    target: HarnessAdapter,
    snap: ChatSnapshot,
    o: { seed: HandoffSeed; draft: string | null; through: number | undefined; model: string | undefined; writer: { harness?: string | undefined; model?: string | undefined }; running: { stop: AbortController } },
  ): Promise<{ ok: true; text: string; writer: WriterChoice; claim: () => void } | { ok: false; reason: string; stopped?: true }> => {
    if (o.running.stop.signal.aborted) return { ok: false, reason: "The handoff was stopped", stopped: true };
    const now = Date.now();
    for (const [k, v] of unclaimedBriefings) if (now - v.at > BRIEFING_KEEP_MS) unclaimedBriefings.delete(k);
    const kept = `${chat.chatId}\0${snap.items.length}\0${JSON.stringify([target.id, o.through, o.model, o.writer, o.draft])}`;
    const held = unclaimedBriefings.get(kept);
    if (held) return { ok: true, text: held.text, writer: held.writer, claim: () => void unclaimedBriefings.delete(kept) };
    const limitedNow = async (adapter: HarnessAdapter): Promise<boolean> => (await limits.limitedSources(adapter.displayName).catch(() => new Set<string>())).size > 0;
    const usable = (id: string): HarnessAdapter | null => {
      const adapter = registry.get(id);
      // A writer reads unattended, so only a harness that can be opened read-only may be one.
      return adapter && registry.isAvailable(id) && adapter.capabilities.supportsReadOnlyOpen === true && !adapter.workspaceProblem(chat.workspace.path) ? adapter : null;
    };
    const sourceLimited = snap.limitedAccounts.length > 0 || (await limitedNow(chat.adapter));
    const targetLimited = await limitedNow(target);
    let choice = defaultWriter({ source: chat.adapter.id, sourceModel: snap.config.model, sourceLimited, target: target.id, targetModel: o.model ?? null, targetLimited, available: (id) => usable(id) !== null });
    if (o.writer.harness) {
      // A harness the request names wins when it can write; a limited or missing one is not an error, the default stands.
      const named = usable(o.writer.harness);
      if (named && !(await limitedNow(named))) choice = { harness: named.id, model: o.writer.model ?? null };
    } else if (o.writer.model && choice) choice = { harness: choice.harness, model: o.writer.model };
    if (!choice) return { ok: false, reason: sourceLimited && targetLimited ? `${chat.adapter.displayName} and ${target.displayName} have both reached a usage limit` : "No harness that can write a summary read-only is available" };
    const adapter = usable(choice.harness);
    if (!adapter) return { ok: false, reason: "The writer's harness is not available" };
    const frame = { from: chat.adapter.displayName, writer: choice, writerName: adapter.displayName, project: chat.workspace.name, todos: snap.todos, draft: o.draft };
    // Settled before anything is spent: a draft this long leaves no room for a briefing beside it.
    if (writtenBriefRoom(frame) < BRIEFING_MIN_CHARS) return { ok: false, reason: "Your draft leaves no room for a written summary" };
    const record = toSeed(snap.items, { title: snap.title, todos: snap.todos, throughTurns: o.through, recentTurns: WRITER_RECENT_TURNS });
    const outcome = await writeBriefing(
      { chats: manager, hide: (sessionId) => routineRuns.hideSession(sessionId), timeoutMs: deps.handoffWriterTimeoutMs ?? WRITER_TIMEOUT_MS },
      { adapter, model: choice.model, workspace: chat.workspace, prompt: writerPrompt(record, { from: chat.adapter.displayName, project: chat.workspace.name }), title: snap.title || chat.workspace.name, signal: o.running.stop.signal },
    );
    if (!outcome.ok) return outcome;
    const text = writtenBriefPrompt(outcome.briefing, { ...frame, writer: outcome.writer, writerName: registry.get(outcome.writer.harness)?.displayName ?? outcome.writer.harness });
    unclaimedBriefings.set(kept, { at: Date.now(), text, writer: outcome.writer });
    while (unclaimedBriefings.size > 20) unclaimedBriefings.delete(unclaimedBriefings.keys().next().value as string);
    return { ok: true, text, writer: outcome.writer, claim: () => void unclaimedBriefings.delete(kept) };
  };
  const tooLong = () => new ChatError(413, "message_too_long", `The request leaves no room for the handoff's record (${MAX_MESSAGE_CHARS.toLocaleString("en-US")} characters at most)`);
  /** Source chats with a handoff under way: a second one (another tab, another key) is refused until the first ends. */
  const handingOff = new Map<string, { stop: AbortController; /** Still inside the phase a Stop can cancel: a writer was asked for and the new chat is not being made yet. */ cancellable: boolean }>();
  /**
   * Continue `chat` in `harness`: a copy of its turns where the harness keeps them, else a fresh chat briefed
   * with a summary. `how` picks one (absent: copy where the target can; a chain step never says, and never
   * starts a model); `model` is set on the new chat before anything is sent to it.
   */
  const handoffChat = async (
    chat: Chat,
    harness: string,
    { through: upTo, prompt, how, whole, model, writer, automatic }: {
      through?: number; prompt?: string; how?: HandoffHow; whole?: boolean; model?: string;
      writer?: { harness?: string | undefined; model?: string | undefined };
      automatic?: { lineage: FallbackLineage; stop: LimitStop; thinking?: string | undefined };
    } = {},
  ): Promise<{ moved: Chat; how: HandoffDone; turns: number; writer?: WriterChoice; fallback: string | null }> => {
    // A Board room's bot or a peer's task runs under its owner's rules; a copy of it would carry on outside them.
    // The /api/chats/:id guard above already answers 404 for these; this is the check for a caller that never went through it (a chain step, a server without boards).
    if (chat.owner) throw new ChatError(403, "board_owned", "Board or peer chats cannot be handed off");
    // A side chat is a question asked beside another chat, not a chat of its own: handing it off
    // would turn it into an ordinary one and take checkpoints (S4).
    if (chat.side) throw new ChatError(409, "side_chat_action", "Not available in a side chat.");
    const target = await availableAdapter(harness);
    if (chat.fallbackInProgress && !automatic) throw new ChatError(409, "handoff_running", "This chat is being handed off");
    if (target.id === chat.adapter.id && (!automatic || !model || model === chat.snapshot().config.model)) throw new ChatError(400, "same_harness", "That chat is already in this harness");
    if (!chat.nativeId) throw new ChatError(409, "not_started", "This chat has no session to hand off yet");
    // A chat started as a bot continues as that bot: both ways of making the target stamp the source's
    // profile on it before its session is registered, so the target is tagged by the same path that tags a
    // started bot chat. First tag wins in the marks store, so a retried handoff cannot move the work.
    const asBot = chat.bot ? { bot: chat.bot } : undefined;
    const chosen = how ?? howFor(target);
    if (!howAllowed(chosen, target)) throw new ChatError(400, "cannot_copy", `${target.displayName} cannot keep past turns: send a summary instead`);
    // A model-written briefing is a kind of summary; with a copy there is nothing for a writer to write.
    if (writer !== undefined && chosen !== "summary") throw new ChatError(400, "writer_needs_summary", "A writer goes only with a summary");
    if (model && !target.capabilities.supportsModelSelection) throw new ChatError(400, "model_unsupported", `${target.displayName} does not let a model be chosen`);
    if (handingOff.has(chat.chatId)) throw new ChatError(409, "handoff_running", "This chat is already being handed off");
    // A draft that cannot fit beside the briefing's frame is refused before the source is stopped: the stop cannot be undone.
    // A copy into a harness that cannot store past turns goes as one record in the first message, like a summary.
    let asRecord = chosen === "copy" && !copiesNatively(target);
    if ((chosen === "summary" || asRecord) && prompt?.trim() && briefFrameChars({ from: chat.adapter.displayName, project: chat.workspace.name, draft: prompt, todos: chat.snapshot().todos }) > MAX_MESSAGE_CHARS) throw tooLong();
    // Recorded before the source is stopped, so a Stop pressed while the abort settles still reaches this handoff:
    // a writer is the only phase it can cancel, and that phase starts with the request.
    const running = { stop: new AbortController(), cancellable: writer !== undefined };
    handingOff.set(chat.chatId, running);
    // The handoff drives the source from here until it ends: the reaper must not close it mid-handoff.
    const release = chat.reserveWork();
    try {
      // Busy chats stop first (stop-here-continue-there); the source stays open
      // in aborted state so nothing is lost if seeding fails.
      if (chat.status === "running" || chat.status === "compacting" || chat.status === "stopping") await chat.abort();
      const sourceIdentity = { chatId: chat.chatId, harnessId: chat.harnessId, nativeId: chat.nativeId };
      const grants = await handoffGrants;
      const lineage = automatic?.lineage ?? fallbackLineage.get(chat) ?? grants.forChat(sourceIdentity)?.fallback;
      // The whole conversation goes, with what the harness kept from before a compaction; a chosen turn counts from there.
      const earlier = await chat.earlier();
      const shown = chat.snapshot();
      const snap = { ...shown, items: [...earlier, ...shown.items] };
      const through = upTo === undefined ? undefined : upTo + toSeed(earlier, { images: () => null }).turnCount;
      const seedOpts = { title: snap.title, todos: snap.todos, ...(through !== undefined ? { throughTurns: through } : {}) };
      // As it is: every turn (a record in the first message counts as whole too, since it is the only way it goes).
      let seed = chosen === "copy" && (whole || asRecord) ? wholeSeed(snap.items, seedOpts) : toSeed(snap.items, seedOpts);
      const draft = prompt?.trim() ? prompt : null;
      if (isEmptySeed(seed) && !draft) throw new ChatError(400, "empty_handoff", "There is nothing to hand off yet");
      const turns = seed.turnCount;
      // The model is chosen before the first message so that message runs on it. A model the harness then refuses
      // leaves the chat on its default, as a rotation does, rather than losing the handoff.
      const choose = async (moved: Chat) => {
        if (!automatic) {
          if (model) await moved.setConfig({ model }).catch(() => undefined);
          return;
        }
        try {
          if (model) await moved.setConfig({ model });
          if (automatic.thinking) await moved.setConfig({ thinkingLevel: automatic.thinking });
        } catch (error) {
          await moved.dispose("The fallback settings were rejected");
          throw error;
        }
      };
      /**
       * Say where the chat went, in both chats, before the new one's first message is sent (so the line is not read as
       * part of that message's work): the new chat names the chat it came from, and the chat that was left keeps a line
       * naming the new one, with the id a client opens it by. What it says is the result's own account.
       */
      const announce = (moved: Chat, done: { how: HandoffDone; turns: number; writer?: WriterChoice; fallback: string | null }): void => {
        const config = moved.snapshot().config;
        const modelName = handoffModelName({ model: config.model, models: config.models });
        const writerName = done.writer ? (registry.get(done.writer.harness)?.displayName ?? done.writer.harness) : null;
        moved.note(handoffNotice({ source: chat.adapter.displayName, how: done.how, turns: done.turns, model: modelName, writer: writerName, fallback: done.fallback }));
        // A chat closed under a long handoff has nowhere to say it; the handoff itself still stands.
        try {
          const text = handoffWhere(target.displayName);
          if (automatic) chat.fallbackNotice(offerId(automatic.stop), text, undefined, moved.chatId);
          else chat.note(text, { chatId: moved.chatId });
        } catch {
          /* the source chat is gone */
        }
      };
      /** Let the new chat's agent read this one (handoff_read), by the new chat's session once it has one. */
      const grant = async (moved: Chat): Promise<void> => {
        const nativeId = chat.nativeId;
        if (!nativeId) return;
        if (lineage) fallbackLineage.set(moved, lineage);
        await grants.add({ key: moved.sessionId ?? `chat:${moved.chatId}`, sourceHarness: chat.adapter.id, sourceNativeId: nativeId, cwd: chat.workspace.path, from: chat.adapter.displayName, at: Date.now(), ...(lineage ? { fallback: lineage } : {}) });
      };
      let live: LiveChat | null = null;
      if (chosen === "copy" && !asRecord) {
        try {
          live = await target.seedChat({ cwd: chat.workspace.path, seed, suggest: manager.suggestions?.() === true });
        } catch (error) {
          if (!isHandoffUnsupported(error)) throw new ChatError(502, "handoff_failed", `${target.displayName} could not take this session: ${errorMessage(error)}`);
          // Declared supportsHandoff, but this running server lacks import (an older OpenCode):
          // fall through to the numbered prompt record, with the whole seed that record path keeps.
          asRecord = true;
          seed = wholeSeed(snap.items, seedOpts);
        }
      }
      if (chosen === "summary" || asRecord) {
        // The record goes as the new chat's first prompt, framed as context: compacted, or every turn as it is.
        const brief = asRecord ? recordPrompt(seed, { from: chat.adapter.displayName, project: chat.workspace.name, draft }) : briefPrompt(seed, { from: chat.adapter.displayName, project: chat.workspace.name, draft });
        // Checked before a chat is made: the record has already given way, so only the draft itself is too long.
        if (brief.text.length > MAX_MESSAGE_CHARS) throw tooLong();
        // A model writes the summary only when asked to (never for a chain step), after the source has stopped, so
        // the record is whole and nothing else works the tree meanwhile. Whatever goes wrong, the summary from code goes.
        let text = brief.text;
        let images = brief.images;
        let written: WriterChoice | undefined;
        let claim: (() => void) | undefined;
        let fallback: string | null = null;
        if (writer !== undefined) {
          const outcome = await writeSummary(chat, target, snap, { seed, draft, through, model, writer, running });
          // A Stop is not a failure to fall back from: no summary goes, and no chat is made. It counts whatever the
          // writer made of it: a Stop that came while the writer was already cleaning up (closing a real child can
          // take a second) found a finished briefing or a fallback, and still means "do not make a chat". A finished
          // briefing stays held, so a later retry may use it.
          if (running.stop.signal.aborted || (!outcome.ok && outcome.stopped)) throw new ChatError(409, "handoff_stopped", "The handoff was stopped; no new chat was made");
          if (outcome.ok) {
            text = outcome.text;
            images = [];
            written = outcome.writer;
            claim = outcome.claim;
          } else fallback = outcome.reason;
        }
        // Past this line a Stop is too late: the new chat is being made, and it is kept.
        running.cancellable = false;
        let moved: Chat;
        try {
          moved = await manager.create(target, chat.workspace, undefined, asBot);
        } catch (error) {
          throw new ChatError(502, "handoff_failed", `${target.displayName} could not take this session: ${errorMessage(error)}`);
        }
        // The briefing has a chat now: a retry is a new handoff, not this one again.
        claim?.();
        await choose(moved);
        const done: HandoffDone = asRecord ? "copied" : written ? "written" : "summary";
        announce(moved, { how: done, turns, ...(written ? { writer: written } : {}), fallback });
        if (lineage) await grant(moved);
        // The pictures ride along; a harness that refuses them still gets the record, without them.
        const sent = await moved.send(text, "normal", images, { origin: "agent" }).then(
          () => true,
          () => false,
        );
        if (!sent && images.length > 0) await moved.send(text, "normal", [], { origin: "agent" }).catch(() => undefined);
        else if (!sent && automatic) moved.notice("error", "The fallback could not start. Send a message to continue.");
        // After the send: some harnesses only have a session to name once the first prompt is in.
        if (seed.title && target.capabilities.supportsRename) await moved.rename(seed.title).catch(() => undefined);
        void grant(moved);
        return { moved, how: done, turns, ...(written ? { writer: written } : {}), fallback };
      }
      if (!live) throw new ChatError(502, "handoff_failed", `${target.displayName} could not take this session`);
      const moved = await manager.seedOpen(target, chat.workspace, live, asBot);
      await choose(moved);
      if (lineage) await grant(moved);
      else void grant(moved);
      announce(moved, { how: "copied", turns, fallback: null });
      // The draft is the target's first real turn: sent, not just recorded.
      // A rejected send leaves its notice in the new chat, which still opens.
      if (draft) await moved.send(draft, "normal", [], automatic ? { origin: "agent" } : {}).catch(() => {
        if (automatic) moved.notice("error", "The fallback could not start. Send a message to continue.");
      });
      return { moved, how: "copied", turns, fallback: null };
    } finally {
      handingOff.delete(chat.chatId);
      release();
    }
  };
  const currentLimit = (chat: Chat) => {
    const { items, status } = chat.snapshot();
    return limitStop(items, status, null, chat.adapter.displayName);
  };
  const resetTime = (stop: LimitStop): number | null => {
    const now = Date.now();
    return stop.resetsAt !== null && stop.resetsAt > now && stop.resetsAt <= now + 24 * 86_400_000 ? stop.resetsAt : null;
  };
  const waitForReset = (chat: Chat, stop: LimitStop): boolean => {
    const at = resetTime(stop);
    if (at === null) return false;
    chat.scheduleContinue(at);
    return true;
  };
  const moveAfterLimit = async (chat: Chat, offer: Offer): Promise<string> => {
    if (chat.fallbackInProgress || handingOff.has(chat.chatId) || currentLimit(chat)?.id !== offer.stop.id) {
      throw new ChatError(409, "fallback_expired", "This fallback is no longer available");
    }
    chat.fallbackInProgress = true;
    try {
      const { moved } = await handoffChat(chat, offer.entry.harness, {
        how: offer.how, whole: true, prompt: FALLBACK_PROMPT,
        ...(offer.entry.model ? { model: offer.entry.model } : {}),
        automatic: { lineage: offer.lineage, stop: offer.stop, thinking: offer.entry.thinking },
      });
      chat.scheduleContinue(null);
      return moved.chatId;
    } finally {
      chat.fallbackInProgress = false;
    }
  };

  const handledLimits = new WeakMap<Chat, string>();
  const recoverLimitStop = async (chat: Chat): Promise<void> => {
    const settings = fallbackSettings;
    if (settings.chain.length === 0 || !inboxEligible(chat) || !chat.nativeId || chat.chainLength || handingOff.has(chat.chatId)) return;
    const snapshot = chat.snapshot();
    if (snapshot.pending.length || snapshot.queue.followUp.length || snapshot.continueAt !== null) return;
    const detected = currentLimit(chat);
    if (!detected || handledLimits.get(chat) === detected.id) return;
    handledLimits.set(chat, detected.id);
    const stop = detected.resetsAt === null
      ? limitStop(snapshot.items, snapshot.status, await limits.get(), chat.adapter.displayName) ?? detected
      : detected;
    const grants = await handoffGrants;
    const current = fallbackDestination(chat.harnessId, snapshot.config.model);
    const lineage = fallbackLineage.get(chat) ?? grants.forChat(chat)?.fallback;
    let offer: Offer | undefined;
    if (settings.on_limit !== "wait") {
      for (const entry of fallbackChoices(settings, current, lineage)) {
        const target = registry.get(entry.harness);
        if (!target || (entry.model && !target.capabilities.supportsModelSelection) ||
          (entry.thinking && !target.capabilities.supportsThinkingLevel) || !await registry.available(target.id)) continue;
        offer = { entry, stop, how: settings.how, target: entry.model ? `${target.displayName} · ${entry.model}` : target.displayName, lineage: fallbackHop(current, entry, lineage) };
        break;
      }
    }
    // A prompt from another tab, a manual timer or a handoff takes precedence while discovery is pending.
    if (currentLimit(chat)?.id !== stop.id || chat.continueAt !== null || handingOff.has(chat.chatId)) return;
    if (!offer) {
      if (settings.on_limit !== "ask") waitForReset(chat, stop);
    } else if (settings.on_limit === "ask") {
      offers.set(chat, offer);
      chat.fallbackNotice(offerId(stop), "Usage limit reached", { target: offer.target, resetsAt: resetTime(stop) });
    } else {
      try {
        await moveAfterLimit(chat, offer);
      } catch (error) {
        if (currentLimit(chat)?.id !== stop.id) return;
        chat.note(`Fallback could not start: ${errorMessage(error)}`);
        waitForReset(chat, stop);
      }
    }
  };
  manager.onLimitSettled = (chat) => {
    void recoverLimitStop(chat).catch((error: unknown) => log(`fallback failed: ${errorMessage(error)}`));
  };
  app.post("/api/chats/:id/fallback", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    const { id, action } = body(fallbackAnswerSchema, req);
    const offer = offers.get(chat);
    if (!offer || offerId(offer.stop) !== id || chat.fallbackInProgress || currentLimit(chat)?.id !== offer.stop.id) {
      throw new ChatError(409, "fallback_expired", "This fallback is no longer available");
    }
    if (action === "wait") {
      if (!waitForReset(chat, offer.stop)) throw new ChatError(409, "reset_unknown", "The reset time is unknown or has passed");
      offers.delete(chat);
      chat.fallbackNotice(id, "Waiting until the usage limit resets.");
      res.json({ continueAt: chat.continueAt });
      return;
    }
    const chatId = await moveAfterLimit(chat, offer);
    offers.delete(chat);
    res.json({ chatId });
  });

  /**
   * Stop a handoff that asked for a briefing writer: from the moment the request is recorded, even while the source
   * is still stopping, up to the moment the new chat is made. The writer is stopped and closed, no summary is sent,
   * and no new chat is made (the handoff's own request answers 409 `handoff_stopped`). 404 when there is nothing to
   * cancel: nothing is running, a copy or a summary from code has no writer, or the new chat is already being made
   * (an existing new chat is kept).
   */
  app.delete("/api/chats/:id/handoff", requireGrant("chat.write"), (req, res) => {
    const chat = manager.get(req.params.id);
    const running = handingOff.get(chat.chatId);
    if (!running?.cancellable) throw new ChatError(404, "no_handoff_writer", "No handoff writer is waiting to be stopped for this chat");
    running.stop.abort();
    res.status(202).json({ stopping: true });
  });
  app.post("/api/chats/:id/handoff", requireGrant("chat.write"), async (req, res) => {
    const { harness, through, prompt, how, whole, model, writer } = body(handoffSchema, req);
    const done = await handoffChat(manager.get(req.params.id), harness, { ...(through ? { through } : {}), ...(prompt ? { prompt } : {}), ...(how ? { how } : {}), ...(whole ? { whole } : {}), ...(model ? { model } : {}), ...(writer ? { writer } : {}) });
    const result: HandoffResult = { chatId: done.moved.chatId, snapshot: done.moved.snapshot(), how: done.how, turns: done.turns, ...(done.writer ? { writer: done.writer } : {}), fallback: done.fallback };
    // A retry with this request's key gets these fields and the chat's snapshot as it is then, not a copy of this one.
    res.locals.idempotencyKeep = { kind: "handoff", chatId: result.chatId, how: result.how, turns: result.turns, fallback: result.fallback, ...(result.writer ? { writer: result.writer } : {}) };
    res.status(201).json(result);
  });


  /**
   * Free context rotation: a fresh session in the same harness, seeded from this
   * chat's own transcript (the newest turns verbatim, one line per older one).
   * The seed is a file the harness writes, so nothing is summed by a model, nothing
   * is paid for, and this chat's session file is only read.
   */
  app.post("/api/chats/:id/rotate", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    // Rotation replaces this chat with a fresh ordinary one, which would take the side chat's file
    // checkpoints and its place in the lists: a side chat is compacted instead, in place (S4).
    if (chat.side) throw new ChatError(409, "side_chat_action", "Not available in a side chat.");
    if (!chat.adapter.capabilities.supportsHandoff) {
      throw new ChatError(400, "unsupported", `${chat.adapter.displayName} cannot start a session from a transcript: compact instead`);
    }
    if (chat.status !== "idle" && chat.status !== "error") throw new ChatError(409, "busy", "Wait until the agent is idle");
    if (!chat.nativeId) throw new ChatError(409, "not_started", "This chat has no session to carry over yet");
    const snap = chat.snapshot();
    const seed = toSeed([...(await chat.earlier()), ...snap.items], { title: snap.title, todos: snap.todos });
    if (isEmptySeed(seed)) throw new ChatError(400, "empty_seed", "There is nothing to carry over yet");
    let live;
    try {
      live = await chat.adapter.seedChat({ cwd: chat.workspace.path, seed, suggest: manager.suggestions?.() === true });
    } catch (error) {
      throw new ChatError(502, "rotate_failed", `${chat.adapter.displayName} could not start a session from this transcript: ${errorMessage(error)}`);
    }
    const fresh = await manager.seedOpen(chat.adapter, chat.workspace, live, chat.bot ? { bot: chat.bot } : undefined);
    // The fresh chat carries on as the same model and thinking level where the harness takes both.
    const config: { model?: string; thinkingLevel?: string } = {};
    if (chat.adapter.capabilities.supportsModelSelection && snap.config.model) config.model = snap.config.model;
    if (chat.adapter.capabilities.supportsThinkingLevel && snap.config.thinkingLevel) config.thinkingLevel = snap.config.thinkingLevel;
    if (Object.keys(config).length > 0) await fresh.setConfig(config).catch(() => undefined);
    if (chat.keptMode !== null) await fresh.pickConfig({ permissionMode: chat.keptMode }).catch(() => undefined);
    res.status(201).json({ snapshot: fresh.snapshot() } satisfies RotateResult);
  });

  /**
   * A second opinion on one turn: the turn and a question go to another harness as
   * the first prompt of an ordinary chat in this project. Nothing is written into
   * either session file by awui: the other agent's reply is that chat's own
   * transcript, and the cards in this transcript are records in the state folder.
   */
  app.post("/api/chats/:id/second-opinion", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    const { turn, harness, ask } = body(secondOpinionSchema, req);
    const target = await availableAdapter(harness);
    if (target.id === chat.adapter.id) throw new ChatError(400, "same_harness", "Pick another harness for a second opinion");
    const turns = chat.userTurns();
    if (turn > turns.length) throw new ChatError(400, "no_turn", `This chat has ${turns.length} turn${turns.length === 1 ? "" : "s"}`);
    const snap = chat.snapshot();
    const seed = toSeed(snap.items, { throughTurns: turn });
    const picked = seed.turns[seed.turns.length - 1];
    if (!picked) throw new ChatError(400, "no_turn", "That turn has nothing to send");
    const brief = turnBrief(picked, { from: chat.adapter.displayName, project: chat.workspace.name, ask: ask?.trim() ? ask.trim() : null });
    if (brief.length > MAX_MESSAGE_CHARS) throw new ChatError(413, "prompt_too_long", "That turn is too long to send");
    const moved = await manager.create(target, chat.workspace);
    try {
      await moved.send(brief, "normal");
    } catch (error) {
      await moved.dispose("the second opinion could not start").catch(() => undefined);
      throw new ChatError(502, "opinion_failed", `${target.displayName} could not take this turn: ${errorMessage(error)}`);
    }
    if (target.capabilities.supportsRename) await moved.rename(`Second opinion from ${chat.adapter.displayName}`).catch(() => undefined);
    const opinion = await secondOpinions.add(chat.chatId, { turn, from: chat.adapter.id, to: target.id, chatId: moved.chatId, ask: ask?.trim() ?? "" });
    res.status(201).json({ opinion, snapshot: moved.snapshot() } satisfies SecondOpinionResult);
  });

  /** A chat's second opinions, newest first, each with what the other agent has said so far. */
  app.get("/api/chats/:id/second-opinion", requireGrant("chat.read"), (req, res) => {
    const opinions = secondOpinions.list(req.params.id).map((opinion) => {
      const target = manager.peek(opinion.chatId);
      const answer = target ? reportExcerpt(target.snapshot().items) : null;
      return secondOpinions.setReport(req.params.id, opinion.id, answer) ?? opinion;
    });
    res.json({ opinions });
  });

  /**
   * Start a side chat for one question, in the parent's own harness unless the person picked
   * another: a native fork of a settled parent (same harness only), a portable seed where the
   * adapter can write one, or a bounded first prompt. Each attempt falls through to the next mode
   * in the same adapter, never to another harness: one that cannot answer is an error the person
   * can act on. The record is taken before the chat opens, so a crash cannot leave a child that
   * looks ordinary.
   */
  const startSideChat = async (chat: Chat, input: { question: string; turn?: number; harnessId?: string; model?: string; thinkingLevel?: string; images?: ImageAttachment[]; attachments?: Array<{ id: string }> }): Promise<{ started: Chat; record: SideChatRecord }> => {
    // Refused before anything is created: a bad picture or a paste that is gone asks nothing.
    checkImages(input.images ?? []);
    const question = [...(await pasteLines(chat.chatId, input.attachments ?? [])), input.question].join("\n\n");
    const turns = chat.userTurns();
    if (turns.length === 0) throw new ChatError(400, "no_turn", "Send a message first.");
    if (input.turn !== undefined && input.turn > turns.length) throw new ChatError(400, "no_turn", `This chat has ${turns.length} turn${turns.length === 1 ? "" : "s"}`);
    // The parent link is its native session, which outlives this chat's random id; a stored turn
    // proves one exists, but a first turn still being saved does not.
    const parentSessionId = chat.sessionId;
    if (!parentSessionId) throw new ChatError(409, "parent_not_saved", "Try again when the parent session is ready.");
    const limit = sideChats.limitProblem(parentSessionId);
    if (limit) {
      throw new ChatError(409, "side_limit", limit === "total" ? `This server is at its limit of ${MAX_SIDE_CHATS} side chats in total; discard one first` : `This chat is at its limit of ${MAX_SIDE_CHATS_PER_PARENT} side chats; discard one first`);
    }
    const foreign = input.harnessId !== undefined && input.harnessId !== chat.adapter.id;
    const adapter = foreign ? await availableAdapter(input.harnessId as string) : chat.adapter;
    const workspace = chat.workspace;
    const problem = foreign ? adapter.workspaceProblem(workspace.path) : null;
    if (problem) throw new ChatError(422, "workspace_unsupported", problem);
    if (input.model !== undefined && !adapter.capabilities.supportsModelSelection) throw new ChatError(400, "unsupported", `${adapter.displayName} does not let a model be chosen`);
    if (input.thinkingLevel !== undefined && !adapter.capabilities.supportsThinkingLevel) throw new ChatError(400, "unsupported", `${adapter.displayName} has no thinking levels`);
    const snap = chat.snapshot();
    const busy = chat.status !== "idle" && chat.status !== "error";
    // Ask about this turn reads exactly that turn: no later turn, and no snapshot of a run in progress.
    const cut = input.turn !== undefined ? sideCutThrough(snap.items, input.turn) : sideCut(snap.items, { busy, runStartedAt: chat.runStartedAt });
    if (cut.throughTurn === 0) throw new ChatError(400, "no_turn", "That turn has nothing to ask about");
    // A record read in this harness says "continued from another harness" only when it was.
    const seed = toSeed(snap.items.slice(0, cut.itemCount), { sameHarness: !foreign });
    // One snapshot of the run in progress, taken once: the side chat is never subscribed to the parent.
    const digest = input.turn === undefined && busy ? sideDigest(snap.items, cut, { from: chat.adapter.displayName }) : null;
    // Read-only is true only where this harness can enforce it; elsewhere the badge says prompt-only.
    const readOnly = adapter.capabilities.supportsReadOnlyOpen === true;
    const title = sideTitle(input.question);
    const now = Date.now();
    const base = {
      id: randomUUID(),
      parentSessionId,
      parentWorkspaceId: workspace.id,
      harnessId: adapter.id,
      workspaceId: workspace.id,
      title,
      anchorTurn: input.turn ?? null,
      throughTurn: cut.throughTurn,
      inheritedTurns: 0,
      readOnly,
      toolActivity: false,
      lastStatus: "running" as const,
      interrupted: false,
      createdAt: now,
      updatedAt: now,
      lastOpenedAt: now,
    };
    const attachmentOf = (record: SideChatRecord): SideAttachment => sideChats.attachment(record, chat.chatId);
    // A side chat is a continuation of the same bot's work: copy the tag, first-wins in the marks store.
    const parentBot = chat.bot ?? await manager.botForSession?.(parentSessionId);
    /**
     * What a fresh chat needs to answer as the parent would: its model, thinking level, and
     * primary agent where this harness takes them. Never a permission mode (S8): a side chat
     * starts in the harness's own default, and the mode it reports is shown where it is labelled.
     * Another harness knows none of the parent's names, and a picked model brings its own level.
     */
    const copySettings = async (fresh: Chat): Promise<void> => {
      if (foreign) return;
      const caps = adapter.capabilities;
      const patch: ConfigPatch = {};
      if (caps.supportsModelSelection && snap.config.model && input.model === undefined) patch.model = snap.config.model;
      if (caps.supportsThinkingLevel && snap.config.thinkingLevel && input.model === undefined && input.thinkingLevel === undefined) patch.thinkingLevel = snap.config.thinkingLevel;
      if (caps.supportsAgentSelection && snap.config.agent) patch.agent = snap.config.agent;
      if (Object.keys(patch).length > 0) await fresh.setConfig(patch).catch(() => undefined);
    };
    /** The person's own pick, before the question is sent: a refusal is theirs to see, never an answer from another model. */
    const applyPick = async (fresh: Chat): Promise<void> => {
      try {
        // One at a time: a level belongs to the model it is set on.
        if (input.model !== undefined) await fresh.setConfig({ model: input.model });
        if (input.thinkingLevel !== undefined) await fresh.setConfig({ thinkingLevel: input.thinkingLevel });
      } catch (error) {
        await fresh.dispose("The side chat's settings were refused").catch(() => undefined);
        throw new ChatError(422, "side_config_rejected", `${adapter.displayName} refused that choice: ${errorMessage(error)}`);
      }
    };
    /** Send the question with its pictures, kept as the side chat's own files and shown to a model that sees. */
    const ask = async (fresh: Chat, text: string): Promise<void> => {
      // What it opened on, before its own first prompt: a seed keeps only some of the parent's turns, so only the chat can count them.
      if (fresh.side) {
        fresh.side.inheritedTurns = fresh.userTurns().length;
        await sideChats.update(fresh.side.id, { inheritedTurns: fresh.side.inheritedTurns });
      }
      const { models, model } = fresh.snapshot().config;
      const prepared = await prepareImages(fresh.chatId, text, input.images ?? [], models, model).catch(async (error: unknown) => {
        await fresh.dispose("The side question's pictures could not be saved").catch(() => undefined);
        throw error;
      });
      await fresh.send(prepared.text, "normal", prepared.images).catch(() => undefined);
    };
    // fork → seed → brief, each skipped when it cannot carry what the parent has (S9).
    const modes: SideChatContextMode[] = [
      ...(!foreign && adapter.capabilities.supportsFork && chat.nativeId !== null && !busy ? (["fork"] as const) : []),
      ...(adapter.capabilities.supportsHandoff && !isEmptySeed(seed) ? (["seed"] as const) : []),
      "brief",
    ];
    let failure: unknown = null;
    for (const contextMode of modes) {
      const record: SideChatRecord = { ...base, sessionId: "", contextMode };
      try {
        if (contextMode === "fork") {
          const forked = await adapter.forkSession({ cwd: workspace.path, nativeId: chat.nativeId as string, throughTurns: cut.throughTurn });
          // The native session exists before the chat does: record it now, so ownership is durable (S3).
          record.sessionId = `${adapter.id}:${forked.nativeId}`;
          await sideChats.add(record);
          // A fork keeps its native configuration; read-only is re-applied exactly as on any resume.
          const started = await manager.resume(adapter, workspace, forked.nativeId, undefined, { side: attachmentOf(record), ...(parentBot ? { bot: parentBot } : {}) });
          await applyPick(started);
          if (started.adapter.capabilities.supportsRename) await started.rename(title).catch(() => undefined);
          await ask(started, question);
          return { started, record };
        }
        await sideChats.add(record);
        if (contextMode === "seed") {
          const live = await adapter.seedChat({ cwd: workspace.path, seed, ...(readOnly ? { readOnly: true } : {}) });
          const started = await manager.seedOpen(adapter, workspace, live, { side: attachmentOf(record), ...(parentBot ? { bot: parentBot } : {}) });
          await copySettings(started);
          await applyPick(started);
          if (started.adapter.capabilities.supportsRename) await started.rename(title).catch(() => undefined);
          // The seed carries the settled turns; the question comes with the run in progress when there is one.
          await ask(started, digest ? `${digest}\n\n${question}` : question);
          return { started, record };
        }
        const started = await manager.create(adapter, workspace, undefined, { side: attachmentOf(record), readOnly, ...(parentBot ? { bot: parentBot } : {}) });
        await copySettings(started);
        await applyPick(started);
        if (started.adapter.capabilities.supportsRename) await started.rename(title).catch(() => undefined);
        await ask(started, sideBriefPrompt(seed, { from: chat.adapter.displayName, project: workspace.name, question, digest }));
        return { started, record };
      } catch (error) {
        // A session this attempt made is hidden by discarding its record; a failed fork made none.
        failure = error;
        await sideChats.discard(record.id).catch(() => undefined);
        // Another way of carrying the context would meet the same refusal.
        if (error instanceof ChatError && error.code === "side_config_rejected") throw error;
      }
    }
    throw new ChatError(502, "side_start_failed", `${adapter.displayName} could not start a side chat: ${errorMessage(failure)}`);
  };

  /** Open one stored side chat: attach to its live chat, or resume its native session with its attachment. */
  const openSideChat = async (record: SideChatRecord): Promise<Chat> => {
    const live = liveSideChat(record.id);
    if (live) {
      await sideChats.opened(record.id).catch(() => undefined);
      return live;
    }
    const adapter = await availableAdapter(record.harnessId);
    const prefix = `${record.harnessId}:`;
    if (!record.sessionId.startsWith(prefix)) throw new ChatError(409, "side_not_found", "That side chat has no saved session to open");
    if (record.readOnly && !adapter.capabilities.supportsReadOnlyOpen) {
      throw new ChatError(409, "side_read_only_unavailable", `${adapter.displayName} can no longer open a session read-only, so this side chat cannot be reopened safely`);
    }
    const ws = await workspaces.get(record.workspaceId);
    const started = await manager.resume(adapter, ws, record.sessionId.slice(prefix.length), undefined, { side: sideChats.attachment(record, liveParent(record.parentSessionId)?.chatId ?? null) });
    await sideChats.opened(record.id).catch(() => undefined);
    announceSideChats(record.parentSessionId);
    return started;
  };

  /**
   * A side chat: a question asked beside this chat, in a chat of its own so the main one is never
   * touched. Three bodies: a question (a new chat, optionally about one turn, with images and
   * pastes, and in a harness, model and level the person picked), a side id (open
   * that one), or nothing (open the latest). Every other combination is refused. The child is
   * hidden from every session list, given none of awui's tools, and linked to this chat by the
   * native session that outlives its chat id.
   */
  app.post("/api/chats/:id/side", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    // A side chat cannot start another: it is a question asked beside a chat, not a tree.
    if (chat.side) throw new ChatError(409, "side_nested", "Side chats cannot start inside a side chat.");
    const input = body(sideThreadSchema, req);
    if (input.question === undefined) {
      if (input.turn !== undefined) throw new ChatError(400, "bad_side_body", "A turn needs a question: ask one, or name the side chat to open");
      if (input.harnessId !== undefined || input.model !== undefined || input.thinkingLevel !== undefined) throw new ChatError(400, "bad_side_body", "A harness, model or level goes with a new question");
      if (input.images !== undefined || input.attachments !== undefined) throw new ChatError(400, "bad_side_body", "An attachment goes with a new question");
      if (!chat.sessionId) throw new ChatError(409, "parent_not_saved", "Try again when the parent session is ready.");
      const named = input.sideId !== undefined ? sideChats.get(input.sideId) : sideChats.of(chat.sessionId)[0];
      const record = named && named.parentSessionId === chat.sessionId ? named : undefined;
      if (!record) throw new ChatError(404, input.sideId !== undefined ? "side_not_found" : "no_side_thread", input.sideId !== undefined ? "That side chat is not one of this chat's" : "No side chat yet. Ask one with /btw <question>.");
      const started = await openSideChat(record);
      res.status(200).json({ snapshot: started.snapshot(), readOnly: record.readOnly, side: sideChats.summary(record, started.chatId), reused: true } satisfies SideThreadResult);
      return;
    }
    if (input.sideId !== undefined) throw new ChatError(400, "bad_side_body", "Ask a question, or open a side chat by its id, not both");
    const { started, record } = await startSideChat(chat, {
      question: input.question,
      ...(input.turn !== undefined ? { turn: input.turn } : {}),
      ...(input.harnessId !== undefined ? { harnessId: input.harnessId } : {}),
      ...(input.model !== undefined ? { model: input.model } : {}),
      ...(input.thinkingLevel !== undefined ? { thinkingLevel: input.thinkingLevel } : {}),
      ...(input.images !== undefined ? { images: input.images } : {}),
      ...(input.attachments !== undefined ? { attachments: input.attachments } : {}),
    });
    await sideChats.opened(record.id).catch(() => undefined);
    announceSideChats(record.parentSessionId);
    res.status(201).json({ snapshot: started.snapshot(), readOnly: record.readOnly, side: sideChats.summary(record, started.chatId), reused: false } satisfies SideThreadResult);
  });

  /** Discard one record: close its writer, hide its native session, and tell the parent's viewers. */
  const discardSideRecord = async (record: SideChatRecord): Promise<void> => {
    const live = liveSideChat(record.id);
    if (live) await live.dispose("Side chat discarded");
    await sideChats.discard(record.id);
    announceSideChats(record.parentSessionId);
  };

  /**
   * This chat's side chats, newest use first, as the right rail lists them. Never resumes one to
   * build the list: a row is stored metadata, and a live chat's id only when it is open here.
   */
  app.get("/api/chats/:id/side", requireGrant("chat.read"), (req, res) => {
    const chat = manager.get(req.params.id);
    res.json({ sideChats: chat.side || !chat.sessionId ? [] : sideSummaries(chat.sessionId) } satisfies SideChatList);
  });

  /**
   * Discard one side chat: close its live writer, hide its native session for good (it can never
   * return as an ordinary chat), and release the worktree guard it may have held. The native
   * transcript stays with its harness: adapters share no delete.
   */
  app.delete("/api/chats/:id/side/:sideId", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    if (chat.side) throw new ChatError(409, "side_chat_action", "Not available in a side chat.");
    const record = sideChats.get(req.params.sideId);
    if (!record || !chat.sessionId || record.parentSessionId !== chat.sessionId) throw new ChatError(404, "side_not_found", "That side chat is not one of this chat's");
    await discardSideRecord(record);
    res.json({ discarded: true } satisfies SideDiscardResult);
  });

  /**
   * A side chat discarding itself: the pane or tab that shows it knows its own chat id, never its
   * parent's, so it names itself and the record supplies the parent to tell.
   */
  app.delete("/api/chats/:id/side", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    const record = chat.side ? sideChats.get(chat.side.id) : undefined;
    if (!record) throw new ChatError(400, "not_a_side_chat", "This chat is not a side chat; discard one from the chat it belongs to");
    await discardSideRecord(record);
    res.json({ discarded: true } satisfies SideDiscardResult);
  });
  // The chain: what a chat runs after its run settles, kept here so it goes on with no browser open.
  manager.onChainHandoff = async (chat, step, rest) => {
    const { moved } = await handoffChat(chat, step.harness, step.prompt ? { prompt: step.prompt } : {});
    if (rest.length > 0) moved.setChain(rest, true);
  };
  app.put("/api/chats/:id/chain", requireGrant("chat.write"), async (req, res) => {
    const { steps, resume } = body(chainSchema, req);
    const chat = manager.get(req.params.id);
    // A chain is follow-up work and handoffs for a chat of the user's own: not for a side question (S4).
    if (chat.side) throw new ChatError(409, "side_chat_action", "Not available in a side chat.");
    for (const step of steps) {
      if (step.kind !== "handoff") continue;
      await availableAdapter(step.harness);
      if (step.harness === chat.adapter.id) throw new ChatError(400, "same_harness", "A handoff goes to another harness");
    }
    chat.setChain(
      steps.map((s) => ({ ...s, id: randomUUID() })),
      resume ?? false,
    );
    const snap = chat.snapshot();
    res.json({ chain: snap.chain, paused: snap.chainPaused });
  });

  // A `form` request's own HTML, framed with an opaque origin: the person
  // fills it in, and the answer route below carries the controls' data back.
  app.get("/api/chats/:id/requests/:requestId/form", requireGrant("chat.read"), async (req, res) => {
    const chat = manager.get(req.params.id);
    const html = chat.pendingForm(req.params.requestId);
    if (!html) throw new ChatError(404, "form_gone", "That form is no longer waiting for an answer");
    sendInteractionFormDocument(res, html);
  });

  app.post("/api/chats/:id/requests/:requestId", requireGrant("chat.approve"), freeTextCardGrant, async (req, res) => {
    const chat = manager.get(req.params.id);
    const { answer, denialReason } = body(answerSchema, req);
    const outcome = chat.answer(req.params.requestId, answer, denialReason);
    res.json({ outcome });
  });

  app.post("/api/chats/:id/dispose", requireGrant("chat.write"), async (req, res) => {
    const chat = manager.get(req.params.id);
    await chat.dispose("Closed by user");
    res.json({ disposed: true });
  });

  // ---- Memory book (server/book/) ----
  // The book is a shared store outside the state folder; every route needs a session
  // (chat.read for reads, chat.write for edits). Memory is off by default: the status
  // route says so and every other route refuses with 409 memory_off until enabled.
  app.get("/api/memory/status", requireGrant("chat.read"), (_req, res) => {
    res.json(book.status());
  });
  // The page knows its chat or workspace by id; the book's name for that project comes from the folder's git remote.
  app.get("/api/memory/project", requireGrant("chat.read"), async (req, res) => {
    const { chatId, workspaceId } = memoryProjectQuerySchema.parse(req.query);
    const cwd = chatId ? manager.get(chatId).workspace.path : (await workspaces.get(workspaceId ?? "")).path;
    res.json({ project: book.projectFor(cwd) });
  });
  app.get("/api/memory", requireGrant("chat.read"), (req, res) => {
    const q = (key: string): string | undefined => (typeof req.query[key] === "string" ? (req.query[key] as string) : undefined);
    const input = memoryQuerySchema.parse({ project: q("project"), scope: q("scope"), query: q("query") });
    res.json(book.list({ ...(input.project !== undefined ? { project: input.project } : {}), ...(input.scope !== undefined ? { scope: input.scope } : {}), ...(input.query !== undefined ? { query: input.query } : {}) }));
  });
  app.get("/api/memory/chapter", requireGrant("chat.read"), (req, res) => {
    const { rel } = memoryChapterQuerySchema.parse({ rel: typeof req.query.rel === "string" ? req.query.rel : undefined });
    res.json(book.chapter(rel));
  });
  app.post("/api/memory/notes", requireGrant("chat.write"), express.json({ limit: "32kb" }), (req, res) => {
    const input = body(memoryNoteSchema, req);
    res.json(book.note(input));
  });
  app.post("/api/memory/appendix", requireGrant("chat.write"), express.json({ limit: "32kb" }), (req, res) => {
    const input = body(memoryAppendixBodySchema, req);
    res.json(book.saveAppendix({ ...input, title: input.title ?? "" }));
  });
  app.delete("/api/memory/appendix", requireGrant("chat.write"), express.json({ limit: "32kb" }), (req, res) => {
    const { rel } = body(memoryAppendixDeleteSchema, req);
    res.json(book.deleteAppendix(rel));
  });
  app.get("/api/memory/changes", requireGrant("chat.read"), (_req, res) => {
    res.json(book.changes());
  });
  app.post("/api/memory/changes/:id/undo", requireGrant("chat.write"), (req, res) => {
    res.json(book.undo(req.params.id));
  });

  app.use("/api", (_req, res) => {
    res.status(404).json({ error: "Not found", code: "not_found" });
  });

  // The app shell is the one page that boots: it carries the theme its first frame paints (static-web.ts), so a
  // stored dark scheme never shows a white frame while the script is starting. It is never cached.
  const appShell = async (req: Request, res: Response, html: string): Promise<void> => {
    res.setHeader("Cache-Control", "no-store");
    res.type("html").send(signedIn(req, res) ? bootHtml(html, await bootThemes()) : html);
  };

  const embedded = embeddedWeb();
  if (embedded) {
    // The binary carries the web bundle: serve it from memory, same caching rules as on disk.
    const shellFile = embedded.get("/index.html");
    if (shellFile && typeof shellFile.text === "string") {
      const html = shellFile.text;
      app.get(["/", "/index.html", "/page-guest/:token"], (req, res) => appShell(req, res, html));
    }
    app.get(/^\/(?!api\/).*/, embeddedHandler(embedded));
  } else if (deps.webDir && existsSync(path.join(deps.webDir, "index.html"))) {
    const webDir = deps.webDir;
    const indexFile = path.join(webDir, "index.html");
    // The two names the shell answers to, before the folder's own files: express.static would send it unwritten.
    // A deep link past them is a guest's own document, which names no theme either way.
    app.get(["/", "/index.html", "/page-guest/:token"], async (req, res) => {
      const html = await fsp.readFile(indexFile, "utf8").catch(() => null);
      if (html === null) {
        res.status(404).end();
        return;
      }
      await appShell(req, res, html);
    });
    app.use(compressedStatic(webDir));
    app.use(express.static(webDir, { index: "index.html", maxAge: "1h", setHeaders: (res, filePath) => setStaticHeaders(res, filePath, webDir) }));
    app.get(/^\/(?!api\/).*/, (_req, res) => {
      res.setHeader("Cache-Control", "no-store");
      res.sendFile(indexFile);
    });
  }

  app.use((error: unknown, _req: Request, res: Response, next: NextFunction) => {
    if (res.headersSent) return next(error);
    if (error instanceof ChatError) {
      res.status(error.status).json({ error: error.message, code: error.code, ...(error.details ? { details: error.details } : {}) });
      return;
    }
    if (error instanceof ZodError) {
      res.status(400).json({ error: error.issues[0]?.message ?? "Invalid request", code: "invalid_request" });
      return;
    }
    const status = (error as { status?: number; type?: string }).status;
    if (status === 413 || status === 400) {
      res.status(status).json({ error: status === 413 ? "Request too large" : "Malformed request", code: "bad_request" });
      return;
    }
    log(`internal error: ${errorMessage(error)}`);
    res.status(500).json({ error: "Internal error", code: "internal" });
  });

  return app;
}

/** The served index.html, whose asset names name the build; null when there is none. */
function readIndexHtml(dir: string): string | null {
  try {
    return readFileSync(path.join(dir, "index.html"), "utf8");
  } catch {
    return null;
  }
}

