import { type ChildProcess, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test, type Locator, type Page } from "@playwright/test";

// `tool_style: zen`: one quiet line per call. A server of this file's own, so the setting can change without touching
// the shared server's config.yml (other specs read the default cards).
const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 16;

let ctx: { server: ChildProcess; base: string; project: string } | null = null;

test.beforeAll(async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-zen-"));
  const root = path.join(dir, "workspaces");
  mkdirSync(path.join(root, "proj"), { recursive: true });
  const configDir = path.join(dir, "awui");
  mkdirSync(configDir, { recursive: true });
  const env: NodeJS.ProcessEnv = { ...process.env, AWUI_CONFIG_DIR: configDir, AWUI_HARNESSES: "fake,fake-b", WORKSPACE_ROOTS: root };
  for (const key of ["HOST", "PORT", "AUTH_USERNAME", "AUTH_PASSWORD", "AUTH_CREDENTIALS_FILE", "ALLOWED_HOSTS"]) delete env[key];
  env.PORT = String(PORT);
  env.XDG_STATE_HOME = path.join(dir, "state");
  env.THEME_FILE = path.join(dir, "none.yaml");
  const server = process.env.AWUI_E2E_SERVER
    ? spawn(process.env.AWUI_E2E_SERVER, [], { env, stdio: ["ignore", "pipe", "pipe"] })
    : spawn(process.execPath, ["dist/server/server/index.js"], { env, stdio: ["ignore", "pipe", "pipe"] });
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

/** A finished `showcase` run in a chat of its own, drawn in `style`, with its fold open. */
async function showcaseIn(page: Page, style: "cards" | "lines" | "zen"): Promise<void> {
  const { base, project } = ctx as NonNullable<typeof ctx>;
  await page.request.put(`${base}/api/settings`, { data: { toolStyle: style === "cards" ? null : style } });
  const workspaceId = ((await (await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } })).json()) as { id: string }).id;
  const chatId = (JSON.parse(await (await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } })).text()) as { chatId: string }).chatId;
  await page.request.post(`${base}/api/chats/${chatId}/messages`, { data: { text: "showcase", mode: "normal" } });
  await page.goto(`${base}/#chat=${chatId}`);
  if (style === "cards") await expect(page.locator("html")).not.toHaveAttribute("data-tool-style", /./);
  else await expect(page.locator("html")).toHaveAttribute("data-tool-style", style);
  const toggle = page.getByTestId("process-toggle").last();
  await expect(toggle).toContainText(/Worked for/);
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator(".process-body .collapse.is-settled, .collapse.is-settled .process-body").first()).toBeVisible();
}

const opacityOf = (el: Locator) => el.evaluate((node) => Number(getComputedStyle(node).opacity));

// Shorter than the showcase run: a thread with room to spare stands on the prompt box and grows upward, so a row opened in
// one does move.
test.use({ viewport: { width: 1200, height: 800 } });

test("a zen line is slim, shows its chevron only under the pointer, and opens without moving its words", async ({ page }) => {
  await showcaseIn(page, "zen");
  const grep = page.getByRole("button", { name: /^Searched for/ });
  const row = page.locator('[data-tool="grep"]');
  const chevron = row.locator(".tool-chevron");
  const sentence = row.locator(".tool-sentence");

  // One slim line per call.
  const heights = await page.locator(".process-body > .tool-row > .tool-line > .tool-row-line > .tool-head").evaluateAll((heads) => heads.map((h) => h.getBoundingClientRect().height));
  expect(heights.length).toBe(8);
  for (const h of heights) expect(h).toBeLessThanOrEqual(24.5);

  // The chevron waits for the pointer, and shows under it.
  await page.mouse.move(0, 0);
  await expect.poll(() => opacityOf(chevron)).toBe(0);
  await grep.hover();
  await expect.poll(() => opacityOf(chevron)).toBeGreaterThan(0.5);
  // The keyboard finds it too.
  await page.mouse.move(0, 0);
  await expect.poll(() => opacityOf(chevron)).toBe(0);
  await grep.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(grep).toBeFocused();
  await expect.poll(() => opacityOf(chevron)).toBeGreaterThan(0.5);

  // Opening it shows its output under the sentence, which stays where it was; the chevron stays while it is open.
  const before = await sentence.boundingBox();
  await grep.click();
  await expect(grep).toHaveAttribute("aria-expanded", "true");
  const body = row.locator(".tool-body");
  await expect(body).toBeVisible();
  await expect(row.locator(".collapse.is-settled")).toHaveCount(1);
  const after = await sentence.boundingBox();
  expect(Math.abs((after?.x ?? 0) - (before?.x ?? -99))).toBeLessThanOrEqual(1);
  expect(Math.abs((after?.y ?? 0) - (before?.y ?? -99))).toBeLessThanOrEqual(1);
  expect(Math.abs((after?.width ?? 0) - (before?.width ?? -99))).toBeLessThanOrEqual(1);
  // The output hangs under the sentence, not under the glyph.
  const bodyBox = await body.boundingBox();
  expect(Math.abs((bodyBox?.x ?? 0) - (after?.x ?? -99))).toBeLessThanOrEqual(1);
  await page.mouse.move(0, 0);
  await expect.poll(() => opacityOf(chevron)).toBeGreaterThan(0.5);

  // Closing it folds the output away again.
  await grep.click();
  await expect(grep).toHaveAttribute("aria-expanded", "false");
  await expect(body).toBeHidden();
});

for (const style of ["cards", "lines"] as const) {
  test(`${style} keep every call's chevron in view`, async ({ page }) => {
    await showcaseIn(page, style);
    await page.mouse.move(0, 0);
    const chevrons = page.locator(".process-body > .tool-row .tool-chevron");
    await expect(chevrons).toHaveCount(8);
    for (const chevron of await chevrons.all()) expect(await opacityOf(chevron)).toBeGreaterThan(0.3);
  });
}
