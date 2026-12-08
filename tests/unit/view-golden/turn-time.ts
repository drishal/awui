import type { ChatItem } from "../../../src/shared/protocol.js";
import { buildTurns } from "../../../src/web/turns.js";
import * as turnTime from "../../../src/web/turn-time.js";
import type { GoldenModule } from "./types.js";

const utc = (text: string) => Date.parse(`${text}Z`);
const NOW = utc("2026-10-27T16:00:00");
const cases: Array<[string, unknown[]]> = [];
for (const [at, now, locale] of [
  [utc("2026-10-27T15:41:00"), NOW, "en-US"],
  [utc("2026-10-27T00:05:00"), NOW, "en-US"],
  [utc("2026-10-27T15:41:00"), NOW, "de-DE"],
  [utc("2026-10-26T15:41:00"), NOW, "en-US"],
  [utc("2026-10-21T09:03:00"), NOW, "en-US"],
  [utc("2026-10-20T15:41:00"), NOW, "en-US"],
  [utc("2026-10-12T15:41:00"), NOW, "en-US"],
  [utc("2025-10-12T15:41:00"), NOW, "en-US"],
  [utc("2026-10-26T23:59:00"), utc("2026-10-27T00:01:00"), "en-US"],
  [utc("2026-10-28T09:00:00"), NOW, "en-US"],
  [utc("2026-03-08T01:30:00"), utc("2026-03-08T23:30:00"), "en-US"],
  [utc("2026-07-01T09:03:00"), NOW, "en-US"],
  [utc("2026-10-27T15:41:00"), NOW, "de-DE"],
  [utc("2025-01-01T00:00:00"), NOW, "en-US"],
] as const) {
  cases.push(["formatWhen", [at, now, "en-US", 0, 0, locale]]);
  cases.push(["formatFullWhen", [at, locale, 0, true]]);
}
for (const ms of [0, 400, 1200, 1250, 4000, 10_000, 24_000, 125_000, -5]) cases.push(["formatSpan", [ms]]);

const user = (at?: number): ChatItem => ({ kind: "user", id: "u", text: "go", ...(at === undefined ? {} : { at }) });
const assistant = (id: string, text: string, at?: number, endedAt?: number, thinking = ""): ChatItem => ({ kind: "assistant", id, text, thinking, streaming: false, ...(at === undefined ? {} : { at }), ...(endedAt === undefined ? {} : { endedAt }) });
const turn = (...items: ChatItem[]) => buildTurns(items, "idle")[0]!;
const terms = [
  turn(user(1000), assistant("a", "done", 2200, 25_000)),
  turn(user(1000), assistant("t", "", 1500, undefined, "hmm"), assistant("a", "done", 9000, 12_000)),
  turn(user(), assistant("a", "done")),
  turn(user(1000), assistant("a", "done")),
  turn(user(), assistant("a", "done", 3000, 8000)),
  turn(user(5000), assistant("a", "done", 4000, 9000)),
  turn(user(1000), assistant("a", "done", 1000, 1000)),
  turn(user(1000), assistant("a", "done", 1800, 2200)),
];
for (const value of terms) {
  for (const tokens of [undefined, { outputTokens: 1250, generationMs: 24_000 }, { outputTokens: 0, generationMs: 24_000 }, { outputTokens: 100, generationMs: 0 }]) {
    cases.push(["turnTiming", [...(tokens === undefined ? [value] : [value, tokens])]]);
  }
}
for (const timing of [
  {}, { durationMs: 24_000, firstTokenMs: 1200 }, { durationMs: 24_000, tokensPerSecond: 1250 / 24, firstTokenMs: 1200 },
  { tokensPerSecond: 52.5 }, { firstTokenMs: 50 }, { durationMs: 0 }, { tokensPerSecond: 0 },
]) cases.push(["timingLabel", [timing]]);

// UTC offset in milliseconds replaces Date's zone; optional seconds replaces the host's default Intl locale detail.
const fns = {
  ...turnTime,
  formatWhen: (at: number, now: number, _zone: string, atOffset: number, nowOffset: number, locale = "en-US") => {
    const clock = new Intl.DateTimeFormat(locale, { hour: "numeric", minute: "2-digit", timeZone: "UTC" }).format(at)
      .replace(/[  ]/g, " ").replace(/\b(AM|PM)\b/, match => match.toLowerCase());
    const dateAt = new Date(at + atOffset);
    const dateNow = new Date(now + nowOffset);
    const dayMs = 86_400_000;
    const days = Math.round((Date.UTC(dateNow.getUTCFullYear(), dateNow.getUTCMonth(), dateNow.getUTCDate()) - Date.UTC(dateAt.getUTCFullYear(), dateAt.getUTCMonth(), dateAt.getUTCDate())) / dayMs);
    if (days === 0) return clock;
    if (days > 0 && days < 7) return `${new Intl.DateTimeFormat(locale, { weekday: "short", timeZone: "UTC" }).format(at)} ${clock}`;
    const sameYear = dateAt.getUTCFullYear() === dateNow.getUTCFullYear();
    const date = new Intl.DateTimeFormat(locale, { month: "short", day: "numeric", ...(sameYear ? {} : { year: "numeric" }), timeZone: "UTC" }).format(at);
    return `${date}, ${clock}`;
  },
  formatFullWhen: (at: number, locale: string, _zone: string, withSeconds: boolean) => new Date(at).toLocaleString(locale, {
    timeZone: "UTC", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "2-digit", ...(withSeconds ? { second: "2-digit" } : {}),
  }),
};
export const golden: GoldenModule = { name: "turn-time", fns: fns as unknown as Record<string, (...args: never[]) => unknown>, cases };
