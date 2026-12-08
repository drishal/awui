import { dismissToast, holdToasts, layoutToasts, nextDeadline, pushToast, releaseToasts, stackInset, stackOffset, sweepToasts, type Toast } from "../../../src/web/toast-stack.js";
import type { Fn, GoldenModule } from "./types.js";

// Generated stacks use the module's actual id counter; the fixture is evaluated deterministically once.
let nextId = 8;
const pushWithCounter = (stack: Toast[], input: Parameters<typeof pushToast>[1], now: number, held = false, counter = nextId) => {
  // Record the next id, not the call count: a merge allocates no id and retains the old one.
  while (nextId < counter) { pushToast([], { key: "advance", text: "advance", ms: 1 }, 0); nextId++; }
  const out = pushToast(stack, input, now, held);
  nextId = counter + (out[0]?.id === `toast-${counter}` ? 1 : 0);
  return { stack: out, counter };
};
let s: Toast[] = [];
const add = (key: string, now = 0, ms = 1000, held = false, extra: Partial<Parameters<typeof pushToast>[1]> = {}) => { s = pushToast(s, { key, text: key, ms, ...extra }, now, held); return s; };
for (const key of ["a", "b", "c", "d", "e"]) s = add(key);
const five = s;
s = [];
s = add("chat:1");
s = pushToast(s, { key: "chat:2", text: "Second", ms: 1000 }, 10);
const repeat = pushToast(s, { key: "chat:1", text: "Finished again", sessionId: "session-1", action: { label: "Undo", run: () => undefined }, kind: "ok", ms: 1000 }, 500);
const sinkingSource = [five[2]!, five[1]!, five[0]!];
const sinking = dismissToast(sinkingSource, sinkingSource[1]!.id, 100);
const held = holdToasts(sinking, 150);
const cases: Array<[string, unknown[]]> = [
  ["pushToast", [[], { key: "a", text: "First", ms: 1000 }, 0, false, 8]],
  ["pushToast", [[], { key: "a", text: "First", sessionId: "c", action: { label: "Undo" }, kind: "ok", ms: 1000 }, 0, false, 9]],
  ["pushToast", [[], { key: "a", text: "First", sessionId: "", kind: null, ms: 1000 }, 0, false, 10]],
  ["pushToast", [[], { key: "a", text: "First", kind: "warn", ms: 1000 }, 0, false, 11]],
  ["pushToast", [[], { key: "a", text: "First", kind: "danger", ms: 1000 }, 0, false, 12]],
  ["pushToast", [[], { key: "a", text: "First", kind: "undo", ms: 1000 }, 0, false, 13]],
  ["pushToast", [s, { key: "chat:1", text: "Finished again", sessionId: "session-1", action: { label: "Undo" }, kind: "ok", ms: 1000 }, 500, false, 20]],
  ["pushToast", [five, { key: "new", text: "Held", ms: 1000 }, 500, true, 101]],
  ["pushToast", [sinking, { key: "b", text: "Again", ms: 1000 }, 200, false, 102]],
  ["dismissToast", [sinkingSource, "toast-4", 100]],
  ["dismissToast", [[], "none", 100]],
  ["dismissToast", [five, "not-here", 100]],
  ["dismissToast", [five, "toast-1", 100]],
  ["holdToasts", [five, 400]],
  ["holdToasts", [sinking, 150]],
  ["holdToasts", [repeat, 900]],
  ["releaseToasts", [holdToasts(five, 400), 5000]],
  ["releaseToasts", [held, 5000]],
  ...[0, 5599, 5600, 99_999].map((now): [string, unknown[]] => ["sweepToasts", [releaseToasts(holdToasts(five, 400), 5000), now]]),
  ["sweepToasts", [sinking, 279]],
  ["sweepToasts", [sinking, 280]],
  ["sweepToasts", [[], 0]],
  ["nextDeadline", [[]]], ["nextDeadline", [five]], ["nextDeadline", [holdToasts(five, 400)]], ["nextDeadline", [releaseToasts(holdToasts(five, 400), 5000)]],
  ...[[], five, sinking, [sinking[0]!, { ...sinking[0]!, leaving: { slot: 3 } }], repeat].map((stack): [string, unknown[]] => ["layoutToasts", [stack]]),
  ...[[844, 594, 0], [844, 594, 14], [844, 830, 0], [0, 0, 0], [100, 100, 50]].map((args): [string, unknown[]] => ["stackOffset", args]),
  ...[0, 40, 272, -40].map((width): [string, unknown[]] => ["stackInset", [width]]),
];
// `run` intentionally drops from JSON; its `action.label` is the pure, portable part.
export const golden: GoldenModule = { name: "toast-stack", fns: { pushToast: pushWithCounter, dismissToast, holdToasts, releaseToasts, sweepToasts, nextDeadline, layoutToasts, stackOffset, stackInset } as unknown as Record<string, Fn>, cases };
