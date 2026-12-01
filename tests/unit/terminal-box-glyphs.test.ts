import { describe, expect, it } from "vitest";
import { boxArc, boxRects, lineThickness, type BoxRect } from "../../src/web/terminal/box-glyphs.js";

const W = 10;
const H = 20;
const rects = (cp: number, light = 1) => boxRects(cp, W, H, light) as BoxRect[];
/** The filled cells of a rectangle list, as rows of "#" and ".", to read a glyph's shape. */
const picture = (list: BoxRect[], w = W, h = H) => {
  const grid = Array.from({ length: h }, () => Array<string>(w).fill("."));
  for (const [x, y, rw, rh] of list) for (let j = y; j < y + rh; j++) for (let i = x; i < x + rw; i++) grid[j]![i] = "#";
  return grid.map((row) => row.join(""));
};

describe("box-drawing glyphs as rectangles", () => {
  it("draws a light vertical line from the top of the cell to the bottom, so rows join", () => {
    const [bar] = rects(0x2502);
    expect(bar).toEqual([4, 0, 1, H]);
  });
  it("draws a light horizontal line edge to edge", () => {
    expect(rects(0x2500)).toEqual([[0, 9, W, 1]]);
  });
  it("makes heavy lines twice as thick, still edge to edge", () => {
    expect(rects(0x2503)).toEqual([[4, 0, 2, H]]);
    expect(rects(0x2501)).toEqual([[0, 9, W, 2]]);
  });
  it("closes a corner on the outside, and runs its arms to the edges", () => {
    const pic = picture(rects(0x250c)); // ┌ : right and down
    expect(pic[0]).toBe("..........");
    expect(pic[9]).toBe("....######"); // the horizontal arm starts at the vertical stroke
    expect(pic[10]).toBe("....#.....");
    expect(pic[H - 1]).toBe("....#.....");
    const up = picture(rects(0x2518)); // ┘ : left and up
    expect(up[0]).toBe("....#.....");
    expect(up[9]).toBe("#####.....");
    expect(up[10]).toBe("..........");
  });
  it("draws a cross, and a tee with one arm", () => {
    const cross = picture(rects(0x253c));
    expect(cross[0]).toBe("....#.....");
    expect(cross[9]).toBe("##########");
    expect(cross[H - 1]).toBe("....#.....");
    const tee = picture(rects(0x251c)); // ├
    expect(tee[0]).toBe("....#.....");
    expect(tee[9]).toBe("....######");
  });
  it("mixes a light and a heavy arm", () => {
    const pic = picture(rects(0x250d)); // ┍ : down light, right heavy
    expect(pic[9]).toBe("....######");
    expect(pic[10]).toBe("....######");
    expect(pic[12]).toBe("....#.....");
  });
  it("scales the stroke with the display: 2-pixel lines at 2x", () => {
    expect(lineThickness(1)).toBe(1);
    expect(lineThickness(1.5)).toBe(2);
    expect(lineThickness(2)).toBe(2);
    expect(boxRects(0x2502, 20, 40, 2)).toEqual([[9, 0, 2, 40]]);
  });
  it("leaves dashed lines, diagonals and everything double to the font, so a double border is drawn by one hand", () => {
    expect(boxRects(0x2550, W, H, 1)).toBeNull(); // ═
    expect(boxRects(0x2551, W, H, 1)).toBeNull(); // ║
    expect(boxRects(0x2504, W, H, 1)).toBeNull(); // ┄
    expect(boxRects(0x2571, W, H, 1)).toBeNull(); // ╱
    expect(boxRects(0x2554, W, H, 1)).toBeNull(); // ╔
    expect(boxRects(0x2561, W, H, 1)).toBeNull(); // ╡
    expect(boxRects(0x41, W, H, 1)).toBeNull(); // A
  });
  it("draws the rounded corners as arcs, not rectangles", () => {
    for (const cp of [0x256d, 0x256e, 0x256f, 0x2570]) {
      expect(boxRects(cp, W, H, 1)).toBeNull();
      expect(boxArc(cp, W, H, 1)).not.toBeNull();
    }
    expect(boxArc(0x250c, W, H, 1)).toBeNull();
    expect(boxArc(0x41, W, H, 1)).toBeNull();
  });
  it("joins a rounded corner's arc to the neighbours' straight lines at the middles of the cell's edges", () => {
    // Where the arc's two ends are, from its centre, radii and angles.
    const ends = (cp: number, w = W, h = H, light = 1) => {
      const a = boxArc(cp, w, h, light)!;
      const at = (t: number) => [a.cx + a.rx * Math.cos(t), a.cy + a.ry * Math.sin(t)].map((n) => Math.round(n * 1000) / 1000);
      return [at(a.start), at(a.end)];
    };
    // The straight lines are centred at x = 4.5 (a 1 px stroke at 4..5 in a 10 px cell) and y = 9.5 (9..10 in 20).
    expect(ends(0x256d)).toEqual([[4.5, 20], [10, 9.5]]); // ╭: bottom edge middle to right edge middle
    expect(ends(0x256e)).toEqual([[4.5, 20], [0, 9.5]]); // ╮: bottom to left
    expect(ends(0x256f)).toEqual([[4.5, 0], [0, 9.5]]); // ╯: top to left
    expect(ends(0x2570)).toEqual([[4.5, 0], [10, 9.5]]); // ╰: top to right
    // The same centres the lines themselves use, at any thickness: a 2 px stroke is centred at 5.
    expect(ends(0x256d, 20, 40, 2)[0]).toEqual([10, 40]);
    // Each is a quarter turn, the short way round.
    for (const cp of [0x256d, 0x256e, 0x256f, 0x2570]) {
      const a = boxArc(cp, W, H, 1)!;
      let sweep = a.end - a.start;
      if (a.anticlockwise) while (sweep > 0) sweep -= 2 * Math.PI; else while (sweep < 0) sweep += 2 * Math.PI;
      expect(Math.abs(sweep)).toBeCloseTo(Math.PI / 2, 6);
    }
  });
  it("strokes an arc with the light line's thickness", () => {
    expect(boxArc(0x256d, W, H, 1)?.lineWidth).toBe(1);
    expect(boxArc(0x256d, 20, 40, 2)?.lineWidth).toBe(2);
  });
  it("draws the half arms", () => {
    expect(rects(0x2574)).toEqual([[0, 9, 5, 1]]); // ╴ left, to the middle of the vertical band
    const pic = picture(rects(0x2577)); // ╷ down
    expect(pic[0]).toBe("..........");
    expect(pic[10]).toBe("....#.....");
  });
});

describe("block elements", () => {
  it("draws halves, eighths and the full block to the cell's edges", () => {
    expect(rects(0x2588)).toEqual([[0, 0, W, H]]);
    expect(rects(0x2580)).toEqual([[0, 0, W, 10]]);
    expect(rects(0x2584)).toEqual([[0, 10, W, 10]]);
    expect(rects(0x2581)).toEqual([[0, 17, W, 3]]); // an eighth of 20 is 2.5, rounded up
    expect(rects(0x258c)).toEqual([[0, 0, 5, H]]);
    expect(rects(0x2590)).toEqual([[5, 0, 5, H]]);
    expect(rects(0x258f)).toEqual([[0, 0, 1, H]]);
  });
  it("draws the shades as the full cell at a quarter, half and three quarters", () => {
    expect(rects(0x2591)).toEqual([[0, 0, W, H, 0.25]]);
    expect(rects(0x2592)).toEqual([[0, 0, W, H, 0.5]]);
    expect(rects(0x2593)).toEqual([[0, 0, W, H, 0.75]]);
  });
  it("draws the quadrants", () => {
    expect(rects(0x2596)).toEqual([[0, 10, 5, 10]]); // ▖
    expect(rects(0x259a).length).toBe(2); // ▚
    expect(rects(0x259b).length).toBe(3); // ▛
    expect(picture(rects(0x259d), 10, 20)[0]).toBe(".....#####");
  });
  it("splits an odd cell without a gap or an overlap", () => {
    const [a, b] = boxRects(0x259a, 9, 17, 1) as BoxRect[]; // upper-left and lower-right
    expect(a![2] + b![2]).toBe(9);
    expect(a![3] + b![3]).toBe(17);
  });
});
