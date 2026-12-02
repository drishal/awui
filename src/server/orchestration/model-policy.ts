// Server-side model admission for agent-delegated work. A config.yml allowlist is the outer
// ceiling; a denied model is always refused, including a narrower mode or harness override.
// Full-string globs cover the canonical `harness/provider/model` key: `*` stays inside one `/`
// segment and `**` may cross it. Regex syntax in a rule is literal, so `.` is only a dot.

/** Match one full `harness/provider/model` glob against a canonical model key. */
export function modelRuleMatches(rule: string, harnessId: string, model: string | null | undefined): boolean {
  const source = rule.trim();
  if (source === "") return false;
  const separator = source.indexOf("/");
  // A harness matches only its own rule; `**/` never swallows its segment.
  if (!globSegment(harnessId, separator < 0 ? source : source.slice(0, separator))) return false;
  return separator < 0 || globPath(model ?? "", source.slice(separator + 1));
}

function globSegment(value: string, rule: string): boolean {
  const pattern = escapeRegexp(rule).replaceAll("*", "[^/]*").replaceAll("\\?", "[^/]");
  return new RegExp(`^${pattern}$`).test(value);
}

function globPath(value: string, rule: string): boolean {
  const special = new Set(["\\", "^", "$", ".", "|", "(", ")", "[", "]", "{", "}", "+"]);
  let pattern = "^";
  for (let i = 0; i < rule.length; i++) {
    const c = rule[i] as string;
    if (c === "*") {
      const double = rule[i + 1] === "*";
      pattern += double ? ".*" : "[^/]*";
      if (double) i++;
    } else if (c === "?") pattern += "[^/]";
    else if (special.has(c)) pattern += `\\${c}`;
    else pattern += c;
  }
  return new RegExp(`${pattern}$`).test(value);
}

function escapeRegexp(value: string): string {
  return value.replace(/[\\^$.|()[\]{}+]/g, "\\$&");
}

export type ModelPolicy = { allowedModels?: string[] | undefined; deniedModels?: string[] | undefined };

/** Whether this effective target is permitted. With no allowedModels, everything not denied is allowed. */
export function modelAllowed(policy: ModelPolicy, harnessId: string, model: string | null | undefined): boolean {
  const allowed = (policy.allowedModels ?? []).some((rule) => modelRuleMatches(rule, harnessId, model));
  const denied = (policy.deniedModels ?? []).some((rule) => modelRuleMatches(rule, harnessId, model));
  return !denied && (policy.allowedModels === undefined || allowed);
}

/** Which configured allow patterns a refusal can name, never an unbounded full model catalog. */
export function allowedModelAlternatives(policy: ModelPolicy, harnessId: string): string[] {
  return (policy.allowedModels ?? [])
    .filter((rule) => rule.startsWith(`${harnessId}/`) || modelRuleMatches(rule, harnessId, ""))
    .map((rule) => rule.trim())
    .filter((rule) => rule.length > 0)
    .slice(0, 16);
}

export function modelRefusal(policy: ModelPolicy, harnessId: string, model: string | null | undefined, source?: string): string {
  const key = `${harnessId}/${model ?? "(harness default)"}`;
  const alternatives = allowedModelAlternatives(policy, harnessId);
  return `Model ${key}${source ? ` from ${source}` : ""} is not allowed by orchestration. ` +
    (alternatives.length > 0 ? `Allowed alternatives: ${alternatives.join(", ")}. ` : "No model alternatives are allowed for this harness. ") +
    (policy.allowedModels === undefined ? "Denied models win over the default allow-all rule." : "The allowlist is an outer ceiling: a narrower permission mode cannot restore access.");
}
