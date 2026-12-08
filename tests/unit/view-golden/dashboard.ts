import type { BotProfile, ProjectSession, RoomSummary, SessionsOverview, WorkspaceInfo } from "../../../src/shared/protocol.js";
import { asHarnessId } from "../../../src/shared/protocol.js";
import * as dashboard from "../../../src/web/dashboard.js";
import { NOW, type Fn, type GoldenModule } from "./types.js";

const at = (hoursAgo: number) => new Date(NOW - hoursAgo * 3_600_000).toISOString();
const ws = (id: string, name = id): WorkspaceInfo => ({ id, path: `/work/${id}`, name });
const s = (id: string, extra: Partial<ProjectSession> = {}): ProjectSession => ({ id, harnessId: asHarnessId("pi"), title: id, updatedAt: at(1), workspaceId: "w", ...extra });
const lineage = (taskId: string, parentChatId: string) => ({ kind: "delegate" as const, taskId, parentChatId, parentTitle: null, depth: 1 });
const overview: SessionsOverview = {
  workspaces: [ws("w", "alpha"), ws("v", "beta")],
  sessions: [
    s("ask", { asking: true, liveChatId: "c-ask", updatedAt: at(2) }),
    s("busy", { status: "running", liveChatId: "c-busy", updatedAt: at(1) }),
    s("quiet", { status: "idle", liveChatId: "c-quiet", updatedAt: at(3) }),
    s("gone", { archived: true }),
    s("other", { workspaceId: "v", liveChatId: "c-other", updatedAt: at(4) }),
    s("kid", { liveChatId: "c-kid", status: "running", updatedAt: at(0.5), lineage: lineage("t1", "c-busy") }),
    s("kid-old", { liveChatId: "c-kid-old", status: "idle", updatedAt: at(7), lineage: lineage("t-old", "c-busy") }),
    s("orphan", { liveChatId: "c-orphan", lineage: lineage("t2", "c-elsewhere") }),
    s("self", { liveChatId: "c-self", lineage: lineage("t-self", "c-self") }),
    s("undated", { updatedAt: null }),
  ],
  errors: [],
};
const room = (id: string, extra: Partial<RoomSummary> = {}): RoomSummary => ({
  id, name: id, topic: null, archived: false, workspaceId: "w", leadName: "lead", memberCount: 2, botIds: ["b1"], status: "waiting", pendingCount: 1, lastActivityAt: NOW - 3_600_000,
  usage: { turns: 0, steps: 0, input: 0, cachedInput: 0, cacheWrite: 0, output: 0, cost: null, unpriced: 0 }, ...extra,
});
const roomRows = [
  room("waiting", { lastActivityAt: NOW - 2_000 }),
  room("going", { status: "running", lastActivityAt: NOW - 1_000 }),
  room("queued", { status: "queued", lastActivityAt: NOW - 5_000 }),
  room("idle"),
  room("archived", { archived: true }),
  room("other-project", { status: "waiting", workspaceId: "v" }),
  room("other-bot", { status: "waiting", botIds: ["b2"] }),
  room("never", { status: "idle", name: "alpha", lastActivityAt: null }),
  room("never-newer", { status: "idle", name: "beta", lastActivityAt: null }),
];
const pr = (state: string, isDraft = false): dashboard.PullRequestShape => ({ url: "https://x/1", title: "", state, isDraft });
const bots: BotProfile[] = [
  { id: "b1", name: "Fake bot", harnessId: asHarnessId("pi"), model: null, thinkingLevel: null, instructions: "", role: "", accent: null, permissionMode: null, dispatcher: false, preferredBotIds: [], maxCost: null, maxInvocations: null, revision: 1, createdAt: 0, updatedAt: 0 },
  { id: "b2", name: "Other bot", harnessId: asHarnessId("pi"), model: null, thinkingLevel: null, instructions: "", role: "", accent: null, permissionMode: null, dispatcher: false, preferredBotIds: [], maxCost: null, maxInvocations: null, revision: 1, createdAt: 0, updatedAt: 0 },
  { id: "b3", name: "Idle bot", harnessId: asHarnessId("pi"), model: null, thinkingLevel: null, instructions: "", role: "", accent: null, permissionMode: null, dispatcher: false, preferredBotIds: [], maxCost: null, maxInvocations: null, revision: 1, createdAt: 0, updatedAt: 0 },
];
const states = [undefined, null, pr("OPEN"), pr("open", true), pr("MERGED"), pr("CLOSED"), pr("OTHER")];

export const golden: GoldenModule = {
  name: "dashboard",
  fns: {
    prStateOf: dashboard.prStateOf,
    columnOf: ((session: ProjectSession, forcedWorking?: boolean) => dashboard.columnOf(session, forcedWorking === undefined ? undefined : () => forcedWorking)) as Fn,
    roomColumnOf: dashboard.roomColumnOf,
    boardCards: ((value: SessionsOverview, options: dashboard.BoardOptions & { forcedWorking?: boolean } = {}) => {
      const { forcedWorking, ...opts } = options;
      return dashboard.boardCards(value, { ...opts, ...(forcedWorking === undefined ? {} : { working: () => forcedWorking }) });
    }) as Fn,
    boardCounts: dashboard.boardCounts,
    boardRooms: dashboard.boardRooms,
    boardBots: dashboard.boardBots,
    cardTitle: dashboard.cardTitle,
    prBadge: dashboard.prBadge,
    boardProjects: dashboard.boardProjects,
    childHost: dashboard.childHost,
    cardStatusLine: dashboard.cardStatusLine,
    constants: () => ({ columns: dashboard.BOARD_COLUMNS, titles: dashboard.BOARD_TITLES, empty: dashboard.BOARD_EMPTY, filters: dashboard.PR_FILTERS, filterLabels: dashboard.PR_FILTER_LABELS }),
  },
  cases: [
    ...states.map((value): [string, unknown[]] => ["prStateOf", [value]]),
    ...overview.sessions.flatMap((session): Array<[string, unknown[]]> => [["columnOf", [session]], ["columnOf", [session, true]], ["columnOf", [session, false]]]),
    ...roomRows.map((value): [string, unknown[]] => ["roomColumnOf", [value]]),
    ["boardCards", [overview]],
    ["boardCards", [overview, { project: "v" }]],
    ["boardCards", [overview, { project: null }]],
    ["boardCards", [overview, { bot: "b1" }]],
    ["boardCards", [overview, { forcedWorking: true }]],
    ["boardCards", [overview, { pr: "open", prStates: { w: "open", v: "none" } }]],
    ["boardCards", [overview, { pr: "none", prStates: { w: "open", v: "none" } }]],
    ["boardCards", [overview, { pr: "open", prStates: {} }]],
    ["boardCounts", [{ needs: [], working: [{ id: "x" }], done: [{ id: "y" }, { id: "z" }] }]],
    ["boardCounts", [{ needs: roomRows, working: [], done: [] }]],
    ["boardRooms", [roomRows]],
    ["boardRooms", [roomRows, { project: "w" }]],
    ["boardRooms", [roomRows, { bot: "b1" }]],
    ["boardRooms", [roomRows, { project: "v", bot: "b1" }]],
    ["boardBots", [overview, null]],
    ["boardBots", [overview, undefined]],
    ["boardBots", [overview, bots]],
    ["boardBots", [{ ...overview, sessions: [s("a", { bot: "b1" }), s("b", { bot: "b1", archived: true }), s("c", { bot: "gone" })] }, bots]],
    ["cardTitle", [s("bot", { bot: "b1", title: "<<<AWUI_BOARD_CONTROL\n{\"version\":1}\nAWUI_BOARD_CONTROL\nvisible title" })]],
    ["cardTitle", [s("bot", { bot: "b1", title: "<<<AWUI_BOARD_CONTROL\nunfinished" })]],
    ["cardTitle", [s("plain", { title: "a **plain** chat" })]],
    ["cardTitle", [s("empty", { title: "" })]],
    ...["OPEN", "DRAFT", "MERGED", "CLOSED"].map((state): [string, unknown[]] => ["prBadge", [s("a"), { w: pr(state, state === "DRAFT") }]]),
    ["prBadge", [s("a"), { w: null }]],
    ["prBadge", [s("a")]],
    ["boardProjects", [overview]],
    ["childHost", [s("remote", { lineage: { ...lineage("t", "c"), host: "lab-vm-3" } })]],
    ["childHost", [s("local", { lineage: lineage("t", "c") })]],
    ["childHost", [s("none")]],
    ["cardStatusLine", [s("status", { agentStatus: { state: "blocked", comment: "waiting on CI", at: 1 } })]],
    ["cardStatusLine", [s("status", { agentStatus: { state: "done", comment: "", at: 1 } })]],
    ["cardStatusLine", [s("status")]],
    ["constants", []],
  ],
};
