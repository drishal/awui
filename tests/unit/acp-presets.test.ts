import { describe, expect, it } from "vitest";
import { ACP_AGENT_ID } from "../../src/shared/protocol.js";
import { ACP_PRESETS, presetForCommand } from "../../src/shared/acp-presets.js";
import { BUILT_IN_HARNESS_IDS } from "../../src/server/user-config.js";

describe("ACP presets", () => {
  it("has only valid, distinct harness ids which leave built-ins alone", () => {
    const ids = new Set<string>();
    for (const preset of ACP_PRESETS) {
      expect(preset.id).toMatch(ACP_AGENT_ID);
      expect(BUILT_IN_HARNESS_IDS as readonly string[]).not.toContain(preset.id);
      expect(ids.has(preset.id)).toBe(false);
      ids.add(preset.id);
      expect(preset.name.length).toBeGreaterThan(0);
      expect(preset.blurb.length).toBeGreaterThan(0);
      expect(preset.bin || preset.npx).toBeTruthy();
      expect(preset.docs).toMatch(/^https:\/\//);
    }
    expect(ids.size).toBeGreaterThan(0);
  });

  it("keeps the native ACP wrappers for the built-in harnesses last", () => {
    expect(ACP_PRESETS.slice(-4).map((entry) => entry.id)).toEqual(["opencode-agent", "claude-agent", "codex-agent", "pi-agent"]);
  });

  it("keeps the verified optional key and disabling Auggie's automatic updates", () => {
    const gemini = ACP_PRESETS.find((entry) => entry.id === "gemini");
    expect(gemini?.env).toEqual([{ name: "GEMINI_API_KEY", label: "Gemini API key", optional: true }]);
    expect(ACP_PRESETS.find((entry) => entry.id === "auggie")?.env).toEqual([{ name: "AUGMENT_DISABLE_AUTO_UPDATE", label: "Disable Auggie automatic updates", value: "1" }]);
  });

  it("starts Antigravity through the CLI's own ACP server, not a standalone package", () => {
    const agy = ACP_PRESETS.find((entry) => entry.id === "antigravity");
    expect(agy).toMatchObject({ bin: "agy", args: ["acp"], registryId: "antigravity-acp" });
    expect(agy?.npx).toBeUndefined();
    expect(agy?.authMethods?.map((method) => method.id)).toEqual(["oauth-personal", "oauth-business", "gemini-api-key", "agent-platform"]);
    expect(presetForCommand("/usr/local/bin/agy", ["acp"])?.id).toBe("antigravity");
  });

  it("passes Muse Code's registry flag as a fixed value and links every preset to the registry", () => {
    expect(ACP_PRESETS.find((entry) => entry.id === "muse-code")?.env).toEqual([{ name: "MUSE_EXPERIMENTAL_ACP", label: "Turn on Muse's ACP mode", value: "on" }]);
    expect(ACP_PRESETS.every((entry) => typeof entry.registryId === "string")).toBe(true);
    expect(ACP_PRESETS.filter((entry) => entry.featured).length).toBeGreaterThanOrEqual(6);
  });

  it("has a custom-command fallback represented outside the presets", () => {
    expect(ACP_PRESETS.some((entry) => entry.id === "custom")).toBe(false);
    expect(ACP_PRESETS.some((entry) => entry.bin.includes(" "))).toBe(false);
  });
});
