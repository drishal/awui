import { describe, expect, it } from "vitest";
import { contextSurfaceAt, closeContextForWork, hasContextPane, nextContextMode, pinReason, toggleContextPin, type ContextMode } from "../../src/web/context-panel-layout.js";

const at = (viewportWidth: number, availableWidth: number, context: ContextMode, workOpen = false, viewerOpen = false) =>
  contextSurfaceAt({ viewportWidth, availableWidth, context, workOpen, viewerOpen });

describe("the desktop Context surface", () => {
  it("does not reopen itself when a panel component or activity appears", () => {
    expect(hasContextPane(at(1280, 1000, "closed"), { explicitOpen: false, sideOpen: false })).toBe(false);
    expect(hasContextPane(at(1280, 1000, "closed"), { explicitOpen: false, sideOpen: false, hasStatus: true })).toBe(false);
    expect(hasContextPane(at(1080, 1080, "closed"), { explicitOpen: false, sideOpen: false })).toBe(false);
  });

  it("floats below the header through all desktop portrait sizes", () => {
    for (const width of [820, 1080, 1179, 1180, 1600]) {
      const actual = width >= 1180 ? 980 : 1080;
      const surface = at(width, actual, "floating");
      // The portrait band keeps Context in the header; only at 1180 may it become a dock when room permits.
      expect(surface).toMatchObject({ presentation: "floating", rail: width >= 1180, pinEnabled: width >= 1180 });
    }
    // A 1080 portrait window is not a sheet: the header still opens a right-inset card.
    expect(at(1080, 1080, "floating").width).toBe(320);
    expect(at(1080, 1080, "floating").right).toBe(12);
  });

  it("opens over work without unmounting the work pane", () => {
    const surface = at(1280, 1000, "floating", true);
    expect(surface.presentation).toBe("floating");
    expect(surface.rail).toBe(false);
    expect(surface.suspended).toBe(false);
    expect(pinReason(surface)).toBe("Close the other pane to dock");
  });

  it("pins only where the actual main-column minima fit; work suspends it", () => {
    expect(at(1280, 1000, "pinned")).toMatchObject({ presentation: "pinned", rail: false, pinEnabled: true });
    expect(pinReason(at(1280, 1000, "pinned", true))).toBe("Suspended while another pane is open");
    expect(at(1280, 1000, "pinned", true)).toMatchObject({ presentation: "closed", rail: false, suspended: true });
    expect(nextContextMode({ context: "pinned", viewportWidth: 1280, availableWidth: 1000, workOpen: true, viewerOpen: false, pinnedIntent: true })).toBe("closed");
    expect(at(1080, 1080, "pinned").presentation).toBe("floating");
    expect(at(820, 800, "closed").presentation).toBe("closed");
    expect(at(819, 1080, "pinned").presentation).toBe("sheet");
  });

  it("does not surprise-repin after a narrow window demotes the dock", () => {
    const afterResize = nextContextMode({ context: "pinned", viewportWidth: 1080, availableWidth: 1080, workOpen: false, viewerOpen: false, pinnedIntent: false });
    expect(afterResize).toBe("floating");
    expect(at(1280, 1000, afterResize).presentation).toBe("floating");
  });

  it("treats the viewer and work pane as the slot that suspends a pin", () => {
    expect(pinReason(at(1280, 1000, "floating", false, true))).toBe("Close the other pane to dock");
    expect(nextContextMode({ context: "pinned", viewportWidth: 1280, availableWidth: 1000, workOpen: false, viewerOpen: true, pinnedIntent: true })).toBe("closed");
    expect(closeContextForWork({ context: "floating", pinnedIntent: false })).toBe("closed");
    expect(closeContextForWork({ context: "pinned", pinnedIntent: true })).toBe("floating");
  });

  it("gives both narrow and occupied pins a readable disabled reason", () => {
    expect(pinReason(at(1080, 1080, "floating"))).toBe("Docking needs a wider window");
    expect(pinReason(at(1280, 640, "floating"))).toBe(null);
    expect(pinReason(at(1280, 1000, "floating", true))).toBe("Close the other pane to dock");
  });
});

describe("pin and close are reversible", () => {
  it("pins a visible float, keeps the same content, and unpins back to it", () => {
    expect(toggleContextPin({ context: "floating", pinned: false }, true)).toEqual({ context: "pinned", pinned: true });
    expect(toggleContextPin({ context: "pinned", pinned: true }, false)).toEqual({ context: "floating", pinned: false });
  });

  it("clears the pin on Close; a suspended float can still close explicitly", () => {
    expect(toggleContextPin({ context: "floating", pinned: false }, false)).toEqual({ context: "closed", pinned: false });
    expect(nextContextMode({ context: "pinned", viewportWidth: 1280, availableWidth: 1000, workOpen: true, viewerOpen: false, pinnedIntent: true, command: "close" })).toBe("closed");
  });
});
