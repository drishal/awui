import { heatLevel, heatmapCells, heatMonths, heatStep, heatThresholds, type HeatDay } from "../../../src/web/heatmap.js";
import type { Fn, GoldenModule } from "./types.js";

const run = (first: string, tokens: number[]): HeatDay[] => tokens.map((t, i) => ({ day: new Date(Date.parse(`${first}T12:00:00Z`) + i * 86_400_000).toISOString().slice(0, 10), tokens: t, cost: t / 1000 }));
const thresholds = [[0, 0, 0], [2, 4, 6], [1, 1, 1], [1, 5, 10], [0, 0, 5], [0, 5, 5], [5, 5, 5]];
const grids = [
  run("2026-10-14", [500]), run("2026-10-14", [0]),
  run("2026-10-11", [0, 1, 2, 3, 4, 5, 6, 7, 8, 100]),
  run("2026-10-14", [1, 1, 1, 1, 1]),
  run("2026-03-04", [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
  run("2026-10-28", [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
  [{ day: "2026-10-12", tokens: 900, cost: 0 }, { day: "2026-10-13", tokens: 1, cost: 5 }],
  run("2026-03-05", [0, 1, 1, 2, 5, 5, 5, 5, 6, 7, 10, 10, 19, 20, 22, 22, 25, 25, 30]),
  run("2026-02-27", [1, 0, 0, 1, 2, 4]),
  run("2025-12-31", [1, 1, 1, 2]),
  run("2024-02-27", [1, 2, 3, 4, 5]),
];
const monthGrids = [run("2026-09-28", Array(8).fill(1)), run("2026-09-06", Array(50).fill(1)), run("2025-12-28", Array(12).fill(1)), run("2024-02-25", Array(7).fill(1))];
const keyCases: Array<[number, string, number]> = [[10, "ArrowRight", 30], [10, "ArrowLeft", 30], [10, "ArrowDown", 30], [10, "ArrowUp", 30], [0, "ArrowUp", 30], [25, "ArrowRight", 30], [10, "a", 30], [10, "End", 30], [10, "Home", 30], [0, "Home", 30], [29, "End", 30], [0, "ArrowLeft", 0], [1, "ArrowRight", 1], [-1, "ArrowUp", 3]];

export const golden: GoldenModule = {
  name: "heatmap",
  fns: {
    heatThresholds: (values: number[]) => heatThresholds(values),
    heatLevel: (value: number, t: [number, number, number]) => heatLevel(value, t),
    heatmapCells, heatMonths: (cells: ReturnType<typeof heatmapCells>["cells"], gap: number) => heatMonths(cells, gap), heatStep,
  } as Record<string, Fn>,
  cases: [
    ...[[], [0, 0], [0, 1, 2, 3, 4, 5, 6, 7, 8], [1], [1, 1], [-1, 0, 1], [5, 1, 3, 2, 4], [0.01, 0.02, 0.03, 0.04], [100, 1, 50, 0, 10]].map((values): [string, unknown[]] => ["heatThresholds", [values]]),
    ...thresholds.flatMap(t => [-1, 0, 0.5, 1, 2, 3, 4, 5, 6, 9, 10, 11, 100].map((value): [string, unknown[]] => ["heatLevel", [value, t]])),
    ...grids.flatMap((days): Array<[string, unknown[]]> => [["heatmapCells", [days, "tokens"]], ["heatmapCells", [days, "cost"]]]),
    ["heatmapCells", [[], "tokens"]], ["heatmapCells", [[], "cost"]],
    ...monthGrids.flatMap((days) => {
      const cells = heatmapCells(days, "tokens").cells;
      return [0, 1, 3, 5].map((gap): [string, unknown[]] => ["heatMonths", [cells, gap]]);
    }),
    ["heatMonths", [[], 3]],
    ...keyCases.map((args): [string, unknown[]] => ["heatStep", args]),
  ],
};
