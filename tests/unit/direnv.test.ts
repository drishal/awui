// direnv's spawn-env plumbing: the .envrc above a chat's project applies to the
// harness envForSpawn returns, the blocked state is reported, and allowEnvrc
// consents it. Real direnv against temp folders (skipped where direnv is absent).
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { allowEnvrc, clearDirenvCache, direnvState, direnvStateAsync, envForSpawn, findEnvrc, prepareSpawnEnv } from "../../src/server/direnv.js";
import { IS_WINDOWS, spawnHarness } from "../../src/server/platform-win.js";

const HAS_DIRENV = (() => {
  try {
    execFileSync("direnv", ["version"], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
})();

const roots: string[] = [];
function makeProject(withRc = true): string {
  const root = mkdtempSync(path.join(tmpdir(), "awui-direnv-"));
  roots.push(root);
  mkdirSync(path.join(root, "proj"));
  if (withRc) writeFileSync(path.join(root, "proj", ".envrc"), "export AWUI_TEST_ENVRC=from-envrc\nexport DIRENV_LOG_FORMAT=\n");
  return root;
}

afterEach(() => {
  clearDirenvCache();
});

/**
 * The caller's system directory: wherever this machine keeps `sh`, since the spawn fails with ENOENT when no shell is
 * on the PATH it is given. NixOS keeps it in /run/current-system/sw/bin (no /usr/bin/sh there); elsewhere it is
 * /usr/bin or /bin, or a Nix profile on another distribution. NixOS's place is asked first, then the PATH this test
 * runs under (a devenv or nix shell's own `sh`), then the standard places.
 */
function systemBinDir(): string {
  const candidates = ["/run/current-system/sw/bin", ...(process.env.PATH ?? "").split(path.delimiter), "/usr/bin", "/bin"];
  const found = candidates.find((dir) => dir && path.isAbsolute(dir) && existsSync(path.join(dir, "sh")));
  if (!found) throw new Error("no sh in /run/current-system/sw/bin, on PATH, in /usr/bin or in /bin");
  return found;
}

describe.skipIf(!HAS_DIRENV)("direnv spawn env", () => {
  it("finds the nearest .envrc up the tree and none without one", () => {
    const root = makeProject();
    const nested = path.join(root, "proj", "src", "deep");
    mkdirSync(nested, { recursive: true });
    expect(findEnvrc(nested)).toBe(path.join(root, "proj", ".envrc"));
    expect(findEnvrc(root)).toBeNull();
    expect(findEnvrc(tmpdir())).toBeNull();
  });

  it("applies an allowed .envrc to the spawn env", () => {
    const root = makeProject();
    const proj = path.join(root, "proj");
    expect(allowEnvrc(proj)).toBe(true);
    clearDirenvCache();
    const { env, state } = envForSpawn(proj);
    expect(state.blocked).toBe(false);
    expect(env.AWUI_TEST_ENVRC).toBe("from-envrc");
    // direnv's own session bookkeeping never reaches a spawned agent.
    expect(env.DIRENV_DIFF).toBeUndefined();
    expect(env.DIRENV_DIR).toBeUndefined();
    expect(env.DIRENV_WATCHES).toBeUndefined();
  });

  it.skipIf(IS_WINDOWS)("project tools win over caller env, and a harness binary on the caller PATH still resolves", () => {
    const root = makeProject();
    const proj = path.join(root, "proj");
    const cargo = path.join(root, "toolchain", "bin");
    const piBin = path.join(root, "agent", "bin");
    mkdirSync(cargo, { recursive: true });
    mkdirSync(piBin, { recursive: true });
    // Project toolchain provides cargo (the direnv env); the caller's PATH provides the pi harness binary.
    writeFileSync(path.join(cargo, "cargo"), "#!/bin/sh\nprintf 'nightly cargo\\n'\n", { mode: 0o755 });
    writeFileSync(path.join(piBin, "pi"), "#!/bin/sh\nprintf 'resolved pi via inherited PATH\\n'\n", { mode: 0o755 });
    writeFileSync(path.join(proj, ".envrc"), `export PATH=${JSON.stringify(cargo)}\nexport DEVENV_ROOT=${JSON.stringify(proj)}\nexport CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=/nix/store/project-mingw-cc\n`);
    expect(allowEnvrc(proj)).toBe(true);
    const system = systemBinDir();
    const callerEnv = { ...process.env, PATH: `${piBin}:${system}`, DEVENV_ROOT: "/another/project", AWUI_RENDER_TOKEN: "chat-token" };
    const child = spawnHarness("sh", ["-c", "printf '%s\\n' \"$DEVENV_ROOT\" \"$CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER\" \"$AWUI_RENDER_TOKEN\"; cargo; pi"], { cwd: proj, env: callerEnv });
    let stdout = "";
    child.stdout.on("data", (chunk) => (stdout += chunk));
    return new Promise<void>((resolve, reject) => {
      child.once("error", reject);
      child.once("close", (code) => {
        try {
          expect(code).toBe(0);
          expect(stdout.trimEnd().split("\n")).toEqual([proj, "/nix/store/project-mingw-cc", "chat-token", "nightly cargo", "resolved pi via inherited PATH"]);
          resolve();
        } catch (error) {
          reject(error);
        }
      });
    });
  });

  it("reports a fresh .envrc as blocked and leaves the env unchanged", () => {
    const root = makeProject();
    const proj = path.join(root, "proj");
    const first = envForSpawn(proj);
    expect(first.state.blocked).toBe(true);
    expect(first.state.rcPath).toBe(path.join(proj, ".envrc"));
    expect(first.env.AWUI_TEST_ENVRC).toBeUndefined();
    // Allowing clears the block for the next look, without a restart.
    expect(allowEnvrc(proj)).toBe(true);
    const second = envForSpawn(proj);
    expect(second.state.blocked).toBe(false);
    expect(second.env.AWUI_TEST_ENVRC).toBe("from-envrc");
  });

  it("reads the blocked state without evaluating the .envrc", () => {
    const root = makeProject();
    const proj = path.join(root, "proj");
    // An .envrc that would run for ages (and leave a marker) if anything evaluated it.
    writeFileSync(path.join(proj, ".envrc"), `touch ${JSON.stringify(path.join(root, "ran"))}\nsleep 20\n`);
    const started = Date.now();
    expect(direnvState(proj)).toEqual({ blocked: true, rcPath: path.join(proj, ".envrc"), allowed: false });
    expect(allowEnvrc(proj)).toBe(true);
    expect(direnvState(proj).blocked).toBe(false);
    expect(direnvState(proj).allowed).toBe(true);
    expect(Date.now() - started).toBeLessThan(5_000);
    expect(existsSync(path.join(root, "ran"))).toBe(false);
    expect(direnvState(root)).toEqual({ blocked: false, rcPath: null, allowed: null });
  });

  it("reads the same state off the event loop, and re-reads it after an edit or an allow", async () => {
    const root = makeProject();
    const proj = path.join(root, "proj");
    expect(await direnvStateAsync(proj)).toEqual({ blocked: true, rcPath: path.join(proj, ".envrc"), allowed: false });
    expect(await direnvStateAsync(proj)).toEqual({ blocked: true, rcPath: path.join(proj, ".envrc"), allowed: false });
    expect(allowEnvrc(proj)).toBe(true);
    expect((await direnvStateAsync(proj)).allowed).toBe(true);
    // An edit changes the stamp, so the next call asks direnv again (blocked again until allowed).
    writeFileSync(path.join(proj, ".envrc"), "export AWUI_TEST_ENVRC=edited\nexport DIRENV_LOG_FORMAT=\n");
    expect((await direnvStateAsync(proj)).blocked).toBe(true);
    expect(await direnvStateAsync(root)).toEqual({ blocked: false, rcPath: null, allowed: null });
  });

  it("evaluates off the event loop and leaves the answer cached for the spawn", async () => {
    const root = makeProject();
    const proj = path.join(root, "proj");
    const ran = path.join(root, "ran");
    writeFileSync(path.join(proj, ".envrc"), `echo run >> ${JSON.stringify(ran)}\nsleep 1\nexport AWUI_TEST_ENVRC=prepared\nexport DIRENV_LOG_FORMAT=\n`);
    expect(allowEnvrc(proj)).toBe(true);
    clearDirenvCache();
    let ticks = 0;
    const timer = setInterval(() => (ticks += 1), 50);
    await prepareSpawnEnv(proj);
    clearInterval(timer);
    // A second of evaluation: a blocked loop would have let almost none of the 50 ms ticks through.
    expect(ticks).toBeGreaterThan(8);
    expect(envForSpawn(proj).env.AWUI_TEST_ENVRC).toBe("prepared");
    expect(readFileSync(ran, "utf8").trim().split("\n")).toHaveLength(1);
  });

  it("evaluates again when a file the .envrc is built from changes", async () => {
    const root = makeProject();
    const proj = path.join(root, "proj");
    const ran = path.join(root, "ran");
    writeFileSync(path.join(proj, ".envrc"), `echo run >> ${JSON.stringify(ran)}\nexport DIRENV_LOG_FORMAT=\n`);
    expect(allowEnvrc(proj)).toBe(true);
    clearDirenvCache();
    await prepareSpawnEnv(proj);
    envForSpawn(proj);
    await prepareSpawnEnv(proj);
    expect(readFileSync(ran, "utf8").trim().split("\n")).toHaveLength(1);
    writeFileSync(path.join(proj, "devenv.lock"), "{}");
    envForSpawn(proj);
    expect(readFileSync(ran, "utf8").trim().split("\n")).toHaveLength(2);
  });

  it("re-reads when the .envrc changes on disk", () => {
    const root = makeProject();
    const proj = path.join(root, "proj");
    allowEnvrc(proj);
    expect(envForSpawn(proj).env.AWUI_TEST_ENVRC).toBe("from-envrc");
    // Renaming the variable without touching the file would serve the cache; rewriting it must not.
    writeFileSync(path.join(proj, ".envrc"), "export AWUI_TEST_ENVRC=second\n");
    const next = envForSpawn(proj);
    // A changed .envrc is blocked again until allowed (direnv's own gate), and old values never leak.
    expect(next.state.blocked).toBe(true);
    expect(next.env.AWUI_TEST_ENVRC).toBeUndefined();
    expect(allowEnvrc(proj)).toBe(true);
    expect(envForSpawn(proj).env.AWUI_TEST_ENVRC).toBe("second");
  });

  it.skipIf(IS_WINDOWS)("a project without one anywhere keeps an intentional render token", () => {
    const root = mkdtempSync(path.join(tmpdir(), "awui-direnv-none-"));
    roots.push(root);
    const proj = path.join(root, "proj");
    mkdirSync(proj);
    const { env, state } = envForSpawn(proj);
    expect(state.blocked).toBe(false);
    expect(state.rcPath).toBeNull();
    expect(env.AWUI_TEST_ENVRC).toBeUndefined();
    expect(allowEnvrc(proj)).toBe(false);
    const callerEnv = { ...process.env, AWUI_RENDER_TOKEN: "chat-token" };
    const child = spawnHarness("sh", ["-c", "printf %s \"$AWUI_RENDER_TOKEN\""], { cwd: proj, env: callerEnv });
    let stdout = "";
    child.stdout.on("data", (chunk) => (stdout += chunk));
    return new Promise<void>((resolve, reject) => child.once("error", reject).once("close", () => {
      try {
        expect(stdout).toBe("chat-token");
        resolve();
      } catch (error) {
        reject(error);
      }
    }));
  });

});

// The regression 057380c fixed needs no direnv: with no .envrc, envForSpawn returns
// the server's own environment, which is exactly the ambient-env case. So this runs
// wherever a POSIX shell does, not only where direnv is installed.
describe.skipIf(IS_WINDOWS)("spawn harness credentials", () => {
  it("a tool token the caller passed wins over one the server inherited, and an absent one is removed", async () => {
    const root = mkdtempSync(path.join(tmpdir(), "awui-spawn-tools-"));
    const proj = path.join(root, "proj");
    mkdirSync(proj);
    const keys = ["AWUI_ORCH_TOKEN", "AWUI_ORCH_URL", "AWUI_RENDER_TOKEN", "AWUI_RENDER_URL", "AWUI_ORCH_TOOLS_FILE", "AWUI_RENDER_TOOLS_FILE"] as const;
    const saved = new Map(keys.map((key) => [key, process.env[key]]));
    try {
      // What a server started from another awui chat's shell carries.
      process.env.AWUI_ORCH_TOKEN = "ambient-orch";
      process.env.AWUI_ORCH_URL = "http://127.0.0.1:4783/api/orchestration";
      process.env.AWUI_RENDER_TOKEN = "ambient-render";
      process.env.AWUI_RENDER_URL = "http://127.0.0.1:4783/api/render";
      process.env.AWUI_ORCH_TOOLS_FILE = "/tmp/ambient/orchestration/tools.json";
      process.env.AWUI_RENDER_TOOLS_FILE = "/tmp/ambient/render/tools.json";
      const script = "printf '%s|%s|%s|%s|%s|%s' \"$AWUI_ORCH_TOKEN\" \"$AWUI_ORCH_URL\" \"$AWUI_RENDER_TOKEN\" \"$AWUI_RENDER_URL\" \"$AWUI_ORCH_TOOLS_FILE\" \"$AWUI_RENDER_TOOLS_FILE\"";
      const run = (env?: NodeJS.ProcessEnv): Promise<string> => {
        const { promise, resolve, reject } = Promise.withResolvers<string>();
        const child = spawnHarness("sh", ["-c", script], { cwd: proj, ...(env ? { env } : {}) });
        let stdout = "";
        child.stdout.on("data", (chunk) => (stdout += chunk));
        child.once("error", reject);
        child.once("close", () => resolve(stdout));
        return promise;
      };
      // The chat's own token wins; the render pair and catalogue it did not pass are gone, not inherited.
      expect(await run({ AWUI_ORCH_TOKEN: "chat-orch", AWUI_ORCH_URL: "http://127.0.0.1:4796/api/orchestration" })).toBe("chat-orch|http://127.0.0.1:4796/api/orchestration||||");
      // No tool env at all: none of the server's tokens or paths reaches the child.
      expect(await run()).toBe("|||||");
    } finally {
      for (const [key, value] of saved) {
        if (value === undefined) delete process.env[key];
        else process.env[key] = value;
      }
    }
  });
});
