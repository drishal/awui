// The start screen's hairline sheet, as pure drawing: where its lines are at a moment, and one frame of it painted
// on a 2-D canvas. It is drawn, not animated in CSS, for two measured reasons. A 1px line that a compositor slides
// by a fraction of a pixel is resampled by Chromium (it flickers between one sharp pixel and two faint ones, so the
// grid reads as uneven) and snapped to whole pixels by Firefox (a 6 px/s drift becomes six ticks a second). Here
// every line is a soft stroke whose total ink is the same wherever it falls, and every line shares one phase, so
// the sheet moves smoothly and evenly in both. The soft edge of the window is baked into the frame too (the CSS
// mask this replaces rebuilt a render surface for it on every composited frame).

/** The window is square, 288px: the mark sits in the middle of a cell, 12 cells across. */
export const SHEET_SIZE = 288;
/** One cell of the sheet. A whole cell of travel is the loop, so its seam is invisible. */
export const CELL = 24;
/** How fast the sheet travels, in pixels a second along each axis. */
export const SPEED = 6;
/** A line's width and the share of the colour's alpha it keeps: 1.5px at 70% is the ink of the old 1px hairline. */
const LINE_WIDTH = 1.5;
const LINE_ALPHA = 0.7;

/** How far the sheet has travelled `ms` into its run, wrapped to one cell. */
export function sheetOffset(ms: number): number {
  const travelled = (Math.max(0, ms) / 1000) * SPEED;
  return travelled % CELL;
}

/** The centres of the lines along one axis for a given offset: half a cell in, so the glyph sits mid-cell. */
export function linePositions(offset: number, size: number = SHEET_SIZE): number[] {
  const out: number[] = [];
  for (let at = CELL / 2 - CELL + offset; at <= size + CELL; at += CELL) out.push(at);
  return out;
}

/**
 * Paint one frame into `ctx`, whose pixel ratio is already applied (it draws in CSS pixels). `color` is any colour
 * the canvas accepts, its own alpha included. The window's fade is the old mask: an ellipse 60% of the width by 50%
 * of the height centred a little above the middle, solid out to a fifth of its radius and gone by 62%.
 */
export function drawSheet(ctx: CanvasRenderingContext2D, offset: number, color: string, size: number = SHEET_SIZE): void {
  ctx.clearRect(0, 0, size, size);
  ctx.save();
  ctx.globalCompositeOperation = "source-over";
  ctx.fillStyle = color;
  ctx.globalAlpha = LINE_ALPHA;
  for (const at of linePositions(offset, size)) {
    ctx.fillRect(at - LINE_WIDTH / 2, 0, LINE_WIDTH, size);
    ctx.fillRect(0, at - LINE_WIDTH / 2, size, LINE_WIDTH);
  }
  ctx.globalAlpha = 1;
  // Keep only what the window lets through.
  ctx.globalCompositeOperation = "destination-in";
  ctx.translate(size * 0.5, size * 0.38);
  ctx.scale(size * 0.6, size * 0.5);
  const fade = ctx.createRadialGradient(0, 0, 0, 0, 0, 1);
  fade.addColorStop(0, "rgba(0,0,0,1)");
  fade.addColorStop(0.2, "rgba(0,0,0,1)");
  fade.addColorStop(0.62, "rgba(0,0,0,0)");
  fade.addColorStop(1, "rgba(0,0,0,0)");
  ctx.fillStyle = fade;
  ctx.fillRect(-1, -1, 2, 2);
  ctx.restore();
}
