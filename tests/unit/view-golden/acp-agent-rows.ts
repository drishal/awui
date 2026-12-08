import { acpRowToPatch, patchToAcpRow, settingsToAcpRow, type AcpAgentRow } from "../../../src/web/acp-agent-rows.js";
import type { AcpAgentPatch, AcpAgentSettings } from "../../../src/shared/protocol.js";
import { wellFormed, type Fn, type GoldenModule } from "./types.js";

const settings = (over: Partial<AcpAgentSettings>): AcpAgentSettings => ({ id: "gemini", name: "Gemini CLI", command: "gemini", args: ["--acp"], envNames: ["GEMINI_API_KEY"], authMethod: null, ...over });
const saved = (over: Partial<AcpAgentPatch>): AcpAgentPatch => ({ id: "amp", command: "amp", ...over });
const row = (over: Partial<AcpAgentRow>): AcpAgentRow => ({ id: "x", name: "", command: "x", args: "", env: "", authMethod: "", ...over });

export const golden: GoldenModule = {
  name: "acp-agent-rows",
  fns: {
    settingsToAcpRow: settingsToAcpRow,
    patchToAcpRow: patchToAcpRow,
    acpRowToPatch: acpRowToPatch,
  } as unknown as Record<string, Fn>,
  cases: [
    ["settingsToAcpRow", [settings({})]],
    ["settingsToAcpRow", [settings({ args: [], envNames: [] })]],
    ["settingsToAcpRow", [settings({ envNames: ["GEMINI_API_KEY", "GOOGLE_CLOUD_PROJECT"], authMethod: "api-key" })]],
    ["patchToAcpRow", [saved({})]],
    ["patchToAcpRow", [saved({ name: "Amp", args: ["--acp"], env: { AMP_API_KEY: "x" }, authMethod: "api-key" })]],
    ["patchToAcpRow", [saved({ args: null, env: null, authMethod: null, name: null } as never)]],
    ["acpRowToPatch", [row({})]],
    ["acpRowToPatch", [row({ id: " gemini ", name: " Gemini CLI ", command: " gemini ", args: " --acp \n--yolo ", env: "GEMINI_API_KEY=abc\n \n=x\nBARE", authMethod: " api-key " })]],
    ["acpRowToPatch", [row({ args: "\n\n", env: "A=1\nB=" })]],
    ["acpRowToPatch", [row({ env: "A=1", authMethod: "" })]],
    ["acpRowToPatch", [row({ id: "ünïcode", name: "日本語", env: "工程=漢字" })]],
  ],
};
