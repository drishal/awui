import { clampToolDrag, HEADER_DEFAULT, moveShown, readHeaderOrder, sameOrder, toolShift, toolSlot } from "../../../src/web/header-order.js";
import type { GoldenModule } from "./types.js";

const cases: Array<[string, unknown[]]> = [];
for (const raw of [null, { menu: 1 }, 0, "menu", [], ["menu", "commands", "split", "context", "github", "terminal", "document"], ["menu", "bogus", 7, "menu", "document"], ["commands", "context", "document", "terminal", "github", "menu"], ["menu"], ["commands"], ["terminal", "context"], ["bogus", 7, null]]) cases.push(["readHeaderOrder", [raw]]);
const all = [...HEADER_DEFAULT];
for (const [shown, from, to] of [[all, 6, 0], [all, 0, 2], [all, 2, 2], [all, 9, 0], [all, 5, 40], [all, 0, -2], [all, 2, -1], [all, 2, 8], [all, 0, 1], [[...HEADER_DEFAULT].slice(3), 3, 2], [[...HEADER_DEFAULT].slice(3), 0, 3], [[...HEADER_DEFAULT].slice(1), 0, 2], [[], 0, 2], [all, 0, 0]] as const) cases.push(["moveShown", [all, shown, from, to]]);
for (const [a, b] of [[all, all], [all, [...all].reverse()], [[], []], [all, all.slice(1)]]) cases.push(["sameOrder", [a, b]]);
const rects = [0, 36, 72, 108].map((left) => ({ left, width: 32 }));
for (const [from, dx] of [[0, 0], [0, 21], [0, 40], [0, 80], [0, 108], [3, -40], [3, -108], [0, -40], [3, 108], [9, 0], [-1, 0]]) cases.push(["toolSlot", [rects, from, dx]]);
for (const [from, dx] of [[0, -50], [0, 500], [2, -500], [3, 500], [9, 0]]) cases.push(["clampToolDrag", [rects, from, dx]]);
cases.push(["clampToolDrag", [[], 0, 100]], ["toolSlot", [[], 0, 100]]);
for (const [from, to] of [[0, 2], [3, 1], [1, 1], [2, 0], [0, 3], [9, 0]]) for (const i of [0, 1, 2, 3]) cases.push(["toolShift", [rects, i, from, to]]);
for (const value of [[rects, 1, 0, 1], [[{ left: 0, width: 10 }], 0, 1, 0], [[{ left: 0, width: 10 }], 0, 0, 0]]) cases.push(["toolShift", value]);

export const golden: GoldenModule = { name: "header-order", fns: { readHeaderOrder, moveShown, sameOrder, toolSlot, clampToolDrag, toolShift }, cases };
