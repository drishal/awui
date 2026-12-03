import { describe, expect, it } from "vitest";
import { MAIN_MIN, PANE_MIN, clampPane, paneBounds, paneKey, paneStyle, readPaneWidths } from "../../src/web/pane-widths.js";

describe("pane widths", () => {
  it("lets a pane take the main chat's room down to its minimum, never below the pane's own", () => {
    expect(paneBounds("terminal", 600, 1000)).toEqual({ min: PANE_MIN.terminal, max: 600 + 1000 - MAIN_MIN });
    // A main chat already at its minimum leaves nothing to take: the pane cannot grow, but it can still shrink.
    expect(paneBounds("document", 500, MAIN_MIN)).toEqual({ min: PANE_MIN.document, max: 500 });
    // A squeezed window never gives a max under the min.
    expect(paneBounds("side", 200, 100).max).toBe(PANE_MIN.side);
    // The Active work detail is capped: its rows are short.
    expect(paneBounds("context", 280, 3000).max).toBe(560);
  });

  it("clamps and rounds", () => {
    const bounds = { min: 300, max: 900 };
    expect(clampPane(120, bounds)).toBe(300);
    expect(clampPane(1200, bounds)).toBe(900);
    expect(clampPane(456.6, bounds)).toBe(457);
  });

  it("keys: left widens the pane, right narrows it, Shift takes the large step", () => {
    const bounds = { min: 300, max: 900 };
    expect(paneKey("ArrowLeft", 500, bounds)).toBe(516);
    expect(paneKey("ArrowRight", 500, bounds)).toBe(484);
    expect(paneKey("ArrowLeft", 500, bounds, true)).toBe(564);
    expect(paneKey("ArrowRight", 310, bounds, true)).toBe(300);
    expect(paneKey("Home", 500, bounds)).toBe(300);
    expect(paneKey("End", 500, bounds)).toBe(900);
    expect(paneKey("Enter", 500, bounds)).toBe("reset");
    expect(paneKey("a", 500, bounds)).toBeNull();
  });

  it("writes only the widths a person set, and drops stored values it cannot trust", () => {
    expect(paneStyle({ side: 640, context: 300 })).toEqual({ "--pane-side": "640px", "--pane-context": "300px" });
    expect(paneStyle({})).toEqual({});
    expect(readPaneWidths({ side: 640, terminal: "wide", github: 12, document: Number.NaN, context: 301.4, other: 500 })).toEqual({ side: 640, context: 301 });
    expect(readPaneWidths(null)).toEqual({});
    expect(readPaneWidths([1, 2])).toEqual({});
  });
});
