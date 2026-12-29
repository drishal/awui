import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { parse as parseYaml } from "yaml";

// One isolated server: Settings → Agents lists and edits agents (Team bots) through /api/bots, and a config.yml role is
// folded in as an agent once at start.
const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 12;
const dir = mkdtempSync(path.join(tmpdir(), "awui-roles-settings-"));
const configFile = path.join(dir, "awui", "config.yml");
const project = path.join(dir, "workspaces", "proj");
mkdirSync(project, { recursive: true });
mkdirSync(path.dirname(configFile), { recursive: true });
writeFileSync(configFile, "orchestration:\n  roles:\n    - id: scout\n      route: Look around the repo first.\n      access: read-only\n");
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

type Agent = { name: string; harnessId: string; route?: string; access?: string; isolation?: string; followCaller?: boolean; projects?: string[]; instructions: string };
const agents = async (page: import("@playwright/test").Page) => (await (await page.request.get(`${base}/api/bots`)).json()) as Agent[];

test("Settings → Agents lists a folded-in role and creates and edits an agent's delegation", async ({ page }) => {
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
  const card = settings.locator('[data-settings-row="agents"]');
  const neighbour = settings.locator('[data-settings-row="instances"]');
  await expect(card.locator(".form-label").first()).toHaveCSS("font-size", await neighbour.locator(".form-label").evaluate((el) => getComputedStyle(el).fontSize));
  await expect(card.locator(".form-desc").first()).toHaveCSS("font-size", await neighbour.locator(".form-desc").evaluate((el) => getComputedStyle(el).fontSize));
  // config.yml's role is an agent now, on the caller's harness, and config.yml was not rewritten.
  const agentList = card.getByRole("list", { name: "Agents" });
  await expect(agentList.getByText("Scout", { exact: true })).toBeVisible();
  await expect(agentList.getByText("Look around the repo first. · read-only · caller's harness", { exact: true })).toBeVisible();
  expect(readFileSync(configFile, "utf8")).toContain("id: scout");

  await card.getByRole("button", { name: "New agent", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "New bot" });
  await editor.getByRole("textbox", { name: "Bot name" }).fill("Reviewer");
  const delegation = editor.getByRole("group", { name: "Delegation" });
  await delegation.getByRole("textbox", { name: "When to use" }).fill("A diff needs a hostile second look.");
  await expect(delegation.getByRole("switch", { name: "May change files" })).not.toBeChecked();
  await delegation.getByRole("switch", { name: "Own worktree" }).click();
  // Ticking a project offers it only there; the server stores the project's id.
  await delegation.getByRole("group", { name: "Offered in" }).getByRole("checkbox", { name: "proj" }).check();
  await editor.getByRole("button", { name: "Create bot" }).click();
  await expect(editor).toBeHidden();
  await expect(agentList.getByText("A diff needs a hostile second look. · read-only · own worktree · only in proj", { exact: true })).toBeVisible();
  expect((await agents(page)).find((agent) => agent.name === "Reviewer")?.projects).toEqual([workspaceId]);
  expect((await agents(page)).find((a) => a.name === "Reviewer")).toMatchObject({ route: "A diff needs a hostile second look.", access: "read-only", isolation: "worktree", followCaller: false });

  await card.getByRole("button", { name: "Edit Reviewer", exact: true }).click();
  const edit = page.getByRole("dialog", { name: "Edit Reviewer" });
  await expect(edit.getByRole("textbox", { name: "When to use" })).toHaveValue("A diff needs a hostile second look.");
  await edit.getByRole("switch", { name: "May change files" }).click();
  // Unticking the last project offers it everywhere again.
  await edit.getByRole("checkbox", { name: "proj" }).uncheck();
  await edit.getByRole("button", { name: "Save bot" }).click();
  await expect(edit).toBeHidden();
  expect((await agents(page)).find((a) => a.name === "Reviewer")).toMatchObject({ access: "write", isolation: "worktree" });
  expect((await agents(page)).find((a) => a.name === "Reviewer")?.projects ?? []).toEqual([]);
  // The version that save replaced is offered back, and restoring it is itself a new version.
  await card.getByRole("button", { name: "Edit Reviewer", exact: true }).click();
  const versions = edit.getByRole("list", { name: "Earlier versions" });
  await expect(versions.getByText(/^Version 1 · .* · may change files, offered in$/)).toBeVisible();
  await versions.getByRole("button", { name: "Restore version 1" }).click();
  await expect(edit).toBeHidden();
  expect((await agents(page)).find((a) => a.name === "Reviewer")).toMatchObject({ access: "read-only", projects: [workspaceId] });
  // The Settings dialog stays open under the editor it opened.
  await expect(settings).toBeVisible();
  const geometry = await card.evaluate((el) => ({ outer: el.getBoundingClientRect().right, inner: Math.max(...Array.from(el.querySelectorAll("button"), (control) => control.getBoundingClientRect().right)) }));
  expect(geometry.inner).toBeLessThanOrEqual(geometry.outer + 1);
});

test("Add starters creates only the missing specialists and keeps the fixer in its own worktree", async ({ page }) => {
  expect((await page.request.post(`${base}/api/bots`, { data: { name: "Oracle", harnessId: "fake-b", instructions: "Mine." } })).ok()).toBe(true);
  await page.goto(base);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("tab", { name: "Agents", exact: true }).click();
  const card = settings.locator('[data-settings-row="agents"]');
  await card.getByRole("button", { name: "Add starters", exact: true }).click();
  await expect(card.getByRole("button", { name: "Add starters", exact: true })).toBeDisabled();
  for (const name of ["Explorer", "Oracle", "Designer", "Fixer"]) await expect(card.getByRole("button", { name: `Edit ${name}`, exact: true })).toHaveCount(1);
  const list = await agents(page);
  expect(list.find((a) => a.name === "Fixer")).toMatchObject({ access: "write", isolation: "worktree", followCaller: true });
  // The person's own Oracle was kept, not overwritten by the starter.
  expect(list.find((a) => a.name === "Oracle")).toMatchObject({ harnessId: "fake-b", instructions: "Mine." });
});

test("a lineup shows what it changes before it switches, and a deleted recipe comes back with Undo", async ({ page }) => {
  // Recipes and lineups are the native server's; the web shows neither list on one without them.
  test.skip(!process.env.AWUI_E2E_SERVER, "needs the Rust server (AWUI_E2E_SERVER)");
  const made = await page.request.post(`${base}/api/bots`, { data: { name: "Tracer", harnessId: "fake", instructions: "", thinkingLevel: "low" } });
  const { id } = (await made.json()) as { id: string };
  const recipe = { id: "trace-and-fix", title: "Trace and fix", maxParallel: 1, tasks: [{ id: "trace", prompt: "Trace {{bug}}", dependsOn: [] }, { id: "fix", prompt: "Fix {{bug}}", dependsOn: ["trace"] }] };
  expect((await page.request.put(`${base}/api/recipes/trace-and-fix`, { data: recipe })).ok()).toBe(true);
  await page.goto(base);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("tab", { name: "Agents", exact: true }).click();
  const card = settings.locator('[data-settings-row="agents"]');
  await card.getByRole("textbox", { name: "Lineup name" }).fill("Everyday");
  await card.getByRole("button", { name: "Save as a lineup" }).click();
  const lineups = card.getByRole("list", { name: "Lineups" });
  await expect(lineups.getByText(/^In use · /)).toBeVisible();
  await expect(lineups.getByRole("button", { name: "Switch to Everyday" })).toBeDisabled();

  expect((await page.request.patch(`${base}/api/bots/${id}`, { data: { thinkingLevel: "high" } })).ok()).toBe(true);
  await page.reload();
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await settings.getByRole("tab", { name: "Agents", exact: true }).click();
  await lineups.getByRole("button", { name: "Switch to Everyday" }).click();
  const preview = lineups.getByRole("group", { name: "What Everyday changes" });
  await expect(preview.getByRole("listitem")).toHaveText(["Tracer default model · high → default model · low"]);
  const level = async () => ((await (await page.request.get(`${base}/api/bots`)).json()) as { id: string; thinkingLevel: string }[]).find((bot) => bot.id === id)?.thinkingLevel;
  expect(await level()).toBe("high");
  await preview.getByRole("button", { name: "Apply" }).click();
  await expect(lineups.getByText(/^In use · /)).toBeVisible();
  expect(await level()).toBe("low");
  // The same name again says it replaces.
  await card.getByRole("textbox", { name: "Lineup name" }).fill("everyday");
  await expect(card.getByRole("button", { name: "Replace lineup" })).toBeVisible();

  const recipes = card.getByRole("list", { name: "Recipes" });
  await expect(recipes.getByText("trace → fix · asks for bug", { exact: true })).toBeVisible();
  await recipes.getByRole("button", { name: "Delete Trace and fix" }).click();
  await expect(recipes).toBeHidden();
  await card.getByRole("button", { name: "Undo" }).click();
  await expect(recipes.getByText("Trace and fix", { exact: true })).toBeVisible();

  // On a phone the card still ends just under its last list, with no blank stretch in it.
  await page.setViewportSize({ width: 390, height: 844 });
  const slack = () => card.evaluate((el) => el.getBoundingClientRect().bottom - el.querySelector('[aria-label="Recipes"]')!.getBoundingClientRect().bottom);
  await expect.poll(slack).toBeLessThan(40);
});
