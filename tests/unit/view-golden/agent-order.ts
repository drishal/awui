import { arrangeHarnesses, harnessLine, moveId, setHarnessOn, startHarnessOf } from "../../../src/web/agent-order.js";
import type { GoldenModule } from "./types.js";

const rows = [{ id: "pi", available: true }, { id: "omp", available: true }, { id: "grok", available: false }, { id: "claude", available: true }];
const cases: Array<[string, unknown[]]> = [];
for (const [agents, order] of [[rows, []], [rows, ["claude", "gone", "omp"]], [rows, ["pi", "pi", "claude"]], [[...rows].reverse(), ["pi", "claude"]], [[], ["pi"]], [rows, ["unknown"]], [[{ id: "duplicate", available: true }, { id: "duplicate", available: false }], []]] as const) cases.push(["arrangeHarnesses", [agents, order]]);
for (const [from, to] of [[2, 0], [0, 9], [1, 1], [-1, 0], [3, 0], [0, -1], [1, 2]]) cases.push(["moveId", [["a", "b", "c"], from, to]]);
cases.push(["moveId", [[], 0, 2]], ["moveId", [[], 1, 0]]);
for (const off of [[], ["pi", "omp", "claude"], ["pi", "omp", "grok", "claude"], ["unknown"]]) cases.push(["startHarnessOf", [rows, off]]);
cases.push(["startHarnessOf", [[], []]], ["startHarnessOf", [arrangeHarnesses(rows, ["grok", "claude"]), []]], ["startHarnessOf", [[{ id: "a", available: false }], ["a"]]]);
for (const [ids, off, id, on] of [
  [["a", "b"], [], "a", false], [["a", "b"], ["a"], "b", false], [["a", "b"], ["a"], "a", true],
  [["a", "b"], ["a", "b"], "a", true], [["a", "b"], ["a", "b"], "b", true], [["a", "b"], ["a", "b"], "a", false],
  [["a", "b"], ["a"], "b", true], [["a", "b"], [], "c", false], [["a", "b"], ["c"], "c", false],
] as const) cases.push(["setHarnessOn", [ids, off, id, on]]);
for (const [h, off] of [
  [{ available: true, version: "1.7.0" }, false], [{ available: false, reason: "The grok CLI is not installed." }, false],
  [{ available: true, version: "1.7.0" }, true], [{ available: true }, false], [{ available: true }, true],
  [{ available: false, reason: null }, false], [{ available: false, reason: "Missing", version: "0.1" }, false],
] as const) cases.push(["harnessLine", [h, off]]);
export const golden: GoldenModule = { name: "agent-order", fns: { arrangeHarnesses, moveId, startHarnessOf, setHarnessOn, harnessLine }, cases };
