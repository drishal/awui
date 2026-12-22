// The status island's springs and shapes, stepped without a browser.
import { describe, expect, it } from "vitest";
import { stepSpring, type SpringState } from "../../src/web/effort-spring.js";
import { appear, bloom, damped, dampingRatio, neckPath, SHAPES, type Axis, type Shape, type ShapeMotion } from "../../src/web/island-motion.js";

const shut: Shape = { w: 200, h: 32, r: 16, x: -20, b: 1, o: 0, s: 1, t: 1 };
const open: Shape = { w: 560, h: 260, r: 16, x: 0, b: 0, o: 1, s: 1, t: 1 };

/** Run one part from one shape to the other; how far past its mark it went, and when it stayed within a pixel of it. */
function trip(motion: ShapeMotion, axis: Axis, from: Shape, to: Shape) {
  const at = Object.fromEntries(Object.entries(from).map(([k, x]) => [k, { x, v: 0 }])) as Record<Axis, SpringState>;
  const damping = damped(motion, at, to)[axis];
  const s = at[axis];
  const way = Math.sign(to[axis] - from[axis]);
  let past = 0;
  let landed = 0;
  for (let t = 0; t < 1.5; t += 0.002) {
    stepSpring(s, to[axis], SHAPES[motion][axis], damping, 0.002);
    past = Math.max(past, (s.x - to[axis]) * way);
    if (Math.abs(s.x - to[axis]) > 1) landed = t;
  }
  return { past, landed };
}

describe("the island's springs", () => {
  it("run the same few pixels past a mark near or far", () => {
    const far = trip("open", "w", shut, open);
    const near = trip("open", "w", { ...shut, w: 400 }, open);
    expect(far.past).toBeGreaterThan(8);
    expect(far.past).toBeLessThan(14);
    expect(Math.abs(far.past - near.past)).toBeLessThan(2.5);
    expect(far.landed).toBeLessThan(0.6);
  });
  it("shut without a bounce in height, pinching in width, and sooner than they open", () => {
    expect(trip("shut", "h", open, shut).past).toBeLessThan(0.5);
    expect(trip("shut", "w", open, shut).past).toBeGreaterThan(5);
    expect(trip("shut", "h", open, shut).landed).toBeLessThan(trip("open", "h", shut, open).landed);
  });
  it("hold a two-pixel change still enough not to shake", () => {
    expect(dampingRatio(2, 10)).toBeGreaterThan(0.55);
    expect(dampingRatio(300, 0)).toBe(1);
  });
  it("keep the contents hidden at first and sharp before the surface lands", () => {
    expect([appear(0), appear(0.15), appear(0.85), appear(1.05)]).toEqual([0, 0, 1, 1]);
    expect([bloom(0), bloom(0.5), bloom(1), bloom(1.1)]).toEqual([0, 1, 0, 0]);
  });
});

describe("the neck between the pill and the bubble", () => {
  const at = (near: number) => neckPath({ end: 100, height: 32, radius: 16, near, tall: 32, size: 1 });
  it("is there only while the two are parting", () => {
    expect(at(80).fill).toBe("");
    expect(at(101).fill).not.toBe("");
    expect(at(106).fill).toBe("");
  });
  it("thins as they part", () => {
    // The control points of the upper and the lower curve, at the neck's middle.
    const pinch = (near: number) => {
      const [up, low] = [...at(near).edge.matchAll(/Q\S+ (\S+) /g)].map((m) => Number(m[1]));
      return low! - up!;
    };
    expect(pinch(98)).toBeGreaterThan(pinch(102));
    expect(pinch(102)).toBeGreaterThan(pinch(105));
  });
});
