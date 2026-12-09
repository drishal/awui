import { ACP_PRESETS, presetForCommand } from "../../../src/shared/acp-presets.js";
import type { Fn, GoldenModule } from "./types.js";

const commands: Array<[string, string[]]> = [
  ["gemini", ["--acp"]], [" /usr/local/bin/gemini\u00a0", ["--acp"]], ["gemini", ["different"]],
  ["C:\\tools\\agy.exe", ["acp"]], ["/usr/local/bin/agy", ["acp"]], ["agy", []],
  ["claude-agent-acp", []], ["codex-acp", []], ["pi-acp", []], ["muse", ["acp"]],
  ["unknown", []], ["", []], ["goose", ["acp", "extra"]], ["vibe-acp", []],
];
export const golden: GoldenModule = {
  name: "acp-presets",
  fns: {
    acpPresets: () => ACP_PRESETS,
    presetForCommand,
  } as unknown as Record<string, Fn>,
  cases: [
    ["acpPresets", []],
    ...commands.map(([command, args]): [string, unknown[]] => ["presetForCommand", [command, args]]),
  ],
};
