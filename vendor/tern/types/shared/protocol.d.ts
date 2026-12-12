import { z } from "zod";
import type { HandoffDone } from "./handoff.js";
import type { BreakdownRules } from "./breakdown.js";
import { workerPlanSchema } from "./worker-plan.js";
export declare const Plan: z.ZodObject<{
    title: z.ZodString;
    tasks: z.ZodArray<z.ZodObject<{
        id: z.ZodString;
        prompt: z.ZodString;
        harness: z.ZodOptional<z.ZodString>;
        model: z.ZodOptional<z.ZodString>;
        title: z.ZodOptional<z.ZodString>;
        dependsOn: z.ZodDefault<z.ZodArray<z.ZodString>>;
        writeScope: z.ZodDefault<z.ZodArray<z.ZodString>>;
        isolation: z.ZodOptional<z.ZodLiteral<"worktree">>;
    }, z.core.$strict>>;
    maxParallel: z.ZodNumber;
    id: z.ZodString;
    status: z.ZodEnum<{
        cancelled: "cancelled";
        done: "done";
        draft: "draft";
        failed: "failed";
        review: "review";
        running: "running";
    }>;
    createdAt: z.ZodNumber;
    updatedAt: z.ZodNumber;
    note: z.ZodNullable<z.ZodString>;
    taskIds: z.ZodRecord<z.ZodString, z.ZodString>;
}, z.core.$strict>;
export type Plan = z.infer<typeof workerPlanSchema>;
export type HarnessId = string & {
    readonly __brand: "HarnessId";
};
export declare const asHarnessId: (id: string) => HarnessId;
/** A config.yml ACP agent's id: a lowercase slug (user-config.ts checks the file against it), so the same word reads in a URL. */
export declare const ACP_AGENT_ID: RegExp;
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
export declare const HARNESS_ACCENTS: readonly ["link", "thinking", "orange", "info", "rare", "brown", "ok"];
export interface WorkspaceInfo {
    id: string;
    path: string;
    name: string;
    /**
     * The project's direnv state: a .envrc in the tree that direnv will not run
     * until allowed (so harness children spawn without it), and its path.
     * Absent means no .envrc or direnv not installed.
     */
    direnv?: {
        blocked: boolean;
        rcPath: string | null;
    };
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
    delegated?: {
        count: number;
        usage: SessionUsage | null;
    };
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
    herdr?: {
        paneId: string;
        status: HerdrStatus;
    };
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
    skipped: Array<{
        path: string;
        reason: string;
    }>;
    /** Skipped entries past the report's cap that are not listed. */
    more: number;
}
/** One created worktree together with what was seeded into it (the create response only). */
export type WorktreeCreated = WorktreeInfo & {
    seeded: WorktreeSeedReport;
};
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
export type OverviewEvent = SessionOverviewEvent | AgentStatusOverviewEvent | {
    type: "room";
    room: RoomSummary;
}
/** The server's own machine: one event when it crosses into sustained pressure, one when it eases. */
 | {
    type: "pressure";
    state: "warn" | "ok";
} | {
    type: "snapshot";
};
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
export declare const PROJECT_GLYPHS: readonly ["folder", "nix", "home", "braces", "gear", "python", "box", "globe", "terminal", "book", "bot", "pi", "flask", "palette", "database", "spark"];
export type ProjectGlyph = (typeof PROJECT_GLYPHS)[number];
/** The badge hues a pick can choose: tokens.css's --badge-1..6. A detected icon takes the sidebar's own slot (1..4). */
export declare const PROJECT_HUES: readonly [1, 2, 3, 4, 5, 6];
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
export declare const projectIconPickSchema: z.ZodObject<{
    glyph: z.ZodOptional<z.ZodEnum<{
        book: "book";
        bot: "bot";
        box: "box";
        braces: "braces";
        database: "database";
        flask: "flask";
        folder: "folder";
        gear: "gear";
        globe: "globe";
        home: "home";
        nix: "nix";
        palette: "palette";
        pi: "pi";
        python: "python";
        spark: "spark";
        terminal: "terminal";
    }>>;
    text: z.ZodOptional<z.ZodString>;
    hue: z.ZodOptional<z.ZodUnion<readonly [z.ZodLiteral<1>, z.ZodLiteral<2>, z.ZodLiteral<3>, z.ZodLiteral<4>, z.ZodLiteral<5>, z.ZodLiteral<6>]>>;
}, z.core.$strict>;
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
export declare const MODEL_KEY_PATTERN: RegExp;
export declare const MAX_FAVORITE_MODELS = 32;
export declare const MAX_HIDDEN_MODELS = 500;
export declare const MAX_CUSTOM_MODELS = 64;
/** One harness's model prefs as config.yml and the settings patch hold them. */
export declare const modelPrefsSchema: z.ZodObject<{
    favorites: z.ZodOptional<z.ZodArray<z.ZodString>>;
    hidden: z.ZodOptional<z.ZodArray<z.ZodString>>;
    custom: z.ZodOptional<z.ZodArray<z.ZodObject<{
        key: z.ZodString;
        name: z.ZodOptional<z.ZodString>;
    }, z.core.$strict>>>;
}, z.core.$strict>;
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
export type ToolKind = ToolCategory | "test" | "plan" | "todo" | "job" | "render" | "ask" | "script" | `mcp:${string}`;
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
}
/** A script call's own side (Pi's codemode): the calls it made, newest kept past the bound. */
export interface ScriptInfo {
    calls: ScriptCall[];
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
export declare const MAX_REVIEW_NOTE_CHARS = 4000;
export declare const MAX_REVIEW_THREADS_PER_CHAT = 200;
export declare const MAX_REVIEW_NOTES_PER_THREAD = 50;
export declare const MAX_REANCHOR_MOVES = 200;
/** The line text an anchor carries: one tool-diff line, as tool-diff.ts bounds it. */
export declare const MAX_REVIEW_LINE_CHARS = 400;
/** Bounds for second opinions (see docs/security.md). */
export declare const MAX_SECOND_OPINIONS_PER_CHAT = 20;
export declare const MAX_OPINION_ASK_CHARS = 2000;
/** What a card shows of the other agent's answer; the rest is in its own chat. */
export declare const MAX_OPINION_REPORT_CHARS = 2000;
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
/**
 * Open a side chat: ask a new question (about one turn, when `turn` is set), name one of this
 * parent's side chats, or name nothing to reopen the most recently used one. Every other
 * combination is refused, so a typo cannot create a chat nobody meant to start.
 */
export declare const sideThreadSchema: z.ZodObject<{
    turn: z.ZodOptional<z.ZodNumber>;
    question: z.ZodOptional<z.ZodString>;
    sideId: z.ZodOptional<z.ZodString>;
}, z.core.$strict>;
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
export declare const secondOpinionSchema: z.ZodObject<{
    turn: z.ZodNumber;
    harness: z.ZodString;
    ask: z.ZodOptional<z.ZodString>;
}, z.core.$strip>;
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
/** Bounds for an agent-published HTML page (the harness's render tool). */
export declare const HTML_RENDER_MIN_HEIGHT = 80;
export declare const HTML_RENDER_MAX_HEIGHT = 2000;
export declare const HTML_RENDER_MAX_TITLE = 200;
/** Largest HTML document the server keeps. */
export declare const HTML_RENDER_MAX_BYTES: number;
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
export declare const pageOwnerSchema: z.ZodDiscriminatedUnion<[z.ZodObject<{
    kind: z.ZodLiteral<"bot">;
    id: z.ZodString;
}, z.core.$strip>, z.ZodObject<{
    kind: z.ZodLiteral<"room">;
    id: z.ZodString;
}, z.core.$strip>], "kind">;
export type PageOwner = z.infer<typeof pageOwnerSchema>;
export declare const PAGE_MAX_PINS = 12;
export declare const PAGE_MAX_VERSIONS = 20;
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
    guests: Array<{
        id: string;
        expiresAt: number;
        claimed: boolean;
    }>;
}
export declare const pinPageSchema: z.ZodObject<{
    owner: z.ZodDiscriminatedUnion<[z.ZodObject<{
        kind: z.ZodLiteral<"bot">;
        id: z.ZodString;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"room">;
        id: z.ZodString;
    }, z.core.$strip>], "kind">;
    chatId: z.ZodString;
    renderId: z.ZodString;
}, z.core.$strip>;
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
/** The decision model's backends (normalizer/service.ts holds what each one talks to). */
export declare const NORMALIZER_BACKENDS: readonly ["local-clef-flash", "command-code-jev", "jev", "workers-ai-clef-flash"];
/** A backend id, not a model name: the settings picker, and the `by` of a decision. */
export type NormalizerBackend = (typeof NORMALIZER_BACKENDS)[number];
/**
 * What the decision model said about one call, recorded beside the row it upgraded. The row itself
 * carries the outcome (`toolKind`, a chosen test's name); this is why it changed, for the eval and
 * for a person reading a card that appeared without the built-in parsers having drawn it.
 */
export interface ToolDecision {
    /** Which backend answered. */
    by: NormalizerBackend;
    /** The probability of the option chosen (for a Noul, its own probability). The gate reads this. */
    probability: number;
    /** The Choice's derived confidence: recorded, never the gate (it can be low on a correct pick). */
    confidence?: number;
    /** Where the gated value came from: "kind", or a candidate question id ("failing_test"). */
    field?: string;
    /** Values settled from the call's candidates in the same request ("failing_test": "checkout › pays with a card"). */
    picks?: Record<string, string>;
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
    diffStat?: {
        added: number;
        removed: number;
    };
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
export type JobBlock = {
    kind: "meter";
    label?: string; /** 0–1. */
    value: number;
    text?: string;
    tone?: JobTone;
} | {
    kind: "stat";
    items: Array<{
        label: string;
        text: string;
        tone?: JobTone;
    }>;
} | {
    kind: "text";
    text: string;
} | {
    kind: "bars";
    label?: string;
    items: Array<{
        label: string;
        value: number;
        text?: string;
        tone?: JobTone;
    }>;
    max?: number;
} | {
    kind: "spark";
    label?: string;
    values: number[];
    last?: string;
    min?: number;
    max?: number;
} | {
    kind: "grid";
    label?: string;
    items: Array<{
        label: string;
        text?: string;
        tone?: JobTone;
    }>;
};
/** A job's progress as the harness draws it (omp's job widget), bounded. */
export interface JobWidget {
    title?: string;
    /** Where it is now: the test running, the step it is on. */
    stage?: string;
    /** One big number with its word ("208 passed"). */
    headline?: {
        text: string;
        label?: string;
    };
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
    at?: number;
    /** Arrived while the agent was idle (e.g. extension notices on open): not part of any turn's work. */
    ambient?: boolean;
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
    kind: "raise-budget";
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
export declare const interactionAnswerSchema: z.ZodDiscriminatedUnion<[z.ZodObject<{
    kind: z.ZodLiteral<"select">;
    value: z.ZodString;
}, z.core.$strip>, z.ZodObject<{
    kind: z.ZodLiteral<"confirm">;
    confirmed: z.ZodBoolean;
}, z.core.$strip>, z.ZodObject<{
    kind: z.ZodLiteral<"input">;
    value: z.ZodString;
}, z.core.$strip>, z.ZodObject<{
    kind: z.ZodLiteral<"editor">;
    value: z.ZodString;
}, z.core.$strip>, z.ZodObject<{
    kind: z.ZodLiteral<"form">;
    data: z.ZodRecord<z.ZodString, z.ZodUnion<readonly [z.ZodString, z.ZodNumber, z.ZodArray<z.ZodString>]>>;
}, z.core.$strip>, z.ZodObject<{
    kind: z.ZodLiteral<"cancel">;
}, z.core.$strip>], "kind">;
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
    approval?: {
        requestId: string;
        approve: InteractionAnswer;
        deny: InteractionAnswer;
    };
}
export interface TodoItem {
    phase?: string;
    text: string;
    /** Harness status, e.g. pending, in_progress, completed. */
    status: string;
}
export interface QueueState {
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
export declare const checkpointCompareSchema: z.ZodObject<{
    from: z.ZodUnion<readonly [z.ZodLiteral<"now">, z.ZodCoercedNumber<unknown>]>;
    to: z.ZodUnion<readonly [z.ZodLiteral<"now">, z.ZodCoercedNumber<unknown>]>;
}, z.core.$strip>;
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
export declare const MAX_ATTRIBUTION_FILES = 12;
export declare const MAX_ATTRIBUTION_LINES = 4000;
/**
 * What the diff gutter needs to say where a line came from: for each file a chat's
 * edits touched, the hashes of the file's lines as they are on disk now, so a line the
 * agent wrote that the file no longer has reads as changed. `truncated` marks a file
 * whose later lines were not read, where nothing is flipped.
 */
export interface AttributionSnapshot {
    paths: Array<{
        path: string;
        hashes: string[];
        truncated: boolean;
    }>;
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
    stagedLines?: {
        added: number | null;
        removed: number | null;
    };
    unstagedLines?: {
        added: number | null;
        removed: number | null;
    };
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
    lastCommit: {
        hash: string;
        subject: string;
        author: string;
        at: number;
    } | null;
    stashes: number;
    files: GitFile[];
    /** Files left out past the list's cap. */
    more: number;
    counts: {
        staged: number;
        changed: number;
        untracked: number;
        conflicts: number;
    };
    added: number;
    removed: number;
}
/** How a delegated task stands. `waiting_for_children` is a child whose own delegates still run. */
export type DelegatedState = "working" | "waiting_for_user" | "waiting_for_children" | "result_available";
/** How it ended; null while it has not. */
export type DelegatedOutcome = "done" | "failed" | "cancelled" | "interrupted";
/** How many of a chat's delegated tasks a snapshot carries. */
export declare const MAX_DELEGATED_TASKS = 20;
export declare const workerPlanSaveSchema: z.ZodObject<{
    title: z.ZodString;
    tasks: z.ZodArray<z.ZodObject<{
        id: z.ZodString;
        prompt: z.ZodString;
        harness: z.ZodOptional<z.ZodString>;
        model: z.ZodOptional<z.ZodString>;
        title: z.ZodOptional<z.ZodString>;
        dependsOn: z.ZodDefault<z.ZodArray<z.ZodString>>;
        writeScope: z.ZodDefault<z.ZodArray<z.ZodString>>;
        isolation: z.ZodOptional<z.ZodLiteral<"worktree">>;
    }, z.core.$strict>>;
    maxParallel: z.ZodNumber;
    planId: z.ZodOptional<z.ZodString>;
}, z.core.$strict>;
export declare const workerPlanConfirmSchema: z.ZodObject<{
    planId: z.ZodString;
}, z.core.$strict>;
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
    review: {
        decision: "apply" | "discard";
        by: string;
        note: string;
        at: number;
    } | null;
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
    result: {
        finalText: string;
        error: string | null;
        usage: SessionUsage | null;
    } | null;
    /** A child waiting on an answer: its request's title, never the request body. */
    asking: string | null;
    /**
     * The write scope the child was held to (A5, see orchestration/scope.ts): the globs its tool
     * writes must match (empty: anywhere in the project), its private scratch dir, and what the
     * guard saw — attempted (every out-of-scope write seen), how many were blocked before they
     * ran, and how many landed and could only be reported. A harness that cannot pre-empt writes
     * reports the landed ones alone and says so; null for a task that carries no scope.
     */
    scope?: {
        globs: string[];
        scratchDir: string | null;
        attempted: number;
        blocked: number;
        landed: number;
        recent: string[];
    } | null;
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
export declare const MAX_CONTEXT_HISTORY = 200;
/** One reading of the context window, kept per chat so the panel can draw how it grew. */
export interface ContextPoint {
    percent: number | null;
    tokens: number | null;
}
export type ChatEvent = {
    type: "snapshot";
    snapshot: ChatSnapshot;
} | {
    type: "item";
    item: ChatItem;
} | {
    type: "delta";
    itemId: string;
    field: "text" | "thinking" | "output";
    append: string;
}
/** A run's start rides with its status: clients draw the turn it belongs to as the live one (see ChatSnapshot.runStartedAt). */
 | {
    type: "status";
    status: ChatStatus;
    runStartedAt: number | null;
} | {
    type: "limits";
    accounts: string[];
} | {
    type: "queue";
    queue: QueueState;
} | {
    type: "config";
    config: ChatConfig;
} | {
    type: "title";
    title: string;
    sessionId: string | null;
} | {
    type: "request";
    request: InteractionRequest;
} | {
    type: "request_resolved";
    requestId: string;
    outcome: string;
    denialReason?: string;
} | {
    type: "extension_status";
    key: string;
    text: string | null;
} | {
    type: "context";
    context: ContextUsage | null;
} | {
    type: "viewers";
    viewers: number;
} | {
    type: "usage";
    usage: SessionUsage | null;
} | {
    type: "todos";
    todos: TodoItem[];
} | {
    type: "checkpoints";
    turns: number[];
} | {
    type: "chain";
    chain: ChainStep[];
    paused: string | null;
}
/** One coordinator's proposal or run changed. */
 | {
    type: "plan";
    plan: Plan;
}
/** One of this chat's delegated tasks changed: a panel row updates without polling. */
 | {
    type: "task";
    task: DelegatedTaskView;
}
/**
 * A parent's side chats changed: the whole bounded list replaces what a client holds. Metadata
 * only (ids, a title, a status, the cut): never a transcript, a digest, an output, or a path.
 */
 | {
    type: "side_chats";
    sideChats: SideChatSummary[];
} | {
    type: "disposed";
    reason: string;
};
export interface ThemeInfo {
    source: "file" | "none";
    /** The theme library's id when the active scheme comes from ~/.config/awui/themes; absent for theme.yml. */
    scheme?: string;
    name: string | null;
    polarity: "dark" | "light" | null;
    /** CSS custom properties, already contrast-checked. */
    vars: Record<string, string>;
    themeColor: string | null;
    fonts: {
        sans?: string;
        mono?: string;
    };
    /** Why no scheme is active, when a file was configured but unusable. */
    problem?: string;
}
/** A theme library id: the file's name in ~/.config/awui/themes, without `.yml`. */
export declare const themeIdSchema: z.ZodString;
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
    fonts: {
        sans?: string;
        mono?: string;
    };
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
/** A scheme as the theme editor sends it: the server checks it again exactly as it checks a file. */
export declare const themeSchemeSchema: z.ZodObject<{
    name: z.ZodString;
    variant: z.ZodEnum<{
        dark: "dark";
        light: "light";
    }>;
    palette: z.ZodRecord<z.ZodString, z.ZodString>;
    fonts: z.ZodOptional<z.ZodObject<{
        sans: z.ZodOptional<z.ZodString>;
        mono: z.ZodOptional<z.ZodString>;
    }, z.core.$strict>>;
}, z.core.$strict>;
/** POST /api/themes: an uploaded .yml, or the editor's scheme. `id` asks for that id (Undo after a delete puts it back). */
export declare const themeCreateSchema: z.ZodUnion<readonly [z.ZodObject<{
    yaml: z.ZodString;
    id: z.ZodOptional<z.ZodString>;
}, z.core.$strict>, z.ZodObject<{
    name: z.ZodString;
    variant: z.ZodEnum<{
        dark: "dark";
        light: "light";
    }>;
    palette: z.ZodRecord<z.ZodString, z.ZodString>;
    fonts: z.ZodOptional<z.ZodObject<{
        sans: z.ZodOptional<z.ZodString>;
        mono: z.ZodOptional<z.ZodString>;
    }, z.core.$strict>>;
    id: z.ZodOptional<z.ZodString>;
}, z.core.$strict>]>;
/** PUT /api/themes/:id: the edited scheme; the id (its file name) stays. */
export declare const themeUpdateSchema: z.ZodObject<{
    name: z.ZodString;
    variant: z.ZodEnum<{
        dark: "dark";
        light: "light";
    }>;
    palette: z.ZodRecord<z.ZodString, z.ZodString>;
    fonts: z.ZodOptional<z.ZodObject<{
        sans: z.ZodOptional<z.ZodString>;
        mono: z.ZodOptional<z.ZodString>;
    }, z.core.$strict>>;
}, z.core.$strict>;
/** config.yml's `theme`: the default look on every device. `custom` is the legacy name for `base16`. */
export declare const themeChoiceSchema: z.ZodEnum<{
    base16: "base16";
    custom: "custom";
    dark: "dark";
    light: "light";
    system: "system";
}>;
/** A device's theme mode; the file's legacy `custom` maps to `base16`. */
export type ThemeChoice = Exclude<z.infer<typeof themeChoiceSchema>, "custom">;
/** How wide the conversation and composer run: 960px, 1400px, or the whole pane. */
export declare const chatWidthSchema: z.ZodEnum<{
    comfortable: "comfortable";
    full: "full";
    wide: "wide";
}>;
export type ChatWidth = z.infer<typeof chatWidthSchema>;
/** How tight the web UI's rows and gaps sit: today's look, or tighter sidebar rows, turns, tool rows, composer, and tab strip. */
export declare const densitySchema: z.ZodEnum<{
    comfortable: "comfortable";
    compact: "compact";
}>;
export type Density = z.infer<typeof densitySchema>;
/** How the sidebar's session rows are drawn: today's separated rows, or the tight rows older versions had. */
export declare const sidebarStyleSchema: z.ZodEnum<{
    compact: "compact";
    separated: "separated";
}>;
export type SidebarStyle = z.infer<typeof sidebarStyleSchema>;
/** How a turn's work is drawn: the card that groups a run's calls as one tile, or the flat line list older versions drew. */
export declare const toolStyleSchema: z.ZodEnum<{
    cards: "cards";
    lines: "lines";
    zen: "zen";
}>;
export type ToolStyle = z.infer<typeof toolStyleSchema>;
/**
 * Where the composer's status pills sit (git, direnv, the queue, todos, jobs, delegated work, the chain): `auto` puts
 * them in the context panel's sheet on a phone and above the composer elsewhere, `panel` in the context panel on every
 * screen, `composer` above the composer on every screen.
 */
export declare const statusPlaceSchema: z.ZodEnum<{
    auto: "auto";
    composer: "composer";
    panel: "panel";
}>;
export type StatusPlace = z.infer<typeof statusPlaceSchema>;
/** Which type the web UI sets in: the font it ships (the same on every machine), or this device's system font. */
export declare const uiFontSchema: z.ZodEnum<{
    bundled: "bundled";
    system: "system";
}>;
export type UiFont = z.infer<typeof uiFontSchema>;
export interface Bootstrap {
    version: string;
    /** What this server serves as the web bundle (index.html's hash); pages compare it to notice a deploy. */
    build: string;
    /** "local": this machine, no sign-in. "password": signed in from another device. */
    auth: {
        mode: "local" | "password";
        username: string | null;
        remoteEnabled: boolean;
    };
    /** This session's additive grants (grants.ts): everything a session may do beyond sign-in itself. Null: full access (local use, or a password session with no invitation). */
    grants: string[] | null;
    harnesses: HarnessStatus[];
    roots: string[];
    home: string;
    theme: {
        active: string;
        problem?: string;
    };
    /** From config.yml: the shared look (theme null lets theme.yml decide, scale null is 100%). Re-read on every page load. */
    ui: {
        theme: ThemeChoice | null;
        themeScheme: string | null;
        textScale: number | null;
        chatWidth: ChatWidth | null;
        density: Density | null;
        sidebarStyle: SidebarStyle | null;
        toolStyle: ToolStyle | null;
        statusPlace: StatusPlace | null;
        font: UiFont | null;
        autocollapseSidebar: boolean;
        showStatusBar: boolean;
        herdr: boolean;
    };
    pairing: {
        urls: string[];
    };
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
    limits: {
        maxMessageChars: number;
    };
    /**
     * What this server can do that a client of an older server must not assume it can. Absent means
     * an old server: the terminal clients then hide the commands it would refuse.
     */
    features?: {
        sideChats?: true;
    };
}
export declare const MAX_MESSAGE_CHARS = 100000;
/**
 * The request header that makes a mutating call safe to repeat: the same key and body
 * replays the first answer instead of running again (server/idempotency.ts). In memory
 * only, so it covers a retry within a few minutes, not a restart.
 */
export declare const IDEMPOTENCY_KEY_HEADER = "idempotency-key";
export declare const openWorkspaceSchema: z.ZodObject<{
    path: z.ZodString;
}, z.core.$strip>;
export declare const worktreeCreateSchema: z.ZodObject<{
    name: z.ZodString;
    base: z.ZodString;
    setup: z.ZodOptional<z.ZodBoolean>;
}, z.core.$strip>;
/** Trust one version of a project's `awui.yml`, named by the hash the picker was shown. */
export declare const projectConfigTrustSchema: z.ZodObject<{
    hash: z.ZodString;
}, z.core.$strip>;
/**
 * Opening one terminal (P3): locally unless `computer` names a linked computer, in which
 * case `computerCwd` is where it runs there, resolved through that computer's own folder
 * grant. The two go together, and every spawn detail beyond them stays the machine's own —
 * no command, shell, or env field exists at all. `clientRequestId` is one stable id for a
 * retried open, so the target reuses the shell instead of starting a second one.
 */
export declare const terminalCreateSchema: z.ZodObject<{
    cols: z.ZodDefault<z.ZodNumber>;
    rows: z.ZodDefault<z.ZodNumber>;
    computer: z.ZodOptional<z.ZodString>;
    computerCwd: z.ZodOptional<z.ZodString>;
    clientRequestId: z.ZodOptional<z.ZodString>;
}, z.core.$strict>;
/** Resizing one terminal: no computer fields, the terminal's id already says which machine it is on. */
export declare const terminalResizeSchema: z.ZodObject<{
    cols: z.ZodNumber;
    rows: z.ZodNumber;
}, z.core.$strict>;
export { TERMINAL_WRITE_MAX } from "./terminal-limits.js";
export declare const terminalWriteSchema: z.ZodObject<{
    data: z.ZodString;
}, z.core.$strip>;
export declare const htmlRenderPreviewSchema: z.ZodObject<{
    theme: z.ZodRecord<z.ZodString, z.ZodString>;
    appearance: z.ZodEnum<{
        dark: "dark";
        light: "light";
    }>;
}, z.core.$strip>;
export declare const gitHubPrSchema: z.ZodObject<{
    base: z.ZodString;
    title: z.ZodString;
    body: z.ZodDefault<z.ZodString>;
}, z.core.$strip>;
/** Ask the chat's own agent to draft a pull request for its project's branch against `base` (the panel's target branch). */
export declare const prDraftSchema: z.ZodObject<{
    base: z.ZodString;
}, z.core.$strict>;
/** A drafted pull request: it only fills the GitHub panel's form, nothing is created or pushed. */
export interface PrDraft {
    title: string;
    body: string;
    /** Which harness and model wrote it, for the panel's "Written by" line. */
    writer: {
        harness: string;
        harnessName: string;
        model: string | null;
    };
    /** The ref the diff was taken against, or null when none was found and only the conversation was used. */
    base: string | null;
    /** The diff was longer than the writer was given. */
    diffCut: boolean;
}
/** A managed checkout of an existing pull request: its number and the task name. */
export declare const prCheckoutSchema: z.ZodObject<{
    pr: z.ZodNumber;
    name: z.ZodString;
}, z.core.$strip>;
/** Stack a new PR above #above (that PR's head branch becomes the target), or start a stack on an explicit base. */
export declare const prStackCreateSchema: z.ZodObject<{
    above: z.ZodOptional<z.ZodNumber>;
    base: z.ZodOptional<z.ZodString>;
    title: z.ZodString;
    body: z.ZodDefault<z.ZodString>;
    push: z.ZodDefault<z.ZodBoolean>;
}, z.core.$strip>;
/** Merge a stack bottom-up; optionally archive the managed checkouts whose PRs merged. */
export declare const prStackMergeSchema: z.ZodObject<{
    archive: z.ZodDefault<z.ZodBoolean>;
}, z.core.$strip>;
export declare const compareStartSchema: z.ZodObject<{
    workspaceId: z.ZodString;
    name: z.ZodString;
    base: z.ZodString;
    prompt: z.ZodString;
    choices: z.ZodArray<z.ZodObject<{
        harnessId: z.ZodString;
        model: z.ZodOptional<z.ZodString>;
    }, z.core.$strict>>;
}, z.core.$strip>;
/** Picking a race's winner: mark it, or also put its changes in the project's working tree. */
export declare const raceWinnerSchema: z.ZodObject<{
    chatId: z.ZodString;
    mode: z.ZodDefault<z.ZodEnum<{
        apply: "apply";
        keep: "keep";
    }>>;
}, z.core.$strip>;
/** Cleaning up a race's losers: members whose unmerged branch the user chose to throw away. */
export declare const raceCleanupSchema: z.ZodObject<{
    discard: z.ZodDefault<z.ZodArray<z.ZodString>>;
}, z.core.$strip>;
/** One file of a race member's worktree, by its path in that worktree. */
export declare const raceDiffQuery: z.ZodObject<{
    path: z.ZodString;
}, z.core.$strip>;
/** A person's review of a finished isolated worker's work: apply it into the lead checkout, or discard it. */
export declare const taskReviewDecisionSchema: z.ZodObject<{
    decision: z.ZodEnum<{
        apply: "apply";
        discard: "discard";
    }>;
    note: z.ZodDefault<z.ZodString>;
    workspaceId: z.ZodString;
}, z.core.$strip>;
/** Allow a project's .envrc (direnv allow), within the workspace roots. */
export declare const direnvAllowSchema: z.ZodObject<{
    workspaceId: z.ZodString;
}, z.core.$strip>;
export declare const createChatSchema: z.ZodObject<{
    harnessId: z.ZodString;
    workspaceId: z.ZodString;
    model: z.ZodOptional<z.ZodString>;
    thinkingLevel: z.ZodOptional<z.ZodString>;
    agent: z.ZodOptional<z.ZodString>;
    botId: z.ZodOptional<z.ZodString>;
}, z.core.$strip>;
export declare const resumeChatSchema: z.ZodObject<{
    harnessId: z.ZodString;
    workspaceId: z.ZodString;
    sessionId: z.ZodString;
    ignoreHerdr: z.ZodOptional<z.ZodBoolean>;
    reclaim: z.ZodOptional<z.ZodBoolean>;
}, z.core.$strip>;
/** A herdr pane to show (herdr's ids look like `w1:p2`). */
export declare const herdrFocusSchema: z.ZodObject<{
    paneId: z.ZodString;
}, z.core.$strip>;
/** A mention picker's search over a project's files. */
export declare const fileSearchSchema: z.ZodObject<{
    q: z.ZodDefault<z.ZodString>;
}, z.core.$strip>;
/** Text search across a project's files (fixed strings, never a regex). */
export declare const projectSearchSchema: z.ZodObject<{
    q: z.ZodString;
    case: z.ZodDefault<z.ZodEnum<{
        0: "0";
        1: "1";
    }>>;
}, z.core.$strip>;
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
export declare const usageReportSchema: z.ZodObject<{
    days: z.ZodDefault<z.ZodCoercedNumber<unknown>>;
    tz: z.ZodDefault<z.ZodCoercedNumber<unknown>>;
    refresh: z.ZodDefault<z.ZodEnum<{
        0: "0";
        1: "1";
    }>>;
}, z.core.$strip>;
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
    totals: UsageTotals & {
        sessions: number;
    };
    /** One per day, oldest first, every day of the range; tokens by harness too, for the chart. */
    byDay: Array<{
        day: string;
        totals: UsageTotals;
        tokensByHarness: Record<string, number>;
    }>;
    byHarness: Array<{
        harnessId: string;
        totals: UsageTotals;
        sessions: number;
    }>;
    /** The most-used models, most tokens first. */
    /** One row per model name across harnesses (the panel names no harness per row), with who ran it, most tokens first. */
    byModel: Array<{
        model: string;
        harnesses: string[];
        totals: UsageTotals;
    }>;
    /** The sessions that used the most, most first. */
    top: Array<{
        session: ProjectSession;
        totals: UsageTotals;
    }>;
    workspaces: WorkspaceInfo[];
    /** Harnesses whose sessions cannot be read for usage (Hermes keeps no file). */
    unreadable: string[];
    scanned: number;
    total: number;
    truncated: boolean;
}
/** Saved prompts are kept on the server, for every device: at most this many, each at most this long. */
export declare const MAX_SAVED_PROMPTS = 200;
export declare const MAX_SAVED_PROMPT_CHARS = 20000;
/** A prompt to save: a new one, or `id`'s new name and text. `{{blank}}`s in it are filled in when it is used. */
export declare const savedPromptSchema: z.ZodObject<{
    id: z.ZodOptional<z.ZodString>;
    name: z.ZodString;
    text: z.ZodString;
}, z.core.$strip>;
export interface SavedPrompt {
    id: string;
    name: string;
    text: string;
    /** Epoch ms. */
    updatedAt: number;
}
/** Agent presets (a name for a harness, model, thinking level and permission mode together) are kept on the server, so atui, the browser and Tern read one list. */
export declare const MAX_AGENT_PRESETS = 12;
export declare const MAX_AGENT_PRESET_NAME = 32;
export interface AgentPreset {
    name: string;
    harnessId: string;
    model?: string;
    thinkingLevel?: string;
    /** The harness's own permission mode id, applied once the chat exists. */
    permissionMode?: string;
}
/** The whole list, replaced in one write (names unique, ignoring case, is checked by the store). */
export declare const agentPresetsSchema: z.ZodObject<{
    presets: z.ZodArray<z.ZodObject<{
        name: z.ZodString;
        harnessId: z.ZodString;
        model: z.ZodOptional<z.ZodString>;
        thinkingLevel: z.ZodOptional<z.ZodString>;
        permissionMode: z.ZodOptional<z.ZodString>;
    }, z.core.$strip>>;
}, z.core.$strip>;
/** A project file for the file viewer: relative to the project (or absolute inside it). */
export declare const fileViewSchema: z.ZodObject<{
    path: z.ZodString;
}, z.core.$strip>;
/** A file dropped into a project: its name only; the bytes are the body. */
export declare const fileUploadSchema: z.ZodObject<{
    name: z.ZodString;
}, z.core.$strip>;
/** A routine's cadence, mirroring shared/routine-schedule.ts. */
export declare const routineCadenceSchema: z.ZodDiscriminatedUnion<[z.ZodObject<{
    kind: z.ZodLiteral<"hourly">;
    minute: z.ZodNumber;
}, z.core.$strip>, z.ZodObject<{
    kind: z.ZodLiteral<"daily">;
    hour: z.ZodNumber;
    minute: z.ZodNumber;
}, z.core.$strip>, z.ZodObject<{
    kind: z.ZodLiteral<"weekdays">;
    hour: z.ZodNumber;
    minute: z.ZodNumber;
}, z.core.$strip>, z.ZodObject<{
    kind: z.ZodLiteral<"weekly">;
    weekday: z.ZodNumber;
    hour: z.ZodNumber;
    minute: z.ZodNumber;
}, z.core.$strip>, z.ZodObject<{
    kind: z.ZodLiteral<"cron">;
    expr: z.ZodString;
}, z.core.$strip>, z.ZodObject<{
    kind: z.ZodLiteral<"once">;
    at: z.ZodNumber;
}, z.core.$strip>], "kind">;
/** A routine's precheck is one command line; longer than this is a typo, not a guard. */
export declare const MAX_PRECHECK_CHARS = 500;
/** Why the last slot was skipped or failed, as the list shows it. */
export declare const MAX_RUN_DETAIL_CHARS = 300;
/** How many runs of a routine's history one read asks for. */
export declare const MAX_RUNS_READ = 100;
/** How often a heartbeat may beat: at least 5 minutes apart, at most once a day. */
export declare const MIN_HEARTBEAT_INTERVAL_MS: number;
export declare const MAX_HEARTBEAT_INTERVAL_MS: number;
/** A heartbeat runs at most this many times, so a forgotten one cannot run for ever. */
export declare const MAX_HEARTBEAT_RUNS = 10000;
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
export declare const routineRunsQuerySchema: z.ZodObject<{
    routineId: z.ZodOptional<z.ZodString>;
    limit: z.ZodDefault<z.ZodCoercedNumber<unknown>>;
}, z.core.$strip>;
/**
 * A routine's webhook: the sender signs the body with `secret` (HMAC-SHA256, hex) and
 * posts it to `/api/hooks/<routine id>`. An empty secret asks the server to mint one.
 * The filters narrow what counts (a header value, a body path), and a delivery key makes
 * a repeat of the same delivery a no-op.
 */
export declare const routineHookSchema: z.ZodObject<{
    secret: z.ZodDefault<z.ZodString>;
    header: z.ZodDefault<z.ZodString>;
    headerValue: z.ZodDefault<z.ZodString>;
    path: z.ZodDefault<z.ZodString>;
    pathValue: z.ZodDefault<z.ZodString>;
    dedupePath: z.ZodDefault<z.ZodString>;
}, z.core.$strict>;
export type RoutineHook = z.infer<typeof routineHookSchema>;
/** What the Routines dialog saves: a prompt on a cadence, in a project, on a harness. */
export declare const routineSchema: z.ZodObject<{
    id: z.ZodOptional<z.ZodString>;
    name: z.ZodString;
    prompt: z.ZodString;
    harnessId: z.ZodString;
    workspaceId: z.ZodString;
    cadence: z.ZodDiscriminatedUnion<[z.ZodObject<{
        kind: z.ZodLiteral<"hourly">;
        minute: z.ZodNumber;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"daily">;
        hour: z.ZodNumber;
        minute: z.ZodNumber;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"weekdays">;
        hour: z.ZodNumber;
        minute: z.ZodNumber;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"weekly">;
        weekday: z.ZodNumber;
        hour: z.ZodNumber;
        minute: z.ZodNumber;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"cron">;
        expr: z.ZodString;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"once">;
        at: z.ZodNumber;
    }, z.core.$strip>], "kind">;
    precheck: z.ZodDefault<z.ZodString>;
    timezone: z.ZodDefault<z.ZodString>;
    until: z.ZodDefault<z.ZodNullable<z.ZodNumber>>;
    maxRuns: z.ZodDefault<z.ZodNullable<z.ZodNumber>>;
    graceMinutes: z.ZodDefault<z.ZodNumber>;
    hook: z.ZodDefault<z.ZodNullable<z.ZodObject<{
        secret: z.ZodDefault<z.ZodString>;
        header: z.ZodDefault<z.ZodString>;
        headerValue: z.ZodDefault<z.ZodString>;
        path: z.ZodDefault<z.ZodString>;
        pathValue: z.ZodDefault<z.ZodString>;
        dedupePath: z.ZodDefault<z.ZodString>;
    }, z.core.$strict>>>;
    botId: z.ZodDefault<z.ZodNullable<z.ZodString>>;
    roomId: z.ZodDefault<z.ZodNullable<z.ZodString>>;
    enabled: z.ZodDefault<z.ZodBoolean>;
}, z.core.$strip>;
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
export declare const sessionBrowserSchema: z.ZodObject<{
    q: z.ZodOptional<z.ZodString>;
    harnessId: z.ZodOptional<z.ZodString>;
    workspaceId: z.ZodOptional<z.ZodString>;
    status: z.ZodOptional<z.ZodEnum<{
        all: "all";
        archived: "archived";
        needs: "needs";
        settled: "settled";
        snoozed: "snoozed";
        working: "working";
    }>>;
    age: z.ZodOptional<z.ZodEnum<{
        all: "all";
        month: "month";
        older: "older";
        today: "today";
        week: "week";
    }>>;
}, z.core.$strip>;
export declare const chatSearchSchema: z.ZodObject<{
    q: z.ZodString;
    harnessId: z.ZodOptional<z.ZodString>;
}, z.core.$strip>;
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
export declare const queueSchema: z.ZodObject<{
    steering: z.ZodArray<z.ZodString>;
    followUp: z.ZodArray<z.ZodString>;
}, z.core.$strip>;
/** One session's last exchange, for a history picker's preview. */
export declare const sessionPreviewSchema: z.ZodObject<{
    harnessId: z.ZodString;
    workspaceId: z.ZodString;
    sessionId: z.ZodString;
}, z.core.$strip>;
/** A session to resume from a terminal, outside awui ("Copy resume command"). */
export declare const resumeCommandSchema: z.ZodObject<{
    harnessId: z.ZodString;
    workspaceId: z.ZodString;
    sessionId: z.ZodString;
}, z.core.$strip>;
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
export declare const forkChatSchema: z.ZodObject<{
    through: z.ZodNumber;
}, z.core.$strip>;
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
export declare const branchChatSchema: z.ZodObject<{
    leafId: z.ZodString;
}, z.core.$strip>;
/** Replace user turn `turn` (1-based, as fork counts) and everything after it with a new prompt, in place. */
/** Continue this chat in another harness: transcript seed plus an optional first prompt. */
/** A chain runs at most this many steps. */
export declare const MAX_CHAIN_STEPS = 10;
/**
 * A step a chat runs once its run settles on its own, kept by the server so
 * it happens with no browser open: send a message (a new run), or hand the
 * chat off to another harness (the rest of the chain goes with it).
 */
export type ChainStep = {
    id: string;
} & ({
    kind: "send";
    text: string;
} | {
    kind: "handoff";
    harness: string;
    prompt?: string;
});
/** A chat's whole chain, replaced; `resume` lets a paused one go on. */
/** A usage-limit continuation: when to send "continue", or null to call it off. */
export declare const continueAtSchema: z.ZodObject<{
    at: z.ZodNullable<z.ZodNumber>;
}, z.core.$strip>;
export declare const chainSchema: z.ZodObject<{
    steps: z.ZodArray<z.ZodDiscriminatedUnion<[z.ZodObject<{
        kind: z.ZodLiteral<"send">;
        text: z.ZodString;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"handoff">;
        harness: z.ZodString;
        prompt: z.ZodOptional<z.ZodString>;
    }, z.core.$strip>], "kind">>;
    resume: z.ZodOptional<z.ZodBoolean>;
}, z.core.$strip>;
export declare const handoffSchema: z.ZodObject<{
    harness: z.ZodString;
    through: z.ZodOptional<z.ZodNumber>;
    prompt: z.ZodOptional<z.ZodString>;
    how: z.ZodOptional<z.ZodEnum<{
        copy: "copy";
        summary: "summary";
    }>>;
    model: z.ZodOptional<z.ZodString>;
    writer: z.ZodOptional<z.ZodObject<{
        harness: z.ZodOptional<z.ZodString>;
        model: z.ZodOptional<z.ZodString>;
    }, z.core.$strict>>;
}, z.core.$strip>;
/** What a handoff did: the new chat, and how it got the conversation. */
export interface HandoffResult {
    /** The new chat's id, also at the top level because a retry's replay keeps only these fields and the client then reads the chat by it. */
    chatId: string;
    snapshot: ChatSnapshot;
    how: HandoffDone;
    /** Turns carried over, copied or summarised (the older ones a summary folds into a line count too). */
    turns: number;
    writer?: {
        harness: string;
        model: string | null;
    };
    /** Why a requested written summary fell back to awui's own. */
    fallback: string | null;
}
/** Image types both harnesses and the major providers accept. */
export declare const IMAGE_MIME_TYPES: readonly ["image/png", "image/jpeg", "image/gif", "image/webp"];
export type ImageMimeType = (typeof IMAGE_MIME_TYPES)[number];
export declare const MAX_IMAGES = 8;
/** Per image, after the browser's downscaling; Anthropic's API refuses anything larger. */
export declare const MAX_IMAGE_BYTES: number;
/** A pasted, dropped, or picked image, base64-encoded. The harness resizes it further for the model. */
export interface ImageAttachment {
    mimeType: ImageMimeType;
    data: string;
}
export declare const imageAttachmentSchema: z.ZodObject<{
    mimeType: z.ZodEnum<{
        "image/gif": "image/gif";
        "image/jpeg": "image/jpeg";
        "image/png": "image/png";
        "image/webp": "image/webp";
    }>;
    data: z.ZodString;
}, z.core.$strip>;
/** A big text blob pasted into the composer, parked server-side as a file the agent can read. */
export declare const MAX_PASTE_BYTES: number;
export interface PasteAttachment {
    id: string;
    path: string;
    bytes: number;
    lines: number;
}
/** The client may only reference a paste the server issued (id); the path is server-owned. */
export declare const pasteRefSchema: z.ZodObject<{
    id: z.ZodString;
}, z.core.$strip>;
export declare const uploadPasteSchema: z.ZodObject<{
    text: z.ZodString;
}, z.core.$strip>;
export declare const rewindSchema: z.ZodObject<{
    turn: z.ZodNumber;
    text: z.ZodString;
    images: z.ZodDefault<z.ZodArray<z.ZodObject<{
        mimeType: z.ZodEnum<{
            "image/gif": "image/gif";
            "image/jpeg": "image/jpeg";
            "image/png": "image/png";
            "image/webp": "image/webp";
        }>;
        data: z.ZodString;
    }, z.core.$strip>>>;
}, z.core.$strip>;
export declare const sendMessageSchema: z.ZodObject<{
    text: z.ZodString;
    images: z.ZodDefault<z.ZodArray<z.ZodObject<{
        mimeType: z.ZodEnum<{
            "image/gif": "image/gif";
            "image/jpeg": "image/jpeg";
            "image/png": "image/png";
            "image/webp": "image/webp";
        }>;
        data: z.ZodString;
    }, z.core.$strip>>>;
    attachments: z.ZodDefault<z.ZodArray<z.ZodObject<{
        id: z.ZodString;
    }, z.core.$strip>>>;
    mode: z.ZodDefault<z.ZodEnum<{
        followUp: "followUp";
        normal: "normal";
        steer: "steer";
        stopAndSend: "stopAndSend";
    }>>;
    compactFirst: z.ZodOptional<z.ZodBoolean>;
}, z.core.$strip>;
export declare const patchConfigSchema: z.ZodObject<{
    model: z.ZodOptional<z.ZodString>;
    thinkingLevel: z.ZodOptional<z.ZodString>;
    permissionMode: z.ZodOptional<z.ZodString>;
    agent: z.ZodOptional<z.ZodString>;
}, z.core.$strip>;
/** A chat's settings change: model, primary agent, and thinking only while idle; permission mode at any time. */
export type ConfigPatch = {
    model?: string;
    thinkingLevel?: string;
    permissionMode?: string;
    agent?: string;
};
export declare const createThreadSchema: z.ZodObject<{
    anchor: z.ZodObject<{
        path: z.ZodString;
        side: z.ZodEnum<{
            add: "add";
            ctx: "ctx";
            del: "del";
        }>;
        line: z.ZodNullable<z.ZodNumber>;
        hash: z.ZodString;
        text: z.ZodString;
    }, z.core.$strip>;
    text: z.ZodString;
}, z.core.$strip>;
export declare const replySchema: z.ZodObject<{
    text: z.ZodString;
}, z.core.$strip>;
export declare const threadStatusSchema: z.ZodObject<{
    status: z.ZodEnum<{
        open: "open";
        resolved: "resolved";
    }>;
}, z.core.$strip>;
/** Line moves one client's reconciliation pass found: the anchor's hash matched at another line. */
export declare const reanchorSchema: z.ZodObject<{
    moves: z.ZodArray<z.ZodObject<{
        id: z.ZodString;
        line: z.ZodNumber;
    }, z.core.$strip>>;
}, z.core.$strip>;
/**
 * Send the chat's open threads as one prompt. `stale` names the threads whose line
 * no longer matches this client's diffs: the server composes the prompt, so the
 * client has to say which pins it could not find (the prompt says so beside them).
 */
export declare const sendThreadsSchema: z.ZodObject<{
    target: z.ZodDiscriminatedUnion<[z.ZodObject<{
        kind: z.ZodLiteral<"chat">;
        chatId: z.ZodString;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"new">;
        harnessId: z.ZodString;
    }, z.core.$strip>], "kind">;
    mode: z.ZodOptional<z.ZodEnum<{
        followUp: "followUp";
        normal: "normal";
    }>>;
    stale: z.ZodDefault<z.ZodArray<z.ZodString>>;
}, z.core.$strip>;
export declare const renameSchema: z.ZodObject<{
    name: z.ZodString;
}, z.core.$strip>;
export declare const pushSubscriptionSchema: z.ZodObject<{
    endpoint: z.ZodString;
}, z.core.$strip>;
export declare const pushTestSchema: z.ZodObject<{
    endpoint: z.ZodOptional<z.ZodString>;
}, z.core.$strip>;
/** A web client's presence report: which chat or room this tab shows, and whether the user visibly sees it. */
export declare const presenceSchema: z.ZodObject<{
    clientId: z.ZodString;
    chatId: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    roomId: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    visible: z.ZodBoolean;
    focused: z.ZodBoolean;
}, z.core.$strip>;
export type PresenceReport = z.infer<typeof presenceSchema>;
export declare const restoreSchema: z.ZodObject<{
    paths: z.ZodArray<z.ZodString>;
}, z.core.$strip>;
export declare const putBackSchema: z.ZodObject<{
    tree: z.ZodString;
    paths: z.ZodOptional<z.ZodArray<z.ZodString>>;
}, z.core.$strip>;
export declare const RUN_SHELLS: readonly ["bash", "sh", "zsh", "fish"];
export type RunShell = (typeof RUN_SHELLS)[number];
/** Run one command line from a shell code block, in the chat's project folder. */
export declare const runCommandSchema: z.ZodObject<{
    command: z.ZodString;
    shell: z.ZodDefault<z.ZodEnum<{
        bash: "bash";
        fish: "fish";
        sh: "sh";
        zsh: "zsh";
    }>>;
}, z.core.$strip>;
/** Files for a git action: relative to the project, and only ones its status lists. */
export declare const gitPathsSchema: z.ZodObject<{
    paths: z.ZodArray<z.ZodString>;
}, z.core.$strip>;
/** A commit message; the commit takes whatever is staged. */
export declare const gitCommitSchema: z.ZodObject<{
    message: z.ZodString;
}, z.core.$strip>;
export interface RunResult {
    /** Null when the shell could not start or a signal ended it. */
    exitCode: number | null;
    /** Standard output and error, interleaved as they came. */
    output: string;
    truncated: boolean;
    timedOut: boolean;
    durationMs: number;
}
/**
 * A mark only the server sets: the hibernation scheduler's `parked`, how a session began,
 * and the bot it belongs to. The marks route takes none of them, so a client that could
 * set one could hide a live chat's harness, claim an origin, or tag a session with a bot
 * that is not its own.
 */
export declare const SERVER_MARK_KEYS: readonly ["parked", "origin", "bot"];
/** The server-only mark a request names, if any: the marks routes refuse it instead of stripping it. */
export declare const serverMarkKeyIn: (raw: unknown) => (typeof SERVER_MARK_KEYS)[number] | undefined;
/** Pin or archive a session; pinning unarchives it and archiving unpins it. */
export declare const sessionMarkSchema: z.ZodObject<{
    pinned: z.ZodOptional<z.ZodBoolean>;
    archived: z.ZodOptional<z.ZodBoolean>;
    settled: z.ZodOptional<z.ZodBoolean>;
    snoozedUntil: z.ZodOptional<z.ZodNullable<z.ZodNumber>>;
    replace: z.ZodOptional<z.ZodBoolean>;
    unread: z.ZodOptional<z.ZodBoolean>;
    sessionId: z.ZodString;
}, z.core.$strip>;
/** The same change for a selection, applied with one write. */
export declare const sessionBulkMarkSchema: z.ZodObject<{
    pinned: z.ZodOptional<z.ZodBoolean>;
    archived: z.ZodOptional<z.ZodBoolean>;
    settled: z.ZodOptional<z.ZodBoolean>;
    snoozedUntil: z.ZodOptional<z.ZodNullable<z.ZodNumber>>;
    replace: z.ZodOptional<z.ZodBoolean>;
    unread: z.ZodOptional<z.ZodBoolean>;
    ids: z.ZodArray<z.ZodString>;
}, z.core.$strip>;
/** The marks a session can carry, as the server keeps them. */
/** A project's sessions in a hand-made order, for one harness: the whole list, first to last. */
export declare const sessionOrderSchema: z.ZodObject<{
    harnessId: z.ZodString;
    workspaceId: z.ZodString;
    ids: z.ZodArray<z.ZodString>;
}, z.core.$strip>;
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
export declare const compactSchema: z.ZodObject<{
    instructions: z.ZodOptional<z.ZodString>;
}, z.core.$strip>;
/** A denial may explain the correction the agent should make. It is never a second implicit approval. */
export declare const MAX_DENIAL_REASON_CHARS = 4000;
export declare const answerSchema: z.ZodObject<{
    answer: z.ZodDiscriminatedUnion<[z.ZodObject<{
        kind: z.ZodLiteral<"select">;
        value: z.ZodString;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"confirm">;
        confirmed: z.ZodBoolean;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"input">;
        value: z.ZodString;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"editor">;
        value: z.ZodString;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"form">;
        data: z.ZodRecord<z.ZodString, z.ZodUnion<readonly [z.ZodString, z.ZodNumber, z.ZodArray<z.ZodString>]>>;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"cancel">;
    }, z.core.$strip>], "kind">;
    denialReason: z.ZodOptional<z.ZodString>;
}, z.core.$strict>;
export declare const roomAnswerSchema: z.ZodObject<{
    answer: z.ZodDiscriminatedUnion<[z.ZodObject<{
        kind: z.ZodLiteral<"select">;
        value: z.ZodString;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"confirm">;
        confirmed: z.ZodBoolean;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"input">;
        value: z.ZodString;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"editor">;
        value: z.ZodString;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"form">;
        data: z.ZodRecord<z.ZodString, z.ZodUnion<readonly [z.ZodString, z.ZodNumber, z.ZodArray<z.ZodString>]>>;
    }, z.core.$strip>, z.ZodObject<{
        kind: z.ZodLiteral<"cancel">;
    }, z.core.$strip>], "kind">;
    denialReason: z.ZodOptional<z.ZodString>;
}, z.core.$strict>;
/**
 * One orchestration tool call from a chat's harness child: the tool's name and the
 * arguments the model produced. The per-tool schema lives in orchestration/tools.ts,
 * which validates `args`; this checks only the envelope.
 */
export declare const htmlRenderActionThemeSchema: z.ZodObject<{
    appearance: z.ZodEnum<{
        dark: "dark";
        light: "light";
    }>;
    variables: z.ZodRecord<z.ZodString, z.ZodString>;
}, z.core.$strict>;
export declare const renderActionSchema: z.ZodDiscriminatedUnion<[z.ZodObject<{
    theme: z.ZodOptional<z.ZodObject<{
        appearance: z.ZodEnum<{
            dark: "dark";
            light: "light";
        }>;
        variables: z.ZodRecord<z.ZodString, z.ZodString>;
    }, z.core.$strict>>;
    action: z.ZodLiteral<"snapshot">;
    renderId: z.ZodString;
    selector: z.ZodOptional<z.ZodString>;
}, z.core.$strict>, z.ZodObject<{
    action: z.ZodLiteral<"click">;
    renderId: z.ZodString;
    selector: z.ZodString;
}, z.core.$strict>, z.ZodObject<{
    action: z.ZodLiteral<"fill">;
    renderId: z.ZodString;
    selector: z.ZodString;
    value: z.ZodString;
}, z.core.$strict>, z.ZodObject<{
    action: z.ZodLiteral<"scroll">;
    renderId: z.ZodString;
    amount: z.ZodNumber;
}, z.core.$strict>, z.ZodObject<{
    theme: z.ZodOptional<z.ZodObject<{
        appearance: z.ZodEnum<{
            dark: "dark";
            light: "light";
        }>;
        variables: z.ZodRecord<z.ZodString, z.ZodString>;
    }, z.core.$strict>>;
    action: z.ZodLiteral<"screenshot">;
    renderId: z.ZodString;
}, z.core.$strict>, z.ZodObject<{
    action: z.ZodLiteral<"close">;
    renderId: z.ZodString;
}, z.core.$strict>], "action">;
export type RenderAction = z.infer<typeof renderActionSchema>;
export declare const orchCallSchema: z.ZodObject<{
    tool: z.ZodString;
    args: z.ZodOptional<z.ZodUnknown>;
}, z.core.$strict>;
export type OauthAccountChoice = {
    provider: string;
    index: number;
    /** The harness's provider-local id, not email/token/secret. */
    id: string;
    supported: boolean;
    current?: boolean;
};
export declare const accountSelectionSchema: z.ZodObject<{
    id: z.ZodString;
}, z.core.$strict>;
export interface PrWatchView {
    url: string;
    title: string;
    state: string;
    isDraft: boolean;
    checks: Array<{
        name: string;
        state: string;
        link: string | null;
    }>;
    failingRuns: Array<{
        name: string;
        runId: string | null;
    }>;
    reviewExcerpts: string[];
    /** How many owner-scoped activity prompts have been delivered; baseline registration never wakes. */
    deliveredCount: number;
}
export declare const prUrlSchema: z.ZodString;
export declare const prWatchSchema: z.ZodObject<{
    url: z.ZodString;
}, z.core.$strict>;
export declare const prUnwatchSchema: z.ZodObject<{
    url: z.ZodString;
}, z.core.$strict>;
export declare const prRepairSchema: z.ZodObject<{
    url: z.ZodString;
    harnessId: z.ZodOptional<z.ZodString>;
}, z.core.$strict>;
export type PrRepairInput = z.infer<typeof prRepairSchema>;
export declare const prTourRequestSchema: z.ZodObject<{
    pr: z.ZodCoercedNumber<unknown>;
    regenerate: z.ZodPipe<z.ZodDefault<z.ZodEnum<{
        false: "false";
        true: "true";
    }>>, z.ZodTransform<boolean, "false" | "true">>;
}, z.core.$strict>;
export type { CodeBucket } from "./breakdown.js";
import type { CodeBucket } from "./breakdown.js";
export type TourFile = {
    path: string;
    bucket: CodeBucket;
    diff: ToolDiff | null;
    note?: string;
};
export type Tour = {
    pr: number;
    title: string;
    files: TourFile[];
    head: string;
    truncated: boolean;
};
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
export declare const delegationRolePatchSchema: z.ZodObject<{
    id: z.ZodString;
    route: z.ZodString;
    prompt: z.ZodOptional<z.ZodString>;
    access: z.ZodOptional<z.ZodEnum<{
        "read-only": "read-only";
        write: "write";
    }>>;
    isolation: z.ZodOptional<z.ZodEnum<{
        none: "none";
        worktree: "worktree";
    }>>;
    harness: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    model: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    thinkingLevel: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    fallbackHarness: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    maxPerTask: z.ZodOptional<z.ZodNumber>;
    maxConcurrent: z.ZodOptional<z.ZodNumber>;
    maxPerSession: z.ZodOptional<z.ZodNumber>;
    maxDepth: z.ZodOptional<z.ZodNumber>;
}, z.core.$strict>;
/** config.yml's settings as the Settings dialog shows them; the password itself never leaves the server. */
export interface ServerSettingsValues {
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
    statusPlace: StatusPlace | null;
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
export declare const INSTANCE_BASE_IDS: readonly ["pi", "omp", "claude", "codex", "grok", "dsh"];
export type InstanceBaseId = (typeof INSTANCE_BASE_IDS)[number];
/** The built-in an instance's id names (`claude-work` → claude), for a client that has only the id; null for any other id. */
export declare function instanceBaseOf(id: string | null | undefined): InstanceBaseId | null;
/** The variable that moves each one's folder: an instance needs its own, or it would share its base's sessions. */
export declare const INSTANCE_FOLDER_VARS: Record<InstanceBaseId, string>;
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
export declare const agentProfilePatchSchema: z.ZodObject<{
    name: z.ZodString;
    harness: z.ZodString;
    model: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    thinking: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    permissionMode: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    note: z.ZodOptional<z.ZodNullable<z.ZodString>>;
}, z.core.$strict>;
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
    signInMethods?: Array<{
        id: string;
        name: string;
    }>;
}
/** How an MCP server is reached: a program it runs, an HTTP endpoint, or an entry awui could not classify. */
export declare const MCP_TRANSPORTS: readonly ["stdio", "http", "unknown"];
export type McpTransport = (typeof MCP_TRANSPORTS)[number];
/** Most harnesses one inventory groups, and most servers one harness's file is listed with. */
export declare const MAX_MCP_GROUPS = 24;
export declare const MAX_MCP_SERVERS = 40;
/**
 * One MCP server as a harness's own config names it: the name, how it is reached, and the
 * program or the endpoint's host. Never its arguments, its environment, or its headers: an
 * env value is where the token is, so this shape cannot carry one.
 */
export declare const mcpServerEntrySchema: z.ZodObject<{
    name: z.ZodString;
    transport: z.ZodEnum<{
        http: "http";
        stdio: "stdio";
        unknown: "unknown";
    }>;
    target: z.ZodString;
    disabled: z.ZodBoolean;
    awuiOwn: z.ZodBoolean;
}, z.core.$strip>;
export type McpServerEntry = z.infer<typeof mcpServerEntrySchema>;
/**
 * One harness's servers, read from its own user-level config: where the list came from, and
 * why it is empty or short when it is (`note`). The Awui harness gets a group of this shape too,
 * shown apart from the coding harnesses because bots call connectors from its own agent folder.
 */
export declare const mcpInventoryGroupSchema: z.ZodObject<{
    harnessId: z.ZodString;
    displayName: z.ZodString;
    installed: z.ZodBoolean;
    source: z.ZodNullable<z.ZodString>;
    note: z.ZodNullable<z.ZodString>;
    servers: z.ZodArray<z.ZodObject<{
        name: z.ZodString;
        transport: z.ZodEnum<{
            http: "http";
            stdio: "stdio";
            unknown: "unknown";
        }>;
        target: z.ZodString;
        disabled: z.ZodBoolean;
        awuiOwn: z.ZodBoolean;
    }, z.core.$strip>>;
}, z.core.$strip>;
export type McpInventoryGroup = z.infer<typeof mcpInventoryGroupSchema>;
/** GET /api/mcp/inventory: read-only, user-level MCP servers per harness, and the Awui harness's own list. */
export declare const mcpInventorySchema: z.ZodObject<{
    scope: z.ZodString;
    groups: z.ZodArray<z.ZodObject<{
        harnessId: z.ZodString;
        displayName: z.ZodString;
        installed: z.ZodBoolean;
        source: z.ZodNullable<z.ZodString>;
        note: z.ZodNullable<z.ZodString>;
        servers: z.ZodArray<z.ZodObject<{
            name: z.ZodString;
            transport: z.ZodEnum<{
                http: "http";
                stdio: "stdio";
                unknown: "unknown";
            }>;
            target: z.ZodString;
            disabled: z.ZodBoolean;
            awuiOwn: z.ZodBoolean;
        }, z.core.$strip>>;
    }, z.core.$strip>>;
    awui: z.ZodObject<{
        harnessId: z.ZodString;
        displayName: z.ZodString;
        installed: z.ZodBoolean;
        source: z.ZodNullable<z.ZodString>;
        note: z.ZodNullable<z.ZodString>;
        servers: z.ZodArray<z.ZodObject<{
            name: z.ZodString;
            transport: z.ZodEnum<{
                http: "http";
                stdio: "stdio";
                unknown: "unknown";
            }>;
            target: z.ZodString;
            disabled: z.ZodBoolean;
            awuiOwn: z.ZodBoolean;
        }, z.core.$strip>>;
    }, z.core.$strip>;
}, z.core.$strip>;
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
export declare const harnessLaunchPatchSchema: z.ZodObject<{
    id: z.ZodString;
    command: z.ZodOptional<z.ZodString>;
    args: z.ZodOptional<z.ZodArray<z.ZodString>>;
    env: z.ZodOptional<z.ZodRecord<z.ZodString, z.ZodString>>;
}, z.core.$strict>;
/** One instance as the dialog saves it; its launch rides in `harnessLaunch` under its id. */
export declare const harnessInstancePatchSchema: z.ZodObject<{
    id: z.ZodString;
    of: z.ZodEnum<{
        claude: "claude";
        codex: "codex";
        dsh: "dsh";
        grok: "grok";
        omp: "omp";
        pi: "pi";
    }>;
    name: z.ZodString;
}, z.core.$strict>;
/** One ACP agent as the dialog saves it (config.yml's `harnesses.acp` entry, camelCase on the wire). */
export declare const acpAgentPatchSchema: z.ZodObject<{
    id: z.ZodString;
    name: z.ZodOptional<z.ZodString>;
    command: z.ZodString;
    args: z.ZodOptional<z.ZodArray<z.ZodString>>;
    env: z.ZodOptional<z.ZodRecord<z.ZodString, z.ZodString>>;
    authMethod: z.ZodOptional<z.ZodNullable<z.ZodString>>;
}, z.core.$strict>;
/** The dialog's Test: one saved entry, by id (its stored environment included). */
export declare const acpTestSchema: z.ZodObject<{
    id: z.ZodString;
}, z.core.$strict>;
/** Which executable commands the server's own PATH and explicit files hold; no paths in the verdict. */
export declare const acpDetectSchema: z.ZodObject<{
    commands: z.ZodArray<z.ZodString>;
}, z.core.$strict>;
export interface AcpDetectResponse {
    found: Record<string, boolean>;
}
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
export declare const settingsPatchSchema: z.ZodObject<{
    port: z.ZodOptional<z.ZodNumber>;
    host: z.ZodOptional<z.ZodEnum<{
        "0.0.0.0": "0.0.0.0";
        "127.0.0.1": "127.0.0.1";
    }>>;
    username: z.ZodOptional<z.ZodString>;
    password: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    workspaceRoots: z.ZodOptional<z.ZodArray<z.ZodString>>;
    allowedHosts: z.ZodOptional<z.ZodArray<z.ZodString>>;
    allowedTailscaleUsers: z.ZodOptional<z.ZodArray<z.ZodString>>;
    theme: z.ZodOptional<z.ZodNullable<z.ZodEnum<{
        base16: "base16";
        custom: "custom";
        dark: "dark";
        light: "light";
        system: "system";
    }>>>;
    themeScheme: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    textScale: z.ZodOptional<z.ZodNullable<z.ZodNumber>>;
    chatWidth: z.ZodOptional<z.ZodNullable<z.ZodEnum<{
        comfortable: "comfortable";
        full: "full";
        wide: "wide";
    }>>>;
    density: z.ZodOptional<z.ZodNullable<z.ZodEnum<{
        comfortable: "comfortable";
        compact: "compact";
    }>>>;
    sidebarStyle: z.ZodOptional<z.ZodNullable<z.ZodEnum<{
        compact: "compact";
        separated: "separated";
    }>>>;
    toolStyle: z.ZodOptional<z.ZodNullable<z.ZodEnum<{
        cards: "cards";
        lines: "lines";
        zen: "zen";
    }>>>;
    statusPlace: z.ZodOptional<z.ZodNullable<z.ZodEnum<{
        auto: "auto";
        composer: "composer";
        panel: "panel";
    }>>>;
    font: z.ZodOptional<z.ZodNullable<z.ZodEnum<{
        bundled: "bundled";
        system: "system";
    }>>>;
    autocollapseSidebar: z.ZodOptional<z.ZodBoolean>;
    showStatusBar: z.ZodOptional<z.ZodBoolean>;
    herdr: z.ZodOptional<z.ZodBoolean>;
    orchestrationEnabled: z.ZodOptional<z.ZodBoolean>;
    orchestrationAllowedModels: z.ZodOptional<z.ZodArray<z.ZodString>>;
    orchestrationDeniedModels: z.ZodOptional<z.ZodArray<z.ZodString>>;
    orchestrationRoles: z.ZodOptional<z.ZodArray<z.ZodObject<{
        id: z.ZodString;
        route: z.ZodString;
        prompt: z.ZodOptional<z.ZodString>;
        access: z.ZodOptional<z.ZodEnum<{
            "read-only": "read-only";
            write: "write";
        }>>;
        isolation: z.ZodOptional<z.ZodEnum<{
            none: "none";
            worktree: "worktree";
        }>>;
        harness: z.ZodOptional<z.ZodNullable<z.ZodString>>;
        model: z.ZodOptional<z.ZodNullable<z.ZodString>>;
        thinkingLevel: z.ZodOptional<z.ZodNullable<z.ZodString>>;
        fallbackHarness: z.ZodOptional<z.ZodNullable<z.ZodString>>;
        maxPerTask: z.ZodOptional<z.ZodNumber>;
        maxConcurrent: z.ZodOptional<z.ZodNumber>;
        maxPerSession: z.ZodOptional<z.ZodNumber>;
        maxDepth: z.ZodOptional<z.ZodNumber>;
    }, z.core.$strict>>>;
    desktopBackground: z.ZodOptional<z.ZodBoolean>;
    acpAgents: z.ZodOptional<z.ZodArray<z.ZodObject<{
        id: z.ZodString;
        name: z.ZodOptional<z.ZodString>;
        command: z.ZodString;
        args: z.ZodOptional<z.ZodArray<z.ZodString>>;
        env: z.ZodOptional<z.ZodRecord<z.ZodString, z.ZodString>>;
        authMethod: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    }, z.core.$strict>>>;
    harnessLaunch: z.ZodOptional<z.ZodArray<z.ZodObject<{
        id: z.ZodString;
        command: z.ZodOptional<z.ZodString>;
        args: z.ZodOptional<z.ZodArray<z.ZodString>>;
        env: z.ZodOptional<z.ZodRecord<z.ZodString, z.ZodString>>;
    }, z.core.$strict>>>;
    harnessInstances: z.ZodOptional<z.ZodArray<z.ZodObject<{
        id: z.ZodString;
        of: z.ZodEnum<{
            claude: "claude";
            codex: "codex";
            dsh: "dsh";
            grok: "grok";
            omp: "omp";
            pi: "pi";
        }>;
        name: z.ZodString;
    }, z.core.$strict>>>;
    modelPrefs: z.ZodOptional<z.ZodObject<{
        favorites: z.ZodOptional<z.ZodArray<z.ZodString>>;
        hidden: z.ZodOptional<z.ZodArray<z.ZodString>>;
        custom: z.ZodOptional<z.ZodArray<z.ZodObject<{
            key: z.ZodString;
            name: z.ZodOptional<z.ZodString>;
        }, z.core.$strict>>>;
        harness: z.ZodString;
    }, z.core.$strict>>;
    agentProfiles: z.ZodOptional<z.ZodArray<z.ZodObject<{
        name: z.ZodString;
        harness: z.ZodString;
        model: z.ZodOptional<z.ZodNullable<z.ZodString>>;
        thinking: z.ZodOptional<z.ZodNullable<z.ZodString>>;
        permissionMode: z.ZodOptional<z.ZodNullable<z.ZodString>>;
        note: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    }, z.core.$strict>>>;
    harnessOrder: z.ZodOptional<z.ZodArray<z.ZodString>>;
    harnessesOff: z.ZodOptional<z.ZodArray<z.ZodString>>;
    harnessCheckMinutes: z.ZodOptional<z.ZodNumber>;
    normalizerEnabled: z.ZodOptional<z.ZodBoolean>;
    normalizerBackend: z.ZodOptional<z.ZodEnum<{
        "command-code-jev": "command-code-jev";
        jev: "jev";
        "local-clef-flash": "local-clef-flash";
        "workers-ai-clef-flash": "workers-ai-clef-flash";
    }>>;
    normalizerEndpoint: z.ZodOptional<z.ZodString>;
    normalizerJevBaseUrl: z.ZodOptional<z.ZodString>;
    normalizerJevModel: z.ZodOptional<z.ZodString>;
    normalizerCloudflareAccountId: z.ZodOptional<z.ZodString>;
    normalizerMinChoiceProbability: z.ZodOptional<z.ZodNumber>;
    normalizerMinNoul: z.ZodOptional<z.ZodNumber>;
    normalizerCache: z.ZodOptional<z.ZodBoolean>;
    normalizerTimeoutMs: z.ZodOptional<z.ZodNullable<z.ZodNumber>>;
    normalizerAllowFreeText: z.ZodOptional<z.ZodBoolean>;
    normalizerJevApiKey: z.ZodOptional<z.ZodString>;
    normalizerCommandCodeApiKey: z.ZodOptional<z.ZodString>;
    normalizerCloudflareApiToken: z.ZodOptional<z.ZodString>;
}, z.core.$strict>;
export type SettingsPatch = z.infer<typeof settingsPatchSchema>;
/** The fixed grant vocabulary, mirrored here so clients validate against the same words. */
export declare const GRANT_VALUES: readonly ["chat.read", "chat.write", "chat.approve", "settings.manage", "workspaces.manage", "routines.manage", "boards.manage"];
export type GrantValue = (typeof GRANT_VALUES)[number];
/** A new invitation from the Settings dialog: one name and the grants it allows. */
export declare const inviteCreateSchema: z.ZodObject<{
    name: z.ZodString;
    grants: z.ZodArray<z.ZodEnum<{
        "boards.manage": "boards.manage";
        "chat.approve": "chat.approve";
        "chat.read": "chat.read";
        "chat.write": "chat.write";
        "routines.manage": "routines.manage";
        "settings.manage": "settings.manage";
        "workspaces.manage": "workspaces.manage";
    }>>;
}, z.core.$strict>;
export type InviteCreate = z.infer<typeof inviteCreateSchema>;
/** An edit in place: `grants: null` keeps them, an empty list strips every grant on purpose. */
export declare const invitePatchSchema: z.ZodObject<{
    name: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    grants: z.ZodOptional<z.ZodNullable<z.ZodArray<z.ZodEnum<{
        "boards.manage": "boards.manage";
        "chat.approve": "chat.approve";
        "chat.read": "chat.read";
        "chat.write": "chat.write";
        "routines.manage": "routines.manage";
        "settings.manage": "settings.manage";
        "workspaces.manage": "workspaces.manage";
    }>>>>;
}, z.core.$strict>;
export type InvitePatch = z.infer<typeof invitePatchSchema>;
/**
 * A sign-in bound to one invitation: the invitation's id and the secret shown once at
 * creation, never the owner's password. The cookie carries the id only.
 */
export declare const inviteSignInSchema: z.ZodObject<{
    invite: z.ZodString;
    inviteSecret: z.ZodString;
}, z.core.$strict>;
/** Bound for every Board payload; the plan's defaults (see .todo/awui.md §11). */
export declare const BOARD_MAX_BOTS = 100;
/** How many preferred delegates a bot may name. */
export declare const BOARD_MAX_PREFERRED_BOTS = 8;
export declare const BOARD_MAX_ROOMS = 50;
export declare const BOARD_MAX_MEMBERS = 12;
export declare const BOARD_MAX_DIRECT_RESPONDERS = 4;
export declare const BOARD_CONSULT_DEPTH = 1;
export declare const BOARD_MAX_CONSULT_REQUESTS = 4;
export declare const BOARD_MAX_INVOCATIONS = 8;
export declare const BOARD_MAX_INVOCATIONS_PER_MEMBER = 3;
export declare const BOARD_TURN_WALL_CLOCK_MS = 180000;
export declare const BOARD_QUEUE_MAX = 20;
/** The consult control document a direct responder may end with (§9). */
export declare const BOARD_CONTROL_MAX_BYTES: number;
/** Consultation questions are bounded apart from the message cap. */
export declare const BOARD_MAX_QUESTION_CHARS = 4000;
/** Missed-history window per invocation: records and characters, with an explicit omission marker past it. */
export declare const BOARD_CONTEXT_MAX_RECORDS = 40;
export declare const BOARD_CONTEXT_MAX_CHARS = 24000;
/** Records per snapshot or history page. */
export declare const BOARD_HISTORY_PAGE = 100;
/** Projected ChatItems kept per bot run (bounded like tool output). */
export declare const BOARD_MAX_RUN_ITEMS = 400;
export declare const BOARD_MAX_INSTRUCTIONS_CHARS = 8000;
export declare const BOARD_MAX_BOT_NAME_CHARS = 64;
/** A bot's memory as injected: hard cap, so a long work log cannot eat the window. */
export declare const BOARD_MAX_MEMORY_BYTES: number;
/** One memory row's bounds: short lines, never a transcript paste. */
export declare const BOARD_MAX_MEMORY_RULES = 50;
export declare const BOARD_MAX_MEMORY_PREFS = 50;
export declare const BOARD_MAX_MEMORY_WORKLOG = 200;
export declare const BOARD_MAX_MEMORY_ROW_CHARS = 500;
export declare const BOARD_MAX_ROLE_CHARS = 64;
/** A mention handle: safe characters, unique per room (case-insensitive). */
export declare const BOARD_HANDLE_PATTERN: RegExp;
/** A reusable bot: one harness, one model, its own instructions. Credentials never appear here. */
export interface BotProfile {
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
    /** An Awui-harness bot that may delegate to bots on any harness: its threads get the orchestration tools. */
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
export type RoomRecord = {
    kind: "user";
    id: string;
    seq: number;
    at: number;
    turnId: string;
    text: string;
    mentions: string[];
} | {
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
} | {
    kind: "consultation";
    id: string;
    seq: number;
    at: number;
    turnId: string;
    fromMemberId: string;
    toMemberId: string;
    question: string;
    outcome: "requested" | "refused" | "answered" | "failed";
    reason?: string;
} | {
    kind: "notice";
    id: string;
    seq: number;
    at: number;
    turnId: string | null;
    level: "info" | "warning" | "error";
    text: string;
    action?: NoticeAction;
};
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
export type RoomEvent = {
    type: "snapshot";
    snapshot: RoomSnapshot;
} | {
    type: "record";
    record: RoomRecord;
} | {
    type: "item";
    invocationId: string;
    item: ChatItem;
} | {
    type: "delta";
    invocationId: string;
    itemId: string;
    field: "text" | "thinking" | "output";
    append: string;
} | {
    type: "turn";
    turn: RoomTurnView;
} | {
    type: "queue";
    queued: RoomTurnView[];
} | {
    type: "request";
    request: RoomPendingRequest;
} | {
    type: "request_resolved";
    requestId: string;
    outcome: string;
    denialReason?: string;
} | {
    type: "usage";
    usage: BoardUsage;
} | {
    type: "room";
    room: RoomInfo;
} | {
    type: "disposed";
    reason: string;
};
export declare const botCreateSchema: z.ZodObject<{
    name: z.ZodString;
    harnessId: z.ZodString;
    model: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    thinkingLevel: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    instructions: z.ZodOptional<z.ZodString>;
    role: z.ZodOptional<z.ZodString>;
    accent: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    permissionMode: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    dispatcher: z.ZodOptional<z.ZodBoolean>;
    preferredBotIds: z.ZodOptional<z.ZodArray<z.ZodString>>;
    maxCost: z.ZodOptional<z.ZodNullable<z.ZodNumber>>;
    maxInvocations: z.ZodOptional<z.ZodNullable<z.ZodNumber>>;
    memoryEnabled: z.ZodOptional<z.ZodBoolean>;
    autoAcceptWorklog: z.ZodOptional<z.ZodBoolean>;
    tone: z.ZodOptional<z.ZodEnum<{
        plain: "plain";
        terse: "terse";
        warm: "warm";
    }>>;
}, z.core.$strict>;
export declare const botPatchSchema: z.ZodObject<{
    name: z.ZodOptional<z.ZodString>;
    model: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    thinkingLevel: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    instructions: z.ZodOptional<z.ZodString>;
    role: z.ZodOptional<z.ZodString>;
    accent: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    permissionMode: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    dispatcher: z.ZodOptional<z.ZodBoolean>;
    preferredBotIds: z.ZodOptional<z.ZodArray<z.ZodString>>;
    maxCost: z.ZodOptional<z.ZodNullable<z.ZodNumber>>;
    maxInvocations: z.ZodOptional<z.ZodNullable<z.ZodNumber>>;
    memoryEnabled: z.ZodOptional<z.ZodBoolean>;
    autoAcceptWorklog: z.ZodOptional<z.ZodBoolean>;
    tone: z.ZodOptional<z.ZodEnum<{
        plain: "plain";
        terse: "terse";
        warm: "warm";
    }>>;
}, z.core.$strip>;
/** One bot's memory as the editor saves it: short rows, never a transcript paste. */
export declare const botMemorySchema: z.ZodObject<{
    rules: z.ZodDefault<z.ZodArray<z.ZodString>>;
    preferences: z.ZodDefault<z.ZodArray<z.ZodString>>;
    worklog: z.ZodDefault<z.ZodArray<z.ZodString>>;
}, z.core.$strict>;
/** One-way import of a resident's notes into a bot's memory: name the resident, and the
 * server reads its own (already-redacted) notes — a client never supplies the rows. */
export declare const memoryImportSchema: z.ZodObject<{
    residentName: z.ZodString;
}, z.core.$strict>;
/** The global About you: who the user is, for every bot's injection. All user-edited. */
export declare const aboutYouSchema: z.ZodObject<{
    name: z.ZodDefault<z.ZodString>;
    timezone: z.ZodDefault<z.ZodString>;
    languages: z.ZodDefault<z.ZodString>;
}, z.core.$strict>;
/** One row change in the Memory tab: add, edit, delete, or pin (pin promotes to Rules). */
export declare const memoryRowOpSchema: z.ZodDiscriminatedUnion<[z.ZodObject<{
    op: z.ZodLiteral<"add">;
    kind: z.ZodEnum<{
        preference: "preference";
        rule: "rule";
        worklog: "worklog";
    }>;
    text: z.ZodString;
}, z.core.$strict>, z.ZodObject<{
    op: z.ZodLiteral<"edit">;
    kind: z.ZodEnum<{
        preference: "preference";
        rule: "rule";
        worklog: "worklog";
    }>;
    index: z.ZodNumber;
    text: z.ZodString;
}, z.core.$strict>, z.ZodObject<{
    op: z.ZodLiteral<"delete">;
    kind: z.ZodEnum<{
        preference: "preference";
        rule: "rule";
        worklog: "worklog";
    }>;
    index: z.ZodNumber;
}, z.core.$strict>, z.ZodObject<{
    op: z.ZodLiteral<"pin">;
    kind: z.ZodEnum<{
        preference: "preference";
        worklog: "worklog";
    }>;
    index: z.ZodNumber;
}, z.core.$strict>], "op">;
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
    added: Array<{
        kind: "rule" | "preference" | "worklog";
        text: string;
    }> | null;
    undone: boolean;
}
/** One row change applied: the memory as it stands, and the logged change behind Undo. */
export interface RowOpResult {
    memory: BotMemory;
    change: MemoryChange;
}
export declare const roomCreateSchema: z.ZodObject<{
    name: z.ZodString;
    topic: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    workspaceId: z.ZodString;
    members: z.ZodArray<z.ZodObject<{
        botId: z.ZodString;
        handle: z.ZodOptional<z.ZodString>;
        rank: z.ZodOptional<z.ZodNumber>;
        canLead: z.ZodOptional<z.ZodBoolean>;
        consultable: z.ZodOptional<z.ZodBoolean>;
        consultants: z.ZodDefault<z.ZodArray<z.ZodString>>;
    }, z.core.$strict>>;
    leadBotId: z.ZodOptional<z.ZodString>;
}, z.core.$strict>;
export declare const roomPatchSchema: z.ZodObject<{
    name: z.ZodOptional<z.ZodString>;
    topic: z.ZodOptional<z.ZodNullable<z.ZodString>>;
    archived: z.ZodOptional<z.ZodBoolean>;
    leadMemberId: z.ZodOptional<z.ZodString>;
    budgets: z.ZodOptional<z.ZodObject<{
        maxDirectResponders: z.ZodOptional<z.ZodNumber>;
        maxConsultRequests: z.ZodOptional<z.ZodNumber>;
        maxInvocations: z.ZodOptional<z.ZodNumber>;
        maxInvocationsPerMember: z.ZodOptional<z.ZodNumber>;
        turnWallClockMs: z.ZodOptional<z.ZodNumber>;
        queueMax: z.ZodOptional<z.ZodNumber>;
        maxCost: z.ZodOptional<z.ZodNullable<z.ZodNumber>>;
    }, z.core.$strict>>;
}, z.core.$strip>;
export declare const memberAddSchema: z.ZodObject<{
    botId: z.ZodString;
    handle: z.ZodString;
    rank: z.ZodOptional<z.ZodNumber>;
    canLead: z.ZodOptional<z.ZodBoolean>;
    consultable: z.ZodOptional<z.ZodBoolean>;
    consultants: z.ZodDefault<z.ZodArray<z.ZodString>>;
}, z.core.$strict>;
export declare const memberPatchSchema: z.ZodObject<{
    handle: z.ZodOptional<z.ZodString>;
    rank: z.ZodOptional<z.ZodNumber>;
    canLead: z.ZodOptional<z.ZodBoolean>;
    consultable: z.ZodOptional<z.ZodBoolean>;
    consultants: z.ZodOptional<z.ZodArray<z.ZodString>>;
    enabled: z.ZodOptional<z.ZodBoolean>;
}, z.core.$strip>;
export declare const roomMessageSchema: z.ZodObject<{
    text: z.ZodString;
    mentions: z.ZodArray<z.ZodString>;
    clientId: z.ZodOptional<z.ZodString>;
}, z.core.$strict>;
export declare const roomHistoryQuery: z.ZodObject<{
    before: z.ZodOptional<z.ZodCoercedNumber<unknown>>;
    limit: z.ZodOptional<z.ZodCoercedNumber<unknown>>;
}, z.core.$strip>;
