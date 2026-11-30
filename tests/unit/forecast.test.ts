// The forecast helpers' numbers: a runway projected from the report's own days (never from
// zero days, never past its horizon, never priced while a call is unpriced), a limit window's
// pace from its own share and reset, and the exact-reset / plain-expiry facts. Pure, so the
// tests pin the rules the panels draw against; a fixed `now` keeps every figure exact.
import { describe, expect, it } from "vitest";
import type { LimitAccount, LimitWindow, UsageLimits, UsageReport, UsageTotals } from "../../src/shared/protocol.js";
import { cacheExpiry, capacityMix, visibleShare } from "../../src/web/usage.js";
import { limitPace, limitWindowMs, limitsDetail, resetExact, runway, RUNWAY_HORIZON_DAYS } from "../../src/web/forecast.js";

const NOW = Date.parse("2026-11-29T12:00:00Z");
const HOUR = 3_600_000;
const DAY = 86_400_000;

const totals = (tokens: number, cost = 0, calls = 3, unpriced = 0): UsageTotals => ({
  input: tokens,
  cachedInput: 0,
  cacheWrite: 0,
  output: 0,
  cost,
  calls,
  unpriced,
});

const day = (day: string, t: UsageTotals): UsageReport["byDay"][number] => ({ day, totals: t, tokensByHarness: {} });

/** Five recent active days, one heavy one among them; median 120k, average far above. */
const recentDays = (): UsageReport["byDay"] => [
  day("2026-11-25", totals(100_000, 1)),
  day("2026-11-26", totals(110_000, 2)),
  day("2026-11-27", totals(120_000, 3)),
  day("2026-11-28", totals(900_000, 4)),
  day("2026-11-29", totals(140_000, 5)),
];

describe("runway", () => {
  it("is null on insufficient data: no report, too few active days, none recent", () => {
    expect(runway([], { now: NOW })).toBeNull();
    expect(runway([day("2026-11-28", totals(5_000)), day("2026-11-29", totals(6_000))], { now: NOW })).toBeNull();
    // Active but all older than the recent span: not a cohort for the next week.
    const old = [20, 19, 18, 17].map((n) => day(new Date(NOW - n * DAY).toISOString().slice(0, 10), totals(50_000)));
    expect(runway(old, { now: NOW })).toBeNull();
  });

  it("counts only active days: zero days stay out of the cohort instead of dragging the medians", () => {
    const byDay = [
      day("2026-11-20", totals(0)), // quiet
      day("2026-11-21", totals(0)), // quiet
      ...recentDays(),
    ];
    const f = runway(byDay, { now: NOW })!;
    expect(f).not.toBeNull();
    expect(f.days).toBe(5);
    expect(f.quietDays).toBe(2);
    expect(f.tokensPerDay).toBe(120_000);
    expect(f.projectedTokens).toBe(120_000 * RUNWAY_HORIZON_DAYS);
  });

  it("counts cached tokens as usage, since a cached call still fills the window", () => {
    const cached = { ...totals(0), cachedInput: 40_000 };
    const f = runway([day("2026-11-27", cached), day("2026-11-28", cached), day("2026-11-29", cached)], { now: NOW })!;
    expect(f).not.toBeNull();
    expect(f.tokensPerDay).toBe(40_000);
  });

  it("projects the next seven days, never the report's range, and keeps the horizon in the text", () => {
    const f = runway(recentDays(), { now: NOW })!;
    expect(f.horizonDays).toBe(7);
    expect(f.projectedTokens).toBe(840_000); // median 120k × 7, not the 30-day range's sum
    expect(f.projectedCalls).toBe(21);
    expect(f.text).toBe("At recent daily usage, projected ~840k tokens and ~21 model calls next 7 days (about $21.00).");
    expect(f.text).toContain("next 7 days");
  });

  it("is a median cohort: one heavy day cannot own the projection", () => {
    const f = runway(recentDays(), { now: NOW })!;
    expect(f.tokensPerDay).toBe(120_000);
    expect(f.spanDays).toBe(4);
  });

  it("forecasts money only while every cohort day is priced; unpriced usage projects tokens alone", () => {
    const priced = runway(recentDays(), { now: NOW })!;
    expect(priced.costPerDay).toBe(3);
    expect(priced.projectedCost).toBe(21);
    expect(priced.text).toContain("$21.00");

    const unpricedDays = recentDays().map((d, i) => (i === 2 ? day(d.day, totals(120_000, 0, 1, 1)) : d));
    const f = runway(unpricedDays, { now: NOW })!;
    expect(f.costPerDay).toBeNull();
    expect(f.projectedCost).toBeNull();
    expect(f.text).not.toContain("$");
  });

  it("writes an explicit basis line, never a probability or a lease", () => {
    const f = runway(recentDays(), { now: NOW })!;
    expect(f.text).toMatch(/^At recent daily usage, projected ~/);
    expect(f.text).not.toMatch(/%/);
  });
});

describe("limitWindowMs", () => {
  it("reads a window's length from its own label", () => {
    expect(limitWindowMs("5 hours")).toBe(5 * HOUR);
    expect(limitWindowMs("7 days")).toBe(7 * DAY);
    expect(limitWindowMs("30 days")).toBe(30 * DAY);
    expect(limitWindowMs("2 weeks")).toBe(14 * DAY);
    expect(limitWindowMs("90 minutes")).toBe(90 * 60_000);
  });

  it("is null when the label names no window", () => {
    expect(limitWindowMs("monthly")).toBeNull();
    expect(limitWindowMs("")).toBeNull();
  });
});

describe("limitPace", () => {
  const w = (over: Partial<LimitWindow>): LimitWindow => ({ label: "5 hours", used: 0.36, resetsAt: NOW + 2 * HOUR, ...over });

  it("is null while any input is missing or the label names no window", () => {
    expect(limitPace(w({ used: null }), NOW)).toBeNull();
    expect(limitPace(w({ resetsAt: null }), NOW)).toBeNull();
    expect(limitPace(w({ label: "monthly" }), NOW)).toBeNull();
  });

  it("is null for a window that has reset, starts later, or is too young for a pace", () => {
    expect(limitPace(w({ resetsAt: NOW - HOUR }), NOW)).toBeNull();
    expect(limitPace(w({ resetsAt: NOW + 6 * HOUR }), NOW)).toBeNull(); // 5h window starting in an hour
    expect(limitPace(w({ resetsAt: NOW + 4.75 * HOUR }), NOW)).toBeNull(); // 5 % elapsed
  });

  it("projects the provider's own share to its reset: 36 % used at 60 % elapsed → ~60 %", () => {
    const p = limitPace(w({}), NOW)!;
    expect(p).not.toBeNull();
    expect(p.elapsedShare).toBeCloseTo(0.6, 5);
    expect(p.projectedShare).toBeCloseTo(0.6, 5);
    expect(p.fillsFirst).toBe(false);
    expect(p.text).toBe("At this pace until reset, ~60% used");
  });

  it("says the limit is reached first when the projection passes 1", () => {
    const p = limitPace(w({ used: 0.9 }), NOW)!;
    expect(p.projectedShare).toBeGreaterThan(1);
    expect(p.fillsFirst).toBe(true);
    expect(p.text).toBe("At this pace until reset, the limit is reached first");
  });
});

describe("resetExact", () => {
  it("names today's clock time for a same-day reset", () => {
    expect(resetExact(NOW + 2 * HOUR, NOW)).toMatch(/^\d{1,2}:\d{2} [AP]M today$/);
  });

  it("names the weekday within the week", () => {
    expect(resetExact(NOW + 2 * DAY, NOW)).toMatch(/^[A-Z][a-z]{2} \d{1,2}:\d{2} [AP]M$/);
  });

  it("names the date beyond the week", () => {
    expect(resetExact(NOW + 30 * DAY, NOW)).toMatch(/^Dec 29, \d{1,2}:\d{2} [AP]M$/);
  });
});

describe("limitsDetail", () => {
  const window = (over: Partial<LimitWindow>): LimitWindow => ({ label: "5 hours", used: 0.36, resetsAt: NOW + 2 * HOUR, ...over });
  const account = (over: Partial<LimitAccount>): LimitAccount => ({
    id: "claude",
    source: "Claude Code",
    provider: "anthropic",
    windows: [window({})],
    limited: false,
    at: NOW,
    ...over,
  });

  it("normalizes every reported window intact: label, share, level, exact reset, pace", () => {
    const limits: UsageLimits = {
      accounts: [
        account({
          windows: [
            window({}),
            window({ label: "7 days", used: null, resetsAt: NOW + 3 * DAY }),
            window({ label: "30 days", used: 0.8, resetsAt: null }),
          ],
        }),
      ],
      errors: [],
    };
    const [a] = limitsDetail(limits, NOW);
    expect(a!.name).toBe("Claude");
    expect(a!.windows).toHaveLength(3);
    const [five, week, month] = a!.windows;
    expect(five!.level).toBe("ok");
    expect(five!.reset).toMatch(/today$/);
    expect(five!.pace).not.toBeNull();
    expect(week!.used).toBeNull();
    expect(week!.pace).toBeNull(); // no measured share → no pace, no fake zero
    expect(week!.reset).not.toBeNull();
    expect(month!.level).toBe("warn");
    expect(month!.reset).toBeNull();
    expect(month!.pace).toBeNull();
  });

  it("marks a limited account full and keeps its windows measured", () => {
    const [a] = limitsDetail({ accounts: [account({ limited: true })], errors: [] }, NOW);
    expect(a!.limited).toBe(true);
    expect(a!.windows[0]!.level).toBe("full");
  });

  it("keeps the harness's own account name", () => {
    const [a] = limitsDetail({ accounts: [account({ id: "omp:x:0", source: "omp", provider: "openai-codex" })], errors: [] }, NOW);
    expect(a!.name).toBe("ChatGPT");
  });
});

describe("capacityMix", () => {
  it("splits the window into filled, free, and the reported categories", () => {
    const m = capacityMix({
      tokens: 80_000,
      window: 200_000,
      percent: 40,
      categories: [
        { id: "system", label: "System", tokens: 30_000 },
        { id: "messages", label: "Messages", tokens: 20_000 },
      ],
    });
    expect(m.filledTokens).toBe(80_000);
    expect(m.filledShare).toBe(40);
    expect(m.freeTokens).toBe(120_000);
    expect(m.freeShare).toBe(60);
    expect(m.reportedTokens).toBe(50_000);
    expect(m.reportedShare).toBe(25);
    expect(m.categories.map((c) => c.share)).toEqual([15, 10]);
  });

  it("keeps the categories' sum and the harness's figure apart when they differ", () => {
    const m = capacityMix({ tokens: 80_000, window: 200_000, percent: 40, categories: [{ id: "system", label: "System", tokens: 30_000 }] });
    expect(m.reportedTokens).toBe(30_000);
    expect(m.reportedTokens).not.toBe(m.filledTokens);
    expect(m.freeShare).toBe(100 - 40);
  });

  it("works the filled figure back from the percentage when no token count is given", () => {
    const m = capacityMix({ tokens: null, window: 200_000, percent: 40 });
    expect(m.filledTokens).toBe(80_000);
    expect(m.filledShare).toBe(40);
    expect(m.freeTokens).toBe(120_000);
  });

  it("falls back to the categories' sum with neither a count nor a percentage", () => {
    const m = capacityMix({ tokens: null, window: 200_000, percent: null, categories: [{ id: "system", label: "System", tokens: 30_000 }] });
    expect(m.filledTokens).toBe(30_000);
    expect(m.freeTokens).toBe(170_000);
  });

  it("stays quiet with no window to measure against", () => {
    const m = capacityMix({ tokens: null, window: 0, percent: null });
    expect(m.filledShare).toBe(0);
    expect(m.freeTokens).toBeNull();
  });
});

describe("visibleShare", () => {
  it("keeps a slice's width in tenths of a percent, the smallest change the bar can show", () => {
    expect(visibleShare(8.444)).toBe(8.4);
    expect(visibleShare(8.46)).toBe(8.5);
    expect(visibleShare(0.04)).toBe(0);
    expect(visibleShare(100)).toBe(100);
  });
});

describe("cacheExpiry", () => {
  it("says 'Expires in …' while the reported expiry is ahead, and no live expiry past it", () => {
    expect(cacheExpiry({ promptCacheExpiresAt: NOW + 22 * 60_000 } as never, NOW)).toBe("Expires in 22m");
    expect(cacheExpiry({ promptCacheExpiresAt: NOW - 60_000 } as never, NOW)).toBe("No live expiry");
  });

  it("names the reported lifetime when only the window is known", () => {
    expect(cacheExpiry({ promptCacheTtlMs: 5 * 60_000 } as never, NOW)).toBe("5m after a request");
    expect(cacheExpiry({ promptCacheTtlMs: HOUR } as never, NOW)).toBe("1h 0m after a request");
  });

  it("says no live expiry when the harness reports no cache window, never an invented one", () => {
    expect(cacheExpiry({} as never, NOW)).toBe("No live expiry");
    expect(cacheExpiry({ promptCacheTtlMs: 0 } as never, NOW)).toBe("No live expiry");
  });
});
