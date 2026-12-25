import { describe, expect, it } from "vitest";
import { sideways } from "../../src/web/side-scroll.js";

const turn = (over: Partial<Parameters<typeof sideways>[0]>) => sideways({ deltaX: 0, deltaY: 0, deltaMode: 0, ctrlKey: false, shiftKey: false, ...over }, 300);

describe("a wheel over a sideways strip", () => {
  it("moves by a plain vertical turn, whatever unit it comes in", () => {
    expect(turn({ deltaY: 120 })).toBe(120);
    expect(turn({ deltaY: -3, deltaMode: 1 })).toBe(-120);
    expect(turn({ deltaY: 1, deltaMode: 2 })).toBe(300);
  });

  it("leaves a sideways swipe, a zoom and Shift's own sideways turn to the browser", () => {
    expect(turn({ deltaX: 12, deltaY: 40 })).toBe(0);
    expect(turn({ deltaY: 120, ctrlKey: true })).toBe(0);
    expect(turn({ deltaY: 120, shiftKey: true })).toBe(0);
  });
});
