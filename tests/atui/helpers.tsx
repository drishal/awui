// atui render tests: the built server with fake harnesses, and atui mounted
// in OpenTUI's test renderer against it.
import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { createRoot } from "solid-js";
import type { CapturedSpan } from "@opentui/core";
import { testRender } from "@opentui/solid";
import { Server } from "../../src/atui/client.js";
import { createAtui, type Atui } from "../../src/atui/state.js";
import { App } from "../../src/atui/ui/app.js";
import { startTicker } from "../../src/atui/ui/ticker.js";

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
  // atui against that server.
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
  server.once("exit", (code, signal) => process.stderr.write(`[atui-test] server exited code=${code} signal=${signal}\n${output.slice(-2000)}\n`));
  let output = "";
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`server did not start:\n${output}`)), 20_000);
    const onData = (chunk: Buffer) => {
      output += chunk.toString();
      if (/Local: http:\/\/127\.0\.0\.1:\d+\//.test(output)) {
        clearTimeout(timer);
        resolve();
      }
    };
    server.stdout?.on("data", onData);
    server.stderr?.on("data", onData);
    server.once("exit", (code) => reject(new Error(`server exited (${code}):\n${output}`)));
  });
  return {
    root,
    base: `http://127.0.0.1:${opts.port ?? PORT}`,
    configDir,
    stop: async () => {
      if (server.exitCode !== null) return;
      const exited = new Promise((resolve) => server.once("exit", resolve));
      server.kill("SIGTERM");
      await exited;
    },
  };
}

export const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

export interface Mounted {
  renderer: Awaited<ReturnType<typeof testRender>>["renderer"];
  app: Atui;
  frame: () => Promise<string>;
  /** The frame's styled runs, row by row: colours and attributes, for what the characters alone cannot show. */
  spans: () => Promise<CapturedSpan[][]>;
  keys: Awaited<ReturnType<typeof testRender>>["mockInput"];
  mouse: Awaited<ReturnType<typeof testRender>>["mockMouse"];
  /** Wait until the frame shows `text` (or the predicate holds). */
  until: (check: string | (() => boolean), ms?: number) => Promise<string>;
  /** Click on the first place the frame shows `text`. */
  click: (text: string) => Promise<void>;
  /** Esc and the keys after it need a pause, as in a terminal (Esc starts escape sequences). */
  escape: () => Promise<void>;
  type: (text: string) => Promise<void>;
  exited: () => boolean;
  /** The terminal's size changed (a window resized): the next frame lays out at it. */
  resize: (width: number, height: number) => void;
  /** Close the app and wait for the renderer's terminal to be restored: the next mount has its own. */
  unmount: () => Promise<void>;
}

export async function mount(cwd: string, opts: { harness?: string; width?: number; height?: number; vim?: boolean; keybinds?: "emacs" | "vim"; base?: string } = {}): Promise<Mounted> {
  const app = createRoot(() => createAtui(new Server(opts.base ?? BASE), { cwd, harness: opts.harness ?? "fake" }));
  await app.init();
  startTicker();
  let exited = false;
  // exitOnCtrlC: the app reads Ctrl+C itself (its second press quits), as main.tsx tells the real renderer.
  const setup = await testRender(() => <App app={app} onExit={() => (exited = true)} keybinds={opts.keybinds ?? (opts.vim ? "vim" : "emacs")} showThoughts={app.showThoughts()} onShowThoughts={app.setShowThoughts} />, { width: opts.width ?? 140, height: opts.height ?? 36, exitOnCtrlC: false });
  const frame = async () => {
    await setup.renderOnce();
    return setup.captureCharFrame();
  };
  const until = async (check: string | (() => boolean), ms = 8000) => {
    const start = Date.now();
    for (;;) {
      const f = await frame();
      if (typeof check === "string" ? f.includes(check) : check()) return f;
      if (Date.now() - start > ms) throw new Error(`timed out waiting for ${typeof check === "string" ? JSON.stringify(check) : "a condition"}; frame:\n${f}`);
      await wait(50);
    }
  };
  const click = async (text: string) => {
    const rows = (await frame()).split("\n");
    for (let y = 0; y < rows.length; y++) {
      const x = (rows[y] as string).indexOf(text);
      if (x >= 0) {
        await setup.mockMouse.click(x, y);
        await wait(60);
        return;
      }
    }
    throw new Error(`nothing shows ${JSON.stringify(text)}`);
  };
  return {
    app,
    renderer: setup.renderer,
    frame,
    spans: async () => {
      await setup.renderOnce();
      return setup.captureSpans().lines.map((l) => l.spans);
    },
    keys: setup.mockInput,
    mouse: setup.mockMouse,
    until,
    click,
    escape: async () => {
      setup.mockInput.pressEscape();
      await wait(120);
    },
    type: async (text) => {
      await setup.mockInput.typeText(text);
      await wait(20);
    },
    exited: () => exited,
    resize: (width, height) => setup.resize(width, height),
    unmount: async () => {
      app.dispose();
      await setup.dispose();
    },
  };
}
