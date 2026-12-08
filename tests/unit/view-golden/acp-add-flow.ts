import { ACP_PRESETS, type AcpPreset } from "../../../src/shared/acp-presets.js";
import { asHarnessId, type AcpRegistryAgent } from "../../../src/shared/protocol.js";
import { emptyDraft, draftFromPreset, draftFromRegistry, draftToRow, envRowsOf, envTextOf, idProblem, monogramOf, presetAdded, presetBuiltInMark, presetFound, presetMissing, rowHasLaunch, type AcpDraft } from "../../../src/web/acp-add-flow.js";
import { wellFormed, type Fn, type GoldenModule } from "./types.js";

const preset = (id: string): AcpPreset => {
  const found = ACP_PRESETS.find((entry) => entry.id === id);
  if (!found) throw new Error(`no preset ${id}`);
  return found;
};

const agent = (over: Partial<AcpRegistryAgent>): AcpRegistryAgent => ({
  id: "amp-acp", name: "Amp", description: "An agent", version: "1.0.0", ...over,
});

const draft = (over: Partial<AcpDraft>): AcpDraft => ({
  name: "Amp", id: "amp-acp", command: "amp-acp", args: "--acp", env: [], authMethod: "", ...over,
});

export const golden: GoldenModule = {
  name: "acp-add-flow",
  fns: {
    emptyDraft: emptyDraft,
    envRowsOf: envRowsOf,
    envTextOf: envTextOf,
    draftFromPreset: ((p: AcpPreset, taken: Record<string, boolean>) => draftFromPreset(p, new Set(Object.keys(taken)))) as Fn,
    draftFromRegistry: ((a: AcpRegistryAgent, taken: Record<string, boolean>) => draftFromRegistry(a, new Set(Object.keys(taken)))) as Fn,
    draftToRow: draftToRow,
    idProblem: ((id: string, taken: Record<string, boolean>) => idProblem(id, new Set(Object.keys(taken)))) as Fn,
    presetFound: presetFound,
    presetMissing: presetMissing,
    presetBuiltInMark: presetBuiltInMark,
    monogramOf: monogramOf,
    rowHasLaunch: rowHasLaunch,
    presetAdded: presetAdded,
  } as unknown as Record<string, Fn>,
  cases: [
    ["emptyDraft", []],
    ["envRowsOf", [""]],
    ["envRowsOf", ["A=1\nB=\nC"]],
    ["envRowsOf", ["X=a=b"]],
    ["envTextOf", [[]]],
    ["envTextOf", [[{ name: "A", value: "1" }, { name: "B", value: "" }]]],
    ...ACP_PRESETS.map((p): [string, unknown[]] => ["draftFromPreset", [p, {}]]),
    ...ACP_PRESETS.map((p): [string, unknown[]] => ["draftFromPreset", [p, { [p.id]: true }]]),
    ["draftFromRegistry", [agent({ launch: { kind: "uvx", command: "uvx", args: ["fast-agent-acp==0.10.66", "-x"], env: { FAST_AGENT_MODEL: "codexplan" } } }), {}]],
    ["draftFromRegistry", [agent({ launch: undefined }), {}]],
    ["draftFromRegistry", [agent({ id: "agoragentic-acp", name: "Agoragentic", launch: { kind: "npx", command: "npx", args: ["-y", "agoragentic-mcp@1.3.0", "--acp"], env: {} } }), {}]],
    ["draftFromRegistry", [agent({ id: "agoragentic-acp", name: "Agoragentic", launch: { kind: "npx", command: "npx", args: [], env: {} } }), { "agoragentic-acp": true }]],
    ["draftToRow", [draft({ name: "  Amp  ", id: " amp-acp ", env: [{ name: "A", value: "1" }, { name: "B", value: "" }] })]],
    ["draftToRow", [draft({})]],
    ["idProblem", ["", {}]],
    ["idProblem", ["Amp Agent", {}]],
    ["idProblem", ["claude", {}]],
    ["idProblem", ["gemini", { gemini: true }]],
    ["idProblem", ["amp-acp", {}]],
    ["idProblem", ["  amp-acp  ", {}]],
    ["idProblem", ["a".repeat(33), {}]],
    ["presetFound", [preset("gemini"), { gemini: true }]],
    ["presetFound", [preset("gemini"), { npx: true }]],
    ["presetFound", [preset("gemini"), {}]],
    ["presetFound", [preset("goose"), { goose: true }]],
    ["presetMissing", [preset("gemini"), {}]],
    ["presetMissing", [preset("gemini"), { gemini: false }]],
    ["presetMissing", [preset("gemini"), { gemini: false, npx: false }]],
    ["presetMissing", [preset("gemini"), { gemini: false, npx: true }]],
    ["presetMissing", [preset("goose"), { goose: false }]],
    ...ACP_PRESETS.map((p): [string, unknown[]] => ["presetBuiltInMark", [p]]),
    ["monogramOf", ["Google Antigravity"]],
    ["monogramOf", ["fast-agent"]],
    ["monogramOf", ["  "]],
    ["monogramOf", ["日本語 agent"]],
    ["rowHasLaunch", [{ id: "amp-acp", name: "Amp", command: "amp-acp", args: "", env: "", authMethod: "" }, "amp-acp", []]],
    ["rowHasLaunch", [{ id: "amp-acp", name: "Amp", command: "amp-acp", args: "", env: "", authMethod: "" }, "amp-acp", ["--acp"]]],
    ["rowHasLaunch", [{ id: "amp-acp", name: "Amp", command: "amp-acp", args: "--acp", env: "", authMethod: "" }, "amp-acp", ["--acp"]]],
    ["presetAdded", [preset("antigravity"), [{ id: "antigravity", name: "antigravity", command: "agy", args: "acp", env: "", authMethod: "" }]]],
    ["presetAdded", [preset("antigravity"), [{ id: "antigravity-2", name: "antigravity", command: "agy", args: "acp", env: "", authMethod: "" }]]],
    ["presetAdded", [preset("antigravity"), [{ id: "gemini", name: "gemini", command: "gemini", args: "--acp", env: "", authMethod: "" }]]],
    ["presetAdded", [preset("gemini"), []]],
  ],
};
