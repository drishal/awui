import * as rooms from "../../../src/web/room-state.js";
import type { ChatItem, RoomInfo, RoomRecord, RoomSnapshot, RoomTurnView } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const room = (extra: Partial<RoomInfo> = {}): RoomInfo => ({ id: "r1", name: "Stocks", topic: null, workspaceId: "w1", workspaceName: "project", archived: false, leadMemberId: "a", members: [{ id: "a", botId: "atlas", name: "Atlas", handle: "atlas", rank: 0, canLead: true, consultable: true, consultants: [], enabled: true, accent: null, harnessId: "pi", model: null, thinkingLevel: null, role: "", permissionMode: null }], budgets: { maxDirectResponders: 4, maxConsultRequests: 4, maxInvocations: 8, maxInvocationsPerMember: 3, turnWallClockMs: 180000, queueMax: 20, maxCost: null }, ...extra });
const snapshot = (over: Partial<RoomSnapshot> = {}): RoomSnapshot => ({ room: room(), records: [], activeTurn: null, queued: [], pending: [], usage: { turns: 0, steps: 0, input: 0, cachedInput: 0, cacheWrite: 0, output: 0, cost: null, unpriced: 0 }, lastEventId: 10, ...over });
const user = (id: string, seq: number): RoomRecord => ({ kind: "user", id, seq, at: seq, turnId: "t1", text: id, mentions: [] });
const run = (over: Partial<Extract<RoomRecord, { kind: "bot_run" }>> = {}): Extract<RoomRecord, { kind: "bot_run" }> => ({ kind: "bot_run", id: "run1", seq: 2, at: 2, turnId: "t1", memberId: "a", invocationId: "inv1", status: "running", model: null, items: [], usage: null, latencyMs: null, ...over });
const assistant = (id: string, text = ""): ChatItem => ({ kind: "assistant", id, text, thinking: "", streaming: true });
const tool: ChatItem = { kind: "tool", id: "c1", name: "bash", args: "", status: "running", output: "", truncated: false, category: "command", summary: "", paths: [] };
const turn = (state: RoomTurnView["state"]): RoomTurnView => ({ id: "t1", state, text: "hi", mentions: [], directMemberIds: ["a"], queuedAt: 1, startedAt: 2, endedAt: null, invocationCount: 0, consultCount: 0 });
const seed = (records: RoomRecord[] = []) => rooms.applyEvents(null, [{ type: "snapshot", snapshot: snapshot({ records }) }]);
const early = rooms.applyEvents(seed(), [
  { type: "item", invocationId: "inv1", item: assistant("i1", "early") },
  { type: "item", invocationId: "inv1", item: assistant("i1", "early") },
  { type: "delta", invocationId: "inv1", itemId: "i1", field: "text", append: "!" },
]);
const fullPage = Array.from({ length: 100 }, (_, i) => user(`u${i}`, i + 1));

export const golden: GoldenModule = {
  name: "room-state",
  fns: { ...rooms, DEFAULT_BUDGETS: () => rooms.DEFAULT_BUDGETS } as unknown as Record<string, Fn>,
  cases: [
    ["DEFAULT_BUDGETS", []],
    ["budgetsOf", [room()]],
    ["budgetsOf", [{ ...room(), budgets: undefined }]],
    ["budgetsOf", [room({ budgets: { maxDirectResponders: 2, queueMax: 5 } as RoomInfo["budgets"] })]],
    ...[null, turn("queued"), turn("running"), turn("waiting_for_user"), turn("stopping"), turn("stopped"), turn("done"), turn("failed"), turn("interrupted")].map((value): [string, unknown[]] => ["isLiveTurn", [value]]),
    ["roomStateFromSnapshot", [snapshot(), "passed-id"]],
    ["roomStateFromSnapshot", [snapshot({ records: fullPage }), "r1"]],
    ["applyEvents", [null, [{ type: "snapshot", snapshot: snapshot({ records: [user("u1", 1)] }) }]]],
    ["applyEvents", [null, [{ type: "usage", usage: snapshot().usage }]]],
    ["applyEvents", [seed([user("u1", 1)]), [{ type: "snapshot", snapshot: snapshot({ records: [user("u2", 3)], lastEventId: 20 }) }]]],
    ["applyEvents", [seed([user("u1", 5)]), [{ type: "record", record: user("u2", 3) }]]],
    ["applyEvents", [seed([user("u1", 5), user("u2", 3)]), [{ type: "record", record: { ...user("u2", 99), text: "updated" } }]]],
    ["applyEvents", [seed([user("u1", 2), user("u2", 3)]), [{ type: "record", record: user("u3", 2) }]]],
    ["applyEvents", [seed(), [
      { type: "delta", invocationId: "inv9", itemId: "i1", field: "text", append: "ghost" },
      { type: "item", invocationId: "inv9", item: assistant("i1", "a") },
      { type: "delta", invocationId: "inv9", itemId: "i1", field: "text", append: "b" },
      { type: "record", record: { ...run(), id: "inv9:run", invocationId: "inv9", items: [assistant("i1", "server wins")] } },
    ]]],
    ["applyEvents", [early, [{ type: "record", record: run() }, { type: "delta", invocationId: "inv1", itemId: "i1", field: "text", append: "!" }]]],
    ["applyEvents", [seed([run()]), [{ type: "item", invocationId: "inv1", item: assistant("i1", "a") }, { type: "delta", invocationId: "inv1", itemId: "i1", field: "text", append: "b" }, { type: "delta", invocationId: "inv1", itemId: "i1", field: "thinking", append: "t" }]]],
    ["applyEvents", [seed([run()]), [{ type: "item", invocationId: "inv1", item: tool }, { type: "delta", invocationId: "inv1", itemId: "c1", field: "output", append: "x" }, { type: "delta", invocationId: "inv1", itemId: "c1", field: "text", append: "ignored" }]]],
    ["applyEvents", [seed([run({ status: "stopped", items: [assistant("i1", "a")] })]), [{ type: "item", invocationId: "inv1", item: assistant("i1", "late") }, { type: "delta", invocationId: "inv1", itemId: "i1", field: "text", append: "late" }]]],
    ["applyEvents", [early, [{ type: "snapshot", snapshot: snapshot({ lastEventId: 30 }) }]]],
    ["applyEvents", [seed([run()]), [{ type: "queue", queued: [turn("queued")] }, { type: "turn", turn: turn("running") }, { type: "turn", turn: turn("stopped") }]]],
    ["applyEvents", [seed([run()]), [{ type: "turn", turn: turn("failed") }]]],
    ["applyEvents", [seed(), [{ type: "turn", turn: turn("done") }]]],
    ["applyEvents", [seed(), [{ type: "request", request: { id: "q1" } }, { type: "request", request: { id: "q1" } }, { type: "request_resolved", requestId: "q1" }]]],
    ["applyEvents", [seed(), [{ type: "usage", usage: { ...snapshot().usage, turns: 2, cost: 0.02 } }, { type: "room", room: room({ name: "Renamed" }) }, { type: "disposed", reason: "archived" }]]],
    ["prependRecords", [seed([user("u3", 3)]), [user("u1", 1), user("u2", 2), user("u3", 99)]]],
    ["prependRecords", [seed(), fullPage]],
    ["prependRecords", [seed([user("u1", 1)]), []]],
    ["oldestSeq", [seed([user("u2", 2), user("u1", 1)])]],
    ["oldestSeq", [seed()]],
    ["liveInvocations", [early]],
    ["liveInvocations", [seed()]],
    ["findMember", [room(), "a"]],
    ["findMember", [room(), "missing"]],
    ["findMember", [null, "a"]],
  ],
};
