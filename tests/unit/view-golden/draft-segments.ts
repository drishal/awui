import { fileReference, quoteBlock, serializeDraft, type DraftSegment } from "../../../src/web/draft-segments.js";
import type { Fn, GoldenModule } from "./types.js";
const texts = ["", "one", "one\ntwo", "one\n\ntwo", "\n", " leading\ntrailing ", "  \n\t\nλ\n😀", "\u00a0\n\ufeffx"];
const drafts: DraftSegment[][] = [
  [], [{ kind: "text", text: "plain words\nand a line" }], [{ kind: "text", text: "look at" }, { kind: "file", path: "a.ts" }],
  [{ kind: "file", path: "a.ts" }, { kind: "file", path: "b.ts" }], [{ kind: "text", text: "see " }, { kind: "file", path: "a.ts", line: 3 }],
  [{ kind: "text", text: "see\u00a0" }, { kind: "file", path: "λ/😀.ts", line: 0 }], [{ kind: "file", path: "a.ts", line: 0 }, { kind: "text", text: "now" }],
  [{ kind: "quote", text: "hi" }], [{ kind: "text", text: "reply:" }, { kind: "quote", text: "hi" }],
  [{ kind: "text", text: "a\n\n" }, { kind: "quote", text: "b" }], [{ kind: "text", text: "a\n" }, { kind: "quote", text: "b" }],
  [{ kind: "text", text: "a" }, { kind: "quote", text: "b" }, { kind: "quote", text: "c" }],
  [{ kind: "quote", text: "one\n\ntwo" }, { kind: "file", path: "a.ts" }, { kind: "text", text: " after" }],
  [{ kind: "text", text: "" }, { kind: "file", path: "a.ts" }, { kind: "text", text: "" }],
  [{ kind: "file", path: " spaced/name.ts" }, { kind: "file", path: "x.ts", line: 999999 }],
];
const cases: Array<[string, unknown[]]> = [
  ...["src/app.ts", "λ/😀.ts", "", "a b.ts"].flatMap((path): Array<[string, unknown[]]> => [["fileReference", [path]], ["fileReference", [path, 0]], ["fileReference", [path, 12]]]),
  ...texts.map((text): [string, unknown[]] => ["quoteBlock", [text]]),
  ...drafts.map((segments): [string, unknown[]] => ["serializeDraft", [segments]]),
];
export const golden: GoldenModule = { name: "draft-segments", fns: { fileReference, quoteBlock, serializeDraft } as unknown as Record<string, Fn>, cases };
