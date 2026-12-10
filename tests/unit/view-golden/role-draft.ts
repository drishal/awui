import * as roleDraft from "../../../src/web/role-draft.js";
import type { DelegationRoleSettings } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";

const saved: DelegationRoleSettings = { id: "explorer", route: "Find concrete evidence and cite file:line.", prompt: "Read only; report unknowns.", access: "read-only", isolation: "none", harness: "fake", model: "acme/gpt-5.5-mini", thinkingLevel: "low", fallbackHarness: "fake-b", maxPerTask: 3, maxConcurrent: 1, maxPerSession: 8, maxDepth: 0 };
const draft = roleDraft.roleDraftOf(saved);
const bounds = { maxLiveTasks: 12, maxTasksPerChat: 32, maxDepth: 2 };

export const golden: GoldenModule = {
  name: "role-draft",
  fns: roleDraft as unknown as Record<string, Fn>,
  cases: [
    ["roleDraftOf", [saved]],
    ["roleDraftOf", [{ id: "reviewer", route: "Review concrete changes." }]],
    ["newRoleDraft", ["fake"]],
    ["rolesChanged", [[draft], [saved]]],
    ["rolesChanged", [[{ ...draft, readOnly: false }], [saved]]],
    ["rolesChanged", [[], [saved]]],
    ["roleModelGlob", [" fake ", " acme/good "]],
    ["addRoleModel", [[], "fake/acme/good"]],
    ["addRoleModel", [[], "not-a-glob"]],
    ["addRoleModel", [["fake/acme/good"], "fake/acme/good"]],
    ["addRoleModel", [["fake/acme/good"], "fake/acme/other"]],
    ["removeRoleModel", [["fake/acme/good", "fake/acme/other"], "fake/acme/good"]],
    ["concreteRoleModel", [draft]],
    ["concreteRoleModel", [{ ...draft, models: ["fake/**"] }]],
    ["roleIssue", [draft, [draft]]],
    ["roleIssue", [{ ...draft, name: "Bad name" }, [{ ...draft, name: "Bad name" }]]],
    ["roleIssue", [draft, [draft, { ...draft }]]],
    ["roleIssue", [draft, [draft, { ...draft, description: "" }]]],
    ["roleIssue", [draft, [draft, { ...draft, models: ["fake/**"] }]]],
    ["roleIssue", [draft, [draft, { ...draft, models: ["other/acme/gpt"] }]]],
    ["roleIssue", [draft, [draft], { policy: { allowedModels: ["fake/acme/**"], deniedModels: [] }, bounds }]],
    ["roleIssue", [draft, [draft], { policy: { allowedModels: ["fake/other/**"], deniedModels: [] }, bounds }]],
    ["roleRulesIssue", [{ maxPerTask: "2", maxConcurrent: "1", maxPerSession: "8", maxDepth: "0" }, bounds]],
    ["roleRulesIssue", [{ maxConcurrent: "0" }, bounds]],
    ["roleRulesIssue", [{ maxPerTask: "13" }, bounds]],
    ["roleRulesIssue", [{ maxDepth: "3" }, bounds]],
    ["roleRulesIssue", [{ maxPerTask: "2", maxConcurrent: "3" }, bounds]],
    ["rolesIssue", [[roleDraft.newRoleDraft("fake")]]],
    ["rolePatchOf", [draft, saved]],
    ["rolePatchOf", [{ ...draft, readOnly: false, description: " Check changes. " }, saved]],
    ["rolePatchOf", [roleDraft.newRoleDraft("fake")]],
    ["rolesPatchOf", [[draft], [saved]]],
  ],
};
