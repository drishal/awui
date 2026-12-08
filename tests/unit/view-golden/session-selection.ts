import { ranged, retained, toggled } from "../../../src/web/session-selection.js";
import type { Fn, GoldenModule } from "./types.js";

export const golden: GoldenModule = {
  name: "session-selection",
  fns: {
    toggled: (selection: string[], id: string) => [...toggled(new Set(selection), id)],
    ranged: (ordered: string[], anchor: string | null, id: string) => [...ranged(ordered, anchor, id)],
    retained: (selection: string[], ordered: string[]) => [...retained(new Set(selection), ordered)],
  } as unknown as Record<string, Fn>,
  cases: [
    ["toggled", [["a", "c"], "b"]],
    ["toggled", [["a", "c"], "a"]],
    ["toggled", [["b", "a"], "b"]],
    ["toggled", [[], "a"]],
    ["toggled", [["c", "a", "b"], "a"]],
    ["toggled", [["c", "a", "b"], "missing"]],
    ["ranged", [["a", "b", "c", "d"], "a", "c"]],
    ["ranged", [["a", "b", "c", "d"], "d", "b"]],
    ["ranged", [["a", "b", "c", "d"], "b", "b"]],
    ["ranged", [["a", "b"], null, "b"]],
    ["ranged", [["a", "b"], "gone", "b"]],
    ["ranged", [["a"], "a", "gone"]],
    ["ranged", [["a", "b"], "b", "a"]],
    ["ranged", [[], null, "gone"]],
    ["ranged", [["b", "a"], "a", "b"]],
    ["retained", [["a", "b", "c"], ["b", "c", "d"]]],
    ["retained", [["a"], []]],
    ["retained", [["c", "a", "b"], ["b", "a", "d"]]],
    ["retained", [[], ["a"]]],
    ["retained", [["a", "b"], ["a", "b"]]],
  ],
};
