import { projectMonogram, projectSlots } from "../../../src/web/project-badge.js";
import { wellFormed, type Fn, type GoldenModule } from "./types.js";

const names = ["alpha", "beta", "gamma", "webui", "dotfiles", "awui", "drishal-notes", "  _wild-project", "42-answers", "émile", "   ", "", "42", "zz", "a", "b", "c", "d", "e", "f", "g", "h", "澱"];
const sets = [
  ["awui", "dotfiles", "drishal-notes"],
  ["drishal-notes", "awui", "dotfiles"],
  ["a", "b", "c", "d", "e"],
  ["same", "same", "same"],
  [],
  ["alpha", "awui", "b", "beta", "c", "dotfiles", "drishal-notes"],
];

export const golden: GoldenModule = {
  name: "project-badge",
  fns: { projectMonogram: projectMonogram, projectSlots: ((names: readonly string[]) => [...projectSlots(names)]) as unknown as Fn } as unknown as Record<string, Fn>,
  cases: [
    ...names.map((name): [string, unknown[]] => ["projectMonogram", [wellFormed(name)]]),
    ...sets.map((set): [string, unknown[]] => ["projectSlots", [set.map((n) => wellFormed(n))]]),
  ],
};
