import { describe, expect, it, vi } from "vitest";
import { hiddenAlignedTimer, nextAlignedDelay, startAlignedTimer, type AlignedTimer } from "../../src/web/aligned-clock.js";

describe("an aligned elapsed-time clock", () => {
  it("uses the second boundary, not one second from mounting", () => {
    expect(nextAlignedDelay(1240, 1000)).toBe(760);
    expect(nextAlignedDelay(2000, 1000)).toBe(1000);
    expect(nextAlignedDelay(-1, 1000)).toBe(1);
  });
  it("stops scheduling while hidden and refreshes once on return", () => {
    let now = 1240, visible = true, listener: (() => void) | undefined;
    const cancelled: number[] = [];
    const timers = new Map<number, () => void>();
    const deps: AlignedTimer = {
      set: (callback, delay) => { timers.set(delay, callback); return delay; },
      cancel: (handle) => { cancelled.push(handle); timers.delete(handle); },
      listen: (callback) => { listener = callback; return () => undefined; },
      visible: () => visible,
    };
    const callback = vi.fn();
    const stop = startAlignedTimer(callback, 1000, () => now, deps);
    expect([...timers.keys()]).toEqual([760]);
    visible = false;
    listener?.();
    expect(timers.size).toBe(0);
    expect(callback).not.toHaveBeenCalled();
    now = 3000;
    visible = true;
    listener?.();
    expect(callback).toHaveBeenCalledTimes(1);
    expect([...timers.keys()]).toEqual([1000]);
    stop();
    expect(cancelled).toContain(1000);
  });
  it("runs only while hidden, and catches up once when the page goes hidden", () => {
    let now = 1240, visible = true, listener: (() => void) | undefined;
    const timers = new Map<number, () => void>();
    const base: AlignedTimer = {
      set: (callback, delay) => { timers.set(delay, callback); return delay; },
      cancel: (handle) => { timers.delete(handle); },
      listen: (callback) => { listener = callback; return () => undefined; },
      visible: () => visible,
    };
    const callback = vi.fn();
    const stop = startAlignedTimer(callback, 1000, () => now, hiddenAlignedTimer(base));
    // Mounted while visible: pending aligned callback fires once, sees visible, and stops.
    expect(timers.size).toBe(1);
    expect(callback).not.toHaveBeenCalled();
    expect(callback).not.toHaveBeenCalled();
    visible = false;
    listener?.();
    expect(callback).toHaveBeenCalledTimes(1);
    expect([...timers.keys()]).toEqual([760]);
    visible = true;
    listener?.();
    expect(timers.size).toBe(0);
    expect(callback).toHaveBeenCalledTimes(1);
    visible = false;
    now = 3000;
    listener?.();
    expect(callback).toHaveBeenCalledTimes(2);
    stop();
  });
});
