// The sidebar's saved view: recent until a person picks projects or team, anything else saved falls back to
// recent, and Team draws only in the Awui scope without the saved choice being overwritten.
import { afterAll, beforeEach, describe, expect, it, vi } from "vitest";

const store = new Map<string, string>();
beforeEach(() => {
  store.clear();
  vi.stubGlobal("window", {
    localStorage: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v), removeItem: (k: string) => void store.delete(k) },
    addEventListener: () => {},
    removeEventListener: () => {},
  });
});
// Files share a worker: a window left behind makes the next file's modules think they run in a page.
afterAll(() => void vi.unstubAllGlobals());

describe("sidebar view", () => {
  it("is recent by default", async () => {
    const { readSidebarView } = await import("../../src/web/sidebar-view.js");
    expect(readSidebarView()).toBe("recent");
  });
  it("remembers projects, and clears the key when switched back", async () => {
    const { readSidebarView, writeSidebarView } = await import("../../src/web/sidebar-view.js");
    writeSidebarView("projects");
    expect(readSidebarView()).toBe("projects");
    expect(store.get("awui.sidebarView")).toBe('"projects"');
    writeSidebarView("recent");
    expect(readSidebarView()).toBe("recent");
    expect(store.has("awui.sidebarView")).toBe(false);
  });
  it("remembers Team, and clears the key only when back on Recent", async () => {
    const { readSidebarView, writeSidebarView } = await import("../../src/web/sidebar-view.js");
    writeSidebarView("team");
    expect(readSidebarView()).toBe("team");
    expect(store.get("awui.sidebarView")).toBe('"team"');
    writeSidebarView("recent");
    expect(store.has("awui.sidebarView")).toBe(false);
  });
  it("draws Team only in the Awui scope, without writing the fallback", async () => {
    const { effectiveSidebarView, readSidebarView, writeSidebarView } = await import("../../src/web/sidebar-view.js");
    const harnesses = [{ id: "awui" }, { id: "fake" }];
    writeSidebarView("team");
    expect(effectiveSidebarView("team", "awui", harnesses)).toBe("team");
    // A coding scope draws Recent in its place, and the saved view stays Team for the way back.
    expect(effectiveSidebarView("team", "fake", harnesses)).toBe("recent");
    expect(effectiveSidebarView("team", null, harnesses)).toBe("recent");
    expect(readSidebarView()).toBe("team");
    expect(store.get("awui.sidebarView")).toBe('"team"');
    // A server with no Awui harness has no scope to draw it in.
    expect(effectiveSidebarView("team", "awui", [{ id: "fake" }])).toBe("recent");
    // The other two views are the same in every scope.
    expect(effectiveSidebarView("projects", "fake", harnesses)).toBe("projects");
    expect(effectiveSidebarView("recent", "awui", harnesses)).toBe("recent");
  });
  it("ignores a value it does not know", async () => {
    store.set("awui.sidebarView", '"grid"');
    const { readSidebarView } = await import("../../src/web/sidebar-view.js");
    expect(readSidebarView()).toBe("recent");
  });
});
