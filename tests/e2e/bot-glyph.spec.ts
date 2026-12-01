// A bot-tagged thread's mark, and the way back to Team it gives in every scope: the row's glyph, the chat
// header's, and the palette's Open Team. A server of its own (port offset 11) because the test seeds a bot
// and starts a chat on it, which the shared suite's other specs must not see.
import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { chooseHarness, showSidebar } from "./helpers.js";

const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 11;

let ctx: { server: ChildProcess; base: string; project: string } | null = null;

test.beforeAll(async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-bot-glyph-"));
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

/** A bot on the fake harness, and one chat it started with a short prompt, so the session carries its tag. */
async function seedBotThread(page: Page, name: string, prompt: string): Promise<{ botId: string; chatId: string }> {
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
  return { botId: bot.id, chatId: chat.chatId };
}

/** Team, drawn in the Awui scope, with that bot's card in it. */
async function expectTeamOn(page: Page, botId: string): Promise<void> {
  await expect(page.locator(".sidebar").getByRole("button", { name: "Harness: Awui" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Sidebar view: Team" })).toBeVisible();
  const card = page.locator(`.sidebar [data-bot-id="${botId}"]`);
  await expect(card).toBeVisible();
  await expect(card).toBeInViewport();
  await expect(card).toHaveClass(/is-focused/);
}

test("a bot thread's mark leads from a coding scope to that bot in Team", async ({ page }) => {
  const { base } = ctx as NonNullable<typeof ctx>;
  const prompt = "a thread from a bot";
  const { botId } = await seedBotThread(page, "Threader", prompt);
  await page.goto(`${base}/`);
  await showSidebar(page);
  // The bot's own harness is the scope: its thread is marked there, as in every scope.
  await chooseHarness(page, "Fake");
  // The mark sits in the row's leading column, beside the row's own button (a button cannot hold one):
  // the thread is still a chat, and the mark is the only thing that goes elsewhere.
  const row = page.locator(".sidebar .session-item:has(> .session-bot)");
  await expect(row).toHaveCount(1);
  const mark = row.getByRole("button", { name: "Bot: Threader" });
  await expect(mark).toBeVisible();
  // The mark leaves the list's one tab stop (as its ⋯ does), so the row menu carries the same trip for
  // the keyboard.
  await row.locator(".session").first().click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "Open Threader in Team" })).toBeVisible();
  await page.keyboard.press("Escape");
  await mark.click();
  await expectTeamOn(page, botId);
});

test("the chat header carries the same mark, and the palette reaches Team alone", async ({ page }) => {
  const { base } = ctx as NonNullable<typeof ctx>;
  const prompt = "a thread the header marks";
  const { botId, chatId } = await seedBotThread(page, "Header", prompt);
  await page.goto(`${base}/#chat=${encodeURIComponent(chatId)}`);
  await showSidebar(page);
  // The header says whose chat this is next to the harness's word.
  const mark = page.locator(".chat-header").getByRole("button", { name: "Bot: Header" });
  await expect(mark).toBeVisible();
  await mark.click();
  await expectTeamOn(page, botId);
  // Back in a coding scope, the palette's Open Team is the same landing, on Team itself.
  await chooseHarness(page, "Fake");
  await expect(page.getByRole("button", { name: /^Sidebar view: / })).toBeVisible();
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("open team");
  await page.keyboard.press("Enter");
  await expect(page.locator(".sidebar").getByRole("button", { name: "Harness: Awui" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Sidebar view: Team" })).toBeVisible();
  await expect(page.getByTestId("team-bot").filter({ hasText: "Header" })).toBeVisible();
});
