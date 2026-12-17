import { describe, expect, it } from "vitest";
import { edgeEnds, midpoint } from "../../src/web/mermaid-motion.js";

describe("Mermaid layout interpolation", () => {
  it("interpolates node centres and reads flowchart endpoints", () => {
    expect(midpoint([12, 34], [70, 110], 0)).toEqual([12, 34]);
    expect(midpoint([12, 34], [70, 110], 0.5)).toEqual([41, 72]);
    expect(midpoint([12, 34], [70, 110], 1)).toEqual([70, 110]);
    const path = { parentElement: { getAttribute: () => "L_A_B_0" } } as unknown as SVGPathElement;
    expect(edgeEnds(path)).toEqual(["A", "B"]);
    expect(edgeEnds({ parentElement: { getAttribute: () => undefined } } as unknown as SVGPathElement)).toBeNull();
    expect(edgeEnds({ parentElement: null } as unknown as SVGPathElement)).toBeNull();
  });
});
