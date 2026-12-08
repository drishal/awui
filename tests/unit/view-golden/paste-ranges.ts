import { addRange, isLongPaste, pasteLabel, pasteLines, shiftRanges, shiftRangesDiff, usableRanges, type PasteRange } from "../../../src/web/paste-ranges.js";
import type { Fn, GoldenModule } from "./types.js";
import { wellFormed } from "./types.js";

const rows = (n: number) => Array.from({ length: n }, (_, i) => `row ${i + 1}`).join("\n");
const r = (id: number, start: number, length: number): PasteRange => ({ id, start, length });
const texts = ["", "one", "one\n", "one\n\n", rows(9), `${rows(9)}\n`, rows(10), rows(200), rows(1200), "x".repeat(999), "x".repeat(1000), "x".repeat(1049), "x".repeat(1050), "x".repeat(1099), "x".repeat(1100), "x".repeat(1200), "😀".repeat(499), "😀".repeat(500), "é\nλ"];
const mixed = [r(2, 5, 10), r(1, 0, 4), r(3, 2, 3), r(4, 6, 0), r(5, 10, 1), r(6, 4, 2)];
const paste = rows(12);
const before = `see ${paste} now`;
const ranges = [r(1, 0, 10), r(2, 20, 10), r(3, 30, 2)];
const cases: Array<[string, unknown[]]> = [
  ...texts.map((text): [string, unknown[]] => ["pasteLines", [wellFormed(text)]]),
  ...texts.map((text): [string, unknown[]] => ["isLongPaste", [wellFormed(text)]]),
  ...texts.map((text): [string, unknown[]] => ["pasteLabel", [wellFormed(text)]]),
  ["usableRanges", ["0123456789", mixed]], ["usableRanges", ["", mixed]], ["usableRanges", ["a😀b", [r(7, 2, 2), r(8, 4, 1)]]],
  ["addRange", [[r(2, 20, 3), r(1, 10, 4)], r(4, 10, 1)]], ["addRange", [[], r(1, 0, 4)]],
  ...[[0, 0, 4], [1, 1, 3], [5, 6, 0], [10, 10, 1], [12, 12, 4], [20, 20, 1], [25, 26, 0], [0, 100, 3]].map((edit): [string, unknown[]] => ["shiftRanges", [ranges, ...edit]]),
];
for (const after of [`ok ${before}`, `${before}!`, before.replace("row 5", "row X"), "see now", "", before, before.replace("now", "later"), before.slice(2), `😀${before}`]) {
  cases.push(["shiftRangesDiff", [[r(1, 4, paste.length)], before, after]]);
}
for (const [oldText, newText] of [["x".repeat(20), "x".repeat(21)], ["a😀bc", "a😀xc"], ["a😀bc", "a😀c"], ["same", "same"], ["", "abc"], ["abc", ""]]) {
  cases.push(["shiftRangesDiff", [[r(1, 1, 1)], oldText, newText]]);
}
export const golden: GoldenModule = { name: "paste-ranges", fns: { pasteLines, isLongPaste, pasteLabel, usableRanges, addRange, shiftRanges, shiftRangesDiff } as unknown as Record<string, Fn>, cases };
