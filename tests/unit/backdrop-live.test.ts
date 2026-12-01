import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// The module owns one attribute on <html>; this is that document, and the only thing it needs.
const attributes = new Set<string>();
const LIVE = "data-backdrop-live";

let live: typeof import("../../src/web/backdrop-live.js");

beforeEach(async () => {
  vi.resetModules();
  vi.useFakeTimers();
  attributes.clear();
  vi.stubGlobal("document", {
    documentElement: {
      toggleAttribute: (name: string, on: boolean) => void (on ? attributes.add(name) : attributes.delete(name)),
    },
  });
  live = await import("../../src/web/backdrop-live.js");
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const advance = (ms: number) => vi.advanceTimersByTime(ms);

describe("the live backdrop signal", () => {
  it("turns on at once when a source starts", () => {
    expect(attributes.has(LIVE)).toBe(false);
    live.setBackdropSource("thread", true);
    expect(attributes.has(LIVE)).toBe(true);
  });

  it("clears a settled page after the settle time", () => {
    live.setBackdropSource("thread", true);
    live.setBackdropSource("thread", false);
    advance(live.SETTLE_MS - 1);
    expect(attributes.has(LIVE)).toBe(true);
    advance(1);
    expect(attributes.has(LIVE)).toBe(false);
  });

  it("extends the wait on every pulse, so a scrolling list never flickers", () => {
    live.pulseBackdrop();
    advance(live.SETTLE_MS - 100);
    live.pulseBackdrop();
    advance(live.SETTLE_MS - 100);
    expect(attributes.has(LIVE)).toBe(true);
    advance(100);
    expect(attributes.has(LIVE)).toBe(false);
  });

  it("needs every source off before it clears, and a pulse does not outlive a live source", () => {
    live.setBackdropSource("thread", true);
    live.setBackdropSource("runs", true);
    live.pulseBackdrop();
    live.setBackdropSource("thread", false);
    advance(live.SETTLE_MS * 4);
    expect(attributes.has(LIVE)).toBe(true);
    live.setBackdropSource("runs", false);
    advance(live.SETTLE_MS);
    expect(attributes.has(LIVE)).toBe(false);
  });
});
