import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { parse as parseYaml } from "yaml";

// One isolated server: role editing writes config.yml through the same API as the other Settings forms.
const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 12;
const dir = mkdtempSync(path.join(tmpdir(), "awui-roles-settings-"));
const configFile = path.join(dir, "awui", "config.yml");
const project = path.join(dir, "workspaces", "proj");
mkdirSync(project, { recursive: true });
mkdirSync(path.dirname(configFile), { recursive: true });
let server: ChildProcess | null = null;
const base = `http://127.0.0.1:${PORT}`;

test.beforeAll(async () => {
  const env: NodeJS.ProcessEnv = { ...process.env, PORT: String(PORT), AWUI_CONFIG_DIR: path.dirname(configFile), AWUI_HARNESSES: "fake,fake-b", WORKSPACE_ROOTS: path.dirname(project), XDG_STATE_HOME: path.join(dir, "state"), AWUI_HERDR: "0" };
  for (const key of ["HOST", "AUTH_USERNAME", "AUTH_PASSWORD", "AUTH_CREDENTIALS_FILE", "ALLOWED_HOSTS"]) delete env[key];
  // Acceptance against the Rust server must also select its binary for this file's own server.
  server = process.env.AWUI_E2E_SERVER
    ? spawn(process.env.AWUI_E2E_SERVER, [], { env, stdio: ["ignore", "pipe", "pipe"] })
    : spawn(process.execPath, ["dist/server/server/index.js"], { env, stdio: ["ignore", "pipe", "pipe"] });
  let output = "";
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(output)), 20_000);
    const data = (chunk: Buffer) => {
      output += chunk.toString();
      if (output.includes(`Local: ${base}/`)) { clearTimeout(timer); resolve(); }
    };
    server?.stdout?.on("data", data);
    server?.stderr?.on("data", data);
    server?.once("exit", (code) => reject(new Error(`Server exited ${code}:\n${output}`)));
  });
});

test.afterAll(async () => {
  if (!server || server.exitCode !== null) return;
  const exited = new Promise((resolve) => server?.once("exit", resolve));
  server.kill("SIGTERM");
  await exited;
});

test("delegation roles add, edit, save, reload, remove and undo by accessible name", async ({ page }) => {
  const workspaceResponse = await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } });
  expect(workspaceResponse.ok()).toBe(true);
  const workspaceId = ((await workspaceResponse.json()) as { id: string }).id;
  const chatResponse = await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } });
  const chatId = ((await chatResponse.json()) as { chatId: string }).chatId;
  await page.goto(`${base}/#chat=${chatId}`);
  await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("tab", { name: "Agents", exact: true }).click();
  const card = settings.locator('[data-settings-row="delegation-roles"]');
  await expect(card.getByText("No roles yet.", { exact: true })).toBeVisible();
  const neighbour = settings.locator('[data-settings-row="instances"]');
  await expect(card.locator(".form-label")).toHaveCSS("font-size", await neighbour.locator(".form-label").evaluate((el) => getComputedStyle(el).fontSize));
  await expect(card.locator(".form-desc")).toHaveCSS("font-size", await neighbour.locator(".form-desc").evaluate((el) => getComputedStyle(el).fontSize));

  await card.getByRole("button", { name: "Add a delegation role", exact: true }).click();
  await expect(card.getByRole("button", { name: "New role role settings", exact: true })).toHaveAttribute("aria-expanded", "true");
  await card.getByRole("textbox", { name: "Role 1 name", exact: true }).fill("explorer");
  await card.getByRole("textbox", { name: "Role 1 description", exact: true }).fill("Find concrete evidence and cite file:line.");
  await card.getByRole("textbox", { name: "Role 1 instructions", exact: true }).fill("Read only; report unknowns.");
  await card.getByRole("button", { name: "Role 1 harness", exact: true }).click();
  await page.getByRole("listbox", { name: "Role 1 harness", exact: true }).getByRole("option", { name: /^Fake/ }).first().click();
  await card.getByRole("button", { name: "Choose role model", exact: true }).click();
  await page.getByRole("dialog", { name: "Choose a model" }).getByRole("option", { name: /GPT-5\.5 Mini/ }).click();
  await expect(card.getByText("fake/acme/gpt-5.5-mini", { exact: true })).toBeVisible();
  await expect(card.getByText("fake/acme/gpt-5.5-mini", { exact: true })).toBeVisible();
  // A flex basis is not a 256px tall field in this column: keep the model custom row at its single-line height.
  await expect(card.locator(".delegation-model-custom")).toHaveCSS("height", "34px");
  await expect(card.getByRole("switch", { name: "Role 1 read-only", exact: true })).toBeChecked();
  await card.getByRole("button", { name: "Remove fake/acme/gpt-5.5-mini from role 1", exact: true }).click();
  await card.getByRole("textbox", { name: "Custom role model pattern", exact: true }).fill("fake/acme/gpt-5.5-mini");
  await card.getByRole("textbox", { name: "Custom role model pattern", exact: true }).press("Enter");
  await card.getByRole("textbox", { name: "Role 1 thinking level", exact: true }).fill("low");
  await expect(settings.getByRole("button", { name: "Save", exact: true })).toBeEnabled();
  await settings.getByRole("button", { name: "Save", exact: true }).click();
  await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
  const config = parseYaml(readFileSync(configFile, "utf8")) as { orchestration?: { roles?: Array<Record<string, unknown>> } };
  expect(config.orchestration?.roles).toEqual([{ id: "explorer", route: "Find concrete evidence and cite file:line.", prompt: "Read only; report unknowns.", access: "read-only", isolation: "none", harness: "fake", model: "acme/gpt-5.5-mini", thinkingLevel: "low" }]);

  await settings.getByRole("button", { name: "Close", exact: true }).click();
  await page.reload();
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const reopened = page.getByRole("dialog", { name: "Settings" });
  await reopened.getByRole("tab", { name: "Agents", exact: true }).click();
  const savedCard = reopened.locator('[data-settings-row="delegation-roles"]');
  await savedCard.getByRole("button", { name: "explorer role settings", exact: true }).click();
  await expect(savedCard.getByRole("textbox", { name: "Role 1 description", exact: true })).toHaveValue("Find concrete evidence and cite file:line.");
  await expect(savedCard.getByText("fake/acme/gpt-5.5-mini", { exact: true })).toBeVisible();
  await expect(savedCard.getByRole("switch", { name: "Role 1 read-only", exact: true })).toBeChecked();

  await savedCard.getByRole("button", { name: "Remove explorer", exact: true }).click();
  await expect(savedCard.getByRole("button", { name: "New role role settings", exact: true })).toHaveCount(0);
  await savedCard.getByRole("button", { name: "Undo", exact: true }).click();
  await expect(savedCard.getByRole("textbox", { name: "Role 1 description", exact: true })).toHaveValue("Find concrete evidence and cite file:line.");
  await expect(savedCard.getByText("fake/acme/gpt-5.5-mini", { exact: true })).toBeVisible();

  // An ordinary disclosure opens its editor without motion under reduced motion and leaves no overflowing controls.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await savedCard.getByRole("button", { name: "explorer role settings", exact: true }).click();
  await expect(savedCard.getByRole("textbox", { name: "Role 1 name", exact: true })).toBeHidden();
  await savedCard.getByRole("button", { name: "explorer role settings", exact: true }).click();
  await expect(savedCard.getByRole("textbox", { name: "Role 1 name", exact: true })).toBeVisible();
  const geometry = await card.evaluate((el) => ({ outer: el.getBoundingClientRect().right, inner: Math.max(...Array.from(el.querySelectorAll("input, textarea, button"), (control) => control.getBoundingClientRect().right)) }));
  expect(geometry.inner).toBeLessThanOrEqual(geometry.outer + 1);
});

test("starter roles fill only the free names and keep the fixer in its own worktree", async ({ page }) => {
  // Runs after the test above (one worker, file order), so explorer is already saved and must not be doubled.
  await page.goto(base);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("tab", { name: "Agents", exact: true }).click();
  const card = settings.locator('[data-settings-row="delegation-roles"]');
  await card.getByRole("button", { name: "Add starter roles", exact: true }).click();
  await expect(card.getByRole("button", { name: "Starter roles added", exact: true })).toBeDisabled();
  for (const name of ["explorer", "oracle", "designer", "fixer"]) await expect(card.getByRole("button", { name: `${name} role settings`, exact: true })).toHaveCount(1);
  await settings.getByRole("button", { name: "Save", exact: true }).click();
  await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
  const roles = (parseYaml(readFileSync(configFile, "utf8")) as { orchestration: { roles: Array<Record<string, unknown>> } }).orchestration.roles;
  expect(roles.map((role) => role.id)).toEqual(["explorer", "oracle", "designer", "fixer"]);
  expect(roles.find((role) => role.id === "fixer")).toMatchObject({ access: "write", isolation: "worktree" });
  expect(roles.find((role) => role.id === "oracle")).toMatchObject({ access: "read-only", isolation: "none" });
  expect(roles.find((role) => role.id === "oracle")).not.toHaveProperty("harness");
});
