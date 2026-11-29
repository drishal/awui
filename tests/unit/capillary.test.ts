import { describe, expect, it } from "vitest";
import { capillaryAmp, capillaryMotionEnabled, capillaryWave } from "../../src/web/capillary.js";

describe("native capillary motion controls", () => {
  it("is on by default while accessible motion is enabled and paused for hidden windows", () => {
    expect(capillaryMotionEnabled("ambient", false, false)).toBe(true);
    expect(capillaryMotionEnabled("ambient", false, true)).toBe(false);
    expect(capillaryMotionEnabled("ambient", true, false)).toBe(false);
    expect(capillaryMotionEnabled("simple", false, false)).toBe(false);
  });
  it("subdues very shallow volume instead of inventing a stronger percentage", () => {
    expect(capillaryAmp(0)).toBe(0.12);
    expect(capillaryAmp(0.08)).toBeCloseTo(0.2473, 4);
    expect(capillaryAmp(1)).toBeCloseTo(0.57);
    expect(capillaryAmp(500)).toBe(1.1);
  });
  it("is a bounded analytic ripple with no source-independent geometry", () => {
    for (let i = 0; i < 50; i++) expect(Math.abs(capillaryWave(i * 31, i))).toBeLessThanOrEqual(1);
    expect(capillaryWave(50, 10)).not.toBe(capillaryWave(50, 11));
  });
});
