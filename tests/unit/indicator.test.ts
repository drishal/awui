// The geometry of a sliding face: indicatorRect, leadingEdge, and edgeInsets (indicator.ts). One set of functions
// serves a strip that runs across the page (session tabs, a segmented pill) and one that runs down it (the settings
// rail), because they only ever see offsets and lengths along the strip.
import { describe, expect, it } from "vitest";
import { edgeInsets, indicatorRect, leadingEdge, type IndicatorBox } from "../../src/web/indicator.js";

describe("indicatorRect", () => {
  const boxes: IndicatorBox[] = [
    { offset: 100.4, size: 80.2 },
    { offset: 181.6, size: 60.9 },
    { offset: 243.1, size: 0 },
  ];

  it("takes the active box, in the strip's own coordinates, rounded to pixels", () => {
    expect(indicatorRect(boxes, 0, 100)).toEqual({ offset: 0, size: 80 });
    expect(indicatorRect(boxes, 1, 100)).toEqual({ offset: 82, size: 61 });
  });

  it("gives nothing for an out-of-range index or a sizeless box", () => {
    expect(indicatorRect(boxes, 5, 100)).toBeNull();
    expect(indicatorRect(boxes, 2, 100)).toBeNull();
    expect(indicatorRect([], 0, 100)).toBeNull();
  });

  it("keeps a negative offset: a partially scrolled tab keeps its underline", () => {
    // The face sits inside the strip's scrolling box, so it moves with the item.
    expect(indicatorRect([{ offset: 90, size: 50 }], 0, 100)).toEqual({ offset: -10, size: 50 });
  });

  it("measures down a strip the same way it measures across one", () => {
    // The settings rail's rows: the same offsets, read as tops and heights.
    const rail: IndicatorBox[] = [
      { offset: 213.6, size: 32 },
      { offset: 247.6, size: 32 },
      { offset: 281.2, size: 32 },
    ];
    expect(indicatorRect(rail, 2, 195)).toEqual({ offset: 86, size: 32 });
  });
});

describe("leadingEdge", () => {
  const at = (offset: number, size = 80): IndicatorBox => ({ offset, size });

  it("leads with the far edge when moving on, the near one when moving back", () => {
    expect(leadingEdge(at(0), at(100))).toBe("end");
    expect(leadingEdge(at(100), at(0))).toBe("start");
  });

  it("leads with the near edge when nothing came before (a first draw)", () => {
    expect(leadingEdge(null, at(100))).toBe("start");
  });

  it("stays put (end) when the centre does not move", () => {
    expect(leadingEdge(at(100), at(100))).toBe("end");
  });

  it("reads a downward move as leading with the far edge, as across", () => {
    // The rail: a step from one row to the next leads with the row's bottom edge.
    expect(leadingEdge(at(120, 32), at(156, 32))).toBe("end");
    expect(leadingEdge(at(156, 32), at(120, 32))).toBe("start");
  });
});

describe("edgeInsets", () => {
  it("leaves the room the face does not take, at both ends of the strip", () => {
    expect(edgeInsets({ offset: 40, size: 80 }, 300)).toEqual({ start: 40, end: 180 });
    // A rail row deep down the list: the top inset and the bottom one both say where the row is.
    expect(edgeInsets({ offset: 86, size: 32 }, 195)).toEqual({ start: 86, end: 77 });
  });

  it("never leaves negative room at the end, and rounds whole pixels", () => {
    // A face measured past its strip's end (a tab half scrolled out) gets no inset, not a negative one.
    expect(edgeInsets({ offset: 280, size: 50 }, 300)).toEqual({ start: 280, end: 0 });
    expect(edgeInsets({ offset: 10, size: 40 }, 300.6)).toEqual({ start: 10, end: 251 });
  });
});
