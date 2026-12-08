import type { ChatItem, ToolItem } from "../../../src/shared/protocol.js";
import { buildTurns, type Turn } from "../../../src/web/turns.js";
import { toolKind } from "../../../src/web/tool-kinds.js";
import { toolSentence } from "../../../src/shared/tool-row.js";
import { atLabel, niceAxis, niceStep, rowName, tickLabel, turnWaterfall } from "../../../src/web/waterfall.js";
import type { GoldenModule } from "./types.js";

const T0 = 1_000_000;
const WS = "/work/app";
const user = (at?: number): ChatItem => ({ kind: "user", id: "u", text: "go", ...(at === undefined ? {} : { at }) });
const tool = (id: string, name: string, at: number, endedAt?: number, extra: Partial<ToolItem> = {}): ToolItem => ({
  kind: "tool", id, name, args: JSON.stringify({ command: "npm test" }), status: endedAt === undefined ? "running" : "done", output: "", truncated: false,
  category: "command", summary: "npm test", paths: [], at, ...(endedAt !== undefined ? { endedAt } : {}), ...extra,
});
const answer = (at: number, endedAt: number): ChatItem => ({ kind: "assistant", id: "a", text: "Done.", thinking: "", streaming: false, at, endedAt });
const turnOf = (items: ChatItem[], status: "idle" | "running" = "idle") => buildTurns(items, status)[0]!;
const cases: Array<[string, unknown[]]> = [];
for (const [total, target] of [[0, 5], [-1, 5], [900, 5], [38_200, 5], [12, 5], [50_000, 5], [2, 5], [1000, 4], [0.5, 5], [0.02, 5], [250, 2]] as const) cases.push(["niceStep", [total, target]], ["niceAxis", [total]]);
for (const [ms, step] of [[0, 200], [412, 200], [900.5, 200], [1000, 500], [1500, 500], [120_000, 60_000], [90_000, 30_000], [300_000, 60_000], [500, 0.1]] as const) cases.push(["tickLabel", [ms, step]]);
for (const ms of [-4, 0, 412, 999.5, 1000, 1250, 38_200, 59_950, 60_000, 125_000]) cases.push(["atLabel", [ms]]);
const decorated = (turn: Turn) => {
  const tools: Record<string, { label: string; chip: ReturnType<typeof toolKind> }> = {};
  for (const item of [...turn.process, ...(turn.answer ? [turn.answer] : []), ...turn.workAfter]) {
    if (item.kind === "tool") tools[item.id] = { label: toolSentence(item, WS).text, chip: toolKind(item) };
  }
  return tools;
};
const withRows = (turn: Turn, now: number) => {
  cases.push(["turnWaterfall", [turn, decorated(turn), now]]);
  const result = turnWaterfall(turn, WS, now);
  for (const row of result.rows) cases.push(["rowName", [row]]);
  return result;
};
withRows(turnOf([user(T0), tool("t1", "bash", T0 + 400, T0 + 38_600), tool("t2", "bash", T0 + 38_700, T0 + 38_900), answer(T0 + 39_000, T0 + 40_000)]), T0 + 99_000);
withRows(turnOf([user(T0), tool("t1", "bash", T0 + 10, T0 + 900)]), T0 + 1000);
withRows(turnOf([user(T0), tool("t1", "bash", T0 + 1000)], "running"), T0 + 6000);
withRows(turnOf([user(), tool("t1", "bash", 0, 1, { at: undefined, endedAt: undefined })]), T0);
withRows(turnOf([user(), tool("t1", "bash", 0, 1.7)]), T0);
withRows(turnOf([user(T0), tool("t1", "task", T0 + 500, T0 + 20_500, {
  category: "agent", summary: "scout the repo", subagents: { runs: [
    { id: "r1", agent: "scout", task: "find   the\nentry point", status: "done", durationMs: 12_000, tokens: 12_400, cost: 0.04 },
    { id: "r2", agent: "worker", task: "", status: "done", durationMs: 8000 },
    { id: "r3", agent: "late", task: "x", status: "done" },
  ] },
}), answer(T0 + 21_000, T0 + 21_500)]), T0 + 30_000);
withRows(turnOf([user(T0), { kind: "assistant", id: "k", text: "", thinking: "hm", streaming: false, at: T0 + 100, endedAt: T0 + 900 }, answer(T0 + 1000, T0 + 1500)]), T0 + 2000);
withRows(turnOf([user(T0), { kind: "assistant", id: "k", text: "interim", thinking: "hm", streaming: true, at: T0 + 100 }, { kind: "assistant", id: "a", text: "answer", thinking: "thought", streaming: true, at: T0 + 150 }], "running"), T0 + 900);
withRows(turnOf([user(T0), tool("p", "ExitPlanMode", T0 + 100, T0 + 200, { category: "other", plan: "x" }), tool("b", "bash", T0 + 300, T0 + 400, { status: "error" }), answer(T0 + 500, T0 + 600)]), T0 + 700);
withRows(turnOf([user(T0), tool("test", "bash", T0 + 100, T0 + 400, { output: '✓ tests/unit/a.test.ts\nTest Files  1 passed (1)\nTests  4 passed (4)' }), tool("m", "mcp__github__listIssues", T0 + 500, T0 + 600)]), T0 + 700);
withRows(turnOf([user(T0), tool("a", "agent", T0 + 100, T0 + 200), answer(T0 + 300, T0 + 350), tool("b", "agent", T0 + 400, T0 + 500)]), T0 + 700);
withRows(turnOf([user(T0), tool("a", "bash", T0 + 100, T0 + 200), tool("b", "bash", T0 + 300, T0 + 400), tool("c", "bash", T0 + 500, T0 + 600)]), T0 + 700);
withRows(turnOf([user(T0), tool("live", "task", T0 + 200, T0 + 500, { category: "agent", subagents: { runs: [
  { id: "r1", agent: "worker", task: "find the implementation and make the necessary changes to the files", status: "running" },
  { id: "r2", agent: "second", task: "short", status: "pending", durationMs: 400 },
] } }), answer(T0 + 600, T0 + 700), tool("after", "bash", T0 + 800, T0 + 1000)]), T0 + 1000);
export const golden: GoldenModule = { name: "waterfall", fns: { niceStep, niceAxis, tickLabel, atLabel, rowName, turnWaterfall: (turn: Turn, _tools: unknown, now: number) => turnWaterfall(turn, WS, now) }, cases };
