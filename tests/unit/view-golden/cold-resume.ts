import type { ChatItem, SessionUsage } from "../../../src/shared/protocol.js";
import { COLD_RESUME_FALLBACK_MS, COLD_RESUME_MIN_TOKENS, coldResumeHint, coldResumeText, lastActivity, span } from "../../../src/web/cold-resume.js";
import type { Fn, GoldenModule } from "./types.js";

const now = 1_700_000_000_000;
const usage = (extra: Partial<SessionUsage>): SessionUsage => ({ turns: 4, steps: 9, input: 100, cachedInput: 900_000, cacheWrite: 0, output: 200, cost: null, llmMs: null, ttftMs: null, tokensPerSecond: null, ...extra });
const base = { supportsCompact: true, contextTokens: 250_000, usage: usage({ promptCacheTtlMs: 300_000, promptCacheExpiresAt: now - 20 * 60_000 }), now };
const inputs = [
  base,
  { ...base, usage: usage({ promptCacheTtlMs: 3_600_000, promptCacheExpiresAt: now + 60_000 }) },
  { ...base, contextTokens: COLD_RESUME_MIN_TOKENS },
  { ...base, contextTokens: COLD_RESUME_MIN_TOKENS - 1 },
  { ...base, contextTokens: null }, { ...base, supportsCompact: false }, { ...base, off: true },
  { ...base, usage: null, lastActivityAt: now - COLD_RESUME_FALLBACK_MS - 5 * 60_000 },
  { ...base, usage: null, lastActivityAt: now - COLD_RESUME_FALLBACK_MS },
  { ...base, usage: null, lastActivityAt: now - 30 * 60_000 }, { ...base, usage: null, lastActivityAt: null },
  { ...base, usage: usage({ promptCacheTtlMs: 300_000 }), lastActivityAt: now - 10 * 60_000 },
  { ...base, usage: usage({}), lastActivityAt: now - 10 * 60_000 },
  { ...base, usage: usage({ promptCacheExpiresAt: 0 }), lastActivityAt: now },
  { ...base, usage: null, lastActivityAt: 0 },
  { ...base, contextTokens: 1_234_567 },
];
const cases: Array<[string, unknown[]]> = inputs.map((input): [string, unknown[]] => ["coldResumeHint", [input]]);
for (const hint of [{ agoMs: 20 * 60_000, tokens: 250_000 }, { agoMs: 0, tokens: 0 }, { agoMs: -1, tokens: 1_234_567 }, { agoMs: 90 * 60_000, tokens: 100 }, { agoMs: 50 * 3_600_000, tokens: 1_000_000 }]) cases.push(["coldResumeText", [hint]]);
for (const ms of [0, -1, 30_000, 60_000, 90_000, 20 * 60_000, 59.5 * 60_000, 3 * 3_600_000 + 12 * 60_000, 50 * 3_600_000, 24 * 3_600_000]) cases.push(["span", [ms]]);
const items: ChatItem[][] = [
  [],
  [{ kind: "user", id: "u1", text: "hi", at: 1000 }, { kind: "assistant", id: "a", text: "ok", thinking: "", streaming: false, at: 2000, endedAt: 2500 }],
  [{ kind: "user", id: "u1", text: "hi", at: 1000 }, { kind: "assistant", id: "a", text: "ok", thinking: "", streaming: false, at: 2000 }, { kind: "user", id: "u2", text: "hi", at: 3000 }],
  [{ kind: "assistant", id: "a", text: "ok", thinking: "", streaming: false, at: 2000 }, { kind: "notice", id: "n", level: "info", text: "x" }],
  [{ kind: "user", id: "u", text: "hi" }, { kind: "assistant", id: "a", text: "ok", thinking: "", streaming: false }],
  [{ kind: "notice", id: "n", level: "info", text: "x", at: 123 }],
  [{ kind: "user", id: "u", text: "hi", at: 100 }, { kind: "request", id: "r", request: { id: "r", kind: "confirm", title: "go", createdAt: 0 }, at: 200 }],
];
for (const list of items) cases.push(["lastActivity", [list]]);
export const golden: GoldenModule = { name: "cold-resume", fns: { coldResumeHint, coldResumeText, lastActivity, span } as unknown as Record<string, Fn>, cases };
