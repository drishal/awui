import { describe, expect, it } from "vitest";
import { HEADER_DEFAULT, clampToolDrag, moveShown, readHeaderOrder, sameOrder, toolShift, toolSlot, type HeaderTool } from "../../src/web/header-order.js";

describe("readHeaderOrder", () => {
  it("draws the default when nothing is stored or the value is not a list", () => {
    expect(readHeaderOrder(null)).toEqual(HEADER_DEFAULT);
    expect(readHeaderOrder({ menu: 1 })).toEqual(HEADER_DEFAULT);
  });

  it("keeps a stored order, drops unknown and repeated ids, and puts a missing icon back beside its default neighbour", () => {
    expect(readHeaderOrder(["menu", "commands", "split", "context", "github", "terminal", "document"])).toEqual(["menu", "commands", "split", "context", "github", "terminal", "document"]);
    expect(readHeaderOrder(["menu", "bogus", 7, "menu", "document"])).toEqual(["menu", "document", "terminal", "github", "context", "split", "commands"]);
    // `split` was never stored (an older browser): it follows `context`, as it does by default.
    expect(readHeaderOrder(["commands", "context", "document", "terminal", "github", "menu"])).toEqual(["commands", "context", "split", "document", "terminal", "github", "menu"]);
    // With none of its earlier neighbours stored, the first default icon goes to the front.
    expect(readHeaderOrder(["menu"])[0]).toBe("document");
  });
});

describe("moveShown", () => {
  const all = [...HEADER_DEFAULT];

  it("moves among every icon when all are shown", () => {
    expect(moveShown(all, all, 6, 0)).toEqual(["menu", "document", "terminal", "github", "context", "split", "commands"]);
    expect(moveShown(all, all, 0, 2)).toEqual(["terminal", "github", "document", "context", "split", "commands", "menu"]);
  });

  it("leaves a hidden icon in its slot while the shown ones are dealt back in their new order", () => {
    // A narrow window hides the project tools; the person drags the menu before Commands.
    const shown: HeaderTool[] = ["context", "split", "commands", "menu"];
    const next = moveShown(all, shown, 3, 2);
    expect(next).toEqual(["document", "terminal", "github", "context", "split", "menu", "commands"]);
    // No project: document, terminal and GitHub keep their places at the front.
    expect(moveShown(all, shown, 0, 3).slice(0, 3)).toEqual(["document", "terminal", "github"]);
  });

  it("returns the same array for a move that changes nothing, and clamps a move past the end", () => {
    expect(moveShown(all, all, 2, 2)).toBe(all);
    expect(moveShown(all, all, 9, 0)).toBe(all);
    expect(moveShown(all, all, 5, 40)).toEqual(["document", "terminal", "github", "context", "split", "menu", "commands"]);
    expect(sameOrder(moveShown(all, all, 0, 1), all)).toBe(false);
  });
});

describe("the drag's geometry", () => {
  // Four 32px squares, 4px apart.
  const rects = [0, 36, 72, 108].map((left) => ({ left, width: 32 }));

  it("drops into the slot whose neighbours' middles the dragged middle has passed", () => {
    expect(toolSlot(rects, 0, 0)).toBe(0);
    expect(toolSlot(rects, 0, 21)).toBe(0);
    expect(toolSlot(rects, 0, 40)).toBe(1);
    expect(toolSlot(rects, 0, 80)).toBe(2);
    // The clamp stops the middle on the last icon's middle, and that is far enough to take its place.
    expect(toolSlot(rects, 0, 108)).toBe(3);
    expect(toolSlot(rects, 3, -40)).toBe(2);
    expect(toolSlot(rects, 3, -108)).toBe(0);
  });

  it("keeps the drag inside the row", () => {
    expect(clampToolDrag(rects, 0, -50)).toBe(0);
    expect(clampToolDrag(rects, 0, 500)).toBe(108);
    expect(clampToolDrag(rects, 2, -500)).toBe(-72);
  });

  it("steps the passed icons aside by the dragged width and the gap, toward where it came from", () => {
    expect([0, 1, 2, 3].map((i) => toolShift(rects, i, 0, 2))).toEqual([0, -36, -36, 0]);
    expect([0, 1, 2, 3].map((i) => toolShift(rects, i, 3, 1))).toEqual([0, 36, 36, 0]);
    expect(toolShift(rects, 1, 1, 1)).toBe(0);
  });
});
