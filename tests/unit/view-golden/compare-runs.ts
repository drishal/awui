import { addRun, firstRuns, pickAgent, pickModel, removeRun, runChoices, settleRun, type CompareRun, type RunCatalog } from "../../../src/web/compare-runs.js";
import type { Fn, GoldenModule } from "./types.js";

const model = (key: string, id: string, provider: string, levels?: string[]) => ({ key, id, name: id, provider, ...(levels ? { levels } : {}) });
// The shapes the real agents list: Claude Code by alias, Pi and Hermes by provider, and one model sold twice.
const claude: RunCatalog = { models: [model("default", "claude-opus-5-5", "anthropic", ["low", "high"]), model("opus", "claude-opus-5-5", "anthropic", ["low", "high"]), model("sonnet", "claude-sonnet-5-5", "anthropic", ["low", "high"])], thinkingLevels: [], defaultModel: { model: "sonnet", thinkingLevel: "high" } };
const pi: RunCatalog = { models: [model("go/glm-5.3", "glm-5.3", "go"), model("cc/claude-opus-5.5", "anthropic/claude-opus-5.5", "cc", ["high", "max"]), model("nous/claude-opus-5.5", "anthropic/claude-opus-5.5", "nous", ["high", "max"])], thinkingLevels: ["low", "high"], defaultModel: { model: "go/glm-5.3", thinkingLevel: null } };
const nous: RunCatalog = { ...pi, defaultModel: { model: "nous/claude-opus-5.5", thinkingLevel: null } };
const codex: RunCatalog = { models: [model("gpt-6-luna", "gpt-6-luna", "openai")], thinkingLevels: ["low"], defaultModel: null };
const run = (over: Partial<CompareRun>): CompareRun => ({ id: 1, harnessId: "claude", model: null, thinkingLevel: "", wanted: null, ...over });
const wanted = { key: "opus", id: "claude-opus-5-5", name: "claude-opus-5-5", provider: "anthropic", thinkingLevel: "high" };
const catalogs = { claude, pi, codex };

export const golden: GoldenModule = {
  name: "compare-runs",
  fns: { firstRuns, addRun, removeRun, settleRun, pickAgent, pickModel, runChoices } as unknown as Record<string, Fn>,
  cases: [
    ["firstRuns", [["pi", "claude"], { harnessId: "claude", model: "opus" }]],
    ["firstRuns", [["pi", "claude"], { harnessId: "gone", model: "opus" }]],
    ["firstRuns", [["pi"], { harnessId: null, model: null }]],
    ["firstRuns", [[], { harnessId: "pi", model: null }]],
    ["addRun", [[run({}), run({ id: 4, harnessId: "pi", model: "go/glm-5.3", thinkingLevel: "low" })]]],
    ["addRun", [[1, 2, 3, 4, 5, 6, 7, 8].map((id) => run({ id }))]],
    ["addRun", [[]]],
    ["removeRun", [[run({}), run({ id: 2 }), run({ id: 3 })], 2]],
    ["removeRun", [[run({}), run({ id: 2 })], 2]],
    // The same model under each agent's own id, with its level where the agent has it.
    ["pickAgent", [run({ model: "opus", thinkingLevel: "high" }), "pi", catalogs]],
    ["pickAgent", [run({ model: "opus", thinkingLevel: "low" }), "pi", { claude, pi: nous }]],
    ["pickAgent", [run({ harnessId: "pi", model: "nous/claude-opus-5.5" }), "claude", catalogs]],
    // A default is a model too.
    ["pickAgent", [run({ harnessId: "pi" }), "claude", catalogs]],
    ["pickAgent", [run({}), "pi", catalogs]],
    // Not offered there, and not known yet: the run waits on the default and remembers.
    ["pickAgent", [run({ model: "opus", thinkingLevel: "high" }), "codex", catalogs]],
    ["pickAgent", [run({ model: "opus" }), "omp", catalogs]],
    ["pickAgent", [run({ harnessId: "codex", wanted }), "pi", catalogs]],
    ["pickAgent", [run({ harnessId: "omp" }), "pi", catalogs]],
    ["pickAgent", [run({}), "claude", catalogs]],
    ["settleRun", [run({ harnessId: "pi", wanted }), pi]],
    ["settleRun", [run({ harnessId: "pi", model: "go/glm-5.3", wanted }), pi]],
    ["settleRun", [run({ harnessId: "codex", wanted }), codex]],
    ["pickModel", [run({ thinkingLevel: "low", model: "opus" }), "sonnet", claude]],
    ["pickModel", [run({ harnessId: "pi", thinkingLevel: "low", model: "go/glm-5.3", wanted }), "cc/claude-opus-5.5", pi]],
    ["runChoices", [[run({}), run({ id: 2, model: "opus" }), run({ id: 3, model: "opus", thinkingLevel: "high" })]]],
  ],
};
