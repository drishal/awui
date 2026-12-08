import { CONTEXT_DANGER_PERCENT, CONTEXT_WARN_PERCENT, contextTone, hasContextFigure, ringPercent } from "../../../src/web/context-tone.js";
import type { ContextUsage } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const ctx = (percent: number | null, window = 200_000): ContextUsage => ({ tokens: percent === null ? null : (percent / 100) * window, window, percent });
const percents = [0, 42, 74.9, 75, 82, 89.9, 90, 100, 120, -1];
const draws = [null, 0, 0.4, 0.5, 50].map((percent): ContextUsage => ({ tokens: percent === null ? null : (percent / 100) * 200_000, window: 200_000, percent }));

export const golden: GoldenModule = {
  name: "context-tone",
  fns: {
    contextTone: contextTone,
    hasContextFigure: hasContextFigure,
    ringPercent: ringPercent,
    warnPercent: () => CONTEXT_WARN_PERCENT,
    dangerPercent: () => CONTEXT_DANGER_PERCENT,
  } as unknown as Record<string, Fn>,
  cases: [
    ...percents.map((percent): [string, unknown[]] => ["contextTone", [percent]]),
    ...[null, ...draws].map((context): [string, unknown[]] => ["hasContextFigure", [context]]),
    ...[42.44, 42.45, 42.4, 0.04, 0.05, 0, -1, 120, 99.96, 50].map((percent): [string, unknown[]] => ["ringPercent", [percent]]),
    ["warnPercent", []],
    ["dangerPercent", []],
  ],
};
