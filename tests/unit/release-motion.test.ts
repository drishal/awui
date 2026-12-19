import { afterEach, expect, it, vi } from "vitest";
import { releaseIntent, sample, type Sample } from "../../src/web/release-motion.js";
import { springBack } from "../../src/web/gesture-return.js";
import { springFrames } from "../../src/web/spring-flight.js";

it("uses only the last 80 ms and strict outward speed and travel thresholds", () => {
  const points: Sample[] = [];
  for (const [at, dx] of [[0, -100], [120, 0], [200, 32]] as const) sample(points, { at, dx, dy: 0 });
  expect(releaseIntent(points)).toMatchObject({ action: "back", vx: 0.4 });
  expect(releaseIntent([...points.slice(0, 1), { at: 200, dx: 33, dy: 0 }]).action).toBe("dismiss");
  sample(points, { at: 300, dx: 90, dy: 0 });
  expect(releaseIntent(points)).toMatchObject({ action: "back", vx: 0 });
  sample(points, { at: 400, dx: 91, dy: 0 });
  expect(releaseIntent(points).action).toBe("dismiss");
  expect(releaseIntent(points, undefined, true).action).toBe("back");
  sample(points, { at: 440, dx: 40, dy: 0 });
  expect(releaseIntent(points).action).toBe("back");
});

it("keeps the incoming velocity on reversal and stops exactly at rest", () => {
  const frames = springFrames(20, 600);
  expect(frames[1]!.x).toBeGreaterThan(20);
  expect(frames.at(-1)).toEqual({ x: 0, v: 0 });
  expect(springFrames(0, 0)).toHaveLength(1);
});

afterEach(() => vi.unstubAllGlobals());

it("schedules no frames at rest or when Appearance turns motion off", () => {
  vi.stubGlobal("Element", class { animate() {} });
  vi.stubGlobal("window", { matchMedia: () => ({ matches: false }) });
  const request = vi.fn();
  vi.stubGlobal("requestAnimationFrame", request);
  for (const enabled of [true, false]) {
    vi.stubGlobal("document", { documentElement: { hasAttribute: () => enabled } });
    const write = vi.fn();
    springBack(enabled ? 0 : 70, 0, write);
    expect(write).toHaveBeenCalledExactlyOnceWith(0);
    expect(request).not.toHaveBeenCalled();
  }
});
