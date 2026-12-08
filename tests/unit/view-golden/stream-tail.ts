import * as streamTail from "../../../src/web/stream-tail.js";
import type { Fn, GoldenModule } from "./types.js";

const texts = [
  "a **b", "**bold", "x *", "*",
  "a **b**", "a *b*", "a `code`", "a ~~struck~~", "a _ital_", "a __bold__", "a ``fenced``",
  "x `", "x ``", "x **", "x ~~", "x _", "x __", "x ***",
  "plain words, no markers.", "", "about ~5%", "2 * 3 = 6",
  "```js\nconst glob = \"**/*.ts\";\nconst t = 1;\n", "```\n**\n```\nafter", "He wrote `**` there", "`a` and **b",
  "a **b*", "a *b",
  "***", "____", "````", "~", "~~", "```", "~~~~", "text ****", "text ``*", "text *`",
  "**bold**", "**bold***", "****", "*****", "***text", "***text*", "***text**", "***text***",
  "text `open", "text `open**", "`**", "`open\nnext**", "`open\nnext", "before `a` middle **b",
  "```js\n**", "```js\n**```", "```js\n**```\nafter **b", "```js\n``` **b",
  "😀 **bold", "漢 **", "😀 *", "漢 ~~", "😀 `code", "漢 `code`", "😀 *b*", "漢 _ital_",
  "before **first** and **second", "before **first** and **second**", "**a*b", "*a**b",
  "\n**", "a\n~", "a\n```", "x ***", "x ___", "x ```", "x ~~~",
];

export const golden: GoldenModule = {
  name: "stream-tail",
  fns: streamTail as unknown as Record<string, Fn>,
  cases: texts.map((text): [string, unknown[]] => ["streamTail", [text]]),
};
