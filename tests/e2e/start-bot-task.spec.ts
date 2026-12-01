// Start a task with a bot: the Team card's action, and the palette's chooser, open a new chat on the bot's own
// harness, tagged with the bot, with its model shown and the composer focused. A handoff of a bot's thread keeps
// the same tag. A server of its own (port offset 12) because the test seeds bots and starts chats on them, which
// the shared suite's other specs must not see.
import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { chooseHarness, showSidebar } from "./helpers.js";

const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 12;

let ctx: { server: ChildProcess; base: string; project: string } | null = null;

test.beforeAll(async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-start-bot-task-"));
  const root = path.join(dir, "workspaces");
  mkdirSync(path.join(root, "proj"), { recursive: true });
  // The Awui scope's chats belong to the home workspace and a workspace is only openable inside a root: home
  // lives under the root here, not in the developer's own folder.
  mkdirSync(path.join(root, "home"), { recursive: true });
  const configDir = path.join(dir, "awui");
  mkdirSync(configDir, { recursive: true });
  const env: NodeJS.ProcessEnv = { ...process.env, AWUI_CONFIG_DIR: configDir, AWUI_HARNESSES: "awui,fake,fake-b", AWUI_FAKE_AWUI: "1", HOME: path.join(root, "home"), WORKSPACE_ROOTS: root };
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

/** A bot profile on `harnessId`, with a model the composer's chip then shows. */
async function seedBot(page: Page, name: string, harnessId: string, model: string): Promise<{ id: string }> {
  const { base } = ctx as NonNullable<typeof ctx>;
  const bot = (await (await page.request.post(`${base}/api/bots`, { data: { name, harnessId, model } })).json()) as { id: string };
  return bot;
}

/** Team, drawn in the Awui scope, with that bot's card in it. */
async function openTeamOn(page: Page, botId: string): Promise<void> {
  await showSidebar(page);
  await chooseHarness(page, "Awui");
  // Team is one of the sidebar's two views and the choice is remembered per device: pick it when another shows.
  await expect(page.getByRole("button", { name: /^Sidebar view: / })).toBeVisible();
  if ((await page.getByRole("button", { name: "Sidebar view: Team", exact: true }).count()) === 0) {
    await page.getByRole("button", { name: /^Sidebar view: / }).click();
    await page.getByRole("menuitemradio", { name: "Team", exact: true }).click();
  }
  await expect(page.locator(`.sidebar [data-bot-id="${botId}"]`)).toBeVisible();
}

/** A device that has this project open already: the default a bot's task starts in without a folder picker. */
async function openProjectFirst(page: Page, project: string): Promise<void> {
  await page.addInitScript((path) => window.localStorage.setItem("awui.recentWorkspaces", JSON.stringify([path])), project);
}

/** The session a chat is showing is tagged with `botId`, as the sidebar reads it. */
async function expectChatTagged(page: Page, botId: string): Promise<void> {
  const { base, project } = ctx as NonNullable<typeof ctx>;
  await expect
    .poll(
      async () => {
        const list = (await (await page.request.get(`${base}/api/sessions?path=${encodeURIComponent(project)}`)).json()) as { sessions: Array<{ bot?: string }> };
        return list.sessions.some((s) => s.bot === botId);
      },
      { timeout: 20_000 },
    )
    .toBe(true);
}

test("a coding bot's Start a task opens its own harness, tagged, with its model and the composer", async ({ page }) => {
  const { base, project } = ctx as NonNullable<typeof ctx>;
  const bot = await seedBot(page, "Atlas", "fake", "fake/slow");
  // The project this device already has open is the one a task starts in: no folder picker over the new chat.
  await openProjectFirst(page, project);
  await page.goto(`${base}/`);
  await openTeamOn(page, bot.id);

  await page.locator(`.sidebar [data-bot-id="${bot.id}"]`).getByRole("button", { name: "Start a task with Atlas" }).click();
  // The bot's own harness becomes the scope, and a chat is on screen with its composer ready.
  await expect(page.getByRole("button", { name: "Harness: Fake" })).toBeVisible();
  await expect(page.locator(".composer-card")).toBeVisible();
  await expect(page.getByRole("dialog", { name: "Choose a project folder" })).toHaveCount(0);
  // The header's mark is the way back to Team, under the same name the row wears.
  await expect(page.locator(".chat-header").getByRole("button", { name: "Bot: Atlas" })).toBeVisible();
  // The bot's own model is the chat's, as the composer states it.
  await expect(page.getByRole("button", { name: "Model: Fake Slow" })).toBeVisible();
  // The first prompt goes straight in: the composer holds the keyboard.
  await expect(page.locator(".composer-card .composer-input")).toBeFocused();
  await expectChatTagged(page, bot.id);
});

test("an Awui bot's Start a task opens an Awui chat without a project picker", async ({ page }) => {
  const { base } = ctx as NonNullable<typeof ctx>;
  const bot = await seedBot(page, "Guide", "awui", "fake/echo");
  await page.goto(`${base}/`);
  await openTeamOn(page, bot.id);

  await page.locator(`.sidebar [data-bot-id="${bot.id}"]`).getByRole("button", { name: "Start a task with Guide" }).click();
  await expect(page.getByRole("dialog", { name: "Choose a project folder" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Harness: Awui" })).toBeVisible();
  await expect(page.locator(".chat-header").getByRole("button", { name: "Bot: Guide" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Model: Fake Echo" })).toBeVisible();
  await expect(page.locator(".composer-card .composer-input")).toBeFocused();
});

test("the palette's New task with a bot asks which bot, then starts it", async ({ page }) => {
  const { base, project } = ctx as NonNullable<typeof ctx>;
  const bot = await seedBot(page, "Scout", "fake", "fake/echo");
  await openProjectFirst(page, project);
  await page.goto(`${base}/`);
  await showSidebar(page);
  await chooseHarness(page, "Awui");

  await page.keyboard.press("Control+k");
  await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("new task with a bot");
  await page.keyboard.press("Enter");
  // The chooser names each profile; picking one is the card's own action.
  const chooser = page.getByRole("dialog", { name: "New task with a bot" });
  await expect(chooser).toBeVisible();
  await chooser.getByRole("menuitem", { name: "Scout" }).click();
  await expect(page.getByRole("button", { name: "Harness: Fake" })).toBeVisible();
  await expect(page.locator(".chat-header").getByRole("button", { name: "Bot: Scout" })).toBeVisible();
  await expect(page.locator(".composer-card .composer-input")).toBeFocused();
});

test("a handed-off bot thread is listed under the same bot in Team, on the target's harness", async ({ page }) => {
  const { base, project } = ctx as NonNullable<typeof ctx>;
  const bot = await seedBot(page, "Relay", "fake", "fake/echo");
  const ws = (await (await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } })).json()) as { id: string };
  const chat = (await (await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId: ws.id, botId: bot.id } })).json()) as { chatId: string };
  await page.request.post(`${base}/api/chats/${chat.chatId}/messages`, { data: { text: "a thread to hand off" } });
  const moved = (await (await page.request.post(`${base}/api/chats/${chat.chatId}/handoff`, { data: { harness: "fake-b", how: "copy" } })).json()) as { chatId: string };

  await page.goto(`${base}/#chat=${encodeURIComponent(moved.chatId)}`);
  // The target runs on the other harness and still wears the bot's mark.
  await expect(page.locator(".chat-header .badge-harness")).toHaveText("Fake B");
  await expect(page.locator(".chat-header").getByRole("button", { name: "Bot: Relay" })).toBeVisible();
  // Team lists it under that bot, with the harness the copy runs on (the thread it was copied from is there too).
  await openTeamOn(page, bot.id);
  const card = page.locator(`.sidebar [data-bot-id="${bot.id}"]`);
  const threads = card.getByRole("list", { name: "Relay's threads" });
  await expect(threads.getByRole("button")).toHaveCount(2);
  await expect(threads).toContainText("Fake B");
});
