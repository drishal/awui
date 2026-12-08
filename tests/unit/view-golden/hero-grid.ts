import { CELL, SHEET_SIZE, SPEED, linePositions, sheetOffset } from "../../../src/web/hero-grid.js";
import type { Fn, GoldenModule } from "./types.js";

const offsets = [0, 500, 1000, 1500, 2000, 2500, 3000, 3500, 4000, 4500, -50, 400_000];
const sizes = [288, 96, 400];

export const golden: GoldenModule = {
  name: "hero-grid",
  fns: {
    sheetOffset: sheetOffset,
    linePositions: linePositions,
    sheetSize: () => SHEET_SIZE,
    cell: () => CELL,
    speed: () => SPEED,
  } as unknown as Record<string, Fn>,
  cases: [
    ...offsets.map((ms): [string, unknown[]] => ["sheetOffset", [ms]]),
    ...offsets.flatMap((ms) => sizes.map((size): [string, unknown[]] => ["linePositions", [sheetOffset(ms), size]])),
    ...sizes.map((size): [string, unknown[]] => ["linePositions", [7, size]]),
    ...sizes.map((size): [string, unknown[]] => ["linePositions", [0, size]]),
    ...sizes.map((size): [string, unknown[]] => ["linePositions", [17.999, size]]),
    ["sheetSize", []],
    ["cell", []],
    ["speed", []],
  ],
};
