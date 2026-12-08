import * as tokenEstimate from "../../../src/web/token-estimate.js";
import type { ContextUsage } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const ctx = (tokens: number | null, window = 100_000, percent: number | null = tokens === null ? null : (tokens / window) * 100): ContextUsage => ({ tokens, window, percent });

export const golden: GoldenModule = {
  name: "token-estimate",
  fns: tokenEstimate as unknown as Record<string, Fn>,
  cases: [
    ...[
      "",
      "abcd",
      "abcde",
      "word ".repeat(400),
      "a".repeat(400),
      "{};()".repeat(80),
      "é".repeat(400),
      "日本語のテキスト",
      "한국어",
      "hello there",
      "a".repeat(796),
      "a".repeat(800),
      "x".repeat(4_000_000),
      "😀",
      " mixed {} text\nwith\ttabs and 123 ",
    ].map((text): [string, unknown[]] => ["estimateTokens", [text]]),
    ...[
      ["abcd", 0],
      ["abcd", 2],
      ["", 1],
      ["", 0],
    ].map(([text, images]): [string, unknown[]] => ["draftTokens", [text, images]]),
    ...[0, 7, 99, 100, 101, 204, 999, 1000, 1234, 9_999, 10_000, 12_345, 999_999, 1_000_000, 1_250_000, 10_000_000, 12_500_000].map((n): [string, unknown[]] => ["formatDraftTokens", [n]]),
    ...[
      ["", 0, ctx(1000)],
      ["hello there", 0, ctx(1000)],
      ["a".repeat(796), 0, null],
      ["a".repeat(800), 0, null],
      ["", 1, null],
      ["word ".repeat(400), 0, ctx(17_000)],
      ["word ".repeat(400), 0, ctx(null, 10_000, 40)],
      ["word ".repeat(400), 0, null],
      ["word ".repeat(400), 0, ctx(null)],
      ["word ".repeat(400), 0, ctx(5, 0, 0)],
      ["word ".repeat(400), 0, ctx(89_000)],
      ["word ".repeat(400), 0, ctx(95_000)],
      ["", 1, ctx(8000, 10_000)],
      ["word ".repeat(1000), 0, ctx(17_000, 100_000)],
    ].map(([text, images, context]): [string, unknown[]] => ["draftSize", [text, images, context]]),
    ...[
      [{ tokens: 500, label: "~500 tokens", from: 17, to: 17.5, near: false }],
      [{ tokens: 500, label: "~500 tokens", from: null, to: null, near: false }],
      [{ tokens: 500, label: "~500 tokens", from: null, to: null, near: false }],
      [{ tokens: 500, label: "~500 tokens", from: 0.004, to: 0.504, near: false }],
      [{ tokens: 500, label: "~500 tokens", from: 1, to: 1.5, near: false }],
      [{ tokens: 500, label: "~500 tokens", from: 0.5, to: 0.9, near: false }],
    ].map(([size]): [string, unknown[]] => ["draftRow", [size]]),
    ...[
      [{ tokens: 500, label: "~500 tokens", from: null, to: null, near: true }, true],
      [{ tokens: 500, label: "~500 tokens", from: null, to: null, near: true }, false],
      [{ tokens: 500, label: "~500 tokens", from: null, to: null, near: false }, true],
    ].map(([size, canCompact]): [string, unknown[]] => ["draftWarning", [size, canCompact]]),
  ],
};
