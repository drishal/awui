import { describe, expect, it } from "vitest";
import { canvasSize, cellMetrics, gridFor, MAX_COLS, MAX_ROWS } from "../../src/web/terminal/metrics.js";

describe("cell metrics in device pixels", () => {
  it.each([1, 1.25, 1.5, 2])("at a device pixel ratio of %s a cell is a whole number of device pixels and the canvas an exact multiple", (dpr) => {
    const m = cellMetrics(8.4, 17, dpr);
    expect(m).not.toBeNull();
    const metrics = m as NonNullable<typeof m>;
    expect(Number.isInteger(metrics.cellW) && Number.isInteger(metrics.cellH)).toBe(true);
    expect(metrics.cellW).toBe(Math.round(8.4 * dpr));
    expect(metrics.cellH).toBe(Math.round(17 * dpr));
    const grid = gridFor(900, 500, metrics);
    expect(grid).not.toBeNull();
    const size = canvasSize(grid as NonNullable<typeof grid>, metrics);
    expect(size.width).toBe((grid as { cols: number }).cols * metrics.cellW);
    expect(size.height).toBe((grid as { rows: number }).rows * metrics.cellH);
    expect(Number.isInteger(size.width) && Number.isInteger(size.height)).toBe(true);
    // The CSS size maps the backing store 1:1 to device pixels, and never exceeds the box it was fitted to.
    expect(size.cssWidth * dpr).toBeCloseTo(size.width, 6);
    expect(size.cssWidth).toBeLessThanOrEqual(900 + 1e-9);
    expect(size.cssHeight).toBeLessThanOrEqual(500 + 1e-9);
  });

  it("gives the same answer every time (a repaint never resizes the canvas)", () => {
    const m = cellMetrics(8.4, 17, 1.5) as NonNullable<ReturnType<typeof cellMetrics>>;
    const first = canvasSize(gridFor(900, 500, m) as { cols: number; rows: number }, m);
    for (let i = 0; i < 20; i++) expect(canvasSize(gridFor(900, 500, m) as { cols: number; rows: number }, m)).toEqual(first);
  });

  it("does not lose a column to floating point noise", () => {
    // 1.25 * 800 is 1000.0000000000001; a cell of 10 device pixels fits exactly 100 times.
    const m = cellMetrics(8, 16, 1.25) as NonNullable<ReturnType<typeof cellMetrics>>;
    expect(m.cellW).toBe(10);
    expect(gridFor(800, 400, m)?.cols).toBe(100);
  });

  it("is null for a box with no size, below the server's minimum, or with a bad measurement", () => {
    const m = cellMetrics(8, 16, 1) as NonNullable<ReturnType<typeof cellMetrics>>;
    expect(gridFor(0, 0, m)).toBeNull();
    expect(gridFor(800, 0, m)).toBeNull();
    expect(gridFor(79, 400, m)).toBeNull(); // 9 columns
    expect(gridFor(800, 63, m)).toBeNull(); // 3 rows
    expect(gridFor(80, 64, m)).toEqual({ cols: 10, rows: 4 }); // exactly the minimum
    expect(gridFor(Number.NaN, 400, m)).toBeNull();
    expect(cellMetrics(0, 16, 1)).toBeNull();
    expect(cellMetrics(8, 16, 0)).toBeNull();
    expect(cellMetrics(Number.NaN, 16, 2)).toBeNull();
  });

  it("is cut to the server's maximum", () => {
    const m = cellMetrics(8, 16, 1) as NonNullable<ReturnType<typeof cellMetrics>>;
    expect(gridFor(10_000, 10_000, m)).toEqual({ cols: MAX_COLS, rows: MAX_ROWS });
  });

  it("never makes a cell smaller than one device pixel", () => {
    expect(cellMetrics(0.1, 0.1, 1)).toEqual({ cellW: 1, cellH: 1, dpr: 1 });
  });
});
