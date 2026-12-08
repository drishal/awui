import { normalizeImageTags, refsAfterTextEdit, removeImageRefAt } from "../../../src/web/image-tags.js";
import type { ImageRefRange } from "../../../src/web/draft-chips.js";
import type { Fn, GoldenModule } from "./types.js";
const r = (id: number, start: number, length: number): ImageRefRange => ({ id, start, length });
const cases: Array<[string, unknown[]]> = [
  ["normalizeImageTags", ["[Image #7] and [Image #9]", [r(2, 0, 10), r(8, 15, 10)]]],
  ["normalizeImageTags", ["[Image #7]", []]], ["normalizeImageTags", ["[Image #7] [Image #8]", [r(0, 0, 10), r(2, 11, 10)]]],
  ["normalizeImageTags", ["[Image #7] then [Image #10]", [r(1, 0, 10), r(2, 15, 11)]]],
  ["normalizeImageTags", ["[Image #99] [Image #1]", [r(1, 11, 10), r(2, 0, 10)]]],
  ["normalizeImageTags", ["[Image #1]x [Image #2]", [r(1, 0, 10), r(2, 11, 10)]]],
  ["normalizeImageTags", ["typed [Image #1]", [r(1, 0, 10), r(2, 6, 10)]]],
  ["normalizeImageTags", ["[Image #1]", [r(1, 0, 11), r(-1, 0, 10), r(3, 100, 10)]]],
  ["removeImageRefAt", ["a [Image #1] [Image #2]", [r(1, 2, 10), r(2, 17, 10)], 2]],
  ["removeImageRefAt", ["a [Image #1] [Image #2]", [r(1, 2, 10), r(2, 17, 10)], 17]],
  ["removeImageRefAt", ["a [Image #1]b", [r(1, 2, 10)], 2]],
  ["removeImageRefAt", ["a[Image #1] b", [r(1, 1, 10)], 1]],
  ["removeImageRefAt", ["[Image #1]", [r(1, 0, 10)], 0]],
  ["removeImageRefAtError", ["nothing", [r(1, 2, 10)], 0]],
  ["refsAfterTextEdit", [[r(1, 7, 10), r(2, 22, 10)], "before [Image #1] and [Image #2]", "before x [Image #1] and [Image #2]"]],
  ["refsAfterTextEdit", [[r(1, 7, 10)], "before [Image #1]", "befo [Image #1]"]],
  ["refsAfterTextEdit", [[r(1, 0, 10)], "[Image #1]", "[Image #1"]],
  ["refsAfterTextEdit", [[r(1, 0, 10)], "[Image #1]", "x[Image #1]"]],
  ["refsAfterTextEdit", [[r(1, 0, 10)], "[Image #1]", "same"]],
  ["refsAfterTextEdit", [[r(1, 3, 10)], "😀[Image #1]", "😀 [Image #1]"]],
  ["refsAfterTextEdit", [[r(1, 3, 10)], "😀[Image #1]", "😀x[Image #1]"]],
  ["refsAfterTextEdit", [[r(1, 0, 10)], "[Image #1]", "[Image #2]"]],
];
export const golden: GoldenModule = { name: "image-tags", fns: {
  normalizeImageTags, refsAfterTextEdit, removeImageRefAt,
  removeImageRefAtError: (text: string, refs: ImageRefRange[], start: number) => { try { return removeImageRefAt(text, refs, start); } catch { return { error: "Unknown image-token range" }; } },
 } as unknown as Record<string, Fn>, cases };
