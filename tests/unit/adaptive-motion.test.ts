import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { IndicatorClock, INDICATOR_STEP_MS, runsOnCompositor } from "../../src/web/adaptive-motion.js";

function browser() {
  let next = 1, time = 0, activeState = true;
  const frames = new Map<number, FrameRequestCallback>();
  const callbacks = new Map<HTMLElement, (visible: boolean) => void>();
  return {
    deps: {
      requestFrame: (callback: FrameRequestCallback) => { const id = next++; frames.set(id, callback); return id; },
      cancelFrame: (id: number) => { frames.delete(id); },
      observe: (element: HTMLElement, callback: (visible: boolean) => void) => { callbacks.set(element, callback); callback(true); return () => { callbacks.delete(element); }; },
      listen: (_callback: () => void) => () => undefined,
      active: () => activeState,
    },
    now: () => time,
    displayFrame() { time += 1000 / 60; const pending = [...frames.values()]; frames.clear(); for (const callback of pending) callback(time); },
    setActive(value: boolean) { activeState = value; },
    setVisible(element: HTMLElement, visible: boolean) { callbacks.get(element)?.(visible); },
    get pending() { return frames.size; },
  };
}
function element() { return { isConnected: true, toggleAttribute: vi.fn(), getAnimations: vi.fn(() => []) } as unknown as HTMLElement & { getAnimations: ReturnType<typeof vi.fn> }; }
function runningAnimation() {
  return {
    playState: "running", currentTime: 100, playbackRate: 1,
    effect: { getTiming: () => ({ iterations: Infinity }) },
    pause: vi.fn(function (this: { playState: string }) { this.playState = "paused"; }),
    play: vi.fn(function (this: { playState: string }) { this.playState = "running"; }),
  };
}
function setup() {
  const b = browser();
  const el = element();
  const animation = runningAnimation();
  el.getAnimations.mockReturnValue([animation]);
  document.querySelectorAll = vi.fn(() => [el]) as never;
  const clock = new IndicatorClock(b.deps, b.now);
  const original = Reflect.get(clock, "draw").bind(clock);
  const draws: number[] = [];
  Reflect.set(clock, "draw", (t: number) => { draws.push(t); original(t); });
  clock.start();
  return { b, el, animation, clock, draws };
}

describe("persistent indicators", () => {
  beforeEach(() => vi.stubGlobal("document", { documentElement: {}, querySelectorAll: vi.fn(() => []) }));
  afterEach(() => { vi.restoreAllMocks(); vi.unstubAllGlobals(); });
  it("samples at 30 Hz instead of drawing every display frame", () => {
    const { b, animation, draws, clock } = setup();
    for (let frame = 1; frame <= 12; frame++) b.displayFrame();
    expect(draws.length).toBeGreaterThanOrEqual(5);
    expect(draws.length).toBeLessThanOrEqual(7);
    for (const timestamp of draws.slice(1)) expect(timestamp - draws[0]!).toBeGreaterThanOrEqual(INDICATOR_STEP_MS);
    clock.dispose();
  });
  it("cancels work when hidden and requests no callbacks while inactive", () => {
    const { b, animation, clock } = setup();
    b.displayFrame();
    b.displayFrame();
    const held = Number(animation.currentTime);
    b.setActive(false);
    clock.scan();
    expect(b.pending).toBe(0);
    b.displayFrame();
    expect(Number(animation.currentTime)).toBe(held);
    b.setActive(true);
    clock.scan();
    expect(b.pending).toBe(1);
    const time = Number(animation.currentTime);
    for (let frame = 0; frame < 30; frame++) b.displayFrame();
    expect(Number(animation.currentTime)).toBeGreaterThan(time);
    clock.dispose();
  });
  it("does not sample a scrolled-out indicator and resumes on observation", () => {
    const { b, el: visible, clock } = setup();
    const hidden = element();
    const hiddenAnimation = runningAnimation();
    hidden.getAnimations.mockReturnValue([hiddenAnimation]);
    document.querySelectorAll = vi.fn(() => [visible, hidden]) as never;
    clock.scan();
    b.setVisible(hidden, false);
    expect(hiddenAnimation.pause).toHaveBeenCalled();
    b.displayFrame();
    b.setVisible(visible, false);
    expect(b.pending).toBe(0);
    b.setVisible(hidden, true);
    expect(b.pending).toBe(1);
    clock.dispose();
  });
  it("leaves a transform or opacity mark to the compositor, and only pauses it out of view", () => {
    const { b, el: stepped, clock } = setup();
    const ring = element();
    const native = { ...runningAnimation(), effect: { getTiming: () => ({ iterations: Infinity }), getKeyframes: () => [{ offset: 0, easing: "linear", transform: "none" }, { offset: 1, easing: "linear", transform: "rotate(1turn)" }] } };
    ring.getAnimations.mockReturnValue([native]);
    document.querySelectorAll = vi.fn(() => [stepped, ring]) as never;
    clock.scan();
    for (let frame = 0; frame < 6; frame++) b.displayFrame();
    expect(native.pause).not.toHaveBeenCalled();
    expect(native.currentTime).toBe(100);
    b.setVisible(ring, false);
    expect(native.playState).toBe("paused");
    b.setVisible(ring, true);
    expect(native.playState).toBe("running");
    clock.dispose();
  });
  it("steps a gradient, and a shape inside an SVG even when it only fades", () => {
    const made = (frame: Record<string, unknown>, target: unknown) => ({ effect: { getKeyframes: () => [frame], target } }) as unknown as Animation;
    expect(runsOnCompositor(made({ opacity: "1" }, {}))).toBe(true);
    expect(runsOnCompositor(made({ backgroundPosition: "0 0" }, {}))).toBe(false);
    expect(runsOnCompositor(made({ opacity: "1" }, { ownerSVGElement: {} }))).toBe(false);
  });
  it("low data draws the same semantic still mark without a pending clock", () => {
    const { b, el, animation, clock } = setup();
    (b.deps as typeof b.deps & { still: () => boolean }).still = () => true;
    b.setVisible(el, true);
    expect(el.toggleAttribute).toHaveBeenCalledWith("data-motion-still", true);
    expect(b.pending).toBe(0);
    expect(animation.pause).toHaveBeenCalled();
    clock.dispose();
  });
});
