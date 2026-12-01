// Pointer arithmetic for the terminal, pure: which cell a point is over, and whether a press is a single, double or triple
// click. Positions are device pixels measured from the top-left of the cell grid.

import type { CellMetrics, Grid } from "./metrics.js";

export interface CellAt {
  x: number;
  y: number;
}

/** The cell under a point, clamped into the grid (a drag that leaves the canvas keeps selecting along its edge). */
export function cellAt(xDevice: number, yDevice: number, grid: Grid, metrics: CellMetrics): CellAt {
  const x = Math.floor(xDevice / metrics.cellW);
  const y = Math.floor(yDevice / metrics.cellH);
  return { x: Math.max(0, Math.min(grid.cols - 1, x)), y: Math.max(0, Math.min(grid.rows - 1, y)) };
}

/** Counts presses that follow each other closely in time and place: 1, 2, 3, then 1 again. */
export class ClickCounter {
  private count = 0;
  private lastAt = -Infinity;
  private last: CellAt = { x: -1, y: -1 };

  constructor(private readonly intervalMs = 400) {}

  /** A press at `cell` at time `now` (ms); returns 1, 2 or 3. */
  press(cell: CellAt, now: number): 1 | 2 | 3 {
    const near = cell.x === this.last.x && cell.y === this.last.y && now - this.lastAt <= this.intervalMs;
    this.count = near ? (this.count % 3) + 1 : 1;
    this.lastAt = now;
    this.last = cell;
    return this.count as 1 | 2 | 3;
  }

  reset(): void {
    this.count = 0;
    this.lastAt = -Infinity;
  }
}

/**
 * Turns wheel movement into whole rows, keeping the fraction for the next event so a smooth trackpad scrolls evenly.
 * `deltaMode` is the WheelEvent's: 0 pixels, 1 lines, 2 pages.
 */
export class WheelRows {
  private rest = 0;

  rows(deltaY: number, deltaMode: number, cellCssHeight: number, pageRows: number): number {
    const lines = deltaMode === 1 ? deltaY : deltaMode === 2 ? deltaY * pageRows : deltaY / cellCssHeight;
    const total = this.rest + lines;
    const whole = Math.trunc(total);
    this.rest = total - whole;
    return whole;
  }

  reset(): void { this.rest = 0; }
}
