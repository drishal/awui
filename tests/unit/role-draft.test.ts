import { describe, expect, it } from "vitest";
import type { DelegationRoleSettings } from "../../src/shared/protocol.js";
import { addRoleModel, concreteRoleModel, newRoleDraft, removeRoleModel, roleDraftOf, roleIssue, rolePatchOf, roleRulesIssue, rolesChanged, rolesIssue, rolesPatchOf } from "../../src/web/role-draft.js";

const saved: DelegationRoleSettings = {
  id: "explorer",
  route: "Find concrete evidence and cite file:line.",
  prompt: "Read only; report unknowns.",
  access: "read-only",
  isolation: "none",
  harness: "fake",
  model: "acme/gpt-5.5-mini",
  thinkingLevel: "low",
  fallbackHarness: "fake-b",
  maxPerTask: 3,
  maxConcurrent: 1,
  maxPerSession: 8,
  maxDepth: 0,
};

describe("delegation role drafts", () => {
  it("round-trips the edited fields and preserves advanced execution fields", () => {
    const draft = roleDraftOf(saved);
    expect(rolesChanged([draft], [saved])).toBe(false);
    expect(rolePatchOf(draft, saved)).toEqual(saved);
    expect(rolesPatchOf([draft], [saved])).toEqual([saved]);
    const changed = { ...draft, description: "  Check changed code.  ", readOnly: false };
    expect(rolesChanged([changed], [saved])).toBe(true);
    expect(rolePatchOf(changed, saved)).toEqual({ ...saved, route: "Check changed code.", access: "write" });
  });

  it("starts a new role read-only with the harness's own model default", () => {
    const draft = newRoleDraft("fake");
    expect(draft.readOnly).toBe(true);
    expect(rolePatchOf(draft)).toMatchObject({ harness: "fake", model: null, thinkingLevel: null, access: "read-only", isolation: "none" });
  });

  it("adds and removes model chips without accepting malformed or ambiguous storage", () => {
    expect(addRoleModel([], "fake/acme/gpt-5.5-mini")).toEqual({ ok: true, models: ["fake/acme/gpt-5.5-mini"], issue: null });
    expect(addRoleModel([], "model")).toMatchObject({ ok: false });
    expect(addRoleModel(["fake/acme/gpt"], "fake/other/model")).toMatchObject({ ok: false });
    expect(addRoleModel(["fake/acme/gpt"], "fake/acme/gpt")).toMatchObject({ ok: false });
    expect(removeRoleModel(["fake/acme/gpt"], "fake/acme/gpt")).toEqual([]);
    expect(concreteRoleModel({ models: ["fake/acme/gpt"] })).toBe("acme/gpt");
    expect(concreteRoleModel({ models: ["fake/**"] })).toBeNull();
    expect(roleIssue({ ...roleDraftOf(saved), models: ["fake/**"] })).toMatch(/concrete model/);
    expect(roleIssue({ ...roleDraftOf(saved), models: ["other/acme/gpt"] })).toMatch(/own harness/);
  });

  it("refuses invalid ids, duplicate names, missing routes, and overlong text", () => {
    const good = roleDraftOf(saved);
    expect(roleIssue(good)).toBeNull();
    expect(roleIssue({ ...good, name: "Bad name" })).toMatch(/lowercase/);
    expect(roleIssue({ ...good, name: "e".repeat(65) })).toMatch(/64/);
    expect(roleIssue({ ...good, name: "other" }, [good, { ...good, id: "other" } as never])).toBeNull();
    expect(roleIssue(good, [good, { ...good }])).toMatch(/already defined/);
    expect(roleIssue({ ...good, description: "  " })).toMatch(/needs a description/);
    expect(roleIssue({ ...good, description: "r".repeat(2001) })).toMatch(/2000/);
    expect(roleIssue({ ...good, prompt: "p".repeat(16001) })).toMatch(/16000/);
    expect(roleIssue({ ...good, thinkingLevel: "x".repeat(65) })).toMatch(/64/);
    expect(rolesIssue([])).toBeNull();
    expect(rolesIssue([{ ...good, name: "new", description: "" }])).toMatch(/^new:/);
  });

  it("checks the selected concrete model against the outer model policy", () => {
    const draft = roleDraftOf(saved);
    expect(roleIssue(draft, [draft], { policy: { allowedModels: ["fake/acme/**"], deniedModels: [] } })).toBeNull();
    expect(roleIssue(draft, [draft], { policy: { deniedModels: ["fake/acme/gpt-5.5-mini"] } })).toMatch(/outside/);
    expect(roleIssue(draft, [draft], { policy: { allowedModels: ["fake/other/**"] } })).toMatch(/outside/);
  });

  it("applies the execution caps and cross-field refusals without filling defaults", () => {
    const bounds = { maxLiveTasks: 12, maxTasksPerChat: 32, maxDepth: 2 };
    expect(roleRulesIssue({ maxPerTask: "", maxDepth: "" }, bounds)).toBeNull();
    expect(roleRulesIssue({ maxPerTask: "2", maxConcurrent: "1", maxPerSession: "8", maxDepth: "0" }, bounds)).toBeNull();
    expect(roleRulesIssue({ maxConcurrent: "0" }, bounds)).toMatch(/at least 1/);
    expect(roleRulesIssue({ maxPerTask: "1.5" }, bounds)).toMatch(/whole/);
    expect(roleRulesIssue({ maxDepth: "3" }, bounds)).toMatch(/bound 2/);
    expect(roleRulesIssue({ maxPerTask: "13" }, bounds)).toMatch(/bound 12/);
    expect(roleRulesIssue({ maxPerSession: "33" }, bounds)).toMatch(/bound 32/);
    expect(roleRulesIssue({ maxPerTask: "8", maxConcurrent: "9" }, bounds)).toMatch(/Concurrent/);
    expect(roleRulesIssue({ maxPerTask: "8", maxPerSession: "7" }, bounds)).toMatch(/PerTask/);
  });
});

describe("starter roles", () => {
  it("match the Rust list and add only what is missing, the fixer keeping its worktree", async () => {
    const { readFileSync } = await import("node:fs");
    const { STARTER_ROLES, missingStarters } = await import("../../src/shared/starter-roles.js");
    const rust = JSON.parse(readFileSync(new URL("../../crates/awui-api/src/starter_roles.json", import.meta.url), "utf8"));
    expect(STARTER_ROLES).toEqual(rust);
    expect(missingStarters(["oracle"]).map((role) => role.id)).toEqual(["explorer", "designer", "fixer"]);
    const starter = missingStarters([]).find((role) => role.id === "fixer") as DelegationRoleSettings;
    const fixer = rolePatchOf({ ...roleDraftOf(starter), isolation: starter.isolation });
    expect(fixer).toMatchObject({ id: "fixer", access: "write", isolation: "worktree", harness: null, model: null });
  });
});
