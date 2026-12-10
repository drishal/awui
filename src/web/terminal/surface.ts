// The terminal on screen: the engine (vt.ts), a canvas it is painted on, and everything a person does to it. It owns
// four elements inside the frame's root: the canvas, a cursor element, a hidden textarea that takes the keyboard (and
// the input method's composition, and the paste event), and a visually hidden <pre> holding the screen's text for
// assistive technology and tests. It reports upward in two ways only: bytes for the shell (typing, pastes, mouse and
// focus reports, the terminal's own replies to queries) and the grid's size when it changes.
//
// Costs, by design: nothing runs when nothing changes. Output, a resize, a scroll, a selection or a focus change asks the
// scheduler for one frame (frame-scheduler.ts), which repaints only the rows the engine marks dirty. The cursor blinks
// with a CSS animation. There is no timer or animation loop while idle; the screen-text mirror is refreshed by a
// timeout started by a change, at most every 250 ms.

import { canvasSize, cellMetrics, gridFor, type CellMetrics, type Grid } from "./metrics.js";
import { FrameScheduler } from "./frame-scheduler.js";
import { decideKey } from "./keys.js";
import { Painter, measureFont, parseCssColor, type FontMeasure, type FontSpec, type PaintColors, type Rgba } from "./painter.js";
import { pastedText, pasteBytes } from "./paste.js";
import { cellAt, ClickCounter, WheelRows } from "./pointer.js";
import { type MouseButtonName, type Terminal, type Vt } from "./vt.js";

/** The colours the frame is given (CSS colour strings, as the app's theme resolves them). */
export interface SurfaceTheme {
  background: string;
  foreground: string;
  cursor: string;
  cursorAccent: string;
  selectionBackground: string;
}

export interface SurfaceOptions {
  root: HTMLElement;
  vt: Vt;
  theme: SurfaceTheme;
  /** Bytes for the shell: keys, pastes, mouse and focus reports, the terminal's replies. */
  onInput: (bytes: Uint8Array) => void;
  /** The grid changed size (after the frame's first fit). */
  onGrid: (grid: Grid) => void;
  onTitle?: (title: string) => void;
  /** Whether Option on a Mac is Alt. Decided once by the caller; the engine and the key rules both get it. */
  optionAsAlt: boolean;
  mac: boolean;
  fontFamily?: string;
  fontSize?: number;
}

const PADDING = 6;
const DEFAULT_GRID: Grid = { cols: 80, rows: 24 };
const MIRROR_EVERY_MS = 250;
/** A paste larger than this is refused rather than typed into the shell for minutes. */
const PASTE_MAX_CHARS = 512 * 1024;
const FONT_FAMILY = 'ui-monospace, "SF Mono", Menlo, Consolas, "DejaVu Sans Mono", "Liberation Mono", monospace';

const encoder = new TextEncoder();

export class TerminalSurface {
  private readonly canvas = document.createElement("canvas");
  private readonly cursorEl = document.createElement("div");
  private readonly input = document.createElement("textarea");
  private readonly mirror = document.createElement("pre");
  private readonly notice = document.createElement("div");
  private readonly painter = new Painter(this.canvas);
  private readonly scheduler: FrameScheduler;
  private readonly clicks = new ClickCounter();
  private readonly wheel = new WheelRows();
  private readonly cleanup: Array<() => void> = [];
  private font: FontSpec;
  private measure!: FontMeasure;
  private metrics!: CellMetrics;
  private term!: Terminal;
  private gridNow: Grid = DEFAULT_GRID;
  private dpr = window.devicePixelRatio || 1;
  private theme: SurfaceTheme;
  private paintColors!: PaintColors;
  private cursorAccent = 0;
  private cursorColor = 0;
  private forceFull = true;
  private focused = false;
  private visibleBox = true;
  private composing = false;
  private selecting: { anchor: { x: number; y: number }; dragged: boolean } | null = null;
  private mouseButton: MouseButtonName | null = null;
  private mirrorText = "";
  private mirrorAt = 0;
  private mirrorTimer: number | null = null;
  private noticeTimer: number | null = null;
  private disposed = false;
  private muteReplies = false;

  private constructor(private readonly opts: SurfaceOptions) {
    this.theme = opts.theme;
    this.font = { family: opts.fontFamily ?? FONT_FAMILY, sizeCss: opts.fontSize ?? 14 };
    this.scheduler = new FrameScheduler(() => this.paint(), { requestFrame: (cb) => requestAnimationFrame(cb), cancelFrame: (h) => cancelAnimationFrame(h) });
  }

  /** Builds the surface once its font is available, so the first measurement is the real one. */
  static async create(options: SurfaceOptions): Promise<TerminalSurface> {
    const surface = new TerminalSurface(options);
    try { await document.fonts.load(`${surface.font.sizeCss}px ${surface.font.family}`); } catch { /* a missing face falls back to the generic family */ }
    surface.build();
    return surface;
  }

  /** Draws with another font stack (the app's `--font-mono` changed): load it, measure the new cell, and refit the grid. */
  async setFontFamily(family: string): Promise<void> {
    if (family === "" || family === this.font.family) return;
    this.font = { family, sizeCss: this.font.sizeCss };
    try { await document.fonts.load(`${this.font.sizeCss}px ${family}`); } catch { /* a missing face falls back to the generic family */ }
    this.remeasure();
    this.fit(true);
  }

  get grid(): Grid { return this.gridNow; }
  get terminal(): Terminal { return this.term; }

  // -- construction -----------------------------------------------------------------------------------------------

  private build(): void {
    const { root } = this.opts;
    root.classList.add("term-root");
    this.canvas.className = "term-canvas";
    this.cursorEl.className = "term-cursor";
    this.cursorEl.setAttribute("aria-hidden", "true");
    this.input.className = "term-input";
    this.input.setAttribute("aria-label", "Terminal input");
    this.input.setAttribute("autocapitalize", "off");
    this.input.setAttribute("autocomplete", "off");
    this.input.setAttribute("autocorrect", "off");
    this.input.spellcheck = false;
    this.mirror.className = "term-text";
    this.mirror.setAttribute("role", "log");
    this.mirror.setAttribute("aria-label", "Terminal screen");
    this.mirror.setAttribute("aria-live", "off");
    this.notice.className = "term-notice";
    this.notice.setAttribute("role", "status");
    root.replaceChildren(this.canvas, this.cursorEl, this.input, this.mirror, this.notice);

    this.applyTheme(this.theme);
    this.remeasure();
    this.term = this.makeTerminal(DEFAULT_GRID);
    this.fit(true);
    this.listen();
    this.scheduler.request();
  }

  private makeTerminal(grid: Grid): Terminal {
    const { vt } = this.opts;
    const term = vt.createTerminal({
      cols: grid.cols, rows: grid.rows, cellWidthPx: this.metrics.cellW, cellHeightPx: this.metrics.cellH, optionAsAlt: this.opts.optionAsAlt,
      onReply: (bytes) => { if (!this.muteReplies) this.opts.onInput(bytes); },
      onTitle: (title) => { document.title = title === "" ? "Terminal" : title; this.opts.onTitle?.(title); },
      theme: { foreground: this.rgb(this.theme.foreground), background: this.rgb(this.theme.background), cursor: this.rgb(this.theme.cursor) },
    });
    return term;
  }

  private rgb(css: string): number {
    const c = parseCssColor(css);
    return (c.r << 16) | (c.g << 8) | c.b;
  }

  private applyTheme(theme: SurfaceTheme): void {
    this.theme = theme;
    const fg = this.rgb(theme.foreground);
    const bg = this.rgb(theme.background);
    const selection: Rgba = parseCssColor(theme.selectionBackground);
    this.paintColors = { foreground: fg, background: bg, selection };
    this.cursorColor = this.rgb(theme.cursor);
    this.cursorAccent = this.rgb(theme.cursorAccent);
    this.opts.root.style.background = theme.background;
    // The notices over the screen use the theme's own colours (this frame has none of the app's tokens).
    this.opts.root.style.setProperty("--term-fg", theme.foreground);
    this.opts.root.style.setProperty("--term-bg", theme.background);
    this.painter.setColors(this.paintColors);
  }

  /** A theme change from the app (a light/dark switch): the engine reports the new colours, everything is repainted. */
  setTheme(theme: SurfaceTheme): void {
    this.applyTheme(theme);
    this.term.setTheme({ foreground: this.paintColors.foreground, background: this.paintColors.background, cursor: this.cursorColor });
    this.invalidate();
  }

  /** A fresh engine terminal at the current size: the same surface, a new session. */
  reset(): void {
    this.term.dispose();
    this.term = this.makeTerminal(this.gridNow);
    this.selecting = null;
    this.invalidate();
  }

  focus(): void { this.input.focus({ preventScroll: true }); }

  // -- output -----------------------------------------------------------------------------------------------------

  /**
   * Output from the shell. `replay` marks output the screen has been told before (a reconnect's replay): it is drawn,
   * but what the terminal would answer to the queries in it is dropped, since the shell has had those answers.
   */
  write(data: string | Uint8Array, options: { replay?: boolean } = {}): void {
    if (this.disposed) return;
    this.muteReplies = options.replay === true;
    try { this.term.write(data); } finally { this.muteReplies = false; }
    this.scheduler.request();
  }

  private invalidate(): void {
    this.forceFull = true;
    this.scheduler.request();
  }

  // -- size and metrics -------------------------------------------------------------------------------------------

  private remeasure(): void {
    this.dpr = window.devicePixelRatio || 1;
    this.measure = measureFont(this.font);
    this.metrics = cellMetrics(this.measure.advance, this.measure.lineHeight, this.dpr) ?? { cellW: 8, cellH: 16, dpr: this.dpr };
  }

  /**
   * Fits the grid to the box, if the box has a usable size: a hidden (0x0) frame, or one below the server's minimum,
   * keeps the grid it has. Reports a changed grid. Returns the current grid.
   */
  fit(force = false): Grid {
    const root = this.opts.root;
    const next = gridFor(root.clientWidth - 2 * PADDING, root.clientHeight - 2 * PADDING, this.metrics);
    this.visibleBox = root.clientWidth > 0 && root.clientHeight > 0;
    this.scheduler.setVisible(this.visibleBox && !document.hidden);
    const same = next === null || (next.cols === this.gridNow.cols && next.rows === this.gridNow.rows);
    if (same && !force) return this.gridNow;
    const grid = next ?? this.gridNow;
    const changed = grid.cols !== this.gridNow.cols || grid.rows !== this.gridNow.rows;
    this.gridNow = grid;
    if (this.term) this.term.resize(grid.cols, grid.rows, this.metrics.cellW, this.metrics.cellH);
    this.layout();
    this.invalidate();
    if (changed && this.term) this.opts.onGrid(grid);
    return grid;
  }

  /** The canvas for the grid: whole device pixels, its origin on a whole device pixel too. */
  private layout(): void {
    const size = canvasSize(this.gridNow, this.metrics);
    this.painter.configure(this.gridNow, this.metrics, this.font, this.measure, this.opts.vt.cellFlags);
    this.painter.setColors(this.paintColors);
    const origin = Math.round(PADDING * this.dpr) / this.dpr;
    this.canvas.style.left = `${origin}px`;
    this.canvas.style.top = `${origin}px`;
    this.canvas.style.width = `${size.cssWidth}px`;
    this.canvas.style.height = `${size.cssHeight}px`;
    this.cursorEl.style.font = `${this.font.sizeCss}px ${this.font.family}`;
    this.cursorEl.style.lineHeight = `${this.metrics.cellH / this.dpr}px`;
    this.forceFull = true;
  }

  // -- painting ---------------------------------------------------------------------------------------------------

  private paint(): void {
    if (this.disposed) return;
    const state = this.term.update();
    const all = this.forceFull || state === "full";
    if (all || state === "partial") {
      this.term.forEachRow((y, cells) => this.painter.paintRow(y, cells), all);
      this.term.clean();
    }
    this.forceFull = false;
    this.placeCursor();
    this.scheduleMirror();
  }

  private placeCursor(): void {
    const c = this.term.cursor();
    const el = this.cursorEl;
    const show = c.visible && c.inViewport && this.visibleBox;
    el.style.display = show ? "block" : "none";
    if (!show) return;
    const { cellW, cellH, dpr } = this.metrics;
    const origin = Math.round(PADDING * dpr) / dpr;
    const w = (c.wideTail ? 2 : 1) * cellW / dpr;
    const left = origin + (c.wideTail ? c.x - 1 : c.x) * cellW / dpr;
    const top = origin + c.y * cellH / dpr;
    const style = this.focused ? c.style : "hollow";
    const thick = Math.max(1, Math.round(dpr)) / dpr;
    el.style.left = `${left}px`;
    el.style.top = `${top}px`;
    el.style.width = `${w}px`;
    el.style.height = `${cellH / dpr}px`;
    el.dataset.style = style;
    el.style.setProperty("--cursor", this.css(this.cursorColor));
    el.style.setProperty("--cursor-text", this.css(this.cursorAccent));
    el.style.setProperty("--cursor-thick", `${thick}px`);
    // A block shows the character under it, inverted; the rest leave the character to the canvas.
    el.textContent = style === "block" ? this.painter.charAt(c.wideTail ? c.x - 1 : c.x, c.y) : "";
    el.classList.toggle("is-blinking", c.blinking && this.focused);
    // The input method's candidate window follows the cursor.
    this.input.style.left = `${left}px`;
    this.input.style.top = `${top}px`;
    this.input.style.height = `${cellH / dpr}px`;
  }

  private css(rgb: number): string { return `#${rgb.toString(16).padStart(6, "0")}`; }

  /** The visible screen as text, for assistive technology and tests; refreshed at most every 250 ms, and only when it differs. */
  private scheduleMirror(): void {
    if (this.mirrorTimer !== null) return;
    const wait = Math.max(0, this.mirrorAt + MIRROR_EVERY_MS - performance.now());
    this.mirrorTimer = window.setTimeout(() => {
      this.mirrorTimer = null;
      if (this.disposed) return;
      this.mirrorAt = performance.now();
      const text = this.term.text("viewport");
      if (text !== this.mirrorText) { this.mirrorText = text; this.mirror.textContent = text; }
    }, wait);
  }

  // -- events -----------------------------------------------------------------------------------------------------

  private on<K extends keyof HTMLElementEventMap>(target: HTMLElement, type: K, handler: (event: HTMLElementEventMap[K]) => void, options?: AddEventListenerOptions): void {
    target.addEventListener(type, handler as EventListener, options);
    this.cleanup.push(() => target.removeEventListener(type, handler as EventListener, options));
  }

  private listen(): void {
    const root = this.opts.root;
    const input = this.input;
    const resize = new ResizeObserver(() => { if (root.clientWidth > 0 && root.clientHeight > 0) this.fit(); else this.scheduler.setVisible(false); });
    resize.observe(root);
    const visible = new IntersectionObserver((entries) => {
      const entry = entries.at(-1);
      if (entry) this.scheduler.setVisible(entry.isIntersecting && !document.hidden && root.clientWidth > 0);
    });
    visible.observe(root);
    const onVisibility = () => { this.scheduler.setVisible(!document.hidden && root.clientWidth > 0); if (!document.hidden) this.invalidate(); };
    document.addEventListener("visibilitychange", onVisibility);
    this.cleanup.push(() => { resize.disconnect(); visible.disconnect(); document.removeEventListener("visibilitychange", onVisibility); });

    // The display's scale changes (the window moved to another monitor, page zoom): a new media query for the new ratio.
    let media: MediaQueryList | null = null;
    const watchScale = () => {
      media?.removeEventListener("change", onScale);
      media = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
      media.addEventListener("change", onScale);
    };
    const onScale = () => { this.remeasure(); watchScale(); this.fit(true); };
    watchScale();
    this.cleanup.push(() => media?.removeEventListener("change", onScale));
    // A web font arriving after the first measurement changes the cell.
    const onFonts = () => { const before = this.metrics; this.remeasure(); if (before.cellW !== this.metrics.cellW || before.cellH !== this.metrics.cellH) this.fit(true); };
    document.fonts.addEventListener("loadingdone", onFonts);
    this.cleanup.push(() => document.fonts.removeEventListener("loadingdone", onFonts));

    // Keyboard.
    this.on(input, "keydown", (e) => this.key(e));
    this.on(input, "keyup", (e) => this.key(e));
    this.on(input, "paste", (e) => this.paste(e));
    this.on(input, "compositionstart", () => { this.composing = true; });
    this.on(input, "compositionend", (e) => {
      this.composing = false;
      const text = e.data;
      input.value = "";
      if (text) this.send(encoder.encode(text));
    });
    // Text that arrives without a key we handled (a virtual keyboard, a dead key's result in a browser that does not compose it).
    this.on(input, "input", () => {
      if (this.composing) return;
      const text = input.value;
      input.value = "";
      if (text) this.send(encoder.encode(text));
    });
    this.on(input, "focus", () => this.setFocus(true));
    this.on(input, "blur", () => this.setFocus(false));

    // Pointer.
    this.on(root, "pointerdown", (e) => this.pointerDown(e));
    this.on(root, "pointermove", (e) => this.pointerMove(e));
    this.on(root, "pointerup", (e) => this.pointerUp(e));
    this.on(root, "pointercancel", (e) => this.pointerUp(e));
    this.on(root, "lostpointercapture", () => this.endPointer());
    this.on(root, "wheel", (e) => this.onWheel(e), { passive: false });
  }

  private setFocus(focused: boolean): void {
    this.focused = focused;
    if (!focused) this.endPointer();
    const report = this.term.encodeFocus(focused);
    if (report.length > 0) this.opts.onInput(report);
    this.invalidate();
  }

  private send(bytes: Uint8Array): void {
    // Typing returns to the bottom and ends a selection, as in any terminal.
    const bar = this.term.scrollbar();
    if (bar.offset + bar.len < bar.total) { this.term.scroll("bottom"); this.invalidate(); }
    if (this.term.hasSelection) { this.term.clearSelection(); this.invalidate(); }
    this.opts.onInput(bytes);
  }

  private key(e: KeyboardEvent): void {
    if (this.composing) return;
    const decision = decideKey(e, (input) => this.term.encodeKey(input), { mac: this.opts.mac, optionAsAlt: this.opts.optionAsAlt });
    if (decision.preventDefault) e.preventDefault();
    if (decision.action === "send") {
      this.restartBlink();
      this.send(decision.bytes);
    } else if (decision.action === "copy") void this.copy();
  }

  private restartBlink(): void {
    // A key press makes the cursor solid again, and the blink starts over.
    this.cursorEl.style.animation = "none";
    void this.cursorEl.offsetWidth;
    this.cursorEl.style.animation = "";
  }

  /** The selection to the clipboard: the async API, and the old command where the frame is not allowed the former. */
  private async copy(): Promise<void> {
    const text = this.term.selectionText();
    if (text === "") return;
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const scratch = document.createElement("textarea");
      scratch.value = text;
      scratch.setAttribute("readonly", "");
      scratch.className = "term-input";
      document.body.append(scratch);
      scratch.select();
      try { document.execCommand("copy"); } finally { scratch.remove(); this.focus(); }
    }
  }

  private paste(e: ClipboardEvent): void {
    e.preventDefault();
    const text = pastedText(e.clipboardData);
    if (text === null) return;
    if (text.length > PASTE_MAX_CHARS) {
      this.say(`Paste is too large (${Math.round(text.length / 1024)} KB, the limit is ${PASTE_MAX_CHARS / 1024} KB): nothing was sent.`);
      return;
    }
    const bytes = pasteBytes(text, this.term);
    if (bytes) this.send(bytes);
  }

  /** A short notice drawn over the terminal (it is also announced: it is a status region). */
  private say(text: string): void {
    this.notice.textContent = text;
    this.notice.classList.add("is-shown");
    if (this.noticeTimer !== null) clearTimeout(this.noticeTimer);
    this.noticeTimer = window.setTimeout(() => { this.notice.classList.remove("is-shown"); this.noticeTimer = null; }, 5000);
  }

  // -- pointer ----------------------------------------------------------------------------------------------------

  private pointerCell(e: PointerEvent): { x: number; y: number; xDev: number; yDev: number } {
    const rect = this.canvas.getBoundingClientRect();
    const xDev = (e.clientX - rect.left) * this.dpr;
    const yDev = (e.clientY - rect.top) * this.dpr;
    return { ...cellAt(xDev, yDev, this.gridNow, this.metrics), xDev, yDev };
  }

  private buttonName(button: number): MouseButtonName | null { return button === 0 ? "left" : button === 1 ? "middle" : button === 2 ? "right" : null; }

  private pointerDown(e: PointerEvent): void {
    this.focus();
    // Shift hands the pointer back to the terminal's own selection, as in every terminal that tracks the mouse.
    const reporting = this.term.mouseTracking && !e.shiftKey;
    const p = this.pointerCell(e);
    if (reporting) {
      const name = this.buttonName(e.button);
      if (name === null) return;
      e.preventDefault();
      this.opts.root.setPointerCapture(e.pointerId);
      this.mouseButton = name;
      const bytes = this.term.encodeMouse({ action: "press", button: name, x: p.xDev, y: p.yDev, mods: this.mods(e) });
      if (bytes.length > 0) this.opts.onInput(bytes);
      return;
    }
    if (e.button !== 0) return;
    e.preventDefault();
    this.opts.root.setPointerCapture(e.pointerId);
    const count = this.clicks.press(p, e.timeStamp);
    if (count === 2) { this.term.selectWord(p); this.selecting = null; }
    else if (count === 3) { this.term.selectLine(p); this.selecting = null; }
    else {
      if (this.term.hasSelection) this.term.clearSelection();
      this.selecting = { anchor: { x: p.x, y: p.y }, dragged: false };
    }
    this.invalidate();
  }

  private pointerMove(e: PointerEvent): void {
    const p = this.pointerCell(e);
    if (this.mouseButton !== null) {
      const bytes = this.term.encodeMouse({ action: "motion", button: this.mouseButton, x: p.xDev, y: p.yDev, mods: this.mods(e) });
      if (bytes.length > 0) this.opts.onInput(bytes);
    } else if (this.selecting) {
      const sel = this.selecting;
      if (!sel.dragged && p.x === sel.anchor.x && p.y === sel.anchor.y) return;
      sel.dragged = true;
      this.term.select(sel.anchor, p, e.altKey);
      this.invalidate();
    } else if (this.term.mouseTracking && !e.shiftKey && e.buttons === 0) {
      const bytes = this.term.encodeMouse({ action: "motion", x: p.xDev, y: p.yDev, mods: this.mods(e) });
      if (bytes.length > 0) this.opts.onInput(bytes);
    }
  }

  private pointerUp(e: PointerEvent): void {
    if (this.mouseButton !== null) {
      const p = this.pointerCell(e);
      const bytes = this.term.encodeMouse({ action: "release", button: this.mouseButton, x: p.xDev, y: p.yDev, mods: this.mods(e) });
      if (bytes.length > 0) this.opts.onInput(bytes);
    }
    this.endPointer();
  }

  /** The pointer is no longer pressed (released, cancelled, captured elsewhere, or the frame lost focus). */
  private endPointer(): void {
    this.mouseButton = null;
    this.selecting = null;
    if (!this.disposed) this.term.resetMouse();
  }

  private mods(e: { shiftKey: boolean; ctrlKey: boolean; altKey: boolean }): number {
    return (e.shiftKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0);
  }

  private onWheel(e: WheelEvent): void {
    const rows = this.wheel.rows(e.deltaY, e.deltaMode, this.metrics.cellH / this.dpr, this.gridNow.rows);
    if (rows === 0) { e.preventDefault(); return; }
    if (this.term.mouseTracking && !e.shiftKey) {
      e.preventDefault();
      const p = this.pointerCellFromWheel(e);
      for (let i = 0; i < Math.min(Math.abs(rows), 10); i++) {
        const bytes = this.term.encodeMouse({ action: "press", button: rows < 0 ? "wheel-up" : "wheel-down", x: p.xDev, y: p.yDev, mods: this.mods(e) });
        if (bytes.length > 0) this.opts.onInput(bytes);
      }
      return;
    }
    // A full-screen program with no mouse reporting has no scrollback: the wheel is its arrow keys (alternate scroll).
    if (this.term.alternateScreen) {
      e.preventDefault();
      const key = rows < 0 ? "ARROW_UP" : "ARROW_DOWN";
      for (let i = 0; i < Math.min(Math.abs(rows), 10); i++) this.opts.onInput(this.term.encodeKey({ key }));
      return;
    }
    e.preventDefault();
    this.term.scroll(rows);
    this.invalidate();
  }

  private pointerCellFromWheel(e: WheelEvent): { xDev: number; yDev: number } {
    const rect = this.canvas.getBoundingClientRect();
    return { xDev: (e.clientX - rect.left) * this.dpr, yDev: (e.clientY - rect.top) * this.dpr };
  }

  // -- teardown ---------------------------------------------------------------------------------------------------

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.scheduler.dispose();
    for (const undo of this.cleanup.splice(0)) undo();
    if (this.mirrorTimer !== null) clearTimeout(this.mirrorTimer);
    if (this.noticeTimer !== null) clearTimeout(this.noticeTimer);
    this.term.dispose();
  }
}
