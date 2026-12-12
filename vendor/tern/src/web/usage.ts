// Usage across sessions, for drawing: tokens and dollars written short, the
// cache's share of the input and its plain expiry fact, the context window's
// capacity mix, the day labels under the chart, and each day's bar split by
// harness. Pure; the numbers come from the server's report.
import type { ContextUsage, SessionUsage, UsageReport, UsageTotals } from "../shared/protocol.js";
import { span } from "./cold-resume.js";
import { resetsIn } from "./limit-words.js";

/** Every token a call moved, in and out. */
export const tokensOf = (t: Pick<UsageTotals, "input" | "cachedInput" | "cacheWrite" | "output">): number => t.input + t.cachedInput + t.cacheWrite + t.output;

/** 950, 12.4k, 3.1M, 2.0B. */
export function shortTokens(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)}M`;
  if (n >= 1e4) return `${Math.round(n / 1e3)}k`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)}k`;
  return String(Math.round(n));
}

/** $0.42, $12.30, $1,204; under a cent, "<$0.01"; nothing priced, "—". */
export function dollars(cost: number, priced: boolean): string {
  if (!priced) return "—";
  if (cost > 0 && cost < 0.01) return "<$0.01";
  return `$${cost >= 1000 ? Math.round(cost).toLocaleString("en-US") : cost.toFixed(2)}`;
}

/** How much of the input the provider served from its cache, 0 to 1 (null with no input). */
export function cacheShare(t: UsageTotals): number | null {
  const all = t.input + t.cachedInput;
  return all > 0 ? t.cachedInput / all : null;
}

/**
 * The cached prefix's one plain fact, from what the harness reported: "Expires in 22m" while
 * the provider still serves it, the lifetime it reported ("5m after a request") when only the
 * window is known, and "No live expiry" otherwise — never an expiry guessed from the clock.
 */
export function cacheExpiry(usage: SessionUsage, now = Date.now()): string {
  const at = usage.promptCacheExpiresAt;
  if (at !== undefined && Number.isFinite(at)) return at > now ? `Expires ${resetsIn(at, now)}` : "No live expiry";
  const ttl = usage.promptCacheTtlMs;
  if (ttl !== undefined && Number.isFinite(ttl) && ttl > 0) return `${span(ttl)} after a request`;
  return "No live expiry";
}

export interface CapacityPart {
  id: string;
  label: string;
  tokens: number;
  /** Share of the window, 0–100. */
  share: number;
}

export interface CapacityMix {
  /** The harness's used figure: its token count, else worked back from its percentage, else the categories' sum. */
  filledTokens: number;
  filledShare: number;
  freeTokens: number | null;
  freeShare: number;
  /** What the reported categories add up to — an estimate that may cover less (or more) than the harness's own figure. */
  reportedTokens: number;
  reportedShare: number;
  categories: CapacityPart[];
}

const clampShare = (n: number) => Math.max(0, Math.min(100, n));

/**
 * A slice's width in the bar, in tenths of a percent. Smaller changes are less than a pixel of a 320px bar,
 * and a meter that keeps restyling itself for them is work nobody can see.
 */
export function visibleShare(share: number): number {
  return Math.round(share * 10) / 10;
}
/**
 * The window split into filled, free, and the reported categories, from the measured inputs
 * alone. The categories are a per-window snapshot: their sum can sit below the harness's own
 * used figure (parts it does not name) — both figures are kept, never averaged into one, and
 * neither is the session's cumulative token total, which counts every turn over again.
 */
export function capacityMix(context: ContextUsage): CapacityMix {
  const categories = (context.categories ?? []).filter((x) => x.tokens > 0);
  const reported = categories.reduce((n, x) => n + x.tokens, 0);
  const window = context.window > 0 ? context.window : 0;
  const filledTokens = context.tokens ?? (context.percent !== null ? (context.percent / 100) * window : reported);
  const filledShare = window > 0 ? clampShare((filledTokens / window) * 100) : 0;
  return {
    filledTokens,
    filledShare,
    freeTokens: window > 0 ? Math.max(0, window - filledTokens) : null,
    freeShare: 100 - filledShare,
    reportedTokens: reported,
    reportedShare: window > 0 ? clampShare((reported / window) * 100) : 0,
    categories: categories.map((x) => ({ id: x.id, label: x.label, tokens: x.tokens, share: window > 0 ? clampShare((x.tokens / window) * 100) : 0 })),
  };
}

/**
 * The days labelled under the chart ("Oct 14"): the last, each month's first,
 * then every `every`th, each kept only where it is far enough from the ones
 * before it (most of `every` days), so two labels never run into each other.
 */
export function dayLabels(days: string[], every: number): Array<string | null> {
  const gap = Math.max(1, Math.round(every * 0.7));
  const out: Array<string | null> = days.map(() => null);
  const taken: number[] = [];
  const put = (i: number) => {
    if (out[i] !== null || taken.some((j) => Math.abs(i - j) < gap)) return;
    taken.push(i);
    out[i] = new Date(`${days[i]}T12:00:00Z`).toLocaleDateString("en-US", { month: "short", day: "numeric", timeZone: "UTC" });
  };
  if (days.length > 0) put(days.length - 1);
  days.forEach((d, i) => {
    if (d.endsWith("-01")) put(i);
  });
  for (let i = 0; i < days.length; i += every) put(i);
  return out;
}

/** Each day's bar as segments by harness (in the report's harness order), heights as shares of the tallest day. */
export function dayBars(report: UsageReport): Array<{ day: string; total: number; segments: Array<{ harnessId: string; share: number; tokens: number }> }> {
  const order = report.byHarness.map((h) => h.harnessId);
  const tallest = Math.max(0, ...report.byDay.map((d) => tokensOf(d.totals)));
  return report.byDay.map((d) => {
    const total = tokensOf(d.totals);
    const segments = order.filter((h) => (d.tokensByHarness[h] ?? 0) > 0).map((h) => ({ harnessId: h, tokens: d.tokensByHarness[h] ?? 0, share: tallest > 0 ? (d.tokensByHarness[h] ?? 0) / tallest : 0 }));
    return { day: d.day, total, segments };
  });
}
