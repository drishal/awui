import { TERMINAL_WRITE_MAX } from "../../../src/shared/terminal-limits.js";
import type { Fn, GoldenModule } from "./types.js";

export const golden: GoldenModule = {
  name: "terminal-limits",
  fns: { terminalWriteMax: () => TERMINAL_WRITE_MAX } as unknown as Record<string, Fn>,
  cases: [["terminalWriteMax", []]],
};
