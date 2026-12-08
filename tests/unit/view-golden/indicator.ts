import { edgeInsets, indicatorRect, leadingEdge, type IndicatorBox } from "../../../src/web/indicator.js";
import type { Fn, GoldenModule } from "./types.js";

const boxes: IndicatorBox[] = [{ offset: 100.4, size: 80.2 }, { offset: 181.6, size: 60.9 }, { offset: 243.1, size: 0 }];
const rails: IndicatorBox[] = [{ offset: 213.6, size: 32 }, { offset: 247.6, size: 32 }, { offset: 281.2, size: 32 }];
const cases: Array<[string, unknown[]]> = [];
for (const [items, active, strip] of [
  [boxes, 0, 100], [boxes, 1, 100], [boxes, 2, 100], [boxes, 5, 100], [[], 0, 100],
  [[{ offset: 900, size: 50 }], 0, 100], [[{ offset: 90, size: 50 }], 0, 100],
  [rails, 2, 195], [[{ offset: 0, size: -1 }], 0, 0],
  [[{ offset: -100.5, size: 20.5 }], 0, -20.2],
  [[{ offset: -100.6, size: 20.6 }], 0, -20.2],
  [[{ offset: 0.5, size: 10.5 }], 0, 0.6],
] as const) cases.push(["indicatorRect", [items, active, strip]]);
for (const [from, to] of [
  [null, { offset: 100, size: 80 }],
  [{ offset: 0, size: 80 }, { offset: 100, size: 80 }],
  [{ offset: 100, size: 80 }, { offset: 0, size: 80 }],
  [{ offset: 100, size: 80 }, { offset: 100, size: 80 }],
  [{ offset: 0, size: 80 }, { offset: 50, size: 20 }],
  [{ offset: 50, size: 20 }, { offset: 0, size: 80 }],
  [{ offset: 120, size: 32 }, { offset: 156, size: 32 }],
  [{ offset: 156, size: 32 }, { offset: 120, size: 32 }],
] as const) cases.push(["leadingEdge", [from, to]]);
for (const [rect, size] of [
  [{ offset: 40, size: 80 }, 300], [{ offset: 86, size: 32 }, 195], [{ offset: 280, size: 50 }, 300], [{ offset: 10, size: 40 }, 300.6],
  [{ offset: -10, size: 50 }, 300], [{ offset: 10.5, size: 20.5 }, 200.5], [{ offset: 0, size: 0 }, 0],
] as const) cases.push(["edgeInsets", [rect, size]]);
export const golden: GoldenModule = { name: "indicator", fns: { indicatorRect, leadingEdge, edgeInsets } as unknown as Record<string, Fn>, cases };
