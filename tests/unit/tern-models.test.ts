import { describe, expect, it } from "vitest";
import type { HarnessId, ModelInfo } from "../../src/shared/protocol.js";
import { effortFor, harnessIcon, modelMark, modelRows, modelScopes, stepEffort, stepScope } from "../../vendor/tern/src/tern/models.js";

const model = (provider: string, id: string, over: Partial<ModelInfo> = {}): ModelInfo => ({ key: `${provider}/${id}`, provider, id, name: id, ...over }) as ModelInfo;
const models = [model("a", "gpt-x", { levels: ["low", "xhigh"], vision: true }), model("b", "claude-y", { favorite: true }), model("a", "same"), model("b", "same")];

describe("the Tern model picker's words", () => {
  it("lists all, the favorites and each provider, and no rail when there is nothing to tell apart", () => {
    expect(modelScopes(models).map((s) => [s.id, s.count])).toEqual([["all", 4], ["favorites", 1], ["provider:a", 2], ["provider:b", 2]]);
    expect(modelScopes([model("a", "one"), model("a", "two")])).toEqual([]);
    expect(stepScope(modelScopes(models), "all", -1)).toBe("provider:b");
    expect(stepScope(modelScopes(models), "provider:b", 1)).toBe("all");
  });

  it("puts favorites first, states a model's facts, and shows an id only where a name is not enough", () => {
    const rows = modelRows(models, "a/gpt-x", "all");
    expect(rows.map((r) => r.id)).toEqual(["b/claude-y", "a/gpt-x", "a/same", "b/same"]);
    expect(rows[1]).toMatchObject({ current: true, facts: { effort: "Extra high", images: "Images" } });
    expect(rows.map((r) => r.detail)).toEqual([undefined, undefined, "same", "same"]);
    expect(modelRows(models, null, "provider:b").map((r) => r.id)).toEqual(["b/claude-y", "b/same"]);
    // A provider that went away while the picker was open shows everything rather than nothing.
    expect(modelRows(models, null, "provider:gone")).toHaveLength(4);
  });

  it("names a maker's logo by the family, not the gateway that serves it", () => {
    expect(modelMark("Claude Opus")).toEqual({ text: "C", icon: "provider:anthropic" });
    expect(modelMark("constructor")).toEqual({ text: "C" });
    expect(harnessIcon({ id: "claude-work" as HarnessId, baseId: "claude" as HarnessId })).toBe("app-claude");
    expect(harnessIcon({ id: "my-acp" as HarnessId })).toBeNull();
  });

  it("keeps the effort picked, else the chat's, else the model's strongest, and stops at the ends", () => {
    expect(effortFor(["low", "high"], "high", "low")?.value).toBe("high");
    expect(effortFor(["low", "high"], undefined, "low")?.value).toBe("low");
    expect(effortFor(["low", "high"], undefined, "max")?.value).toBe("high");
    expect(effortFor([], undefined, "low")).toBeNull();
    expect(effortFor(["low"], undefined, null)).toBeNull();
    expect(stepEffort({ steps: ["low", "high"], value: "high" }, 1)).toBe("high");
    expect(stepEffort({ steps: ["low", "high"], value: "high" }, -1)).toBe("low");
  });
});
