import { compareModels, groupModels, matchRank, normalize } from "../../../src/web/model-search.js";
import type { ModelInfo } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";
const m = (provider: string, id: string, name: string, extra: Partial<ModelInfo> = {}): ModelInfo => ({ key: `${provider}/${id}`, provider, id, name, ...extra });
const models = [
  m("opencode-go", "gpt-5.5", "GPT-5.5"), m("opencode-go", "gpt-5.6-luna", "GPT-5.6-Luna"), m("opencode-go", "glm-5.3-flash", "GLM-5.3-Flash"),
  m("xai-oauth", "grok-4.7", "Grok 4.7"), m("local2", "GLM5", "GLM5"), m("opencode-go", "deepseek-v4.1-flash", "DeepSeek V4.1 Flash"),
  m("zeta", "glm", "GLM-5.3-Flash"), m("fake", "alpha", "Alpha"), m("fake", "echo", "Echo"),
  m("provider", "unknown", "Model λ 1", { providerName: "Virtual Provider" }),
];
const queries = ["", "gpt55", "glm 5.3", "nope", "flash", "xai", "deepseek flash", "local2 glm", "gpt", "5", "zzz", "unknown", "virtual", "λ", " model ", "provider unknown"];
const favorites = [["zeta/glm", "fake/alpha"], [], ["not/there", "fake/echo", "opencode-go/gpt-5.5"]];
const cases: Array<[string, unknown[]]> = [
  ...["", "GPT-5.5", " gpt-5.5  ", "gpt55", "letters λ + 123", "__", "Éclair", "a---b///c"].map((value): [string, unknown[]] => ["normalize", [value]]),
  ...models.flatMap((model): Array<[string, unknown[]]> => queries.map((query): [string, unknown[]] => ["matchRank", [query, model]])),
  ...favorites.flatMap((favorites): Array<[string, unknown[]]> => queries.map((query): [string, unknown[]] => ["compareModels", [models, query, favorites]])),
  ...queries.map((query): [string, unknown[]] => ["groupModels", [models, query, "xai-oauth/grok-4.7"]]),
  ["groupModels", [models, "flash", null]], ["groupModels", [models, "", "not/current"]],
];
export const golden: GoldenModule = { name: "model-search", fns: { normalize, matchRank, compareModels, groupModels } as unknown as Record<string, Fn>, cases };
