import { describe, expect, it } from "vitest";
import { asQuote, quoteParts, replyQuote } from "../../src/web/draft-bus.js";

describe("quotes", () => {
  it("quotes every line of a passage", () => {
    expect(asQuote("  first line\n\nsecond line \n")).toBe("> first line\n>\n> second line");
  });
  it("quotes the start of a reply up to a whole word", () => {
    expect(replyQuote(" short\nanswer ")).toBe("> short\n> answer\n\n");
    expect(replyQuote("word ".repeat(100))).toBe(`> ${Array(56).fill("word").join(" ")}…\n\n`);
    expect(replyQuote("é".repeat(300))).toBe(`> ${"é".repeat(280)}…\n\n`);
  });
  it("splits a prompt into its quotes and its own words", () => {
    expect(quoteParts("> the answer said\n> this\n\nWhy that?")).toEqual([
      { quote: true, text: "the answer said\nthis" },
      { quote: false, text: "Why that?" },
    ]);
    expect(quoteParts("no quote > here")).toEqual([{ quote: false, text: "no quote > here" }]);
  });
});
