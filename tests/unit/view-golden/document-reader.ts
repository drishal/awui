import { documentHeadings, documentKind, documentMatches, formatByteCount } from "../../../src/web/document-reader.js";
import { wellFormed, type Fn, type GoldenModule } from "./types.js";

const paths = ["README.md", "docs/guide.md", "test.txt", "src/app.ts", "README.png", "notes.md", "package.json", "CHANGELOG", "AGENTS", "CONTRIBUTING", "LICENSE", "data/results.tsv", "logs/a.log", "DONE.rst", "items.jsonl", "table.CSV", "guide.MARKDOWN", "notes.text", "dir.with.dots/noext", "photo.png", "script.exe", ".md", "dir/", "résumé.md", "Zebra.txt", "alpha.md", "zulu.json"];
const text = "# Actual\n```\n# Example fence\n```\n\n## Another `code` title\n\n- # Not a heading\n#### Fourth level";
const headings = [
  text,
  "# Actual\n```js\n// code\n# Example\n```\n## Another *title*\n\n### Third",
  "# One\ntext\n## Two ###\n### Three *em* _strong_ `code`\n#No heading\n# \n>\n> # quoted\n    # indented four\n   # indented three",
  "# Before\n~~~\n# in fence\n```\n# nested\n```\n~~~\n# after",
  "```\n# closed early\n``\n# still fence\n```\n# after",
  "## Trim hash ###   \n# trailing spaces \t\n# no closer # #  \n####### seven\n#### four",
  "# *many* _markers_ `ticks`\n# " + "x".repeat(220),
  ...Array.from({ length: 105 }, (_, i) => `## Chapter ${i + 1}`),
];
const bytes = [0, 1, 512, 1023, 1024, 1025, 1536, 10239, 10240, 10241, 20480, 1048576, 1.25, 1026.25];

export const golden: GoldenModule = {
  name: "document-reader",
  fns: {
    documentKind, documentMatches,
    documentHeadings: (text: string) => documentHeadings(text),
    formatByteCount,
  } as Record<string, Fn>,
  cases: [
    ...paths.map((path): [string, unknown[]] => ["documentKind", [path]]),
    ["documentMatches", [paths, ""]], ["documentMatches", [paths, "guide docs"]], ["documentMatches", [paths, "readme"]],
    ["documentMatches", [paths, "  \ufeff \n"]], ["documentMatches", [paths, "GUIDE"]], ["documentMatches", [paths, "docs guide"]],
    ["documentMatches", [paths, "sdrow terces"]], ["documentMatches", [[], ""]], ["documentMatches", [paths, "alpha zebra"]],
    ["documentMatches", [Array.from({ length: 110 }, (_, i) => `${i}.md`), ""]],
    ...headings.map((input): [string, unknown[]] => ["documentHeadings", [wellFormed(input)]]),
    ...bytes.map((value): [string, unknown[]] => ["formatByteCount", [value]]),
  ],
};
