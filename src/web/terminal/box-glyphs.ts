// Box-drawing and block characters (U+2500 to U+259F) drawn as rectangles, not taken from the font. A font's lines are
// often a pixel short of the cell, so a TUI's border (htop, tmux, a dialog) shows gaps between rows; drawn as rectangles
// that run to the cell's edges, with whole-pixel thickness, they always join. Pure geometry: a cell size in device pixels
// goes in, a list of rectangles comes out, or null for a character the font should draw: dashed lines, diagonals, and
// everything with a double line in it (a double line's joins differ at every corner and tee, and half of them drawn
// here and half by the font would not meet, so a double border is the font's throughout).

/** A rectangle in the cell, in device pixels, with the opacity to fill it at (1 unless a shade). */
export type BoxRect = [x: number, y: number, w: number, h: number, alpha?: number];

// One entry per character of U+2500..U+257F: the weight of its left, right, up and down arms, 0 none, 1 light, 2 heavy,
// (3, double, is never used here); 9999 means the font draws it. Generated from the Unicode character names (rounded corners count as light corners).
const LINES =
  "11002200001100229999999999999999" +
  "99999999999999990101020101020202" +
  "10012001100220020110021001200220" +
  "10102010102020200111021101210112" +
  "01220221021202221011201110211012" +
  "10222021201220221101210112012201" +
  "11022102120222021110211012102210" +
  "11202120122022201111211112112211" +
  "11211112112221211221211212122221" +
  "22122122122222229999999999999999" +
  "99999999999999999999999999999999" +
  "99999999999999999999999999999999" +
  "99999999999999999999999999999999" +
  "99999999999999999999010110011010" +
  "01109999999999991000001001000001" +
  "20000020020000021200001221000021";

/** Light line thickness in device pixels for a display scale: a hairline of one CSS pixel, never under one device pixel. */
export function lineThickness(dpr: number): number {
  return Math.max(1, Math.round(dpr));
}

/** The rectangles that draw `cp` in a cell of `cellW` x `cellH` device pixels, or null when the font should (or `boxArc` draws it). */
export function boxRects(cp: number, cellW: number, cellH: number, light: number): BoxRect[] | null {
  if (cp >= 0x256d && cp <= 0x2570) return null; // the rounded corners are arcs
  if (cp >= 0x2500 && cp <= 0x257f) return lineRects(LINES.slice((cp - 0x2500) * 4, (cp - 0x2500) * 4 + 4), cellW, cellH, light);
  if (cp >= 0x2580 && cp <= 0x259f) return blockRects(cp, cellW, cellH);
  return null;
}

/** The width of the band an arm of this weight takes across the cell (a double line is two strokes and the gap between). */
const band = (weight: number, light: number) => (weight === 0 ? 0 : weight === 3 ? 3 * light : weight === 2 ? 2 * light : light);

function lineRects(code: string, cellW: number, cellH: number, light: number): BoxRect[] | null {
  if (code === "9999") return null;
  const [l, r, u, d] = [...code].map(Number) as [number, number, number, number];
  const vw = Math.max(band(u, light), band(d, light));
  const hh = Math.max(band(l, light), band(r, light));
  // The crossing's box: where the vertical and the horizontal bands meet, centred in the cell on whole pixels.
  const cx = Math.floor((cellW - vw) / 2);
  const cy = Math.floor((cellH - hh) / 2);
  const out: BoxRect[] = [];
  // Strokes of one arm across its band: one stroke (light, heavy) or two (double: outer strokes with a gap).
  const strokes = (weight: number, bandSize: number, start: number): Array<[number, number]> => {
    const w = band(weight, light);
    const at = start + Math.floor((bandSize - w) / 2);
    return weight === 3 ? [[at, light], [at + 2 * light, light]] : [[at, w]];
  };
  // Horizontal arms: from the cell edge to the far side of the vertical band (so a corner is solid). With no vertical
  // band the two arms meet in the middle, and two arms of one weight are one line, edge to edge.
  const horizontal = (weight: number, left: boolean) => {
    if (weight === 0) return;
    const mid = Math.floor(cellW / 2);
    let x0: number;
    let x1: number;
    if (vw > 0) [x0, x1] = left ? [0, cx + vw] : [cx, cellW];
    else if (l === r) [x0, x1] = left ? [0, cellW] : [0, 0];
    else [x0, x1] = left ? [0, mid] : [mid, cellW];
    if (x1 <= x0) return;
    for (const [y, h] of strokes(weight, hh, cy)) out.push([x0, y, x1 - x0, h]);
  };
  const vertical = (weight: number, up: boolean) => {
    if (weight === 0) return;
    const mid = Math.floor(cellH / 2);
    let y0: number;
    let y1: number;
    if (hh > 0) [y0, y1] = up ? [0, cy + hh] : [cy, cellH];
    else if (u === d) [y0, y1] = up ? [0, cellH] : [0, 0];
    else [y0, y1] = up ? [0, mid] : [mid, cellH];
    if (y1 <= y0) return;
    for (const [x, w] of strokes(weight, vw, cx)) out.push([x, y0, w, y1 - y0]);
  };
  horizontal(l, true);
  horizontal(r, false);
  vertical(u, true);
  vertical(d, false);
  return out;
}

function blockRects(cp: number, w: number, h: number): BoxRect[] | null {
  const halfW = Math.round(w / 2);
  const halfH = Math.round(h / 2);
  const eighthsH = (n: number) => Math.round((h * n) / 8);
  const eighthsW = (n: number) => Math.round((w * n) / 8);
  if (cp === 0x2580) return [[0, 0, w, halfH]];
  if (cp >= 0x2581 && cp <= 0x2587) { const bar = eighthsH(cp - 0x2580); return [[0, h - bar, w, bar]]; }
  if (cp === 0x2588) return [[0, 0, w, h]];
  if (cp >= 0x2589 && cp <= 0x258f) return [[0, 0, eighthsW(0x2590 - cp), h]];
  if (cp === 0x2590) return [[w - halfW, 0, halfW, h]];
  if (cp >= 0x2591 && cp <= 0x2593) return [[0, 0, w, h, (cp - 0x2590) / 4]];
  if (cp === 0x2594) return [[0, 0, w, eighthsH(1)]];
  if (cp === 0x2595) return [[w - eighthsW(1), 0, eighthsW(1), h]];
  // Quadrants U+2596..U+259F: which of upper-left, upper-right, lower-left, lower-right are filled.
  const quadrants: Record<number, string> = { 0x2596: "..x.", 0x2597: "...x", 0x2598: "x...", 0x2599: "x.xx", 0x259a: "x..x", 0x259b: "xxx.", 0x259c: "xx.x", 0x259d: ".x..", 0x259e: ".xx.", 0x259f: ".xxx" };
  const q = quadrants[cp];
  if (q === undefined) return null;
  const out: BoxRect[] = [];
  if (q[0] === "x") out.push([0, 0, halfW, halfH]);
  if (q[1] === "x") out.push([halfW, 0, w - halfW, halfH]);
  if (q[2] === "x") out.push([0, halfH, halfW, h - halfH]);
  if (q[3] === "x") out.push([halfW, halfH, w - halfW, h - halfH]);
  return out;
}

/** A quarter of an ellipse to stroke with `lineWidth`: ctx.ellipse(cx, cy, rx, ry, 0, start, end, anticlockwise). */
export interface BoxArc {
  cx: number;
  cy: number;
  rx: number;
  ry: number;
  start: number;
  end: number;
  anticlockwise: boolean;
  lineWidth: number;
}

/**
 * A rounded corner (U+256D to U+2570) as a quarter arc, or null for any other character. It runs from the middle of the
 * cell's vertical edge to the middle of its horizontal one, where the neighbouring cells' straight lines (drawn by
 * boxRects, centred the same way) meet it, so a rounded box is one unbroken line. The endpoints sit on the lines' centres
 * (a whole-pixel stroke is centred half a pixel in), and the stroke is the light line's thickness. The ellipse is
 * centred on the cell's far corner, so the curve bulges toward the cell's outside corner, as ╭ does.
 */
export function boxArc(cp: number, cellW: number, cellH: number, light: number): BoxArc | null {
  if (cp < 0x256d || cp > 0x2570) return null;
  // ╭ down and right, ╮ down and left, ╯ up and left, ╰ up and right.
  const down = cp === 0x256d || cp === 0x256e;
  const right = cp === 0x256d || cp === 0x2570;
  const midX = Math.floor((cellW - light) / 2) + light / 2;
  const midY = Math.floor((cellH - light) / 2) + light / 2;
  const cx = right ? cellW : 0;
  const cy = down ? cellH : 0;
  const rx = Math.abs(cx - midX);
  const ry = Math.abs(cy - midY);
  // Parametric angles of the two endpoints: the vertical edge's (midX, cy-edge) and the horizontal edge's (cx-edge, midY).
  const start = Math.atan2(0, midX - cx);
  const end = Math.atan2(midY - cy, 0);
  let sweep = end - start;
  while (sweep > Math.PI) sweep -= 2 * Math.PI;
  while (sweep <= -Math.PI) sweep += 2 * Math.PI;
  return { cx, cy, rx, ry, start, end, anticlockwise: sweep < 0, lineWidth: light };
}
