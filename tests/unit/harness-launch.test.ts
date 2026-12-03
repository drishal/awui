// Settings → Agents' launch editor: a built-in harness's command, arguments and own environment variables. The
// dialog's pure draft rules, the save (write-only values, the whole entry replaced, a restart pending), the rule that
// only this machine may set a program the server runs, and how the variables reach a harness: over the server's
// environment for that harness alone, and over a project's .envrc at the spawn site.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import request from "supertest";
import { afterEach, describe, expect, it } from "vitest";
import { parse } from "yaml";
import { launchChanged, launchDraftOf, launchIssue, launchPatchOf } from "../../src/web/launch-draft.js";
import { withHarnessEnv } from "../../src/server/platform-win.js";
import { readSettings, writeSettings, type SettingsContext } from "../../src/server/settings.js";
import { launchSettings } from "../../src/server/user-config.js";
import type { HarnessLaunchSettings, ServerSettings } from "../../src/shared/protocol.js";
import { makeTestApp, PASS, signedIn, tempDir, USER, type TestApp } from "../helpers/app.js";

describe("the launch editor's draft", () => {
  const saved: HarnessLaunchSettings = { id: "claude", command: "~/bin/claude", args: ["--verbose"], envNames: ["CLAUDE_CONFIG_DIR"], commandFromEnv: null, takesArgs: true, takesEnv: true };

  it("starts from the saved launch with every stored value hidden, and sees no change until one is made", () => {
    const draft = launchDraftOf(saved);
    expect(draft).toEqual({ command: "~/bin/claude", args: "--verbose", env: [{ name: "CLAUDE_CONFIG_DIR", value: "", stored: true }] });
    expect(launchChanged(draft, saved)).toBe(false);
    expect(launchChanged({ ...draft, args: "--verbose\n\n" }, saved)).toBe(false);
    expect(launchChanged({ ...draft, env: [...draft.env, { name: "", value: "", stored: false }] }, saved)).toBe(false);
    expect(launchChanged({ ...draft, env: [{ name: "CLAUDE_CONFIG_DIR", value: "~/.claude-work", stored: true }] }, saved)).toBe(true);
    expect(launchChanged({ ...draft, env: [] }, saved)).toBe(true);
  });

  it("saves the whole entry: arguments by line, a kept value as blank, a removed name left out", () => {
    const draft = { command: " claude ", args: "--add-dir\n/srv/docs with space\n", env: [{ name: "CLAUDE_CONFIG_DIR", value: "", stored: true }, { name: " API_BASE ", value: "https://x", stored: false }] };
    expect(launchPatchOf("claude", draft)).toEqual({ id: "claude", command: "claude", args: ["--add-dir", "/srv/docs with space"], env: { CLAUDE_CONFIG_DIR: "", API_BASE: "https://x" } });
    expect(launchPatchOf("claude", { command: "", args: "", env: [] })).toEqual({ id: "claude", command: "" });
  });

  it("refuses a bad name, a repeated one, awui's own per-chat names, and a new name with no value", () => {
    expect(launchIssue({ command: "", args: "", env: [{ name: "1BAD", value: "x", stored: false }] })).toMatch(/not a variable name/);
    expect(launchIssue({ command: "", args: "", env: [{ name: "A", value: "x", stored: false }, { name: "A", value: "y", stored: false }] })).toMatch(/set twice/);
    expect(launchIssue({ command: "", args: "", env: [{ name: "AWUI_ORCH_TOKEN", value: "x", stored: false }] })).toMatch(/awui's own/);
    expect(launchIssue({ command: "", args: "", env: [{ name: "NEW", value: "", stored: false }] })).toMatch(/needs a value/);
    expect(launchIssue({ command: "", args: "", env: [{ name: "", value: "x", stored: false }] })).toMatch(/needs a name/);
    expect(launchIssue({ command: "", args: "", env: [{ name: "KEPT", value: "", stored: true }, { name: "", value: "", stored: false }] })).toBeNull();
  });
});

describe("a harness's own variables", () => {
  it("lay over the server's environment, survive an adapter's copies, and never become a child's variable of their own", () => {
    const env = withHarnessEnv({ PATH: "/usr/bin", HOME: "/home/x" }, { CLAUDE_CONFIG_DIR: "/home/x/.claude-work" });
    expect(env.CLAUDE_CONFIG_DIR).toBe("/home/x/.claude-work");
    const copy = { ...env, EXTRA: "1" };
    // The pin rides along a spread (an enumerable symbol), and Object.keys, which a child's environment is built from, never lists it.
    expect(Object.getOwnPropertySymbols(copy)).toHaveLength(1);
    expect(Object.keys(copy).sort()).toEqual(["CLAUDE_CONFIG_DIR", "EXTRA", "HOME", "PATH"]);
  });

  it("are resolved per harness with ~/ expanded, and a *_BIN variable still wins over the command", () => {
    const config = { harnesses: { claude: { command: "~/bin/claude", env: { CLAUDE_CONFIG_DIR: "~/.claude-work" } }, opencode: { env: { OPENCODE_CONFIG: "/etc/oc.json" } } } };
    expect(launchSettings(config, {}, "/home/x")).toEqual({
      claude: { command: "/home/x/bin/claude", args: [], env: { CLAUDE_CONFIG_DIR: "/home/x/.claude-work" } },
      opencode: { args: [], env: { OPENCODE_CONFIG: "/etc/oc.json" } },
    });
    expect(launchSettings(config, { CLAUDE_BIN: "/opt/claude" }, "/home/x").claude?.command).toBe("/opt/claude");
  });
});

function context(): SettingsContext & { file: string } {
  const home = tempDir("awui-launch-home-");
  const configDir = path.join(home, "config");
  mkdirSync(configDir, { recursive: true });
  return {
    configDir,
    running: { port: 4783, host: "127.0.0.1", username: "", password: null, workspaceRoots: [home], allowedHosts: [], allowedTailscaleUsers: [], acpAgents: "[]", harnessLaunch: JSON.stringify({}) },
    envSet: new Set(),
    credentialsFile: path.join(home, "credentials.json"),
    canRestart: false,
    home,
    file: path.join(configDir, "config.yml"),
  };
}

describe("saving a harness's launch", () => {
  it("keeps a stored value it never showed, replaces the entry, waits for a restart, and drops the block when emptied", () => {
    const ctx = context();
    writeFileSync(ctx.file, "harnesses:\n  claude:\n    env:\n      ANTHROPIC_API_KEY: sk-secret\n");
    const before = readSettings(ctx, true);
    expect(before.values.harnessLaunch.find((h) => h.id === "claude")).toMatchObject({ envNames: ["ANTHROPIC_API_KEY"], takesArgs: true, takesEnv: true });
    expect(JSON.stringify(before)).not.toContain("sk-secret");
    expect(before.values.harnessLaunch.find((h) => h.id === "hermes")).toMatchObject({ takesArgs: false, takesEnv: false });

    const saved = writeSettings(ctx, { harnessLaunch: [{ id: "claude", command: "~/bin/claude", args: ["--verbose"], env: { ANTHROPIC_API_KEY: "", CLAUDE_CONFIG_DIR: "~/.claude-work" } }] });
    expect(saved.restartPending).toContain("harnessLaunch");
    const file = parse(readFileSync(ctx.file, "utf8")) as { harnesses: { claude: Record<string, unknown> } };
    expect(file.harnesses.claude).toEqual({ command: "~/bin/claude", args: ["--verbose"], env: { ANTHROPIC_API_KEY: "sk-secret", CLAUDE_CONFIG_DIR: "~/.claude-work" } });

    // Hermes takes a command only: arguments and variables sent for it are not written.
    writeSettings(ctx, { harnessLaunch: [{ id: "hermes", command: "hermes-dev", args: ["--x"], env: { A: "b" } }] });
    expect((parse(readFileSync(ctx.file, "utf8")) as { harnesses: { hermes: unknown } }).harnesses.hermes).toEqual({ command: "hermes-dev" });

    writeSettings(ctx, { harnessLaunch: [{ id: "claude", command: "" }, { id: "hermes", command: "" }] });
    expect(readFileSync(ctx.file, "utf8")).not.toMatch(/claude|hermes|sk-secret/);
  });

  it("refuses a device other than this machine, before anything is written", () => {
    const ctx = context();
    writeFileSync(ctx.file, "theme: dark\n");
    const lan = { local: false, kind: "lan" as const, authority: "192.168.1.50:4783", tailscaleUser: null };
    expect(() => writeSettings(ctx, { harnessLaunch: [{ id: "pi", command: "/tmp/evil" }] }, lan)).toThrow(/machine running the server/);
    const serve = { local: true, kind: "loopback" as const, authority: "127.0.0.1", tailscaleUser: "someone@example.com" };
    expect(() => writeSettings(ctx, { harnessLaunch: [{ id: "pi", command: "/tmp/evil" }] }, serve)).toThrow(/machine running the server/);
    expect(readFileSync(ctx.file, "utf8")).toBe("theme: dark\n");
  });
});

describe("the launch over the routes", () => {
  let t: TestApp | null = null;
  afterEach(async () => {
    await t?.close();
    t = null;
  });

  it("lets this machine save it and tells a LAN device it may only read it", async () => {
    const LAN = "192.168.1.50";
    t = await makeTestApp({ withSettings: true, withPassword: true, lanHosts: [LAN] });
    const local = await signedIn(t);
    const mine = (await local.get("/api/settings").expect(200)).body as ServerSettings;
    expect(mine.launchEditable).toBe(true);
    await local.put("/api/settings").send({ harnessLaunch: [{ id: "codex", env: { CODEX_HOME: "~/.codex-work" } }] }).expect(200);
    expect(readFileSync(path.join(t.root, "settings", "config.yml"), "utf8")).toContain("CODEX_HOME");
    await local.put("/api/settings").send({ harnessLaunch: [{ id: "codex", env: { AWUI_RENDER_TOKEN: "x" } }] }).expect(400);

    const host = `${LAN}:${t.port}`;
    const cookie = String((await request(t.server).post("/api/login").set("Host", host).send({ username: USER, password: PASS })).headers["set-cookie"] as unknown as string[]).split(";")[0] as string;
    const theirs = (await request(t.server).get("/api/settings").set("Host", host).set("Cookie", cookie).expect(200)).body as ServerSettings;
    expect(theirs.launchEditable).toBe(false);
    const refused = await request(t.server).put("/api/settings").set("Host", host).set("Cookie", cookie).send({ harnessLaunch: [{ id: "pi", command: "/tmp/evil" }] });
    expect(refused.status).toBe(403);
    expect(refused.body.code).toBe("local_only");
    expect(readFileSync(path.join(t.root, "settings", "config.yml"), "utf8")).not.toContain("/tmp/evil");
  });
});
