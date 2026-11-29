// The compare view's pure side: only-declared capability lines, the bounded
// favorite list per harness, and the compare order (favorites, then the search
// rank). No price or context claim may appear, and nothing is inferred.
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelInfo } from "../../src/shared/protocol.js";
import { capabilityLines, loadFavorites, MAX_FAVORITES, saveFavorites, toggleFavorite } from "../../src/web/model-capabilities.js";
import { compareModels } from "../../src/web/model-search.js";

const store = new Map<string, string>();
beforeEach(() => {
  store.clear();
  vi.stubGlobal("window", {
    localStorage: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v), removeItem: (k: string) => void store.delete(k) },
  });
});

const model = (over: Partial<ModelInfo> = {}): ModelInfo => ({
  key: "fake/echo",
  provider: "fake",
  id: "echo",
  name: "Fake Echo",
  ...over,
});

describe("capability lines", () => {
  it("says only what the harness declared", () => {
    expect(capabilityLines(model({ reasoning: true, vision: true, levels: ["low", "xhigh"] }))).toEqual([
      "Reasoning levels: Low · Extra high",
      "Vision",
    ]);
    // A reasoning model with no selectable levels keeps the bare flag.
    expect(capabilityLines(model({ reasoning: true }))).toEqual(["Reasoning"]);
    expect(capabilityLines(model({ vision: true }))).toEqual(["Vision"]);
    expect(capabilityLines(model())).toEqual([]);
  });

  it("never claims price, context, or a not-reported placeholder", () => {
    const said = capabilityLines(model({ reasoning: true, vision: true, levels: ["low", "high"] })).join(" ");
    expect(said).toMatch(/Reasoning levels|Vision/);
    expect(said).not.toMatch(/context|price|cost|\$|token/i);
    expect(said).not.toContain("Not reported");
  });
});

describe("favorites", () => {
  it("toggles a key and keeps it under the harness's own storage key", () => {
    expect(toggleFavorite("fake", "fake/echo")).toEqual(["fake/echo"]);
    expect(store.get("awui.favoriteModels.fake")).toBe('["fake/echo"]');
    expect(toggleFavorite("fake", "fake/echo")).toEqual([]);
    // An empty list saves as an empty list (storage.ts only clears a key for
    // undefined/null/"" values, and the picker re-reads the same way).
    expect(store.get("awui.favoriteModels.fake")).toBe("[]");
  });

  it("keeps harnesses apart", () => {
    toggleFavorite("fake", "fake/echo");
    toggleFavorite("omp", "omp/glm");
    expect(loadFavorites("fake")).toEqual(["fake/echo"]);
    expect(loadFavorites("omp")).toEqual(["omp/glm"]);
    expect(loadFavorites("claude")).toEqual([]);
  });

  it("is bounded at twelve per harness, oldest falling off", () => {
    const keys = Array.from({ length: MAX_FAVORITES + 4 }, (_, i) => `fake/m${i}`);
    for (const key of keys) toggleFavorite("fake", key);
    const saved = loadFavorites("fake");
    expect(saved).toHaveLength(MAX_FAVORITES);
    expect(saved).toEqual(keys.slice(4).reverse());
  });

  it("replaces the whole list bounded and deduplicated", () => {
    const keys = Array.from({ length: MAX_FAVORITES + 2 }, (_, i) => `fake/m${i}`);
    expect(saveFavorites("fake", [...keys, keys[0]!])).toHaveLength(MAX_FAVORITES);
    // A saved value that is not a string list falls back to none.
    store.set("awui.favoriteModels.fake", '["fake/echo", 5, null]');
    expect(loadFavorites("fake")).toEqual([]);
  });
});

describe("the compare order", () => {
  const catalogue: ModelInfo[] = [
    model({ key: "fake/alpha", id: "alpha", name: "Alpha", reasoning: true }),
    model({ key: "fake/echo", id: "echo", name: "Echo" }),
    model({ key: "zeta/glm", provider: "zeta", id: "glm", name: "GLM-5.3-Flash" }),
    model({ key: "zeta/gpt", provider: "zeta", id: "gpt-5.5", name: "GPT-5.5", vision: true }),
  ];

  it("puts favorites first in their saved order, the rest by name", () => {
    const list = compareModels(catalogue, "", ["zeta/glm", "fake/alpha"]);
    expect(list.map((m) => m.key)).toEqual(["zeta/glm", "fake/alpha", "fake/echo", "zeta/gpt"]);
  });

  it("filters the catalogue by the same search as the ordinary list", () => {
    expect(compareModels(catalogue, "glm", []).map((m) => m.key)).toEqual(["zeta/glm"]);
    // Punctuation-insensitive, like the ordinary list ("gpt55" finds GPT-5.5).
    expect(compareModels(catalogue, "gpt55", []).map((m) => m.key)).toEqual(["zeta/gpt"]);
    expect(compareModels(catalogue, "zzz", [])).toEqual([]);
  });
});
