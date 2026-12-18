// A real Codex app-server boundary: the first chat stays typeable while its thread starts,
// a prompt waits for that start, and code mode draws the same script card as Pi's.
import { spawn, type ChildProcess } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { E2E_PORT } from "../../playwright.config.js";

const ROOT = path.resolve(import.meta.dirname, "..", "..");
const base = mkdtempSync(path.join(tmpdir(), "awui-codex-exec-e2e-"));
const workspace = path.join(base, "project");
const codexHome = path.join(base, "codex");
const release = path.join(base, "release-thread");
// Every repeat owns a server, including the overlap while the previous repeat shuts down.
let port = E2E_PORT;
mkdirSync(workspace, { recursive: true });
let server: ChildProcess;

test.beforeAll(async () => {
  const reservation = createServer();
  await new Promise<void>((resolve) => reservation.listen(0, "127.0.0.1", resolve));
  const address = reservation.address();
  if (!address || typeof address !== "object") throw new Error("the fixture needs a TCP port");
  port = address.port;
  await new Promise<void>((resolve) => reservation.close(() => resolve()));
  server = spawn(process.execPath, ["dist/server/server/index.js"], {
    cwd: ROOT,
    env: {
      ...process.env,
      // The test may run from inside a real Codex session; its family must not leak into this fixture.

      AWUI_CONFIG_DIR: "",
      PORT: String(port),
      WORKSPACE_ROOTS: base,
      XDG_STATE_HOME: path.join(base, "state"),
      AWUI_HARNESSES: "codex",
      CODEX_BIN: path.join(ROOT, "tests/fixtures/fake-codex.mjs"),
      CODEX_HOME: codexHome,
      FAKE_CODEX_HOME: codexHome,
      FAKE_CODEX_STATE: path.join(base, "calls.json"),
      FAKE_CODEX_TRACE: path.join(base, "frames.jsonl"),
      FAKE_CODEX_HOLD_START: "1",
      FAKE_CODEX_RELEASE: release,
      FAKE_CODEX_TURN_NOTIFY_DELAY_MS: "250",
      FAKE_CODEX_MULTI_AGENT_WARNING: "turn",
      AWUI_HERDR: "0",
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let output = "";
  server.stdout?.on("data", (chunk) => { output += chunk.toString(); });
  server.stderr?.on("data", (chunk) => { output += chunk.toString(); });
  try {
    await expect.poll(() => output.includes("Local: http://") || server.exitCode !== null, { timeout: 20_000 }).toBe(true);
  } catch (error) {
    throw new Error(`fixture startup timed out: ${output}`, { cause: error });
  }
  if (!output.includes("Local: http://")) throw new Error(`fixture server did not start: ${output}`);
});

test.afterAll(async () => {
  // Release the fake's loop even when an assertion failed, so no fixture child lingers.
  writeFileSync(release, "now");
  if (server && server.exitCode === null) {
    const done = new Promise<void>((resolve) => server.once("exit", () => resolve()));
    server.kill("SIGTERM");
    await done;
  }
});

test("a slow first thread accepts a draft, sends when ready, and renders exec as a script", async ({ page }) => {
  await page.goto(`http://127.0.0.1:${port}`);
  await page.request.post(`http://127.0.0.1:${port}/api/workspaces/open`, { data: { path: workspace } });
  await page.getByRole("button", { name: "New chat", exact: true }).click();
  const pathInput = page.getByRole("dialog", { name: "Choose a project folder" }).getByLabel("Or type a path");
  await pathInput.fill(workspace);
  await pathInput.press("Enter");
  await expect(page.getByRole("dialog", { name: "Choose a project folder" })).toBeHidden();
  const input = page.getByRole("textbox", { name: "Message", exact: true });
  await input.fill("exec the first check");
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeEnabled();

  await page.getByRole("button", { name: "Send", exact: true }).click();
  // thread/start is still held. The draft belongs to the person, never to startup's pending request.
  await expect(input).toBeEditable();
  await expect(input).toHaveCSS("animation-name", "none");
  await input.fill("a note while Codex starts");
  await expect(input).toHaveValue("a note while Codex starts");
  writeFileSync(release, "now");
  await expect(page.getByTestId("user-prompt")).toHaveText("exec the first check");
  try {
    await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  } catch (error) {
    // Keep the observed frame sequence when a lifecycle regression returns.
    await test.info().attach("app-server-frames.jsonl", { body: readFileSync(path.join(base, "frames.jsonl"), "utf8"), contentType: "application/x-ndjson" });
    throw error;
  }
  const notice = page.getByText("`[features].multi_agent` is deprecated.", { exact: false });
  await expect(notice).toBeVisible();
  await expect(notice).toHaveCount(1);
  await expect(notice.locator("..").getByRole("button", { name: "Dismiss notice" })).toBeVisible();
  await page.getByTestId("tool-row").last().getByRole("button").first().click();
  await expect(page.getByText("Calls", { exact: true })).toBeVisible();
  await expect(page.getByRole("listitem", { name: /Ran git status -sb, done/ })).toBeVisible();
  await expect(page.getByText("Script completed", { exact: false })).toHaveCount(0);
  await expect(page.getByText("chunk_id", { exact: false })).toHaveCount(0);
  await expect(page.locator(".script-source")).toContainText("tools.exec_command({cmd:`git status -sb`})");
  await expect(page.locator(".script-result")).toContainText("* rust...origin/rust");
  // Sending waited for the thread; the late turn/started also must not surface not_running.
  await expect(page.getByText("Nothing is running to steer", { exact: false })).toHaveCount(0);
  await expect(page.getByText("Nothing is running to follow", { exact: false })).toHaveCount(0);
});
