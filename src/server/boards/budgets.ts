// Bot, room, and daily spend caps as pure decisions: what a bot's work cost so far,
// whether a cap stops new work, and the words the refusal carries. No I/O and no
// clock of its own — aggregation lives in the manager and the orchestrator, which
// pass usage and counts in, so every decision here is unit-testable.
import type { BoardUsage, SessionUsage } from "../../shared/protocol.js";

/** What a bot's work added up to: priced dollars (null when nothing was priced) and runs. */
export interface BotSpend {
  cost: number | null;
  runs: number;
}

export function emptySpend(): BotSpend {
  return { cost: null, runs: 0 };
}

/** Fold one priced-or-not usage into the spend; runs are counted by the caller (one per run or task). */
export function foldUsage(spend: BotSpend, usage: BoardUsage | SessionUsage | null | undefined): void {
  if (!usage) return;
  const cost = usage.cost ?? null;
  if (cost === null) return;
  spend.cost = (spend.cost ?? 0) + cost;
}

/**
 * Add another spend into this one: runs add up, and dollars add up only when both sides priced
 * something (null is "nothing priced", never zero, so one unpriced half never invents a total).
 */
export function foldInto(spend: BotSpend, more: BotSpend): void {
  spend.runs += more.runs;
  if (more.cost !== null) spend.cost = (spend.cost ?? 0) + more.cost;
}

/** The caps one budget carries; null is no cap. */
export interface SpendCaps {
  maxCost: number | null;
  maxInvocations: number | null;
}

export type SpendVerdict = { ok: true } | { ok: false; reason: string };

/**
 * Whether new work may start under these caps: dollars stop priced work, invocations stop
 * the rest (a cap of zero stops everything). Unpriced spend never trips a dollar cap.
 */
export function checkSpend(spend: BotSpend, caps: SpendCaps): SpendVerdict {
  if (caps.maxInvocations !== null && spend.runs >= caps.maxInvocations) {
    return { ok: false, reason: `its ${spend.runs} recorded invocation${spend.runs === 1 ? "" : "s"} reached the cap of ${caps.maxInvocations}` };
  }
  if (caps.maxCost !== null && spend.cost !== null && spend.cost >= caps.maxCost) {
    return { ok: false, reason: `its ${dollars(spend.cost)} spend reached the cap of ${dollars(caps.maxCost)}` };
  }
  return { ok: true };
}

/** "3 runs · $0.04", or "cost unavailable" where nothing was priced. */
export function spendSummary(spend: BotSpend): string {
  const runs = `${spend.runs} run${spend.runs === 1 ? "" : "s"}`;
  return spend.cost === null ? `${runs} · cost unavailable` : `${runs} · ${dollars(spend.cost)}`;
}

/** The one Needs-you line a hit budget posts: what was spent, and the two options. */
export function raiseOrStop(name: string, spend: BotSpend, verdict: { ok: false; reason: string }): string {
  return `Budget hit: ${name} spent ${spendSummary(spend)} (${verdict.reason}). No new bot work starts. Raise budget or Stop.`;
}

/** UTC midnight, so a daily budget resets for everyone at once. */
export function startOfDayUtc(now: number): number {
  const day = new Date(now);
  day.setUTCHours(0, 0, 0, 0);
  return day.getTime();
}

/** Dollars as the room run lines word them (usage.ts): "$0.04", "<$0.01" for dust. */
function dollars(cost: number): string {
  if (cost > 0 && cost < 0.01) return "<$0.01";
  return `$${cost >= 1000 ? Math.round(cost).toLocaleString("en-US") : cost.toFixed(2)}`;
}
