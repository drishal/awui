import { taskRows, moveRow, rowWindow, workerCount, clockNote } from "../../../vendor/tern/src/atui/delegated.js";
import { botFacts, moveTeam, openThreadReason, taggedSessions, teamBotKey, teamCounts, teamFold, teamRows, threadFacts, threadName, toggleTeamFold } from "../../../vendor/tern/src/atui/team.js";
import { buildTeam } from "../../../src/web/team.js";
import type { HarnessStatus, DelegatedTaskView, ProjectSession } from "../../../src/shared/protocol.js";
import type { GoldenModule, Fn } from "./types.js";
import type { TeamModel } from "../../../src/web/team.js";
const task = { id: "ab12", parentChatId: "parent", childChatId: "child", title: "Review the parser", harnessId: "pi", model: "k2", role: "review", depth: 1, state: "working", outcome: null, createdAt: 1_000, endedAt: null, scope: { globs: ["src/**"], attempted: 3, blocked: 2, landed: 1, recent: ["write unsafe.ts"] }, reviewable: true } as DelegatedTaskView;
const harnesses = [{ id: "fake", displayName: "Fake", available: true, capabilities: {} }, { id: "awui", displayName: "Awui", available: false, reason: "read-only", capabilities: { webOnly: true } }] as HarnessStatus[];
const session = { id: "native", harnessId: "fake", title: "Check the parser", workspaceId: "w", bot: "b1", usage: { input: 100, cachedInput: 0, cacheWrite: 0, output: 40, cost: 0.02 } } as ProjectSession;
const team = buildTeam({ bots: [{ id: "b1", name: "Atlas", harnessId: "fake", role: "lead" } as never], sessions: [session], rooms: [], harnesses, routines: null });
const thread = team.bots[0] as unknown as TeamModel["bots"][number];
const rows = taskRows([task], 61_000, (id: string) => id.toUpperCase());
const cases: Array<[string, unknown[]]> = [
  ["taskRows", [[task], 61_000, "upper"]], ["moveRow", [3, 0, -1]], ["moveRow", [3, 1, 2]], ["rowWindow", [5, 3, 2]], ["workerCount", [1]], ["workerCount", [3]], ["clockNote", [rows[0]]], ["clockNote", [{ ...rows[0], finished: true }]],
  ["teamRows", [team, []]], ["teamRows", [team, ["bot:b1"]]], ["botFacts", [thread]], ["threadName", [thread.threads[0]]], ["threadFacts", [thread.threads[0]]], ["teamBotKey", [thread]], ["teamCounts", [team]], ["moveTeam", [teamRows(team), 0, 1]],
  ["teamFold", [["bot:b1"], "bot:b1", false]], ["teamFold", [[], "bot:b1", true]], ["toggleTeamFold", [[], "bot:b1"]], ["toggleTeamFold", [["bot:b1"], "bot:b1"]],
  ["openThreadReason", [harnesses, { ...thread.threads[0], session: { ...session, harnessId: "awui" }, harnessName: "Awui" }]],
  ["openThreadReason", [harnesses, thread.threads[0]]],
  ["openThreadReason", [[harnesses[0]], { ...thread.threads[0], session: { ...session, harnessId: "missing" }, harnessName: "Missing" }]],
  ["taggedSessions", [[session, { ...session, id: "ordinary", bot: undefined }]]],
];
export const golden: GoldenModule = { name: "tui-tasks", fns: { taskRows: (tasks: DelegatedTaskView[], now: number, naming: string) => taskRows(tasks, now, (id: string) => naming === "upper" ? id.toUpperCase() : id), moveRow, rowWindow, workerCount, clockNote, botFacts, moveTeam, openThreadReason, taggedSessions, teamBotKey, teamCounts, teamFold: (keys: string[], key: string, open: boolean) => [...teamFold(new Set(keys), key, open)], teamRows: (model: TeamModel, folded: string[]) => teamRows(model, new Set(folded)), threadFacts, threadName, toggleTeamFold: (keys: string[], key: string) => [...toggleTeamFold(new Set(keys), key)] } as unknown as Record<string, Fn>, cases };
