import * as forecast from "../../../src/web/forecast.js";
import type { LimitAccount, LimitWindow, UsageReport, UsageTotals } from "../../../src/shared/protocol.js";
import { NOW, type Fn, type GoldenModule } from "./types.js";

const HOUR = 3_600_000;
const DAY = 86_400_000;

const totals = (tokens: number, cost = 0, calls = 3, unpriced = 0): UsageTotals => ({ input: tokens, cachedInput: 0, cacheWrite: 0, output: 0, cost, calls, unpriced });
const day = (day: string, t: UsageTotals): UsageReport["byDay"][number] => ({ day, totals: t, tokensByHarness: {} });

const recentDays = (): UsageReport["byDay"] => [
  day("2026-11-25", totals(100_000, 1)),
  day("2026-11-26", totals(110_000, 2)),
  day("2026-11-27", totals(120_000, 3)),
  day("2026-11-28", totals(900_000, 4)),
  day("2026-11-29", totals(140_000, 5)),
];

const window = (over: Partial<LimitWindow>): LimitWindow => ({ label: "5 hours", used: 0.36, resetsAt: NOW + 2 * HOUR, ...over });
const account = (over: Partial<LimitAccount>): LimitAccount => ({ id: "claude", source: "Claude Code", provider: "anthropic", windows: [window({})], limited: false, at: NOW, ...over });

const opts = (now = NOW) => ({ now });

export const golden: GoldenModule = {
  name: "forecast",
  fns: forecast as unknown as Record<string, Fn>,
  cases: [
    ...[
      ["runway", [[], opts()]],
      ["runway", [[day("2026-11-28", totals(5_000)), day("2026-11-29", totals(6_000))], opts()]],
      ["runway", [recentDays(), opts()]],
      [
        "runway",
        [
          [day("2026-11-20", totals(0)), day("2026-11-21", totals(0)), ...recentDays()],
          opts(),
        ],
      ],
      [
        "runway",
        [
          [day("2026-11-27", { ...totals(0), cachedInput: 40_000 }), day("2026-11-28", { ...totals(0), cachedInput: 40_000 }), day("2026-11-29", { ...totals(0), cachedInput: 40_000 })],
          opts(),
        ],
      ],
      [
        "runway",
        [
          recentDays().map((d, i) => (i === 2 ? day(d.day, totals(120_000, 0, 1, 1)) : d)),
          opts(),
        ],
      ],
      ["runway", [recentDays(), { now: NOW, horizonDays: 3 }]],
      // Active but all older than the recent span: not a cohort for the next week.
      [
        "runway",
        [
          [20, 19, 18, 17].map((n) => day(new Date(NOW - n * DAY).toISOString().slice(0, 10), totals(50_000))),
          opts(),
        ],
      ],
    ].map((c) => c as [string, unknown[]]),
    ...[
      ["limitWindowMs", ["5 hours"]],
      ["limitWindowMs", ["7 days"]],
      ["limitWindowMs", ["30 days"]],
      ["limitWindowMs", ["2 weeks"]],
      ["limitWindowMs", ["90 minutes"]],
      ["limitWindowMs", ["monthly"]],
      ["limitWindowMs", [""]],
      ["limitWindowMs", [" 7 DAYS "]],
      ["limitWindowMs", ["3hour"]],
    ].map((c) => c as [string, unknown[]]),
    ...[
      ["limitPace", [window({}), NOW]],
      ["limitPace", [window({ used: null }), NOW]],
      ["limitPace", [window({ resetsAt: null }), NOW]],
      ["limitPace", [window({ label: "monthly" }), NOW]],
      ["limitPace", [window({ resetsAt: NOW - HOUR }), NOW]],
      ["limitPace", [window({ resetsAt: NOW + 6 * HOUR }), NOW]],
      ["limitPace", [window({ resetsAt: NOW + 4.75 * HOUR }), NOW]],
      ["limitPace", [window({ used: 0.9 }), NOW]],
      ["limitPace", [window({ used: 0.36, resetsAt: NOW + 4.99 * HOUR }), NOW]],
    ].map((c) => c as [string, unknown[]]),
    // limitsDetail where every window carries a reset time: the exact reset's wording is the
    // machine zone's in the TS, so only null-reset windows go in the fixture (zone-free rows).
    ...[
      [
        "limitsDetail",
        [
          {
            accounts: [
              account({
                windows: [
                  window({ label: "30 days", used: 0.8, resetsAt: null }),
                  window({ label: "7 days", used: 0.5, resetsAt: null }),
                ],
              }),
              account({ id: "omp:x:0", source: "omp", provider: "openai-codex", limited: true, windows: [window({ label: "Weekly", used: 0.2, resetsAt: null })] }),
            ],
            errors: [],
          },
          NOW,
        ],
      ],
    ].map((c) => c as [string, unknown[]]),
  ],
};
