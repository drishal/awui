import { DraftHistory } from "../../../src/web/draft-history.js";
import type { PasteRange } from "../../../src/web/paste-ranges.js";
import type { Fn, GoldenModule } from "./types.js";
import { wellFormed } from "./types.js";
const snap = (value: string, pastes?: PasteRange[]) => ({ value, selection: [value.length, value.length] as [number, number], ...(pastes ? { pastes } : {}) });
const type = (h: DraftHistory, from: string, text: string, t0: number): [string, number] => {
  let value = from, now = t0;
  for (let i = 0; i < text.length; i++) { h.record(snap(value), value + text[i]!, now); value += text[i]!; now += 50; }
  return [value, now];
};
const burst = new DraftHistory(); const [typed] = type(burst, "", "hello", 0);
const undone = burst.undo(snap(typed)); const redone = burst.redo(snap(""));
const pauses = new DraftHistory(); const [ab, at] = type(pauses, "", "ab", 0); const [abcd] = type(pauses, ab, "cd", at + 5000);
const words = new DraftHistory(); const [spaced] = type(words, "", "ab cd", 0);
const edits = new DraftHistory(); edits.record(snap("a"), "a\n", 0, "edit"); edits.record(snap("a\n"), "a\nb", 10);
const editBack = edits.undo(snap("a\nb"));
const pasted = new DraftHistory(); const range = { id: 1, start: 2, length: 5 };
pasted.record(snap("x ", []), "x paste", 0, "edit"); const pasteBack = pasted.undo(snap("x paste", [range]));
const erasing = new DraftHistory(); erasing.record(snap("abc"), "ac", 0); erasing.record(snap("ac"), "a", 50);
const emoji = new DraftHistory(); emoji.record(snap("a"), "a😀", 0); emoji.record(snap("a😀"), "a😀b", 50);
const bounded = new DraftHistory(); for (let i = 0; i < 250; i++) bounded.record(snap(`v${i}`), `v${i + 1}`, 0, "edit");
const boundedBack: unknown[] = []; let now = "v250"; for (let i = 0; i < 195; i++) { const s = bounded.undo(snap(now)); if (!s) break; now = s.value; boundedBack.push(s); }
const cases: Array<[string, unknown[]]> = [
  ["undoRedoBurst", [typed]], ["undoBoundary", [spaced]], ["undoPause", [abcd]],
  ["undoEdits", []], ["undoPaste", []], ["redoPaste", []], ["undoErase", []], ["undoEmoji", []],
  ["undoNoHistory", ["a"]], ["emptyRecord", []], ["boundedPrefix", []],
  ["classify", ["a😀", "a😀b"]],
  ...([["abc", "a"], ["same", "same"], ["a😀", "a😀b"], ["a", "a b"], ["abcdef", "abef"], ["a", "ab"], ["abc", "abcx"], ["😀", "😀😀"]] as Array<[string, string]>).map(([before, after]): [string, unknown[]] => ["sequence", [before, after]]),
];
export const golden: GoldenModule = { name: "draft-history", fns: {
  undoRedoBurst: () => ({ undone, redone }), undoBoundary: () => words.undo(snap(spaced)), undoPause: () => pauses.undo(snap(abcd)),
  undoEdits: () => editBack, undoPaste: () => pasteBack, redoPaste: () => pasted.redo(snap("x ", [])),
  undoErase: () => erasing.undo(snap("a")), undoEmoji: () => emoji.undo(snap("a😀b")),
  undoNoHistory: (text: string) => new DraftHistory().undo(snap(text)), emptyRecord: () => { const h = new DraftHistory(); h.record(snap("same"), "same", 0); return h.undo(snap("same")); },
  boundedPrefix: () => ({ count: boundedBack.length, first: boundedBack[0], last: boundedBack.at(-1) }),
  classify: (before: string, after: string) => { const h = new DraftHistory(); h.record(snap(wellFormed(before)), wellFormed(after), 0); return h.undo(snap(wellFormed(after))); },
  sequence: (before: string, after: string) => { const h = new DraftHistory(); h.record(snap(wellFormed(before)), wellFormed(after), 0); return h.undo(snap(wellFormed(after))); },
 } as unknown as Record<string, Fn>, cases };
