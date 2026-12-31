// Draws terminal rows onto a Canvas2D. It knows nothing about the engine except the row it is handed (RowCells from
// vt.ts) and the cell size: a row is cleared, its backgrounds and the selection laid down as runs, then each glyph is
// placed on its cell, then underlines and strike-throughs. Every position is a whole device pixel (metrics.ts), so
// glyphs sit on the grid at any display scale. The cursor is not drawn here (it is a CSS element, so moving it
// repaints no row), but the painter remembers what character each cell holds so the cursor can show it inverted.

import { boxArc, boxRects, lineThickness } from "./box-glyphs.js";
import type { CellMetrics } from "./metrics.js";
import type { CellFlags, RowCells } from "./vt.js";

export interface Rgba { r: number; g: number; b: number; a: number }

/** What the painter needs to know about colour: the screen's defaults, and the selection's tint. */
export interface PaintColors {
  foreground: number;
  background: number;
  /** Drawn over the cells a selection covers. */
  selection: Rgba;
}

export interface FontSpec {
  family: string;
  /** Size in CSS pixels. */
  sizeCss: number;
}

export interface FontMeasure {
  /** Advance of "M" in CSS pixels. */
  advance: number;
  /** Ascent and descent in CSS pixels, and the line height the cell uses. */
  ascent: number;
  descent: number;
  lineHeight: number;
}

const cssFont = (spec: FontSpec, sizePx: number, bold: boolean, italic: boolean) => `${italic ? "italic " : ""}${bold ? "bold " : ""}${sizePx}px ${spec.family}`;

/** Measures a font on a scratch canvas (the real one is sized in device pixels and must not be disturbed). */
export function measureFont(spec: FontSpec): FontMeasure {
  const ctx = document.createElement("canvas").getContext("2d") as CanvasRenderingContext2D;
  ctx.font = cssFont(spec, spec.sizeCss, false, false);
  const m = ctx.measureText("M");
  const ascent = m.fontBoundingBoxAscent ?? spec.sizeCss * 0.8;
  const descent = m.fontBoundingBoxDescent ?? spec.sizeCss * 0.25;
  return { advance: m.width, ascent, descent, lineHeight: Math.ceil(ascent + descent) };
}

/** A CSS colour as red, green, blue, alpha (0 to 255 for the first three, 0 to 1 for alpha), by letting the browser parse it. */
export function parseCssColor(css: string): Rgba {
  const ctx = document.createElement("canvas").getContext("2d", { willReadFrequently: true }) as CanvasRenderingContext2D;
  ctx.canvas.width = ctx.canvas.height = 1;
  ctx.fillStyle = "#000";
  ctx.fillStyle = css;
  ctx.fillRect(0, 0, 1, 1);
  const [r = 0, g = 0, b = 0, a = 255] = ctx.getImageData(0, 0, 1, 1).data;
  return { r, g, b, a: a / 255 };
}

const hex = (n: number) => `#${(n & 0xffffff).toString(16).padStart(6, "0")}`;

export class Painter {
  private readonly ctx: CanvasRenderingContext2D;
  private metrics: CellMetrics = { cellW: 8, cellH: 16, dpr: 1 };
  private font: FontSpec = { family: "monospace", sizeCss: 14 };
  private baseline = 12;
  private cols = 0;
  private colors: PaintColors = { foreground: 0xffffff, background: 0x000000, selection: { r: 80, g: 120, b: 200, a: 0.5 } };
  private flags!: CellFlags;
  private chars: string[] = [];
  private glyphs = new Map<number, string>();
  private lastFont = "";
  private lastFill = "";

  constructor(readonly canvas: HTMLCanvasElement) {
    // Opaque: every pixel is painted, so the browser need not composite it with what is behind.
    this.ctx = canvas.getContext("2d", { alpha: false }) as CanvasRenderingContext2D;
  }

  /** New size, font or flags: the canvas is resized (which clears it), so every row must be painted again. */
  configure(grid: { cols: number; rows: number }, metrics: CellMetrics, font: FontSpec, measure: FontMeasure, flags: CellFlags): void {
    this.metrics = metrics;
    this.font = font;
    this.flags = flags;
    this.cols = grid.cols;
    this.canvas.width = grid.cols * metrics.cellW;
    this.canvas.height = grid.rows * metrics.cellH;
    // The glyph's box is centred in the (whole-pixel) cell, its baseline on a whole pixel.
    const content = (measure.ascent + measure.descent) * metrics.dpr;
    this.baseline = Math.round((metrics.cellH - content) / 2 + measure.ascent * metrics.dpr);
    this.chars = new Array<string>(grid.cols * grid.rows).fill("");
    this.lastFont = "";
    this.lastFill = "";
    this.ctx.textBaseline = "alphabetic";
    this.ctx.textAlign = "left";
  }

  setColors(colors: PaintColors): void { this.colors = colors; }

  /** What was drawn in a cell (for the cursor to show inverted), "" for a blank. */
  charAt(x: number, y: number): string { return this.chars[y * this.cols + x] ?? ""; }

  private fill(color: string): void {
    if (color !== this.lastFill) { this.ctx.fillStyle = color; this.lastFill = color; }
  }
  private setFont(bold: boolean, italic: boolean): void {
    const font = cssFont(this.font, this.font.sizeCss * this.metrics.dpr, bold, italic);
    if (font !== this.lastFont) { this.ctx.font = font; this.lastFont = font; }
  }
  private glyph(cp: number): string {
    let g = this.glyphs.get(cp);
    if (g === undefined) {
      g = String.fromCodePoint(cp);
      if (this.glyphs.size < 4096) this.glyphs.set(cp, g);
    }
    return g;
  }

  /** Paints row `y` completely. */
  paintRow(y: number, cells: RowCells): void {
    const { cellW, cellH, dpr } = this.metrics;
    const ctx = this.ctx;
    const f = this.flags;
    const top = y * cellH;
    const defFg = this.colors.foreground;
    const defBg = this.colors.background;
    const cols = Math.min(cells.cols, this.cols);

    // Backgrounds, as runs of one colour.
    this.fill(hex(defBg));
    ctx.fillRect(0, top, this.cols * cellW, cellH);
    const effective = (x: number): { fg: number; bg: number } => {
      const flags = cells.flags[x] as number;
      const fg = cells.fg[x] === -1 ? defFg : (cells.fg[x] as number);
      const bg = cells.bg[x] === -1 ? defBg : (cells.bg[x] as number);
      return flags & f.inverse ? { fg: bg, bg: fg } : { fg, bg };
    };
    for (let x = 0; x < cols;) {
      const { bg } = effective(x);
      let end = x + 1;
      while (end < cols && effective(end).bg === bg) end++;
      if (bg !== defBg) { this.fill(hex(bg)); ctx.fillRect(x * cellW, top, (end - x) * cellW, cellH); }
      x = end;
    }
    // The selection's tint over the cells it covers.
    const sel = this.colors.selection;
    for (let x = 0; x < cols;) {
      if (!cells.selected[x]) { x++; continue; }
      let end = x + 1;
      while (end < cols && cells.selected[end]) end++;
      this.fill(`rgba(${sel.r},${sel.g},${sel.b},${sel.a})`);
      ctx.fillRect(x * cellW, top, (end - x) * cellW, cellH);
      x = end;
    }

    // Glyphs.
    const base = y * this.cols;
    for (let x = 0; x < cols; x++) {
      const cp = cells.codepoint[x] as number;
      const flags = cells.flags[x] as number;
      const wide = cells.wide[x] as number;
      const text = cp === 0 || wide >= 2 ? "" : (cells.graphemes.get(x) ?? this.glyph(cp));
      this.chars[base + x] = text === " " ? "" : text;
      const { fg } = effective(x);
      if (text !== "" && text !== " " && !(flags & f.invisible)) {
        if (flags & f.faint) ctx.globalAlpha = 0.6;
        // Lines and blocks are rectangles that run to the cell's edges, so a border joins between rows whatever the font does.
        const boxed = cp >= 0x2500 && cp <= 0x259f && !cells.graphemes.has(x);
        const rects = boxed ? boxRects(cp, cellW, cellH, lineThickness(dpr)) : null;
        const arc = boxed && !rects ? boxArc(cp, cellW, cellH, lineThickness(dpr)) : null;
        if (arc) {
          // A rounded corner: a quarter arc from edge middle to edge middle, clipped to the cell so nothing bleeds.
          ctx.save();
          ctx.beginPath();
          ctx.rect(x * cellW, top, cellW, cellH);
          ctx.clip();
          ctx.strokeStyle = hex(fg);
          ctx.lineWidth = arc.lineWidth;
          ctx.beginPath();
          ctx.ellipse(x * cellW + arc.cx, top + arc.cy, arc.rx, arc.ry, 0, arc.start, arc.end, arc.anticlockwise);
          ctx.stroke();
          ctx.restore();
        } else if (rects) {
          this.fill(hex(fg));
          const faint = flags & f.faint ? 0.6 : 1;
          for (const [rx, ry, rw, rh, alpha] of rects) {
            ctx.globalAlpha = (alpha ?? 1) * faint;
            ctx.fillRect(x * cellW + rx, top + ry, rw, rh);
          }
          ctx.globalAlpha = 1;
        } else {
          this.setFont((flags & f.bold) !== 0, (flags & f.italic) !== 0);
          this.fill(hex(fg));
          ctx.fillText(text, x * cellW, top + this.baseline);
        }
        if (flags & f.faint) ctx.globalAlpha = 1;
      }
      // Lines: underline (single, double, curly, dotted, dashed), strike-through and overline across the whole cell.
      const underline = (flags >> f.underlineShift) & f.underlineMask;
      if (underline !== 0 || flags & (f.strikethrough | f.overline)) {
        const thick = Math.max(1, Math.round(dpr));
        this.fill(hex(fg));
        const left = x * cellW;
        const width = (wide === 1 ? 2 : 1) * cellW;
        if (underline !== 0) {
          const at = Math.min(top + cellH - thick, top + this.baseline + Math.max(1, Math.round(dpr * 1.5)));
          if (underline === 2) {
            ctx.fillRect(left, at - thick * 2, width, thick);
            ctx.fillRect(left, at, width, thick);
          } else if (underline === 3) {
            for (let i = 0; i < width; i += thick * 2) ctx.fillRect(left + i, at - ((i / (thick * 2)) % 2 === 0 ? 0 : thick), thick * 2, thick);
          } else if (underline === 4) {
            for (let i = 0; i < width; i += thick * 2) ctx.fillRect(left + i, at, thick, thick);
          } else if (underline === 5) {
            for (let i = 0; i < width; i += thick * 4) ctx.fillRect(left + i, at, thick * 3, thick);
          } else ctx.fillRect(left, at, width, thick);
        }
        if (flags & f.strikethrough) ctx.fillRect(left, top + Math.round(cellH / 2), width, thick);
        if (flags & f.overline) ctx.fillRect(left, top, width, thick);
      }
    }
  }

  /** The whole canvas in one colour (before the first rows arrive, or after a theme change that repaints all). */
  clear(): void {
    this.fill(hex(this.colors.background));
    this.ctx.fillRect(0, 0, this.canvas.width, this.canvas.height);
  }
}
