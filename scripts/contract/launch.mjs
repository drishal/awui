// Starts the implementation under test on a free port with a fresh state and
// config folder, waits for /api/health, and tears the whole process group down.
// `AWUI_CONTRACT_BASE_URL` skips launch and drives a server someone else started;
// `AWUI_CONTRACT_TARGET=ts|rust` chooses the built JS server or awui-serve.
import { spawn } from "node:child_process";
import { closeSync, mkdirSync, mkdtempSync, openSync, rmSync, writeFileSync } from "node:fs";
import net from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { send } from "./http.mjs";

const root = path.resolve(import.meta.dirname, "../..");

export function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitHealth(baseUrl, child, logFile) {
  const at = Date.now();
  while (Date.now() - at < 20_000) {
    if (child?.exitCode !== null && child?.exitCode !== undefined) throw new Error(`server exited (${child.exitCode}); see ${logFile}`);
    try {
      const res = await send(baseUrl, "/api/health", { timeout: 1_000 });
      if (res.status === 200 && res.json().ok === true) return res.json();
    } catch {
      // A server that has not bound its port yet is the normal case here.
    }
    await sleep(100);
  }
  throw new Error(`server did not become healthy in 20 s; see ${logFile}`);
}

/**
 * Options are per test file (or describe block): `env` adds any variable a case
 * needs, e.g. a password, ALLOWED_HOSTS or a short heartbeat interval.
 */
export async function launchServer(options = {}) {
  const external = process.env.AWUI_CONTRACT_BASE_URL?.replace(/\/$/, "");
  if (external) {
    const health = await send(external, "/api/health", { timeout: 5_000 });
    if (health.status !== 200 || health.json().ok !== true) throw new Error(`${external} is not an awui server`);
    return {
      baseUrl: external, target: "external", port: Number(new URL(external).port), external: true,
      stateDir: null, configDir: null, health: health.json(), env: {},
      async stop() {},
    };
  }

  const target = process.env.AWUI_CONTRACT_TARGET === "rust" ? "rust" : "ts";
  const tmp = mkdtempSync(path.join(tmpdir(), "awui-contract-"));
  const stateHome = path.join(tmp, "state");
  const configHome = path.join(tmp, "config");
  const configDir = path.join(configHome, "awui");
  const stateDir = path.join(stateHome, "awui");
  mkdirSync(stateDir, { recursive: true, mode: 0o700 });
  mkdirSync(configDir, { recursive: true, mode: 0o700 });
  writeFileSync(path.join(configDir, "config.yml"), "# contract test config: no user settings\n");
  const port = await freePort();
  const command = target === "ts" ? [process.execPath, [path.join(root, "dist/server/server/index.js")]] : [process.env.AWUI_RUST_BIN || "/workspace/rust-cargo-target/serve/debug/awui-serve", []];
  const env = {
    ...process.env,
    PORT: String(port),
    HOST: options.host ?? "127.0.0.1",
    AWUI_HARNESSES: options.harnesses ?? "fake",
    AWUI_HERDR: "0",
    AWUI_FAKE_DELAY_MS: "0",
    // A terminal case drives a shell with no client to answer its capability
    // queries, so an interactive prompt (fish, zsh) buffers the commands it is
    // sent and the replay stays empty. Pin a plain shell: these cases measure
    // the stream, not the developer's prompt.
    SHELL: options.shell ?? "/bin/sh",
    AWUI_HEARTBEAT_MS: String(options.heartbeatMs ?? 150),
    XDG_STATE_HOME: stateHome,
    XDG_CONFIG_HOME: configHome,
    ...(options.env ?? {}),
  };
  // A contract server is never under a supervisor: a developer running the suite from a
  // systemd unit must still see the recorded "no restart supervisor" answer.
  for (const name of ["HERDR_ENV", "HERDR_SOCKET_PATH", "HERDR_PANE_ID", "HERDR_WORKSPACE_ID", "HERDR_TAB_ID", "INVOCATION_ID", "NOTIFY_SOCKET", "AWUI_CONTRACT_TARGET", "AWUI_CONTRACT_BASE_URL"]) delete env[name];
  const logFile = path.join(tmp, "server.log");
  const logFd = openSync(logFile, "a");
  const child = spawn(command[0], command[1], { cwd: root, env, detached: true, stdio: ["ignore", logFd, logFd] });
  const baseUrl = `http://127.0.0.1:${port}`;
  try {
    const health = await waitHealth(baseUrl, child, logFile);
    return {
      baseUrl, port, target, stateDir, configDir, logFile, health, env,
      async stop() {
        if (child.exitCode === null && child.signalCode === null) {
          try { process.kill(-child.pid, "SIGTERM"); } catch { child.kill("SIGTERM"); }
          await Promise.race([new Promise((r) => child.once("exit", r)), sleep(3_000)]);
          try { process.kill(-child.pid, "SIGKILL"); } catch {}
        }
        closeSync(logFd);
        rmSync(tmp, { recursive: true, force: true });
      },
    };
  } catch (error) {
    try { process.kill(-child.pid, "SIGKILL"); } catch {}
    closeSync(logFd);
    throw error;
  }
}

/** Run `node scripts/contract/launch.mjs` for a manual smoke check of the launcher. */
if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(new URL(import.meta.url).pathname)) {
  const server = await launchServer();
  console.log(JSON.stringify({ baseUrl: server.baseUrl, target: server.target, health: server.health }));
  await server.stop();
}
