import { attentionCount, titleWith } from "../../../src/web/attention.js";
import type { GoldenModule } from "./types.js";

const cases: Array<[string, unknown[]]> = [
  ...[
    [[], []], [["a"], []], [[], ["a"]], [["a", "b"], ["b", "c"]],
    [["a", "a"], ["a"]], [["", "a"], ["", "b"]], [["chat:1", "chat:2"], ["chat:2", "chat:3", "chat:1"]],
    [["😀", "a"], ["😀"]], [["A"], ["a"]], [["a b", "a\n"], ["a b", "a"]],
  ].map((args): [string, unknown[]] => ["attentionCount", args]),
  ...[
    [0, "awui"], [1, "awui"], [2, "Chat · awui"], [9, "Chat"], [99, "Chat"], [100, "Chat"], [150, "awui"],
    [1, ""], [1, "已読 😀"], [42, "  padded  "], [0, ""],
  ].map((args): [string, unknown[]] => ["titleWith", args]),
];

export const golden: GoldenModule = { name: "attention", fns: { attentionCount, titleWith }, cases };
