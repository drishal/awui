import { allowedModelAlternatives, modelAllowed, modelRefusal, modelRuleMatches } from "../../../src/shared/model-policy.js";
import type { GoldenModule } from "./types.js";

const policy = (allowedModels?: string[], deniedModels?: string[]) => ({ ...(allowedModels === undefined ? {} : { allowedModels }), ...(deniedModels === undefined ? {} : { deniedModels }) });
const rules = ["", " ", "pi", "other", "pi/", "pi/*", "pi/**", "pi/a?c", "pi/[ab].+", "pi\\\\?*/x", "pi/a.b", "pi/a+b", "pi/(a)", "pi/**/model", "*/provider/model", "**/provider/model", "pi*/*", "pi/provider/mo?el", "pi/provider/??", "pi/é?", "\uFEFFpi/provider/model\u00a0"];
const models: Array<string | null | undefined> = [null, undefined, "", "a", "a/b", "provider/model", "provider/moXel", "provider/é", "provider/😀", "a.c", "a+c", "(a)", "a?c", "abc", "ac", "[ab].+", "x/y/model", "éx", "é/范"];
const policies = [
  policy(), policy([]), policy(undefined, []), policy(["pi/provider/**"]), policy(["pi/provider/**"], ["pi/provider/bad"]),
  policy([" pi/a ", "other/b", "pi/**", "pi/c"]), policy(Array.from({ length: 20 }, (_, i) => `pi/model-${i}`)),
  policy(["*/provider/model", "pi/a", "other/**"]), policy(["", "  ", "other/*"], ["other/*", "**/denied"]),
];
const cases: Array<[string, unknown[]]> = [];
for (const rule of rules) for (const model of models) cases.push(["modelRuleMatches", [rule, "pi", model]]);
for (const rule of ["pi*/provider/model", "pi/", "*", "**"]) for (const harness of ["pi", "pi-v2", "other", ""]) cases.push(["modelRuleMatches", [rule, harness, "provider/model"]]);
for (const value of policies) for (const model of ["provider/model", "provider/bad", null, "denied", "a"]) cases.push(["modelAllowed", [value, "pi", model]]);
for (const value of policies) for (const harness of ["pi", "other", ""]) cases.push(["allowedModelAlternatives", [value, harness]]);
for (const value of policies.slice(0, 7)) cases.push(["modelRefusal", [value, "pi", null, undefined]], ["modelRefusal", [value, "pi", "provider/bad", "permission mode"]]);
export const golden: GoldenModule = { name: "model-policy", fns: { modelRuleMatches, modelAllowed, allowedModelAlternatives, modelRefusal }, cases };
