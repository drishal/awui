import { evalOutput } from "../../../src/shared/eval-output.js";
import type { ScriptView } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const show = [
  "Selected 2653 change line(s).", "HEAD c664efd2ea on master · scope: Main (still running: Main)", "Selected:",
  "  ✓ AGENTS.md  +23 −2  [unrecorded]", "  ✓ config/a file.css  +38  [Main]", "  ◐ Cargo.lock  +15 −32 of +51 −36; left out: unrecorded, Main  [Main]", "  · old.rs  −10", "  · x.bin  whole binary, non-UTF-8, or large file", "  … 12 more",
  "AGENTS.md  +3 −1 of +3 −1 selected", "@@ -38,0 +39,1 @@  hunk 1", "  1a ✓ unrecorded", "    +workarounds.toml   ← register", "@@ -153,1 +154,2 @@  hunk 2", "  2a ✓ Main", "    -- **a** list item", "    +- **b** list item", "  2b ? unrecorded", "    +", "Done.",
].join("\n");
const view: ScriptView = { text: "{'sha': 'c9a8', 'paths': ['a']}", json: '{\n  "sha": "c9a8",\n  "paths": [\n    "a"\n  ]\n}' };
const cases: Array<[string, ScriptView[], boolean]> = [
  [show, [], false],
  ["Cargo.lock  +15 −32 of +51 −36 selected\n@@ -529,0 +530,1 @@  hunk 1\n  1a · unrecorded\n    + \"futures-util\",\n\nnext", [], false],
  ["a.rs  nothing of +1 −2 selected\n@@ -5,2 +5,1 @@  hunk 1\n  1a · Main\n    -x\n    -y\n    +z", [], false],
  ["a.rs   of +1 selected\n@@ -0,0 +1,1 @@  hunk 1\n  1a · Main\n    +z", [], false],
  // A heading with no hunk under it, a hunk with no heading, and a hunk with nothing in it stay text.
  ["a.rs  +1 of +1 selected\nand then words", [], false], ["@@ -1,1 +1,1 @@  hunk 1\n  1a ✓ Main\n    +x", [], false], ["a.rs  +1 of +1 selected\n@@ -1,0 +1,1 @@  hunk 1\nwords", [], false],
  ["a.rs  +1 of +1 selected\n@@ -1,0 +1,1 @@  hunk 1\n    +before its unit", [], false],
  ["  ✓ checked  everything\n  · bullet point\n  ✓ a.ts  +1x", [], false], ["  ✓ a.ts  +1 −2", [], false], ["  ✓ a.ts  +1 −2  [pre-existing]\ntext\n  · b.ts  −3", [], false],
  [`[master c9a8] subject\n1 path(s): a\n\n${view.text}`, [view], false], [`${view.text}\n${view.text}\ntail`, [view, view], false], ["cut away", [view], false], [`one\n${view.text}\ntwo`, [{ text: "missing", json: "{}" }, view], false],
  ["", [], false], ["\n\n", [], false], ["plain\n\n  indented", [], false], ["TypeError: only printed", [], false],
  ["awui\nToolError: Tab \"app\" is busy\n    at run (x.js:1:1)\n\nCommand exited with code 1", [], true],
  ["row 1\nTraceback (most recent call last):\n  File \"<cell>\", line 1\nValueError: no\n\nCommand exited with code 1\n", [], true],
  ["ValueError: at once", [], true], ["KeyboardInterrupt\n", [], true], ["timed out after 30 s", [], true], ["", [], true], ["\n\nCommand exited with code 137", [], true],
  ["Errors: none\nmy.pkg.CustomError: x", [], true], [`${view.text}\nError: after a value`, [view], true], ["😀 café\nError: é", [], true],
];
export const golden: GoldenModule = { name: "eval-output", fns: { evalOutput } as unknown as Record<string, Fn>, cases: cases.map((args) => ["evalOutput", args]) };
