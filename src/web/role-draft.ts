// Settings → Agents' delegation roles, the pure side: execution calls a role's description `route` and holds one
// concrete model key (Pi's `provider/model`, Codex's bare `gpt-6-luna`); this form edits those as words and removable model chips. The chips share the outer
// allow/deny glob model, but a wildcard is not silently stored as a concrete target. Advanced saved fields are preserved.
import type { DelegationRolePatch, DelegationRoleSettings } from "../shared/protocol.js";
import type { ModelPolicy } from "../shared/model-policy.js";
import { modelAllowed, modelRuleMatches } from "../shared/model-policy.js";

export interface RoleDraft {
  name: string;
  description: string;
  prompt: string;
  harness: string;
  /** Harness-qualified globs; an empty list is the selected harness's default, at most one concrete target is saved. */
  models: string[];
  thinkingLevel: string;
  readOnly: boolean;
  /** Only a starter sets it (the fixer's worktree); otherwise the saved role's own stays. This form does not edit it. */
  isolation?: "none" | "worktree";
}

export interface RoleRule {
  maxPerTask?: string;
  maxConcurrent?: string;
  maxPerSession?: string;
  maxDepth?: string;
}

export interface RoleBounds {
  maxLiveTasks: number;
  maxTasksPerChat: number;
  maxDepth: number;
}

export interface RolePolicyContext {
  policy: ModelPolicy;
  bounds: RoleBounds;
}

/** The saved role as an editable draft. An omitted access has the server's read-only default. */
export function roleDraftOf(role: DelegationRoleSettings): RoleDraft {
  return {
    name: role.id,
    description: role.route,
    prompt: role.prompt ?? "",
    harness: role.harness ?? "",
    models: role.model ? [`${role.harness ?? "*"}/${role.model}`] : [],
    thinkingLevel: role.thinkingLevel ?? "",
    readOnly: role.access !== "write",
  };
}

/** A new card starts safe and with no default materialised into storage. */
export function newRoleDraft(harness: string): RoleDraft {
  return { name: "", description: "", prompt: "", harness, models: [], thinkingLevel: "", readOnly: true };
}

const same = (a: string[], b: string[]) => a.length === b.length && a.every((entry, i) => entry === b[i]);

/** Only these edited fields decide dirty state, in their existing order. */
export function rolesChanged(drafts: RoleDraft[], saved: DelegationRoleSettings[]): boolean {
  return drafts.length !== saved.length || drafts.some((draft, i) => {
    const before = saved[i];
    if (!before) return true;
    const original = roleDraftOf(before);
    return draft.name !== original.name || draft.description !== original.description || draft.prompt !== original.prompt || draft.harness !== original.harness || !same(draft.models, original.models) || draft.thinkingLevel !== original.thinkingLevel || draft.readOnly !== original.readOnly;
  });
}

export function roleModelGlob(harness: string, model: string): string {
  return `${harness.trim()}/${model.trim()}`;
}

/** Add a candidate chip or refuse it without changing the list. Exact duplicate chips are never useful. */
export function addRoleModel(models: string[], rule: string): { ok: boolean; models: string[]; issue: string | null } {
  const glob = rule.trim();
  if (!/^\S+\/\S+$/.test(glob)) return { ok: false, models, issue: "A model pattern must be a harness/model glob." };
  if (glob.length > 512) return { ok: false, models, issue: "A model pattern must be at most 512 characters." };
  if (models.includes(glob)) return { ok: false, models, issue: `${glob} is already in this role.` };
  // A stored role has one model. Keeping alternatives here would make the visible chips disagree with the saved target.
  if (models.length > 0) return { ok: false, models, issue: "Remove the current model before choosing another." };
  return { ok: true, models: [glob], issue: null };
}

export function removeRoleModel(models: string[], rule: string): string[] {
  return models.filter((model) => model !== rule);
}

/** The model a chip can save, or null for the harness default. Glob chips are selection helpers, not execution syntax. */
export function concreteRoleModel(draft: Pick<RoleDraft, "models">): string | null {
  const rule = draft.models[0]?.trim();
  if (!rule || draft.models.length !== 1) return null;
  const separator = rule.indexOf("/");
  const model = rule.slice(separator + 1);
  return model.includes("*") || model.includes("?") ? null : model;
}

/** Why the card cannot be saved, with no invented catalogue or capability claim. */
export function roleIssue(draft: RoleDraft, all: RoleDraft[] = [draft], context: Partial<RolePolicyContext> = {}): string | null {
  const name = draft.name.trim();
  if (!/^[a-z][a-z0-9-]{0,63}$/.test(name)) return "A role name starts with a lowercase letter and uses only lowercase letters, digits, and dashes (at most 64 characters).";
  if (all.some((other) => other !== draft && other.name.trim() === name)) return `The role ${name} is already defined.`;
  const description = draft.description.trim();
  if (!description) return "A role needs a description a delegating agent can use.";
  if (description.length > 2_000) return "A role description must be at most 2000 characters.";
  if (draft.prompt.length > 16_000) return "Role instructions must be at most 16000 characters.";
  const harness = draft.harness.trim();
  if (harness && !/^[a-z0-9][a-z0-9-]{0,63}$/.test(harness)) return "A role harness must be a lowercase harness id.";
  if (draft.models.length > 1) return "Choose one concrete model; remove an extra pattern first.";
  if (draft.models.some((rule) => !/^\S+\/\S+$/.test(rule.trim()) || rule.trim().length > 512)) return "Every model pattern must be a harness/model glob of at most 512 characters.";
  if (!harness && draft.models.length > 0) return "Choose a harness before adding model patterns.";
  if (draft.models.some((rule) => rule.slice(0, rule.indexOf("/")) !== harness)) return "A role's model pattern must select its own harness.";
  if (!concreteRoleModel(draft) && draft.models.length > 0) return "Choose a concrete model, or remove the pattern to use the harness default.";
  if (draft.thinkingLevel.trim().length > 64) return "A thinking level must be 1–64 characters.";
  if (context.policy && harness && !modelAllowed(context.policy, harness, concreteRoleModel(draft))) return "This role's model is outside the allowed delegation models.";
  if (context.policy && harness && context.policy.allowedModels && context.policy.allowedModels.length > 0 && draft.models.length === 0 && !(context.policy.allowedModels ?? []).some((rule) => modelRuleMatches(rule, harness, null))) return "The overall model rules need a delegation default for this harness.";
  return null;
}

/** Optional numeric controls use the same caps and cross-field refusals as the Rust role validator. */
export function roleRulesIssue(rules: RoleRule, bounds: RoleBounds): string | null {
  const at = (key: keyof RoleRule) => rules[key]?.trim() ? Number(rules[key]) : undefined;
  for (const key of ["maxPerTask", "maxConcurrent", "maxPerSession", "maxDepth"] as const) {
    const value = at(key);
    if (value === undefined) continue;
    if (!Number.isInteger(value)) return `${key} must be a whole number.`;
    if (key !== "maxDepth" && value < 1) return `${key} must be at least 1.`;
    if (key === "maxDepth" && value < 0) return "maxDepth must be 0 or more.";
    if (key === "maxDepth" && value > bounds.maxDepth) return `maxDepth must not exceed the overall bound ${bounds.maxDepth}.`;
    if ((key === "maxPerTask" || key === "maxConcurrent") && value > bounds.maxLiveTasks) return `${key} must not exceed the overall bound ${bounds.maxLiveTasks}.`;
    if (key === "maxPerSession" && value > bounds.maxTasksPerChat) return `maxPerSession must not exceed the overall bound ${bounds.maxTasksPerChat}.`;
  }
  const perTask = at("maxPerTask");
  const session = at("maxPerSession");
  const concurrent = at("maxConcurrent");
  if (perTask !== undefined && session !== undefined && perTask > session) return "maxPerTask must not exceed maxPerSession.";
  if (perTask !== undefined && concurrent !== undefined && concurrent > perTask) return "maxConcurrent must not exceed maxPerTask.";
  return null;
}

export function rolesIssue(drafts: RoleDraft[], context: Partial<RolePolicyContext> = {}): string | null {
  for (const draft of drafts) {
    const issue = roleIssue(draft, drafts, context);
    if (issue) return draft.name.trim() ? `${draft.name.trim()}: ${issue}` : issue;
  }
  return null;
}

/** The complete wire entry: fields outside this card survive, while this card's own spelling is canonical. */
export function rolePatchOf(draft: RoleDraft, saved?: DelegationRoleSettings): DelegationRolePatch {
  return {
    ...saved,
    id: draft.name.trim(),
    route: draft.description.trim(),
    prompt: draft.prompt.trim(),
    access: draft.readOnly ? "read-only" : "write",
    isolation: draft.isolation ?? saved?.isolation ?? "none",
    harness: draft.harness.trim() || null,
    model: concreteRoleModel(draft),
    thinkingLevel: draft.thinkingLevel.trim() || null,
  };
}

export function rolesPatchOf(drafts: RoleDraft[], saved: DelegationRoleSettings[]): DelegationRolePatch[] {
  return drafts.map((draft, i) => rolePatchOf(draft, saved[i]));
}
