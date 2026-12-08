import { chipWords } from "../../../src/web/model-label.js";
import type { ModelInfo } from "../../../src/shared/protocol.js";
import type { Fn, GoldenModule } from "./types.js";
const models: ModelInfo[] = [
  { key: "deepseek/flash", provider: "deepseek", id: "flash", name: "DeepSeek V4.1 Flash", reasoning: true, levels: ["off", "low", "high", "max"] },
  { key: "deepseek/pro", provider: "deepseek", id: "pro", name: "DeepSeek V4.1 Pro" },
  { key: "moa/default", provider: "moa", providerName: "Mixture of Agents", id: "default", name: "default", reasoning: true },
  { key: "acme/new", provider: "acme", id: "new", name: "New" },
  { key: "acme/reason", provider: "acme", id: "reason", name: "Reason", reasoning: true },
  { key: "acme/false", provider: "acme", id: "false", name: "False", reasoning: false },
];
const inputs = [
  { models, thinkingLevels: ["off", "low", "max"], defaultModel: { model: "deepseek/flash", thinkingLevel: "max" } },
  { models, thinkingLevels: [], defaultModel: { model: "moa/default", thinkingLevel: null } },
  { models, defaultModel: { model: "deepseek/pro", thinkingLevel: "max" } }, { models, defaultModel: null }, { defaultModel: null, fallback: "No model" },
  { models, defaultModel: { model: "deepseek/flash", thinkingLevel: "max" }, model: "acme/new" },
  { models, defaultModel: { model: "deepseek/flash", thinkingLevel: "max" }, model: "deepseek/pro", thinkingLevel: "low" },
  { models, defaultModel: { model: "deepseek/flash", thinkingLevel: "max" }, model: "acme/reason", thinkingLevel: "high" },
  { models, model: "reason", thinkingLevel: "xhigh" }, { models, defaultModel: { model: "deepseek/flash", thinkingLevel: "max" }, model: "gone/model" },
  { models, defaultModel: { model: "acme/false", thinkingLevel: "max" } }, { models, model: "acme/false", thinkingLevel: "max" },
  { models, model: "deepseek/pro", thinkingLevel: " " }, { models, defaultModel: { model: "missing", thinkingLevel: "max" } },
  { models: [], defaultModel: { model: "flash", thinkingLevel: "max" }, fallback: "Custom fallback" },
];
export const golden: GoldenModule = { name: "model-label", fns: { chipWords } as unknown as Record<string, Fn>, cases: inputs.map(input => ["chipWords", [input]]) };
