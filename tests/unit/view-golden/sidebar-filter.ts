import type { BotProfile, ProjectSession, SessionsOverview, WorkspaceInfo } from "../../../src/shared/protocol.js";
import { asHarnessId } from "../../../src/shared/protocol.js";
import type { GroupOptions } from "../../../src/web/session-groups.js";
import * as sidebarFilter from "../../../src/web/sidebar-filter.js";
import * as team from "../../../src/web/team.js";
import { NOW, type Fn, type GoldenModule } from "./types.js";

const ws = (id: string): WorkspaceInfo => ({ id, path: `/work/${id}`, name: id });
const s = (id: string, workspaceId = "main", extra: Partial<ProjectSession> = {}): ProjectSession => ({ id, harnessId: asHarnessId("pi"), title: id, updatedAt: new Date(NOW - 3_600_000).toISOString(), workspaceId, ...extra });
const sessions: ProjectSession[] = [
  s("run", "main", { status: "running", liveChatId: "c-run" }),
  s("ask", "feature", { status: "running", liveChatId: "c-ask", asking: true }),
  s("start", "main", { status: "starting", liveChatId: "c-start" }),
  s("asking-only", "main", { asking: true }),
  s("old", "main", { updatedAt: new Date(NOW - 30 * 3_600_000).toISOString() }),
  s("routine", "feature", { origin: "routine", updatedAt: new Date(NOW - 70 * 3_600_000).toISOString() }),
  s("agent", "feature", { origin: "agent", lineage: { kind: "delegate", taskId: "t1", parentChatId: "c0", parentTitle: "Fix CI", depth: 1 } }),
  s("bot-thread", "main", { bot: "b1" }),
  s("deleted-bot", "feature", { bot: "gone" }),
  s("snoozed", "main", { snoozedUntil: NOW + 3_600_000 }),
  s("settled", "feature", { settled: true }),
  s("archived", "main", { archived: true }),
  s("other-harness", "main", { harnessId: asHarnessId("omp"), status: "running", liveChatId: "c-other" }),
  s("undated", "feature", { updatedAt: null }),
  s("emoji", "main", { title: "Fix 😀 and the dark halo", updatedAt: new Date(NOW - 13 * 3_600_000).toISOString() }),
];
const overview: SessionsOverview = {
  workspaces: [ws("main"), ws("feature")],
  sessions,
  errors: [],
  checkouts: {
    main: { repo: "awui", branch: "main", primary: true },
    feature: { repo: "awui", branch: "feat/sidebar", primary: false },
  },
};
const opts: GroupOptions & { activeIds?: string[]; utcOffsetMs?: number } = { currentId: "main", query: "", harnessId: "pi", now: NOW, activeIds: [], utcOffsetMs: 0 };
const ctx: Omit<NonNullable<Parameters<typeof sidebarFilter.provenanceOf>[1]>, "keep"> & { keepIds?: string[] } = { now: NOW, checkouts: overview.checkouts, keepIds: [] };
const bots: readonly BotProfile[] = [{ id: "b1", name: "Atlas", harnessId: asHarnessId("pi"), model: "fake/model-1", thinkingLevel: null, instructions: "", role: "lead", accent: "blue", permissionMode: null, dispatcher: false, preferredBotIds: [], maxCost: null, maxInvocations: null, revision: 1, createdAt: 0, updatedAt: 0 }];
const filters = ["running", "needs", "today"] as const;
const hideGroups = ["sleeping", "defaultBranch", "automation", "agent", "bot"] as const;

function withClock<T>(call: () => T) {
  const zone = process.env.TZ;
  process.env.TZ = "UTC";
  try { return call(); }
  finally {
    if (zone === undefined) delete process.env.TZ;
    else process.env.TZ = zone;
  }
}
function context(value: typeof ctx & { bots?: readonly BotProfile[] | null }) {
  return { ...value, keep: (session: ProjectSession) => value.keepIds?.includes(session.id) ?? false };
}

export const golden: GoldenModule = {
  name: "sidebar-filter",
  fns: {
    matchesQuick: ((session: ProjectSession, filter: (typeof filters)[number], now: number, _offset: number, forcedWorking?: boolean) => withClock(() => sidebarFilter.matchesQuick(session, filter, now, forcedWorking === undefined ? undefined : () => forcedWorking))) as Fn,
    quickCounts: ((overview: SessionsOverview, options: typeof opts) => withClock(() => sidebarFilter.quickCounts(overview, { ...options, isActive: (session) => options.activeIds?.includes(session.id) ?? false }))) as Fn,
    chipsShown: sidebarFilter.chipsShown,
    applyQuick: ((overview: SessionsOverview, filter: (typeof filters)[number] | null, now: number, _offset: number, forcedWorking?: boolean) => withClock(() => sidebarFilter.applyQuick(overview, filter, now, forcedWorking === undefined ? undefined : () => forcedWorking))) as Fn,
    matchSpan: sidebarFilter.matchSpan,
    escapeClears: sidebarFilter.escapeClears,
    asQuickFilter: sidebarFilter.asQuickFilter,
    asHideGroups: sidebarFilter.asHideGroups,
    isSleeping: sidebarFilter.isSleeping,
    isOnDefaultBranch: sidebarFilter.isOnDefaultBranch,
    hiddenBy: ((session: ProjectSession, hide: Parameters<typeof sidebarFilter.hiddenBy>[1], value: typeof ctx, keepIds: string[] = []) => sidebarFilter.hiddenBy(session, hide, context({ ...value, keepIds }))) as Fn,
    applyHidden: ((overview: SessionsOverview, hide: Parameters<typeof sidebarFilter.applyHidden>[1], value: typeof ctx) => sidebarFilter.applyHidden(overview, hide, context(value))) as Fn,
    provenanceOf: ((session: ProjectSession, value: typeof ctx & { bots?: readonly BotProfile[] | null }) => sidebarFilter.provenanceOf(session, context(value))) as Fn,
    hideCounts: ((overview: SessionsOverview, value: typeof ctx) => sidebarFilter.hideCounts(overview, context(value))) as Fn,
    botOf: ((session: ProjectSession, profiles: readonly BotProfile[] | null) => team.botOf(session, profiles)) as Fn,
  },
  cases: [
    ...sessions.flatMap((session): Array<[string, unknown[]]> => filters.map((filter) => ["matchesQuick", [session, filter, NOW, 0]])),
    ...sessions.filter((s) => s.status === "running" || s.status === "idle").map((session): [string, unknown[]] => ["matchesQuick", [session, "running", NOW, 0, true]]),
    ...sessions.filter((s) => s.status === "running" || s.status === "idle").map((session): [string, unknown[]] => ["matchesQuick", [session, "running", NOW, 0, false]]),
    ["quickCounts", [overview, opts]],
    ["quickCounts", [overview, { ...opts, query: "nothing like it" }]],
    ["quickCounts", [overview, { ...opts, harnessId: "all" }]],
    ...[{ running: 0, needs: 0, today: 0 }, { running: 2, needs: 0, today: 3 }].flatMap((counts): Array<[string, unknown[]]> => [["chipsShown", [counts, null]], ["chipsShown", [counts, "needs"]], ["chipsShown", [counts, "running"]]]),
    ...[null, ...filters].map((filter): [string, unknown[]] => ["applyQuick", [overview, filter, NOW, 0]]),
    ["applyQuick", [overview, "running", NOW, 0, true]],
    ...[
      ["does nixos herdr flake have herdr desktop", "flake"], ["Fix the dark halo", "DARK"], ["does nixos flake", "  flake "], ["flake and flake", "flake"], ["a chat", "zzz"], ["a chat", "a"], ["a chat", " "], ["a chat", ""], ["😀 flake", "flake"], ["hello 😀 world", "WORLD"],
    ].map(([title, query]): [string, unknown[]] => ["matchSpan", [title, query]]),
    ["escapeClears", ["x", "today"]], ["escapeClears", ["", "today"]], ["escapeClears", ["", null]],
    ...["running", "needs", "today", "everything", 3, null, ["needs"]].map((v): [string, unknown[]] => ["asQuickFilter", [v]]),
    ...[["sleeping", "nonsense", "agent"], "sleeping", null, { sleeping: true }, hideGroups].map((v): [string, unknown[]] => ["asHideGroups", [v]]),
    ...sessions.map((session): [string, unknown[]] => ["isSleeping", [session, NOW]]),
    ...["main", "feature", "unknown"].map((workspace): [string, unknown[]] => ["isOnDefaultBranch", [s("row", workspace), overview.checkouts]]),
    ["isOnDefaultBranch", [s("row", "main"), { main: { repo: "r", branch: "release", primary: true } }]],
    ["isOnDefaultBranch", [s("row", "main"), {}]],
    ...sessions.map((session): [string, unknown[]] => ["hiddenBy", [session, hideGroups, ctx]]),
    ["hiddenBy", [sessions[0], hideGroups, ctx, ["run"]]],
    ...[[], ...hideGroups.map((g) => [g]), hideGroups].map((hide): [string, unknown[]] => ["applyHidden", [overview, hide, ctx]]),
    ...sessions.map((session): [string, unknown[]] => ["provenanceOf", [session, { ...ctx, bots }]]),
    ...sessions.map((session): [string, unknown[]] => ["provenanceOf", [session, { ...ctx, bots: null }]]),
    ...sessions.map((session): [string, unknown[]] => ["provenanceOf", [session, { ...ctx, bots: [] }]]),
    ["hideCounts", [overview, ctx]],
    ["hideCounts", [{ ...overview, sessions: sessions.filter((s) => s.archived) }, ctx]],
    ...sessions.map((session): [string, unknown[]] => ["botOf", [session, bots]]),
    ["botOf", [sessions[0], null]],
    ["botOf", [{ ...sessions[0], bot: "missing" }, null]],
    ["botOf", [{ ...sessions[0], bot: "missing" }, []]],
    ["botOf", [{ ...sessions[0], bot: "" }, bots]],
  ],
};
