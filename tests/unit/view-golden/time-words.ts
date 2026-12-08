import * as timeWords from "../../../src/shared/time-words.js";
import { NOW, type Fn, type GoldenModule } from "./types.js";

export const golden: GoldenModule = {
  name: "time-words",
  fns: timeWords as unknown as Record<string, Fn>,
  cases: [
    ...[0, 400, 499, 500, 999, 1000, 1499, 1500, 59_499, 59_500, 60_000, 61_000, 125_000, 3_599_000, 3_600_000, 3_660_000, 7_384_000, -5].map((ms): [string, unknown[]] => ["formatDuration", [ms]]),
    ...[0, 50, 949, 950, 1234, 1250, 1350, 9_949, 9_950, 9_999, 10_000, 65_000, -20].map((ms): [string, unknown[]] => ["formatSpan", [ms]]),
    ...[0, 29_000, 30_000, 89_999, 90_000, 59 * 60_000, 59.5 * 60_000, 3 * 3_600_000, 23.4 * 3_600_000, 23.5 * 3_600_000, 2 * 86_400_000, 29 * 86_400_000, -60_000].map((back): [string, unknown[]] => ["ago", [NOW - back, NOW]]),
  ],
};
