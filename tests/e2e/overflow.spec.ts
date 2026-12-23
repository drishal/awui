// Hostile harness metadata is measured in the real browser, not read off stylesheet strings.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, test, type Page, type TestInfo } from "@playwright/test";

function textOutside(root: HTMLElement): string[] {
  const box = root.getBoundingClientRect();
  return [...root.querySelectorAll<HTMLElement>("span,strong,code")].filter((el) => {
    const r = el.getBoundingClientRect();
    return r.width > 0 && (r.left < box.left - 1 || r.right > box.right + 1);
  }).map((el) => `${el.className}: ${el.textContent}`);
}

/** The same state the bounds checks ran on, attached when visual evidence is requested. */
async function picture(page: Page, testInfo: TestInfo, name: string): Promise<void> {
  const screenshots = process.env.AWUI_SCREENSHOTS;
  if (screenshots === undefined) return;
  mkdirSync(screenshots, { recursive: true });
  const image = `${screenshots}/${name}.png`;
  await page.screenshot({ path: image });
  await testInfo.attach(name, { path: image, contentType: "image/png" });
}

test.beforeEach(async ({ page }) => {
  test.skip(process.env.AWUI_OVERFLOW_FIXTURE !== "1", "use the long-string fixture server");
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto("/");
  await page.locator("button.harness-chip").click();
  await page.keyboard.press("Escape");
  await page.locator(".folder-chip").click();
  await page.getByRole("menuitem", { name: "Choose another folder…" }).click();
  await page.getByLabel("Or type a path").fill(`${process.env.AWUI_E2E_ROOT}/alpha`);
  await page.getByRole("button", { name: "Open", exact: true }).click();
  await expect(page.locator(".folder-chip")).toHaveAttribute("aria-label", "Folder: alpha");
  await page.getByRole("textbox", { name: "Message" }).fill("hello slow");
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeEnabled();
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
  await page.setViewportSize({ width: 820, height: 800 });
});

test("the model picker bounds a long id, reasoning label and provider heading", async ({ page }, testInfo) => {
  await page.locator(".model-trigger").click();
  await page.getByRole("combobox", { name: "Search models" }).fill("very-long-reasoning");
  const row = page.locator(".model-option").filter({ hasText: "very-long-reasoning" });
  await expect(row).toBeVisible();
  expect(await row.evaluate(textOutside)).toEqual([]);
  // The id is said once, under the list, for the row under the highlight; a long one is cut there.
  await row.hover();
  const foot = page.locator(".model-foot");
  await expect(foot).toContainText("very-long-reasoning");
  expect(await foot.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  const heading = page.locator(".model-group-head").first();
  expect(await heading.evaluate(textOutside)).toEqual([]);
  expect((await row.locator(".model-name").boundingBox())?.width).toBeGreaterThan(100);
  expect((await row.locator(".model-tag").boundingBox())?.width).toBeGreaterThan(20);
  await picture(page, testInfo, "model");
});

test("permission descriptions and the current choice stay inside the 300px card", async ({ page }, testInfo) => {
  await page.getByTestId("permission-picker").click();
  const menu = page.getByRole("listbox", { name: "Permission mode" });
  expect((await menu.boundingBox())?.width).toBe(300);
  expect(await menu.evaluate(textOutside)).toEqual([]);
  await picture(page, testInfo, "permission");
  await menu.getByRole("option", { name: "Long descriptive choice label supplied by a harness with deliberately lengthy words" }).click();
  await expect(page.getByTestId("permission-picker")).toHaveAttribute("data-mode", "long");
});

test("the race panel bounds its long model and branch metadata", async ({ page }, testInfo) => {
  const project = path.join(process.env.AWUI_E2E_ROOT as string, `overflow-race-${test.info().workerIndex}`);
  mkdirSync(path.join(project, "src"), { recursive: true });
  const git = (...args: string[]) => execFileSync("git", args, { cwd: project, stdio: "ignore" });
  git("init", "-q", "-b", "main");
  git("config", "user.name", "Overflow");
  git("config", "user.email", "overflow@example.com");
  writeFileSync(path.join(project, "src", "app.ts"), "const a = 1;\nconst b = 1;\n");
  git("add", "-A");
  git("commit", "-qm", "first");
  const workspace = await (await page.request.post("/api/workspaces/open", { data: { path: project } })).json() as { id: string };
  const model = "local/very-long-reasoning-model-with-cutting-edge-capabilities-and-safety-guardrails";
  const started = await page.request.post("/api/compare", { data: { workspaceId: workspace.id, name: "overflow", base: "HEAD", prompt: "edit", choices: [{ harnessId: "fake-overflow", model }, { harnessId: "fake-overflow-b", model }] } });
  expect(started.ok()).toBe(true);
  const race = await started.json() as { raceId: string | null };
  expect(race.raceId).not.toBeNull();
  await page.goto("/");
  await page.getByRole("button", { name: "Expand sidebar" }).or(page.getByRole("button", { name: "Open menu" })).first().click().catch(() => undefined);
  await page.getByRole("button", { name: "New chat", exact: true }).first().click();
  const dialog = page.getByRole("dialog", { name: "Choose a project folder" });
  await dialog.getByLabel("Or type a path").fill(project);
  await dialog.getByRole("button", { name: "Open", exact: true }).click();
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("Races: compare");
  await page.keyboard.press("Enter");
  const panel = page.getByRole("dialog", { name: "Races" });
  await panel.locator(".race-row").first().click();
  const member = panel.locator(".race-member").first();
  await expect(member).toBeVisible();
  expect(await member.evaluate(textOutside)).toEqual([]);
  await picture(page, testInfo, "race");
  expect(await member.locator(".race-model").evaluate(e => getComputedStyle(e).textOverflow)).toBe("ellipsis");
});

test("extreme job ids and counters cannot widen their cards", async ({ page }, testInfo) => {
  await page.getByRole("textbox", { name: "Message" }).fill("joboverflow slow");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  const cards = page.getByTestId("job-card");
  await expect(cards.first()).toBeVisible();
  const row = page.locator('[data-tool="wait"]');
  await row.locator(".tool-head").click();
  for (let i = 0; i < await cards.count(); i++) expect(await cards.nth(i).evaluate(textOutside)).toEqual([]);
  await picture(page, testInfo, "job");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});
