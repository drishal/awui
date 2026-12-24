import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { appendFileSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { E2E_PORT } from "../../playwright.config.js";
import { startFakeWhisper } from "../fixtures/fake-whisper.mjs";
import { startFakeHerdr } from "../helpers/fake-herdr.js";

/** Start a fake-harness server without changing the caller's fixture environment. */
export async function launchFixture(port: number, shared = false, voiceEnabled = false, extraEnv: Record<string, string> = {}) {
  const base = mkdtempSync(path.join(tmpdir(), "awui-e2e-"));
  const root = path.join(base, "workspaces");
  for (const name of ["alpha", "beta", ".hidden-proj"]) mkdirSync(path.join(root, name), { recursive: true });
  // A repository for the git panel's writes (git.spec.ts): one commit, one changed
  // file, one new one. Nothing else in the suite runs in it.
  const gitProject = path.join(root, "gamma");
  mkdirSync(gitProject, { recursive: true });
  const runGit = (...args: string[]) => execFileSync("git", args, { cwd: gitProject, stdio: "ignore" });
  runGit("init", "-q", "-b", "main");
  runGit("config", "user.name", "E2E");
  runGit("config", "user.email", "e2e@example.com");
  writeFileSync(path.join(gitProject, "hello.txt"), "one\n");
  runGit("add", "-A");
  runGit("commit", "-qm", "first");
  writeFileSync(path.join(gitProject, "hello.txt"), "one\ntwo\n");
  writeFileSync(path.join(gitProject, "new.txt"), "new\n");
  // A Markdown file for the viewer's rendered preview (unified.spec.ts).
  writeFileSync(path.join(gitProject, "pic.png"), Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64"));
  writeFileSync(path.join(gitProject, "page.html"), '<!doctype html><h1>Preview</h1><script>document.body.dataset.ran = "1";</script>\n');
  writeFileSync(path.join(gitProject, "notes.md"), "# Notes\n\nSome **bold** words and a [link](https://example.com).\n\n```text\n# Not an outline\n```\n\n## Testing notes\n\nEnough detail to make this section an actual reading target.\n");
  // A repository that declares its own awui.yml (worktree-config.spec.ts): one commit, one
  // setup command that writes a file. Nothing else in the suite runs in it.
  const configProject = path.join(root, "delta");
  mkdirSync(configProject, { recursive: true });
  const runConfigGit = (...args: string[]) => execFileSync("git", args, { cwd: configProject, stdio: "ignore" });
  runConfigGit("init", "-q", "-b", "main");
  runConfigGit("config", "user.name", "E2E");
  runConfigGit("config", "user.email", "e2e@example.com");
  writeFileSync(path.join(configProject, "readme.md"), "# Delta\n");
  writeFileSync(path.join(configProject, "awui.yml"), "base: main\nsetup: echo set-up > setup.txt\n");
  mkdirSync(path.join(configProject, "node_modules"));
  writeFileSync(path.join(configProject, ".gitignore"), "node_modules/\n");
  runConfigGit("add", "-A");
  runConfigGit("commit", "-qm", "first");
  const themeFile = path.join(base, "theme.yaml");
  copyFileSync(path.join(import.meta.dirname, "..", "fixtures", "themes", "stylix.yaml"), themeFile);
  // A stand-in herdr instead of the developer's: its panes are what a test writes to agents.json, and
  // what it was asked lands in calls.jsonl (herdr.spec.ts).
  const herdrDir = path.join(base, "herdr");
  mkdirSync(herdrDir);
  writeFileSync(path.join(herdrDir, "agents.json"), "[]");
  const herdr = await startFakeHerdr(
    path.join(herdrDir, "herdr.sock"),
    () => JSON.parse(readFileSync(path.join(herdrDir, "agents.json"), "utf8")) as unknown[],
    (call) => appendFileSync(path.join(herdrDir, "calls.jsonl"), `${JSON.stringify(call)}\n`),
  );
  // AWUI_E2E_SERVER names another server binary to drive instead of the built
  // TypeScript one: the Rust port's acceptance run points it at `awui-serve`, and
  // every spec then exercises the unchanged web bundle against that server.
  const rustServer = process.env.AWUI_E2E_SERVER;
  const voice = voiceEnabled ? await startFakeWhisper() : null;
  const configDir = voice ? path.join(base, "config") : "";
  if (voice) {
    mkdirSync(configDir);
    writeFileSync(path.join(configDir, "config.yml"), [
      "voice:", "  provider: openai-compatible", `  endpoint: ${voice.url}/v1`,
      "  model: fake-whisper", "  speak_model: fake-tts", "  speak_voice: alloy", "  shortcut_mode: toggle", "",
    ].join("\n"));
  }
  const serverEnv = {
      ...process.env,
      // The terminal panel starts $SHELL; the developer's own (fish, with its prompt and completions) would make
      // terminal.spec.ts depend on whose machine it runs on. Nothing else in the server reads SHELL. PS1 fixes the
      // prompt the spec waits for (bash as sh says "sh-5.2$ ", root's dash "# ").
      SHELL: "/bin/sh",
      PS1: "$ ",
      HERDR_SOCKET_PATH: path.join(herdrDir, "herdr.sock"),
      AWUI_HERDR: "1",
      // Never pick up the developer's own config.yml (host, login, theme).
      AWUI_CONFIG_DIR: configDir,
      PORT: String(port),
      AWUI_HARNESSES: process.env.AWUI_OVERFLOW_FIXTURE === "1" ? "fake-overflow,fake-overflow-b,opencode" : "fake,fake-b,opencode",
      // Constellation runs need a visible steer/queue window; an explicit caller setting still wins.
      AWUI_FAKE_DELAY_MS: process.env.AWUI_FAKE_DELAY_MS ?? "60",
      OPENCODE_BIN: path.join(import.meta.dirname, "..", "fixtures", "fake-opencode.mjs"),
      FAKE_OPENCODE_STATE: (shared ? process.env.AWUI_OPENCODE_STATE : undefined) ?? path.join(base, "opencode-state.json"),
      AWUI_HEARTBEAT_MS: "1000",
      WORKSPACE_ROOTS: root,
      XDG_STATE_HOME: path.join(base, "state"),
      THEME_FILE: themeFile,
      ...extraEnv,
  };
  const server: ChildProcess = rustServer
    ? spawn(rustServer, [], {
        cwd: path.resolve(import.meta.dirname, "..", ".."),
        env: serverEnv,
        stdio: ["ignore", "pipe", "pipe"],
      })
    : spawn(process.execPath, ["dist/server/server/index.js"], {
        // Inherit neither caller's git workdir nor /tmp used to drive live live.
        cwd: path.resolve(import.meta.dirname, "..", ".."),
        env: serverEnv,
        stdio: ["ignore", "pipe", "pipe"],
      });
  let output = "";
  const cleanup = async () => {
    await Promise.all([herdr.close(), voice?.close()]);
    try {
      if (server.exitCode !== null) return;
      const exited = new Promise((resolve) => server.once("exit", resolve));
      server.kill("SIGTERM");
      await exited;
    } finally {
      // This setup owns the whole synthetic sandbox, not just the project folders.
      rmSync(base, { recursive: true, force: true });
    }
  };
  let baseURL: string;
  try {
    baseURL = await new Promise<string>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`server did not start:\n${output}`)), 20_000);
      const onData = (chunk: Buffer) => {
        output += chunk.toString();
        const url = /Local: (http:\/\/127\.0\.0\.1:\d+)\//.exec(output)?.[1];
        if (url) {
          clearTimeout(timer);
          resolve(url);
        }
      };
      server.stdout?.on("data", onData);
      server.stderr?.on("data", onData);
      server.once("exit", (code) => {
        clearTimeout(timer);
        reject(new Error(`server exited (${code}):\n${output}`));
      });
    });
  } catch (error) {
    // A rejected startup owns a sandbox too; stop it before removing the whole base.
    await cleanup();
    throw error;
  }
  return { baseURL, root, herdrDir, voice, configDir, opencodeState: path.join(base, "opencode-state.json"), cleanup };
}

/** Publish the one fixture shared by a Playwright shard and its workers. */
export async function startFixture(port: number): Promise<() => Promise<void>> {
  const fixture = await launchFixture(port, true);
  process.env.AWUI_E2E_ROOT = fixture.root;
  process.env.AWUI_E2E_HERDR = fixture.herdrDir;
  process.env.AWUI_OPENCODE_STATE = fixture.opencodeState;
  return fixture.cleanup;
}

/** Playwright passes its config object to the setup hook; keep that public contract unchanged. */
export default async function globalSetup(): Promise<() => Promise<void>> {
  return startFixture(E2E_PORT);
}
