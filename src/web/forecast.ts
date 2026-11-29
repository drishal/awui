// Forecasts drawn only from what the server already measured: a seven-day runway from the
// usage report's own days, and a limit window's pace from its own share and reset time.
// Pure, with no React and no runtime dependencies. Nothing here converts session tokens
// into quota, prices a model from its name, or invents an expiry: every figure traces to
// a reported one, and anything unknown stays unknown.
import type { LimitWindow, UsageLimits, UsageReport } from "../shared/protocol.js";
import { accountName, level } from "./limit-words.js";
import { dollars, shortTokens, tokensOf } from "./usage.js";

/** Fewer active days than this is not a cohort. */
export const RUNWAY_MIN_DAYS = 3;
/** How far back "recent daily usage" reaches, in days. */
export const RUNWAY_RECENT_DAYS = 14;
/** The projection's horizon, in days. */
export const RUNWAY_HORIZON_DAYS = 7;
/** A limit window less than this far in is too young for a stable pace. */
export const PACE_MIN_ELAPSED = 0.15;

export interface RunwayForecast {
  /** Active days the medians came from. */
  days: number;
  /** Days of the range that saw no usage; they stay out of the cohort instead of being averaged in as zeros. */
  quietDays: number;
  /** Calendar days from the cohort's first to its last active day. */
  spanDays: number;
  /** The cohort's median tokens a day, so one heavy day cannot own the projection. */
  tokensPerDay: number;
  callsPerDay: number;
  /** The cohort's median cost a day, or null while any active day has unpriced calls. */
  costPerDay: number | null;
  horizonDays: number;
  projectedTokens: number;
  projectedCalls: number;
  projectedCost: number | null;
  /** The one line the Usage panel shows. */
  text: string;
}

const median = (xs: number[]): number => {
  if (xs.length === 0) return 0;
  const s = [...xs].sort((a, b) => a - b);
  const mid = Math.floor(s.length / 2);
  return s.length % 2 === 1 ? s[mid]! : (s[mid - 1]! + s[mid]!) / 2;
};

/** Noon UTC of a "YYYY-MM-DD" day, so a day maps to one instant whatever the local zone. */
const utcDay = (day: string): number => Date.parse(`${day}T12:00:00Z`);

/**
 * The next week at recent daily usage, or null when the report cannot support one: fewer than
 * `RUNWAY_MIN_DAYS` active days, none of them recent, or nothing to project. Only active days
 * (tokens > 0) form the cohort, kept to the last `RUNWAY_RECENT_DAYS`; a zero day never drags
 * the medians down. The cost projection appears only when every cohort day is priced — calls
 * without a price would quietly understate it, so unpriced usage projects tokens alone. The
 * horizon is its own seven days, never the report's range.
 */
export function runway(byDay: UsageReport["byDay"], opts: { horizonDays?: number; now?: number } = {}): RunwayForecast | null {
  const horizonDays = opts.horizonDays ?? RUNWAY_HORIZON_DAYS;
  const now = opts.now ?? Date.now();
  const active = byDay
    .map((d) => ({ day: d.day, tokens: tokensOf(d.totals), cost: d.totals.cost, calls: d.totals.calls, priced: d.totals.calls > d.totals.unpriced }))
    .filter((d) => d.tokens > 0)
    .sort((a, b) => (a.day < b.day ? -1 : a.day > b.day ? 1 : 0));
  const recent = active.filter((d) => now - utcDay(d.day) <= RUNWAY_RECENT_DAYS * 86_400_000);
  if (recent.length < RUNWAY_MIN_DAYS) return null;
  const tokensPerDay = median(recent.map((d) => d.tokens));
  if (tokensPerDay <= 0) return null;
  const callsPerDay = median(recent.map((d) => d.calls));
  const costPerDay = recent.every((d) => d.priced) ? median(recent.map((d) => d.cost)) : null;
  const projectedTokens = Math.round(tokensPerDay * horizonDays);
  const projectedCalls = Math.round(callsPerDay * horizonDays);
  const projectedCost = costPerDay !== null ? costPerDay * horizonDays : null;
  const calls = `${projectedCalls.toLocaleString("en-US")} model ${projectedCalls === 1 ? "call" : "calls"}`;
  const money = projectedCost !== null ? ` (about ${dollars(projectedCost, true)})` : "";
  const text = `At recent daily usage, projected ~${shortTokens(projectedTokens)} tokens and ~${calls} next ${horizonDays} days${money}.`;
  return {
    days: recent.length,
    quietDays: byDay.filter((d) => tokensOf(d.totals) === 0).length,
    spanDays: Math.round((utcDay(recent[recent.length - 1]!.day) - utcDay(recent[0]!.day)) / 86_400_000),
    tokensPerDay,
    callsPerDay,
    costPerDay,
    horizonDays,
    projectedTokens,
    projectedCalls,
    projectedCost,
    text,
  };
}

const WINDOW_MS: Record<string, number> = { minute: 60_000, hour: 3_600_000, day: 86_400_000, week: 7 * 86_400_000 };

/** A limit window's length from its own label ("5 hours", "7 days"); null when the label names none. */
export function limitWindowMs(label: string): number | null {
  const m = /^(\d+)\s*(minute|hour|day|week)s?$/i.exec(label.trim());
  return m ? Number(m[1]) * WINDOW_MS[m[2]!.toLowerCase()]! : null;
}

export interface LimitPace {
  /** The share already elapsed, 0–1. */
  elapsedShare: number;
  /** Where the provider's own share projects at reset; can pass 1. */
  projectedShare: number;
  /** The window fills before it resets. */
  fillsFirst: boolean;
  /** "At this pace until reset, ~60% used." */
  text: string;
}

/**
 * A limit window's pace, from the window's own measured share and reset time and nothing else:
 * the provider's `used` over the share of its window that has elapsed (the length read from its
 * own label). No session tokens enter here — they are not a quota conversion. Null while any
 * input is missing, the window has already reset, or it is too young for a stable pace.
 */
export function limitPace(w: LimitWindow, now = Date.now()): LimitPace | null {
  const ms = limitWindowMs(w.label);
  if (ms === null || w.used === null || w.resetsAt === null) return null;
  if (w.resetsAt <= now) return null;
  const start = w.resetsAt - ms;
  if (start >= now) return null;
  const elapsedShare = (now - start) / ms;
  if (elapsedShare < PACE_MIN_ELAPSED) return null;
  const projectedShare = w.used / elapsedShare;
  const fillsFirst = projectedShare >= 1;
  const text = fillsFirst ? "At this pace until reset, the limit is reached first" : `At this pace until reset, ~${Math.round(projectedShare * 100)}% used`;
  return { elapsedShare, projectedShare, fillsFirst, text };
}

/** The reset as a clock time: "6:42 PM today", "Wed 9:00 AM", "Dec 2, 9:00 AM". */
export function resetExact(at: number, now = Date.now()): string {
  const time = new Date(at).toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
  const a = new Date(at);
  const b = new Date(now);
  const sameDay = a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
  if (sameDay) return `${time} today`;
  if (at - now < 6 * 86_400_000) return `${a.toLocaleDateString("en-US", { weekday: "short" })} ${time}`;
  return `${a.toLocaleDateString("en-US", { month: "short", day: "numeric" })}, ${time}`;
}

export interface LimitDetailWindow {
  label: string;
  used: number | null;
  level: "ok" | "warn" | "full";
  /** The exact reset as a clock time, or null when the window gives none. */
  reset: string | null;
  pace: LimitPace | null;
}

export interface LimitDetailAccount {
  id: string;
  name: string;
  limited: boolean;
  windows: LimitDetailWindow[];
}

/**
 * A limits panel's rows again, each with its exact reset and — only where the window's own
 * measured share and reset make a pace — its "at this pace" line. Every figure comes from the
 * window itself; no window borrows another harness's session days, which are not a quota.
 */
export function limitsDetail(l: UsageLimits, now = Date.now()): LimitDetailAccount[] {
  return l.accounts.map((a) => ({
    id: a.id,
    name: accountName(a),
    limited: a.limited,
    windows: a.windows.map((w) => ({
      label: w.label,
      used: w.used,
      level: level(w.used, a.limited),
      reset: w.resetsAt !== null ? resetExact(w.resetsAt, now) : null,
      pace: limitPace(w, now),
    })),
  }));
}
