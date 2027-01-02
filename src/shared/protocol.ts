// Wire protocol shared by the server and the browser. Nothing in here may
// reference a harness SDK: adapters normalize into these types.
import { z } from "zod";
import type { HandoffDone } from "./handoff.js";
import type { BreakdownRules } from "./breakdown.js";
import { TERMINAL_WRITE_MAX } from "./terminal-limits.js";
import { workerPlanSchema, workerProposalSchema } from "./worker-plan.js";
import { BROWSER_ACTION_TOOL_NAME, RENDER_TOOL_NAME } from "./render-tools.js";
export { HTML_RENDER_MAX_BYTES, HTML_RENDER_MAX_HEIGHT, HTML_RENDER_MAX_TITLE, HTML_RENDER_MIN_HEIGHT } from "./render-tools.js";
export const Plan = workerPlanSchema;
export type Plan = z.infer<typeof workerPlanSchema>;

export type HarnessId = string & { readonly __brand: "HarnessId" };
export const asHarnessId = (id: string): HarnessId => id as HarnessId;

/** A config.yml ACP agent's id: a lowercase slug (user-config.ts checks the file against it), so the same word reads in a URL. */
export const ACP_AGENT_ID = /^[a-z0-9][a-z0-9-]{0,31}$/;

export interface HarnessCapabilities {
  supportsSteer: boolean;
  supportsFollowUp: boolean;
  supportsThinkingLevel: boolean;
  /** The harness can clear a chosen thinking level and return to the model's own default. */
  supportsThinkingDefault?: boolean;
  supportsCompact: boolean;
  supportsExtensions: boolean;
  supportsInteractiveRequests: boolean;
  supportsRename: boolean;
  supportsModelSelection: boolean;
  /** The harness has selectable primary agents (a conversation role), not its delegated worker types or permission modes. */
  supportsAgentSelection?: boolean;
  /** The chat can be branched into a new session at a chosen turn. */
  supportsFork: boolean;
  /** The session file keeps abandoned branches (an edit or a retry leaves the old path behind), which can be listed and continued in a session of their own (Pi, omp). Absent: no. */
  supportsBranches?: boolean;
  /** A portable transcript seed can start a fresh session here. */
  supportsHandoff: boolean;
  /** A past prompt can be replaced in place: the session drops it and what followed, then runs the new one (Hermes). */
  supportsRewind: boolean;
  /** The harness was given awui's render tool, so its calls can publish an HTML page into the chat. */
  supportsHtmlRender: boolean;
  /** Queued steering and follow-up messages can be taken back and replaced (edited, removed) before they run. */
  supportsQueueEdit: boolean;
  /** In-flight steers are visible, and only follow-ups can be edited. */
  readOnlySteering?: boolean;
  /** The harness has permission modes (how much it asks before acting), switchable at any time, mid-run too (Claude Code). */
  supportsPermissionMode: boolean;
  /** A saved session can be resumed in the harness's own CLI from a terminal, by a command the server gives ("Copy resume command"). */
  supportsResumeCommand: boolean;
  /** A backgrounded job outlives the harness process that started it (Claude Code's task files). Without this, a job reloaded from a transcript as still running is reconciled to stopped, because the new process no longer holds it. */
  jobsSurviveRestart: boolean;
  /** Per-session OAuth account pin: a native command, not a global account-router setting. */
  supportsAccountSelection: boolean;
  supportsProjectFolders: boolean;
  /** The harness's chats only make sense on the web UI; terminal clients (atui) omit it from their harness lists. */
  webOnly: boolean;
  /**
   * The harness is a read-only surface by design (awui denies its child the write and exec
   * tools). It never gets the orchestration tools and is never a delegation target: a child
   * handed to it would carry the very tools it exists to deny.
   */
  readOnlyHarness: boolean;
  /**
   * `openChat` honours `readOnly`: the chat is opened with its writing and running tools off (or in the harness's
   * read-only mode). Absent: it cannot, so it is never opened by the server for work no one watches.
   */
  supportsReadOnlyOpen?: boolean;
}

export interface HarnessStatus {
  id: HarnessId;
  displayName: string;
  /** The built-in this harness is a named copy of (config.yml's `harnesses.instances`): clients draw its mark and words. */
  baseId?: HarnessId;
  available: boolean;
  /** Short and comparable, for the menu: 1.0.2, 18.6.1, 2026.9.24. */
  version?: string;
  /** The CLI's full version line (the tooltip), when it says more than `version`. */
  versionDetail?: string;
  /** Why the harness is unavailable or degraded. Never contains paths or secrets. */
  reason?: string;
  warnings: string[];
  capabilities: HarnessCapabilities;
  /** Config-dir overrides reported as set/unset only. */
  overrides: Record<string, "set" | "unset">;
  /** The theme colour token (`link`, `thinking`, …) its dot, badge, spinner, and chip use. */
  accent: string;
  /** False when the person turned it off in Settings → Agents: listed (for Settings and old sessions), never offered for new work. */
  enabled?: false;
  /** The terminal command that logs it in to a provider (`opencode auth login`), when it has one. */
  setupCommand?: string;
  /**
   * The server's versioned URL for a custom ACP agent's uploaded icon (`/api/harness-marks/<id>.png?v=<hash>`),
   * when one is stored. Built-ins draw the web's own `/harness-marks/<id>.png` and never carry one.
   */
  icon?: string;
}

/** Theme colour tokens a harness may take, in the order unclaimed harnesses get them (status hues last). */
export const HARNESS_ACCENTS = ["link", "thinking", "orange", "info", "rare", "brown", "ok"] as const;

export interface WorkspaceInfo {
  id: string;
  path: string;
  name: string;
  /**
   * The project's direnv state: a .envrc in the tree that direnv will not run
   * until allowed (so harness children spawn without it), and its path.
   * Absent means no .envrc or direnv not installed.
   */
  direnv?: { blocked: boolean; rcPath: string | null };
}

export interface DirEntry {
  name: string;
  path: string;
  hidden: boolean;
}

export interface BrowseResult {
  /** null when listing the configured roots themselves. */
  path: string | null;
  parent: string | null;
  entries: DirEntry[];
}

export interface SessionSummary {
  /** Namespaced and opaque, e.g. `pi:<id>`. */
  id: string;
  harnessId: HarnessId;
  title: string;
  updatedAt: string | null;
  messageCount?: number;
  /** Lifetime tokens and cost, when the harness can read them; absent when unknown. */
  usage?: SessionUsage;
  /** Live delegated children right now, so a bot thread can say how many it runs; absent when none or not live. */
  delegatedCount?: number;
  /**
   * What this chat's delegated children spent, every task it started (finished or still running), kept
   * apart from this session's own window so a cheap parent cannot hide expensive children; absent when
   * it started none.
   */
  delegated?: { count: number; usage: SessionUsage | null };
  /** Chat id when this session is already open in this process. */
  liveChatId?: string;
  /** That live chat's status, so lists can show which sessions are working. */
  status?: ChatStatus;
  /** Kept at the top of the list (a mark this server keeps, shared by every device). */
  pinned?: true;
  /** Hidden from the list unless archived sessions are shown. */
  archived?: true;
  /** Done for now: out of the projects until a run starts in it again. */
  settled?: true;
  /** Epoch ms: out of the projects until then (or until it needs you). */
  snoozedUntil?: number;
  /** Not seen yet: a dot on the row until it is opened here (a mark this server keeps). */
  unread?: true;
  /** A person ran a turn in it through this server, so the unified sidebar lists it (a mark this server keeps). */
  inbox?: true;
  /** The server hibernated this chat's harness child: its session id is intact, opening it resumes the same native session. */
  parked?: true;
  /** A live chat waiting on an answer or an approval. */
  asking?: true;
  /** Open in a herdr pane (its harness run there, not by this server), and what herdr says it does. */
  /**
   * How this session began, when it was not a person's: a routine's slot started
   * it, or another agent delegated it. The sidebar's hide toggles and hover cards
   * read it. A routine's is a mark this server keeps; a delegated child's comes
   * from the orchestration records.
   */
  origin?: SessionOrigin;
  /**
   * The bot profile this session belongs to, when a bot started it. A mark this server
   * keeps and no client sets, so it works for any harness; a bot that was deleted leaves
   * the tag in place.
   */
  bot?: string;
  /**
   * For a delegated child with a live chat: whose it is, as its chat carries it (listed or not
   * yet listed on disk). A child whose chat has been reaped has none, so only a delegation
   * with a live chat nests under its parent.
   */
  lineage?: ChatLineage;
  /**
   * The line its own agent set through the orchestration tool surface: where the
   * work stands and what it is waiting on. Absent until an agent writes one.
   */
  agentStatus?: AgentStatusLine;
  herdr?: { paneId: string; status: HerdrStatus };
  /**
   * A handover recorded exactly the resume line: the session is locked against a resume
   * here until it is reclaimed (which one send does). The line is shown in the row and
   * the dialog; the lock itself is the server's.
   */
  handover?: true;
  /** The line the handover held, shown beside the lock (a handover mark only). */
  handoverCommand?: string;
}

/** Who started a session that no person typed into. */
export type SessionOrigin = "routine" | "agent";

/** Where an agent says its own work stands. */
export type AgentStatusState = "working" | "blocked" | "review" | "done";

/** A line its own agent set for a session, which people read without opening the chat. */
export interface AgentStatusLine {
  state: AgentStatusState;
  /** One sentence, spaces collapsed and cut to its cap (the server enforces both). */
  comment: string;
  /** Epoch ms it was set: how stale the line is, on hover. */
  at: number;
}

/** A herdr pane's agent: `done` is idle with a finish nobody has looked at yet. */
export type HerdrStatus = "idle" | "done" | "working" | "blocked" | "unknown";

/** A session together with the project it belongs to. */
export interface ProjectSession extends SessionSummary {
  workspaceId: string;
  /** The model behind the session's latest reply, only when the harness already exposes it. Never a probe from Browse. */
  model?: string | null;
}

/** One isolated workspace managed by awui. */
export interface WorktreeInfo {
  id: string;
  path: string;
  branch: string;
  base: string;
  createdAt: number;
  /** The pull request this checkout tracks (a checkout-pr tree); absent for a task checkout. */
  pr?: number;
}

/**
 * A project's own `awui.yml` as the worktree picker shows it: the version's hash, what
 * it asks for, why it was refused when it was, and whether a person has trusted this
 * exact version. Its `setup` command runs only from an explicit request after that.
 */
export interface ProjectConfigStatus {
  /** Always `awui.yml`: the filename is fixed, so a repository cannot point awui elsewhere. */
  file: string;
  /** The file's sha256, cut short: the version trust is keyed on. */
  hash: string;
  trusted: boolean;
  config: {
    /** The base ref a new worktree starts from unless the person picks another. */
    base?: string;
    /** Project-relative gitignored folders and files symlinked into a new worktree. */
    shared?: string[];
    /** One command the picker can run in a worktree, by hand, once the file is trusted. */
    setup?: string;
    /** Named prompt skills (text only, no code) this file declares; used only when the version is trusted. */
    skills?: Record<string, string>;
  };
  /** Why the file's settings cannot be used (bad YAML, an unknown key, a path that leaves the project). */
  problem?: string;
}

/** What a new managed worktree was seeded with, from the project's checked-in `.worktreeinclude`. */
export interface WorktreeSeedReport {
  /** Gitignored files and small folders copied into the new tree. */
  copied: string[];
  /** Large gitignored folders symlinked into the new tree. */
  linked: string[];
  /** Entries the file listed that were not seeded, each with why. */
  skipped: Array<{ path: string; reason: string }>;
  /** Skipped entries past the report's cap that are not listed. */
  more: number;
}

/** One created worktree together with what was seeded into it (the create response only). */
export type WorktreeCreated = WorktreeInfo & { seeded: WorktreeSeedReport };

/** One layer of a project's PR stack, newest first, as the panel draws it. */
export interface PrStackLayer {
  /** The layer's PR number. */
  pr: number;
  url: string;
  title: string;
  /** GitHub's state: OPEN, MERGED, CLOSED, DRAFT. */
  state: string;
  /** The branch this layer's PR targets (the layer below's head, or the stack's base). */
  baseBranch: string;
  /** The branch this layer's PR comes from. */
  headBranch: string;
  /** The managed checkout tracking this layer, when one exists. */
  worktreeId?: string;
  checks: GitHubCheckView[];
}

/** One reported check of a layer's PR (github.ts's parse, shared with the panel). */
export interface GitHubCheckView {
  name: string;
  state: string;
  link: string | null;
}

/** A project's PR stack, persisted in the state folder per project. */
export interface PrStack {
  id: string;
  workspaceId: string;
  workspaceName: string;
  createdAt: number;
  /** The branch the stack's bottom layer targets (main, typically). */
  base: string;
  /** Newest layer first. */
  layers: PrStackLayer[];
  /** Which layer a merge last merged through to (its PR number), when one ran. */
  mergedThrough?: number;
  mergedAt?: number;
}

/** How a race member stands: its chat's live run, or closed once that chat was closed. */
export type RaceMemberStatus = "running" | "settled" | "failed" | "closed";

/** One file's line counts against a race's fork point, as `git diff --numstat` reads them. */
export interface RaceFile {
  /** Relative to the member's worktree. */
  path: string;
  added: number;
  removed: number;
  /** Git counts no lines for a binary file. */
  binary: boolean;
}

/**
 * One agent's chat in a race: its worktree, its branch, and what it changed. The
 * counts, files, uncommitted work and unmerged commits cost git runs, so only the
 * race's own view carries them; the list keeps to the record and the live chats.
 */
export interface RaceMemberView {
  chatId: string;
  harnessId: string;
  model: string | null;
  /** The effort it was started on; null is the model's own default. */
  thinkingLevel: string | null;
  branch: string;
  /** The worktree's folder name; the project's paths never leave the server. */
  worktree: string;
  startedAt: number;
  status: RaceMemberStatus;
  winner: boolean;
  /** Against the fork point, over its tracked files (committed or not). */
  added?: number;
  removed?: number;
  files?: RaceFile[];
  /** The last answer's opening words (300 characters), when its chat is open. */
  answer?: string | null;
  /** Uncommitted work: cleanup skips it rather than deleting it. */
  dirty?: boolean;
  /** Commits its branch has that the reference branch does not: `git branch -d` would refuse. */
  unmerged?: number;
}

/** One prompt sent to several worktree chats, and where the comparison stands. */
export interface RaceSummary {
  id: string;
  workspaceId: string;
  workspaceName: string;
  prompt: string;
  base: string;
  createdAt: number;
  winnerChatId: string | null;
  /** When a cleanup removed what it could; absent until then. */
  cleanedAt: number | null;
  members: RaceMemberView[];
}

/** Picking a winner: mark it (keep), or also put its changes in the project's working tree (apply). */
export interface RaceWinnerResult {
  race: RaceSummary;
  mode: "keep" | "apply";
  /** Whether the winner's changes are in the project's working tree now. */
  applied: boolean;
  /** What to do next, in words a user can act on. */
  instructions: string;
}

/** What a cleanup did to one member, or why it left it alone. */
export interface RaceCleanupMember {
  chatId: string;
  /** Its worktree is gone. */
  removed: boolean;
  /** Its branch went too. */
  branchRemoved: boolean;
  /**
   * `running`, `uncommitted`, `moved` (its HEAD is no longer on the branch the record names),
   * `unmerged` (its tree has commits the reference lacks, or git cannot count them),
   * `branch_kept`, `worktree_gone`, `worktree_refused`, or `outside_project`.
   */
  reason: string | null;
}

export interface RaceCleanupResult {
  race: RaceSummary;
  results: RaceCleanupMember[];
}

/** One file of a race member's worktree, changed against the fork point. */
export interface RaceFileDiff {
  path: string;
  /** Null when the file has no change against the fork point now. */
  diff: ToolDiff | null;
}

/** A project folder's place in its git repository, for the order of the sidebar's projects. */
export interface Checkout {
  /** Opaque, and the same for every worktree of one repository. */
  repo: string;
  /** The branch checked out; null when HEAD is detached. */
  branch: string | null;
  /** The repository's own working tree, not a linked worktree. */
  primary: boolean;
}

/** The sidebar's list: recent sessions from every project, plus all of the current one's. */
/** A lightweight status change for one native chat. Contains no transcript. */
export interface SessionOverviewEvent {
  type: "session";
  nativeId: string;
  harnessId: string;
  workspaceId: string;
  title: string;
  updatedAt: string | null;
  messageCount?: number;
  liveChatId?: string;
  status?: ChatStatus;
  asking?: true;
  /** The bot profile this session belongs to, when a delta was built from a session that carries one. */
  bot?: string;
  /** A person ran a turn in it here (`SessionMarkState.inbox`), so a live row joins the inbox without a refresh. */
  inbox?: true;
  disposed?: true;
}
/** One session's agent-set status line, and null when the line was cleared or expired. */
export interface AgentStatusOverviewEvent {
  type: "agent-status";
  /** As `SessionSummary.id`: `harnessId:nativeId`. */
  sessionId: string;
  agentStatus: AgentStatusLine | null;
}
/** The overview is metadata only. A snapshot asks the client to reload the full ordinary overview. */
export type OverviewEvent =
  | SessionOverviewEvent
  | AgentStatusOverviewEvent
  | { type: "room"; room: RoomSummary }
  /** The server's own machine: one event when it crosses into sustained pressure, one when it eases. */
  | { type: "pressure"; state: "warn" | "ok" }
  /** The harness rows were replaced after pages had been given the last run's: `/api/bootstrap` has the new ones. */
  | { type: "harnesses" }
  | { type: "snapshot" };

export interface SessionsOverview {
  /** Every project referenced by `sessions`, and the current project. */
  workspaces: WorkspaceInfo[];
  /** Newest activity first. */
  sessions: ProjectSession[];
  /** One line per harness that could not list its sessions. */
  errors: string[];
  /** Each project's git checkout, by workspace id; projects outside git are absent. */
  checkouts?: Record<string, Checkout>;
  /** Hand-made session orders (the sidebar's drag), by `harnessId:workspaceId`, first to last. */
  orders?: Record<string, string[]>;
  /** Each project's icon (server/project-icons.ts), by workspace id; a project with nothing to show is absent. */
  icons?: Record<string, ProjectIcon>;
}

/** The glyphs a project's badge can draw, for a detected kind or a person's pick (web/components/ProjectGlyph.tsx). */
export const PROJECT_GLYPHS = ["folder", "nix", "home", "braces", "gear", "python", "box", "globe", "terminal", "book", "bot", "pi", "flask", "palette", "database", "spark"] as const;
export type ProjectGlyph = (typeof PROJECT_GLYPHS)[number];
/** The badge hues a pick can choose: tokens.css's --badge-1..6. A detected icon takes the sidebar's own slot (1..4). */
export const PROJECT_HUES = [1, 2, 3, 4, 5, 6] as const;
export type ProjectHue = (typeof PROJECT_HUES)[number];

export interface ProjectIcon {
  /** What the folder holds, read from a marker file (flake.nix, package.json, …) or where it is (home, an agent's folder). */
  kind?: ProjectGlyph;
  /** The repository carries its own raster logo, served at /api/workspaces/:id/logo. */
  logo?: true;
  /** The person's pick, kept on the server for every device: a glyph or up to two characters (a letter, an emoji), and a hue. */
  pick?: ProjectIconPick;
}

export interface ProjectIconPick {
  glyph?: ProjectGlyph;
  text?: string;
  hue?: ProjectHue;
}

export const projectIconPickSchema = z
  .object({
    glyph: z.enum(PROJECT_GLYPHS).optional(),
    // Up to two characters as a person sees them: an emoji with a modifier is several code units.
    text: z.string().trim().min(1).max(16).optional(),
    hue: z.union([z.literal(1), z.literal(2), z.literal(3), z.literal(4), z.literal(5), z.literal(6)]).optional(),
  })
  .strict()
  .refine((v) => !(v.glyph && v.text), "Pick a glyph or text, not both");

export type ChatStatus = "starting" | "idle" | "running" | "stopping" | "compacting" | "error" | "disposed";

export interface ModelInfo {
  /** `provider/id`, the value sent back in config patches. */
  key: string;
  provider: string;
  /** The provider's display name, when it says more than the slug (Hermes's virtual `moa` row: "Mixture of Agents"). */
  providerName?: string;
  id: string;
  name: string;
  reasoning?: boolean;
  /** Accepts image input; absent when the harness does not say. */
  vision?: boolean;
  /** Reasoning levels the harness offers for this model, weakest first; "off" is not a level. */
  levels?: string[];
  /** Set by a client from the harness's model prefs (shared/model-prefs.ts), never by a harness: a favorite. */
  favorite?: true;
  /** Set by a client from the model prefs: added by the person, not listed by the harness. */
  custom?: true;
}

/** One model of the public catalogue the Compare chart reads (shared/model-frontier.ts). */
export interface ModelScore {
  /** The model under one name whoever sells it (`modelScoreKey`). */
  key: string;
  name: string;
  /** The catalogue's own 0–100 score. */
  score: number;
  /** List price in dollars per million tokens, three input to one output. */
  price: number;
}

/** `GET /api/model-scores`: `enabled` is config.yml's `model_scores`; off, nothing is fetched and the list is empty. */
export interface ModelScoresResponse {
  enabled: boolean;
  models: ModelScore[];
}

/** A model the person added to a harness's list by its key (one the harness takes but does not list). */
export interface CustomModel {
  /** `provider/id`, sent to the harness as it is. */
  key: string;
  /** What the menus call it; the id when unset. */
  name?: string;
}

/**
 * One harness's model prefs (config.yml's `models.<harness>`), for every device: its favorites (first in every model
 * menu, in this order), the models it hides from them (the current and default model always show), and custom models.
 */
export interface ModelPrefs {
  favorites: string[];
  hidden: string[];
  custom: CustomModel[];
}

/** A model key as the prefs take it: `provider/id`, no spaces. */
export const MODEL_KEY_PATTERN = /^[^\s/]+\/\S+$/;
export const MAX_FAVORITE_MODELS = 32;
export const MAX_HIDDEN_MODELS = 500;
export const MAX_CUSTOM_MODELS = 64;

const modelKeySchema = z.string().trim().min(3).max(256).regex(MODEL_KEY_PATTERN, "must be provider/id");
/** One harness's model prefs as config.yml and the settings patch hold them. */
export const modelPrefsSchema = z
  .object({
    favorites: z.array(modelKeySchema).max(MAX_FAVORITE_MODELS).optional(),
    hidden: z.array(modelKeySchema).max(MAX_HIDDEN_MODELS).optional(),
    custom: z
      .array(z.object({ key: modelKeySchema, name: z.string().trim().min(1).max(96).optional() }).strict())
      .max(MAX_CUSTOM_MODELS)
      .optional(),
  })
  .strict();

/** One of a harness's permission modes. */
export interface PermissionModeInfo {
  /** The harness's own name for it (Claude Code's `acceptEdits`). */
  id: string;
  label: string;
  /** What the agent does without asking in this mode, in a line. */
  description: string;
  /** Nothing is asked or checked in this mode: clients mark it while it is on. */
  caution?: boolean;
  /** The mode a fresh chat starts in, when that is not the first one listed (Codex starts in Auto). */
  isDefault?: boolean;
}

/** A conversation's primary-agent role (OpenCode's Build, Plan, or a plugin primary). */
export interface AgentInfo {
  id: string;
  label: string;
  description: string;
}

export interface ChatConfig {
  model: string | null;
  thinkingLevel: string | null;
  models: ModelInfo[];
  thinkingLevels: string[];
  /** The primary agent in force; absent when the harness does not offer or report one. */
  agent?: string | null;
  /** The visible primary agents in the harness's catalog order. Never its delegated worker types. */
  agents?: AgentInfo[];
  /** What the harness actually sends for thinkingLevel when its route clamps it (Hermes's "ultra" sends "max"); absent or null when it sends the level as named. */
  thinkingSent?: string | null;
  /** The permission mode in force; absent when the harness has none (supportsPermissionMode). */
  permissionMode?: string | null;
  /** The modes it can switch to, in the harness's order. */
  permissionModes?: PermissionModeInfo[];
}

/** An image under a prompt, served at /api/images/<id>. */
export interface ImageRef {
  id: string;
  mimeType: string;
}

export interface UserItem {
  kind: "user";
  id: string;
  text: string;
  /** A live queue occurrence drained into this prompt, when this chat observed it. Short-lived motion continuity only. */
  queueId?: string;
  imageCount?: number;
  /** The images themselves, when the harness kept them (in order; may be fewer than imageCount). */
  images?: ImageRef[];
  /** A "/" command the harness answered itself: no stored turn, so forks do not count it. */
  /** Accepted as a steer after this turn's prompt: a mid-run note, not the next prompt bubble. */
  interjected?: boolean;
  /**
   * Not typed here: another agent or the server wrote it (a delegation brief, a wake
   * report, a routine), or the owner released it from a guest link. Drawn with a small
   * provenance badge, and never counted as the user's own prompt.
   */
  source?: "agent" | "guest";
  command?: true;
  /** Epoch ms when the harness recorded it, when known. */
  at?: number;
}

export interface AssistantItem {
  kind: "assistant";
  id: string;
  text: string;
  thinking: string;
  streaming: boolean;
  error?: string;
  model?: string;
  at?: number;
  endedAt?: number;
}

export type ToolCategory = "read" | "edit" | "write" | "command" | "search" | "web" | "agent" | "other";

/**
 * What a call is, decided once on the server (`toolKindOf` in agent-events.ts) and
 * drawn by every client: its category, one of the card families that are not a
 * category (a test run, a plan, a todo list, a background job, a published page,
 * a question), or the MCP server whose tool it is (`mcp:<server>`), which wears a
 * monogram instead of a category's glyph.
 */
export type ToolKind = ToolCategory | "test" | "plan" | "todo" | "job" | "render" | "ask" | "script" | "cwd" | `mcp:${string}`;

/**
 * One call a script made from inside itself (Pi's codemode `tools.read(…)`): what it called, on what, and how
 * it went. Never its result: Pi hands that only to the script, and records none of it. Worded like a row of its
 * own, so the server states the family and the target it would have had.
 */
export interface ScriptCall {
  /** The harness's id for it (Pi: `<script call>/<n>`), stable across the live updates and the record. */
  id: string;
  name: string;
  /** Its arguments as JSON, cut to a short bound (the record itself keeps only a preview). */
  args: string;
  category: ToolCategory;
  /** One-line description: a path, command, or query, as a row would say it. */
  summary: string;
  paths: string[];
  /** `stopped`: cancelled when the script ended or failed, or never finished. */
  status: "running" | "done" | "error" | "stopped";
  durationMs?: number;
  /** The failure's text, bounded. */
  error?: string;
  /** A call on an object the harness put in the script's scope (omp's `commit.take(…)`, `browser` tabs), not a tool: `summary` is the call as code. */
  step?: true;
}

/** A value an omp cell showed, as data beside the text it printed for it. */
export interface ScriptView {
  /** The value as the output prints it, so a client can put the data in its place. */
  text: string;
  /** The value as JSON, indented. */
  json: string;
}

/** A script call's own side (Pi's codemode, omp's eval): the calls it made, newest kept past the bound. */
export interface ScriptInfo {
  calls: ScriptCall[];
  /** What the agent called the script (omp's eval takes a title). */
  title?: string;
  /** What it is written in, as the highlighter names it ("js", "py"); absent means JavaScript, codemode's only language. */
  language?: string;
  /** The values it showed, when the harness keeps them as data (omp), bounded; one too long to keep whole is left out. */
  views?: ScriptView[];
  /** Calls made beyond the bound and dropped, oldest first. */
  dropped?: number;
  /** The harness's record lost some calls or their arguments (Pi's `complete: false`). */
  incomplete?: true;
}

/** One subagent a delegation call started (omp's task, pi-subagents' subagent, Claude Code's Task). */
export interface SubagentRun {
  /** Stable within the call: the harness's agent id (omp's CrookedThrush), else its launch index. */
  id: string;
  /** Its agent type: scout, worker, general-purpose. */
  agent: string;
  /** The brief it was given. */
  task: string;
  status: "pending" | "running" | "done" | "failed" | "stopped";
  model?: string;
  toolCount?: number;
  tokens?: number;
  cost?: number;
  durationMs?: number;
  /** While it runs: its latest tool calls, newest last. */
  activity?: string[];
  /** Its final answer (bounded). */
  output?: string;
  error?: string;
  /** Its own transcript, readable through /api/chats/:id/tools/:toolId/agents/:runId. */
  transcript?: boolean;
  /** The harness's id for the run it belongs to (pi-subagents' asyncId), to match its later report. */
  ref?: string;
}

export interface SubagentsInfo {
  /** single, parallel, chain; omp's background runs report back later. */
  mode?: string;
  background?: boolean;
  runs: SubagentRun[];
}

/** One line of a tool's diff. `line` is its number in the file: the new side for add/ctx, the old for del. */
export interface DiffLine {
  kind: "add" | "del" | "ctx" | "hunk" | "gap";
  text: string;
  line?: number;
}

export interface ToolDiff {
  lines: DiffLine[];
  added: number;
  removed: number;
}

/** Bounds for review threads (see docs/security.md). */
export const MAX_REVIEW_NOTE_CHARS = 4_000;
export const MAX_REVIEW_THREADS_PER_CHAT = 200;
export const MAX_REVIEW_NOTES_PER_THREAD = 50;
export const MAX_REANCHOR_MOVES = 200;
/** The line text an anchor carries: one tool-diff line, as tool-diff.ts bounds it. */
export const MAX_REVIEW_LINE_CHARS = 400;

/** Bounds for second opinions (see docs/security.md). */
export const MAX_SECOND_OPINIONS_PER_CHAT = 20;
export const MAX_OPINION_ASK_CHARS = 2_000;
/** What a card shows of the other agent's answer; the rest is in its own chat. */
export const MAX_OPINION_REPORT_CHARS = 2_000;

/**
 * One turn sent to another harness for a second opinion. It is awui's own record
 * (the state folder), not a harness transcript: the other agent answers in an
 * ordinary chat of its own, which is where the whole reply lives.
 */
export interface SecondOpinion {
  id: string;
  /** The turn, as a fork counts user turns (1 is the first prompt). */
  turn: number;
  /** The harness that produced the turn. */
  from: string;
  /** The harness asked for the opinion. */
  to: string;
  /** The chat the opinion runs in: an ordinary chat of this project. */
  chatId: string;
  /** The question, as the card repeats it. */
  ask: string;
  askedAt: number;
  /** The answer's opening words, filled when a client lists the opinions; null until it says something. */
  report: string | null;
}

/**
 * How a side chat was given its parent's context: a native fork of the parent session, a
 * portable seed written by an adapter that can write one, or a bounded first-prompt brief.
 */
export type SideChatContextMode = "fork" | "seed" | "brief";

/**
 * A side chat's state, as every client reads it: the run in progress, a finished run, a
 * failed one, or one waiting on the person (a pending approval, or a run this server no
 * longer knows the outcome of). It carries no transcript, digest, output, or path.
 */
export type SideChatStatus = "running" | "done" | "error" | "needs_attention";

/**
 * One side chat's bounded metadata: what a parent's Side chats list and a side chat's own
 * header show. No parent chat id (the parent's native session is the durable link), no
 * question, no answer, and nothing the harness wrote.
 */
export interface SideChatSummary {
  /** The durable id: how a side chat is reopened, and discarded, by its parent. */
  id: string;
  /** The live chat id while it is open, else null; never the durable key. */
  chatId: string | null;
  /** The namespaced native session id, once the harness assigned one. */
  sessionId: string | null;
  /** One line: the question's opening words, or the side chat's own title. */
  title: string;
  status: SideChatStatus;
  /** The parent turn this side chat was opened on (Ask about this turn); null for a slash-created one. */
  anchorTurn: number | null;
  /** How far into the parent it reads, as a fork counts user turns: display, and the fork cut. */
  throughTurn: number;
  /** How many of its first prompts are copies of the parent's (a fork's or a seed's): clients fold those away. Absent on a record older than this. */
  inheritedTurns?: number;
  contextMode: SideChatContextMode;
  /** True only when the harness enforces read-only; a chat asked to change nothing says false. */
  readOnly: boolean;
  /** A prompt-only chat's first tool call: evidence the instruction was not enough to trust. */
  toolActivity: boolean;
  createdAt: number;
  updatedAt: number;
  /** Its last run was cut by an awui restart (the row says so); it clears when a new side turn starts. */
  interrupted?: true;
}

/** A side thread just opened: the chat it runs in, whether read-only was enforced, and its own summary. */
export interface SideThreadResult {
  snapshot: ChatSnapshot;
  readOnly: boolean;
  side: SideChatSummary;
  /** False for a new side chat, true for either open form (latest, or a side id). */
  reused: boolean;
}

/** A parent's side chats, newest use first: what the right rail and a side chat's header read. */
export interface SideChatList {
  sideChats: SideChatSummary[];
}

/** A discarded side chat: its record is gone and its native session is hidden for good. */
export interface SideDiscardResult {
  discarded: true;
}

/** A second opinion just asked for: the record, and the chat it opens. */
export interface SecondOpinionResult {
  opinion: SecondOpinion;
  snapshot: ChatSnapshot;
}

/** Ask another harness about one turn: which turn, which harness, and what to ask. */
export const secondOpinionSchema = z.object({
  turn: z.number().int().min(1).max(10_000),
  harness: z.string().min(1).max(64),
  ask: z.string().trim().max(MAX_OPINION_ASK_CHARS).optional(),
});

/**
 * A comment pinned to one diff line. `text` and `hash` are the line as it was
 * when the comment was written, so the pin can be found again after the agent
 * edits the file: the hash of the line's trimmed text moves with it, and a pin
 * with no match left is stale rather than lost.
 */
export interface ReviewAnchor {
  /** Workspace-relative, no leading "/", no "..". */
  path: string;
  /** The line's side in the diff: added, removed, or context. */
  side: "add" | "del" | "ctx";
  /** The file line at pin time: the new side for add/ctx, the old side for del. */
  line: number | null;
  /** hashLine(text): 8 lowercase hex characters. */
  hash: string;
  /** The line's trimmed text at pin time, cut to MAX_REVIEW_LINE_CHARS. */
  text: string;
}

/** One message in a thread: the original comment, then the replies, in order. */
export interface ReviewNote {
  id: string;
  text: string;
  at: number;
}

/** A line's comments as one conversation, open until resolved, kept until deleted. */
export interface ReviewThread {
  id: string;
  /** The chat whose edits the thread reviews (it outlives the chat being open). */
  chatId: string;
  anchor: ReviewAnchor;
  notes: ReviewNote[];
  status: "open" | "resolved";
  resolvedAt?: number;
  /** The last batch of open threads that carried it. */
  lastSentAt?: number;
  createdAt: number;
}

/** What a send did: the chat the prompt went to, and how many threads it carried. */
export interface ReviewSendResult {
  accepted: true;
  targetChatId: string;
  sent: number;
}

/**
 * A rotation's answer: the fresh chat, ready to use. The old chat keeps running
 * as it was (its own session file, untouched), so a client opens this one and
 * leaves the other where it is.
 */
export interface RotateResult {
  snapshot: ChatSnapshot;
}

/**
 * A self-contained HTML page an agent published into the chat, stored
 * server-side and fetched at /api/chats/:id/html-render/:renderId. `heights`
 * holds `[width, contentHeight]` pairs the server measured, ascending by width.
 */
export interface HtmlRenderRef {
  id: string;
  title: string;
  /** The frame height the agent asked for, and the cap on any measured height. */
  height: number;
  heights?: Array<readonly [width: number, height: number]>;
}

/** A bot or room with pinned pages. A title names the pin whose later renders extend it. */
export const pageOwnerSchema = z.discriminatedUnion("kind", [z.object({ kind: z.literal("bot"), id: z.string().min(1).max(64) }), z.object({ kind: z.literal("room"), id: z.string().min(1).max(64) })]);
export type PageOwner = z.infer<typeof pageOwnerSchema>;
export const PAGE_MAX_PINS = 12;
export const PAGE_MAX_VERSIONS = 20;
export interface PageVersionRef extends HtmlRenderRef {
  /** The page or routine output that added this version. */
  source: "chat" | "routine" | "room";
  at: number;
}
export interface PinnedPage {
  owner: PageOwner;
  /** The first render id: the pin's stable identity, not the version currently shown. */
  renderId: string;
  title: string;
  versions: PageVersionRef[];
  createdAt: number;
  updatedAt: number;
}
export interface PinnedPageView extends PinnedPage {
  /** Only live guest links; their plaintext tokens are never returned again. */
  guests: Array<{ id: string; expiresAt: number; claimed: boolean }>;
}
export const pinPageSchema = z.object({ owner: pageOwnerSchema, chatId: z.string().min(1).max(128), renderId: z.string().regex(/^[0-9a-f]{32}$/) });
/**
 * One value a sniffer read out of a tool's output, kept as a proposal rather
 * than as a decision: "12" for `passed`, "1.2m" for `duration_ms`, the first
 * failing test's name. A card is drawn from these only when a parser is sure
 * (a `kind`); the rest wait for a later judgement, which must choose among them
 * rather than invent a value.
 */
export interface ToolCandidate {
  /** What the value is for: "runner", "passed", "failed", "skipped", "duration_ms", "failing_test", "error_line", "pr_url". */
  key: string;
  value: string | number;
  source: "sniffer";
  /** The substring the value was read from, bounded to 120 characters: the audit trail for a wrong candidate. */
  evidence?: string;
}

/** The sources that are a chat model (normalizer/reader.ts): this chat's own, another agent's, an OpenAI-compatible API's. */
export const NORMALIZER_MODEL_BACKENDS = ["chat", "agent", "openai-api"] as const;
/** What reads a tool card (normalizer/service.ts holds what each one talks to): a chat model, or a decision service. */
export const NORMALIZER_BACKENDS = [...NORMALIZER_MODEL_BACKENDS, "local-clef-flash", "command-code-jev", "jev", "workers-ai-clef-flash"] as const;
/** A source's id, not a model name: the settings picker, and the `by` of a decision. The two old names stay as config.yml has them. */
export type NormalizerBackend = (typeof NORMALIZER_BACKENDS)[number];
export const isModelBackend = (backend: NormalizerBackend): boolean => (NORMALIZER_MODEL_BACKENDS as readonly string[]).includes(backend);

/**
 * What the decision model said about one call, recorded beside the row it upgraded. The row itself
 * carries the outcome (`toolKind`, a chosen test's name); this is why it changed, for the eval and
 * for a person reading a card that appeared without the built-in parsers having drawn it.
 */
export interface ToolDecision {
  /** Which backend answered. */
  by: NormalizerBackend;
  /** The probability of the option chosen (for a Noul, its own probability). The gate reads this. A chat model gives none. */
  probability?: number;
  /** The Choice's derived confidence: recorded, never the gate (it can be low on a correct pick). */
  confidence?: number;
  /** Where the gated value came from: "kind", or a candidate question id ("failing_test"). */
  field?: string;
  /** Values settled from the call's candidates in the same request ("failing_test": "checkout › pays with a card"). */
  picks?: Record<string, string>;
  /** What a chat model read in the output, its numbers and names checked against it: what the row says when no parser could. */
  facts?: string[];
  error?: string;
  failed?: boolean;
  at: number;
}

export interface ToolItem {
  kind: "tool";
  id: string;
  name: string;
  args: string;
  status: "running" | "done" | "error";
  output: string;
  truncated: boolean;
  /**
   * The run ended while this call was still open, so it was closed with no result of its own: whatever
   * output it shows is what it had streamed so far, and its effect is unknown. Set when a settle or a
   * stop closes the row (and when a session is read back), cleared if its real result arrives later.
   */
  unfinished?: true;
  category: ToolCategory;
  /**
   * The row family, decided once on the server (agent-events.ts `toolKindOf`) so the
   * clients stop re-deriving it from the tool's name. Named `toolKind` because `kind`
   * is this union's own discriminant. Absent on a snapshot stored before it existed,
   * and on replayed calls (a builder Phase 2 gives it to); clients then fall back.
   */
  toolKind?: ToolKind;
  /** One-line description: a path, command, or query. */
  summary: string;
  /** Files named in the arguments (absolute or as given). */
  paths: string[];
  /** Added/removed lines for an edit or write (from its diff, else its output's own count). */
  diffStat?: { added: number; removed: number };
  /** An edit's or write's lines: the harness's own diff once it answers, the arguments' until then. */
  diff?: ToolDiff;
  /** A delegation call's subagents, with their live progress and results. */
  subagents?: SubagentsInfo;
  /** A script's calls (Pi's codemode): what the script ran from inside itself, live and from the record. */
  script?: ScriptInfo;
  /** An HTML page the call published, shown in a sandboxed frame. */
  htmlRender?: HtmlRenderRef;
  /** A proposed plan the call handed over for review (Claude's ExitPlanMode, pi-plan-mode's plan_mode_complete), as Markdown. */
  plan?: string;
  /** A shell call's exit code, when the harness reported one (OpenCode's shell result carries metadata.exit; Pi/omp/Claude bash results carry none). */
  exitCode?: number;
  /** Pictures the call's result carried (a read of a screenshot), served at /api/images/<id> and opened full size like a prompt's. */
  images?: ImageRef[];
  /**
   * Background jobs this call started or looked at (omp's backgrounded bash and `wait`, Claude Code's
   * run_in_background, the bg_task extension's spawn and status), as it last saw them; a job's later
   * report updates every call that holds it.
   */
  jobs?: BackgroundJob[];
  /**
   * What the sniffers (shared/output-facts.ts) read out of the output, as proposals: the counts and
   * names a row may show, and the evidence for each. Set once, when the call settles.
   */
  candidates?: ToolCandidate[];
  /**
   * What the optional decision model (normalizer/) settled about this call, and how sure it was: set
   * after the row was already drawn, by one item update, and only when the selected option's own
   * probability cleared the configured gate. Absent on every call the built-in parsers settled.
   */
  decided?: ToolDecision;
  at?: number;
  endedAt?: number;
}

/**
 * What a harness's result says, in the harness's own terms, normalized by its adapter: a shell
 * call's exit, an edit's diff, a plan, a todo list, the jobs the call touched. The fold applies
 * these in preference to shape-sniffing the raw `details` blob, which stays the fallback for a
 * harness that has not been taught to state them yet.
 */
export interface ToolResultFacts {
  exitCode?: number;
  diff?: ToolDiff;
  /** The files the result changed, when the call's arguments name none (Pi's codemode writes from inside a script). */
  paths?: string[];
  /** The calls a script made, from its result's record (Pi's codemode). */
  script?: ScriptInfo;
  plan?: string;
  todos?: TodoItem[];
  jobs?: BackgroundJob[];
}

/** How a job's widget colours a part: the harness's words, mapped to theme tokens by the client. */
export type JobTone = "success" | "error" | "warning" | "info" | "muted" | "accent";

/** One part of a job's widget (omp's job widget: what its progress means, worked out by the harness). */
export type JobBlock =
  | { kind: "meter"; label?: string; /** 0–1. */ value: number; text?: string; tone?: JobTone }
  | { kind: "stat"; items: Array<{ label: string; text: string; tone?: JobTone }> }
  | { kind: "text"; text: string }
  | { kind: "bars"; label?: string; items: Array<{ label: string; value: number; text?: string; tone?: JobTone }>; max?: number }
  | { kind: "spark"; label?: string; values: number[]; last?: string; min?: number; max?: number }
  | { kind: "grid"; label?: string; items: Array<{ label: string; text?: string; tone?: JobTone }> };

/** A job's progress as the harness draws it (omp's job widget), bounded. */
export interface JobWidget {
  title?: string;
  /** Where it is now: the test running, the step it is on. */
  stage?: string;
  /** One big number with its word ("208 passed"). */
  headline?: { text: string; label?: string };
  blocks: JobBlock[];
}

/** A command or task the agent left running in the background, as one call saw it. */
export interface BackgroundJob {
  /** The harness's own id: omp's bg_3, Claude Code's task id, bg_task's bg-1. */
  id: string;
  kind: "shell" | "task";
  status: "running" | "done" | "failed" | "stopped";
  /** What it runs, one line, bounded: the command, or the task's name. */
  label: string;
  /** Why, in words, when the harness says (omp's intent, Claude's description, bg_task's title). */
  title?: string;
  /** Epoch ms, when known. */
  startedAt?: number;
  endedAt?: number;
  durationMs?: number;
  exitCode?: number;
  /** The tail of what it printed, when the harness handed it over (bounded). */
  output?: string;
  widget?: JobWidget;
}

export interface NoticeItem {
  kind: "notice";
  id: string;
  level: "info" | "warning" | "error";
  /** The line shown; with a `detail`, a one-line summary of it (the row itself shows only the title). */
  text: string;
  /** A label for an expandable notice (an extension's message: "Memory"). */
  title?: string;
  /** The full text behind the disclosure, when `text` only summarizes it. */
  detail?: string;
  /** The detail is the harness's Markdown (Hermes's MoA reference advice), drawn as such instead of verbatim. */
  detailFormat?: "markdown";
  /**
   * One thing the person can do about this line, when awui itself posted it (a hit spend budget):
   * the row draws that as a button. A harness's notice never carries one.
   */
  action?: NoticeAction;
  fallback?: { target: string; resetsAt: number | null };
  at?: number;
  /** Arrived while the agent was idle (e.g. extension notices on open): not part of any turn's work. */
  ambient?: boolean;
  /** This line started the run after it (a background task ended while the agent was idle): a turn begins here with no prompt. */
  wakes?: boolean;
  /** The transcript starts at this compaction: what came before it is read apart (`GET /api/chats/:id/earlier`), as no turn of this chat. */
  earlier?: boolean;
  /**
   * A chat this notice points at, which a client can open from it: the new chat a handoff went to. Live state only
   * (a notice is not in the harness's transcript), and a client that cannot open one draws the line as text.
   */
  chatId?: string;
}

export interface RequestItem {
  kind: "request";
  id: string;
  request: InteractionRequest;
  outcome?: string;
  /** The person's explanation of a denial, bounded like the answer route (at most 4 000 chars). */
  denialReason?: string;
  at?: number;
}

export type ChatItem = UserItem | AssistantItem | ToolItem | NoticeItem | RequestItem;

export type InteractionKind = "select" | "confirm" | "input" | "editor" | "form";

/** One form control's submitted value: text, a number for numeric inputs, or a checked group's values. */
export type InteractionFormValue = string | number | string[];
export type InteractionFormData = Record<string, InteractionFormValue>;

/**
 * What an awui-posted notice offers: "Raise budget" opens the bot's or the room's editor at its spend
 * caps, which is the only way to change a cap. A room's own cap names the room; a bot's names the bot.
 */
export interface NoticeAction {
  kind: "raise-budget" | "bring-back";
  botId?: string;
  roomId?: string;
}

export interface InteractionRequest {
  id: string;
  kind: InteractionKind;
  title: string;
  message?: string;
  options?: string[];
  /** A line under each option, where the harness describes them (Claude Code's questions). */
  optionDetails?: string[];
  placeholder?: string;
  prefill?: string;
  /**
   * A value the person must not be shown back: a sudo password, a skill secret, a vault unlock.
   * The card masks what is typed and never fills it from `prefill`; the answer still travels as
   * an ordinary `input`, and a client keeps nothing after delivery. The server keeps the last few
   * values in memory only, never on disk, so a bot memory row that repeats one is refused.
   */
  secret?: boolean;
  /** Absolute epoch ms when the harness gives up on its own. */
  expiresAt?: number;
  createdAt: number;
}

const interactionFormValueSchema = z.union([
  z.string().max(100_000),
  z.number().finite(),
  z.array(z.string().max(10_000)).max(1_000),
]);

export const interactionAnswerSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("select"), value: z.string().max(10_000) }),
  z.object({ kind: z.literal("confirm"), confirmed: z.boolean() }),
  z.object({ kind: z.literal("input"), value: z.string().max(100_000) }),
  z.object({ kind: z.literal("editor"), value: z.string().max(1_000_000) }),
  // A form's controls by name, as an HTML form submits them; the harness
  // validates the shape against the form it sent, so this side only bounds it.
  z.object({
    kind: z.literal("form"),
    data: z.record(z.string().max(200), interactionFormValueSchema).refine((data) => Object.keys(data).length <= 500, "at most 500 form controls"),
  }),
  z.object({ kind: z.literal("cancel") }),
]);
export type InteractionAnswer = z.infer<typeof interactionAnswerSchema>;

/** A "/" command the open chat's harness offers (the composer's menu). */
export interface SlashCommand {
  /** Without the slash, e.g. "compact" or "skill:review". */
  name: string;
  description?: string;
  /** What goes after the name, e.g. "[instructions]". */
  hint?: string;
  /** How the harness labels it: builtin, extension, skill, prompt, plugin, ... */
  source: string;
}

/** One slice of the context window: omp's own `/context` figures, or this server's estimate for Pi. */
export interface ContextCategory {
  id: string;
  label: string;
  tokens: number;
}

export interface ContextUsage {
  tokens: number | null;
  window: number;
  percent: number | null;
  /** What fills the window; estimates. */
  categories?: ContextCategory[];
}

/** Session-wide tokens and model timing (the composer's stats line). */
export interface SessionUsage {
  /** Prompts and model calls across the whole session, from the harness. */
  turns: number;
  steps: number;
  /** Token totals: input sent fresh, input read from the provider's cache, cache writes, output. */
  input: number;
  cachedInput: number;
  cacheWrite: number;
  output: number;
  /** USD, when the harness prices the model. */
  cost: number | null;
  /** Measured by this server over the runs it watched; null until one has finished. */
  llmMs: number | null;
  ttftMs: number | null;
  tokensPerSecond: number | null;
  /**
   * How long the provider keeps this session's cached prompt prefix after a request (Claude Code's
   * 5 minutes or 1 hour), when it reports which cache it wrote. Absent for harnesses that do not.
   */
  promptCacheTtlMs?: number;
  /**
   * When that prefix stops being readable, epoch ms: the last request's time plus the lifetime.
   * The composer's cold-resume hint reads it rather than guessing from the clock.
   */
  promptCacheExpiresAt?: number;
}

/** One rate-limit window of a subscription: Claude's five hours or seven days, a provider's month. */
export interface LimitWindow {
  /** "5 hours", "7 days", "30 days". */
  label: string;
  /** Share used, 0–1; null when the source gives only a status. */
  used: number | null;
  /** Epoch ms. */
  resetsAt: number | null;
}

/** A subscription's limits, as a harness reports them. No account names or emails. */
export interface LimitAccount {
  /** Stable while the server runs: `claude`, `omp:openai-codex:0`. */
  id: string;
  /** The harness that reported it. */
  source: string;
  provider: string;
  plan?: string;
  windows: LimitWindow[];
  /** Requests are refused until a window resets. */
  limited: boolean;
  /** Epoch ms of the report. */
  at: number;
}

export interface UsageLimits {
  accounts: LimitAccount[];
  /** One line per harness that could not report. */
  errors: string[];
}

/** Something a device is told about: a run finished or failed, or the agent asks for an answer. */
export interface PushNote {
  id: string;
  kind: "done" | "error" | "ask";
  /** The chat it is about; "" for a Board room's note, which names its room instead. */
  chatId: string;
  sessionId: string | null;
  /** A Board room's note: the room to open, and where an approval's answer goes (a room's bots are no ordinary chats). */
  roomId?: string;
  /** The chat's title. */
  title: string;
  /** One line: the answer's start, the question, or the error. */
  body: string;
  /** Epoch ms. */
  at: number;
  /** An approval the notification can answer itself (its Approve and Deny buttons): the request and the two answers. */
  approval?: { requestId: string; approve: InteractionAnswer; deny: InteractionAnswer };
}

export interface TodoItem {
  phase?: string;
  text: string;
  /** Harness status, e.g. pending, in_progress, completed. */
  status: string;
}

export interface QueueState {
  /** Transient server IDs in steering then follow-up order. Omitted for empty or legacy queues. */
  ids?: string[];
  steering: string[];
  followUp: string[];
}

/** What restoring a checkpoint does to a file: puts its old content back, deletes it (it is new since), or brings it back (deleted since). */
export type CheckpointChange = "restore" | "delete" | "recreate";

export interface CheckpointFile {
  /** Relative to the repository's top level. */
  path: string;
  change: CheckpointChange;
}

export interface CheckpointPreview {
  files: CheckpointFile[];
}

export interface CheckpointRestored {
  files: CheckpointFile[];
  /** The tree from just before: restoring it puts the files back as they were. */
  undo: string;
}

/** A point on a chat's file timeline: the files as they were just before prompt `turn`. */
export interface CheckpointPoint {
  turn: number;
  /** Epoch ms the snapshot was taken. */
  at: number;
  /** The prompt's start. */
  prompt: string;
}

/** Two points to compare: a prompt's checkpoint by its turn, or "now" (the files as they are). */
const checkpointPoint = z.union([z.literal("now"), z.coerce.number().int().min(1).max(100_000)]);
export const checkpointCompareSchema = z.object({ from: checkpointPoint, to: checkpointPoint });

export interface CheckpointCompareFile {
  /** Relative to the repository's top level. */
  path: string;
  change: "added" | "deleted" | "modified";
  /** Its lines, bounded as a tool's diff is; null for a binary file or one past the cap (`note` says). */
  diff: ToolDiff | null;
  note?: string;
}

export interface CheckpointComparison {
  files: CheckpointCompareFile[];
  /** Files changed beyond those listed. */
  more: number;
}

/** How many of a chat's edited files the attribution read may look at, and how many of a file's lines it carries. */
export const MAX_ATTRIBUTION_FILES = 12;
export const MAX_ATTRIBUTION_LINES = 4_000;

/**
 * What the diff gutter needs to say where a line came from: for each file a chat's
 * edits touched, the hashes of the file's lines as they are on disk now, so a line the
 * agent wrote that the file no longer has reads as changed. `truncated` marks a file
 * whose later lines were not read, where nothing is flipped.
 */
export interface AttributionSnapshot {
  paths: Array<{ path: string; hashes: string[]; truncated: boolean }>;
  /** The files left out of this read (over the count or line bound): their lines keep the transcript's own word. */
  skipped: number;
}

/** One side of a file's git status: what was done to it in the index (staged) or the work tree. */
export type GitFileState = "modified" | "added" | "deleted" | "renamed" | "copied" | "typechange" | "untracked" | "conflict";

export interface GitFile {
  /** Relative to the repository's top level. */
  path: string;
  /** A rename's or copy's source. */
  from?: string;
  staged: GitFileState | null;
  unstaged: GitFileState | null;
  /** Lines against HEAD; null for binary files and untracked ones. */
  added: number | null;
  removed: number | null;
  /** The staged side's lines (index against HEAD) and the unstaged side's (work tree against the index). */
  stagedLines?: { added: number | null; removed: number | null };
  unstagedLines?: { added: number | null; removed: number | null };
}

/** Which side of a file a diff shows: what is staged, what is not yet, or a whole untracked file. */
export type GitDiffSide = "staged" | "unstaged" | "untracked";

export interface GitFileDiff {
  diff: ToolDiff | null;
  /** Why there is no diff: a binary file, one too large, … */
  note?: string;
}

/** The project's direnv state, as `direnv status --json` reports it (the composer's direnv row). */
export interface DirenvState {
  /** The nearest .envrc, when one exists in the tree. */
  rcPath: string | null;
  /** A .envrc direnv refuses to run until allowed (the composer's note). */
  blocked: boolean;
  /** The .envrc is allowed and loads into every spawn here; null when direnv could not say. */
  allowed: boolean | null;
}

/** The project's git repository as `git status` sees it (the composer's git row). */
export interface GitStatus {
  root: string;
  /** Null when HEAD is detached. */
  branch: string | null;
  /** Short hash; null before the first commit. */
  head: string | null;
  upstream: string | null;
  ahead: number;
  behind: number;
  /** A merge, rebase, … that is under way. */
  operation: "merge" | "rebase" | "cherry-pick" | "revert" | "bisect" | null;
  lastCommit: { hash: string; subject: string; author: string; at: number } | null;
  stashes: number;
  files: GitFile[];
  /** Files left out past the list's cap. */
  more: number;
  counts: { staged: number; changed: number; untracked: number; conflicts: number };
  added: number;
  removed: number;
}

/** How a delegated task stands. `waiting_for_children` is a child whose own delegates still run. */
export type DelegatedState = "working" | "waiting_for_user" | "waiting_for_children" | "result_available";
/** How it ended; null while it has not. */
export type DelegatedOutcome = "done" | "failed" | "cancelled" | "interrupted";

/** How many of a chat's delegated tasks a snapshot carries. */
export const MAX_DELEGATED_TASKS = 20;
export const workerPlanSaveSchema = workerProposalSchema.extend({ planId: z.string().regex(/^[0-9a-f]{8,32}$/).optional() });
export const workerPlanConfirmSchema = z.object({ planId: z.string().regex(/^[0-9a-f]{8,32}$/) }).strict();

/**
 * One delegated task as the browser sees it. The child is an ordinary chat, so its
 * transcript is its own; this view carries only what a parent's panel needs, and a
 * result is bounded (the full answer is in the child chat).
 */
export interface IntegrationRecord {
  taskId: string;
  workspaceId: string;
  workspacePath: string;
  worktreeId: string;
  branch: string;
  fork: string;
  leadHead: string;
  createdAt: number;
  review: { decision: "apply" | "discard"; by: string; note: string; at: number } | null;
  appliedAt: number | null;
  discardedAt: number | null;
}

export interface DelegatedTaskView {
  id: string;
  parentChatId: string;
  childChatId: string | null;
  title: string;
  harnessId: HarnessId;
  model: string | null;
  role: string;
  /** The bot profile the child was started from, if any. */
  profile: string | null;
  depth: number;
  state: DelegatedState;
  outcome: DelegatedOutcome | null;
  createdAt: number;
  endedAt: number | null;
  /** The child's last answer line while it works (≤300 chars). */
  activity: string | null;
  /** Bounded to 4 000 chars; the child's full transcript is its own chat. */
  result: { finalText: string; error: string | null; usage: SessionUsage | null } | null;
  /** A child waiting on an answer: its request's title, never the request body. */
  asking: string | null;
  /**
   * The write scope the child was held to (A5, see orchestration/scope.ts): the globs its tool
   * writes must match (empty: anywhere in the project), its private scratch dir, and what the
   * guard saw — attempted (every out-of-scope write seen), how many were blocked before they
   * ran, and how many landed and could only be reported. A harness that cannot pre-empt writes
   * reports the landed ones alone and says so; null for a task that carries no scope.
   */
  scope?: { globs: string[]; scratchDir: string | null; attempted: number; blocked: number; landed: number; recent: string[] } | null;
  /** Whether this task ran in a managed isolated checkout, so its recorded heads can be reviewed. */
  reviewable: boolean;
  /** The linked computer the child runs on, when it runs on another machine; null for a local task. */
  host?: string | null;
}

/** A chat another agent delegated: which task, and where in the tree. */
export interface ChatLineage {
  kind: "delegate";
  taskId: string;
  parentChatId: string;
  parentTitle: string | null;
  depth: number;
  /** The name the task was given (the caller's, else its brief's first line): the one name the Delegated sheet and a board row both use for the worker. */
  taskTitle?: string;
  /** The role the task was given (a bot profile's, or the one the caller named), when it has one: a board card words it. */
  role?: string;
  /**
   * The linked computer the child runs on, when the delegation was remote; null or
   * absent for a task that runs on this machine.
   */
  host?: string | null;
}
export interface ChatSnapshot {
  chatId: string;
  harnessId: HarnessId;
  /** Namespaced session id once the harness has assigned one. */
  sessionId: string | null;
  workspace: WorkspaceInfo;
  title: string;
  status: ChatStatus;
  /**
   * When the current run was accepted, on the server's clock; null when nothing runs or the start is
   * unknown (a run another process began). A run's events come after its prompt, so a client marks the
   * turn whose prompt is not older than this as the live one — never the turn before it, which is what
   * the last turn is while a send waits on its checkpoint.
   */
  runStartedAt: number | null;
  items: ChatItem[];
  queue: QueueState;
  pending: InteractionRequest[];
  config: ChatConfig;
  capabilities: HarnessCapabilities;
  extensionStatus: Record<string, string>;
  /** What the model thinks you will ask next, for the empty composer; absent or null when there is nothing to offer. */
  suggestion?: string | null;
  context: ContextUsage | null;
  usage: SessionUsage | null;
  todos: TodoItem[];
  /** User turns (fork's 1-based count) whose files can be put back as they were before the prompt. */
  checkpoints: number[];
  /** What runs after the current run, step by step (see ChainStep). */
  chain: ChainStep[];
  /** Why the chain waits (a run stopped or failed); null when it goes on by itself. */
  chainPaused: string | null;
  /** When this chat was told to carry on after a usage limit resets: the timer is the server's, so no tab has to stay open. */
  continueAt: number | null;
  /**
   * How many streams (browser tabs, devices, atui) are attached to this chat, as last announced (a `viewers` event follows a change after a second).
   * A count only: no device names or addresses, since a remote device is a signed-in user and who it is is not other devices' business.
   */
  viewers: number;
  /** The context's percent and tokens after each change the harness reported, oldest first, at most 200: what the context panel's sparkline draws. */
  contextHistory: ContextPoint[];
  generation: number;
  lastEventId: number;
  /**
   * The tasks this chat delegated, newest first, at most 20: the panel's rows, fed live by
   * `task` events. Absent when the chat delegates nothing (the common case).
   */
  delegated?: DelegatedTaskView[];
  /** Current source accounts that say exhausted for this chat; no credential values make it into this list. */
  limitedAccounts: string[];
  lineage?: ChatLineage;
  /** The current lead/worker proposal, when this chat coordinates one. */
  plan?: Plan | undefined;
  /** Set on a side chat: its own bounded metadata, so its pane can label and badge it. Never the parent's content. */
  side?: SideChatSummary;
  /** Set on a chat a side chat belongs to: its bounded children, newest use first. Metadata only. */
  sideChats?: SideChatSummary[];
}

/** How many context readings a chat keeps (server) and a client mirrors. */
export const MAX_CONTEXT_HISTORY = 200;

/** One reading of the context window, kept per chat so the panel can draw how it grew. */
export interface ContextPoint {
  percent: number | null;
  tokens: number | null;
}

export type ChatEvent =
  | { type: "snapshot"; snapshot: ChatSnapshot }
  | { type: "item"; item: ChatItem }
  | { type: "delta"; itemId: string; field: "text" | "thinking" | "output"; append: string }
  /** A run's start rides with its status: clients draw the turn it belongs to as the live one (see ChatSnapshot.runStartedAt). */
  | { type: "status"; status: ChatStatus; runStartedAt: number | null }
  | { type: "limits"; accounts: string[] }
  | { type: "queue"; queue: QueueState }
  | { type: "config"; config: ChatConfig }
  | { type: "title"; title: string; sessionId: string | null }
  | { type: "request"; request: InteractionRequest }
  | { type: "request_resolved"; requestId: string; outcome: string; denialReason?: string }
  | { type: "extension_status"; key: string; text: string | null }
  | { type: "suggestion"; text: string | null }
  /** `interim`: read while a run goes on, so it moves the figure and adds no point to `contextHistory` (one per turn). */
  | { type: "context"; context: ContextUsage | null; interim?: true }
  | { type: "viewers"; viewers: number }
  | { type: "usage"; usage: SessionUsage | null }
  | { type: "todos"; todos: TodoItem[] }
  | { type: "checkpoints"; turns: number[] }
  | { type: "chain"; chain: ChainStep[]; paused: string | null }
  /** One coordinator's proposal or run changed. */
  | { type: "plan"; plan: Plan }
  /** One of this chat's delegated tasks changed: a panel row updates without polling. */
  | { type: "task"; task: DelegatedTaskView }
  /**
   * A parent's side chats changed: the whole bounded list replaces what a client holds. Metadata
   * only (ids, a title, a status, the cut): never a transcript, a digest, an output, or a path.
   */
  | { type: "side_chats"; sideChats: SideChatSummary[] }
  | { type: "disposed"; reason: string };

export interface ThemeInfo {
  source: "file" | "none";
  /** The theme library's id when the active scheme comes from ~/.config/awui/themes; absent for theme.yml. */
  scheme?: string;
  name: string | null;
  polarity: "dark" | "light" | null;
  /** CSS custom properties, already contrast-checked. */
  vars: Record<string, string>;
  themeColor: string | null;
  fonts: { sans?: string; mono?: string };
  /** Why no scheme is active, when a file was configured but unusable. */
  problem?: string;
}

/** A theme library id: the file's name in ~/.config/awui/themes, without `.yml`. */
export const themeIdSchema = z.string().regex(/^[a-z0-9][a-z0-9-]{0,62}$/, "a theme id is lower-case letters, digits, and dashes");

/** One scheme the theme picker offers: a library file, or theme.yml (id null). */
export interface ThemeEntry {
  /** The library id; null for theme.yml (written by stylix/home-manager, never changed from here). */
  id: string | null;
  name: string;
  polarity: "dark" | "light";
  /** The scheme's own colours, `#rrggbb` keyed base00…base0F (base10…base17 for base24): the swatches, and what Edit and Duplicate start from. */
  palette: Record<string, string>;
  /** CSS custom properties, contrast-checked, as the page applies them (a live preview uses these). */
  vars: Record<string, string>;
  themeColor: string | null;
  fonts: { sans?: string; mono?: string };
  /** A symlinked file (home-manager's) or theme.yml: listed and usable, not edited or deleted from here. */
  readOnly: boolean;
  /** Why the file cannot be used; such an entry is listed so it can be deleted, never applied. */
  problem?: string;
}

/** GET /api/themes. */
export interface ThemeList {
  themes: ThemeEntry[];
  /** The library id config.yml selects (`theme_scheme`), even when that file has since gone; null for theme.yml. */
  selected: string | null;
  /** The library folder exists or can be made (no AWUI_CONFIG_DIR=""): Upload and New work. */
  writable: boolean;
  /** At most this many themes in the library. */
  max: number;
}

const themeColorSchema = z.string().regex(/^#?[0-9a-fA-F]{6}$/, "a colour is 6-digit hex");
const themeFontSchema = z.string().regex(/^[A-Za-z0-9 -]{1,64}$/, "a font name is letters, digits, spaces, and dashes");
/** A scheme as the theme editor sends it: the server checks it again exactly as it checks a file. */
export const themeSchemeSchema = z
  .object({
    name: z.string().trim().min(1).max(60),
    variant: z.enum(["dark", "light"]),
    palette: z.record(z.string().regex(/^base(0[0-9A-F]|1[0-7])$/), themeColorSchema).refine((p) => Object.keys(p).length >= 16 && Object.keys(p).length <= 24, "a palette has base00…base0F, and base10…base17 for base24"),
    fonts: z.object({ sans: themeFontSchema.optional(), mono: themeFontSchema.optional() }).strict().optional(),
  })
  .strict();
/** POST /api/themes: an uploaded .yml, or the editor's scheme. `id` asks for that id (Undo after a delete puts it back). */
export const themeCreateSchema = z.union([
  z.object({ yaml: z.string().min(1).max(64 * 1024), id: themeIdSchema.optional() }).strict(),
  themeSchemeSchema.extend({ id: themeIdSchema.optional() }).strict(),
]);
/** PUT /api/themes/:id: the edited scheme; the id (its file name) stays. */
export const themeUpdateSchema = themeSchemeSchema;

/** config.yml's `theme`: the default look on every device. `custom` is the legacy name for `base16`. */
export const themeChoiceSchema = z.enum(["system", "light", "dark", "base16", "custom"]);
/** A device's theme mode; the file's legacy `custom` maps to `base16`. */
export type ThemeChoice = Exclude<z.infer<typeof themeChoiceSchema>, "custom">;
/** How wide the conversation and composer run: 960px, 1400px, or the whole pane. */
export const chatWidthSchema = z.enum(["comfortable", "wide", "full"]);
export type ChatWidth = z.infer<typeof chatWidthSchema>;
/** How tight the web UI's rows and gaps sit: today's look, or tighter sidebar rows, turns, tool rows, composer, and tab strip. */
export const densitySchema = z.enum(["comfortable", "compact"]);
export type Density = z.infer<typeof densitySchema>;
/** How the sidebar's session rows are drawn: today's separated rows, or the tight rows older versions had. */
export const sidebarStyleSchema = z.enum(["separated", "compact"]);
export type SidebarStyle = z.infer<typeof sidebarStyleSchema>;
/** The sidebar a device starts with: each agent's own sessions, or one inbox across every agent. */
export const sidebarLayoutSchema = z.enum(["agents", "inbox"]);
export type SidebarLayout = z.infer<typeof sidebarLayoutSchema>;
/** How a turn's work is drawn: the card that groups a run's calls as one tile, or the flat line list older versions drew. */
export const toolStyleSchema = z.enum(["cards", "lines", "zen"]);
export type ToolStyle = z.infer<typeof toolStyleSchema>;
/**
 * Where the composer's status pills sit (git, direnv, the queue, todos, jobs, delegated work, the chain): `auto` puts
 * them in the context panel's sheet on a phone and above the composer elsewhere, `panel` in the context panel on every
 * screen, `composer` above the composer on every screen.
 */
export const statusPlaceSchema = z.enum(["auto", "panel", "composer"]);
export type StatusPlace = z.infer<typeof statusPlaceSchema>;
/** What Enter does during a run, before the harness's supported actions limit the choice. */
export const followupModeSchema = z.enum(["steer", "queue"]);
export type FollowupMode = z.infer<typeof followupModeSchema>;
/** Which type the web UI sets in: the font it ships (the same on every machine), or this device's system font. */
export const uiFontSchema = z.enum(["bundled", "system"]);
export type UiFont = z.infer<typeof uiFontSchema>;

export interface Bootstrap {
  version: string;
  /** What this server serves as the web bundle (index.html's hash); pages compare it to notice a deploy. */
  build: string;
  /** "local": this machine, no sign-in. "password": signed in from another device. */
  auth: { mode: "local" | "password"; username: string | null; remoteEnabled: boolean };
  /** This session's additive grants (grants.ts): everything a session may do beyond sign-in itself. Null: full access (local use, or a password session with no invitation). */
  grants: string[] | null;
  harnesses: HarnessStatus[];
  roots: string[];
  home: string;
  theme: { active: string; problem?: string };
  /** From config.yml: the shared look (theme null lets theme.yml decide, scale null is 100%). Re-read on every page load. */
  ui: { theme: ThemeChoice | null; themeScheme: string | null; textScale: number | null; chatWidth: ChatWidth | null; density: Density | null; sidebarStyle: SidebarStyle | null; sidebarLayout: SidebarLayout | null; toolStyle: ToolStyle | null; statusPlace: StatusPlace | null; followupMode: FollowupMode | null; font: UiFont | null; autocollapseSidebar: boolean; showStatusBar: boolean; herdr: boolean };
  pairing: { urls: string[] };
  /** From config.yml's `breakdown:`: which changed paths a card counts as tests and as generated output (shared/breakdown.ts holds the defaults). */
  breakdown: BreakdownRules;
  /** From config.yml's `agent_profiles:`: the shared seats every room and delegation can use. */
  agentProfiles: AgentProfileSettings[];
  /** From config.yml's `models:`: each harness's favorite, hidden, and custom models (absent from an older server). */
  modelPrefs?: Record<string, ModelPrefs>;
  /**
   * Where a new page starts: the first harness that is on and available in the order the person arranged in Settings →
   * Agents. Null (or absent, from an older server) when they never arranged it: the browser keeps its own last pick.
   */
  startHarness?: string | null;
  limits: { maxMessageChars: number };
  /** This is a new install nobody has set up, and this page is on its machine: the first-run screens open. */
  setup?: "pending";
  /** Present when the server can transcribe audio. */
  voiceMode?: VoiceMode;
  /** Present when the server can read answers aloud. */
  voiceSpeak?: true;
  /**
   * What this server can do that a client of an older server must not assume it can. Absent means
   * an old server: the terminal clients then hide the commands it would refuse.
   */
  features?: { sideChats?: true; /** A new side chat may name its harness, model and level. */ sideChatPick?: true; /** A side question may carry images and pastes; an older native server drops the pastes unsaid. */ sideChatAttachments?: true };
}

/** What the first-run screens know of one agent beyond its HarnessStatus. Never a credential, or whose account it is. */
export interface SetupAgent {
  /** Its program is on this computer (it may still fail to start). */
  installed: boolean;
  /** Where its makers say how to install it. */
  installPage?: string;
  /** Said only by an agent that can be asked; "waiting" while its own login is open in a browser. Absent: unknown. */
  signIn?: "in" | "out" | "waiting";
  /** The page that login opened, for a browser that did not open by itself. */
  signInPage?: string;
  signInFailed?: true;
}

/** `GET /api/setup` (the native server; this machine only). */
export interface SetupInfo {
  pending: boolean;
  agents: Record<string, SetupAgent>;
}

export const VOICE_MAX_SECONDS = 300;
export const VOICE_MAX_BYTES = 12 * 1024 * 1024;
export const VOICE_MIME_TYPES = ["audio/webm", "audio/ogg", "audio/wav", "audio/mp4", "audio/mpeg"] as const;
export const VOICE_PROVIDERS = ["openai-compatible", "whisper-cli"] as const;
export type VoiceProvider = (typeof VOICE_PROVIDERS)[number];
export const VOICE_MODES = ["hold", "toggle"] as const;
export type VoiceMode = (typeof VOICE_MODES)[number];

export const voiceLanguageSchema = z.string().trim().regex(/^(auto|[a-z]{2,3}(-[A-Za-z0-9]{2,8})?)$/, "Enter a language tag such as en or pt-BR");
export const voiceEndpointSchema = z.string().trim().max(2048).refine((value) => {
  if (!value) return true;
  const url = URL.parse(value);
  return url !== null && /^https?:\/\//i.test(value) && !url.username && !url.password && !/[?#]/.test(value);
}, "Enter an HTTP or HTTPS base URL without credentials, query, or fragment");
export const voiceKeySchema = z.string().trim().max(512).regex(/^[\x21-\x7e]*$/, "The voice key must contain visible ASCII characters only");

export const transcribeVoiceQuerySchema = z.object({
  mime: z.enum(VOICE_MIME_TYPES),
  durationMs: z.string().regex(/^\d+$/).transform(Number).pipe(z.number().int().min(1).max(VOICE_MAX_SECONDS * 1000)).optional(),
  language: voiceLanguageSchema.optional(),
}).strict();
export type TranscribeVoiceQuery = z.infer<typeof transcribeVoiceQuerySchema>;

export const VOICE_SPEAK_MAX_CHARS = 4000;
export const speakVoiceSchema = z.object({ text: z.string().trim().min(1).max(VOICE_SPEAK_MAX_CHARS), format: z.enum(["mp3", "wav"]).optional() }).strict();
export type SpeakVoiceRequest = z.infer<typeof speakVoiceSchema>;

export interface VoiceTranscript {
  text: string;
  provider: VoiceProvider;
}

export const MAX_MESSAGE_CHARS = 100_000;

/**
 * The request header that makes a mutating call safe to repeat: the same key and body
 * replays the first answer instead of running again (server/idempotency.ts). In memory
 * only, so it covers a retry within a few minutes, not a restart.
 */
export const IDEMPOTENCY_KEY_HEADER = "idempotency-key";

export const openWorkspaceSchema = z.object({ path: z.string().min(1).max(4096) });
export const worktreeCreateSchema = z.object({
  name: z.string().trim().min(1).max(64),
  base: z.string().trim().min(1).max(256),
  /** Run the project's trusted `awui.yml` setup command in the new tree (never automatic). */
  setup: z.boolean().optional(),
});
/** Trust one version of a project's `awui.yml`, named by the hash the picker was shown. */
export const projectConfigTrustSchema = z.object({ hash: z.string().regex(/^[0-9a-f]{16}$/) });
/**
 * Opening one terminal (P3): locally unless `computer` names a linked computer, in which
 * case `computerCwd` is where it runs there, resolved through that computer's own folder
 * grant. The two go together, and every spawn detail beyond them stays the machine's own —
 * no command, shell, or env field exists at all. `clientRequestId` is one stable id for a
 * retried open, so the target reuses the shell instead of starting a second one.
 */
export const terminalCreateSchema = z
  .object({
    cols: z.number().int().min(10).max(400).default(100),
    rows: z.number().int().min(4).max(120).default(30),
    /** A linked computer's id from GET /api/computers; absent means this machine. */
    computer: z.string().regex(/^[A-Za-z0-9._-]{1,64}$/).optional(),
    /** The cwd on that computer, an existing folder inside its granted folders. */
    computerCwd: z.string().trim().min(1).max(4096).refine((value) => !/[\u0000\n\r]/.test(value)).optional(),
    /** One retried open's stable id (8-128 letters, digits, `_ . : -`). */
    clientRequestId: z.string().min(8).max(128).regex(/^[A-Za-z0-9._:-]+$/).optional(),
  })
  .strict()
  .refine((value) => (value.computer === undefined) === (value.computerCwd === undefined), { message: "computer and computerCwd go together" })
  .refine((value) => value.clientRequestId === undefined || value.computer !== undefined, { message: "clientRequestId goes with computer" });
/** Resizing one terminal: no computer fields, the terminal's id already says which machine it is on. */
export const terminalResizeSchema = z.object({ cols: z.number().int().min(10).max(400), rows: z.number().int().min(4).max(120) }).strict();
export { TERMINAL_WRITE_MAX } from "./terminal-limits.js";
export const terminalWriteSchema = z.object({ data: z.string().max(TERMINAL_WRITE_MAX) });
export const htmlRenderPreviewSchema = z.object({ theme: z.record(z.string().regex(/^--[a-z0-9-]+$/), z.string().max(1000).refine((value) => !/[;{}]/.test(value))).refine((value) => Object.keys(value).length <= 32), appearance: z.enum(["light", "dark"]),
  /** The whole page at a client's own frame width (CSS pixels), for a client that draws the picture itself; without it, the fixed desktop window. */
  width: z.number().int().min(200).max(2000).optional(),
  /** That client's screen pixels per CSS pixel. */
  scale: z.number().min(1).max(3).optional() });
export type HtmlRenderPreviewInput = z.infer<typeof htmlRenderPreviewSchema>;
export const gitHubPrSchema = z.object({ base: z.string().trim().min(1).max(120), title: z.string().trim().min(1).max(200), body: z.string().max(20_000).default("") });
/** Ask the chat's own agent to draft a pull request for its project's branch against `base` (the panel's target branch). */
export const prDraftSchema = z.object({ base: z.string().trim().min(1).max(120).regex(/^[^\s~^:?*[\\]+$/, "Not a branch name") }).strict();
/** A drafted pull request: it only fills the GitHub panel's form, nothing is created or pushed. */
export interface PrDraft {
  title: string;
  body: string;
  /** Which harness and model wrote it, for the panel's "Written by" line. */
  writer: { harness: string; harnessName: string; model: string | null };
  /** The ref the diff was taken against, or null when none was found and only the conversation was used. */
  base: string | null;
  /** The diff was longer than the writer was given. */
  diffCut: boolean;
}
/** A managed checkout of an existing pull request: its number and the task name. */
export const prCheckoutSchema = z.object({ pr: z.number().int().min(1).max(99_999), name: z.string().trim().min(1).max(64) });
/** Stack a new PR above #above (that PR's head branch becomes the target), or start a stack on an explicit base. */
export const prStackCreateSchema = z.object({
  above: z.number().int().min(1).max(99_999).optional(),
  base: z.string().trim().min(1).max(120).optional(),
  title: z.string().trim().min(1).max(200),
  body: z.string().max(20_000).default(""),
  /** Push the checked-out branch to origin first: one deliberate action, never automatic. */
  push: z.boolean().default(false),
}).refine((input) => input.above !== undefined || input.base !== undefined, { message: "A stacked pull request needs the PR to stack above, or an explicit base branch" });
/** Merge a stack bottom-up; optionally archive the managed checkouts whose PRs merged. */
export const prStackMergeSchema = z.object({ archive: z.boolean().default(false) });
/** The most runs one comparison starts: each is a worktree and a live agent. */
export const MAX_COMPARE_CHOICES = 8;
/** One prompt to several runs. A run is an agent, a model and a level; any of them may repeat, even all three (how much one setup varies). */
export const compareStartSchema = z.object({
  workspaceId: z.string().min(1).max(128),
  name: z.string().trim().min(1).max(64),
  base: z.string().trim().min(1).max(256),
  prompt: z.string().min(1).max(MAX_MESSAGE_CHARS),
  choices: z.array(z.object({ harnessId: z.string().min(1).max(64), model: z.string().min(1).max(512).optional(), thinkingLevel: z.string().min(1).max(64).optional() }).strict()).min(2).max(MAX_COMPARE_CHOICES),
});
/** Picking a race's winner: mark it, or also put its changes in the project's working tree. */
export const raceWinnerSchema = z.object({ chatId: z.string().min(1).max(128), mode: z.enum(["keep", "apply"]).default("keep") });
/** Cleaning up a race's losers: members whose unmerged branch the user chose to throw away. */
export const raceCleanupSchema = z.object({ discard: z.array(z.string().min(1).max(128)).max(8).default([]) });
/** One file of a race member's worktree, by its path in that worktree. */
export const raceDiffQuery = z.object({ path: z.string().min(1).max(4096) });
/** A person's review of a finished isolated worker's work: apply it into the lead checkout, or discard it. */
export const taskReviewDecisionSchema = z.object({
  decision: z.enum(["apply", "discard"]),
  /** Why: the correction a reviewer leaves, kept on the record (≤2 000 chars). */
  note: z.string().max(2000).default(""),
  /** The project whose lead checkout the work applies into. */
  workspaceId: z.string().min(1).max(128),
});
/** Allow a project's .envrc (direnv allow), within the workspace roots. */
export const direnvAllowSchema = z.object({ workspaceId: z.string().min(1).max(128) });
export const createChatSchema = z.object({
  harnessId: z.string().min(1).max(64),
  workspaceId: z.string().min(1).max(128),
  /** A model picked before the chat existed (the start screen's chip); absent starts on the harness's own default. */
  model: z.string().min(1).max(512).optional(),
  /** A thinking level picked before the chat existed; absent starts on the harness's own default. */
  thinkingLevel: z.string().min(1).max(64).optional(),
  /** A primary-role id picked before the chat existed; the adapter applies it on session creation. */
  agent: z.string().min(1).max(128).optional(),
  /** Start the chat as this bot profile on its own harness: its settings apply and its instructions travel on every send. */
  botId: z.string().min(1).max(64).optional(),
});
export const resumeChatSchema = z.object({
  harnessId: z.string().min(1).max(64),
  workspaceId: z.string().min(1).max(128),
  sessionId: z.string().min(1).max(512),
  /** Resume it even though a herdr pane runs it: a second harness on the same session file, which the user chose. */
  ignoreHerdr: z.boolean().optional(),
  /** Reclaim a handed-off session while resuming it: the handover lock is taken (the user chose to bring it back). */
  reclaim: z.boolean().optional(),
});
/** A herdr pane to show (herdr's ids look like `w1:p2`). */
export const herdrFocusSchema = z.object({ paneId: z.string().regex(/^[A-Za-z0-9:_-]{1,64}$/) });
/** A mention picker's search over a project's files. */
export const fileSearchSchema = z.object({ q: z.string().max(200).default("") });
/** Text search across a project's files (fixed strings, never a regex). */
export const projectSearchSchema = z.object({
  q: z.string().trim().min(2).max(200),
  /** "1": match case. */
  case: z.enum(["0", "1"]).default("0"),
});

/** One line of a project search. */
export interface SearchMatch {
  /** Relative to the project. */
  path: string;
  /** 1-based. */
  line: number;
  /** The line, cut to a few hundred characters around the match. */
  text: string;
}

export interface ProjectSearch {
  matches: SearchMatch[];
  /** More matched than were returned. */
  truncated: boolean;
}

/** Usage across sessions: the last `days` days, by day in the browser's time zone (`tz`, as getTimezoneOffset gives it). */
export const usageReportSchema = z.object({
  days: z.coerce.number().int().min(1).max(365).default(30),
  tz: z.coerce.number().int().min(-840).max(840).default(0),
  /** "1": bypass the report's session cache (the panel's Refresh). */
  refresh: z.enum(["0", "1"]).default("0"),
});

/** Tokens and cost over some calls. */
export interface UsageTotals {
  input: number;
  cachedInput: number;
  cacheWrite: number;
  output: number;
  /** USD over the calls the harness priced (see `unpriced`). */
  cost: number;
  calls: number;
  /** Calls with no price (Claude Code's files price none). */
  unpriced: number;
}

export interface UsageReport {
  days: number;
  /** Epoch ms the range starts at (a local midnight). */
  since: number;
  totals: UsageTotals & { sessions: number };
  /** One per day, oldest first, every day of the range; tokens by harness too, for the chart. */
  byDay: Array<{ day: string; totals: UsageTotals; tokensByHarness: Record<string, number> }>;
  byHarness: Array<{ harnessId: string; totals: UsageTotals; sessions: number }>;
  /** The most-used models, most tokens first. */
  /** One row per model name across harnesses (the panel names no harness per row), with who ran it, most tokens first. */
  byModel: Array<{ model: string; harnesses: string[]; totals: UsageTotals }>;
  /** The sessions that used the most, most first. */
  top: Array<{ session: ProjectSession; totals: UsageTotals }>;
  workspaces: WorkspaceInfo[];
  /** Harnesses whose sessions cannot be read for usage (Hermes keeps no file). */
  unreadable: string[];
  scanned: number;
  total: number;
  truncated: boolean;
}

/** Saved prompts are kept on the server, for every device: at most this many, each at most this long. */
export const MAX_SAVED_PROMPTS = 200;
export const MAX_SAVED_PROMPT_CHARS = 20_000;

/** A prompt to save: a new one, or `id`'s new name and text. `{{blank}}`s in it are filled in when it is used. */
export const savedPromptSchema = z.object({
  id: z.string().min(1).max(64).optional(),
  name: z
    .string()
    .trim()
    .min(1)
    .max(80)
    .refine((v) => !/[\u0000-\u001f]/.test(v), "must be one line"),
  text: z.string().min(1).max(MAX_SAVED_PROMPT_CHARS),
});

export interface SavedPrompt {
  id: string;
  name: string;
  text: string;
  /** Epoch ms. */
  updatedAt: number;
}

/** Agent presets (a name for a harness, model, thinking level and permission mode together) are kept on the server, so atui, the browser and Tern read one list. */
export const MAX_AGENT_PRESETS = 12;
export const MAX_AGENT_PRESET_NAME = 32;

export interface AgentPreset {
  name: string;
  harnessId: string;
  model?: string;
  thinkingLevel?: string;
  /** The harness's own permission mode id, applied once the chat exists. */
  permissionMode?: string;
}

/** The whole list, replaced in one write (names unique, ignoring case, is checked by the store). */
export const agentPresetsSchema = z.object({
  presets: z
    .array(
      z.object({
        name: z.string().trim().min(1).max(MAX_AGENT_PRESET_NAME).refine((v) => !/[\u0000-\u001f]/.test(v), "must be one line"),
        harnessId: z.string().min(1).max(64),
        model: z.string().min(1).max(200).optional(),
        thinkingLevel: z.string().min(1).max(64).optional(),
        permissionMode: z.string().min(1).max(64).optional(),
      }),
    )
    .max(MAX_AGENT_PRESETS),
});

/** A project file for the file viewer: relative to the project (or absolute inside it). */
export const fileViewSchema = z.object({ path: z.string().min(1).max(4096) });

/** A file dropped into a project: its name only; the bytes are the body. */
export const fileUploadSchema = z.object({ name: z.string().min(1).max(120) });

/** A routine's cadence, mirroring shared/routine-schedule.ts. */
export const routineCadenceSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("hourly"), minute: z.number().int().min(0).max(59) }),
  z.object({ kind: z.literal("daily"), hour: z.number().int().min(0).max(23), minute: z.number().int().min(0).max(59) }),
  z.object({ kind: z.literal("weekdays"), hour: z.number().int().min(0).max(23), minute: z.number().int().min(0).max(59) }),
  z.object({ kind: z.literal("weekly"), weekday: z.number().int().min(0).max(6), hour: z.number().int().min(0).max(23), minute: z.number().int().min(0).max(59) }),
  /** Five fields, checked by shared/routine-schedule.ts's cronProblem (a syntax the shape cannot hold). */
  z.object({ kind: z.literal("cron"), expr: z.string().trim().min(1).max(120) }),
  /** One run at an epoch, then nothing further. */
  z.object({ kind: z.literal("once"), at: z.number().int().positive() }),
]);

/** A routine's precheck is one command line; longer than this is a typo, not a guard. */
export const MAX_PRECHECK_CHARS = 500;
/** Why the last slot was skipped or failed, as the list shows it. */
export const MAX_RUN_DETAIL_CHARS = 300;
/** How many runs of a routine's history one read asks for. */
export const MAX_RUNS_READ = 100;

// ---- agent heartbeats -------------------------------------------------------
// An agent-scoped heartbeat is a scheduled prompt routed through the same timer the
// routines run on, owned by the chat whose harness child scheduled it. The owner is
// kept server-side only (harness id plus native session id); no token travels with the
// schedule, and the target chat is the owner's, never one the caller names. The Zod
// schema for the tool call lives with the other orchestration schemas
// (orchestration/tools.ts); these are the wire types every client reads.

/** How often a heartbeat may beat: at least 5 minutes apart, at most once a day. */
export const MIN_HEARTBEAT_INTERVAL_MS = 5 * 60_000;
export const MAX_HEARTBEAT_INTERVAL_MS = 24 * 60 * 60_000;
/** A heartbeat runs at most this many times, so a forgotten one cannot run for ever. */
export const MAX_HEARTBEAT_RUNS = 10_000;

/** What one schedule_heartbeat call spells when it schedules: the shape the store keeps. */
export interface ScheduleHeartbeatInput {
  name: string;
  prompt: string;
  intervalMs: number;
  maxRuns?: number;
}

/** One heartbeat as the Routines dialog and the tool call read it. */
export interface HeartbeatView {
  id: string;
  name: string;
  prompt: string;
  intervalMs: number;
  maxRuns: number;
  runs: number;
  nextRunAt: number | null;
  lastRunAt: number | null;
  lastRunOutcome: RoutineOutcome | null;
  lastRunDetail: string | null;
  halted: string | null;
  cancelledAt: number | null;
  /** `harness:native` of the chat that scheduled this: what the UI marks it agent by. */
  ownerSessionId: string;
}
/** `GET /api/routines/runs`: one routine's history, or every routine's, newest first. */
export const routineRunsQuerySchema = z.object({
  routineId: z.string().min(1).max(64).optional(),
  limit: z.coerce.number().int().min(1).max(MAX_RUNS_READ).default(20),
});

/**
 * A routine's webhook: the sender signs the body with `secret` (HMAC-SHA256, hex) and
 * posts it to `/api/hooks/<routine id>`. An empty secret asks the server to mint one.
 * The filters narrow what counts (a header value, a body path), and a delivery key makes
 * a repeat of the same delivery a no-op.
 */
export const routineHookSchema = z
  .object({
    secret: z.string().trim().max(128).default(""),
    /** Only a request whose header `header` equals `headerValue` counts. Empty = any. */
    header: z.string().trim().max(64).default(""),
    headerValue: z.string().trim().max(200).default(""),
    /** Only a body whose dotted path `path` equals `pathValue` counts. Empty = any. */
    path: z.string().trim().max(200).default(""),
    pathValue: z.string().trim().max(200).default(""),
    /** A body path whose value names the delivery, for dedupe (a header, X-GitHub-Delivery, comes first). */
    dedupePath: z.string().trim().max(200).default(""),
  })
  .strict();
export type RoutineHook = z.infer<typeof routineHookSchema>;

/** What the Routines dialog saves: a prompt on a cadence, in a project, on a harness. */
export const routineSchema = z.object({
  id: z.string().min(1).max(64).optional(),
  name: z.string().trim().min(1).max(80),
  prompt: z.string().trim().min(1).max(MAX_MESSAGE_CHARS),
  harnessId: z.string().min(1).max(64),
  workspaceId: z.string().min(1).max(64),
  cadence: routineCadenceSchema,
  /** A shell command run in the project before a due run; a non-zero exit skips it. Empty = none. */
  precheck: z.string().trim().max(MAX_PRECHECK_CHARS).default(""),
  /** The IANA zone its cadence is read in; empty means this machine's own clock. */
  timezone: z.string().trim().max(64).default(""),
  /** No run after this epoch (checked against the next slot). Null = no expiry. */
  until: z.number().int().positive().nullable().default(null),
  /** Stop after this many runs. Null = no limit. */
  maxRuns: z.number().int().min(1).max(10_000).nullable().default(null),
  /**
   * How late a missed slot may still run: a server that was asleep past this skips it (with
   * the reason) instead of starting the agent on stale work. 0 = no limit.
   */
  graceMinutes: z.number().int().min(0).max(1440).default(0),
  /** A webhook that may start a run of its own; null when the routine only runs on its cadence. */
  hook: routineHookSchema.nullable().default(null),
  /** Run as this bot: its profile, memory, and budget, on the bot's own harness. Null runs as today. */
  botId: z.string().min(1).max(64).nullable().default(null),
  /** Post the prompt into this room instead of opening a chat. Null opens a chat as today. */
  roomId: z.string().min(1).max(64).nullable().default(null),
  enabled: z.boolean().default(true),
});
// What the dialog sends: `enabled` and `id` are optional here and filled in by the
// schema on parse, so a caller need not spell out the defaults.
export type RoutineInput = z.input<typeof routineSchema>;

/**
 * How a routine's run ended, in the order it becomes known: "launched" while its chat
 * runs, then "posted" (the agent had something to say) or "quiet" (nothing worth a
 * note), or "failed"; a precheck that said "nothing to do" skips it.
 */
export type RoutineOutcome = "launched" | "skipped" | "failed" | "posted" | "quiet";

/** A saved routine: its input, plus the id, the times, and the last outcome the server keeps. */
export interface Routine extends Omit<RoutineInput, "enabled" | "precheck" | "timezone" | "until" | "maxRuns" | "graceMinutes" | "hook"> {
  id: string;
  enabled: boolean;
  precheck: string;
  hook: RoutineHook | null;
  timezone: string;
  until: number | null;
  maxRuns: number | null;
  graceMinutes: number;
  /** Null when it has no further run: a one-off that ran, or one that expired or hit its cap. */
  nextRunAt: number | null;
  /** Why it stopped for good (its expiry, or its run cap), in the list's words; null while it runs. */
  halted: string | null;
  /** How many runs it has had (a run the precheck skipped counts: its slot was used). */
  runs: number;
  lastRunAt: number | null;
  /** Null before the first run (or from a file written before outcomes were kept). */
  lastRunOutcome: RoutineOutcome | null;
  /** The exit code or reason behind a skip, bounded; null when there is nothing to say. */
  lastRunDetail: string | null;
}

/**
 * One run of a routine: the record the list keeps so a run can be read after its chat is
 * gone (and so the session it opened is recognized as the routine's, not the user's).
 * Written when the run starts (outcome "launched") and again when it ends.
 */
export interface RoutineRun {
  id: string;
  routineId: string;
  /** The routine's name when it ran, for a record read after the routine was deleted. */
  name: string;
  startedAt: number;
  /** Null while the run is going. */
  endedAt: number | null;
  outcome: RoutineOutcome;
  /** What was said, or why it skipped or failed: one bounded line. */
  detail: string | null;
  /** The chat the run opened, while this process has it live. */
  chatId: string | null;
  /** `harness:native` once the harness assigned one: what hides it from the session list. */
  sessionId: string | null;
}

export interface FileView {
  /** Relative to the project, with forward slashes. */
  path: string;
  /** Bytes on disk. */
  size: number;
  /** Its text, or null for a binary file. */
  text: string | null;
  binary: boolean;
  /** Only the first part was read (the viewer says so). */
  truncated: boolean;
  /** Lines in `text`. */
  lines: number;
}

/** Search every chat: the words to find (all of them, in one message), and optionally one harness. */
export const sessionBrowserSchema = z.object({
  q: z.string().trim().max(200).optional(),
  harnessId: z.string().min(1).max(64).optional(),
  workspaceId: z.string().min(1).max(128).optional(),
  status: z.enum(["all", "needs", "working", "settled", "snoozed", "archived"]).optional(),
  age: z.enum(["all", "today", "week", "month", "older"]).optional(),
});

export const chatSearchSchema = z.object({
  q: z.string().trim().min(2).max(200),
  harnessId: z.string().min(1).max(64).optional(),
});

/** Where in a chat the words were found. */
export type ChatSearchKind = "title" | "prompt" | "answer" | "tool";

export interface ChatSearchHit {
  kind: ChatSearchKind;
  /** The prompt it belongs to, 1-based; null for the title. */
  turn: number | null;
  /** The text around the match, whitespace collapsed, cut to a couple of hundred characters. */
  snippet: string;
  /** Each matched word in the snippet, as [start, end) offsets. */
  ranges: Array<[number, number]>;
}

export interface ChatSearchResult {
  session: ProjectSession;
  /** The first few hits, in the chat's order (the title first). */
  hits: ChatSearchHit[];
  /** Hits in this chat beyond those. */
  more: number;
  /** A title alone can be the only evidence: no readable transcript, so content must not be claimed. */
  contentAvailable?: boolean;
}

export interface ChatSearch {
  results: ChatSearchResult[];
  /** The projects the results' sessions belong to. */
  workspaces: WorkspaceInfo[];
  /** Sessions read, of those there are; a search that ran out of time or hits says so. */
  scanned: number;
  total: number;
  truncated: boolean;
  /** No transcript could be read without starting a harness; the search is a title's, not an absence of those words. */
  titularOnly: number;
  /** Transcript reads failed; named separately from a harness that offers no transcript reader. */
  failed: number;
  /** Sessions whose prompts, replies, or tool targets were actually searched. */
  content: number;
}

/** A chat's whole queue, to replace what the harness holds (an edited or removed queued message). */
export const queueSchema = z.object({
  steering: z.array(z.string().min(1).max(MAX_MESSAGE_CHARS)).max(20),
  followUp: z.array(z.string().min(1).max(MAX_MESSAGE_CHARS)).max(20),
});
/** One session's last exchange, for a history picker's preview. */
export const sessionPreviewSchema = z.object({
  harnessId: z.string().min(1).max(64),
  workspaceId: z.string().min(1).max(128),
  sessionId: z.string().min(1).max(512),
});
/** A session to resume from a terminal, outside awui ("Copy resume command"). */
export const resumeCommandSchema = sessionPreviewSchema;

/** The shell line that resumes a session in its harness's own CLI. */
export interface ResumeCommand {
  /** `cd <project> && claude --resume <id>`, quoted for a POSIX shell or fish. */
  command: string;
  /** awui has the session open: closing it here first keeps one writer on the session. */
  live: boolean;
  /**
   * A previous handover recorded exactly this line: the session is locked against a
   * resume here until it is reclaimed (which one send does). Absent without one.
   */
  held?: true;
}

/** Reclaiming a handed-off session (POST /api/sessions/reclaim) or one lock too many: answers with the line the handover held. */
export interface HandoverReclaim {
  command: string | null;
  live: boolean;
}

/** What a history picker or a hover card shows of a session: its last prompt and answer, cut short. */
export interface SessionPreview {
  prompt: string | null;
  answer: string | null;
  /** User turns in the session. */
  turns: number;
  /** The model of its last answer, where the transcript names one. */
  model: string | null;
  /** Files its edits and writes changed, relative to the project, newest last (at most 8). */
  files: string[];
}

/** Branch the chat after its Nth user turn (1-based). */
export const forkChatSchema = z.object({
  through: z.number().int().min(1).max(10_000),
});
/** One branch of a session's tree: a path from its first prompt to a leaf, as a Pi-family session file keeps them. */
export interface BranchInfo {
  /** The leaf entry the branch ends on: what a fork of it is asked for. */
  leafId: string;
  /** The branch the chat is on now (the file's last entry is its leaf). */
  active: boolean;
  /** Prompts on the path. */
  turns: number;
  /** How many of those prompts the active branch shares from the start. */
  shared: number;
  /** The prompt that tells it from the active branch (the first they differ at), else its last one: one line, bounded. */
  prompt: string;
  /** How the agent's reply after that prompt opens on this path: one line, bounded; absent when there is none. It is what tells two paths apart that share every prompt. */
  answer?: string;
  /** When the path's last entry was written (epoch ms), when the file says. */
  at?: number;
}
/** Continue a branch of the session's tree in a session of its own. */
export const branchChatSchema = z.object({ leafId: z.string().min(1).max(200) });
/** Replace user turn `turn` (1-based, as fork counts) and everything after it with a new prompt, in place. */
/** Continue this chat in another harness: transcript seed plus an optional first prompt. */
/** A chain runs at most this many steps. */
export const MAX_CHAIN_STEPS = 10;

/**
 * A step a chat runs once its run settles on its own, kept by the server so
 * it happens with no browser open: send a message (a new run), or hand the
 * chat off to another harness (the rest of the chain goes with it).
 */
export type ChainStep = { id: string } & ({ kind: "send"; text: string } | { kind: "handoff"; harness: string; prompt?: string });

const chainStepSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("send"), text: z.string().trim().min(1).max(MAX_MESSAGE_CHARS) }),
  z.object({ kind: z.literal("handoff"), harness: z.string().min(1).max(64), prompt: z.string().max(MAX_MESSAGE_CHARS).optional() }),
]);

/** A chat's whole chain, replaced; `resume` lets a paused one go on. */
/** A usage-limit continuation: when to send "continue", or null to call it off. */
export const continueAtSchema = z.object({ at: z.number().int().nullable() });

export const chainSchema = z.object({
  steps: z.array(chainStepSchema).max(MAX_CHAIN_STEPS),
  resume: z.boolean().optional(),
});

export const handoffSchema = z.object({
  harness: z.string().min(1).max(64),
  through: z.number().int().min(1).max(10_000).optional(),
  prompt: z.string().max(MAX_MESSAGE_CHARS).optional(),
  /** Absent: copy where the target can, else summary (today's behaviour; a chain step uses this). */
  how: z.enum(["copy", "summary"]).optional(),
  /** With a copy: every turn (as it is), not the first and latest ten. Clients always send it with a copy; absent keeps the compact copy. */
  whole: z.boolean().optional(),
  /** The target's model, set before its first message runs. */
  model: z.string().min(1).max(512).optional(),
  /** Only with a summary (400 `writer_needs_summary` otherwise). {} = the server's default writer. Accepted now and not used yet. */
  writer: z.object({ harness: z.string().min(1).max(64).optional(), model: z.string().min(1).max(512).optional() }).strict().optional(),
});
/** What a handoff did: the new chat, and how it got the conversation. */
export interface HandoffResult {
  /** The new chat's id, also at the top level because a retry's replay keeps only these fields and the client then reads the chat by it. */
  chatId: string;
  snapshot: ChatSnapshot;
  how: HandoffDone;
  /** Turns carried over, copied or summarised (the older ones a summary folds into a line count too). */
  turns: number;
  writer?: { harness: string; model: string | null };
  /** Why a requested written summary fell back to awui's own. */
  fallback: string | null;
}
/** Image types both harnesses and the major providers accept. */
export const IMAGE_MIME_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"] as const;
export type ImageMimeType = (typeof IMAGE_MIME_TYPES)[number];
export const MAX_IMAGES = 8;
/** Per pasted original kept for the agent's read tool. */
export const MAX_IMAGE_BYTES = 20 * 1024 * 1024;
/** Pi's inline-image limit: encoded base64, not decoded bytes. */
export const MAX_INLINE_IMAGE_BASE64 = Math.floor(4.5 * 1024 * 1024);
export const MAX_IMAGE_SIDE = 2000;

/** A pasted, dropped, or picked image, base64-encoded. The server keeps the file and may also send it inline. */
export interface ImageAttachment {
  mimeType: ImageMimeType;
  data: string;
}

export const imageAttachmentSchema = z.object({
  mimeType: z.enum(IMAGE_MIME_TYPES),
  data: z
    .string()
    .min(8)
    .max(Math.ceil(MAX_IMAGE_BYTES / 3) * 4)
    .regex(/^[A-Za-z0-9+/]+={0,2}$/, "not base64"),
});

/** A big text blob pasted into the composer, parked server-side as a file the agent can read. */
export const MAX_PASTE_BYTES = 1024 * 1024;

export interface PasteAttachment {
  id: string;
  path: string;
  bytes: number;
  lines: number;
}

/** The client may only reference a paste the server issued (id); the path is server-owned. */
export const pasteRefSchema = z.object({ id: z.string().regex(/^[A-Za-z0-9_-]{8,40}$/) });

export const uploadPasteSchema = z.object({
  text: z.string().min(1).max(MAX_PASTE_BYTES),
});

export const rewindSchema = z.object({
  turn: z.number().int().min(1).max(10_000),
  text: z.string().min(1).max(MAX_MESSAGE_CHARS),
  images: z.array(imageAttachmentSchema).max(MAX_IMAGES).default([]),
});
export const sendMessageSchema = z.object({
  // Text stays required with images: some providers reject an empty text block.
  text: z.string().min(1).max(MAX_MESSAGE_CHARS),
  images: z.array(imageAttachmentSchema).max(MAX_IMAGES).default([]),
  attachments: z.array(pasteRefSchema).max(4).default([]),
  mode: z.enum(["normal", "steer", "followUp", "stopAndSend"]).default("normal"),
  /** Compact the context first, then send (a normal send while idle). */
  compactFirst: z.boolean().optional(),
});
/**
 * Open a side chat: ask a new question (about one turn, when `turn` is set), name one of this
 * parent's side chats, or name nothing to reopen the most recently used one. Every other
 * combination is refused, so a typo cannot create a chat nobody meant to start.
 */
export const sideThreadSchema = z
  .object({
    /** The turn scope (Ask about this turn); a question's turn, never an open's. */
    turn: z.number().int().min(1).max(10_000).optional(),
    question: z.string().trim().min(1).max(MAX_OPINION_ASK_CHARS).optional(),
    /** A side chat of this parent, by its durable id; exclusive with a turn and a question. */
    sideId: z.string().min(1).max(64).optional(),
    /** Who answers a new question: another harness than the parent's. The chat's text then goes to it, so only a person's pick sets it. */
    harnessId: z.string().min(1).max(64).optional(),
    /** The model and level a new side chat starts on; absent copies the parent's (or, in another harness, takes its default). An empty level is the model's own. */
    model: z.string().min(1).max(512).optional(),
    thinkingLevel: z.string().max(64).optional(),
    /** Pictures and parked pastes sent with a new question, as a message carries them. The pastes are the parent chat's. */
    images: z.array(imageAttachmentSchema).max(MAX_IMAGES).optional(),
    attachments: z.array(pasteRefSchema).max(4).optional(),
  })
  .strict();

export const patchConfigSchema = z
  .object({
    model: z.string().min(1).max(512).optional(),
    thinkingLevel: z.string().max(32).optional(),
    permissionMode: z.string().min(1).max(64).optional(),
    agent: z.string().min(1).max(128).optional(),
  })
  .refine((v) => v.model !== undefined || v.thinkingLevel !== undefined || v.permissionMode !== undefined || v.agent !== undefined, {
    message: "empty patch",
  });
/** A chat's settings change: model, primary agent, and thinking only while idle; permission mode at any time. */
export type ConfigPatch = { model?: string; thinkingLevel?: string; permissionMode?: string; agent?: string };

/** A comment's line pin: a path inside the project, the side, the file line, and the line's hash. */
const reviewAnchorSchema = z.object({
  path: z
    .string()
    .min(1)
    .max(1024)
    .regex(/^(?!\/)(?!.*(^|\/)\.\.(\/|$)).+/, "A workspace-relative path with no .."),
  side: z.enum(["add", "del", "ctx"]),
  line: z.number().int().min(1).max(1_000_000).nullable(),
  hash: z.string().regex(/^[0-9a-f]{8}$/),
  text: z.string().max(MAX_REVIEW_LINE_CHARS),
});
export const createThreadSchema = z.object({ anchor: reviewAnchorSchema, text: z.string().trim().min(1).max(MAX_REVIEW_NOTE_CHARS) });
export const replySchema = z.object({ text: z.string().trim().min(1).max(MAX_REVIEW_NOTE_CHARS) });
export const threadStatusSchema = z.object({ status: z.enum(["open", "resolved"]) });
/** Line moves one client's reconciliation pass found: the anchor's hash matched at another line. */
export const reanchorSchema = z.object({
  moves: z
    .array(z.object({ id: z.string().uuid(), line: z.number().int().min(1).max(1_000_000) }))
    .max(MAX_REANCHOR_MOVES),
});
/**
 * Send the chat's open threads as one prompt. `stale` names the threads whose line
 * no longer matches this client's diffs: the server composes the prompt, so the
 * client has to say which pins it could not find (the prompt says so beside them).
 */
export const sendThreadsSchema = z.object({
  target: z.discriminatedUnion("kind", [
    z.object({ kind: z.literal("chat"), chatId: z.string().min(1).max(256) }),
    z.object({ kind: z.literal("new"), harnessId: z.string().min(1).max(64) }),
  ]),
  mode: z.enum(["normal", "followUp"]).optional(),
  stale: z.array(z.string().uuid()).max(MAX_REVIEW_THREADS_PER_CHAT).default([]),
});
export const renameSchema = z.object({ name: z.string().trim().min(1).max(200) });
export const pushSubscriptionSchema = z.object({ endpoint: z.string().url().max(2048) });
export const pushTestSchema = z.object({ endpoint: z.string().url().max(2048).optional() });
/** A web client's presence report: which chat or room this tab shows, and whether the user visibly sees it. */
export const presenceSchema = z
  .object({
    clientId: z.string().min(1).max(64),
    chatId: z.string().max(128).nullable().optional(),
    roomId: z.string().max(128).nullable().optional(),
    visible: z.boolean(),
    focused: z.boolean(),
  })
  .refine((v) => v.chatId == null || v.roomId == null, { message: "one target at a time" });
export type PresenceReport = z.infer<typeof presenceSchema>;

export const restoreSchema = z.object({
  /** The files to put back: some or all of what the preview listed. */
  paths: z.array(z.string().min(1).max(4096)).min(1).max(5000),
});
export const putBackSchema = z.object({
  tree: z.string().regex(/^[0-9a-f]{40}([0-9a-f]{24})?$/),
  paths: z.array(z.string().min(1).max(4096)).min(1).max(5000).optional(),
});

export const RUN_SHELLS = ["bash", "sh", "zsh", "fish"] as const;
export type RunShell = (typeof RUN_SHELLS)[number];
/** Run one command line from a shell code block, in the chat's project folder. */
export const runCommandSchema = z.object({
  command: z
    .string()
    .trim()
    .min(1)
    .max(4000)
    .refine((c) => !c.includes("\n"), "One line only"),
  shell: z.enum(RUN_SHELLS).default("bash"),
});

/** Files for a git action: relative to the project, and only ones its status lists. */
export const gitPathsSchema = z.object({ paths: z.array(z.string().min(1).max(4096)).min(1).max(200) });

/** A commit message; the commit takes whatever is staged. */
export const gitCommitSchema = z.object({ message: z.string().trim().min(1).max(4000) });

export interface RunResult {
  /** Null when the shell could not start or a signal ended it. */
  exitCode: number | null;
  /** Standard output and error, interleaved as they came. */
  output: string;
  truncated: boolean;
  timedOut: boolean;
  durationMs: number;
}

/** Pin or archive a session; pinning unarchives it and archiving unpins it. */
/** The fields of a mark change, shared by one session and by a whole selection. */
const markChangeShape = {
  pinned: z.boolean().optional(),
  archived: z.boolean().optional(),
  settled: z.boolean().optional(),
  snoozedUntil: z.number().int().positive().max(8_640_000_000_000_000).nullable().optional(),
  /** Set exactly these marks, clearing the rest (an undo). */
  replace: z.boolean().optional(),
  unread: z.boolean().optional(),
};

/** False for a body that changes nothing: nothing to apply, nothing to undo. */
const hasMark = (v: { pinned?: unknown; archived?: unknown; settled?: unknown; snoozedUntil?: unknown; unread?: unknown; replace?: unknown }): boolean =>
  v.replace === true || v.pinned !== undefined || v.archived !== undefined || v.settled !== undefined || v.snoozedUntil !== undefined || v.unread !== undefined;

/**
 * A mark only the server sets: the hibernation scheduler's `parked`, how a session began,
 * and the bot it belongs to. The marks route takes none of them, so a client that could
 * set one could hide a live chat's harness, claim an origin, or tag a session with a bot
 * that is not its own.
 */
export const SERVER_MARK_KEYS = ["parked", "origin", "bot"] as const;

/** The server-only mark a request names, if any: the marks routes refuse it instead of stripping it. */
export const serverMarkKeyIn = (raw: unknown): (typeof SERVER_MARK_KEYS)[number] | undefined =>
  raw && typeof raw === "object" ? SERVER_MARK_KEYS.find((key) => key in raw) : undefined;

/** Pin or archive a session; pinning unarchives it and archiving unpins it. */
export const sessionMarkSchema = z.object({ sessionId: z.string().min(1).max(512), ...markChangeShape }).refine(hasMark, { message: "empty mark" });

/** The same change for a selection, applied with one write. */
export const sessionBulkMarkSchema = z.object({ ids: z.array(z.string().min(1).max(512)).min(1).max(500), ...markChangeShape }).refine(hasMark, { message: "empty mark" });

/** The marks a session can carry, as the server keeps them. */
/** A project's sessions in a hand-made order, for one harness: the whole list, first to last. */
export const sessionOrderSchema = z.object({
  harnessId: z.string().min(1).max(64),
  workspaceId: z.string().min(1).max(64),
  ids: z.array(z.string().min(1).max(512)).max(500),
});

export interface SessionMarkState {
  pinned?: true;
  archived?: true;
  settled?: true;
  snoozedUntil?: number;
  unread?: true;
  /** The server hibernated this chat's harness child: the session id is intact, opening it resumes the same native session. */
  parked?: true;
  /**
   * A person ran a turn in this session through this server (server-set only): the unified
   * sidebar lists it. Sessions only found on disk are browsed (Ctrl+Shift+H), not listed.
   */
  inbox?: true;
}
export const compactSchema = z.object({ instructions: z.string().max(10_000).optional() });
/** A denial may explain the correction the agent should make. It is never a second implicit approval. */
export const MAX_DENIAL_REASON_CHARS = 4_000;
export const answerSchema = z.object({ answer: interactionAnswerSchema, denialReason: z.string().trim().min(1).max(MAX_DENIAL_REASON_CHARS).optional() }).strict();
export const roomAnswerSchema = answerSchema;

/**
 * One orchestration tool call from a chat's harness child: the tool's name and the
 * arguments the model produced. The per-tool schema lives in orchestration/tools.ts,
 * which validates `args`; this checks only the envelope.
 */
export const htmlRenderActionThemeSchema = z.object({
  appearance: z.enum(["dark", "light"]),
  variables: z.record(z.string().regex(/^--(?:bg|surface|surface-2|border|text|text-2|muted|accent|accent-fg|accent-hover|link|danger|warn|ok|info|orange|thinking|font-sans|font-mono)$/), z.string().max(128)),
}).strict();
const actionWithTheme = { theme: htmlRenderActionThemeSchema.optional() };

export const renderActionSchema = z.discriminatedUnion("action", [
  z.object({ ...actionWithTheme, action: z.literal("snapshot"), renderId: z.string().regex(/^[0-9a-f]{32}$/), selector: z.string().trim().min(1).max(512).optional() }).strict(),
  z.object({ action: z.literal("click"), renderId: z.string().regex(/^[0-9a-f]{32}$/), selector: z.string().trim().min(1).max(512) }).strict(),  z.object({ action: z.literal("fill"), renderId: z.string().regex(/^[0-9a-f]{32}$/), selector: z.string().trim().min(1).max(512), value: z.string().max(4096) }).strict(),
  z.object({ action: z.literal("scroll"), renderId: z.string().regex(/^[0-9a-f]{32}$/), amount: z.number().int().min(-10000).max(10000) }).strict(),
  z.object({ ...actionWithTheme, action: z.literal("screenshot"), renderId: z.string().regex(/^[0-9a-f]{32}$/) }).strict(),
  z.object({ action: z.literal("close"), renderId: z.string().regex(/^[0-9a-f]{32}$/) }).strict(),
]);

export type RenderAction = z.infer<typeof renderActionSchema>;

/** One render tool call from a chat's harness child: the tool's name and its arguments. */
export const renderCallSchema = z.object({ tool: z.enum([RENDER_TOOL_NAME, BROWSER_ACTION_TOOL_NAME]), args: z.unknown().optional() }).strict();
/** The render_html tool's arguments; height is clamped and the page stored by the server. */
export const renderHtmlArgsSchema = z.object({ html: z.string().default(""), title: z.string().optional(), height: z.number().finite().optional() });

export const orchCallSchema = z.object({ tool: z.string().min(1).max(64), args: z.unknown().optional() }).strict();

export type OauthAccountChoice = {
  provider: string;
  index: number;
  /** The harness's provider-local id, not email/token/secret. */
  id: string;
  supported: boolean;
  current?: boolean;
};
export const accountSelectionSchema = z.object({ id: z.string().regex(/^[\w-]+:[0-9]{1,2}$/i).max(65) }).strict();


export interface PrWatchView {
  url: string;
  title: string;
  state: string;
  isDraft: boolean;
  checks: Array<{ name: string; state: string; link: string | null }>;
  failingRuns: Array<{ name: string; runId: string | null }>;
  reviewExcerpts: string[];
  /** How many owner-scoped activity prompts have been delivered; baseline registration never wakes. */
  deliveredCount: number;
}

export const prUrlSchema = z.string().url().max(2048).refine((value) => /^https:\/\/[^\s]+\/pull\/[0-9]{1,18}\/?$/.test(value), "a GitHub pull-request HTTPS URL");
export const prWatchSchema = z.object({ url: prUrlSchema }).strict();
export const prUnwatchSchema = prWatchSchema;
export const prRepairSchema = prWatchSchema.extend({ harnessId: z.string().min(1).max(64).optional() });
export type PrRepairInput = z.infer<typeof prRepairSchema>;

export const prTourRequestSchema = z.object({ pr: z.coerce.number().int().min(1).max(99_999), regenerate: z.enum(["true", "false"]).default("false").transform((value) => value === "true") }).strict();

export type { CodeBucket } from "./breakdown.js";
import type { CodeBucket } from "./breakdown.js";
export type TourFile = { path: string; bucket: CodeBucket; diff: ToolDiff | null; note?: string };
export type Tour = { pr: number; title: string; files: TourFile[]; head: string; truncated: boolean };

export type SendMode = z.infer<typeof sendMessageSchema>["mode"];

/** One configured delegation role as the Rust executor defines it (`orchestration.roles`). Unset optional fields stay unset. */
export interface DelegationRoleSettings {
  /** Stable id chosen in Settings and supplied as a delegation's `role`. */
  id: string;
  /** The description a delegating agent reads when choosing the role. */
  route: string;
  /** Extra instructions; empty is none. */
  prompt?: string;
  /** The execution contract: a read-only child is refused where the selected harness cannot open one. */
  access?: "read-only" | "write";
  isolation?: "none" | "worktree";
  harness?: string | null;
  model?: string | null;
  thinkingLevel?: string | null;
  fallbackHarness?: string | null;
  maxPerTask?: number;
  maxConcurrent?: number;
  maxPerSession?: number;
  maxDepth?: number;
}

export type DelegationRolePatch = DelegationRoleSettings;

/** Strict checking for the editor's fields; preserved execution-only fields still pass the saved-config validator. */
export const delegationRolePatchSchema = z.object({
  id: z.string().trim().regex(/^[a-z][a-z0-9-]{0,63}$/),
  route: z.string().trim().min(1).max(2_000),
  prompt: z.string().trim().max(16_000).optional(),
  access: z.enum(["read-only", "write"]).optional(),
  isolation: z.enum(["none", "worktree"]).optional(),
  harness: z.string().trim().regex(/^[a-z0-9][a-z0-9-]{0,63}$/).nullable().optional(),
  model: z.string().trim().min(1).max(512).regex(/^\S+$/, "must be a model key without spaces").nullable().optional(),
  thinkingLevel: z.string().trim().min(1).max(64).nullable().optional(),
  fallbackHarness: z.string().trim().regex(/^[a-z0-9][a-z0-9-]{0,63}$/).nullable().optional(),
  maxPerTask: z.number().int().min(1).max(64).optional(),
  maxConcurrent: z.number().int().min(1).max(64).optional(),
  maxPerSession: z.number().int().min(1).max(500).optional(),
  maxDepth: z.number().int().min(0).max(4).optional(),
}).strict();

export const MAX_FALLBACK_ENTRIES = 32;
export const MAX_FALLBACK_HOPS = 16;

const fallbackEntrySchema = z.object({
  harness: z.string().trim().min(1).max(64).regex(/^[a-z0-9][a-z0-9-]*$/),
  model: z.string().trim().min(1).max(512).optional(),
  thinking: z.string().trim().min(1).max(128).optional(),
}).strict();

export const fallbacksSchema = z.object({
  chain: z.array(fallbackEntrySchema).max(MAX_FALLBACK_ENTRIES).default([]),
  how: z.enum(["copy", "summary"]).default("summary"),
  on_limit: z.enum(["handoff", "wait", "ask"]).default("ask"),
  max_hops: z.number().int().min(0).max(MAX_FALLBACK_HOPS).default(2),
}).strict();

export type FallbackSettings = z.output<typeof fallbacksSchema>;
export type FallbackEntry = z.output<typeof fallbackEntrySchema>;
export const fallbackAnswerSchema = z.object({
  id: z.string().min(1).max(512),
  action: z.enum(["handoff", "wait"]),
}).strict();

/** config.yml's settings as the Settings dialog shows them; the password itself never leaves the server. */
export interface ServerSettingsValues {
  fallbacks: FallbackSettings;
  port: number;
  host: "127.0.0.1" | "0.0.0.0";
  /** Sign-in name for other devices ("" when none is set). */
  username: string;
  /** A sign-in password is set (in config.yml, or by `npm run set-password`). */
  hasPassword: boolean;
  workspaceRoots: string[];
  allowedHosts: string[];
  allowedTailscaleUsers: string[];
  /** Shared look for every device; null theme lets a theme.yml decide, null scale is 100%. */
  theme: ThemeChoice | null;
  /** config.yml's `theme_scheme`: the library theme `base16` uses; null is theme.yml. */
  themeScheme: string | null;
  textScale: number | null;
  /** null is comfortable. */
  chatWidth: ChatWidth | null;
  /** null is comfortable. */
  density: Density | null;
  /** null is separated. */
  sidebarStyle: SidebarStyle | null;
  /** null is cards. */
  toolStyle: ToolStyle | null;
  /** null is auto. */
  /** A device's own "Unified sessions" switch wins over it. */
  sidebarLayout: SidebarLayout | null;
  statusPlace: StatusPlace | null;
  /** While the agent works, Enter steers (null) or queues for after this run. */
  followupMode: FollowupMode | null;
  /** Continue interrupted runs when their sessions are reopened after a server restart. */
  autoResume: boolean;
  /** Suggest the next prompt in the empty composer after a run (config.yml's `prompt_suggestions`). */
  promptSuggestions: boolean;
  /** Compare draws models by score and price, from Stencil's public catalogue (config.yml's `model_scores`). */
  modelScores: boolean;
  /** null is the bundled font. */
  font: UiFont | null;
  autocollapseSidebar: boolean;
  /** Show the bar under the conversation (connection, harness, model, folder, version). */
  showStatusBar: boolean;
  /** Work with herdr: mark the sessions open in its panes, and let atui report to them. */
  herdr: boolean;
  /** Agents may delegate work to other agent chats (config.yml's `orchestration.enabled`). */
  orchestrationEnabled: boolean;
  /** Full `harness/model` glob lists for agent orchestration. Empty allowedModels means no allowlist. */
  orchestrationAllowedModels: string[];
  orchestrationDeniedModels: string[];
  /** Named execution defaults under `orchestration.roles`. */
  orchestrationRoles: DelegationRoleSettings[];
  /** The desktop app: closing its window hides it to the tray (notes keep coming) instead of quitting. */
  desktopBackground: boolean;
  /** config.yml's own ACP agents, as the Settings dialog lists them (environment values never leave the server). */
  acpAgents: AcpAgentSettings[];
  /** Each built-in harness's launch (config.yml's `harnesses.<id>` command, args, env names), then each instance's; a change waits for a restart. */
  harnessLaunch: HarnessLaunchSettings[];
  /** config.yml's instances (`harnesses.instances`): a built-in started again under its own id and name; a change waits for a restart. */
  harnessInstances: HarnessInstanceSettings[];
  /** config.yml's `models:`, per harness: favorite, hidden, and custom models. Applied at once, no restart. */
  modelPrefs: Record<string, ModelPrefs>;
  /** config.yml's shared agent profiles: named harness/model/thinking/mode bundles every room and delegation can use. */
  agentProfiles: AgentProfileSettings[];
  /** config.yml's `harnesses.order`: harness ids as the person arranged them (empty: never arranged). The first one on is where a new page starts. */
  harnessOrder: string[];
  /** config.yml's `harnesses.disabled`: the harnesses turned off (never probed, never offered for new work). */
  harnessesOff: string[];
  /** config.yml's `harnesses.check_minutes`: minutes between background checks of every harness that is on; 0 is never. */
  harnessCheckMinutes: number;
  /**
   * The optional tool-card normalizer (config.yml's `normalizer:` block): off by default, and off
   * means no request is ever built. Flat keys because a settings patch names each one on its own.
   */
  normalizerEnabled: boolean;
  normalizerBackend: NormalizerBackend;
  /** The local backend's URL ("" when unset): the feature cannot be turned on without one. */
  normalizerEndpoint: string;
  /** The Jev backend's URL and model, so it can point at any System One-compatible proxy. */
  normalizerJevBaseUrl: string;
  normalizerJevModel: string;
  normalizerCloudflareAccountId: string;
  /** The model your own decision server or Workers AI is asked for ("" is the service's usual one). */
  normalizerDecisionModel: string;
  /** The agent source's harness and model ("" is that harness's own default). */
  normalizerAgentHarness: string;
  normalizerAgentModel: string;
  /** The API source: the address before `/chat/completions`, and the model asked for. */
  normalizerApiBaseUrl: string;
  normalizerApiModel: string;
  /** Read a running job's unknown progress lines once with the chat model. */
  normalizerLiveProgress: boolean;
  /** The most requests a chat model gets in an hour, over every chat. */
  normalizerRequestsPerHour: number;
  /** The gate on the selected option's own probability, and on a Noul's own probability (0–1). */
  normalizerMinChoiceProbability: number;
  normalizerMinNoul: number;
  normalizerCache: boolean;
  /** null: each backend's own default (400 ms local, 1000 ms Workers AI, 2500 ms Jev). */
  normalizerTimeoutMs: number | null;
  /** Reserved for a schema-constrained extractor; it gates nothing today. */
  normalizerAllowFreeText: boolean;
  /** A key is set in config.yml (or by its environment variable). The value never leaves the server. */
  hasJevKey: boolean;
  hasCommandCodeKey: boolean;
  hasCloudflareToken: boolean;
  hasNormalizerApiKey: boolean;
  voiceProvider: VoiceProvider | null;
  voiceEndpoint: string;
  voiceModel: string;
  voiceSpeakModel: string;
  voiceSpeakVoice: string;
  voiceWhisperModel: string;
  voiceLanguage: string;
  voiceShortcutMode: VoiceMode;
  hasVoiceKey: boolean;
  /** config.yml's `memory.enabled`: the memory book is off unless this is on. */
  /** config.yml's `memory.enabled`: the memory book is off unless this is on. */
  memoryEnabled: boolean;
  /** config.yml's `memory.dir`: blank uses the pi-book order (PI_MEMORY_DIR, pi-book.json, ~/.pi/agent/book). */
  memoryDir: string;
  /** config.yml's `memory.web.enabled`: the proxied web tools are off unless this is on. */
  memoryWebEnabled: boolean;
  /** config.yml's `memory.web.harnesses`: per-harness `auto`, `on`, or `off`; absent harnesses are `auto`. */
  memoryWebHarnesses: Record<string, "auto" | "on" | "off">;
  /** config.yml's `memory.capture:` block: automatic capture after a settled run. Off by default; it costs money. */
  memoryCaptureEnabled: boolean;
  memoryCaptureModel: string;
  memoryCaptureBaseUrl: string;
  /** A key is set in config.yml or its environment variable. The value never leaves the server. */
  memoryCaptureHasKey: boolean;
  memoryCaptureMaxPerHour: number;
  /** 0 keeps journal digests forever. */
  memoryCaptureTtlDays: number;
}

/**
 * One ACP agent as the Settings dialog shows it. The agent keeps its own login
 * and secrets; `envNames` is what the entry's `env` sets, never the values
 * (a value is write-only, like the sign-in password).
 */
/**
 * One built-in harness's launch as config.yml states it (`harnesses.<id>`): the program, its arguments, and the
 * names of the variables it adds to the harness's environment (never their values).
 */
export interface HarnessLaunchSettings {
  id: string;
  /** config.yml's command, "" for the harness's own name on PATH. */
  command: string;
  args: string[];
  envNames: string[];
  /** The variable (CLAUDE_BIN, …) set when the server started, which wins over `command`; null when none is. */
  commandFromEnv: string | null;
  /** Whether this harness takes extra arguments (Hermes and OpenCode have no per-chat command line). */
  takesArgs: boolean;
  /** Whether this harness takes extra environment variables (Hermes's gateway reads the server's own). */
  takesEnv: boolean;
}

/** One instance: its id (`claude-work`), the built-in it copies, and the name every menu calls it. */
export interface HarnessInstanceSettings {
  id: string;
  of: InstanceBaseId;
  name: string;
}

/** The built-ins an instance may copy: each keeps its sessions and sign-in in one folder a variable moves. */
export const INSTANCE_BASE_IDS = ["pi", "omp", "claude", "codex", "grok", "dsh"] as const;
export type InstanceBaseId = (typeof INSTANCE_BASE_IDS)[number];
/** The built-in an instance's id names (`claude-work` → claude), for a client that has only the id; null for any other id. */
export function instanceBaseOf(id: string | null | undefined): InstanceBaseId | null {
  const match = /^(pi|omp|claude|codex|grok|dsh)-[a-z0-9][a-z0-9-]{0,24}$/.exec(id ?? "");
  return match ? (match[1] as InstanceBaseId) : null;
}
/** The variable that moves each one's folder: an instance needs its own, or it would share its base's sessions. */
export const INSTANCE_FOLDER_VARS: Record<InstanceBaseId, string> = { pi: "PI_CODING_AGENT_DIR", omp: "OMP_AGENT_DIR", claude: "CLAUDE_CONFIG_DIR", codex: "CODEX_HOME", grok: "GROK_HOME", dsh: "DSH_HOME" };

export interface AcpAgentSettings {
  id: string;
  name: string;
  command: string;
  args: string[];
  envNames: string[];
  /** The `authenticate` method id, or null. */
  authMethod: string | null;
}

/**
 * One shared agent profile as the Settings dialog lists it: a named bundle of
 * harness, model, thinking level, permission mode, and a note, kept in
 * config.yml for every room and delegation to use. Credentials never appear
 * here: a provider login stays in the harness's own auth.
 */
export interface AgentProfileSettings {
  name: string;
  harness: string;
  /** `provider/id` as the harness's model list spells it; null is the harness default. */
  model: string | null;
  thinking: string | null;
  /** The harness's own mode id, only when it declares permission modes. */
  permissionMode: string | null;
  /** One line a person or a delegating model reads. */
  note: string | null;
}

/** One entry as the dialog saves it: the whole list is sent, in order. */
export interface AgentProfilePatch {
  name: string;
  harness: string;
  model?: string | null;
  thinking?: string | null;
  permissionMode?: string | null;
  note?: string | null;
}

export const agentProfilePatchSchema = z
  .object({
    name: z.string().trim().min(1).max(64),
    harness: z.string().trim().min(1).max(64),
    model: z.string().trim().min(1).max(512).nullable().optional(),
    thinking: z.string().trim().min(1).max(64).nullable().optional(),
    permissionMode: z.string().trim().min(1).max(64).nullable().optional(),
    note: z.string().trim().min(1).max(200).nullable().optional(),
  })
  .strict();

/** One entry as the dialog saves it: a blank env value keeps the one already stored for that name. */
export interface AcpAgentPatch {
  id: string;
  name?: string;
  command: string;
  args?: string[];
  env?: Record<string, string>;
  authMethod?: string | null;
}

/** One built-in harness's launch as the dialog saves it (harnessLaunchPatchSchema): the whole entry replaced. */
export interface HarnessLaunchPatch {
  /** A built-in's id, or an instance's (one in config.yml, or one the same save adds). */
  id: string;
  command?: string;
  args?: string[];
  /** A blank value keeps the one already stored for that name; a name left out is removed. */
  env?: Record<string, string>;
}

/** What the initialize handshake and an opt-in empty-session Test revealed, with no prompt or model call. */
export interface AcpAgentProbe {
  /** The agent's own name and version, as it introduced itself. */
  agentName: string | null;
  version: string | null;
  /** An existing session can be resumed, and whether its history is replayed. */
  resume: boolean;
  replay: boolean;
  images: boolean;
  /** It takes awui's MCP servers over HTTP itself. */
  mcpHttp: boolean;
  authMethods: string[];
  warnings: string[];
  /** Whether a session could be started with no prompt or model call. */
  ready?: boolean;
  /** Whether session creation said authentication is required. */
  needsSignIn?: boolean;
  /** Sign-in method names the agent advertised, with no credentials. */
  signInMethods?: Array<{ id: string; name: string }>;
}

/** How an MCP server is reached: a program it runs, an HTTP endpoint, or an entry awui could not classify. */
export const MCP_TRANSPORTS = ["stdio", "http", "unknown"] as const;
export type McpTransport = (typeof MCP_TRANSPORTS)[number];
/** Most harnesses one inventory groups, and most servers one harness's file is listed with. */
export const MAX_MCP_GROUPS = 24;
export const MAX_MCP_SERVERS = 40;

/**
 * One MCP server as a harness's own config names it: the name, how it is reached, and the
 * program or the endpoint's host. Never its arguments, its environment, or its headers: an
 * env value is where the token is, so this shape cannot carry one.
 */
export const mcpServerEntrySchema = z.object({
  name: z.string().max(120),
  transport: z.enum(MCP_TRANSPORTS),
  /** The program with no arguments ("npx"), or the endpoint's host ("mcp.example.com"). */
  target: z.string().max(240),
  /** The entry's own switch is off (`enabled: false`), so the harness does not run it. */
  disabled: z.boolean(),
  /** awui's own tool server (render_html, the delegation tools), marked as awui's, never as a connector of the user's. */
  awuiOwn: z.boolean(),
});
export type McpServerEntry = z.infer<typeof mcpServerEntrySchema>;

/**
 * One harness's servers, read from its own user-level config: where the list came from, and
 * why it is empty or short when it is (`note`). The Awui harness gets a group of this shape too,
 * shown apart from the coding harnesses because bots call connectors from its own agent folder.
 */
export const mcpInventoryGroupSchema = z.object({
  harnessId: z.string().max(64),
  displayName: z.string().max(80),
  /** The harness is installed here; an uninstalled one is not read. */
  installed: z.boolean(),
  /** The file its list was read from, as a person writes it (`~/.pi/agent/mcp.json`), or null when awui cannot read this harness's setup at all. */
  source: z.string().max(200).nullable(),
  /** Why the list is empty or short: no such file, an unreadable shape, or a file awui refuses. null when the list is the file's own. */
  note: z.string().max(400).nullable(),
  servers: z.array(mcpServerEntrySchema).max(MAX_MCP_SERVERS),
});
export type McpInventoryGroup = z.infer<typeof mcpInventoryGroupSchema>;

/** GET /api/mcp/inventory: read-only, user-level MCP servers per harness, and the Awui harness's own list. */
export const mcpInventorySchema = z.object({
  /** One sentence on what was read and what a project's own file would add. */
  scope: z.string().max(400),
  groups: z.array(mcpInventoryGroupSchema).max(MAX_MCP_GROUPS),
  /** The Awui harness's isolated agent folder: a bot's own chat reaches these servers, and only these. */
  awui: mcpInventoryGroupSchema,
});
export type McpInventory = z.infer<typeof mcpInventorySchema>;

/**
 * How the tool-card normalizer stands, as its settings section shows it: the resolved backend and
 * the counters a person needs to see that turning it on is doing something (and what it costs).
 */
export interface NormalizerStatus {
  /** The resolved backend id, "disabled" when the feature is off, "unusable" when it is on without its key or endpoint. */
  backend: string;
  /** An HTTP status and one class of failure: never a provider's body, which could quote the request back. */
  lastError: string | null;
  cacheHits: number;
  cacheMisses: number;
  /** Patches actually applied to a row. */
  decisions: number;
  /** Summed `usage.input_tokens` of every request, for the cost line next to it. */
  spentInputTokens: number;
}

/**
 * POST /api/settings/normalizer/test's reply: one canned probe request (a fixed two-line example,
 * never tool output) through the same builder, reader and gate a real decision uses.
 */
export interface NormalizerProbe {
  ok: boolean;
  backend: string;
  /** The model id the reply named. */
  model: string;
  latencyMs: number;
  /** `usage.input_tokens` of the probe; the price per million is the backend's own. */
  inputTokens: number;
  /** The answer ids the reply carried, so a person can see the shape it speaks. */
  answersSeen: string[];
  /** Why it failed, in one line; never the provider's body and never a key. */
  error: string | null;
  /** The counters after the probe. */
  status: NormalizerStatus;
}

/** Settings that take effect only when the server restarts. */
export type RestartSetting = "port" | "host" | "username" | "password" | "workspaceRoots" | "allowedHosts" | "allowedTailscaleUsers" | "acpAgents" | "harnessLaunch" | "harnessInstances";

export interface ServerSettings {
  /** This browser is on the machine running the server: it may change them (other devices only read). */
  editable: boolean;
  /** There is a settings folder to write config.yml to (none when AWUI_CONFIG_DIR is ""). */
  writable: boolean;
  /** As config.yml says now. */
  values: ServerSettingsValues;
  /** Saved but not yet in effect: they wait for a restart. */
  restartPending: RestartSetting[];
  /** Settings an environment variable overrides, so config.yml's value has no effect. */
  envOverrides: Array<keyof ServerSettingsValues>;
  /** A supervisor (systemd) brings the server back after it exits, so it can restart itself. */
  canRestart: boolean;
  /** Every harness id in the server's own order, what "Use the default order" goes back to (absent from an older server). */
  harnessDefaultOrder?: string[];
  /**
   * This request comes from the machine running the server itself (not a LAN device, not Tailscale Serve): only
   * then may it change a harness's command, arguments, or environment, since those are programs the server runs.
   */
  launchEditable?: boolean;
}

/**
 * One built-in harness's launch as the dialog saves it (config.yml's `harnesses.<id>`): the whole entry is replaced.
 * An empty command is the harness's own name on PATH. A blank env value keeps the one already stored for that name; a
 * name left out is removed. The four per-chat AWUI_RENDER_ and AWUI_ORCH_ names are awui's own and refused.
 */
export const harnessLaunchPatchSchema = z
  .object({
    // A built-in, or an instance: settings.ts refuses an id that is neither once the save's instances are applied.
    id: z.string().trim().regex(/^[a-z][a-z0-9-]{0,40}$/),
    command: z.string().trim().max(4096).optional(),
    args: z.array(z.string().max(4096)).max(64).optional(),
    env: z
      .record(
        z
          .string()
          .trim()
          .regex(/^[A-Za-z_][A-Za-z0-9_]{0,63}$/)
          .refine((name) => !/^AWUI_(RENDER|ORCH)_/.test(name), "AWUI_RENDER_ and AWUI_ORCH_ variables are awui's own, set per chat"),
        z.string().max(8192),
      )
      .optional(),
  })
  .strict();

/** One instance as the dialog saves it; its launch rides in `harnessLaunch` under its id. */
export const harnessInstancePatchSchema = z
  .object({
    id: z.string().trim().regex(/^(pi|omp|claude|codex|grok|dsh)-[a-z0-9][a-z0-9-]{0,24}$/, "must be the harness it copies, a dash, and a slug"),
    of: z.enum(INSTANCE_BASE_IDS),
    name: z.string().trim().min(1).max(48),
  })
  .strict();

/** One ACP agent as the dialog saves it (config.yml's `harnesses.acp` entry, camelCase on the wire). */
export const acpAgentPatchSchema = z
  .object({
    id: z.string().trim().regex(/^[a-z0-9][a-z0-9-]{0,31}$/),
    name: z.string().trim().max(64).optional(),
    command: z.string().trim().min(1).max(4096),
    args: z.array(z.string().max(4096)).max(64).optional(),
    /** A blank value keeps the one already stored for that name; a name left out is removed. */
    env: z.record(z.string().trim().regex(/^[A-Za-z_][A-Za-z0-9_]{0,63}$/), z.string().max(8192)).optional(),
    authMethod: z.string().trim().max(128).nullable().optional(),
  })
  .strict();

/** The dialog's Test: one saved entry, by id (its stored environment included). */
export const acpTestSchema = z.object({ id: z.string().trim().min(1).max(64) }).strict();


/** Which executable commands the server's own PATH and explicit files hold; no paths in the verdict. */
export const acpDetectSchema = z.object({ commands: z.array(z.string().min(1).max(4096).regex(/^(?:\/|\\|~|[a-zA-Z0-9])[a-zA-Z0-9_@%+=:,./~^\\-]*$/, "Enter one program name or path, without arguments")).max(32).nonempty() }).strict();
export interface AcpDetectResponse { found: Record<string, boolean>; }

/**
 * The ACP registry's one agent as the dialog may use it (src/server/acp-registry.ts): the
 * registry's own fields, cleaned and bounded, and the launch its entry makes on THIS server's
 * platform. Nothing is downloaded or run here: a binary launch names a program the user must
 * install first.
 */
export interface AcpRegistryAgent {
  id: string;
  name: string;
  description: string;
  version: string;
  /** The registry's licence string, when it gives one (SPDX-ish, not parsed). */
  license?: string;
  /** https only: the agent's website, else its repository. */
  homepage?: string;
  /** awui's own icon route (the registry's SVG proxied through it), only when the registry gives one. */
  icon?: string;
  /** How this server would start it; absent when the entry makes nothing for this platform/architecture. */
  launch?: AcpRegistryLaunch;
}

/** The command a registry entry makes on this platform: npx, then uvx, then a binary basename. */
export interface AcpRegistryLaunch {
  kind: "npx" | "uvx" | "binary";
  command: string;
  args: string[];
  /** The fixed, non-secret values the entry carries; a registry never supplies awui a credential. */
  env: Record<string, string>;
}

/**
 * `live`: fetched just now; `cache`: the server's own copy (fresh, or stale after a failed fetch);
 * `offline`: nothing at all, so the dialog shows the static presets only.
 */
export interface AcpRegistryResponse {
  source: "live" | "cache" | "offline";
  /** When the list was fetched, ISO, so the dialog can say how old it is. */
  fetchedAt?: string;
  agents: AcpRegistryAgent[];
}

/** A change from the Settings dialog; omitted fields stay as they are. `password: null` removes it. */
export const settingsPatchSchema = z
  .object({
    fallbacks: fallbacksSchema.optional(),
    port: z.number().int().min(1).max(65_535).optional(),
    host: z.enum(["127.0.0.1", "0.0.0.0"]).optional(),
    username: z.string().trim().max(64).optional(),
    password: z.string().max(1024).nullable().optional(),
    workspaceRoots: z.array(z.string().trim().min(1).max(4096)).max(64).optional(),
    allowedHosts: z.array(z.string().trim().min(1).max(255)).max(64).optional(),
    allowedTailscaleUsers: z.array(z.string().trim().min(1).max(255)).max(64).optional(),
    theme: themeChoiceSchema.nullable().optional(),
    themeScheme: themeIdSchema.nullable().optional(),
    textScale: z.number().min(0.5).max(2).nullable().optional(),
    chatWidth: chatWidthSchema.nullable().optional(),
    density: densitySchema.nullable().optional(),
    sidebarStyle: sidebarStyleSchema.nullable().optional(),
    toolStyle: toolStyleSchema.nullable().optional(),
    sidebarLayout: sidebarLayoutSchema.nullable().optional(),
    statusPlace: statusPlaceSchema.nullable().optional(),
    followupMode: followupModeSchema.nullable().optional(),
    autoResume: z.boolean().optional(),
    promptSuggestions: z.boolean().optional(),
    modelScores: z.boolean().optional(),
    font: uiFontSchema.nullable().optional(),
    autocollapseSidebar: z.boolean().optional(),
    showStatusBar: z.boolean().optional(),
    herdr: z.boolean().optional(),
    orchestrationEnabled: z.boolean().optional(),
    orchestrationAllowedModels: z.array(z.string().trim().min(1).max(512).regex(/^\S+\/\S+$/, "must be a harness/model glob")).max(64).optional(),
    orchestrationDeniedModels: z.array(z.string().trim().min(1).max(512).regex(/^\S+\/\S+$/, "must be a harness/model glob")).max(64).optional(),
    orchestrationRoles: z.array(delegationRolePatchSchema).max(64).optional(),
    /** The roles as the page loaded them, sent with `orchestrationRoles`: a save over a list that changed since is refused 409 `settings_conflict`. */
    orchestrationRolesBase: z.array(z.unknown()).max(64).optional(),
    desktopBackground: z.boolean().optional(),
    /** The whole list, in order: what is missing is removed. A blank env value keeps the stored one. */
    acpAgents: z.array(acpAgentPatchSchema).max(16).optional(),
    harnessLaunch: z.array(harnessLaunchPatchSchema).max(24).optional(),
    /** The whole list, in order: what is missing is removed, with its launch. */
    harnessInstances: z.array(harnessInstancePatchSchema).max(16).optional(),
    /** One harness's model prefs, replaced whole (the model picker's star, hide, and custom models); empty lists remove its block. */
    modelPrefs: modelPrefsSchema.extend({ harness: z.string().trim().regex(/^[a-z0-9][a-z0-9-]{0,63}$/) }).optional(),
    /** The whole list, in order: what is missing is removed. */
    agentProfiles: z.array(agentProfilePatchSchema).max(64).optional(),
    harnessOrder: z.array(z.string().trim().regex(/^[a-z0-9][a-z0-9-]{0,63}$/)).max(64).optional(),
    harnessesOff: z.array(z.string().trim().regex(/^[a-z0-9][a-z0-9-]{0,63}$/)).max(64).optional(),
    harnessCheckMinutes: z.number().int().min(0).max(1440).optional(),
    // The tool-card normalizer (config.yml's `normalizer:` block). A remote backend needs its key
    // before the feature can be turned on; the local one needs its endpoint.
    normalizerEnabled: z.boolean().optional(),
    normalizerBackend: z.enum(NORMALIZER_BACKENDS).optional(),
    normalizerEndpoint: z.string().trim().max(2048).optional(),
    normalizerJevBaseUrl: z.string().trim().max(2048).optional(),
    normalizerJevModel: z.string().trim().max(128).optional(),
    normalizerCloudflareAccountId: z.string().trim().max(128).optional(),
    normalizerDecisionModel: z.string().trim().max(128).optional(),
    normalizerAgentHarness: z.string().trim().max(64).optional(),
    normalizerAgentModel: z.string().trim().max(256).optional(),
    normalizerApiBaseUrl: z.string().trim().max(2048).optional(),
    normalizerApiModel: z.string().trim().max(256).optional(),
    normalizerLiveProgress: z.boolean().optional(),
    normalizerRequestsPerHour: z.number().int().min(1).max(500).optional(),
    normalizerMinChoiceProbability: z.number().min(0.05).max(1).optional(),
    normalizerMinNoul: z.number().min(0.05).max(1).optional(),
    normalizerCache: z.boolean().optional(),
    normalizerTimeoutMs: z.number().int().min(100).max(5000).nullable().optional(),
    normalizerAllowFreeText: z.boolean().optional(),
    /**
     * Write-only, like the sign-in password: "" keeps the stored key and "-" clears it, so a save from
     * a browser that was never shown the key cannot erase one.
     */
    normalizerJevApiKey: z.string().max(512).optional(),
    normalizerCommandCodeApiKey: z.string().max(512).optional(),
    normalizerCloudflareApiToken: z.string().max(512).optional(),
    normalizerApiKey: z.string().max(512).optional(),
    voiceProvider: z.enum(VOICE_PROVIDERS).nullable().optional(),
    voiceEndpoint: voiceEndpointSchema.optional(),
    voiceModel: z.string().trim().max(128).optional(),
    voiceSpeakModel: z.string().trim().max(128).optional(),
    voiceSpeakVoice: z.string().trim().max(128).optional(),
    voiceWhisperModel: z.string().trim().max(4096).optional(),
    voiceLanguage: voiceLanguageSchema.optional(),
    voiceShortcutMode: z.enum(VOICE_MODES).optional(),
    voiceApiKey: voiceKeySchema.optional(),
    // The memory book (config.yml's `memory:` block): off unless turned on; a blank dir uses pi-book's order.
    memoryEnabled: z.boolean().optional(),
    memoryDir: z.string().trim().max(2048).optional(),
    // The proxied web tools (config.yml's `memory.web:`): off unless turned on; absent entries stay on auto.
    memoryWebEnabled: z.boolean().optional(),
    memoryWebHarnesses: z
      .record(z.string().trim().regex(/^[a-z0-9][a-z0-9-]{0,63}$/), z.enum(["auto", "on", "off"]))
      .refine((table) => Object.keys(table).length <= 64, "at most 64 harness overrides")
      .optional(),
    // Automatic memory capture (config.yml's `memory.capture:` block). The key is write-only: "" keeps
    // the stored one and "-" clears it, exactly like the normalizer's keys.
    memoryCaptureEnabled: z.boolean().optional(),
    memoryCaptureModel: z.string().trim().max(128).optional(),
    memoryCaptureBaseUrl: z.string().trim().max(2048).optional(),
    memoryCaptureApiKey: z.string().max(512).optional(),
    memoryCaptureMaxPerHour: z.number().int().min(1).max(200).optional(),
    memoryCaptureTtlDays: z.number().int().min(0).max(3650).optional(),
  })
  .strict();
export type SettingsPatch = z.infer<typeof settingsPatchSchema>;

// ---- Limited-session invitations (grants.ts) ---------------------------------
/** The fixed grant vocabulary, mirrored here so clients validate against the same words. */
export const GRANT_VALUES = ["chat.read", "chat.write", "chat.approve", "settings.manage", "workspaces.manage", "routines.manage", "boards.manage"] as const;
export type GrantValue = (typeof GRANT_VALUES)[number];

/** A new invitation from the Settings dialog: one name and the grants it allows. */
export const inviteCreateSchema = z
  .object({
    name: z.string().trim().min(1).max(80),
    grants: z.array(z.enum(GRANT_VALUES)).max(GRANT_VALUES.length),
  })
  .strict();
export type InviteCreate = z.infer<typeof inviteCreateSchema>;

/** An edit in place: `grants: null` keeps them, an empty list strips every grant on purpose. */
export const invitePatchSchema = z
  .object({
    name: z.string().trim().min(1).max(80).nullable().optional(),
    grants: z.array(z.enum(GRANT_VALUES)).max(GRANT_VALUES.length).nullable().optional(),
  })
  .strict();
export type InvitePatch = z.infer<typeof invitePatchSchema>;

/**
 * A sign-in bound to one invitation: the invitation's id and the secret shown once at
 * creation, never the owner's password. The cookie carries the id only.
 */
export const inviteSignInSchema = z
  .object({
    invite: z.string().min(1).max(64),
    inviteSecret: z.string().min(1).max(128),
  })
  .strict();

// ---- Board: rooms of named bots over the existing harnesses ----------------
//
// A room owns ordering, attribution, routing, and its own portable transcript
// (records); each membership owns a separate native harness session the room
// drives through the normal ChatManager. Wire types never carry a native
// session id or internal chat id: the browser knows members and invocations.

/** Bound for every Board payload; the plan's defaults (see .todo/awui.md §11). */
export const BOARD_MAX_BOTS = 100;
/** How many preferred delegates a bot may name. */
export const BOARD_MAX_PREFERRED_BOTS = 8;
export const BOARD_MAX_ROOMS = 50;
export const BOARD_MAX_MEMBERS = 12;
export const BOARD_MAX_DIRECT_RESPONDERS = 4;
export const BOARD_CONSULT_DEPTH = 1;
export const BOARD_MAX_CONSULT_REQUESTS = 4;
export const BOARD_MAX_INVOCATIONS = 8;
export const BOARD_MAX_INVOCATIONS_PER_MEMBER = 3;
export const BOARD_TURN_WALL_CLOCK_MS = 180_000;
export const BOARD_QUEUE_MAX = 20;
/** The consult control document a direct responder may end with (§9). */
export const BOARD_CONTROL_MAX_BYTES = 16 * 1024;
/** Consultation questions are bounded apart from the message cap. */
export const BOARD_MAX_QUESTION_CHARS = 4_000;
/** Missed-history window per invocation: records and characters, with an explicit omission marker past it. */
export const BOARD_CONTEXT_MAX_RECORDS = 40;
export const BOARD_CONTEXT_MAX_CHARS = 24_000;
/** Records per snapshot or history page. */
export const BOARD_HISTORY_PAGE = 100;
/** Projected ChatItems kept per bot run (bounded like tool output). */
export const BOARD_MAX_RUN_ITEMS = 400;
export const BOARD_MAX_INSTRUCTIONS_CHARS = 8_000;
export const BOARD_MAX_BOT_NAME_CHARS = 64;
/** A bot's memory as injected: hard cap, so a long work log cannot eat the window. */
export const BOARD_MAX_MEMORY_BYTES = 6 * 1024;
/** One memory row's bounds: short lines, never a transcript paste. */
export const BOARD_MAX_MEMORY_RULES = 50;
export const BOARD_MAX_MEMORY_PREFS = 50;
export const BOARD_MAX_MEMORY_WORKLOG = 200;
export const BOARD_MAX_MEMORY_ROW_CHARS = 500;
export const BOARD_MAX_ROLE_CHARS = 64;
/** A mention handle: safe characters, unique per room (case-insensitive). */
export const BOARD_HANDLE_PATTERN = /^[A-Za-z0-9][A-Za-z0-9_-]{0,31}$/;

/** A reusable bot: one harness, one model, its own instructions. Credentials never appear here. */
/** One agent: a Team bot, a room seat, a delegation role and a start-a-chat preset are all this record. */
/** An earlier version of a bot (`GET /api/bots/:id/revisions`), newest first; restoring one saves it as a new revision. */
export interface BotRevision {
  revision: number;
  updatedAt: number;
  /** The fields this version holds differently from the bot as it is now. */
  changed: string[];
}

export interface BotProfile extends AgentDelegation {
  id: string;
  name: string;
  harnessId: string;
  /** `provider/id` as the harness's model list spells it; null is the harness default. */
  model: string | null;
  thinkingLevel: string | null;
  /** Sent with every invocation, so a native compaction cannot erase Board behavior. */
  instructions: string;
  /** Informational label (lead, researcher, critic); the server routes by mention, never by role. */
  role: string;
  /** A theme accent token, never a hard-coded colour. */
  accent: string | null;
  /** The harness's own mode id, only when it declares permission modes. */
  permissionMode: string | null;
  /** Retired: never read, since every Awui thread may delegate. Kept so older stores and clients still parse; new bots say false. */
  dispatcher: boolean;
  /** Bots this one prefers to delegate to, by profile id: list_profiles surfaces them first. */
  preferredBotIds: string[];
  /**
   * Spend caps for this bot's work, in any room and any delegation: dollars (USD) and invocations
   * (room runs plus delegated tasks). Null is no cap; the invocation cap is what stops an
   * unpriced harness. New work is refused when hit; work already running settles.
   */
  maxCost: number | null;
  maxInvocations: number | null;
  /**
   * False stops memory injection for this bot (the rollback); absent or true injects.
   * Old rows read as enabled.
   */
  memoryEnabled?: boolean;
  /** Injected memory's bytes (rules, preferences, work log after the cap); absent while unknown. */
  memoryBytes?: number;
  /**
   * True lets the bot's own `memory_propose` save work-log lines at once, without the
   * Remember-this card. Rules and preferences always ask; read-only callers always ask.
   */
  autoAcceptWorklog?: boolean;
  /**
   * How the bot's own text reads: Plain (the default, and what absent means — nothing is
   * added), Warm, or Terse. Bot text only; product chrome never changes.
   */
  tone?: "plain" | "warm" | "terse";
  revision: number;
  createdAt: number;
  updatedAt: number;
}

/** A bot's own memory: user-visible, capped, and injected with every invocation. */
export interface BotMemory {
  /** User-authored rules, short; never dropped by the cap. */
  rules: string[];
  /** Preferences the bot should follow. */
  preferences: string[];
  /** Dated one-liners ("2026-12-01: shipped X, decided Y because Z"), oldest first. */
  worklog: string[];
}
/** One small global: who the user is, edited only by the user, shared by every bot. */
export interface AboutYou {
  name: string;
  timezone: string;
  languages: string;
}

/** A bot's identity inside one room: what mentions, rank, and consultation policy attach to. */
export interface RoomMemberView {
  id: string;
  botId: string;
  name: string;
  handle: string;
  /** Display and serial response order; ties break by member id. */
  rank: number;
  canLead: boolean;
  consultable: boolean;
  /** Member ids this one may consult; the server is the only routing authority. */
  consultants: string[];
  /** Disabled members never run and cannot be picked as lead. */
  enabled: boolean;
  accent: string | null;
  harnessId: string;
  model: string | null;
  thinkingLevel: string | null;
  role: string;
  permissionMode: string | null;
}

/** A room's spend caps, editable through PATCH /api/rooms/:id. */
export interface RoomBudgets {
  maxDirectResponders: number;
  maxConsultRequests: number;
  maxInvocations: number;
  maxInvocationsPerMember: number;
  turnWallClockMs: number;
  /**
   * Dollars (USD) this room's runs may cost in total, priced harnesses only; null is no cap.
   * Invocation counts stay on the per-turn and per-member caps; unpriced runs never trip this.
   */
  maxCost: number | null;
  queueMax: number;
}

/** A room's shape as the room view and the `room` event carry it. */
export interface RoomInfo {
  id: string;
  name: string;
  topic: string | null;
  workspaceId: string;
  workspaceName: string;
  archived: boolean;
  /** Null when the lead was removed and no canLead member remains: the composer explains instead of running. */
  leadMemberId: string | null;
  members: RoomMemberView[];
  budgets: RoomBudgets;
}

/** A rooms-list row. */
export interface RoomSummary {
  id: string;
  name: string;
  topic: string | null;
  archived: boolean;
  /** The project this room belongs to, so a dashboard filter can keep it in view. */
  workspaceId: string;
  leadName: string | null;
  memberCount: number;
  /** The bot profiles in the room, so a dashboard filter can keep it in view. */
  botIds: string[];
  status: "idle" | "queued" | "running" | "waiting";
  pendingCount: number;
  lastActivityAt: number | null;
  usage: BoardUsage;
}

/** Tokens and calls over some invocations; `cost` null means nothing was priced (never zero). */
export interface BoardUsage {
  turns: number;
  steps: number;
  input: number;
  cachedInput: number;
  cacheWrite: number;
  output: number;
  cost: number | null;
  /** Invocations the harness did not price. */
  unpriced: number;
}

/** One entry in a room's portable transcript. Bot runs are upserted by id (a running run settles in place). */
export type RoomRecord =
  | { kind: "user"; id: string; seq: number; at: number; turnId: string; text: string; mentions: string[] }
  | {
      kind: "bot_run";
      id: string;
      seq: number;
      at: number;
      turnId: string;
      memberId: string;
      invocationId: string;
      /** The consultation record this run answers, when it is a consultant's run. */
      consultOf?: string;
      status: "running" | "done" | "failed" | "stopped";
      model: string | null;
      /** The effort level in force at settlement, from the confirmed ChatConfig (null when the harness has none). */
      thinkingLevel?: string | null;
      /** The invocation's own projected items, ids namespaced `<invocationId>:<itemId>`. */
      items: ChatItem[];
      usage: BoardUsage | null;
      /** Wall clock of the invocation, when it ran to a settle. */
      latencyMs: number | null;
      error?: string;
    }
  | { kind: "consultation"; id: string; seq: number; at: number; turnId: string; fromMemberId: string; toMemberId: string; question: string; outcome: "requested" | "refused" | "answered" | "failed"; reason?: string }
  | { kind: "notice"; id: string; seq: number; at: number; turnId: string | null; level: "info" | "warning" | "error"; text: string; action?: NoticeAction };

export type RoomTurnState = "queued" | "running" | "waiting_for_user" | "stopping" | "stopped" | "done" | "failed" | "interrupted";

/** One user turn as the room shows it (the queue's rows and the active one). */
export interface RoomTurnView {
  id: string;
  state: RoomTurnState;
  text: string;
  mentions: string[];
  directMemberIds: string[];
  queuedAt: number;
  startedAt: number | null;
  endedAt: number | null;
  /** Invocations spent so far, beside Stop, so the caps are not mysterious. */
  invocationCount: number;
  consultCount: number;
  stopReason?: string;
}

/** An approval a bot's harness raised, surfaced in the room; only the user answers it. */
export interface RoomPendingRequest {
  /** Namespaced `<invocationId>:<requestId>`, what the answer route takes. */
  id: string;
  turnId: string;
  memberId: string;
  invocationId: string;
  request: InteractionRequest;
}

/** The whole room as a fresh viewer gets it: shape, a page of records, and the live state. */
export interface RoomSnapshot {
  room: RoomInfo;
  /** Newest last, at most BOARD_HISTORY_PAGE; older ones come from the history route. */
  records: RoomRecord[];
  activeTurn: RoomTurnView | null;
  queued: RoomTurnView[];
  pending: RoomPendingRequest[];
  usage: BoardUsage;
  lastEventId: number;
}

/** Room SSE, the same snapshot/replay semantics as ordinary Chat SSE. */
export type RoomEvent =
  | { type: "snapshot"; snapshot: RoomSnapshot }
  | { type: "record"; record: RoomRecord }
  | { type: "item"; invocationId: string; item: ChatItem }
  | { type: "delta"; invocationId: string; itemId: string; field: "text" | "thinking" | "output"; append: string }
  | { type: "turn"; turn: RoomTurnView }
  | { type: "queue"; queued: RoomTurnView[] }
  | { type: "request"; request: RoomPendingRequest }
  | { type: "request_resolved"; requestId: string; outcome: string; denialReason?: string }
  | { type: "usage"; usage: BoardUsage }
  | { type: "room"; room: RoomInfo }
  | { type: "disposed"; reason: string };

/**
 * What makes a bot an agent every surface shares (Team, rooms, delegation, starting a chat): the fields a
 * delegation role had. Absent reads as the old bot behaviour: write access, no worktree, its own seat, no caps.
 */
export const agentDelegationShape = {
  /** When to use this agent, as a delegating chat reads it in list_profiles. */
  route: z.string().trim().max(2_000).optional(),
  access: z.enum(["read-only", "write"]).optional(),
  isolation: z.enum(["none", "worktree"]).optional(),
  /** Delegated, it runs on the delegating chat's harness and that harness's default model, not its own seat. */
  followCaller: z.boolean().optional(),
  fallbackHarness: z.string().trim().regex(/^[a-z0-9][a-z0-9-]{0,63}$/).nullable().optional(),
  maxPerTask: z.number().int().min(1).max(64).nullable().optional(),
  maxConcurrent: z.number().int().min(1).max(64).nullable().optional(),
  maxPerSession: z.number().int().min(1).max(500).nullable().optional(),
  maxDepth: z.number().int().min(0).max(4).nullable().optional(),
  /** The projects (workspace ids) where a delegating chat is offered it; empty or absent is every project. */
  projects: z.array(z.string().min(1).max(64)).max(32).optional(),
};

/** The delegation half of an agent, as it reads on the wire. */
export interface AgentDelegation {
  route?: string;
  access?: "read-only" | "write";
  isolation?: "none" | "worktree";
  followCaller?: boolean;
  fallbackHarness?: string | null;
  maxPerTask?: number | null;
  maxConcurrent?: number | null;
  maxPerSession?: number | null;
  maxDepth?: number | null;
  projects?: string[];
}

export const botCreateSchema = z
  .object({
    name: z.string().trim().min(1).max(BOARD_MAX_BOT_NAME_CHARS),
    harnessId: z.string().min(1).max(64),
    model: z.string().min(1).max(512).nullable().optional(),
    thinkingLevel: z.string().min(1).max(32).nullable().optional(),
    instructions: z.string().max(BOARD_MAX_INSTRUCTIONS_CHARS).optional(),
    role: z.string().max(BOARD_MAX_ROLE_CHARS).optional(),
    accent: z.string().min(1).max(32).nullable().optional(),
    permissionMode: z.string().min(1).max(64).nullable().optional(),
    /** Retired and ignored: older clients still send it. */
    dispatcher: z.boolean().optional(),
    preferredBotIds: z.array(z.string().min(1).max(64)).max(BOARD_MAX_PREFERRED_BOTS).optional(),
    maxCost: z.number().nonnegative().nullable().optional(),
    maxInvocations: z.number().int().nonnegative().nullable().optional(),
    memoryEnabled: z.boolean().optional(),
    autoAcceptWorklog: z.boolean().optional(),
    tone: z.enum(["plain", "warm", "terse"]).optional(),
    ...agentDelegationShape,
  })
  .strict();
export const botPatchSchema = z
  .object({
    name: z.string().trim().min(1).max(BOARD_MAX_BOT_NAME_CHARS).optional(),
    model: z.string().min(1).max(512).nullable().optional(),
    thinkingLevel: z.string().min(1).max(32).nullable().optional(),
    instructions: z.string().max(BOARD_MAX_INSTRUCTIONS_CHARS).optional(),
    role: z.string().max(BOARD_MAX_ROLE_CHARS).optional(),
    accent: z.string().min(1).max(32).nullable().optional(),
    permissionMode: z.string().min(1).max(64).nullable().optional(),
    /** Retired and ignored: older clients still send it. */
    dispatcher: z.boolean().optional(),
    preferredBotIds: z.array(z.string().min(1).max(64)).max(BOARD_MAX_PREFERRED_BOTS).optional(),
    maxCost: z.number().nonnegative().nullable().optional(),
    maxInvocations: z.number().int().nonnegative().nullable().optional(),
    memoryEnabled: z.boolean().optional(),
    autoAcceptWorklog: z.boolean().optional(),
    tone: z.enum(["plain", "warm", "terse"]).optional(),
    ...agentDelegationShape,
    /** The revision the editor opened: a save over a newer one is refused (409 `bot_conflict`), never merged blind. */
    baseRevision: z.number().int().min(1).optional(),
  })
  .refine((v) => Object.values(v).some((x) => x !== undefined), { message: "empty patch" });

/** Restore an earlier version of a bot; `baseRevision` is the revision the editor shows. */
export const botRestoreSchema = z.object({ baseRevision: z.number().int().min(1).optional() }).strict();

/** One bot's memory as the editor saves it: short rows, never a transcript paste. */
export const botMemorySchema = z
  .object({
    rules: z.array(z.string().trim().min(1).max(BOARD_MAX_MEMORY_ROW_CHARS)).max(BOARD_MAX_MEMORY_RULES).default([]),
    preferences: z.array(z.string().trim().min(1).max(BOARD_MAX_MEMORY_ROW_CHARS)).max(BOARD_MAX_MEMORY_PREFS).default([]),
    worklog: z.array(z.string().trim().min(1).max(BOARD_MAX_MEMORY_ROW_CHARS)).max(BOARD_MAX_MEMORY_WORKLOG).default([]),
  })
  .strict();

/** One-way import of a resident's notes into a bot's memory: name the resident, and the
 * server reads its own (already-redacted) notes — a client never supplies the rows. */
export const memoryImportSchema = z.object({ residentName: z.string().trim().min(1).max(80) }).strict();
/** The global About you: who the user is, for every bot's injection. All user-edited. */
export const aboutYouSchema = z
  .object({
    name: z.string().trim().max(80).default(""),
    timezone: z.string().trim().max(64).default(""),
    languages: z.string().trim().max(200).default(""),
  })
  .strict();

/** One row change in the Memory tab: add, edit, delete, or pin (pin promotes to Rules). */
export const memoryRowOpSchema = z.discriminatedUnion("op", [
  z.object({ op: z.literal("add"), kind: z.enum(["rule", "preference", "worklog"]), text: z.string().trim().min(1).max(BOARD_MAX_MEMORY_ROW_CHARS) }).strict(),
  z.object({ op: z.literal("edit"), kind: z.enum(["rule", "preference", "worklog"]), index: z.number().int().min(0).max(200), text: z.string().trim().min(1).max(BOARD_MAX_MEMORY_ROW_CHARS) }).strict(),
  z.object({ op: z.literal("delete"), kind: z.enum(["rule", "preference", "worklog"]), index: z.number().int().min(0).max(200) }).strict(),
  z.object({ op: z.literal("pin"), kind: z.enum(["preference", "worklog"]), index: z.number().int().min(0).max(200) }).strict(),
]);
export type MemoryRowOp = z.infer<typeof memoryRowOpSchema>;
/** One entry in a bot's memory change list: every accepted change, undoable once. */
export interface MemoryChange {
  id: string;
  at: number;
  /** How the memory changed: a proposal's accept, an editor row op, or an import. */
  kind: "add" | "delete" | "edit" | "pin" | "import";
  /** The list the row belongs to now (pin always lands in Rules). */
  rowKind: "rule" | "preference" | "worklog";
  /** Where the row sits now (an import's rows append; undo removes them). */
  index: number | null;
  /** The row as saved, or the added rows joined for an import. */
  text: string;
  /** The row as it was before an edit or delete. */
  prevText: string | null;
  /** Where a pinned row came from, so Undo puts it back. */
  fromKind: "preference" | "worklog" | null;
  fromIndex: number | null;
  /** An import's added rows, so Undo removes exactly those. */
  added: Array<{ kind: "rule" | "preference" | "worklog"; text: string }> | null;
  undone: boolean;
}
/** One row change applied: the memory as it stands, and the logged change behind Undo. */
export interface RowOpResult {
  memory: BotMemory;
  change: MemoryChange;
}

/** A member as room creation and member-add spell it. */
const memberShape = {
  botId: z.string().min(1).max(64),
  handle: z.string().regex(BOARD_HANDLE_PATTERN),
  rank: z.number().int().min(0).max(999),
  canLead: z.boolean(),
  consultable: z.boolean(),
  consultants: z.array(z.string().min(1).max(64)).max(BOARD_MAX_MEMBERS),
};
export const roomCreateSchema = z
  .object({
    name: z.string().trim().min(1).max(100),
    topic: z.string().max(500).nullable().optional(),
    workspaceId: z.string().min(1).max(128),
    /** members[0] is the lead; `leadBotId` names another member instead. */
    members: z
      .array(
        z
          .object({
            botId: memberShape.botId,
            handle: memberShape.handle.optional(),
            rank: memberShape.rank.optional(),
            canLead: memberShape.canLead.optional(),
            consultable: memberShape.consultable.optional(),
            consultants: memberShape.consultants.default([]),
          })
          .strict(),
      )
      .min(1)
      .max(BOARD_MAX_MEMBERS),
    leadBotId: z.string().min(1).max(64).optional(),
  })
  .strict();
export const roomPatchSchema = z
  .object({
    name: z.string().trim().min(1).max(100).optional(),
    topic: z.string().max(500).nullable().optional(),
    archived: z.boolean().optional(),
    leadMemberId: z.string().min(1).max(64).optional(),
    budgets: z
      .object({
        maxDirectResponders: z.number().int().min(1).max(BOARD_MAX_DIRECT_RESPONDERS).optional(),
        maxConsultRequests: z.number().int().min(0).max(BOARD_MAX_CONSULT_REQUESTS).optional(),
        maxInvocations: z.number().int().min(1).max(BOARD_MAX_INVOCATIONS).optional(),
        maxInvocationsPerMember: z.number().int().min(1).max(BOARD_MAX_INVOCATIONS_PER_MEMBER).optional(),
        turnWallClockMs: z.number().int().min(10_000).max(600_000).optional(),
        queueMax: z.number().int().min(0).max(BOARD_QUEUE_MAX).optional(),
        maxCost: z.number().nonnegative().nullable().optional(),
      })
      .strict()
      .optional(),
  })
  .refine((v) => v.name !== undefined || v.topic !== undefined || v.archived !== undefined || v.leadMemberId !== undefined || v.budgets !== undefined, { message: "empty patch" });
export const memberAddSchema = z
  .object({
    botId: memberShape.botId,
    handle: memberShape.handle,
    rank: memberShape.rank.optional(),
    canLead: memberShape.canLead.optional(),
    consultable: memberShape.consultable.optional(),
    consultants: memberShape.consultants.default([]),
  })
  .strict();
export const memberPatchSchema = z
  .object({
    handle: memberShape.handle.optional(),
    rank: memberShape.rank.optional(),
    canLead: memberShape.canLead.optional(),
    consultable: memberShape.consultable.optional(),
    consultants: memberShape.consultants.optional(),
    enabled: z.boolean().optional(),
  })
  .refine((v) => Object.values(v).some((x) => x !== undefined), { message: "empty patch" });
export const roomMessageSchema = z.object({
  text: z.string().min(1).max(MAX_MESSAGE_CHARS),
  /** Membership ids the message addresses; empty means the lead only. The server validates count and membership. */
  mentions: z.array(z.string().min(1).max(64)).max(BOARD_MAX_MEMBERS),
  /** Idempotency key: a network retry must not post the user message twice. */
  clientId: z.string().min(1).max(128).optional(),
}).strict();
export const roomHistoryQuery = z.object({ before: z.coerce.number().int().min(1).optional(), limit: z.coerce.number().int().min(1).max(BOARD_HISTORY_PAGE).optional() });

// ---- Memory book (server/book/) ----------------------------------------------
// Memoized rules sit in shared/memory.ts; the request schemas live here so both
// servers validate the same bodies and the web dialog can read its own envelopes.

export const memoryNoteSchema = z
  .object({
    op: z.enum(["add", "update", "delete"]),
    rel: z.string().max(200).optional(),
    scope: z.enum(["user", "project"]).optional(),
    project: z.string().max(48).regex(/^[a-z0-9-]*$/).optional(),
    chapter: z.string().max(64).optional(),
    section: z.string().max(120).optional(),
    old: z.string().max(600).optional(),
    text: z.string().max(600).optional(),
  })
  .strict();
export type MemoryNoteBody = z.infer<typeof memoryNoteSchema>;

export const memoryAppendixBodySchema = z
  .object({
    scope: z.enum(["user", "project"]),
    project: z.string().max(48).regex(/^[a-z0-9-]*$/).optional(),
    title: z.string().max(160).optional(),
    summary: z.string().max(600),
    text: z.string().max(12000),
  })
  .strict();
export type MemoryAppendixBody = z.infer<typeof memoryAppendixBodySchema>;

export const memoryAppendixDeleteSchema = z.object({ rel: z.string().max(200) }).strict();

/** Which open chat or workspace the memory browser asks the project of. */
export const memoryProjectQuerySchema = z.object({ chatId: z.string().max(200).optional(), workspaceId: z.string().max(200).optional() });

export const memoryQuerySchema = z
  .object({
    project: z.string().max(48).regex(/^[a-z0-9-]*$/).optional(),
    scope: z.enum(["user", "project", "all"]).optional(),
    query: z.string().max(500).optional(),
  })
  .strict();

export const memoryChapterQuerySchema = z.object({ rel: z.string().max(200) }).strict();
