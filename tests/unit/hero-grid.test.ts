// The start screen's sheet, as numbers: it travels a whole cell and then repeats exactly, so the loop has no seam.
import { describe, expect, it } from "vitest";
import { CELL, SHEET_SIZE, SPEED, linePositions, sheetOffset } from "../../src/web/hero-grid.js";

describe("hero grid", () => {
  it("starts at rest and wraps at one cell", () => {
    expect(sheetOffset(0)).toBe(0);
    expect(sheetOffset(-50)).toBe(0);
    expect(sheetOffset(1000)).toBeCloseTo(SPEED);
    expect(sheetOffset((CELL / SPEED) * 1000)).toBeCloseTo(0);
    expect(sheetOffset((CELL / SPEED) * 1000 + 500)).toBeCloseTo(SPEED / 2);
  });

  it("repeats its lines after one cell of travel", () => {
    const at = (offset: number) => linePositions(offset).map((x: number) => Math.round((x + CELL * 100) % CELL));
    expect(new Set(at(0)).size).toBe(1);
    expect(at(CELL - 0.0001)[0]).toBe(at(0)[0]);
  });

  it("covers the whole window with lines a cell apart", () => {
    const lines = linePositions(7);
    for (let i = 1; i < lines.length; i++) expect(lines[i]! - lines[i - 1]!).toBeCloseTo(CELL);
    expect(lines[0]!).toBeLessThanOrEqual(0);
    expect(lines[lines.length - 1]!).toBeGreaterThanOrEqual(SHEET_SIZE);
  });
});
