// What a side question's pickers send: nothing for an untouched form, and only what was changed.
import { describe, expect, it } from "vitest";
import { levelsFor, parentPick, sidePickBody } from "../../src/web/side-pick.js";

const parent = parentPick({ harnessId: "pi", config: { model: "a/one", thinkingLevel: "high" } });

describe("a side question's pick", () => {
  it("sends nothing the parent already is", () => {
    expect(sidePickBody(parent, { ...parent })).toEqual({});
  });
  it("sends a changed model with the level shown beside it, and a changed or cleared level alone", () => {
    expect(sidePickBody(parent, { ...parent, model: "a/two" })).toEqual({ model: "a/two", thinkingLevel: "high" });
    expect(sidePickBody(parent, { ...parent, model: "a/two", thinkingLevel: "" })).toEqual({ model: "a/two", thinkingLevel: "" });
    expect(sidePickBody(parent, { ...parent, thinkingLevel: "low" })).toEqual({ thinkingLevel: "low" });
  });
  it("names another harness, and leaves its defaults to it", () => {
    expect(sidePickBody(parent, { harnessId: "omp", model: null, thinkingLevel: "" })).toEqual({ harnessId: "omp" });
    expect(sidePickBody(parent, { harnessId: "omp", model: "b/x", thinkingLevel: "low" })).toEqual({ harnessId: "omp", model: "b/x", thinkingLevel: "low" });
  });
  it("reads a model's own levels before the harness's", () => {
    const models = [{ key: "a/one", provider: "a", id: "one", name: "One", levels: ["max"] }, { key: "a/two", provider: "a", id: "two", name: "Two" }];
    expect(levelsFor(models, "a/one", ["low"])).toEqual(["max"]);
    expect(levelsFor(models, "a/two", ["low"])).toEqual(["low"]);
  });
});
