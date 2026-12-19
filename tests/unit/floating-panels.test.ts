import { describe, expect, it } from "vitest";
import { CONTEXT_ROW_MIN, contextColumnWidth, contextSurfaceAt, nextContextOpen } from "../../src/web/context-panel-layout.js";

const at = (viewportWidth: number, availableWidth: number, contextOpen: boolean, contextSelected?: boolean) => contextSurfaceAt({ viewportWidth, availableWidth, contextOpen, contextSelected });

describe("the desktop Context surface", () => {
  it("opens only from the saved request and becomes a column throughout desktop portrait", () => {
    expect(at(1280, 1280, false).presentation).toBe("closed");
    for (const width of [820, 1080, 1179, 1180, 1600]) expect(at(width, width, true)).toMatchObject({ presentation: "column", suspended: false });
    expect(at(1080, 1080, false, false).presentation).toBe("closed");
  });

  it("uses a separate explicit sheet below the window or measured-row minimum", () => {
    expect(CONTEXT_ROW_MIN).toBe(604);
    expect(at(819, 1080, true)).toMatchObject({ presentation: "sheet", reason: "narrow" });
    expect(at(820, 603, true)).toMatchObject({ presentation: "sheet", reason: "narrow" });
    expect(at(820, 604, true)).toMatchObject({ presentation: "column", reason: "column" });
  });

  it("suspends the saved column behind mounted work and restores it without changing intent", () => {
    expect(at(1280, 1280, true, false)).toMatchObject({ presentation: "closed", suspended: true, reason: "occupied" });
    expect(nextContextOpen(true, "toggle")).toBe(false);
    expect(nextContextOpen(false, "toggle")).toBe(true);
    expect(nextContextOpen(true, "open")).toBe(true);
    expect(nextContextOpen(true, "close")).toBe(false);
  });

  it("measures the Context face and its two boundary gaps independently", () => {
    expect(contextColumnWidth({ viewportWidth: 1280, availableWidth: 1280 })).toBe(256);
    expect(contextColumnWidth({ viewportWidth: 1080, availableWidth: 1080 })).toBe(240);
    expect(contextColumnWidth({ viewportWidth: 820, availableWidth: 604 })).toBe(220);
    expect(contextColumnWidth({ viewportWidth: 1600, availableWidth: 1600, requested: 9999 })).toBe(560);
    expect(contextColumnWidth({ viewportWidth: 604, availableWidth: 604, requested: 9999 })).toBe(220);
    // Main loses the face and both 12px air gaps, never the full default cap on a narrow row.
    expect(1280 - contextColumnWidth({ viewportWidth: 1280, availableWidth: 1280 }) - 24).toBe(1000);
  });
});
