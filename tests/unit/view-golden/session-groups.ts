import type { ProjectSession, SessionsOverview, WorkspaceInfo } from "../../../src/shared/protocol.js";
import { asHarnessId } from "../../../src/shared/protocol.js";
import type { GroupOptions, ProjectRow } from "../../../src/web/session-groups.js";
import * as sessionGroups from "../../../src/web/session-groups.js";
import { NOW, type Fn, type GoldenModule } from "./types.js";
type GoldenOptions = GroupOptions & { activeIds?: string[]; utcOffsetMs?: number };
const asOptions = (options: GoldenOptions) => ({ ...options, isActive: (x: ProjectSession) => options.activeIds?.includes(x.id) ?? false });

// Noon in a fixed zone: all calendar cases are independent of the machine's locale and DST.
const at = (daysAgo: number, hour = 12) => new Date(Date.UTC(2025, 11, 6, hour) - daysAgo * 86_400_000).toISOString();
const ws = (id: string, name = id): WorkspaceInfo => ({ id, path: `/work/${id}`, name });
const s = (id: string, workspaceId: string, extra: Partial<ProjectSession> = {}): ProjectSession => ({ id, harnessId: asHarnessId("pi"), title: `**${id}** fix \`view\``, updatedAt: at(0), workspaceId, ...extra });
const overview: SessionsOverview = {
  workspaces: [ws("main", "awui"), ws("feat", "awui-feature"), ws("notes", "Notes")],
  sessions: [
    s("asking", "feat", { title: "Answer the approval", liveChatId: "c1", status: "running", asking: true }),
    s("working", "main", { title: "Run the unit tests", liveChatId: "c2", status: "running", updatedAt: at(0, 11) }),
    s("starting", "main", { title: "Resume the parser", liveChatId: "c3", status: "starting", updatedAt: at(0, 10) }),
    s("pinned", "notes", { title: "Pinned review", pinned: true, bot: "b1", updatedAt: at(1) }),
    s("settled", "main", { title: "Settled routine", origin: "routine", settled: true, updatedAt: at(2) }),
    s("snoozed", "feat", { title: "Snoozed worktree", snoozedUntil: NOW + 3_600_000, updatedAt: at(3) }),
    s("archived", "notes", { title: "Archived idea", archived: true, updatedAt: at(4) }),
    s("main-old", "main", { title: "Main older task", updatedAt: at(8) }),
    s("feature-old", "feat", { title: "Feature older task", origin: "agent", updatedAt: at(12) }),
    s("undated", "notes", { title: "Undated task", updatedAt: null }),
  ],
  errors: [],
  checkouts: {
    main: { repo: "awui", branch: "main", primary: true },
    feat: { repo: "awui", branch: "feat/sidebar", primary: false },
  },
};
const opts: GoldenOptions = { currentId: "main", query: "", harnessId: "pi", now: NOW, utcOffsetMs: 0, activeIds: ["starting"] };
const toggles = { ...opts, showArchived: true, showSettled: true, showSnoozed: true };
const projectOpts = { ...opts, order: ["feature-old", "main-old", "asking"] };
const rows = sessionGroups.projectRows(overview.sessions, projectOpts);
const dates = [0, 1, 2, 5, 8, 13, 31, 100, -1];
const fixed = NOW;
const fn = sessionGroups as unknown as Record<string, Fn>;

export const golden: GoldenModule = {
  name: "session-groups",
  fns: new Proxy(fn, {
    get(target, key: string) {
      if (key === "placeOf") return (session: ProjectSession, options: GoldenOptions) => sessionGroups.placeOf(session, asOptions(options));
      if (["wakeLabel", "snoozeOptions", "snoozeInputDefault", "snoozeInputAt", "dateGroup"].includes(key)) {
        const call = target[key] as (...args: unknown[]) => unknown;
        return (...args: unknown[]) => {
          const zone = process.env.TZ;
          process.env.TZ = "UTC";
          try {
            if (key === "dateGroup") return sessionGroups.dateGroup(args[0] as number, args[1] as number, args[2] as number);
            if (key === "snoozeInputAt") return sessionGroups.snoozeInputAt(args[0] as string, args[1] as number);
            return call(...args.slice(0, -1));
          } finally {
            if (zone === undefined) delete process.env.TZ;
            else process.env.TZ = zone;
          }
        };
      }
      if (["groupByProject", "visibleSessions", "sidebarSections", "pinnedSessions", "focusProject", "sessionScope", "projectRows"].includes(key)) {
        const call = target[key] as (...args: unknown[]) => unknown;
        return (...args: unknown[]) => {
          const index = key === "focusProject" ? 2 : key === "projectRows" ? 1 : 1;
          const options = args[index] as GoldenOptions & { order?: string[] };
          args[index] = { ...options, isActive: (x: ProjectSession) => options.activeIds?.includes(x.id) ?? false };
          const out = call(...args);
          return out;
        };
      }
      return target[key];
    },
  }) as unknown as Record<string, Fn>,
  cases: [
    ...["starting", "running", "stopping", "compacting", "idle", "error", "disposed", null].flatMap((status): Array<[string, unknown[]]> => [["isBusy", [status]], ["isWorking", [status]]]),
    ...overview.sessions.map((session): [string, unknown[]] => ["recency", [session]]),
    ...[undefined, null, "main", "master", "trunk", "develop", "release", "feat/sidebar"].map((branch): [string, unknown[]] => ["isTrunkBranch", [branch]]),
    ...overview.sessions.map((session): [string, unknown[]] => ["placeOf", [session, opts]]),
    ["placeOf", [overview.sessions[2], { ...opts, activeIds: [] }]],
    ["visibleSessions", [overview, opts]],
    ["visibleSessions", [overview, { ...opts, harnessId: "all", query: " REVIEW " }]],
    ["groupByProject", [overview, opts]],
    ["groupByProject", [overview, { ...opts, currentId: "notes", harnessId: "omp" }]],
    ["groupByProject", [overview, { ...opts, query: "task" }]],
    ["groupByProject", [overview, toggles]],
    ["sidebarSections", [overview, opts]],
    ["sidebarSections", [overview, { ...opts, query: "fix" }]],
    ["pinnedSessions", [overview, opts]],
    ["archivedCount", [overview, "pi"]],
    ["archivedCount", [overview, "omp"]],
    ...[0, 3_600_000, 86_400_000, 3 * 86_400_000].map((after): [string, unknown[]] => ["wakeLabel", [fixed + after, fixed, 0]]),
    ["snoozeOptions", [fixed, 0]],
    ["snoozeOptions", [Date.parse("2026-10-09T15:30:00Z"), 0]],
    ["snoozeOptions", [Date.parse("2026-10-12T15:30:00Z"), 0]],
    ["snoozeInputDefault", [fixed, 0]],
    ...["2025-12-08T09:00", "2025-12-06T09:00", "", "tomorrow", "2025-02-30T09:00"].map((value): [string, unknown[]] => ["snoozeInputAt", [value, fixed, 0]]),
    ...dates.map((days): [string, unknown[]] => ["dateGroup", [NOW - days * 86_400_000, NOW, 1, 0]]),
    ...dates.map((days): [string, unknown[]] => ["dateGroup", [NOW - days * 86_400_000, NOW, 0, 0]]),
    ["headCutoff", [[0, 5, 10, 15, 20, 25, 145, 205].map((m) => NOW - m * 60_000), NOW, 1, 0]],
    ["headCutoff", [[NOW, NOW - 300_000, NOW - 600_000], NOW, 1, 0]],
    ["headCutoff", [[NOW, NOW - 43_200_000, NOW - 46_800_000], NOW, 1, 0]],
    ["projectRows", [overview.sessions, projectOpts]],
    ["movedOrder", [rows, "main-old", { delta: -1 }]],
    ["movedOrder", [rows, "asking", { target: "settled", place: "after" }]],
    ["movedOrder", [rows, "missing", { delta: 1 }]],
    ["movedOrder", [rows, "main-old", { delta: 1 }]],
    ["focusProject", [overview, "main", toggles]],
    ["focusProject", [overview, "gone", opts]],
    ["sessionScope", [overview, opts]],
    ...[
      "## Done\n\n- line 1 with **markdown**\n- see [docs](https://x)\n```ts\ncode\n```\nend",
      "  # Heading\n\n\n\n* item\n1. other",
      "``` unfinished\ncode",
    ].map((text): [string, unknown[]] => ["plainPreview", [text]]),
  ],
};
