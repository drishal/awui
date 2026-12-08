import { chipLabel, draftPieces, imageRef, linesLabel, withoutPiece, type DraftPiece, type ImageRefRange } from "../../../src/web/draft-chips.js";
import type { Fn, GoldenModule } from "./types.js";
const texts = [
  "", "plain text", "In @src/web/find.ts at @src/web/find.ts:44-58 and @a.ts:3, not @someone or me@x.org.",
  "@src/f.ts at @src/f.ts:44–58 and @src/g.ts:3", "(@src/a.ts), @src/b.ts! @src/c.ts.", "@a.ts:3 @a.ts:3-3 @a.ts:3-5",
  "@someone @x @a @a. @a.ts, @a/b:c @a/b.ts:x", "me@x.org. @x.org", "@src/a.ts", "@λ/😀.ts",
  "the comment says\n\n> a fold opens\n> when a match lands\n\n— make it do that", "> hi\n\n", "> hi\n",
  ">a\n> b\n>  c", "before\n> quote\nafter", "a\n\n\n> q\n\n\nnext", "> q\n\n>", "text > not quote\n@a.ts",
  "see @src/a.ts more", "see @src/a.ts ", "Look at [Image #1] here, and [Image #2]", "look\n> @a.ts\n",
];
const imageText = "Look at [Image #1] here, and [Image #2]";
const images: ImageRefRange[] = [{ id: 7, start: 8, length: 10 }, { id: 11, start: 29, length: 10 }];
const long = Array.from({ length: 12 }, (_, i) => `row ${i + 1}`).join("\n");
const pasteText = `look at\n${long}\nand then @src/a.ts now`;
const examples: Array<[string, number | undefined, Array<{ id: number; start: number; length: number }>, ImageRefRange[]]> = [
  ...texts.map(text => [text, undefined, [], []] as [string, undefined, [], []]),
  ["see @src/a.ts", 13, [], []], ["see @src/a.ts", 12, [], []], ["see @src/a.ts ", 14, [], []], ["see @src/a.ts more", 13, [], []], ["@a.ts and @b.ts", 0, [], []],
  [imageText, undefined, [], images], [imageText, undefined, [], [images[0]!]], [imageText, undefined, [], [{ id: 1, start: 0, length: 10 }]],
  [pasteText, undefined, [{ id: 7, start: 8, length: long.length }], []], [pasteText, 20, [{ id: 7, start: 8, length: long.length }], []],
  [pasteText, undefined, [{ id: 1, start: 0, length: 5 }, { id: 7, start: 8, length: long.length }], []],
  [`before ${long} after [Image #1]`, undefined, [{ id: 7, start: 7, length: long.length }], [{ id: 2, start: 7 + long.length + 7, length: 10 }]],
];
const flatPieces: DraftPiece[] = [{ kind: "text", start: 0, raw: "text" }, { kind: "file", start: 5, raw: "@a.ts", path: "a.ts" }, { kind: "file", start: 11, raw: "@a.ts:2-5", path: "a.ts", line: 2, end: 5 },
  { kind: "file", start: 22, raw: "@a.ts:2", path: "a.ts", line: 2, end: 2 }, { kind: "quote", start: 30, raw: "> q", text: "q" }, { kind: "paste", start: 34, raw: long, id: 2 }, { kind: "image", start: 100, raw: "[Image #2]", imageId: 4, index: 2 }];
const longQuote = Array.from({ length: 80 }, (_, i) => String.fromCharCode(97 + i % 26)).join("");
const labels: Array<[DraftPiece, DraftPiece[]]> = flatPieces.map((piece, i) => [piece, flatPieces.slice(0, i)]);
labels.push([{ kind: "quote", start: 0, raw: `> ${longQuote}`, text: longQuote }, []], [{ kind: "quote", start: 0, raw: "> a\n>b", text: " a\nb" }, []], [{ kind: "quote", start: 0, raw: "> 😀", text: "😀".repeat(40) }, []]);
const removals: Array<[string, DraftPiece]> = [
  ["fix @src/a.ts now", { kind: "file", start: 4, raw: "@src/a.ts", path: "src/a.ts" }],
  ["says\n\n> q\n\n— go", { kind: "quote", start: 4, raw: "\n\n> q\n\n", text: "q" }],
  ["a [Image #1] b", { kind: "image", start: 2, raw: "[Image #1]", imageId: 1, index: 1 }],
  ["abx", { kind: "text", start: 1, raw: "wrong" }], ["ab", { kind: "paste", start: 4, raw: "x", id: 1 }],
];
const cases: Array<[string, unknown[]]> = [
  ...[0, 1, 10, 100].map((n): [string, unknown[]] => ["imageRef", [n]]),
  ...[{}, { line: 2 }, { line: 2, end: 5 }, { end: 5 }].map((p): [string, unknown[]] => ["linesLabel", [p]]),
  ...examples.map(([text, typing, pastes, refs]): [string, unknown[]] => ["draftPieces", [text, typing, pastes, refs]]),
  ...examples.map(([text, typing, pastes, refs]): [string, unknown[]] => {
    const all = draftPieces(text, typing, pastes, refs);
    return ["labels", [all.map((piece, i) => [piece, all.slice(0, i)])]];
  }),
  ...labels.map(args => ["chipLabel", args] as [string, unknown[]]),
  ...removals.map(args => ["withoutPiece", args] as [string, unknown[]]),
];
export const golden: GoldenModule = { name: "draft-chips", fns: { imageRef, linesLabel, draftPieces, chipLabel, withoutPiece, labels: (entries: Array<[DraftPiece, DraftPiece[]]>) => entries.map(([piece, before]) => chipLabel(piece, before)) } as unknown as Record<string, Fn>, cases };
