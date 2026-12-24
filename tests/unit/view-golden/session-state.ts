import type { ProjectSession } from "../../../src/shared/protocol.js";
import { asHarnessId } from "../../../src/shared/protocol.js";
import type { ProjectTag } from "../../../src/web/recent-view.js";
import * as sessionState from "../../../src/web/session-state.js";
import { NOW, type Fn, type GoldenModule } from "./types.js";

const base: ProjectSession = { id: "x", harnessId: asHarnessId("pi"), title: "a chat", updatedAt: "2025-12-06T10:00:00Z", workspaceId: "webui" };
const s = (extra: Partial<ProjectSession> = {}) => ({ ...base, ...extra });
const tag: ProjectTag = { id: "wt", name: "awui-wt", branch: "feat/sidebar" };
const trunkTag: ProjectTag = { id: "main", name: "awui", branch: null };
const long = "x".repeat(300);
const status = "DeepSeek research, live Pi audit, and two-model council review all finished cleanly";
const lineage = { kind: "delegate" as const, taskId: "t1", parentChatId: "c1", parentTitle: "Fix CI", depth: 1 };
const sessions = [
  s(),
  s({ asking: true, liveChatId: "c-asking", status: "running" }),
  s({ status: "running", liveChatId: "c-running" }),
  s({ agentStatus: { state: "review", comment: "ready to merge", at: 7 } }),
  s({ agentStatus: { state: "blocked", comment: "waiting on CI", at: 7 } }),
  s({ agentStatus: { state: "blocked", comment: "", at: 7 } }),
  s({ agentStatus: { state: "working", comment: "running the tests", at: 7 } }),
  s({ agentStatus: { state: "done", comment: "shipped", at: 7 } }),
  s({ origin: "routine" }),
  s({ origin: "agent", lineage }),
  s({ origin: "agent", lineage: { ...lineage, parentTitle: null } }),
  s({ origin: "agent" }),
  s({ bot: "b1", unread: true }),
  s({ handover: true, handoverCommand: "pi --resume x", herdr: { paneId: "w1:p1", status: "idle" }, parked: true }),
  s({ herdr: { paneId: "w1:p2", status: "working" }, parked: true }),
  s({ parked: true }),
  s({ parked: true, liveChatId: "c-live" }),
  s({ snoozedUntil: NOW + 1000 }),
  s({ updatedAt: null }),
  s({ updatedAt: "not a time" }),
  s({ title: "**Fix** the `bug`\nin\tone line" }),
  s({ agentStatus: { state: "done", comment: status, at: 7 } }),
  s({ title: long, agentStatus: { state: "done", comment: status, at: 7 } }),
];
const rowOptions = [{}, { tag }, { tag: trunkTag }, { tag, groupBranch: "feat/sidebar" }, { tag, groupBranch: "another" }, { branch: "feat/sidebar" }, { branch: "main" }, { branch: "test", groupBranch: "test" }];
const stateOptions = [
  { working: false, showHarness: false, now: NOW },
  { working: true, showHarness: false, now: NOW },
  { working: true, showHarness: true, now: NOW },
  { working: false, showHarness: true, section: "needs" as const, now: NOW },
  { working: true, showHarness: true, section: "working" as const, now: NOW },
  { working: true, showHarness: true, section: "needs" as const, lead: "bot" as const, now: NOW },
  { working: false, showHarness: false, quiet: true, now: NOW },
  { working: true, showHarness: false, quiet: true, now: NOW },
];

export const golden: GoldenModule = {
  name: "session-state",
  fns: sessionState as unknown as Record<string, Fn>,
  cases: [
    ...sessions.flatMap((session): Array<[string, unknown[]]> => rowOptions.map((options) => ["rowSubline", [session, options]])),
    ...sessions.flatMap((session): Array<[string, unknown[]]> => rowOptions.map((options) => ["rowTitle", [session, options]])),
    ...sessions.map((session): [string, unknown[]] => ["originWords", [session]]),
    ...sessions.flatMap((session): Array<[string, unknown[]]> => stateOptions.map((options) => ["rowState", [session, options]])),
    ...sessions.map((session): [string, unknown[]] => ["runElapsed", [session, NOW]]),
    ["rowState", [s(), { working: false, showHarness: false, now: NOW }]],
    ["rowState", [s({ asking: true, snoozedUntil: NOW - 1 }), { working: false, showHarness: false, now: NOW }]],
    ["rowSubline", [s({ title: long, agentStatus: { state: "working", comment: long, at: 7 } }), {}]],
    ["rowTitle", [s({ title: long, agentStatus: { state: "working", comment: long, at: 7 } }), {}]],
    ["drawsMarkColumn", [sessions]],
    ["drawsMarkColumn", [[s()]]],
    ["drawsMarkColumn", [[s(), s({ harnessId: asHarnessId("omp") })]]],
    ["drawsMarkColumn", [[]]],
  ],
};
