// The web twin of `awui_view::file_facts`'s own cases: same thresholds, same words.
import { describe, expect, test } from "vitest";
import { fileFacts } from "../../src/web/file-facts.js";

describe("fileFacts", () => {
  test("line counts keep the unit after the number", () => {
    for (const [lines, compact] of [[0, "0L"], [1, "1L"], [999, "999L"], [1000, "1.0kL"], [1234, "1.2kL"], [10_000, "10kL"], [1_000_000, "1.0ML"]] as const) {
      expect(fileFacts(lines, 0).compact, `${lines} lines`).toBe(`${compact} · 0B`);
    }
  });

  test("byte counts scale from bytes to megabytes", () => {
    for (const [bytes, compact] of [[0, "0B"], [137, "137B"], [1024, "1.0KB"], [48 * 1024, "48KB"], [5 * 1024 * 1024, "5.0MB"]] as const) {
      expect(fileFacts(0, bytes).compact, `${bytes} bytes`).toBe(`0L · ${compact}`);
    }
  });

  test("the spoken form spells out and pluralizes both counts", () => {
    expect(fileFacts(0, 0).spoken).toBe("0 lines, 0 bytes");
    expect(fileFacts(1, 1).spoken).toBe("1 line, 1 byte");
    expect(fileFacts(10, 137).spoken).toBe("10 lines, 137 bytes");
    expect(fileFacts(1_000_000, 48 * 1024).spoken).toBe("1,000,000 lines, 49,152 bytes");
  });
});
