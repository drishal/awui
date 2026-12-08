import { addQuestion, dropHint, hasOtherFiles, insertReference, matchProjectFile, otherFiles, uploadProblem, MAX_UPLOAD_BYTES } from "../../../src/web/file-drop.js";
import type { Fn, GoldenModule } from "./types.js";
const files = ["README.md", "src/web/find.ts", "src/server/find.ts", "docs/notes.json", "notes.json.bak", "src/find.tsx", "λ/😀.ts", "a//same.ts"];
const cases: Array<[string, unknown[]]> = [
  ...["README.md", "notes.json", "find.ts", "notes", "find", "src", "Readme.md", "a.txt", "same.ts", "😀.ts", ""].map((name): [string, unknown[]] => ["matchProjectFile", [name, files]]),
  ...[{ name: "a.txt", size: 0 }, { name: "big.bin", size: MAX_UPLOAD_BYTES + 1 }, { name: "big2.bin", size: MAX_UPLOAD_BYTES + 800_000 }, { name: "ok.bin", size: MAX_UPLOAD_BYTES }, { name: "notes.json", size: 12 }, { name: "tiny.bin", size: 1 }].map((file): [string, unknown[]] => ["uploadProblem", [file]]),
  ...[[], ["notes.json"], ["a.txt", "b.txt"], ["a", "b", "c"]].map((names): [string, unknown[]] => ["addQuestion", [names]]),
];
const itemSets = [[], [{ kind: "file", type: "image/png" }], [{ kind: "file", type: "image/png" }, { kind: "file", type: "application/json" }], [{ kind: "file", type: "" }], [{ kind: "string", type: "text/plain" }], [{ kind: "file", type: "IMAGE/PNG" }], [{ kind: "file", type: "image/" }]];
for (const items of itemSets) { cases.push(["dropHint", [items]], ["hasOtherFiles", [items]], ["otherFiles", [items]]); }
cases.push(["otherFiles", [null]], ["hasOtherFiles", [[]]]);
for (const [text, from, to, ref] of [
  ["", 0, 0, "@a.ts"], ["see", 3, 3, "@a.ts"], ["see this", 3, 3, "@a.ts"], ["see  now", 4, 4, "@a.ts"], ["fix THIS now", 4, 8, "@a.ts"],
  ["see ", 4, 4, "@a.ts"], ["see\n", 4, 4, "@a.ts"], ["before after", 7, 7, "@a.ts"], ["see", 0, 3, "@a.ts"], ["😀abc", 2, 4, "@a.ts"],
  ["a😀 after", 3, 3, "@λ/😀.ts"], ["see\tnow", 3, 3, "@a.ts"], ["see\nnow", 4, 4, "@a.ts"], ["abc", 100, 100, "@a.ts"],
] as Array<[string, number, number, string]>) cases.push(["insertReference", [text, from, to, ref]]);
export const golden: GoldenModule = { name: "file-drop", fns: { matchProjectFile, uploadProblem, addQuestion, dropHint, hasOtherFiles, otherFiles, insertReference } as unknown as Record<string, Fn>, cases };
