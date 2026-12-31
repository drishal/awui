// G2 pages: pin a chat's rendered document, then read a routine's next version
// from Team, and finally open it through the narrow guest link.
import { expect, test } from "@playwright/test";
import { type ChildProcess, spawn } from "node:child_process";
import { mkdtempSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { chooseHarness, showSidebar } from "./helpers.js";

const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 12;
let ctx: { server: ChildProcess; base: string; project: string } | null = null;

test.beforeAll(async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-pages-"));
  const root = path.join(dir, "workspaces");
  const project = path.join(root, "proj");
  mkdirSync(project, { recursive: true });
  const configDir = path.join(dir, "awui");
  mkdirSync(configDir, { recursive: true });
  const env: NodeJS.ProcessEnv = { ...process.env, AWUI_CONFIG_DIR: configDir, AWUI_HARNESSES: "awui,fake,fake-b", AWUI_FAKE_AWUI: "1", WORKSPACE_ROOTS: root };
  for (const key of ["HOST", "PORT", "AUTH_USERNAME", "AUTH_PASSWORD", "AUTH_CREDENTIALS_FILE", "ALLOWED_HOSTS"]) delete env[key];
  env.PORT = String(PORT);
  env.XDG_STATE_HOME = path.join(dir, "state");
  env.THEME_FILE = path.join(dir, "none.yaml");
  const server = spawn(process.execPath, ["dist/server/server/index.js"], { env, stdio: ["ignore", "pipe", "pipe"] });
  let output = "";
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`server did not start:\n${output}`)), 20_000);
    const data = (chunk: Buffer) => {
      output += chunk.toString();
      if (output.includes(`Local: http://127.0.0.1:${PORT}/`)) {
        clearTimeout(timer);
        resolve();
      }
    };
    server.stdout?.on("data", data);
    server.stderr?.on("data", data);
    server.once("exit", (code) => reject(new Error(`server exited (${code}):\n${output}`)));
  });
  ctx = { server, base: `http://127.0.0.1:${PORT}`, project };
});

test.afterAll(async () => {
  if (!ctx || ctx.server.exitCode !== null) return;
  const closed = new Promise((resolve) => ctx?.server.once("exit", resolve));
  ctx.server.kill("SIGTERM");
  await closed;
});

async function jsonOf(response: { json(): Promise<unknown> }): Promise<any> {
  return response.json();
}

test("pin a rendered page, version it, and open only that page as a guest", async ({ page, browser }) => {
  const { base, project } = ctx as NonNullable<typeof ctx>;
  await page.goto(`${base}/`);
  await showSidebar(page);
  await chooseHarness(page, "Fake");
  const workspace = await jsonOf(await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } }));
  const bot = await jsonOf(await page.request.post(`${base}/api/bots`, { data: { name: "Page Atlas", harnessId: "fake" } }));
  const chat = await jsonOf(await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId: workspace.id, botId: bot.id } }));
  await page.request.post(`${base}/api/chats/${chat.chatId}/messages`, { data: { text: "render" } });
  let initialRenderId: string | undefined;
  for (let index = 0; index < 150; index++) {
    const snapshot = await jsonOf(await page.request.get(`${base}/api/chats/${chat.chatId}`));
    initialRenderId = snapshot.items.find((item: { kind: string; htmlRender?: { id: string } }) => item.kind === "tool" && item.htmlRender)?.htmlRender?.id;
    if (initialRenderId && snapshot.status === "idle") break;
    await page.waitForTimeout(20);
  }
  await page.reload();
  await page.goto(`${base}/#chat=${chat.chatId}`);
  await expect(page.locator('.html-render-frame')).toBeVisible();
  // The draft tab the test began on keeps the main pane, so a chat opened by its link lands beside it: make it the main one.
  const makeMain = page.getByRole("button", { name: "Make main" });
  if (await makeMain.isVisible()) await makeMain.click();
  await expect(page.locator('[data-pane="main"] .html-render-frame')).toBeVisible();
  // The page's URL carries the channel token only the served document reads, and a
  // height reported without it is ignored: the frame keeps the height it measured.
  const frame = page.locator('[data-pane="main"] .html-render-frame');
  await expect(frame).toHaveAttribute("src", /awui-channel=[0-9a-f]{32}/);
  const box = page.locator('[data-pane="main"] .html-render');
  // The served document's own height report can land just after the frame shows, so the
  // height is read only once two reads 200 ms apart agree.
  const settledHeight = async (): Promise<number | undefined> => {
    let last = (await box.boundingBox())?.height;
    for (let index = 0; index < 25; index++) {
      await page.waitForTimeout(200);
      const now = (await box.boundingBox())?.height;
      if (now !== undefined && now === last) return now;
      last = now;
    }
    return last;
  };
  const heightBefore = await settledHeight();
  const inner = await (await frame.elementHandle())?.contentFrame();
  // The page is given the whole height the agent asked for: the frame's border is outside it, not taken from it.
  expect(await inner?.evaluate(() => window.innerHeight)).toBe(160);
  await inner?.evaluate(() => window.parent.postMessage({ method: "awui-html-render/height", height: 900 }, "*"));
  await page.waitForTimeout(300);
  // The forged height is ignored: the frame keeps the height it settled at, never 900.
  const heightAfter = (await box.boundingBox())?.height;
  expect(heightAfter).toBe(heightBefore);
  expect(heightAfter).not.toBe(900);
  expect(initialRenderId).toMatch(/^[0-9a-f]{32}$/);
  // The system turning dark or light touches nothing on the page's root, yet the frame's colours follow it.
  const background = () => getComputedStyle(document.documentElement).getPropertyValue("--bg").trim();
  const seen = new Set<string>();
  for (const colorScheme of ["dark", "light"] as const) {
    await page.emulateMedia({ colorScheme });
    const own = await page.evaluate(background);
    seen.add(own);
    await expect.poll(() => inner?.evaluate(background)).toBe(own);
  }
  expect(seen.size).toBe(2);
  await page.getByRole("button", { name: "Pin page", exact: true }).click();
  await page.getByRole("menuitem", { name: "Pin to Page Atlas" }).click();
  await expect(page.getByRole("dialog", { name: "Fake report" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Next page version" })).toBeDisabled();
  await page.getByRole("dialog", { name: "Fake report" }).locator(".dialog-actions").getByRole("button", { name: "Close", exact: true }).click();

  const routine = await jsonOf(await page.request.put(`${base}/api/routines`, {
    data: { name: "Daily report", prompt: "render", harnessId: "fake", workspaceId: workspace.id, cadence: { kind: "daily", hour: 9, minute: 0 }, botId: bot.id },
  }));
  await page.request.post(`${base}/api/routines/${routine.id}/run`);
  for (let index = 0; index < 200; index++) {
    const pages = await jsonOf(await page.request.get(`${base}/api/team-pages/bot/${bot.id}`));
    if (pages.pages[0]?.versions.length === 2) break;
    await page.waitForTimeout(20);
  }
  await chooseHarness(page, "Awui");
  await page.getByRole("button", { name: /^Sidebar view: / }).click();
  await page.getByRole("menuitemradio", { name: "Team", exact: true }).click();
  await expect.poll(async () => {
    const listed = (await (await page.request.get(`${base}/api/team-pages/bot/${bot.id}`)).json()) as { pages: unknown[] };
    return listed.pages.length;
  }).toBe(1);
  await page.getByRole("button", { name: "Open pinned page Fake report", exact: true }).click();
  await expect(page.getByText("Version 2 of 2 (Routine)")).toBeVisible();
  await page.getByRole("button", { name: "Previous page version" }).click();
  await expect(page.getByText("Version 1 of 2 (Chat)")).toBeVisible();
  await page.getByRole("button", { name: "Share as guest link" }).click();
  const url = await page.getByLabel("Page guest URL").inputValue();
  const guest = await browser.newPage();
  await guest.goto(url);
  await expect(guest.getByRole("heading", { name: "Fake report", exact: true })).toBeVisible();
  await expect(guest.getByText("Read-only page", { exact: false })).toBeVisible();
  // Its frame fills the view and stays inside it, border included.
  await expect.poll(() => guest.locator(".page-version-frame").evaluate((el) => el.getBoundingClientRect().width - (el.parentElement as HTMLElement).clientWidth)).toBe(0);
  await expect(guest.locator(".page-version-frame iframe")).toHaveAttribute("src", /\/api\/page-guest\/document\/[0-9a-f]{32}/);
  await expect(guest.getByRole("button", { name: "Unpin page" })).toHaveCount(0);
  await expect(guest.getByRole("textbox")).toHaveCount(0);
  await guest.close();
});
