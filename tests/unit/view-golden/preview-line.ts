import type { SessionPreview } from "../../../src/shared/protocol.js";
import { previewLine } from "../../../src/web/preview-line.js";
import type { Fn, GoldenModule } from "./types.js";

const preview = (over: Partial<SessionPreview>): SessionPreview => ({ prompt: null, answer: null, turns: 1, model: null, files: [], ...over });
const inputs = [
  null,
  preview({ prompt: "fix it", answer: "Done." }), preview({ prompt: "fix it" }), preview({}), preview({ prompt: "" }),
  preview({ answer: "## Result\n**Fixed** the `parser`\n- one\n- two" }),
  preview({ answer: "word ".repeat(100) }),
  preview({ answer: "a\n\n\n b \n c" }),
  preview({ answer: "**only bold**" }),
  preview({ prompt: "fallback", answer: "" }),
  preview({ answer: "é".repeat(220) }),
  preview({ answer: "😀".repeat(220) }),
  preview({ answer: "x".repeat(219) }),
  preview({ answer: "x".repeat(220) }),
  preview({ answer: "x".repeat(221) }),
  preview({ answer: "x".repeat(217) + "   more" }),
  preview({ answer: "before [link](https://example.com) after" }),
  preview({ answer: "<<<AWUI_BOARD_CONTROL>{\"go\":\"hidden\"} AWUI_BOARD_CONTROL>>> visible" }),
  preview({ answer: " x  \t y  " }),
];
export const golden: GoldenModule = { name: "preview-line", fns: { previewLine } as unknown as Record<string, Fn>, cases: inputs.map((input) => ["previewLine", [input]]) };
