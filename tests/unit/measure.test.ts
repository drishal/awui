import { describe, expect, it } from "vitest";
import { scaleOf, unscaled } from "../../src/web/measure.js";

// The press give is a centre-origin scale the release spring keeps on screen after the click that ended it.
// Placement reads take it back out, so a face, a popover, or a card lands on the control's real box.
describe("placement boxes ignore a control's own press give", () => {
  it("reads the scale a computed transform still applies", () => {
    expect(scaleOf("none")).toEqual({ x: 1, y: 1 });
    expect(scaleOf("")).toEqual({ x: 1, y: 1 });
    expect(scaleOf("matrix(0.96, 0, 0, 0.96, 0, 0)")).toEqual({ x: 0.96, y: 0.96 });
    // A translate is not a scale: the box it is drawn at is the box it keeps.
    expect(scaleOf("matrix(1, 0, 0, 1, 12, -3)")).toEqual({ x: 1, y: 1 });
    expect(scaleOf("matrix3d(0.9, 0, 0, 0, 0, 0.9, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)")).toEqual({ x: 0.9, y: 0.9 });
    // Anything unreadable or collapsed is no scale at all: never a division by zero.
    expect(scaleOf("nonsense")).toEqual({ x: 1, y: 1 });
    expect(scaleOf("matrix(0, 0, 0, 0, 0, 0)")).toEqual({ x: 1, y: 1 });
  });

  it("grows a squeezed box back around its own centre", () => {
    const box = { left: 50, top: 20, width: 100, height: 40 };
    const back = unscaled(box, { x: 0.96, y: 0.96 });
    expect(back.width).toBeCloseTo(104.1667, 3);
    expect(back.height).toBeCloseTo(41.6667, 3);
    expect(back.left).toBeCloseTo(47.9167, 3);
    expect(back.top).toBeCloseTo(19.1667, 3);
    // The centre is what a scale about the middle leaves in place.
    expect(back.left + back.width / 2).toBeCloseTo(box.left + box.width / 2, 6);
    expect(back.top + back.height / 2).toBeCloseTo(box.top + box.height / 2, 6);
    // Nothing to undo: the same box, untouched.
    expect(unscaled(box, { x: 1, y: 1 })).toBe(box);
  });
});
