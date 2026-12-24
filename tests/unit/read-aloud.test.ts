import { describe, expect, it } from "vitest";
import { speechChunks, speechText } from "../../src/web/read-aloud.js";

describe("speechText", () => {
  it("drops fenced code to the words code block and keeps the prose between fences", () => {
    expect(speechText("Before.\n\n```ts\nconst x = 1;\n```\n\nAfter.")).toBe("Before.\n\ncode block\n\nAfter.");
    expect(speechText("~~~\nraw\n~~~")).toBe("code block");
  });

  it("strips headings, emphasis, inline code, links, images and table pipes", () => {
    const text = speechText([
      "# Title",
      "",
      "Some **bold** and *italic* and _also_ and `inline` and ~~gone~~.",
      "",
      "See [the docs](https://example.com/a) and ![a diagram](pic.png).",
      "",
      "| Name | Value |",
      "| --- | :---: |",
      "| one | two |",
    ].join("\n"));
    expect(text).toContain("Title");
    expect(text).not.toContain("#");
    expect(text).toContain("Some bold and italic and also and inline and gone.");
    expect(text).toContain("See the docs and a diagram.");
    expect(text).not.toContain("https://example.com");
    expect(text).not.toContain("pic.png");
    expect(text).toContain("Name, Value");
    expect(text).toContain("one, two");
    expect(text).not.toContain("---");
    expect(text).not.toContain("|");
  });

  it("keeps list words without markers and leaves snake_case intact", () => {
    expect(speechText("- first\n- second\n1. third")).toBe("first\nsecond\nthird");
    expect(speechText("Call speak_model on voice.ts")).toBe("Call speak_model on voice.ts");
    expect(speechText("A 2 * 3 product")).toBe("A 2 * 3 product");
  });

  it("returns empty text for only a fence or whitespace", () => {
    expect(speechText("   \n\n")).toBe("");
    expect(speechText("```\n{}\n```")).toBe("code block");
  });
});

describe("speechChunks", () => {
  it("splits on paragraph and sentence ends without dropping words", () => {
    const text = "First sentence. Second sentence! Third one?\n\nAnother paragraph.";
    expect(speechChunks(text, 45)).toEqual(["First sentence. Second sentence! Third one?", "Another paragraph."]);
    expect(speechChunks("first\nsecond")).toEqual(["first\nsecond"]);
    const long = "One short sentence. Two short sentence. Three short sentence.";
    const chunks = speechChunks(long, 25);
    expect(chunks).toEqual(["One short sentence.", "Two short sentence.", "Three short sentence."]);
    expect(chunks.join(" ")).toBe(long);
  });

  it("splits a long run without sentence ends at word boundaries only", () => {
    const text = Array.from({ length: 12 }, (_, i) => `word${i}`).join(" ");
    const chunks = speechChunks(text, 20);
    expect(chunks.every((chunk) => chunk.length <= 20)).toBe(true);
    expect(chunks.join(" ")).toBe(text);
    for (const chunk of chunks) for (const word of chunk.split(" ")) expect(word).toMatch(/^word\d+$/);
  });

  it("cuts only inside one word longer than max, never another word", () => {
    const word = "x".repeat(25);
    const chunks = speechChunks(`before ${word} after`, 10);
    expect(chunks.every((chunk) => chunk.length <= 10)).toBe(true);
    expect(chunks).toContain("before");
    expect(chunks).toContain("after");
    expect(chunks.join("")).toContain(word);
  });
});
