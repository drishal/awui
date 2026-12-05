import { describe, expect, it } from "vitest";
import type { ModelInfo } from "../../src/shared/protocol.js";
import { addDelegationModelRule, matchesKnownModel, modelGlob, validateDelegationModelRule } from "../../src/web/components/DelegationModelList.js";

const models: ModelInfo[] = [
  { key: "acme/gpt-5.5", provider: "acme", id: "gpt-5.5", name: "GPT-5.5" },
  { key: "acme/gpt-5.5-mini", provider: "acme", id: "gpt-5.5-mini", name: "GPT-5.5 Mini" },
];

describe("delegation model list helpers", () => {
  it("builds the stored glob from a picked model", () => {
    expect(modelGlob("fake", models[1]!)).toBe("fake/acme/gpt-5.5-mini");
  });

  it("accepts the same glob shapes as the server schema", () => {
    expect(validateDelegationModelRule("pi/local2/**")).toBeNull();
    expect(validateDelegationModelRule("claude/opus")).toBeNull();
  });

  it("rejects a glob that the server schema would reject", () => {
    expect(validateDelegationModelRule("pi")).toBe("must be a harness/model glob");
    expect(validateDelegationModelRule("pi/model with space")).toBe("must be a harness/model glob");
  });

  it("flags a pattern that matches no known model when a catalog is loaded", () => {
    const catalogs = { fake: { models, error: null } };
    expect(matchesKnownModel("fake/acme/gpt-5.5", catalogs, ["fake"])).toBe(true);
    expect(matchesKnownModel("fake/acme/nope", catalogs, ["fake"])).toBe(false);
    expect(matchesKnownModel("missing/model", catalogs, ["fake"])).toBe(false);
    expect(matchesKnownModel("pi/local2/**", catalogs, ["fake", "pi"])).toBeNull();
    expect(matchesKnownModel("other/acme/gpt-5.5", {}, [])).toBeNull();
  });
});

describe("delegation model list add", () => {
  it("ignores a duplicate", () => {
    const out = addDelegationModelRule(["pi/local2/**"], "pi/local2/**");
    expect(out.next).toEqual(["pi/local2/**"]);
    expect(out.error).toBeNull();
    expect(out.hint).toContain("already in the list");
  });

  it("adds a valid pattern", () => {
    const out = addDelegationModelRule(["pi/local2/**"], "claude/opus");
    expect(out.next).toEqual(["pi/local2/**", "claude/opus"]);
    expect(out.error).toBeNull();
  });

  it("rejects an invalid pattern with the schema message", () => {
    expect(addDelegationModelRule([], "pi").error).toBe("must be a harness/model glob");
    expect(addDelegationModelRule([], "pi/model with space").error).toBe("must be a harness/model glob");
  });
});
