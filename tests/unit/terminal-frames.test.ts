import { describe, expect, it } from "vitest";
import { FrameScheduler } from "../../src/web/terminal/frame-scheduler.js";
import { cellAt, ClickCounter, WheelRows } from "../../src/web/terminal/pointer.js";

/** A requestAnimationFrame that runs only when told to. */
function fakeFrames() {
  const queue = new Map<number, () => void>();
  let next = 1;
  let requested = 0;
  return {
    deps: { requestFrame: (cb: () => void) => { requested++; queue.set(next, cb); return next++; }, cancelFrame: (h: number) => { queue.delete(h); } },
    run: () => { const all = [...queue.values()]; queue.clear(); for (const cb of all) cb(); },
    get requested() { return requested; },
    get waiting() { return queue.size; },
  };
}

describe("when the terminal draws", () => {
  it("asks for no frame at all until something changes, and one frame for any number of changes", () => {
    const frames = fakeFrames();
    let painted = 0;
    const scheduler = new FrameScheduler(() => { painted++; }, frames.deps);
    frames.run();
    expect(frames.requested).toBe(0);
    scheduler.request(); scheduler.request(); scheduler.request();
    expect(frames.requested).toBe(1);
    frames.run();
    expect(painted).toBe(1);
    // Idle again: no frame is left running.
    expect(scheduler.pending).toBe(false);
    frames.run();
    expect(painted).toBe(1);
    expect(frames.requested).toBe(1);
  });

  it("holds a draw while hidden and does it once when visible again", () => {
    const frames = fakeFrames();
    let painted = 0;
    const scheduler = new FrameScheduler(() => { painted++; }, frames.deps);
    scheduler.setVisible(false);
    scheduler.request(); scheduler.request();
    expect(frames.requested).toBe(0);
    scheduler.setVisible(true);
    expect(frames.requested).toBe(1);
    frames.run();
    expect(painted).toBe(1);
  });

  it("cancels a waiting frame when it is hidden, and repaints on return", () => {
    const frames = fakeFrames();
    let painted = 0;
    const scheduler = new FrameScheduler(() => { painted++; }, frames.deps);
    scheduler.request();
    scheduler.setVisible(false);
    expect(frames.waiting).toBe(0);
    frames.run();
    expect(painted).toBe(0);
    scheduler.setVisible(true);
    frames.run();
    expect(painted).toBe(1);
  });

  it("a change during a paint is drawn in the next frame, not lost", () => {
    const frames = fakeFrames();
    let painted = 0;
    const scheduler: FrameScheduler = new FrameScheduler(() => { painted++; if (painted === 1) scheduler.request(); }, frames.deps);
    scheduler.request();
    frames.run();
    expect(scheduler.pending).toBe(true);
    frames.run();
    expect(painted).toBe(2);
  });

  it("draws nothing after dispose", () => {
    const frames = fakeFrames();
    let painted = 0;
    const scheduler = new FrameScheduler(() => { painted++; }, frames.deps);
    scheduler.request();
    scheduler.dispose();
    frames.run();
    scheduler.request();
    expect(painted).toBe(0);
  });
});

describe("pointer arithmetic", () => {
  const metrics = { cellW: 10, cellH: 20, dpr: 1 };
  const grid = { cols: 40, rows: 10 };
  it("finds the cell under a point and clamps to the grid", () => {
    expect(cellAt(45, 45, grid, metrics)).toEqual({ x: 4, y: 2 });
    expect(cellAt(0, 0, grid, metrics)).toEqual({ x: 0, y: 0 });
    expect(cellAt(-30, -5, grid, metrics)).toEqual({ x: 0, y: 0 });
    expect(cellAt(9999, 9999, grid, metrics)).toEqual({ x: 39, y: 9 });
  });
  it("counts single, double and triple clicks by time and place, then starts over", () => {
    const c = new ClickCounter(400);
    expect(c.press({ x: 1, y: 1 }, 0)).toBe(1);
    expect(c.press({ x: 1, y: 1 }, 200)).toBe(2);
    expect(c.press({ x: 1, y: 1 }, 350)).toBe(3);
    expect(c.press({ x: 1, y: 1 }, 500)).toBe(1); // a fourth quick click begins again
    expect(c.press({ x: 2, y: 1 }, 600)).toBe(1); // another cell
    expect(c.press({ x: 2, y: 1 }, 1100)).toBe(1); // too slow
  });
  it("keeps the fraction of a wheel notch for the next one", () => {
    const w = new WheelRows();
    expect(w.rows(10, 0, 16, 24)).toBe(0);
    expect(w.rows(10, 0, 16, 24)).toBe(1); // 20 px is a row and a quarter
    expect(w.rows(-48, 0, 16, 24)).toBe(-2); // the quarter row left over, then three rows up
    w.reset();
    expect(w.rows(3, 1, 16, 24)).toBe(3); // lines
    expect(w.rows(1, 2, 16, 24)).toBe(24); // pages
  });
});
