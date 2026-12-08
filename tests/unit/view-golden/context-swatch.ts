import { contextSwatch } from "../../../src/web/context-swatch.js";
import type { Fn, GoldenModule } from "./types.js";

const ids = ["messages", "tools", "skills", "system", "system-prompt", "system-tools", "system-context", "instruction-files", "harness-kind", "other", ""];
const indexes = [0, 1, 2, 3, 4, 5, 7, 8, -1, 2.4];

export const golden: GoldenModule = {
  name: "context-swatch",
  fns: { contextSwatch: contextSwatch } as unknown as Record<string, Fn>,
  cases: ids.flatMap((id) => indexes.map((i): [string, unknown[]] => ["contextSwatch", [{ id }, i]])),
};
