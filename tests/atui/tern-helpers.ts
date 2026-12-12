// The Tern client's tests: a built or running server with fake harnesses, and the
// server of the suite's own. No OpenTUI renderer here — the retired atui render
// helpers went with src/atui; tern-fake.tsx stands in for the Tern pane.
import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

/** The suite's own server: a second run on this machine (another checkout, another agent) takes another port with ATUI_TEST_PORT. */
export const PORT = Number(process.env.ATUI_TEST_PORT ?? 4793);
export const BASE = `http://127.0.0.1:${PORT}`;

/**
 * A server of the suite's own. `port` and a `config.yml` body are for a test that needs a
 * setting the server reads from the file (a chat width, a theme); the config folder is this
 * run's own, never the developer's, and a test may rewrite the file mid-run (bootstrap re-reads it).
 */
export async function startServer(opts: { port?: number; config?: string; env?: Record<string, string | undefined> } = {}): Promise<{ root: string; base: string; configDir: string; stop: () => Promise<void> }> {
  const base = mkdtempSync(path.join(tmpdir(), "atui-test-"));
  const root = path.join(base, "workspaces");
  for (const name of ["alpha", "beta"]) mkdirSync(path.join(root, name), { recursive: true });
  const configDir = path.join(base, "config");
  mkdirSync(configDir, { recursive: true });
  if (opts.config !== undefined) writeFileSync(path.join(configDir, "config.yml"), opts.config);
  const env = {
    ...process.env,
    AWUI_CONFIG_DIR: configDir,
    // Never the developer's herdr: this server's sessions are not in any pane.
    AWUI_HERDR: "0",
    PORT: String(opts.port ?? PORT),
    AWUI_HARNESSES: "fake,fake-b",
    AWUI_FAKE_DELAY_MS: "20",
    AWUI_HEARTBEAT_MS: "1000",
    WORKSPACE_ROOTS: root,
    XDG_STATE_HOME: path.join(base, "state"),
    ...opts.env,
  };
  // AWUI_ATUI_SERVER names another server binary to drive instead of the built TypeScript
  // one: the Rust port's client run points it at `awui-serve`, and every test then exercises
  // the Tern client against that server.
  const rustServer = process.env.AWUI_ATUI_SERVER;
  const server: ChildProcess = rustServer
    ? spawn(rustServer, [], {
        env,
        stdio: ["ignore", "pipe", "pipe"],
      })
    : spawn("node", ["dist/server/server/index.js"], {
        env,
        stdio: ["ignore", "pipe", "pipe"],
      });
  // A server that dies mid-run (the clients then fail with "Cannot reach") must say why.
  server.once("exit", (code, signal) => process.stderr.write(`[tern-test] server exited code=${code} signal=${signal}\n${output.slice(-2000)}\n`));
  let output = "";
  const started = Promise.withResolvers<void>();
  const timer = setTimeout(() => started.reject(new Error(`server did not start:\n${output}`)), 20_000);
  const onData = (chunk: Buffer) => {
    output += chunk.toString();
    if (/Local: http:\/\/127\.0\.0\.1:\d+\//.test(output)) {
      clearTimeout(timer);
      started.resolve();
    }
  };
  server.stdout?.on("data", onData);
  server.stderr?.on("data", onData);
  server.once("exit", (code) => started.reject(new Error(`server exited (${code}):\n${output}`)));
  await started.promise;
  return {
    root,
    base: `http://127.0.0.1:${opts.port ?? PORT}`,
    configDir,
    stop: async () => {
      if (server.exitCode !== null) return;
      const exited = Promise.withResolvers<void>();
      server.once("exit", () => exited.resolve());
      server.kill("SIGTERM");
      await exited.promise;
    },
  };
}

export const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
