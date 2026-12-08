import type { ModelInfo, ModelPrefs } from "../../../src/shared/protocol.js";
import { addCustomModel, applyModelPrefs, customModelInfo, isModelKey, NO_MODEL_PREFS, removeCustomModel, toggleFavoriteModel, toggleHiddenModel } from "../../../src/shared/model-prefs.js";
import type { GoldenModule } from "./types.js";

const model = (key: string): ModelInfo => ({ key, provider: key.split("/")[0] ?? "", id: key.split("/").slice(1).join("/"), name: key.split("/").slice(1).join("/"), levels: [] });
const listed = [model("a/one"), model("a/two"), model("b/three"), model("b/four")];
const detailed = { ...model("detailed/model"), providerName: "Provider", reasoning: true, vision: false, levels: ["low", "high"] };
const prefs: ModelPrefs = { favorites: ["b/three", "a/two"], hidden: ["a/one", "b/four"], custom: [{ key: "c/five", name: "Five" }, { key: "a/two" }] };
const cases: Array<[string, unknown[]]> = [];
for (const key of ["anthropic/claude-opus-5-5", "local/llama/3.3:70b", "opus", "a /b", "a/ b", "/b", "a/", "a//b", "ab", "a/b", "a\u00a0/b", "é/范".repeat(85), "é/范".repeat(86)]) cases.push(["isModelKey", [key]]);
for (const value of [{ key: "c/five" }, { key: "c/five", name: "Five" }, { key: "local/llama/3.3:70b" }]) cases.push(["customModelInfo", [value]]);
for (const [models, value, keep] of [
  [listed, null, []], [listed, NO_MODEL_PREFS, []], [listed, prefs, []],
  [listed, prefs, ["a/one", "b/four", null]], [listed, { ...NO_MODEL_PREFS, hidden: ["a/one", "b/four"] }, ["a/one", null]],
  [[...listed, detailed], { ...prefs, favorites: ["detailed/model", ...prefs.favorites], custom: [...prefs.custom, { key: "detailed/model" }] }, ["detailed/model"]],
] as const) cases.push(["applyModelPrefs", [models, value, keep]]);
for (const [key, value] of [
  ["b/three", { favorites: ["a/one"], hidden: ["b/three"], custom: [] }],
  ["b/three", { favorites: ["b/three", "a/one"], hidden: [], custom: [] }],
  ["b/three", { favorites: ["b/three", "a/one", "b/three", ...Array.from({ length: 35 }, (_, n) => `p/${n}`)], hidden: [], custom: [] }],
] as const) cases.push(["toggleFavoriteModel", [value, key]]);
for (const [key, value] of [
  ["a/one", { favorites: ["b/three", "a/one"], hidden: [], custom: [] }],
  ["a/one", { favorites: ["b/three"], hidden: ["a/one"], custom: [] }],
] as const) cases.push(["toggleHiddenModel", [value, key]]);
const custom = addCustomModel(addCustomModel(NO_MODEL_PREFS, { key: "c/five" }), { key: "c/five", name: "Five" });
cases.push(["addCustomModel", [NO_MODEL_PREFS, { key: "c/five" }]], ["addCustomModel", [{ ...NO_MODEL_PREFS, custom: [{ key: "c/five" }] }, { key: "c/five", name: "Five" }]],
  ["addCustomModel", [{ ...NO_MODEL_PREFS, custom: Array.from({ length: 65 }, (_, n) => ({ key: `p/${n}` })) }, { key: "new/model", name: "New" }]],
  ["removeCustomModel", [toggleFavoriteModel(custom, "c/five"), "c/five"]], ["removeCustomModel", [NO_MODEL_PREFS, "c/five"]]);
export const golden: GoldenModule = { name: "model-prefs", fns: { isModelKey, customModelInfo, applyModelPrefs: (models: ModelInfo[], value: ModelPrefs | null, keep: Array<string | null>) => applyModelPrefs(models, value ?? undefined, keep), toggleFavoriteModel, toggleHiddenModel, addCustomModel, removeCustomModel }, cases };
