// The model admission rule is a small pure ceiling shared by delegate_task and resident_agent.
import { describe, expect, it } from "vitest";
import { allowedModelAlternatives, modelAllowed, modelRefusal, modelRuleMatches } from "../../src/server/orchestration/model-policy.js";

const alternatives = (rule: string, harnessId: string, model?: string) => modelRuleMatches(rule, harnessId, model);

describe("orchestration model allowlists", () => {
  it("matches the canonical harness/model key, including provider/model paths", () => {
    expect(alternatives("pi/local2/**", "pi", "local2/GLM5")).toBe(true);
    expect(alternatives("pi/local2/*", "pi", "local2/GLM5")).toBe(true);
    expect(alternatives("pi/local2/*", "pi", "local2/deep/model")).toBe(false);
    expect(alternatives("pi/local2/**", "pi", "local2/deep/model")).toBe(true);
    expect(alternatives("pi/local2/GLM5", "pi", "local2/GLM5")).toBe(true);
    expect(alternatives("pi/local2/GLM5", "claude", "local2/GLM5")).toBe(false);
    expect(alternatives("*/haiku", "claude", "haiku")).toBe(true);
    expect(alternatives("**", "pi", "local2/deep/model")).toBe(true);
    expect(alternatives("pi/*", "pi", "local2/GLM5")).toBe(false);
  });

  it("applies allow, then deny, so a mode never widens the ceiling", () => {
    expect(modelAllowed({}, "pi", "local2/GLM5")).toBe(true);
    expect(modelAllowed({ allowedModels: [] }, "pi", "local2/GLM5")).toBe(false);
    expect(modelAllowed({ allowedModels: ["pi/local2/**"] }, "pi", "local2/GLM5")).toBe(true);
    expect(modelAllowed({ allowedModels: ["pi/local2/**"] }, "pi", "another/other")).toBe(false);
    expect(modelAllowed({ allowedModels: ["pi/local2/**"], deniedModels: ["pi/local2/huge"] }, "pi", "local2/huge")).toBe(false);
    expect(modelAllowed({ deniedModels: ["pi/local2/huge"] }, "pi", "local2/other")).toBe(true);
    expect(modelAllowed({ deniedModels: ["pi/local2/huge"], allowedModels: ["pi/local2/huge"] }, "pi", "local2/huge")).toBe(false);
  });

  it("names bounded allowed alternatives and explains a refusal", () => {
    expect(allowedModelAlternatives({ allowedModels: ["pi/local2/**", "claude/sonnet", "pi/other"] }, "pi")).toEqual(["pi/local2/**", "pi/other"]);
    expect(modelRefusal({ allowedModels: ["pi/local2/**"] }, "pi", "local2/other", "Review bot")).toContain("Allowed alternatives: pi/local2/**");
    expect(modelRefusal({ allowedModels: [] }, "pi", "local2/other")).toContain("No model alternatives are allowed");
    expect(modelRefusal({ deniedModels: ["pi/local2/**"] }, "pi", "local2/GLM5")).toContain("Denied models win");
  });
});
