// Cutting a streaming answer into settled pieces (markdown-blocks.ts): the pieces must render as the whole does.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { describe, expect, it } from "vitest";
import { markdownBlocks } from "../../src/web/markdown-blocks.js";

const html = (text: string) => renderToStaticMarkup(createElement(ReactMarkdown, { remarkPlugins: [[remarkGfm, { singleTilde: false }]], children: text }));
// Joined with the newline Markdown.tsx puts between them, as the whole text's own blocks are.
const pieces = (text: string) => markdownBlocks(text).map(html).join("\n");

const CASES: Record<string, string> = {
  prose: "One.\nStill one.\n\nTwo **bold**.\n\n## Three\nText\n\n---\n\nFour",
  fence: "Before\n\n```ts\nconst a = 1;\n\nconst b = 2;\n```\n\nAfter\n\n~~~\n```\n\nstill code\n~~~\n\nEnd",
  openFence: "Before\n\n```ts\nconst a = 1;\n\nconst b = 2;\n",
  looseList: "Intro\n\n- one\n\n- two\n\n  more of two\n\n- three\n\nAfter the list\n\n1. a\n\n2. b\n\nEnd",
  listFence: "- item\n\n  ```js\n  a\n\n  b\n  ```\n\nAfter\n\nMore",
  listFenceClosedOut: "- item\n\n  ```js\n  a\n```\n\nb\n\n```\n\nc",
  markerFence: "- ```js\n  a\n\n  b\n  ```\n\nAfter\n\nMore",
  indented: "Text\n\n    code\n\n    more code\n\nAfter",
  indentedFence: "Text\n\n    ```\n\n```\ncode\n\nmore\n```\n\nEnd",
  table: "| a | b |\n| - | - |\n| 1 | 2 |\n\nAfter\n\n> quote\n\n> another\n\nEnd",
  html: "A\n\n<!-- x\n\ny -->\n\nB\n\n<pre>\n\nz\n</pre>\n\nC",
  details: "A\n\n<details>\n\nInside\n\n</details>\n\nB",
  reference: "See [the page][x] first.\n\nThen more.\n\n[x]: https://example.com",
  footnote: "A claim[^1].\n\nMore.\n\n[^1]: The note.",
  inlineTicks: "Text\n\n``` not a fence ` here\n\nAfter\n\nEnd",
};

describe("markdownBlocks", () => {
  for (const [name, text] of Object.entries(CASES)) {
    it(`renders ${name} as the whole text does, at every length it streams through`, () => {
      for (let n = 1; n <= text.length; n++) {
        const shown = text.slice(0, n);
        expect(markdownBlocks(shown).join("")).toBe(shown);
        expect(pieces(shown)).toBe(html(shown));
      }
    });
  }

  it("keeps earlier pieces as they were while the last one grows", () => {
    const text = CASES.prose as string;
    const before = markdownBlocks(text);
    const after = markdownBlocks(`${text} and more`);
    expect(before.length).toBeGreaterThan(3);
    expect(after.slice(0, -1)).toEqual(before.slice(0, -1));
  });
});
