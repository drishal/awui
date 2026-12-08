import { linkedPrompt, promptLink } from "../../../src/web/prompt-link.js";
import type { Fn, GoldenModule } from "./types.js";
import { wellFormed } from "./types.js";
const texts = ["", "fix the bug & add tests", "read me\u200b\u202eevil\u2066", "tag\u{e0041}\u{e0042}", "a\r\nb", "a\rb", "x".repeat(10000), "😀".repeat(5000), "é / ?&=#[]()", "\u200b\u202e\u2066\u2069\u200a\u2065\u206a\ufeff", "end\r", " end\r\nnext"];
const cases: Array<[string, unknown[]]> = [
  ...texts.map((text): [string, unknown[]] => ["linkedPrompt", [wellFormed(text)]]),
  ...texts.map((text): [string, unknown[]] => ["promptLink", ["https://awui.local/base?x=1", wellFormed(text)]]),
  ["promptLink", ["http://localhost:4783", "!*'(),/:?@&=+$#[]"]],
];
export const golden: GoldenModule = { name: "prompt-link", fns: { linkedPrompt, promptLink } as unknown as Record<string, Fn>, cases };
