// The one-line summary a tool row shows for a call. The fallback for a shape
// the summarizer does not recognize was a minified JSON blob; now it formats
// keys and values readably. Known shapes (a command, a path, a URL) still win.
import { describe, expect, it } from "vitest";
import { historyToItems, toolSummary } from "../../src/server/harness/agent-events.js";
import { toolSentence } from "../../src/shared/tool-row.js";

describe("toolSummary", () => {
  it("formats an unknown object call readably instead of minified JSON", () => {
    expect(toolSummary({ char_limit: 15000, urls: ["https://www.rtings.com/x"] }))
      .toBe("char_limit: 15000, urls: [https://www.rtings.com/x]");
  });

  it("keeps command and URL summaries ahead of the generic shape", () => {
    expect(toolSummary({ command: "npm test" })).toBe("npm test");
    expect(toolSummary({ url: "https://example.com/x" })).toBe("https://example.com/x");
    expect(toolSummary({ path: "src/app.ts" })).toBe("src/app.ts");
  });

  it("names a page by its title, not its HTML (render_html)", () => {
    expect(toolSummary({ html: "<!doctype html><html><body>hi</body></html>", title: "Fake report", height: 320 })).toBe("Fake report");
  });

  it("turns a hashline insert into a file edit from its symbol snapshot", () => {
    const rows = historyToItems([
      { role: "assistant", content: [{ type: "toolCall", id: "insert-1", name: "insert", arguments: { anchor: "a1b2c3", direction: "after", text: "Added line" } }] },
      { role: "toolResult", toolCallId: "insert-1", content: [{ type: "text", text: "In batch 2/2 (+1 -0)" }], details: { patch: " 1 unchanged\n+2 Added line", snapshotId: "v2|/work/readme.md|7|10|11|30" } },
    ]);
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ category: "edit", paths: ["/work/readme.md"], diffStat: { added: 1, removed: 0 }, output: "In batch 2/2 (+1 -0)" });
    const insert = rows[0];
    if (insert?.kind !== "tool") throw new Error("expected the recorded insert");
    expect(insert.diff?.lines.map((line) => line.text)).toEqual(["unchanged", "Added line"]);
    expect(toolSentence(insert, "/work").text).toBe("Edited readme.md");
    expect(toolSentence(insert, "/work").facts).toEqual(["+1"]);
  });

  it("bounds a long value to the one-line budget", () => {
    const long = toolSummary({ body: "x".repeat(500) });
    expect(long.length).toBeLessThanOrEqual(160);
  });
});
