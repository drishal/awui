import { configSummary, levelTitle, modelSummary } from "../../../src/web/config-summary.js";
import type { Fn, GoldenModule } from "./types.js";

const models = [{ key: "fake/echo", provider: "fake", id: "echo", name: "Fake Echo", reasoning: true }, { key: "zeta/glm", provider: "zeta", id: "glm", name: "GLM-5.3-Flash", reasoning: false }];
const modes = [{ id: "default", label: "Ask first", description: "Asks before edits" }];
const harnesses = [{ id: "fake", displayName: "Pi" }];
const caps = (model = true, thinking = true, permission = false, agent = false) => ({ supportsModelSelection: model, supportsThinkingLevel: thinking, supportsPermissionMode: permission, supportsAgentSelection: agent });
const config = (over: Record<string, unknown> = {}) => ({ model: "fake/echo", models, thinkingLevel: "high", permissionMode: null, permissionModes: modes, ...over });
const chat = (capabilities = caps(), values: Record<string, unknown> = {}, harnessId = "fake") => ({ harnessId, capabilities, config: config(values) });
const moa = [{ key: "moa/default", provider: "moa", providerName: "Mixture of Agents", id: "default", name: "default" }];
const agents = [{ id: "orchestrator", label: "Orchestrator", description: "Plugin role" }];
const cases: Array<[string, unknown[]]> = [
  ...["xhigh", "max", "minimal", "default", "high", "", "élevé", "xHigh"].map((level): [string, unknown[]] => ["levelTitle", [level]]),
  ["configSummary", [chat(), harnesses]],
  ["configSummary", [chat(caps(), { model: "moa/default", models: moa }), harnesses]],
  ["configSummary", [chat(caps(true, true, true), { permissionMode: "default" }), harnesses]],
  ["configSummary", [chat(caps(true, true, false), { permissionMode: "default" }), harnesses]],
  ["configSummary", [chat(caps(false, false)), harnesses]],
  ["configSummary", [chat(caps(true, false), { model: "unknown/key", thinkingLevel: null }, "claude"), harnesses]],
  ["configSummary", [chat(caps(true, true, false, true), { agent: "orchestrator", agents }), harnesses]],
  ["configSummary", [chat(caps(true, true, false, true), { agent: "missing", agents }), harnesses]],
  ["configSummary", [chat(caps(true, true, false, true), { agent: null, agents }), harnesses]],
  ["configSummary", [chat(caps(true, true, true, true), { agent: "orchestrator", agents, permissionMode: "unknown" }), harnesses]],
  ["configSummary", [chat(caps(true, true, true), { thinkingLevel: null, permissionMode: null }), harnesses]],
  ["configSummary", [chat(caps(false, false, true, true), { agent: "orchestrator", agents, permissionMode: "default" }), harnesses]],
  ["configSummary", [chat(caps(true, true), { model: null }), harnesses]],
  ["configSummary", [chat(caps(true, false), { thinkingLevel: "xhigh" }), harnesses]],
  ["modelSummary", [chat()]],
  ["modelSummary", [chat(caps(true, true, true), { permissionMode: "default" })]],
  ["modelSummary", [chat(caps(true, false))]],
  ["modelSummary", [chat(caps(true, true), { model: null })]],
  ["modelSummary", [chat(caps(true, false), { model: null })]],
  ["modelSummary", [chat(caps(true, true, false, true), { agent: "orchestrator", agents })]],
  ["modelSummary", [chat(caps(true, true, false, true), { agent: null, agents, thinkingLevel: null })]],
  ["modelSummary", [chat(caps(false, false, false, true), { agent: null, agents })]],
  ["modelSummary", [chat(caps(false, false))]],
];

export const golden: GoldenModule = { name: "config-summary", fns: { configSummary, levelTitle, modelSummary } as Record<string, Fn>, cases };
