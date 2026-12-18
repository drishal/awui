import { describe, expect, it } from "vitest";
import { activeHeading, documentHeadings, documentKind, documentMatches } from "../../src/web/document-reader.js";

describe("project document reader", () => {
  it("marks the heading leading the reader's current position", () => {
    const headings = documentHeadings("# first\n\n## second\n\n## third");
    expect(activeHeading(headings, [0, 150, 400], 0)).toBe(0);
    expect(activeHeading(headings, [0, 150, 400], 240)).toBe(1);
    expect(activeHeading(headings, [0, 150, 400], 900)).toBe(2);
    expect(activeHeading([], [0], 0)).toBe(0);
  });
  it("supports real bounded text documents and excludes binary or arbitrary code previews", () => {
    expect(documentKind("README.md")?.format).toBe("markdown");
    expect(documentKind("docs/api.tex")).toBeNull();
    expect(documentKind("secrets/photo.png")).toBeNull();
    expect(documentKind("package.json")?.format).toBe("json");
    expect(documentKind("AGENTS.md")?.supported).toBe(true);
    expect(documentKind("data/results.tsv")?.kind).toBe("TSV");
  });

  it("ignores heading-like lines inside Markdown code fences and nested blocks", () => {
    expect(documentHeadings("# Actual\n```\n# Example fence\n```\n\n## Another `code` title\n\n- # Not a heading\n#### Fourth level")).toEqual([
      { level: 1, text: "Actual", line: 1 },
      { level: 2, text: "Another code title", line: 6 },
      { level: 4, text: "Fourth level", line: 9 },
    ]);
  });

  it("extracts real headings with source line targets and depth including multiline fences", () => {
    expect(documentHeadings("# Actual\n```js\n// code\n# Example\n```\n## Another *title*\n\n### Third")).toEqual([
      { level: 1, text: "Actual", line: 1 },
      { level: 2, text: "Another title", line: 6 },
      { level: 3, text: "Third", line: 8 },
    ]);
  });

  it("finds known indexed paths by matching path terms without exposing other paths", () => {
    expect(documentMatches(["README.md", "docs/guide.md", "test.txt", "src/app.ts"], "guide docs")).toEqual(["docs/guide.md"]);
    expect(documentMatches(["README.md", "README.png", "notes.md"], "readme")).toEqual(["README.md"]);
  });
});
