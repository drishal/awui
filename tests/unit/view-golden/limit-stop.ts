import { limitResetAt, limitStop, resetFromText } from "../../../src/shared/limit-stop.js";
import type { ChatItem, UsageLimits } from "../../../src/shared/protocol.js";
import type { GoldenModule } from "./types.js";

const now = Date.UTC(2026, 8, 13, 14, 0);
const user = (id: string): ChatItem => ({ kind: "user", id, text: "go" });
const reply = (id: string, text: string, extra: Partial<ChatItem> = {}): ChatItem => ({ kind: "assistant", id, text, thinking: "", streaming: false, ...extra } as ChatItem);
const notice = (id: string, text: string, level: "info" | "warning" | "error"): ChatItem => ({ kind: "notice", id, text, level });
const limits: UsageLimits = { accounts: [
  { id: "claude", source: "Claude Code", provider: "anthropic", limited: true, at: now, windows: [{ label: "hour", used: 1, resetsAt: now + 3_600_000 }, { label: "week", used: 0.99, resetsAt: now + 72 * 3_600_000 }, { label: "old", used: 1, resetsAt: now - 1 }, { label: "unknown", used: null, resetsAt: now + 99 * 3_600_000 }] },
  { id: "omp", source: "omp", provider: "openai", limited: false, at: now, windows: [{ label: "half", used: 0.5, resetsAt: now + 999 * 3_600_000 }, { label: "full", used: 1, resetsAt: now + 5 * 3_600_000 }, { label: "unknown", used: null, resetsAt: now + 100 * 3_600_000 }] },
], errors: [] };
const failing = [user("u"), reply("a", "", { error: "Rate limit exceeded (429)" })];
const cases: Array<[string, unknown[]]> = [
  ...[
    "Claude AI usage limit reached|1791900000", "You've hit your limit · resets 5pm", "resets 9:30 am", "resets at 17:30", "reset 12am", "reset 12pm", "reset 23:59", "reset 24:00", "resets soon", "resets 7", "resets 9:60 pm", "rate-limit", "ratelimit", "out of credits|1791900000123", "resource exhausted|1791900000", "resets 5pm twice resets 6pm", "resets at 9:05 A.M.", "reset 0:00", "|1791900000x", "|123456789", "resets 5pm",
  ].map((text): [string, unknown[]] => ["resetFromText", [text, now, 0, 0]]),
  ["limitResetAt", [limits, now, null]], ["limitResetAt", [limits, now, "omp"]], ["limitResetAt", [limits, now, "missing"]], ["limitResetAt", [null, now, null]], ["limitResetAt", [limits, now + 73 * 3_600_000, "Claude Code"]],
  ["limitStop", [failing, "idle", limits, "Claude Code", now, 0, 0]],
  ["limitStop", [failing, "error", limits, "Claude Code", now, 0, 0]],
  ["limitStop", [failing, "running", limits, "Claude Code", now, 0, 0]],
  ["limitStop", [[...failing, user("next"), reply("next-a", "ok")], "idle", limits, "Claude Code", now, 0, 0]],
  ["limitStop", [[user("u"), reply("a", "Fine.")], "idle", limits, "Claude Code", now, 0, 0]],
  ["limitStop", [[user("u"), notice("n", "too many requests", "error")], "idle", limits, "Claude Code", now, 0, 0]],
  ["limitStop", [[user("u"), notice("n", "too many requests", "info")], "idle", limits, "Claude Code", now, 0, 0]],
  ["limitStop", [[user("u"), reply("a", "usage limit reached · resets 5pm")], "idle", limits, "Claude Code", now, 0, 0]],
  ["limitStop", [[reply("a", "", { error: "usage limit reached" })], "idle", limits, "Claude Code", now, 0, 0]],
  ["limitStop", [[user("u"), reply("short", "usage limit reached"), reply("long", "x".repeat(400) + " usage limit reached")], "idle", limits, "Claude Code", now, 0, 0]],
];
// The source module uses the machine's clock; pass its equivalent offsets explicitly at the Rust boundary.
const withOffset = (offset: number, call: () => unknown) => {
  const zone = offset === 0 ? "UTC" : offset === 7_200_000 ? "Etc/GMT-2" : offset === -14_400_000 ? "Etc/GMT+4" : "UTC";
  if (zone === "UTC" && offset !== 0) throw new Error("Unsupported test offset");
  const previous = process.env.TZ;
  process.env.TZ = zone;
  try { return call(); } finally { process.env.TZ = previous; }
};
export const golden: GoldenModule = { name: "limit-stop", fns: { resetFromText: (text: string, timestamp: number, sameDayOffset: number, _nextDayOffset: number) => withOffset(sameDayOffset, () => resetFromText(text, timestamp)), limitResetAt: (value: UsageLimits | null, timestamp: number, source: string | null) => limitResetAt(value, timestamp, source ?? undefined), limitStop: (items: ChatItem[], status: Parameters<typeof limitStop>[1], value: UsageLimits | null, source: string, timestamp: number, sameDayOffset: number, _nextDayOffset: number) => withOffset(sameDayOffset, () => limitStop(items, status, value, source, timestamp)) }, cases };
