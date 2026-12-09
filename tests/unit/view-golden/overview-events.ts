import { mergeRoomOverview, mergeSessionOverview } from "../../../src/shared/overview-events.js";
import type { OverviewEvent, ProjectSession, RoomSummary, SessionsOverview } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const session = (id = "fake:abc", harnessId = "fake", over: Record<string, unknown> = {}): ProjectSession => ({
  id, harnessId, workspaceId: "w1", title: "Saved title", updatedAt: "2026-01-01T00:00:00.000Z", ...over,
} as ProjectSession);
const overview = (sessions: ProjectSession[] = [session()]): SessionsOverview => ({
  workspaces: [], sessions, errors: [],
  checkouts: { w1: { repo: "repo", branch: "main", primary: true } },
  icons: { w1: { kind: "nix", pick: { text: "🦀", hue: 2 } } },
});
const delta = (over: Record<string, unknown> = {}): OverviewEvent => ({
  type: "session", nativeId: "abc", harnessId: "fake", workspaceId: "w1", title: "Live title",
  updatedAt: "2026-01-02T00:00:00.000Z", liveChatId: "c1", status: "running", ...over,
} as OverviewEvent);
const usage = { turns: 2, steps: 3, input: 10, cachedInput: 4, cacheWrite: 1, output: 5, cost: 0.02, unpriced: 0 };
const room = (id: string, over: Record<string, unknown> = {}): RoomSummary => ({
  id, name: `Room ${id}`, topic: null, archived: false, workspaceId: "w1", leadName: "A", memberCount: 2,
  botIds: ["bot-1"], status: "idle", pendingCount: 0, lastActivityAt: 1, usage, ...over,
});

const cases: Array<[string, unknown[]]> = [];
for (const event of [
  { type: "snapshot" }, { type: "room", room: room("r1") }, { type: "pressure", state: "warn" },
  delta(), delta({ title: "" }), delta({ title: "✨ Unicode" }),
  delta({ disposed: true, liveChatId: "c1", status: "disposed", asking: true }),
  delta({ messageCount: 0 }), delta({ messageCount: 42 }), delta({ updatedAt: null }),
  delta({ status: undefined, liveChatId: undefined }), delta({ asking: true }), delta({ inbox: true }),
  delta({ bot: "bot-1" }), delta({ nativeId: "unknown" }), delta({ nativeId: "a:b" }),
  { type: "agent-status", sessionId: "fake:abc", agentStatus: { state: "working", comment: "Reading ✨", at: 1 } },
  { type: "agent-status", sessionId: "fake:abc", agentStatus: null },
  { type: "agent-status", sessionId: "missing", agentStatus: { state: "done", comment: "Done", at: 2 } },
] as OverviewEvent[]) {
  cases.push(["mergeSessionOverview", [overview(), event]]);
}
cases.push(
  ["mergeSessionOverview", [overview([session("fake:abc", "fake", { asking: true, liveChatId: "old", status: "running", inbox: true })]), delta({ status: "idle" })]],
  ["mergeSessionOverview", [overview([session("fake:abc", "fake", { asking: true, liveChatId: "old", status: "running", inbox: true })]), delta({ disposed: true, status: "disposed" })]],
  ["mergeSessionOverview", [overview([session(), session("omp:abc", "omp")]), delta({ harnessId: "omp", title: "omp title" })]],
  ["mergeSessionOverview", [overview([session("other:abc", "other")]), delta({ harnessId: "other" })]],
  ["mergeRoomOverview", [[], { type: "room", room: room("r1") }]],
  ["mergeRoomOverview", [[room("r1")], { type: "room", room: room("r1", { archived: true, pendingCount: 1, status: "waiting" }) }]],
  ["mergeRoomOverview", [[room("r1")], { type: "room", room: room("r2") }]],
  ["mergeRoomOverview", [[room("r1")], { type: "pressure", state: "ok" }]],
  ["mergeRoomOverview", [[room("r1")], { type: "snapshot" }]],
  ["mergeRoomOverview", [[room("r1"), room("r2")], { type: "room", room: room("r1", { name: "新しい部屋", usage: { ...usage, turns: 7 } }) }]],
);

export const golden: GoldenModule = {
  name: "overview-events",
  fns: { mergeSessionOverview, mergeRoomOverview } as unknown as Record<string, Fn>,
  cases,
};
