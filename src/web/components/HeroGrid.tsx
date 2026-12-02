// The start screen's hairline sheet behind the mark (hero-grid.ts draws it; hero.css places it). This component
// only keeps the clock: one frame per display refresh while the sheet runs, nothing while it is held still, and a
// single still frame under reduced motion. What holds it is the stylesheet's `--grid-run` (motion.css: a draft in
// the box sets it to 0), read here every few frames so the rule that already says "hold while writing" stays the
// one place that says it.
import { useEffect, useRef } from "react";
import { SHEET_SIZE, drawSheet, sheetOffset } from "../hero-grid.js";

/** How many frames pass between reads of the stylesheet's colour and run flag (a theme change, a draft). */
const READ_EVERY = 20;
/** How often a held sheet looks again for the flag turning back on, in ms. */
const HELD_POLL_MS = 250;
/** A frame this long after the last (a hidden tab coming back) advances the sheet by no more than this, in ms. */
const MAX_STEP_MS = 100;

export function HeroGrid() {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    const still = window.matchMedia("(prefers-reduced-motion: reduce)");
    let color = "rgba(128,128,128,0.3)";
    let run = true;
    let elapsed = 0;
    let last = 0;
    let frames = 0;
    let raf = 0;
    let timer = 0;
    let stopped = false;

    const read = (): void => {
      const style = getComputedStyle(canvas);
      color = style.color || color;
      run = style.getPropertyValue("--grid-run").trim() !== "0";
    };
    const paint = (): void => {
      const ratio = Math.max(1, window.devicePixelRatio || 1);
      const pixels = Math.round(SHEET_SIZE * ratio);
      if (canvas.width !== pixels) {
        canvas.width = pixels;
        canvas.height = pixels;
      }
      ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
      drawSheet(ctx, sheetOffset(elapsed), color);
    };
    const frame = (now: number): void => {
      if (stopped) return;
      if (frames++ % READ_EVERY === 0) read();
      if (still.matches) {
        paint();
        return;
      }
      if (!run) {
        // Held: no frames at all, only a slow look at whether it may go again.
        last = 0;
        timer = window.setTimeout(() => {
          read();
          raf = requestAnimationFrame(frame);
        }, HELD_POLL_MS);
        return;
      }
      if (last !== 0) elapsed += Math.min(now - last, MAX_STEP_MS);
      last = now;
      paint();
      raf = requestAnimationFrame(frame);
    };
    read();
    paint();
    raf = requestAnimationFrame(frame);
    // Motion switched back on in the system settings: start the clock again.
    const onChange = (): void => {
      cancelAnimationFrame(raf);
      window.clearTimeout(timer);
      last = 0;
      read();
      paint();
      raf = requestAnimationFrame(frame);
    };
    still.addEventListener("change", onChange);
    return () => {
      stopped = true;
      cancelAnimationFrame(raf);
      window.clearTimeout(timer);
      still.removeEventListener("change", onChange);
    };
  }, []);
  return <canvas ref={ref} className="hero-mark-grid-canvas" width={SHEET_SIZE} height={SHEET_SIZE} aria-hidden="true" />;
}
