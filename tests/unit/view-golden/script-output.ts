import { scriptOutputParts } from "../../../src/web/script-output.js";
import type { Fn, GoldenModule } from "./types.js";

const inputs = [
  '<console_output>\nhi\n</console_output>\n==> text 1/2 <==\n{"a":1}\n==> text 2/2 <==\ndone',
  "just a value",
  "Script error:\nError: boom\n\nTool calls made before the failure (they are not undone): find (error)",
  "<console_output>\nline 1\nline 2",
  "==> text 1/2 <==\nfirst\n==> text 2/2 <==\nsecond",
  "==> image 1/1 <==\n[image]",
  "prefix\n==> text 1/3 <==\nfirst\n\n==> text 2/3 <==\n\n==> text 3/3 <==\nthird\n",
  "before\n<console_output>\none\n</console_output>\nmiddle\n<console_output>two\n</console_output>\nafter\n",
  "<console_output>\n\nhi\n\n</console_output>\nvalue\n",
  " \tScript error: \n\n Error: no\nTool calls made before the failure: read\nnext",
  "\tScript error:\n",
  "\tScript error: \t\n",
  " Script error:Error: no newline",
  " Script error:Error: no newline\n\nTool calls made before the failure extra",
  "Script error:\nfind failed\nmore\nlines",
  "<console_output></console_output>value",
  "<console_output>\nfirst\n</console_output>\n<console_output>\nsecond",
  "leading <console_output>cut",
  "==> text 1/2 <==",
  "==> text 1/2 <==\n\n",
  " not a marker ==> text 1/2 <==",
  "==> text one/2 <==\nvalue",
  "==> text 1/2<==\nvalue",
  "==>  1/2 <==\nvalue",
  "==> text 1 / 2 <==\nvalue",
  "",
  "\n\n",
];
export const golden: GoldenModule = { name: "script-output", fns: { scriptOutputParts } as unknown as Record<string, Fn>, cases: inputs.map((input) => ["scriptOutputParts", [input]]) };
