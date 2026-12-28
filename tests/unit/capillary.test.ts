import { afterAll, beforeEach, describe, expect, it, vi } from "vitest";
import { applyFluidEffects, fluidEffectsOn, setFluidEffects } from "../../src/web/capillary.js";

const saved = new Map<string, string>();
const attributes = new Set<string>();
beforeEach(() => {
  saved.clear();
  attributes.clear();
  vi.stubGlobal("window", {
    localStorage: {
      getItem: (key: string) => saved.get(key) ?? null,
      setItem: (key: string, value: string) => void saved.set(key, value),
      removeItem: (key: string) => void saved.delete(key),
    },
  });
  vi.stubGlobal("document", {
    documentElement: {
      toggleAttribute: (name: string, on: boolean) => (on ? attributes.add(name) : attributes.delete(name)),
    },
  });
});
// Files share a worker: a window left behind makes the next file's modules think they run in a page.
afterAll(() => void vi.unstubAllGlobals());

describe("the one local motion preference", () => {
  it("reads the previous meter choice as one browser defaults migration, with safe local fallback", () => {
    expect(fluidEffectsOn()).toBe(true);
    saved.set("awui.capacity.liquid", "false");
    expect(fluidEffectsOn()).toBe(false);
    saved.set("awui.liquidEffects", "true");
    expect(fluidEffectsOn()).toBe(true);
    saved.set("awui.liquidEffects", "false");
    expect(fluidEffectsOn()).toBe(false);
  });

  it("keeps the document's one attribute in step with the switch and its stored value", () => {
    applyFluidEffects(true);
    expect(attributes.has("data-fluid-effects")).toBe(true);
    applyFluidEffects(false);
    expect(attributes.has("data-fluid-effects")).toBe(false);
    // Saving the choice and painting it are the same act: the stylesheets read this one attribute.
    setFluidEffects(true);
    expect(attributes.has("data-fluid-effects")).toBe(true);
    expect(saved.get("awui.liquidEffects")).toBe("true");
    setFluidEffects(false);
    expect(attributes.has("data-fluid-effects")).toBe(false);
    expect(saved.get("awui.liquidEffects")).toBe("false");
  });
});
