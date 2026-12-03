// Instances: a built-in harness started again under its own id and name (config.yml's `harnesses.instances`). The
// file's rules, how an instance's launch is resolved (its command falls back to its base's), how the registry builds
// it (its base's adapter, named as the instance, refused when it would share another harness's folder), its resume
// line, the Settings save (local only, a launch kept across a rename, removed with the instance), and the dialog's
// pure id and name rules.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { parse } from "yaml";
import { loadConfig } from "../../src/server/config.js";
import { HarnessRegistry } from "../../src/server/harness/registry.js";
import { readSettings, writeSettings, type SettingsContext } from "../../src/server/settings.js";
import { checkUserConfig, launchSettings } from "../../src/server/user-config.js";
import { instanceBaseOf } from "../../src/shared/protocol.js";
import { instanceIdFor, instanceLaunchDraft, instancesIssue } from "../../src/web/instance-draft.js";
import { tempDir } from "../helpers/app.js";

describe("an instance in config.yml", () => {
  const check = (instances: unknown, acp?: unknown) => () => checkUserConfig({ harnesses: { instances, ...(acp ? { acp } : {}) } }, "config.yml");

  it("names the built-in it copies in its id, once, and never an ACP agent's id", () => {
    expect(check([{ id: "claude-work", of: "claude", name: "Claude (work)", env: { CLAUDE_CONFIG_DIR: "~/.claude-work" } }])).not.toThrow();
    expect(check([{ id: "work", of: "claude", name: "Work" }])).toThrow(/claude-work/);
    expect(check([{ id: "codex-work", of: "claude", name: "Work" }])).toThrow(/must start with "claude-"/);
    expect(check([{ id: "hermes-work", of: "hermes", name: "Work" }])).toThrow();
    expect(check([{ id: "claude-a", of: "claude", name: "A" }, { id: "claude-a", of: "claude", name: "B" }])).toThrow(/already defined/);
    expect(check([{ id: "claude-a", of: "claude", name: "A" }], [{ id: "claude-a", command: "x" }])).toThrow(/ACP agent/);
  });

  it("runs its own command, else its base's (a *_BIN variable included), with only its own arguments and variables", () => {
    const file = { harnesses: { claude: { command: "~/bin/claude", args: ["--base"] }, instances: [{ id: "claude-work" as const, of: "claude" as const, name: "Work", args: ["--own"], env: { CLAUDE_CONFIG_DIR: "~/.claude-work" } }] } };
    expect(launchSettings(file, {}, "/home/x")["claude-work"]).toEqual({ command: "/home/x/bin/claude", args: ["--own"], env: { CLAUDE_CONFIG_DIR: "/home/x/.claude-work" } });
    expect(launchSettings(file, { CLAUDE_BIN: "/opt/claude" }, "/home/x")["claude-work"]?.command).toBe("/opt/claude");
  });

  it("is listed right after its base, and only when its base is", () => {
    const file = { harnesses: { instances: [{ id: "codex-side" as const, of: "codex" as const, name: "Codex (side)" }] } };
    expect(loadConfig({ AWUI_HARNESSES: "fake,codex,pi", AWUI_CONFIG_DIR: "" }, file).harnesses).toEqual(["fake", "codex", "codex-side", "pi"]);
    expect(loadConfig({ AWUI_HARNESSES: "fake,pi", AWUI_CONFIG_DIR: "" }, file).harnesses).toEqual(["fake", "pi"]);
  });

  it("draws its base's mark from its id alone", () => {
    expect([instanceBaseOf("claude-work"), instanceBaseOf("claude"), instanceBaseOf("hermes-x"), instanceBaseOf(undefined)]).toEqual(["claude", null, null, null]);
  });
});

describe("an instance in the registry", () => {
  const home = tempDir("awui-instance-home-");
  const build = (instances: { id: string; of: "claude" | "codex"; name: string; env?: Record<string, string> }[]) => {
    const file = { harnesses: { claude: { command: "/opt/claude" }, instances: instances as never } };
    const registry = HarnessRegistry.fromConfig({ ...loadConfig({ AWUI_HARNESSES: "claude", AWUI_CONFIG_DIR: "" }, file), home });
    for (const adapter of registry.list()) (adapter as unknown as { discover: () => Promise<unknown> }).discover = async () => ({ available: true, warnings: [], overrides: {} });
    return registry;
  };

  it("is its base's adapter under its own id, name and colour, on its own folder, with that folder in its resume line", async () => {
    const registry = build([{ id: "claude-work", of: "claude", name: "Claude (work)", env: { CLAUDE_CONFIG_DIR: path.join(home, ".claude-work") } }]);
    const work = registry.get("claude-work");
    expect(work).toMatchObject({ id: "claude-work", displayName: "Claude (work)", baseId: "claude", cliCommand: "/opt/claude" });
    expect(registry.get("claude")).toMatchObject({ id: "claude", displayName: "Claude Code" });
    const statuses = await registry.refreshStatus();
    const [base, copy] = [statuses.find((s) => s.id === "claude"), statuses.find((s) => s.id === "claude-work")];
    expect(copy).toMatchObject({ baseId: "claude", available: true });
    expect(base?.baseId).toBeUndefined();
    expect(copy?.accent).not.toBe(base?.accent);
    expect(registry.resumeEnv("claude-work")).toEqual({ CLAUDE_CONFIG_DIR: path.join(home, ".claude-work") });
    expect(registry.resumeEnv("claude")).toEqual({});
  });

  it("is listed but never started on another harness's folder, and says which variable gives it one", async () => {
    const registry = build([{ id: "claude-twin", of: "claude", name: "Twin" }]);
    let asked = false;
    (registry.get("claude-twin") as unknown as { discover: () => Promise<unknown> }).discover = async () => {
      asked = true;
      return { available: true, warnings: [], overrides: {} };
    };
    const twin = (await registry.refreshStatus()).find((s) => s.id === "claude-twin");
    expect(twin).toMatchObject({ available: false });
    expect(twin?.reason).toMatch(/Shares its folder with Claude Code: set CLAUDE_CONFIG_DIR/);
    expect(asked).toBe(false);
    expect(await registry.available("claude-twin")).toBe(false);
  });
});

function context(): SettingsContext & { file: string } {
  const home = tempDir("awui-instance-settings-");
  const configDir = path.join(home, "config");
  mkdirSync(configDir, { recursive: true });
  return {
    configDir,
    running: { port: 4783, host: "127.0.0.1", username: "", password: null, workspaceRoots: [home], allowedHosts: [], allowedTailscaleUsers: [], acpAgents: "[]", harnessLaunch: JSON.stringify({}), harnessInstances: "[]" },
    envSet: new Set(),
    credentialsFile: path.join(home, "credentials.json"),
    canRestart: false,
    home,
    file: path.join(configDir, "config.yml"),
  };
}

describe("saving instances", () => {
  const instancesIn = (file: string) => (parse(readFileSync(file, "utf8")) as { harnesses?: { instances?: unknown } } | null)?.harnesses?.instances;

  it("adds one with its folder in one save, keeps its launch across a rename, and removes it with its launch", () => {
    const ctx = context();
    writeFileSync(ctx.file, "theme: dark\n");
    const added = writeSettings(ctx, {
      harnessInstances: [{ id: "codex-side", of: "codex", name: "Codex (side)" }],
      harnessLaunch: [{ id: "codex-side", env: { CODEX_HOME: "~/.codex-side" } }],
    });
    expect(added.restartPending).toEqual(expect.arrayContaining(["harnessInstances", "harnessLaunch"]));
    expect(instancesIn(ctx.file)).toEqual([{ id: "codex-side", of: "codex", name: "Codex (side)", env: { CODEX_HOME: "~/.codex-side" } }]);
    const read = readSettings(ctx, true);
    expect(read.values.harnessInstances).toEqual([{ id: "codex-side", of: "codex", name: "Codex (side)" }]);
    expect(read.values.harnessLaunch.find((s) => s.id === "codex-side")).toMatchObject({ envNames: ["CODEX_HOME"], takesArgs: true, takesEnv: true });
    expect(JSON.stringify(read)).not.toContain("~/.codex-side");

    writeSettings(ctx, { harnessInstances: [{ id: "codex-side", of: "codex", name: "Codex (spare)" }] });
    expect(instancesIn(ctx.file)).toEqual([{ id: "codex-side", of: "codex", name: "Codex (spare)", env: { CODEX_HOME: "~/.codex-side" } }]);

    writeSettings(ctx, { harnessInstances: [] });
    expect(readFileSync(ctx.file, "utf8")).toBe("theme: dark\n");
  });

  it("refuses a launch for a harness that is neither a built-in nor an instance, and a device other than this machine", () => {
    const ctx = context();
    writeFileSync(ctx.file, "theme: dark\n");
    expect(() => writeSettings(ctx, { harnessLaunch: [{ id: "claude-ghost", command: "x" }] })).toThrow(/not a harness that takes a launch/);
    const lan = { local: false, kind: "lan" as const, authority: "192.168.1.50:4783", tailscaleUser: null };
    expect(() => writeSettings(ctx, { harnessInstances: [{ id: "claude-work", of: "claude", name: "Work" }] }, lan)).toThrow(/machine running the server/);
    expect(readFileSync(ctx.file, "utf8")).toBe("theme: dark\n");
  });
});

describe("the dialog's instance rules", () => {
  it("makes a unique id from the name, and starts a new launch with the base's folder variable", () => {
    expect(instanceIdFor("claude", "Claude (Work)", [])).toBe("claude-work");
    expect(instanceIdFor("claude", "Claude", ["claude-2"])).toBe("claude-2-2");
    expect(instanceIdFor("codex", "Side", ["codex-side"])).toBe("codex-side-2");
    expect(instanceIdFor("codex", "Side", ["codex-side", "codex-side-2"])).toBe("codex-side-3");
    expect(instanceIdFor("pi", "✨", [])).toBe("pi-2");
    expect(instanceIdFor("grok", "a".repeat(60), [])).toMatch(/^grok-a{24}$/);
    expect(instanceLaunchDraft("codex", " ~/.codex-side ")).toEqual({ command: "", args: "", env: [{ name: "CODEX_HOME", value: "~/.codex-side", stored: false }] });
  });

  it("refuses an empty name and two alike", () => {
    expect(instancesIssue([{ id: "claude-a", of: "claude", name: " " }])).toMatch(/needs a name/);
    expect(instancesIssue([{ id: "claude-a", of: "claude", name: "Work" }, { id: "claude-b", of: "claude", name: "work" }])).toMatch(/called work/);
    expect(instancesIssue([{ id: "claude-a", of: "claude", name: "Work" }])).toBeNull();
  });
});
