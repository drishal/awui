// The terminal's cell grid in device pixels. A canvas that draws glyphs at fractional positions blurs them and leaves
// seams between cells; at a fractional display scale (1.25, 1.5: the usual case on a scaled Wayland desktop) a cell
// measured in CSS pixels is never a whole number of device pixels. So everything here is whole device pixels: a cell is
// round(advance * dpr) wide and round(line height * dpr) tall, the canvas's backing store is exactly cols*cellW by
// rows*cellH, and its CSS size is that divided by dpr. The same inputs always give the same numbers, so a repaint
// never resizes the canvas. Pure: the browser's measurements go in, numbers come out.

/** The server's limits on a terminal's size (assertDims in src/server/terminal.ts): outside them it answers 400. */
export const MIN_COLS = 10;
export const MAX_COLS = 400;
export const MIN_ROWS = 4;
export const MAX_ROWS = 120;

export interface CellMetrics {
  /** Cell size in device pixels (whole numbers, at least 1). */
  cellW: number;
  cellH: number;
  /** The device pixel ratio they were measured at. */
  dpr: number;
}

export interface Grid {
  cols: number;
  rows: number;
}

export interface CanvasSize {
  /** Backing store size in device pixels: exactly cols*cellW by rows*cellH. */
  width: number;
  height: number;
  /** The CSS size that maps the backing store 1:1 onto device pixels. */
  cssWidth: number;
  cssHeight: number;
}

const finite = (n: number) => Number.isFinite(n) && n > 0;

/** Cell metrics from the font's measured advance (the width of "M") and line height in CSS pixels. Null when a measurement is unusable. */
export function cellMetrics(advanceCss: number, lineHeightCss: number, dpr: number): CellMetrics | null {
  if (!finite(advanceCss) || !finite(lineHeightCss) || !finite(dpr)) return null;
  return { cellW: Math.max(1, Math.round(advanceCss * dpr)), cellH: Math.max(1, Math.round(lineHeightCss * dpr)), dpr };
}

/**
 * The grid that fits a box of CSS pixels, within the server's limits: more than fits is cut to the maximum; less than
 * the minimum, or a box with no size (a hidden panel is 0x0), is null, so the caller keeps the grid it has rather than
 * report one the server would refuse.
 */
export function gridFor(cssWidth: number, cssHeight: number, metrics: CellMetrics): Grid | null {
  if (!(cssWidth > 0) || !(cssHeight > 0) || !Number.isFinite(cssWidth) || !Number.isFinite(cssHeight)) return null;
  // The box in device pixels; a hair of rounding noise (1.25 * 800 = 1000.0000000000001) must not cost a column.
  const cols = Math.floor(Math.round(cssWidth * metrics.dpr * 1000) / 1000 / metrics.cellW);
  const rows = Math.floor(Math.round(cssHeight * metrics.dpr * 1000) / 1000 / metrics.cellH);
  if (cols < MIN_COLS || rows < MIN_ROWS) return null;
  return { cols: Math.min(cols, MAX_COLS), rows: Math.min(rows, MAX_ROWS) };
}

/** The canvas that draws a grid: whole device pixels in the backing store, the CSS size that shows them 1:1. */
export function canvasSize(grid: Grid, metrics: CellMetrics): CanvasSize {
  const width = grid.cols * metrics.cellW;
  const height = grid.rows * metrics.cellH;
  return { width, height, cssWidth: width / metrics.dpr, cssHeight: height / metrics.dpr };
}
