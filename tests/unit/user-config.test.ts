import { mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { configDir, configEnv, launchSettings, migrateConfigDir, readUserConfig, uiSettings, UserConfigError } from "../../src/server/user-config.js";
import { claudeSettings, loadConfig, orchestrationLimits, orchestrationModelPolicy } from "../../src/server/config.js";
import { DEFAULT_ORCHESTRATION_LIMITS } from "../../src/server/orchestration/limits.js";
import { tempDir } from "../helpers/app.js";

function folder(yaml?: string, mode = 0o644): string {
  const dir = path.join(tempDir("awui-config-"), "awui");
  mkdirSync(dir);
  if (yaml !== undefined) writeFileSync(path.join(dir, "config.yml"), yaml, { mode });
  return dir;
}

describe("config.yml", () => {
  it("lives in $XDG_CONFIG_HOME/awui; AWUI_CONFIG_DIR moves it and an empty one ignores it", () => {
    expect(configDir({ XDG_CONFIG_HOME: "/cfg" })).toBe("/cfg/awui");
    expect(configDir({ AWUI_CONFIG_DIR: "/elsewhere" })).toBe("/elsewhere");
    expect(configDir({ AWUI_CONFIG_DIR: "" })).toBeNull();
    expect(readUserConfig(null)).toBeNull();
    expect(readUserConfig(folder())).toBeNull();
  });

  it("moves a leftover agentwebui folder to the new name, once", () => {
    const base = tempDir("awui-config-");
    const old = path.join(base, "agentwebui");
    mkdirSync(old, { recursive: true });
    writeFileSync(path.join(old, "config.yml"), "port: 4801\n");
    const env = { XDG_CONFIG_HOME: base };
    expect(migrateConfigDir(env)).toBe("moved");
    expect(readFileSync(path.join(base, "awui", "config.yml"), "utf8")).toContain("4801");
    // Idempotent: a fresh call leaves the moved folder alone.
    expect(migrateConfigDir(env)).toBeNull();
  });

  it("maps its settings onto the server's variables", () => {
    const dir = folder(`# comments are fine
port: 4800
host: 0.0.0.0
auth:
  username: drishal
  password: "correct horse"
workspace_roots: [/home/x/code, /srv]
allowed_hosts: [box.tail.ts.net]
theme: base16
chat_width: full
density: compact
sidebar_style: compact
tool_style: lines
followup_mode: queue
font: system
autocollapse_sidebar: false
show_status_bar: false
herdr: false
herdr_socket: ~/run/herdr.sock
`);
    const read = readUserConfig(dir);
    expect(read && configEnv(read.config)).toEqual({
      PORT: "4800",
      HOST: "0.0.0.0",
      AUTH_USERNAME: "drishal",
      AUTH_PASSWORD: "correct horse",
      WORKSPACE_ROOTS: `/home/x/code${path.delimiter}/srv`,
      ALLOWED_HOSTS: "box.tail.ts.net",
    });
    expect(uiSettings(read?.config, {})).toEqual({ theme: "base16", themeScheme: null, textScale: null, chatWidth: "full", density: "compact", sidebarStyle: "compact", sidebarLayout: null, toolStyle: "lines", statusPlace: null, followupMode: "queue", font: "system", autocollapseSidebar: false, showStatusBar: false, herdr: false });
    // AWUI_HERDR wins over the file, as every variable does.
    expect(uiSettings(read?.config, { AWUI_HERDR: "1" }).herdr).toBe(true);
    expect(read?.config.herdr_socket).toBe("~/run/herdr.sock");
    // The old name still works.
    expect(uiSettings(readUserConfig(folder("theme: custom\n"))?.config).theme).toBe("base16");
  });

  it("defaults the browser settings, and an empty file is no settings", () => {
    expect(uiSettings(undefined, {})).toEqual({ theme: null, themeScheme: null, textScale: null, chatWidth: null, density: null, sidebarStyle: null, sidebarLayout: null, toolStyle: null, statusPlace: null, followupMode: null, font: null, autocollapseSidebar: true, showStatusBar: false, herdr: true });
    expect(readUserConfig(folder(""))?.config).toEqual({});
  });

  it("narrows a file holding a password to its owner", () => {
    const dir = folder("auth:\n  username: a\n  password: long-enough\n");
    expect(readUserConfig(dir)?.tightened).toBe(true);
    expect(statSync(path.join(dir, "config.yml")).mode & 0o777).toBe(0o600);
    expect(readUserConfig(folder("port: 4800\n"))?.tightened).toBe(false);
  });

  it("starts each harness as its harnesses: block says, a *_BIN variable winning over it", () => {
    const yaml = ["harnesses:", "  pi:", "    command: ~/bin/pi-dev", "    args: [--no-skills, --verbose]", "  claude:", "    args: [--add-dir, /srv/docs]", "  hermes:", "    command: /opt/hermes/bin/hermes", ""].join("\n");
    const read = readUserConfig(folder(yaml));
    expect(launchSettings(read?.config, {}, "/home/me")).toEqual({
      pi: { command: "/home/me/bin/pi-dev", args: ["--no-skills", "--verbose"], env: {} },
      claude: { args: ["--add-dir", "/srv/docs"], env: {} },
      hermes: { command: "/opt/hermes/bin/hermes", args: [], env: {} },
    });
    expect(launchSettings(read?.config, { CLAUDE_BIN: "/usr/local/bin/claude", OMP_BIN: "omp-next" }, "/home/me")).toMatchObject({
      claude: { command: "/usr/local/bin/claude", args: ["--add-dir", "/srv/docs"] },
      omp: { command: "omp-next", args: [] },
    });
    expect(launchSettings(undefined, {}, "/home/me")).toEqual({});
  });

  it("refuses launch settings it cannot honour", () => {
    // Hermes's gateway has no command line to add to; a typo'd harness or key is named.
    expect(() => readUserConfig(folder("harnesses:\n  hermes:\n    args: [-v]\n"))).toThrow(/harnesses\.hermes/);
    expect(() => readUserConfig(folder("harnesses:\n  cursor:\n    command: cursor\n"))).toThrow(/harnesses/);
    expect(() => readUserConfig(folder("harnesses:\n  pi:\n    comand: pi\n"))).toThrow(/harnesses\.pi/);
    expect(() => readUserConfig(folder('harnesses:\n  pi:\n    command: "pi\\nrm"\n'))).toThrow(/control characters/);
    expect(() => readUserConfig(folder("harnesses:\n  pi:\n    command: ''\n"))).toThrow(/harnesses\.pi\.command/);
  });

  it("names awui to Claude Code by default, takes a name of its own, and opts out with false", () => {
    // awui's own label unless the file asks for something else.
    expect(claudeSettings(undefined).entrypoint).toBe("awui");
    expect(claudeSettings(readUserConfig(folder("claude:\n  subagent_prompt_cache_ttl: 1h\n"))?.config).entrypoint).toBe("awui");
    expect(claudeSettings(readUserConfig(folder("claude:\n  entrypoint: awui\n"))?.config).entrypoint).toBe("awui");
    expect(claudeSettings(readUserConfig(folder("claude:\n  entrypoint: my-tool\n"))?.config).entrypoint).toBe("my-tool");
    // false, or the key with nothing after it, leaves Claude Code's own sdk-cli label alone.
    expect(claudeSettings(readUserConfig(folder("claude:\n  entrypoint: false\n"))?.config).entrypoint).toBeNull();
    expect(claudeSettings(readUserConfig(folder("claude:\n  entrypoint:\n"))?.config).entrypoint).toBeNull();
    for (const bad of ["cli", "sdk-cli", "SDK-TS", "sdk-py", "sdk-anything", "claude-vscode", "claude-desktop", "claude-code", "has space", "9lives", "x".repeat(33)]) {
      expect(() => readUserConfig(folder(`claude:\n  entrypoint: ${JSON.stringify(bad)}\n`)), bad).toThrow(/claude\.entrypoint/);
    }
  });

  it("takes the orchestration limits, over the defaults, and refuses what it cannot honour", () => {
    const read = readUserConfig(folder("orchestration:\n  enabled: false\n  maxDepth: 1\n  callsPerMinute: 30\n  taskWallClockMs: 600000\n"));
    expect(orchestrationLimits(read?.config)).toEqual({ ...DEFAULT_ORCHESTRATION_LIMITS, enabled: false, maxDepth: 1, callsPerMinute: 30, taskWallClockMs: 600_000 });
    // Nothing in the file, and an empty block, are the built-in defaults.
    expect(orchestrationLimits(undefined)).toEqual(DEFAULT_ORCHESTRATION_LIMITS);
    expect(orchestrationLimits({})).toEqual(DEFAULT_ORCHESTRATION_LIMITS);
    expect(orchestrationLimits(readUserConfig(folder("orchestration: {}\n"))?.config)).toEqual(DEFAULT_ORCHESTRATION_LIMITS);
    // Out of range and misspelled keys are named, like every other setting.
    expect(() => readUserConfig(folder("orchestration:\n  maxDepth: 9\n"))).toThrow(/orchestration\.maxDepth/);
    expect(() => readUserConfig(folder("orchestration:\n  maxChildrenPerChat: 0\n"))).toThrow(/orchestration\.maxChildrenPerChat/);
    expect(() => readUserConfig(folder("orchestration:\n  taskWallClockMs: 1000\n"))).toThrow(/orchestration\.taskWallClockMs/);
    expect(() => readUserConfig(folder("orchestration:\n  tasksPerChat: 4\n"))).toThrow(/orchestration/);


  });

  it("reads optional model allowlists, refusing malformed rules without guessing", () => {
    const read = readUserConfig(folder("orchestration:\n  allowedModels: [pi/local2/**, claude/sonnet]\n  deniedModels: [pi/local2/huge]\n"));
    expect(read?.config.orchestration).toMatchObject({ allowedModels: ["pi/local2/**", "claude/sonnet"], deniedModels: ["pi/local2/huge"] });
    expect(orchestrationModelPolicy(read?.config)).toEqual({ allowedModels: ["pi/local2/**", "claude/sonnet"], deniedModels: ["pi/local2/huge"] });
    expect(orchestrationModelPolicy(undefined)).toEqual({});
    expect(orchestrationModelPolicy(readUserConfig(folder("orchestration: {}\n"))?.config)).toEqual({});
    expect(() => readUserConfig(folder("orchestration:\n  allowedModels: [pi]\n"))).toThrow(/allowedModels/);
    expect(() => readUserConfig(folder("orchestration:\n  deniedModels: [pi/model with space]\n"))).toThrow(/deniedModels/);
  });

  it("names the bad key instead of guessing", () => {
    expect(() => readUserConfig(folder("autocollapse_sidebar: yes\n"))).toThrow(/autocollapse_sidebar/);
    expect(() => readUserConfig(folder("thme: dark\n"))).toThrow(UserConfigError);
    expect(() => readUserConfig(folder("theme: [dark\n"))).toThrow(/not valid YAML/);
    expect(() => readUserConfig(folder("theme: blue\n"))).toThrow(/theme/);
  });

  it("caches the parsed config until the file's mtime or size changes, then re-reads it", async () => {
    const dir = folder("theme: base16\n");
    const file = path.join(dir, "config.yml");
    expect(uiSettings(readUserConfig(dir)?.config).theme).toBe("base16");
    expect(uiSettings(readUserConfig(dir)?.config).theme).toBe("base16");
    // A different file content with a changed size is seen on the next read (no cache-only staleness).
    writeFileSync(file, "theme: system\ntext_scale: 1.2\n");
    expect(uiSettings(readUserConfig(dir)?.config).theme).toBe("system");
    expect(readUserConfig(dir)?.config.text_scale).toBe(1.2);
    // And a file that disappears is no config again.
    rmSync(file);
    expect(readUserConfig(dir)).toBeNull();
  });

  describe("idle policy keys", () => {
    it("resolves hibernate_after_minutes and max_live_chats precedence", () => {
      // Absent: default 10 minutes, cap 4.
      const absent = readUserConfig(folder());
      expect(absent).toBeNull();
      const absentCfg = loadConfig({ HOME: tempDir("awui-home-"), AWUI_CONFIG_DIR: folder() });
      expect(absentCfg.hibernateAfterMinutes).toBe(10);
      expect(absentCfg.hibernateAfterMinutesExplicit).toBe(false);
      expect(absentCfg.maxLiveChats).toBe(4);
      

      // Explicit 0 disables automatic child parking and wins over any cap.
      const zero = readUserConfig(folder("hibernate_after_minutes: 0\nmax_live_chats: 9\n"));
      expect(zero?.config.hibernate_after_minutes).toBe(0);
      expect(zero?.config.max_live_chats).toBe(9);
      expect(loadConfig({ HOME: tempDir("awui-home-"), AWUI_CONFIG_DIR: folder("hibernate_after_minutes: 0\nmax_live_chats: 9\n") }, zero?.config).hibernateAfterMinutes).toBe(0);

      // Positive explicit legacy minutes with cap absent: cap defaults to 0.
      const legacyFile = readUserConfig(folder("hibernate_after_minutes: 120\n"));
      const legacy = loadConfig({ HOME: tempDir("awui-home-"), AWUI_CONFIG_DIR: folder("hibernate_after_minutes: 120\n") }, legacyFile?.config);
      expect(legacy.hibernateAfterMinutes).toBe(120);
      expect(legacy.hibernateAfterMinutesExplicit).toBe(true);
      expect(legacy.maxLiveChats).toBe(0);

      // Explicit cap with positive minutes keeps both.
      const bothFile = readUserConfig(folder("hibernate_after_minutes: 5\nmax_live_chats: 7\n"));
      const both = loadConfig({ HOME: tempDir("awui-home-"), AWUI_CONFIG_DIR: folder("hibernate_after_minutes: 5\nmax_live_chats: 7\n") }, bothFile?.config);
      expect(both.hibernateAfterMinutes).toBe(5);
      expect(both.maxLiveChats).toBe(7);

      // Invalid bounds and fractions are refused.
      expect(() => readUserConfig(folder("hibernate_after_minutes: -1\n"))).toThrow(UserConfigError);
      expect(() => readUserConfig(folder("hibernate_after_minutes: 1.5\n"))).toThrow(UserConfigError);
      expect(() => readUserConfig(folder("hibernate_after_minutes: 43201\n"))).toThrow(UserConfigError);
      expect(() => readUserConfig(folder("max_live_chats: -1\n"))).toThrow(UserConfigError);
      expect(() => readUserConfig(folder("max_live_chats: 1.5\n"))).toThrow(UserConfigError);
      expect(() => readUserConfig(folder("max_live_chats: 1001\n"))).toThrow(UserConfigError);
      expect(readUserConfig(folder("max_live_chats: 0\n"))?.config.max_live_chats).toBe(0);
      expect(readUserConfig(folder("max_live_chats: 1000\n"))?.config.max_live_chats).toBe(1000);
    });
  });
});
