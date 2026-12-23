import { levelWord, modelFamily, modelFilters, modelMark, nameParts, sameNames } from "../../../src/web/model-rows.js";
import type { ModelInfo } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";
const m = (provider: string, id: string, name: string, extra: Partial<ModelInfo> = {}): ModelInfo => ({ key: `${provider}/${id}`, provider, id, name, ...extra });
const names = ["Claude Sonnet 5.5", "GPT-5.5 Mini", "Grok 4.7", "DeepSeek V4.1 Flash", "GLM-5.3-Flash", "Kimi K3", "Qwen3.8 Max", "MiniMax M3", "Hy4 Flash", "4.1 mini", "123", "", "Éclair 2", "λ model", "constructor"];
const models = [m("zeta", "a", "Alpha"), m("beta", "a", "Alpha"), m("beta", "b", "Beta", { providerName: "Beta Labs" }), m("beta", "b2", "Beta", { providerName: "Beta Labs" }), m("beta", "c", "Gamma")];
const cases: Array<[string, unknown[]]> = [
  ...names.flatMap((name): Array<[string, unknown[]]> => [["modelFamily", [name]], ["modelMark", [name]]]),
  ["modelFilters", [models, 0, 0, null]], ["modelFilters", [models, 2, 1, "zeta/a"]], ["modelFilters", [models.slice(1), 0, 0, null]], ["modelFilters", [models.slice(1), 1, 0, null]], ["modelFilters", [[], 0, 0, null]],
  ...[undefined, [], ["low"], ["low", "xhigh"], ["low", "max"]].map((levels): [string, unknown[]] => ["levelWord", [m("p", "x", "X", levels ? { levels } : {})]]),
  ["sameNames", [models]], ["sameNames", [models.slice(4)]], ["sameNames", [[]]],
  ...([["GPT-5.5 Mini", "gpt55"], ["GPT-5.5 Mini", "mini gpt"], ["GLM-5.3-Flash", "glm flash"], ["Alpha", ""], ["Alpha", "zzz"], ["Éclair 2", "écl"], ["Claude", "commandcode"], ["Model λ 1", "λ"], ["", "a"]] as const).map((args): [string, unknown[]] => ["nameParts", [...args]]),
];
export const golden: GoldenModule = { name: "model-rows", fns: { modelFamily, modelMark, modelFilters, levelWord, sameNames, nameParts } as unknown as Record<string, Fn>, cases };
