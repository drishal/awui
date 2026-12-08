import * as team from "../../../src/web/team.js";
import type { BotProfile, HarnessStatus, ProjectSession, RoomSummary, Routine } from "../../../src/shared/protocol.js";
import { asHarnessId } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const harness = (id: string, modes = false, readonly = false, displayName = id): HarnessStatus => ({ id: asHarnessId(id), displayName, available: true, warnings: [], capabilities: { supportsPermissionMode: modes, readOnlyHarness: readonly }, accent: "link" }) as unknown as HarnessStatus;
const bots: BotProfile[] = [
  { id: "scout", name: "Scout", harnessId: "awui", model: null, thinkingLevel: null, instructions: "", role: "researcher", accent: "blue", permissionMode: null, dispatcher: false, preferredBotIds: [], maxCost: null, maxInvocations: null, revision: 1, createdAt: 1, updatedAt: 1 },
  { id: "atlas", name: "Atlas", harnessId: "fake", model: "anthropic/claude", thinkingLevel: "high", instructions: "Lead", role: "lead", accent: null, permissionMode: "read-only", dispatcher: true, preferredBotIds: [], maxCost: null, maxInvocations: null, memoryBytes: 3174, revision: 1, createdAt: 1, updatedAt: 1 },
  { id: "critic", name: "Critic", harnessId: "fake-b", model: "fake/echo", thinkingLevel: null, instructions: "", role: "critic", accent: null, permissionMode: null, dispatcher: false, preferredBotIds: [], maxCost: null, maxInvocations: null, revision: 1, createdAt: 1, updatedAt: 1 },
];
const usage = (cost: number | null, output = 1000) => ({ turns: 1, steps: 1, input: 0, cachedInput: 0, cacheWrite: 0, output, cost, llmMs: null, ttftMs: null, tokensPerSecond: null });
const session = (id: string, bot: string | undefined, updatedAt: string | null, cost?: number | null): ProjectSession & { usage?: ReturnType<typeof usage> } => ({ id, harnessId: asHarnessId(bot === "scout" ? "awui" : "fake"), title: id, updatedAt, workspaceId: "ws", ...(bot ? { bot } : {}), ...(cost !== undefined ? { usage: usage(cost) } : {}) });
const room = { id: "r1", name: "Ship it", topic: null, archived: false, workspaceId: "ws", leadName: "Atlas", memberCount: 2, botIds: ["atlas"], status: "idle", pendingCount: 0, lastActivityAt: 1, usage: { turns: 0, steps: 0, input: 0, cachedInput: 0, cacheWrite: 0, output: 0, cost: null, unpriced: 0 } } as RoomSummary;
const harnesses = [harness("awui", false, true, "Awui"), harness("fake", true, false, "Fake"), harness("fake-b", false, false, "Fake B")];
const sessions = [session("a-one", "scout", "2026-10-02T10:00:00Z"), session("f-old", "atlas", "2026-10-01T10:00:00Z", 0.02), session("f-new", "atlas", "2026-10-03T10:00:00Z", 0.02), session("gone", "deleted", null, null), session("plain", undefined, "2026-10-04T10:00:00Z")];
const routines: Routine[] = [
  { id: "later", name: "Alpha", botId: "atlas", nextRunAt: 30, lastRunOutcome: "posted", lastRunDetail: "done" },
  { id: "first", name: "Beta", botId: "atlas", nextRunAt: 10, lastRunOutcome: null, lastRunDetail: null },
  { id: "none", name: "Alpha", botId: "atlas", nextRunAt: null, lastRunOutcome: "quiet", lastRunDetail: null },
  { id: "not-bot", name: "Ignore", botId: null, nextRunAt: 1, lastRunOutcome: null, lastRunDetail: null },
] as Routine[];
const thread = (id: string, updatedAt: string | null): team.TeamThread => ({ session: { id, harnessId: asHarnessId("fake"), title: id, updatedAt, workspaceId: "ws" }, harnessName: "Fake", model: null });

export const golden: GoldenModule = {
  name: "team",
  fns: { ...team, memoryChipWords: (profile: Pick<BotProfile, "memoryBytes" | "memoryEnabled"> | null) => team.memoryChipWords(profile), newestFirst: (a: team.TeamThread, b: team.TeamThread) => { const list = [a, b].sort(team.newestFirst); return list.map((x) => x.session.id); }, newestFirstList: (threads: team.TeamThread[]) => [...threads].sort(team.newestFirst).map((thread) => thread.session.id), buildTeam: team.buildTeam, TEAM_EMPTY_WORDS: () => team.TEAM_EMPTY_WORDS } as unknown as Record<string, Fn>,
  cases: [
    ["TEAM_EMPTY_WORDS", []],
    ["botOf", [{ bot: "atlas" }, bots]],
    ["botOf", [{ bot: "deleted" }, bots]],
    ["botOf", [{ bot: "atlas" }, null]],
    ["botOf", [{}, bots]],
    ["botOf", [{ bot: null }, bots]],
    ...[null, undefined, {}, { memoryBytes: 3174 }, { memoryBytes: 640 }, { memoryBytes: 3174, memoryEnabled: false }, { memoryBytes: 0 }, { memoryBytes: null }].map((profile): [string, unknown[]] => ["memoryChipWords", [profile]]),
    ...["read-only", "ReadOnly", "READ_ONLY", "read_only", "default", "bypass", "acceptEdits"].map((mode): [string, unknown[]] => ["modeWords", [mode]]),
    ...[harnesses[0], harnesses[1], harnesses[2], null, undefined].flatMap((harness): Array<[string, unknown[]]> => [null, "default", "read-only"].map((mode) => ["capabilityWords", [harness, mode]])),
    ["newestFirstList", [[thread("a", "2026-10-01T10:00:00Z"), thread("b", "2026-10-03T10:00:00Z"), thread("c", null), thread("d", "not a date"), thread("b", "")]]],
    ["spendWords", [[]]],
    ["spendWords", [[null, undefined]]],
    ["spendWords", [[usage(0.02), usage(0.02)]]],
    ["spendWords", [[usage(0.02), usage(null)]]],
    ["spendWords", [[usage(null)]]],
    ["spendWords", [[usage(0), usage(null)]]],
    ["spendWords", [[usage(0), usage(1.8, 120000)]]],
    ["threadSpend", [null]],
    ["threadSpend", [undefined, { count: 0, usage: null }]],
    ["threadSpend", [undefined, { count: 1, usage: null }]],
    ["threadSpend", [usage(0.02)]],
    ["threadSpend", [usage(null)]],
    ["threadSpend", [usage(0.02), { count: 2, usage: usage(1.8, 120000) }]],
    ["threadSpend", [usage(0.02), { count: 1, usage: usage(null, 500) }]],
    ["orderBots", [bots]],
    ["orderBots", [[bots[1], { ...bots[0], role: " LEAD " }, bots[0]]]],
    ["shortModel", ["opencode-go/kimi-k2"]],
    ["shortModel", ["opus"]],
    ["shortModel", [""]],
    ["shortModel", ["a/b/"]],
    ["threadTitle", ['<<<AWUI_BOARD_CONTROL{"version":1,"bot":{"id":"b"}}AWUI_BOARD_CONTROL now starts the work']],
    ["threadTitle", ["a plain title"]],
    ["threadTitle", ['<<<AWUI_BOARD_CONTROL{"version":1,"bot":{"id":"34e37786']],
    ["buildTeam", [{ bots, sessions, rooms: [room], harnesses, routines }]],
    ["buildTeam", [{ bots, sessions, rooms: [room], harnesses, routines: null }]],
    ["buildTeam", [{ bots: null, sessions, rooms: [room], harnesses, routines }]],
    ["buildTeam", [{ bots: [], sessions: [], rooms: [], harnesses: [] }]],
    ["buildTeam", [{ bots: [bots[1]], sessions: [session("gone", "deleted", "2026-10-02T10:00:00Z", 0.02)], rooms: [], harnesses }]],
  ],
};
