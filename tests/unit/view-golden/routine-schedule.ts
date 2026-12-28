import { cadenceLabel, cadenceProblem, cronProblem, MAX_CRON_CHARS, nextRunAt, zoneProblem, type RoutineCadence } from "../../../src/shared/routine-schedule.js";
import type { GoldenModule } from "./types.js";

const now = Date.UTC(2026, 8, 13, 14, 0);
const at = (day: number, hour: number, minute = 0) => Date.UTC(2026, 8, day, hour, minute);
const daily = (hour = 9, minute = 0): RoutineCadence => ({ kind: "daily", hour, minute });
const inputs: Array<[RoutineCadence, number, string]> = [
  [{ kind: "hourly", minute: 30 }, at(9, 10, 45), ""], [{ kind: "hourly", minute: 30 }, at(9, 10, 30), ""],
  [daily(), at(9, 8), ""], [daily(), at(9, 9), ""], [{ kind: "weekdays", hour: 9, minute: 0 }, at(10, 10), ""],
  [{ kind: "weekly", weekday: 1, hour: 9, minute: 0 }, at(12, 8), ""], [{ kind: "weekly", weekday: 1, hour: 9, minute: 0 }, at(12, 9, 30), ""],
  [{ kind: "weekly", weekday: 7, hour: 9, minute: 0 }, at(12, 9, 30), ""],
  [{ kind: "cron", expr: "0 9 * * *" }, at(9, 8, 7), ""], [{ kind: "cron", expr: "*/15 * * * *" }, at(9, 8, 7), ""],
  [{ kind: "cron", expr: "30 8 * * 1-5" }, at(10, 9), ""], [{ kind: "cron", expr: "0 12 1 * 0" }, at(9, 8, 7), ""],
  [{ kind: "cron", expr: "0 0 29 2 *" }, Date.UTC(2025, 0, 1), ""], [{ kind: "cron", expr: "0 0 29 2 *" }, Date.UTC(2027, 0, 1), ""],
  [{ kind: "cron", expr: "0 9 30 2 *" }, at(9, 8), ""], [{ kind: "cron", expr: "0 9 * *" }, at(9, 8), ""],
  [daily(), Date.UTC(2026, 0, 15, 6), "Europe/Berlin"], [daily(), Date.UTC(2026, 6, 15, 5, 30), "Europe/Berlin"],
  [daily(), Date.UTC(2026, 2, 29, 0, 30), "Europe/Berlin"], [daily(), Date.UTC(2026, 9, 25, 0, 30), "Europe/Berlin"],
  [daily(), Date.UTC(2026, 2, 8, 6, 30), "America/New_York"], [daily(), Date.UTC(2026, 10, 1, 4, 30), "America/New_York"],
  [daily(), now, "Mars/Olympus"], [{ kind: "once", at: now + 1 }, now, ""], [{ kind: "once", at: now }, now, ""], [{ kind: "once", at: now - 1 }, now, "Mars/Olympus"],
];
const crons = ["", " ", "0 9 * * *", "*/15 * * * *", "0 9 * *", "0 9 * * 1-9", "0 9 30 2 *", "0 9 29 2 *", "a * * * *", "0 24 * * *", "*/0 * * * *", "*/x * * * *", "0 0 1-5/2,7 1 0,7", "0 0 * * */", "0 0 * * * ", "0 0 * * *".repeat(20)];
const labels: RoutineCadence[] = [{ kind: "hourly", minute: 5 }, daily(), { kind: "weekdays", hour: 8, minute: 30 }, { kind: "weekly", weekday: 1, hour: 9, minute: 0 }, { kind: "weekly", weekday: 7, hour: 9, minute: 0 }, { kind: "cron", expr: "0 2 * * *" }, { kind: "once", at: 0 }];
const cases: Array<[string, unknown[]]> = [
  ["constants", []],
  ...inputs.map(([cadence, timestamp, timezone]): [string, unknown[]] => ["nextRunAt", [cadence, timestamp, timezone]]),
  ...inputs.map(([cadence, timestamp, timezone]): [string, unknown[]] => ["cadenceProblem", [cadence, timestamp, timezone]]),
  ...crons.map((expr): [string, unknown[]] => ["cronProblem", [expr]]),
  ...["", "Europe/Berlin", "UTC", "Mars/Olympus", "x".repeat(65), "../UTC", "/UTC"].map((zone): [string, unknown[]] => ["zoneProblem", [zone]]),
  // The Rust port takes the localized date as input. Keep that input stable across hosts.
  ...labels.map((cadence): [string, unknown[]] => ["cadenceLabel", [cadence, cadence.kind === "once" ? new Date(cadence.at).toLocaleString("en-US", { timeZone: "Asia/Kolkata" }) : ""]]),
];
const withUtc = <T,>(call: () => T): T => { const previous = process.env.TZ; process.env.TZ = "UTC"; try { return call(); } finally { process.env.TZ = previous; } };
export const golden: GoldenModule = { name: "routine-schedule", fns: { constants: () => ({ MAX_CRON_CHARS }), nextRunAt: (cadence: RoutineCadence, timestamp: number, timezone: string) => withUtc(() => nextRunAt(cadence, timestamp, timezone)), cadenceProblem: (cadence: RoutineCadence, timestamp: number, timezone: string) => withUtc(() => cadenceProblem(cadence, timestamp, timezone)), cronProblem, zoneProblem, cadenceLabel: (cadence: RoutineCadence, onceLabel: string) => cadence.kind === "once" ? `once at ${onceLabel}` : cadenceLabel(cadence) }, cases };
