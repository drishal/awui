import { describe, expect, it } from "vitest";
import { revealCut, revealStep } from "../../src/web/stream-pace.js";

describe("stream pace", () => {
  it("never overshoots the target and always moves one character at least", () => {
    expect(revealStep(10, 10, 16)).toBe(10);
    expect(revealStep(0, 3, 1)).toBe(1);
    expect(revealStep(0, 5, 10_000)).toBe(5);
  });
  it("types at a steady pace when close and catches up faster when far behind", () => {
    const near = revealStep(100, 130, 16) - 100;
    const far = revealStep(100, 5000, 16) - 100;
    expect(near).toBeGreaterThanOrEqual(2);
    expect(far).toBeGreaterThan(near * 5);
  });
  it("cuts at a word, not inside one", () => {
    expect(revealCut("hello wonderful world", 14)).toBe("hello");
    expect(revealCut("hello wonderful world", 16)).toBe("hello wonderful");
    expect(revealCut("abc", 9)).toBe("abc");
    expect(revealCut("supercalifragilistic", 8)).toBe("supercal");
  });
});
