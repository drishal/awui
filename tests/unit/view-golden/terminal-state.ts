import { initialTerminalState, reduceTerminal, terminalAnnouncement, terminalStatusLabel } from "../../../src/web/terminal-state.js";
import type { Fn, GoldenModule } from "./types.js";

const initial = initialTerminalState();
const fold = (events: unknown[]): unknown => events.reduce((state, event) => reduceTerminal(state as never, event as never), initial);
const foldFrom = (from: unknown, events: unknown[]): unknown => events.reduce((state, event) => reduceTerminal(state as never, event as never), from);

const live = fold([{ type: "created", id: "t1" }, { type: "output" }]);
const exited = fold([{ type: "exit", code: 3 }]);
const killed = fold([{ type: "exit", code: 1, signal: 9 }]);
const closing = fold([{ type: "created", id: "t1" }, { type: "closing" }]);
const closingExited = fold([{ type: "created", id: "t1" }, { type: "closing" }, { type: "exit", code: 0 }]);
const failed = fold([{ type: "fail", error: "no shell" }]);
const states = [initial, live, exited, killed, closing, closingExited, failed];

export const golden: GoldenModule = {
  name: "terminal-state",
  fns: {
    initialTerminalState: initialTerminalState,
    reduceTerminal: (state: never, event: never) => reduceTerminal(state, event),
    terminalStatusLabel: terminalStatusLabel,
    terminalAnnouncement: terminalAnnouncement,
    fold: fold,
    foldFrom: foldFrom,
  } as unknown as Record<string, Fn>,
  cases: [
    ["fold", [[]]],
    ["fold", [[{ type: "created", id: "t1" }]]],
    ["fold", [[{ type: "created", id: "t1" }, { type: "output" }]]],
    ["fold", [[{ type: "output" }]]],
    ["fold", [[{ type: "created", id: "t1" }, { type: "output" }, { type: "output" }]]],
    ["fold", [[{ type: "fail", error: "gone" }, { type: "output" }]]],
    ["fold", [[{ type: "created", id: "t1" }, { type: "closing" }, { type: "output" }]]],
    ["fold", [[{ type: "created", id: "t1" }, { type: "exit", code: 0 }]]],
    ["fold", [[{ type: "exit", code: 1, signal: 9 }]]],
    ["fold", [[{ type: "created", id: "t1" }, { type: "closing" }, { type: "exit", code: 0 }]]],
    ["fold", [[{ type: "fail", error: "Cannot reach the server" }]]],
    ["fold", [[{ type: "created", id: "t1" }, { type: "closing" }]]],
    ...states.map((state): [string, unknown[]] => ["terminalStatusLabel", [state]]),
    ...states.map((state): [string, unknown[]] => ["terminalAnnouncement", [state]]),
    ["foldFrom", [exited, [{ type: "output" }]]],
    ["foldFrom", [live, [{ type: "exit", code: 0 }]]],
    ["foldFrom", [closing, [{ type: "exit", code: 2 }]]],
    ["foldFrom", [failed, [{ type: "closing" }]]],
  ],
};
