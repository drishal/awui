// One colour per context category, wherever it is drawn (context-swatch.ts): the composer's ring, the
// capacity bar's slices, and the legend rows read the one table.
import { describe, expect, it } from "vitest";
import { contextSwatch } from "../../src/web/context-swatch.js";

describe("contextSwatch", () => {
  it("gives a known category one colour, whatever its index", () => {
    expect(contextSwatch({ id: "messages" }, 0)).toBe("var(--accent)");
    expect(contextSwatch({ id: "messages" }, 7)).toBe("var(--accent)");
    expect(contextSwatch({ id: "tools" }, 2)).toBe("var(--thinking)");
    expect(contextSwatch({ id: "skills" }, 1)).toBe("var(--ok)");
    expect(contextSwatch({ id: "system" }, 4)).toBe("var(--muted-text)");
  });

  it("cycles the fallbacks for a harness's own kinds, in the order it reported them", () => {
    expect(contextSwatch({ id: "harness-kind" }, 0)).toBe("var(--orange)");
    expect(contextSwatch({ id: "harness-kind" }, 1)).toBe("var(--rare)");
    expect(contextSwatch({ id: "harness-kind" }, 2)).toBe("var(--text-2)");
    expect(contextSwatch({ id: "harness-kind" }, 3)).toBe("var(--orange)");
  });
});
