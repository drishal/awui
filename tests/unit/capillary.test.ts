import { beforeEach, describe, expect, it, vi } from "vitest";
import { capillaryAmp, capillaryMotionEnabled, capillaryWave, fluidEffectsOn } from "../../src/web/capillary.js";

const saved = new Map<string, string>();
beforeEach(() => {
  saved.clear();
  vi.stubGlobal("window", {
    localStorage: {
      getItem: (key: string) => saved.get(key) ?? null,
      setItem: (key: string, value: string) => void saved.set(key, value),
      removeItem: (key: string) => void saved.delete(key),
    },
  });
});


describe("native capillary motion controls", () => {
  it("is on by default while accessible motion is enabled and paused for hidden windows", () => {
    expect(capillaryMotionEnabled("ambient", false, false)).toBe(true);
    expect(capillaryMotionEnabled("ambient", false, true)).toBe(false);
    expect(capillaryMotionEnabled("ambient", true, false)).toBe(false);
    expect(capillaryMotionEnabled("simple", false, false)).toBe(false);
  });
  it("reads the previous meter choice as one browser defaults migration, with safe local fallback", () => {
    expect(fluidEffectsOn()).toBe(true);
    saved.set("awui.capacity.liquid", "false");
    expect(fluidEffectsOn()).toBe(false);
    expect(capillaryMotionEnabled("ambient", true, false)).toBe(false);
    saved.set("awui.liquidEffects", "true");
    expect(fluidEffectsOn()).toBe(true);
    saved.set("awui.liquidEffects", "false");
    expect(fluidEffectsOn()).toBe(false);
  });

  it("never invents a different underlying data window to simulate liquid strength", () => {
    const depth = 0.08;
    expect(capillaryAmp(depth)).toBeLessThan(capillaryAmp(1));
    expect(capillaryAmp(depth)).toBeGreaterThan(0);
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
