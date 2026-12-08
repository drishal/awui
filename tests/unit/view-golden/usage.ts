import * as usage from "../../../src/web/usage.js";
import type { UsageReport, UsageTotals } from "../../../src/shared/protocol.js";
import { NOW, type Fn, type GoldenModule } from "./types.js";

const totals = (over: Partial<UsageTotals> = {}): UsageTotals => ({ input: 0, cachedInput: 0, cacheWrite: 0, output: 0, cost: 0, calls: 0, unpriced: 0, ...over });

const context = (tokens: number | null, window: number, percent: number | null, categories?: { id: string; label: string; tokens: number }[]) => ({ tokens, window, percent, ...(categories ? { categories } : {}) });

const report = {
  byHarness: [{ harnessId: "pi" }, { harnessId: "claude" }],
  byDay: [
    { day: "a", totals: totals({ input: 100 }), tokensByHarness: { pi: 100 } },
    { day: "b", totals: totals({ input: 400 }), tokensByHarness: { claude: 300, pi: 100 } },
    { day: "c", totals: totals(), tokensByHarness: {} },
  ],
} as unknown as UsageReport;

const day = (day: string, input: number, cost = 0, calls = 3, unpriced = 0) => ({ day, totals: totals({ input, cost, calls, unpriced }), tokensByHarness: {} });
const days = [day("2026-11-25", 100_000, 1), day("2026-11-26", 110_000, 2), day("2026-11-27", 120_000, 3), day("2026-11-28", 900_000, 4), day("2026-11-29", 140_000, 5)];

const session = (over: object = {}) => over as Parameters<typeof usage.cacheExpiry>[0];

export const golden: GoldenModule = {
  name: "usage",
  fns: usage as unknown as Record<string, Fn>,
  cases: [
    ...[0, 950, 999, 1000, 1240, 9_949, 9_950, 9_999, 10_000, 12_400, 999_999, 1_000_000, 3_100_000, 1e9, 2e9, 2.5e9].map((n): [string, unknown[]] => ["shortTokens", [n]]),
    ...[
      [0, true],
      [0.42, true],
      [0.004, true],
      [0.0099, true],
      [0.01, true],
      [5.5, true],
      [12.345, true],
      [999.995, true],
      [1000, true],
      [1204.4, true],
      [1_234_567.89, true],
      [5, false],
      [0.5, false],
      [-3, true],
    ].map(([cost, priced]): [string, unknown[]] => ["dollars", [cost, priced]]),
    ...[
      [totals({ input: 25, cachedInput: 75 })],
      [totals({ input: 100 })],
      [totals({ input: 0, cachedInput: 0 })],
      [totals()],
      [totals({ input: 0, cachedInput: 40_000 })],
    ].map(([t]): [string, unknown[]] => ["cacheShare", [t]]),
    ...[
      [session({ promptCacheExpiresAt: NOW + 22 * 60_000 })],
      [session({ promptCacheExpiresAt: NOW + 61 * 60_000 })],
      [session({ promptCacheExpiresAt: NOW - 60_000 })],
      [session({ promptCacheExpiresAt: NOW })],
      [session({ promptCacheTtlMs: 5 * 60_000 })],
      [session({ promptCacheTtlMs: 3_600_000 })],
      [session({ promptCacheTtlMs: 2 * 86_400_000 })],
      [session({ promptCacheTtlMs: 0 })],
      [session({ promptCacheTtlMs: -5 })],
      [session({})],
      [session({ promptCacheExpiresAt: NOW + 30 * 60_000, promptCacheTtlMs: 5 * 60_000 })],
    ].map(([u]): [string, unknown[]] => ["cacheExpiry", [u, NOW]]),
    ...[
      [context(80_000, 200_000, 40, [{ id: "system", label: "System", tokens: 30_000 }, { id: "messages", label: "Messages", tokens: 20_000 }])],
      [context(80_000, 200_000, 40, [{ id: "system", label: "System", tokens: 30_000 }])],
      [context(null, 200_000, 40)],
      [context(null, 200_000, null, [{ id: "system", label: "System", tokens: 30_000 }])],
      [context(null, 0, null)],
      [context(null, 200_000, null)],
      [context(80_000, 0, 40)],
      [context(50_000, 200_000, 25, [])],
      [context(150_000, 200_000, 75, [{ id: "system", label: "System", tokens: 30_000 }, { id: "x", label: "X", tokens: 0 }])],
      [context(-10_000, 200_000, -5)],
      [context(250_000, 200_000, 125)],
    ].map(([c]): [string, unknown[]] => ["capacityMix", [c]]),
    ...[0, 8.444, 8.46, 0.04, 0.05, 99.96, 100, 100.04, -0.04].map((s): [string, unknown[]] => ["visibleShare", [s]]),
    ...[
      ["dayLabels", [["2026-09-29", "2026-09-30", "2026-10-01", "2026-10-02", "2026-10-03"], 3]],
      ["dayLabels", [["2026-10-01", "2026-10-02", "2026-10-03"], 1]],
      ["dayLabels", [[], 3]],
      ["dayLabels", [["2026-10-14"], 2]],
      [
        "dayLabels",
        [
          Array.from({ length: 89 }, (_, i) => new Date(Date.UTC(2026, 6, 19) + i * 86_400_000).toISOString().slice(0, 10)),
          15,
        ],
      ],
      ["dayLabels", [["2026-01-01", "2026-01-02", "2026-01-03", "2026-02-01", "2026-02-02"], 2]],
      ["dayLabels", [["2026-03-01", "2026-03-02"], 0.5]],
    ].map((c) => c as [string, unknown[]]),
    ...[
      ["dayBars", [report]],
      [
        "dayBars",
        [
          {
            byHarness: [],
            byDay: [{ day: "x", totals: totals({ input: 10 }), tokensByHarness: { pi: 10 } }],
          } as unknown as UsageReport,
        ],
      ],
      [
        "dayBars",
        [
          {
            byHarness: [{ harnessId: "claude" }, { harnessId: "pi" }],
            byDay: [{ day: "y", totals: totals(), tokensByHarness: {} }],
          } as unknown as UsageReport,
        ],
      ],
    ].map((c) => c as [string, unknown[]]),
    ...[
      [totals({ input: 100, cachedInput: 20, cacheWrite: 5, output: 30 })],
      [totals()],
    ].map(([t]): [string, unknown[]] => ["tokensOf", [t]]),
  ],
};
