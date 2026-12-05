// The Add an ACP agent dialog's rules (src/web/acp-add-flow.ts): the draft a preset
// or a registry entry starts from, the environment rows, and the row it becomes.
import { describe, expect, it } from "vitest";
import { ACP_PRESETS, type AcpPreset } from "../../src/shared/acp-presets.js";
import type { AcpRegistryAgent } from "../../src/shared/protocol.js";
import {
  draftFromPreset,
  draftFromRegistry,
  draftToRow,
  envRowsOf,
  envTextOf,
  idProblem,
  monogramOf,
  presetAdded,
  presetBuiltInMark,
  presetMissing,
  rowHasLaunch,
} from "../../src/web/acp-add-flow.js";

const preset = (id: string): AcpPreset => {
  const found = ACP_PRESETS.find((entry) => entry.id === id);
  if (!found) throw new Error(`no preset ${id}`);
  return found;
};

const agent = (over: Partial<AcpRegistryAgent>): AcpRegistryAgent => ({
  id: "amp-acp",
  name: "Amp",
  description: "An agent",
  version: "1.0.0",
  ...over,
});

describe("the add-an-ACP-agent flow", () => {
  it("reads and writes the environment string, a blank value included", () => {
    expect(envRowsOf("")).toEqual([]);
    expect(envRowsOf("A=1\nB=\nC")).toEqual([{ name: "A", value: "1" }, { name: "B", value: "" }, { name: "C", value: "" }]);
    expect(envTextOf([])).toBe("");
    expect(envTextOf([{ name: "A", value: "1" }, { name: "B", value: "" }])).toBe("A=1\nB=");
    expect(envTextOf(envRowsOf("X=a=b"))).toBe("X=a=b");
  });

  it("starts a preset's draft from its reviewed command, name and environment", () => {
    const draft = draftFromPreset(preset("gemini"), new Set());
    expect(draft).toMatchObject({ name: "Gemini CLI", id: "gemini", command: "gemini", args: "--acp", authMethod: "" });
    // A secret to fill in, never a value to store.
    expect(draft.env).toEqual([{ name: "GEMINI_API_KEY", value: "", label: "Gemini API key", optional: true }]);
  });

  it("keeps a preset's fixed non-secret value, which the old picker dropped", () => {
    expect(draftFromPreset(preset("auggie"), new Set()).env).toEqual([
      { name: "AUGMENT_DISABLE_AUTO_UPDATE", value: "1", label: "Disable Auggie automatic updates", fixed: true },
    ]);
  });

  it("names a preset after its reviewed id, not its program, and only slugs that id on a clash", () => {
    // Antigravity's program is `agy`; the id a person knows the agent by is its preset id.
    expect(draftFromPreset(preset("antigravity"), new Set()).id).toBe("antigravity");
    expect(draftFromPreset(preset("claude-agent"), new Set()).id).toBe("claude-agent");
    expect(draftFromPreset(preset("gemini"), new Set(["gemini"])).id).toBe("gemini-2");
    expect(draftFromPreset(preset("antigravity"), new Set(["antigravity"])).id).toBe("antigravity-2");
  });

  it("starts a registry entry's draft from its launch, and has none when the platform has no launch", () => {
    const draft = draftFromRegistry(agent({
      id: "fast-agent",
      name: "fast-agent",
      launch: { kind: "uvx", command: "uvx", args: ["fast-agent-acp==0.10.66", "-x"], env: { FAST_AGENT_MODEL: "codexplan" } },
    }), new Set());
    expect(draft).toMatchObject({ name: "fast-agent", id: "fast-agent", command: "uvx", args: "fast-agent-acp==0.10.66\n-x", authMethod: "" });
    expect(draft?.env).toEqual([{ name: "FAST_AGENT_MODEL", value: "codexplan", fixed: true }]);
    expect(draftFromRegistry(agent({ launch: undefined }), new Set())).toBeNull();
  });

  it("names a registry draft after the registry's id, not the runner every npx entry shares", () => {
    const draft = draftFromRegistry(agent({
      id: "agoragentic-acp",
      name: "Agoragentic",
      launch: { kind: "npx", command: "npx", args: ["-y", "agoragentic-mcp@1.3.0", "--acp"], env: {} },
    }), new Set());
    expect(draft?.id).toBe("agoragentic-acp");
    expect(draftFromRegistry(agent({
      id: "agoragentic-acp",
      name: "Agoragentic",
      launch: { kind: "npx", command: "npx", args: [], env: {} },
    }), new Set(["agoragentic-acp"]))?.id).toBe("agoragentic-acp-2");
  });

  it("turns a draft into the settings row every other row takes", () => {
    const row = draftToRow({
      name: "  Amp  ",
      id: " amp-acp ",
      command: "amp-acp",
      args: "--acp",
      env: [{ name: "A", value: "1" }, { name: "B", value: "" }],
      authMethod: "",
    });
    expect(row).toEqual({ id: "amp-acp", name: "Amp", command: "amp-acp", args: "--acp", env: "A=1\nB=", authMethod: "" });
  });

  it("refuses an id that is empty, malformed, a built-in's, or already saved", () => {
    expect(idProblem("", new Set())).toMatch(/Enter/);
    expect(idProblem("Amp Agent", new Set())).toMatch(/lowercase/);
    expect(idProblem("claude", new Set())).toMatch(/built-in/);
    expect(idProblem("gemini", new Set(["gemini"]))).toMatch(/already/);
    expect(idProblem("amp-acp", new Set())).toBeNull();
  });

  it("says a preset's program is missing only once the answer is back", () => {
    expect(presetMissing(preset("gemini"), {})).toBe(false);
    expect(presetMissing(preset("gemini"), { gemini: false })).toBe(false);
    expect(presetMissing(preset("gemini"), { gemini: false, npx: false })).toBe(true);
    expect(presetMissing(preset("gemini"), { gemini: false, npx: true })).toBe(false);
    expect(presetMissing(preset("goose"), { goose: false })).toBe(true);
  });

  it("marks the presets that stand for a built-in harness, and letters the rest", () => {
    expect(presetBuiltInMark(preset("claude-agent"))).toBe("claude");
    expect(presetBuiltInMark(preset("opencode-agent"))).toBe("opencode");
    expect(presetBuiltInMark(preset("gemini"))).toBeUndefined();
    expect(monogramOf("Google Antigravity")).toBe("GA");
    expect(monogramOf("fast-agent")).toBe("F");
    expect(monogramOf("  ")).toBe("?");
  });

  it("matches a saved row by its launch, with no arguments said either way", () => {
    const row = { id: "amp-acp", name: "Amp", command: "amp-acp", args: "", env: "", authMethod: "" };
    expect(rowHasLaunch(row, "amp-acp", [])).toBe(true);
    expect(rowHasLaunch(row, "amp-acp", ["--acp"])).toBe(false);
    expect(rowHasLaunch({ ...row, args: "--acp" }, "amp-acp", ["--acp"])).toBe(true);
  });

  it("says a preset is already in the list by its id, or by the same launch under another id", () => {
    const row = (id: string, command: string, args: string) => ({ id, name: id, command, args, env: "", authMethod: "" });
    expect(presetAdded(preset("antigravity"), [row("antigravity", "agy", "acp")])).toBe(true);
    expect(presetAdded(preset("antigravity"), [row("antigravity-2", "agy", "acp")])).toBe(true);
    expect(presetAdded(preset("antigravity"), [row("gemini", "gemini", "--acp")])).toBe(false);
    expect(presetAdded(preset("gemini"), [])).toBe(false);
  });
});
