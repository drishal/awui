import { MIN_PROMPTS } from "../../../src/web/turn-spy.js";
import type { Fn, GoldenModule } from "./types.js";

// useActiveTurn is a React hook over the DOM; the golden records its pure decision, mirrored by the
// Rust port: the last turn whose top crossed scrollerTop + 80, else the first; null under MIN_PROMPTS.
const READ_OFFSET = 80;
function activeTurn(scrollerTop: number, turns: Array<[string, number]>): string | null {
  if (turns.length < MIN_PROMPTS) return null;
  const top = scrollerTop + READ_OFFSET;
  let current: string | null = null;
  for (const [id, turnTop] of turns) {
    if (turnTop <= top) current = id;
  }
  return current ?? turns[0]![0];
}

const ids = (n: number) => Array.from({ length: n }, (_, i) => `t${i + 1}`);
const tops = (values: number[]): Array<[string, number]> => values.map((top, i) => [`t${i + 1}`, top]);

const cases: Array<[string, unknown[]]> = [
  ["activeTurn", [0, []]],
  ["activeTurn", [0, tops([100])]],
  ["activeTurn", [0, tops([100, 200])]],
  ...[0, 20, 79, 80, 81, 120, 320, 520, 10_000, -500].map((top): [string, unknown[]] => ["activeTurn", [top, tops([0, 200, 400, 600])]]),
  ...[0, 79, 80, 81].map((top): [string, unknown[]] => ["activeTurn", [top, tops([80, 200, 300])]]),
  ["activeTurn", [0, tops([-1, 80, 300])]],
  ["activeTurn", [0, tops([81, 200, 300])]],
  ["activeTurn", [0, ids(3).map((id) => [id, 0])]],
  ["activeTurn", [0, [["a", 100], ["b", 50], ["c", 90]]]],
  ["activeTurn", [100.5, [["a", 180.4], ["b", 180.5], ["c", 180.6]]]],
  ["activeTurn", [0, ids(12).map((id, i) => [id, i * 100])]],
  ["activeTurn", [450, ids(12).map((id, i) => [id, i * 100])]],
  ["activeTurn", [0, [["turn-with-dash", 0], ["turn ünïcode", 90], ["turn三", 500]]]],
];
export const golden: GoldenModule = { name: "turn-spy", fns: { activeTurn } as unknown as Record<string, Fn>, cases };
