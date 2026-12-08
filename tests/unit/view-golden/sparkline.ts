import { COMPACT_DROP, SPARK_H, SPARK_MAX_POINTS, SPARK_W, downsample, percents, sparkline } from "../../../src/web/sparkline.js";
import type { ContextPoint } from "../../../src/shared/protocol.js";
import { wellFormed, type Fn, type GoldenModule } from "./types.js";

const pts = (...p: Array<number | null>): ContextPoint[] => p.map((percent) => ({ percent, tokens: null }));

export const golden: GoldenModule = {
  name: "sparkline",
  fns: {
    percents: percents,
    downsample: downsample,
    sparkline: sparkline,
    sparkW: () => SPARK_W,
    sparkH: () => SPARK_H,
    sparkMaxPoints: () => SPARK_MAX_POINTS,
    compactDrop: () => COMPACT_DROP,
  } as unknown as Record<string, Fn>,
  cases: [
    ["percents", [pts()]],
    ["percents", [pts(10, null, 30)]],
    ["percents", [pts(10, null)]],
    ["percents", [pts(-5, 105, null)]],
    ["sparkline", [pts()]],
    ["sparkline", [pts(10)]],
    ["sparkline", [pts(10, null)]],
    ["sparkline", [pts(0, 100)]],
    ["sparkline", [pts(30, 60, 90)]],
    ["sparkline", [pts(100, 50, 0)]],
    ["sparkline", [pts(0, 100, 0, 100)]],
    ["sparkline", [pts(90, 40, 90)]],
    ...[10, 40, 60, 61, 100].map((max): [string, unknown[]] => ["downsample", [Array.from({ length: 200 }, (_, i) => i / 2), max]]),
    ["downsample", [Array.from({ length: 300 }, (_, i) => (i < 151 ? i / 4 : (i - 151) / 4)), 60]],
    ["downsample", [[40, 38, 41], 60]],
    ["downsample", [[], 60]],
    ["downsample", [[7], 60]],
    ["downsample", [Array.from({ length: 500 }, (_, i) => i / 5), 60]],
    ["sparkline", [pts(...Array.from({ length: 300 }, (_, i) => (i < 151 ? i / 4 : (i - 151) / 4)))]],
    ["sparkline", [pts(...Array.from({ length: 120 }, (_, i) => 30 + (i % 7)))]],
    ["sparkW", []],
    ["sparkH", []],
    ["sparkMaxPoints", []],
    ["compactDrop", []],
  ].map((c) => c as [string, unknown[]]),
};
void wellFormed;
