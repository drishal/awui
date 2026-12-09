import { parseUnified } from "../../../src/shared/unified-diff.js";
import type { Fn, GoldenModule } from "./types.js";

const texts = [
  "", "not a diff\n", " context only\n", "@@ -1 +1 @@\n-a\n+b\n",
  "--- a/f\n+++ b/f\n@@ -3,3 +3,4 @@ fn main\n keep\n-old\n+new\n+more\n tail\n",
  "diff --git a/f b/f\nindex abc..def 100644\nnew file mode 100644\ndeleted file mode 100644\n--- a/f\n+++ b/f\n@@ -0,0 +1 @@\n+new\n\\ No newline at end of file\n",
  "*** Update File: src/a.ts\n@@ custom hunk\n-old\n+new\n",
  "*** Add File: 日本.ts\n*** Delete File: x.ts\n+x\n",
  "@@ -1 +1 @@\n-a\n+b\n@@ -10,2 +20,3 @@ next hunk\n keep\n-old\n+new\n",
  "@@ -1,0 +1,2 @@\n+zero old\n+two\n@@ -5 +5,0 @@\n-gone\n",
  "@@ -01,00 +02,03 @@  \n-a\n+b\n",
  "@@ -x +y @@ invalid\n+x\n@@ strange\n-y\n+z\n",
  "GIT binary patch\nliteral 2\n+Zm9v\n-YmFy\nliteral 0\n@@ -1 +1 @@\n-a\n+b\n",
  `@@ -1 +1 @@\n-a\n+${"x".repeat(400)}\n`,
  `@@ -1 +1 @@\n-a\n+${"😀".repeat(201)}\n`,
  "@@ -1 +1 @@\n-a\n+日 本 😀\n",
  "@@ -1 +1 @@\n-a\n+b\nliteral 1\nTWFu\n",
  "@@ -1 +1 @@\n-a\n+b\n",
  `@@ -1,0 +1,802 @@\n${Array.from({ length: 802 }, (_, i) => `+line ${i}`).join("\n")}\n`,
  `@@ -1,0 +1,105 @@\n${Array.from({ length: 105 }, (_, i) => `+${"x".repeat(401)}`).join("\n")}\n`,
];
export const golden: GoldenModule = {
  name: "unified-diff",
  fns: { parseUnified } as unknown as Record<string, Fn>,
  cases: texts.map((text): [string, unknown[]] => ["parseUnified", [text]]),
};
