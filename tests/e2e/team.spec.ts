// Team, the sidebar's third view, which only the Awui scope draws: bots with their threads from every
// harness, then rooms. A server of its own (port offset 10) because the test seeds a bot and starts a chat
// on it, which the shared suite's other specs must not see.
import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { chooseHarness, showSidebar } from "./helpers.js";

const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 10;

let ctx: { server: ChildProcess; base: string; project: string } | null = null;

test.beforeAll(async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-team-"));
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
  ctx = { server, base: `http://127.0.0.1:${PORT}`, project: path.join(root, "proj") };
});

test.afterAll(async () => {
  if (!ctx || ctx.server.exitCode !== null) return;
  const exited = new Promise((r) => ctx?.server.once("exit", r));
  ctx.server.kill("SIGTERM");
  await exited;
});

/** The harness menu, scoped to whichever element the drawer takes at this width (a dialog on a phone). */
async function chooseScope(page: Page, harness: string): Promise<void> {
  await page.locator(".sidebar").getByRole("button", { name: /^Harness: / }).click();
  await page.getByRole("listbox", { name: "Harness" }).getByRole("option", { name: harness, exact: true }).click();
}

/** The sidebar's view menu, as this layout shows it above 374px. */
async function pickView(page: Page, view: string): Promise<void> {
  await page.getByRole("button", { name: /^Sidebar view: / }).click();
  await page.getByRole("menuitemradio", { name: view, exact: true }).click();
}

/** A bot on the fake harness, and one chat it started with a short prompt, so the session carries its tag. */
async function seedBotThread(page: Page, name: string, prompt: string): Promise<void> {
  const { base, project } = ctx as NonNullable<typeof ctx>;
  const ws = (await (await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } })).json()) as { id: string };
  const bot = (await (
    await page.request.post(`${base}/api/bots`, { data: { name, harnessId: "fake", role: "lead", permissionMode: "default" } })
  ).json()) as { id: string };
  const chat = (await (await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId: ws.id, botId: bot.id } })).json()) as { chatId: string };
  await page.request.post(`${base}/api/chats/${chat.chatId}/messages`, { data: { text: prompt } });
  // The server tags the session once the harness names it, which is after the first prompt.
  await expect
    .poll(
      async () => {
        const list = (await (await page.request.get(`${base}/api/sessions?path=${encodeURIComponent(project)}`)).json()) as { sessions: Array<{ bot?: string }> };
        return list.sessions.some((s) => s.bot === bot.id);
      },
      { timeout: 20_000 },
    )
    .toBe(true);
}

test("the view menu offers Team only in the Awui scope", async ({ page }) => {
  const { base } = ctx as NonNullable<typeof ctx>;
  await page.goto(`${base}/`);
  await showSidebar(page);
  await chooseHarness(page, "Fake");
  await page.getByRole("button", { name: /^Sidebar view: / }).click();
  await expect(page.getByRole("menuitemradio")).toHaveCount(2);
  await expect(page.getByRole("menuitemradio", { name: "Team", exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await chooseHarness(page, "Awui");
  await expect(page.getByRole("button", { name: "Sidebar view: Recent" })).toBeVisible();
  await page.getByRole("button", { name: "Sidebar view: Recent" }).click();
  await expect(page.getByRole("menuitemradio", { name: "Team", exact: true })).toBeVisible();
});

test("a fresh server's Team names what a bot is and offers the way to make one", async ({ page }) => {
  const { base } = ctx as NonNullable<typeof ctx>;
  await page.goto(`${base}/`);
  await showSidebar(page);
  await chooseHarness(page, "Awui");
  await pickView(page, "Team");
  await expect(page.getByRole("button", { name: "Sidebar view: Team" })).toBeVisible();
  const empty = page.getByTestId("team-empty");
  await expect(empty).toContainText("Bots are named agents on any of your harnesses. Bots on the Awui harness only read; bots on coding harnesses can edit.");
  await expect(empty.getByRole("button", { name: "Set up a starter team" })).toBeDisabled();
  await expect(empty.getByRole("button", { name: "New bot" })).toBeEnabled();
  // Nothing was seeded yet, so the group has no cards beyond the empty state.
  await expect(page.getByTestId("team-bot")).toHaveCount(0);
});

test("a bot's thread opens on its own harness, and returning to Awui shows Team again", async ({ page }) => {
  const { base } = ctx as NonNullable<typeof ctx>;
  const prompt = "hello from a bot thread";
  await seedBotThread(page, "Threader", prompt);
  await page.goto(`${base}/`);
  await showSidebar(page);
  await chooseHarness(page, "Awui");
  await pickView(page, "Team");
  const card = page.getByTestId("team-bot").filter({ hasText: "Threader" });
  await expect(card).toBeVisible();
  // The card states what the harness itself reports, never the role as a capability.
  await expect(card).toContainText("lead");
  await expect(card).toContainText("Can edit · default");
  await expect(card).toContainText("cost unavailable");
  const thread = card.getByRole("list", { name: "Threader's threads" }).getByRole("button");
  await expect(thread).toHaveCount(1);
  await expect(thread).toBeVisible();
  await thread.click();
  // The thread's harness becomes the scope, and its chat is the one shown.
  await expect(page.getByRole("button", { name: "Harness: Fake" })).toBeVisible();
  await expect(page.getByTestId("user-prompt")).toContainText(prompt);
  // The saved view was Team, not this scope's Recent: coming back to Awui draws Team again.
  await chooseHarness(page, "Awui");
  await expect(page.getByRole("button", { name: "Sidebar view: Team" })).toBeVisible();
  await expect(page.getByTestId("team-bot").filter({ hasText: "Threader" })).toBeVisible();
});

test("Team is usable on a phone's drawer at 390px", async ({ page }) => {
  const { base } = ctx as NonNullable<typeof ctx>;
  await page.setViewportSize({ width: 390, height: 844 });
  await seedBotThread(page, "Pocket", "a thread from a phone");
  await page.goto(`${base}/`);
  await showSidebar(page);
  await chooseScope(page, "Awui");
  await pickView(page, "Team");
  const card = page.getByTestId("team-bot").filter({ hasText: "Pocket" });
  await expect(card).toBeVisible();
  await expect(card.getByRole("list", { name: "Pocket's threads" }).getByRole("button")).toBeVisible();
  // The drawer holds the card in its own width: no sideways overflow of the page.
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  expect(overflow).toBeLessThanOrEqual(1);
});
