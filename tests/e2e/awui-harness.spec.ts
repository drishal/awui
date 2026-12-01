import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { chooseHarness, showSidebar } from "./helpers.js";

// The Awui scope on a server of its own: AWUI_FAKE_AWUI=1 swaps the harness's
// locked-down pi child for its fake stand-in, so the scope's start screen can be
// checked without booting a harness. This file owns port offset 8.
const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 8;

let ctx: { server: ChildProcess; base: string } | null = null;

test.beforeAll(async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-harness-"));
  const root = path.join(dir, "workspaces");
  mkdirSync(path.join(root, "proj"), { recursive: true });
  const configDir = path.join(dir, "awui");
  mkdirSync(configDir, { recursive: true });
  const env: NodeJS.ProcessEnv = { ...process.env, AWUI_CONFIG_DIR: configDir, AWUI_HARNESSES: "awui,fake,fake-b", AWUI_FAKE_AWUI: "1", WORKSPACE_ROOTS: root };
  for (const key of ["HOST", "PORT", "AUTH_USERNAME", "AUTH_PASSWORD", "AUTH_CREDENTIALS_FILE", "ALLOWED_HOSTS"]) delete env[key];
  env.PORT = String(PORT);
  env.XDG_STATE_HOME = path.join(dir, "state");
  env.THEME_FILE = path.join(dir, "none.yaml");
  const server = spawn(process.execPath, ["dist/server/server/index.js"], { env, stdio: ["ignore", "pipe", "pipe"] });
  let out = "";
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`server did not start:\n${out}`)), 20_000);
    const onData = (c: Buffer) => {
      out += c.toString();
      if (out.includes(`Local: http://127.0.0.1:${PORT}/`)) {
        clearTimeout(timer);
        resolve();
      }
    };
    server.stdout?.on("data", onData);
    server.stderr?.on("data", onData);
    server.once("exit", (code) => reject(new Error(`server exited (${code}):\n${out}`)));
  });
  ctx = { server, base: `http://127.0.0.1:${PORT}` };
});

test.afterAll(async () => {
  if (!ctx || ctx.server.exitCode !== null) return;
  const exited = new Promise((r) => ctx?.server.once("exit", r));
  ctx.server.kill("SIGTERM");
  await exited;
});

test("the Awui scope opens its read-only start screen, with no folder to pick", async ({ page }) => {
  const { base } = ctx as NonNullable<typeof ctx>;
  await page.goto(`${base}/`);
  await showSidebar(page);
  await chooseHarness(page, "Awui");
  await expect(page.getByRole("heading", { name: "Ask anything", exact: true })).toBeVisible();
  await expect(page.getByText("It reads, searches, and computes — it never edits your files.")).toBeVisible();
  // A projectless harness: the folder chip would ask for something it never uses.
  await expect(page.getByRole("button", { name: /^Folder: / })).toHaveCount(0);
});
