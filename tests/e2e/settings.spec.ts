import { type ChildProcess, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { expect, test, type Locator } from "@playwright/test";
import { parse as parseYaml } from "yaml";
import { openContext, expectIslandColumns, openIsland, openSettings, sendAndWait, showSidebar } from "./helpers.js";

// A localhost server with its own settings folder, so the shared look
// (theme, text size) can be saved to config.yml without signing in.
const PORT = Number(process.env.AWUI_E2E_PORT ?? 4791) + 1;

/** A server of this file's own: the main one on `PORT`, and a second one on another port when a test needs
 *  harnesses the shared server does not register (the Awui harness's own Save, below). */
async function startServer(directory?: string, withCustom = false, port = PORT, harnesses = withCustom ? "fake,fake-b,custom" : "fake,fake-b"): Promise<{ server: ChildProcess; configFile: string; base: string }> {
  const dir = directory ?? mkdtempSync(path.join(tmpdir(), "awui-settings-"));
  const root = path.join(dir, "workspaces");
  mkdirSync(path.join(root, "proj"), { recursive: true });
  const configDir = path.join(dir, "awui");
  mkdirSync(configDir, { recursive: true });
  const configFile = path.join(configDir, "config.yml");
  const env: NodeJS.ProcessEnv = { ...process.env, AWUI_CONFIG_DIR: configDir, AWUI_HARNESSES: harnesses, WORKSPACE_ROOTS: root, AWUI_FAKE_DELAY_MS: "150" };
  for (const key of ["HOST", "PORT", "AUTH_USERNAME", "AUTH_PASSWORD", "AUTH_CREDENTIALS_FILE", "ALLOWED_HOSTS"]) delete env[key];
  env.PORT = String(port);
  env.XDG_STATE_HOME = path.join(dir, "state");
  env.THEME_FILE = path.join(dir, "none.yaml");
  // As in global-setup.ts, AWUI_E2E_SERVER chooses the Rust server to exercise here too.
  const server = process.env.AWUI_E2E_SERVER
    ? spawn(process.env.AWUI_E2E_SERVER, [], { env, stdio: ["ignore", "pipe", "pipe"] })
    : spawn(process.execPath, ["dist/server/server/index.js"], { env, stdio: ["ignore", "pipe", "pipe"] });
  let out = "";
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`server did not start:\n${out}`)), 20_000);
    const onData = (c: Buffer) => {
      out += c.toString();
      if (out.includes(`Local: http://127.0.0.1:${port}/`)) {
        clearTimeout(timer);
        resolve();
      }
    };
    server.stdout?.on("data", onData);
    server.stderr?.on("data", onData);
    server.once("exit", (code) => reject(new Error(`server exited (${code}):\n${out}`)));
  });
  return { server, configFile, base: `http://127.0.0.1:${port}` };
}

test.describe("shared look in config.yml", () => {
  let ctx: { server: ChildProcess; configFile: string; base: string } | null = null;

  test.beforeAll(async () => {
    ctx = await startServer();
  });

  test.afterAll(async () => {
    if (!ctx || ctx.server.exitCode !== null) return;
    const exited = new Promise((r) => ctx?.server.once("exit", r));
    ctx.server.kill("SIGTERM");
    await exited;
  });

  /** Open a section of the two-pane dialog: the rail on the left is its list. */
  const openSection = (settings: Locator, name: string) => settings.getByRole("tab", { name, exact: true }).click();

  test("saves an ordered fallback chain and continues a rate-limited chat", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    const project = path.join(path.dirname(path.dirname(configFile)), "workspaces", "proj");
    const { id: workspaceId } = await (await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } })).json();
    const { chatId } = await (await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } })).json();
    try {
      await page.goto(`${base}/?settings=fallbacks#chat=${chatId}`);
      const settings = page.getByRole("dialog", { name: "Settings", exact: true });
      const section = settings.getByRole("tabpanel", { name: "Fallbacks" });
      await section.getByRole("button", { name: "Add fallback" }).click();
      await section.getByRole("button", { name: "Add fallback" }).click();
      await section.getByRole("button", { name: "Move fallback 2 up" }).click();
      await expect(section.getByRole("button", { name: "Fallback 1 harness" })).toContainText("Fake B");
      await section.getByRole("button", { name: "Remove fallback 2" }).click();
      await section.getByRole("switch", { name: "Copy full transcript" }).click();
      await settings.getByRole("button", { name: "Save", exact: true }).click();
      await expect.poll(() => existsSync(configFile) ? parseYaml(readFileSync(configFile, "utf8")).fallbacks : undefined).toMatchObject({
        how: "copy", chain: [{ harness: "fake-b" }],
      });
      await page.keyboard.press("Escape");
      await expect(settings).toBeHidden();
      const message = page.getByRole("textbox", { name: "Message", exact: true });
      await message.fill("ratelimit");
      await message.press("Enter");
      const card = page.getByRole("region", { name: "Usage limit reached" });
      await expect(card.getByRole("button", { name: "Wait until reset" })).toBeEnabled();
      await expect(card.getByText(/^The limit resets in \d/)).toBeVisible();
      await card.getByRole("button", { name: "Continue with Fake B" }).click();
      await expect(page.getByRole("log").getByText("Continue the task.", { exact: true })).toBeVisible();
    } finally {
      await page.request.put(`${base}/api/settings`, { data: { fallbacks: { chain: [] } } });
    }
  });

  test("the chat's own model reads a result awui cannot, once it is turned on", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    const project = path.join(path.dirname(path.dirname(configFile)), "workspaces", "proj");
    const { id: workspaceId } = await (await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } })).json();
    const { chatId } = await (await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } })).json();
    try {
      await page.goto(`${base}/?settings=normalizer#chat=${chatId}`);
      const settings = page.getByRole("dialog", { name: "Settings", exact: true });
      const section = settings.getByRole("tabpanel", { name: "Tool cards" });
      await expect(section.getByRole("button", { name: "Tool card source" })).toContainText("This chat's model");
      await section.getByRole("switch", { name: "Read other results with a model" }).click();
      await settings.getByRole("button", { name: "Save", exact: true }).click();
      await expect.poll(() => existsSync(configFile) ? parseYaml(readFileSync(configFile, "utf8")).normalizer?.enabled : undefined).toBe(true);
      await section.getByRole("button", { name: "Test", exact: true }).click();
      await expect(section.getByText(/^✓ .*read: /)).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(settings).toBeHidden();
      const message = page.getByRole("textbox", { name: "Message", exact: true });
      await message.fill("oddresult");
      await message.press("Enter");
      await expect(page.getByRole("log").getByText("3 scenarios ok").first()).toBeVisible();
      // The hidden chat that read it is nobody's session.
      const { sessions } = await (await page.request.get(`${base}/api/sessions`)).json() as { sessions: Array<{ title: string }> };
      expect(sessions.filter((session) => /tool card|command's output/i.test(session.title))).toEqual([]);
    } finally {
      await page.request.put(`${base}/api/settings`, { data: { normalizerEnabled: false } });
    }
  });

  test("the suggested next prompt waits in the empty box: Tab takes it, Escape puts it away", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    const project = path.join(path.dirname(path.dirname(configFile)), "workspaces", "proj");
    const { id: workspaceId } = await (await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } })).json();
    const { chatId } = await (await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } })).json();
    await page.goto(`${base}/#chat=${chatId}`);
    await openSettings(page);
    const settings = page.getByRole("dialog", { name: "Settings", exact: true });
    await openSection(settings, "Agents");
    const toggle = settings.getByRole("switch", { name: "Suggest the next prompt" });
    await expect(toggle).not.toBeChecked();
    await toggle.click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect.poll(() => (existsSync(configFile) ? parseYaml(readFileSync(configFile, "utf8")).prompt_suggestions : undefined)).toBe(true);
    await page.keyboard.press("Escape");
    await expect(settings).toBeHidden();
    const message = page.getByRole("textbox", { name: "Message", exact: true });
    const say = async (words: string) => {
      await message.fill(words);
      await message.press("Enter");
      await expect(page.getByText(`Echo: ${words}`, { exact: true })).toBeVisible();
    };
    const draft = () => expect.poll(() => message.evaluate((el) => el.textContent));
    await say("nextup");
    const take = page.getByRole("button", { name: "Use suggested prompt" });
    await expect(take).toBeVisible();
    // The words sit where the draft will: taking them moves nothing.
    const ghost = page.getByText("Yes, run the tests and commit it", { exact: true });
    const before = await ghost.boundingBox();
    const height = (await message.boundingBox())?.height;
    await message.focus();
    await page.keyboard.press("Tab");
    await draft().toBe("Yes, run the tests and commit it");
    await expect(message).toBeFocused();
    await expect(take).toHaveCount(0);
    const after = await message.evaluate((el) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      const r = range.getBoundingClientRect();
      return { x: r.x, y: r.y, height: el.getBoundingClientRect().height };
    });
    expect(Math.abs(after.x - (before?.x ?? 0))).toBeLessThan(1);
    expect(Math.abs(after.y - (before?.y ?? 0))).toBeLessThan(2);
    expect(Math.abs(after.height - (height ?? 0))).toBeLessThan(1);
    // It is a draft like any other: emptied, the offer is back; typing hides it.
    await message.fill("");
    await expect(take).toBeVisible();
    await page.keyboard.type("n");
    await expect(take).toHaveCount(0);
    await page.keyboard.press("Backspace");
    await expect(take).toBeVisible();
    // Escape puts it away for good, a reload aside, and gives Tab back to the page.
    await page.keyboard.press("Escape");
    await expect(take).toHaveCount(0);
    await expect(message).toHaveAttribute("data-placeholder", /Message/);
    await page.keyboard.press("Tab");
    await expect(message).not.toBeFocused();
    // The next run brings a new one, and a click takes it as Tab does.
    await say("nextup long");
    await take.click();
    await draft().toContain("Good, now add a test for the empty case too");
    await expect(message).toBeFocused();
    await page.request.put(`${base}/api/settings`, { data: { promptSuggestions: false } });
  });

  test("auto-resume is a shared setting and can be turned back on", async ({ page, browser }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    const label = "Auto-resume interrupted runs";
    await page.goto(base);
    await openSettings(page);
    const settings = page.getByRole("dialog", { name: "Settings", exact: true });
    await openSection(settings, "Agents");
    const toggle = settings.getByRole("switch", { name: label });
    await expect(toggle).toBeChecked();
    await toggle.click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    // The first save creates the file, so until it lands there is nothing to read.
    await expect.poll(() => (existsSync(configFile) ? parseYaml(readFileSync(configFile, "utf8")).auto_resume : undefined)).toBe(false);

    const other = await browser.newContext();
    try {
      const next = await other.newPage();
      await next.goto(base);
      await openSettings(next);
      const shared = next.getByRole("dialog", { name: "Settings", exact: true });
      await openSection(shared, "Agents");
      const secondToggle = shared.getByRole("switch", { name: label });
      await expect(secondToggle).not.toBeChecked();
      await secondToggle.click();
      await shared.getByRole("button", { name: "Save", exact: true }).click();
      await expect.poll(() => parseYaml(readFileSync(configFile, "utf8")).auto_resume).toBe(true);
    } finally {
      await other.close();
    }
  });

  test("the model picker's star, Hide and Add save the harness's model prefs for every device", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    const prefs = () => (parseYaml(readFileSync(configFile, "utf8")) as { models?: { fake?: unknown } } | null)?.models?.fake;
    // A chat of this server's own, so the composer's model chip is there.
    const project = path.join(path.dirname(path.dirname(configFile)), "workspaces", "proj");
    const workspaceId = ((await (await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } })).json()) as { id: string }).id;
    const chatId = (JSON.parse(await (await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } })).text()) as { chatId: string }).chatId;
    await page.goto(`${base}/#chat=${chatId}`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByTestId("model-picker").click();
    const list = page.getByRole("listbox", { name: "Models" });
    const row = (name: string) => list.getByRole("option", { name: new RegExp(`^${name}`) });
    await row("GPT-5.5 Mini").hover();
    await list.getByRole("button", { name: "Favorite GPT-5.5 Mini" }).click();
    const favorites = list.getByRole("group", { name: "Favorites" });
    await expect(favorites.getByRole("option")).toHaveCount(1);
    await expect(favorites).toContainText("GPT-5.5 Mini");
    await expect.poll(prefs).toEqual({ favorites: ["acme/gpt-5.5-mini"] });

    // Hidden: out of the list, back behind the count under it, and in again with Show.
    await row("GLM-5.3-Flash").hover();
    await list.getByRole("button", { name: "Hide GLM-5.3-Flash" }).click();
    await expect(row("GLM-5.3-Flash")).toHaveCount(0);
    await expect.poll(prefs).toEqual({ favorites: ["acme/gpt-5.5-mini"], hidden: ["zeta/glm-5.3-flash"] });
    const toggle = page.getByRole("button", { name: "Show 1 hidden model" });
    await toggle.click();
    await expect(list.getByRole("group", { name: "Hidden" })).toContainText("GLM-5.3-Flash");
    await list.getByRole("button", { name: "Show GLM-5.3-Flash" }).click();
    await expect(toggle).toHaveCount(0);
    await expect.poll(prefs).toEqual({ favorites: ["acme/gpt-5.5-mini"] });

    // A key no model has is offered as a custom model; adding picks it, and its row can be removed.
    const search = page.getByRole("combobox", { name: "Search models" });
    await search.fill("local/llama-4");
    await expect(list.getByRole("group", { name: "Add a model" })).toContainText("llama-4");
    await search.press("Enter");
    await expect.poll(prefs).toEqual({ favorites: ["acme/gpt-5.5-mini"], custom: [{ key: "local/llama-4" }] });
    await expect(page.getByTestId("model-picker")).toContainText("llama-4");

    // A fresh page reads them back from the server, not from this browser.
    await page.evaluate(() => window.localStorage.clear());
    await page.reload();
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByTestId("model-picker").click();
    await expect(list.getByRole("group", { name: "Favorites" })).toContainText("GPT-5.5 Mini");
    await favorites.getByRole("option").hover();
    await favorites.getByRole("button", { name: "Unfavorite GPT-5.5 Mini" }).click();
    await expect(list.getByRole("group", { name: "Favorites" })).toHaveCount(0);
    await search.fill("llama");
    await row("llama-4").hover();
    await list.getByRole("button", { name: "Remove llama-4" }).click();
    await expect.poll(prefs).toBeUndefined();
    await page.keyboard.press("Escape");
  });

  test("theme and text size save to config.yml and apply at once", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await expect(settings).toBeVisible();
    // No per-device look controls remain: theme and text size live in the server form.
    await expect(settings.getByRole("tab", { name: "This device", exact: true })).toHaveAttribute("aria-selected", "true");
    await openSection(settings, "Appearance");
    const section = settings.locator("#settings-panel-look");
    // A section is a page of the room: its name a heading on the pane, its fields in one card under it.
    await expect(section.locator(".form-card")).toHaveCSS("border-radius", "12px");
    await expect(section.locator("h3")).toHaveCSS("font-size", "17px");
    await expect(section.locator("h3")).toHaveCSS("font-weight", "600");
    // A room, not a pop-up: nearly the window, the section a capped reading column inside it.
    const viewport = page.viewportSize();
    const room = await settings.boundingBox();
    if (viewport && room) expect(room.width).toBeGreaterThanOrEqual(Math.min(1240, viewport.width - 64) - 2);
    expect((await section.boundingBox())?.width ?? 0).toBeLessThanOrEqual(881);
    await settings.getByRole("button", { name: "Theme", exact: true }).click();
    await settings.getByRole("listbox", { name: "Theme" }).getByRole("option", { name: "Dark" }).click();
    const slider = settings.getByRole("slider", { name: "Chat text size" });
    await slider.fill("1.22");
    await expect(settings.getByText("122%", { exact: true })).toBeVisible();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    const file = readFileSync(configFile, "utf8");
    expect(file).toContain("theme: dark");
    expect(file).toContain("text_scale: 1.22");
    // Applies here at once: dark background without a reload.
    await expect.poll(() => page.evaluate(() => getComputedStyle(document.body).backgroundColor)).not.toBe("rgb(255, 255, 255)");
    await settings.getByRole("button", { name: "Close" }).click();
    // And on the next page load, including the text scale.
    await page.reload();
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    const scale = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--chat-scale").trim());
    expect(scale).toBe("1.22");
  });


  test("delegation model lists use the model picker and save glob chips", async ({ page }) => {
    test.setTimeout(45_000);
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    // A chat gives the page a real workspace, so Settings can load the fake catalog.
    const project = path.join(path.dirname(path.dirname(configFile)), "workspaces", "proj");
    const workspaceId = ((await (await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } })).json()) as { id: string }).id;
    const chatId = (JSON.parse(await (await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } })).text()) as { chatId: string }).chatId;
    await page.goto(`${base}/#chat=${chatId}`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();

    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Agents");

    const allowed = settings.getByLabel("Allowed delegation models", { exact: true });
    const denied = settings.getByLabel("Denied delegation models", { exact: true });
    await expect(settings.getByText("All models allowed")).toBeVisible();
    await expect(settings.locator('textarea[aria-label="Allowed delegation models"]')).toHaveCount(0);
    await expect(settings.locator('textarea[aria-label="Denied delegation models"]')).toHaveCount(0);

    // Add a model from the existing picker.
    await allowed.getByRole("button", { name: "Add model to allowed delegation models" }).click();
    const picker = page.getByRole("dialog", { name: "Choose a model" });
    await expect(picker.getByRole("listbox", { name: "Models" })).toBeVisible();
    await expect(picker.getByRole("option", { name: /GPT-5\.5 Mini/ })).toBeVisible();
    // The catalogue fits the pane it opens in: the pane's edge above the Save bar never cuts a row.
    const fitted = await page.evaluate(() => {
      const pop = document.querySelector(".model-pop")?.getBoundingClientRect();
      const pane = document.querySelector(".settings-pane")?.getBoundingClientRect();
      const bar = document.querySelector(".settings-bar")?.getBoundingClientRect();
      return pop && pane && bar ? { top: pop.top, bottom: pop.bottom, paneTop: pane.top, barTop: bar.top } : null;
    });
    expect(fitted).not.toBeNull();
    expect(fitted!.top).toBeGreaterThanOrEqual(fitted!.paneTop);
    expect(fitted!.bottom).toBeLessThanOrEqual(fitted!.barTop);
    // And there is a list to pick from between its head and its foot, however little room the button leaves.
    expect((await picker.getByRole("listbox", { name: "Models" }).boundingBox())!.height).toBeGreaterThan(80);
    await picker.getByRole("option", { name: /GPT-5\.5 Mini/ }).click();
    await expect(allowed.getByText("fake/acme/gpt-5.5-mini", { exact: true })).toBeVisible();
    await expect(settings.getByText("All models allowed")).toHaveCount(0);

    // All models of the selected harness.
    await allowed.getByRole("button", { name: "Add model to allowed delegation models" }).click();
    const picker2 = page.getByRole("dialog", { name: "Choose a model" });
    await picker2.getByRole("button", { name: "All models of Fake" }).click();
    await expect(allowed.getByText("fake/**", { exact: true })).toBeVisible();

    // Custom pattern, then one that matches nothing (kept, with a hint).
    await allowed.getByLabel("Custom allowed delegation models pattern").fill("pi/local2/**");
    await allowed.getByRole("button", { name: "Add allowed delegation models pattern" }).click();
    await expect(allowed.getByText("pi/local2/**", { exact: true })).toBeVisible();
    await allowed.getByLabel("Custom allowed delegation models pattern").fill("missing/model");
    await allowed.getByLabel("Custom allowed delegation models pattern").press("Enter");
    await expect(allowed.getByText("missing/model", { exact: true })).toBeVisible();
    await expect(allowed.getByText(/No known model matches/)).toBeVisible();

    // Remove a chip.
    await allowed.getByRole("button", { name: "Remove fake/** from allowed delegation models" }).click();
    await expect(allowed.getByText("fake/**", { exact: true })).toHaveCount(0);

    // Denied list is independent.
    await denied.getByLabel("Custom denied delegation models pattern").fill("claude/opus");
    await denied.getByRole("button", { name: "Add denied delegation models pattern" }).click();
    await expect(denied.getByText("claude/opus", { exact: true })).toBeVisible();
    await expect(allowed.getByText("claude/opus", { exact: true })).toHaveCount(0);

    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    const delegation = (parseYaml(readFileSync(configFile, "utf8")) as { orchestration: { allowedModels: string[]; deniedModels: string[] } }).orchestration;
    // Serialization as flow lists versus dash lists is not a behavior difference. Check the actual rules.
    expect(delegation.allowedModels).toEqual(expect.arrayContaining(["fake/acme/gpt-5.5-mini", "pi/local2/**", "missing/model"]));
    expect(delegation.allowedModels).not.toContain("fake/**");
    expect(delegation.deniedModels).toContain("claude/opus");

    await settings.getByRole("button", { name: "Close" }).click();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const reopened = page.getByRole("dialog", { name: "Settings" });
    await openSection(reopened, "Agents");
    const allowedAgain = reopened.getByLabel("Allowed delegation models", { exact: true });
    await expect(allowedAgain.getByText("fake/acme/gpt-5.5-mini", { exact: true })).toBeVisible();
    await expect(allowedAgain.getByText("pi/local2/**", { exact: true })).toBeVisible();
  });
  test("Save persists a changed row, confirms it, and the value is still there when Settings reopens", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    const save = settings.getByRole("button", { name: "Save", exact: true });
    const state = settings.locator(".settings-foot-state");
    await openSection(settings, "Appearance");
    const width = settings.getByRole("group", { name: "Chat width" });
    // A clean form has nothing to save: the button is disabled and the bar says nothing.
    await expect(save).toBeDisabled();
    await expect(state).toHaveText("");
    await width.getByRole("button", { name: "Wide", exact: true }).click();
    await expect(state).toHaveText("Unsaved changes");
    await expect(save).toBeEnabled();
    await save.click();
    // The one click writes config.yml and says so on the button itself for a beat: a check and the word. The bar's
    // status line is the polite live region, so a screen reader hears it too (role="status" is aria-live=polite).
    const savedFace = settings.getByRole("button", { name: "Saved", exact: true });
    await expect(savedFace).toBeVisible();
    await expect(savedFace).toBeDisabled();
    await expect(settings.getByRole("status").filter({ hasText: "Saved." })).toBeVisible();
    await expect(state).toHaveText("Saved.");
    // It settles back to the ordinary Save, disabled while the form is clean.
    await expect(save).toBeDisabled();
    expect(readFileSync(configFile, "utf8")).toContain("chat_width: wide");
    await settings.getByRole("button", { name: "Close" }).click();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await openSection(settings, "Appearance");
    await expect(width.getByRole("button", { name: "Wide", exact: true })).toHaveAttribute("aria-pressed", "true");
    // Back to the default, which is saved as no setting at all, so this row leaves nothing behind.
    await width.getByRole("button", { name: "Comfortable", exact: true }).click();
    await save.click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).not.toContain("chat_width");
    await settings.getByRole("button", { name: "Close" }).click();
  });

  test("a save that fails names the failure on the button and leaves it ready for the retry", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    // Only the write fails: the dialog still reads its settings.
    await page.route("**/api/settings", (route) =>
      route.request().method() === "PUT"
        ? route.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ error: "The settings file could not be written." }) })
        : route.continue(),
    );
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Appearance");
    await settings.getByRole("group", { name: "Chat width" }).getByRole("button", { name: "Wide", exact: true }).click();
    const save = settings.getByRole("button", { name: "Save", exact: true });
    const width = (await save.boundingBox())!.width;
    // Pressed by keyboard: the button must not go disabled under the focus while the attempt runs, or a keyboard
    // user would have to find the retry after "Couldn't save" appeared.
    await save.focus();
    await page.keyboard.press("Enter");
    // No success face: the button itself names the failure, the bar keeps the server's reason, the status line says
    // the same thing, and the form stays dirty.
    const failed = settings.getByRole("button", { name: "Couldn't save", exact: true });
    await expect(failed).toBeVisible();
    await expect(failed).toBeEnabled();
    await expect(failed).toBeFocused();
    await expect(settings.locator(".settings-bar").getByRole("alert")).toContainText("could not be written");
    await expect(settings.getByRole("button", { name: "Saved", exact: true })).toHaveCount(0);
    await expect(settings.locator(".settings-foot-state")).toHaveText("Couldn't save.");
    // The face only changes what is written: the button keeps the width of its longest label, so Discard and the
    // status beside it never shift sideways.
    expect((await failed.boundingBox())!.width).toBe(width);
    // An edit takes the failure away: the button is the plain Save again until the next attempt.
    const widthRow = settings.getByRole("group", { name: "Chat width" });
    await widthRow.getByRole("button", { name: "Comfortable", exact: true }).click();
    await widthRow.getByRole("button", { name: "Wide", exact: true }).click();
    await expect(save).toBeEnabled();
    await expect(settings.locator(".settings-foot-state")).toHaveText("Unsaved changes");
    // The retry is the same button: with the write path back, it saves and wears the success face.
    await page.unroute("**/api/settings");
    await save.click();
    await expect(settings.getByRole("button", { name: "Saved", exact: true })).toBeVisible();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).toContain("chat_width: wide");
    // Back to the default, saved as no setting at all, so this row leaves nothing behind.
    await expect(settings.getByRole("button", { name: "Save", exact: true })).toBeDisabled();
    await settings.getByRole("group", { name: "Chat width" }).getByRole("button", { name: "Comfortable", exact: true }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).not.toContain("chat_width");
    await settings.getByRole("button", { name: "Close" }).click();
  });

  test("under reduced motion the saved face is instant, still announced, and still settles back", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Appearance");
    await settings.getByRole("group", { name: "Chat width" }).getByRole("button", { name: "Wide", exact: true }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    const savedFace = settings.getByRole("button", { name: "Saved", exact: true });
    await expect(savedFace).toBeVisible();
    // Nothing moves on the button while the face shows: no CSS animation and no WAAPI animation at all.
    expect(await savedFace.evaluate((el) => el.getAnimations().length)).toBe(0);
    expect(await savedFace.evaluate((el) => getComputedStyle(el).transform)).toBe("none");
    expect(await savedFace.evaluate((el) => getComputedStyle(el).transitionDuration)).toBe("0s");
    await expect(settings.locator(".settings-foot-state")).toHaveText("Saved.");
    // It still returns to the ordinary Save, disabled while the form is clean.
    await expect(settings.getByRole("button", { name: "Save", exact: true })).toBeDisabled();
    await settings.getByRole("group", { name: "Chat width" }).getByRole("button", { name: "Comfortable", exact: true }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).not.toContain("chat_width");
    await settings.getByRole("button", { name: "Close" }).click();
  });

  test("the desktop app's background switch saves desktop_background to config.yml", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Desktop app");
    const keep = settings.getByRole("switch", { name: "Keep running in the background" });
    await expect(keep).toBeChecked();
    await keep.click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).toContain("desktop_background: false");
    await expect(keep).not.toBeChecked();
  });

  test("density compact sets the attribute, tightens a session row, and comes back on reload", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    // One session for the sidebar to draw, made through the API (this server has its own project folder).
    const project = path.join(path.dirname(path.dirname(configFile)), "workspaces", "proj");
    const opened = await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } });
    const workspaceId = ((await opened.json()) as { id: string }).id;
    const created = await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } });
    const chatId = (JSON.parse(await created.text()) as { chatId: string }).chatId;
    await page.request.post(`${base}/api/chats/${chatId}/messages`, { data: { text: "density probe", mode: "normal" } });

    await page.goto(`${base}/`);
    const row = page.locator(".session", { hasText: "density probe" }).first();
    await expect(row).toBeVisible();
    await expect(page.locator("html")).not.toHaveAttribute("data-density", "compact");
    const comfortable = (await row.boundingBox())?.height ?? 0;
    expect(comfortable).toBeGreaterThanOrEqual(34);

    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await expect(settings).toBeVisible();
    await openSection(settings, "Appearance");
    await settings.getByRole("group", { name: "Density" }).getByRole("button", { name: "Compact" }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).toContain("density: compact");
    // Applies at once, without a reload.
    await expect(page.locator("html")).toHaveAttribute("data-density", "compact");
    await settings.getByRole("button", { name: "Close" }).click();
    await expect.poll(async () => (await row.boundingBox())?.height ?? 0).toBeLessThan(comfortable);

    // And on the next page load.
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("data-density", "compact");
    await expect.poll(async () => (await page.locator(".session", { hasText: "density probe" }).first().boundingBox())?.height ?? 0).toBeLessThan(comfortable);

    // Back to comfortable leaves no setting behind.
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await openSection(settings, "Appearance");
    await settings.getByRole("group", { name: "Density" }).getByRole("button", { name: "Comfortable" }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).not.toContain("density");
    await expect(page.locator("html")).not.toHaveAttribute("data-density", "compact");
  });

  test("tool_style lines draws a run flat, keeps the folds, and leaves no setting behind", async ({ page }) => {
    // Its twelve calls and its look at two styles take about 29 s on an idle machine, against the 30 s every test gets.
    test.setTimeout(60_000);
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    // A finished run of calls to look at, made through the API.
    const project = path.join(path.dirname(path.dirname(configFile)), "workspaces", "proj");
    const opened = await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } });
    const workspaceId = ((await opened.json()) as { id: string }).id;
    const created = await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } });
    const chatId = (JSON.parse(await created.text()) as { chatId: string }).chatId;
    await page.goto(`${base}/#chat=${chatId}`);
    // Message acceptance is not completion: wait for the answer and the harness's settled status, as the other
    // showcase specs do, so this reads the finished fold rather than whichever calls have arrived so far.
    await sendAndWait(page, "showcase");
    const toggle = page.getByTestId("process-toggle").last();
    // Cards are the default: an icon stack and "Used N tools".
    await expect(toggle).toContainText("Used 8 tools");
    await expect(toggle.getByTestId("kind-stack")).toBeVisible();

    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Appearance");
    const row = settings.getByRole("group", { name: "Tool calls" });
    await expect(row.getByRole("button", { name: "Cards" })).toHaveAttribute("aria-pressed", "true");
    await row.getByRole("button", { name: "Lines" }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).toContain("tool_style: lines");
    await settings.getByRole("button", { name: "Close" }).click();

    // Applies at once: no card surface, no icon stack, and the run's counts in words.
    await expect(page.locator("html")).toHaveAttribute("data-tool-style", "lines");
    await expect(toggle).not.toContainText("Used");
    await expect(toggle).toContainText(/^Worked for \d+s · /);
    await expect(page.getByTestId("kind-stack")).toHaveCount(0);
    await expect(toggle).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
    // The finished turn still starts folded, opens with the same rows, and the icon is bare.
    await expect(toggle).toHaveAttribute("aria-expanded", "false");
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-expanded", "true");
    await expect(page.locator('[data-tool="bash"] .tool-sentence')).toHaveText("Ran npm test -- --run tool-diff");
    await expect(page.locator(".kind-chip")).toHaveCount(0);
    // The old line's reading order: the facts follow the words instead of being pushed to the edge.
    const grepRow = page.locator('[data-tool="grep"]');
    const grepBox = (await grepRow.boundingBox()) ?? { x: 0, width: 0, y: 0, height: 0 };
    const sentBox = (await grepRow.locator(".tool-sentence").boundingBox()) ?? { x: 0, width: 0, y: 0, height: 0 };
    const factsBox = (await grepRow.locator(".tool-facts").boundingBox()) ?? { x: 0, width: 0, y: 0, height: 0 };
    // Facts follow the words, a short gap apart, rather than sitting in a column at the tile's far edge.
    expect(factsBox.x).toBeGreaterThan(sentBox.x + sentBox.width - 1);
    expect(factsBox.x).toBeLessThan(sentBox.x + sentBox.width + 16);
    expect(factsBox.x + factsBox.width).toBeLessThan(grepBox.x + grepBox.width - 24);

    // A thought and a call share the header's edges: the icon column, the words, and the chevron.
    const folds = page.getByTestId("process-toggle");
    const before = await folds.count();
    await page.request.post(`${base}/api/chats/${chatId}/messages`, { data: { text: "widethought", mode: "normal" } });
    // The new run's own fold: until it is drawn, the last one is the earlier run's, which reads "Worked for" too.
    await expect(folds).toHaveCount(before + 1);
    const fold = folds.last();
    // A run that is still going keeps its fold open by itself, then folds it away as it settles: read a finished
    // run, so the click below is the one that opens it and the rows stay still while they are measured.
    await expect(fold).toContainText(/^Worked for .*command/);
    if ((await fold.getAttribute("aria-expanded")) !== "true") await fold.click();
    await expect(fold).toHaveAttribute("aria-expanded", "true");
    const openedBody = page.locator(`#${await fold.getAttribute("aria-controls")}`);
    // aria-expanded changes before the 380ms open spring finishes. Measure the landed rows, not a turning chevron.
    await expect(openedBody.locator("../..")).toHaveClass(/is-settled/);
    const thought = page.getByTestId("thought-row").last();
    const call = page.locator('[data-tool="bash"]').last();
    await expect(thought).toContainText("Thought");
    await expect(call.locator(".tool-sentence")).toContainText("udevadm");
    const box = async (locator: ReturnType<typeof fold.locator>) => {
      const b = await locator.boundingBox();
      expect(b, locator.toString()).toBeTruthy();
      return b as { x: number; y: number; width: number; height: number };
    };
    const [label, thoughtLead, thoughtTitle, toolLead, sentence, headChevron, toolChevron] = await Promise.all([
      box(fold.locator(".process-label")),
      box(thought.locator(".drow-lead")),
      box(thought.locator(".drow-title")),
      box(call.locator(".tool-plain-lead")),
      box(call.locator(".tool-sentence")),
      box(fold.locator(".process-chevron")),
      box(call.locator(".tool-chevron")),
    ]);
    expect(Math.abs(label.x - thoughtLead.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(thoughtLead.x - toolLead.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(thoughtTitle.x - sentence.x)).toBeLessThanOrEqual(1);
    // Centres, not right edges: a chevron turning on its spring has a wider box mid-turn (a 14px square at 45deg is
    // 20px across), but its centre stays put.
    expect(Math.abs(headChevron.x + headChevron.width / 2 - (toolChevron.x + toolChevron.width / 2))).toBeLessThanOrEqual(1);
    const [thoughtHead, toolHead, thoughtChevron, thoughtIcon, toolIcon, thoughtText, toolText] = await Promise.all([
      box(thought.locator(".drow-head")), box(call.locator(".tool-head")), box(thought.locator(".drow-chevron")), box(thought.locator(".drow-icon svg")), box(call.locator(".tool-plain-lead svg")),
      box(thought.locator(".drow-title")), box(call.locator(".tool-sentence")),
    ]);
    const rowStyles = await Promise.all([thought.locator(".drow-head"), call.locator(".tool-head")].map(el => el.evaluate(node => ({
      h: node.getBoundingClientRect().height, minH: getComputedStyle(node).minHeight, padding: getComputedStyle(node).padding, scale: getComputedStyle(node).getPropertyValue("--chat-scale"), parent: node.parentElement?.outerHTML.slice(0, 270),
      children: [...node.children].map(child => `${child.tagName}:${child.getBoundingClientRect().height}`),
    }))));
    expect(Math.abs(thoughtHead.height - toolHead.height), JSON.stringify({ thoughtHead, toolHead, rowStyles })).toBeLessThanOrEqual(1);
    expect(Math.abs(thoughtIcon.y + thoughtIcon.height / 2 - (toolIcon.y + toolIcon.height / 2) - (thoughtHead.y + thoughtHead.height / 2 - (toolHead.y + toolHead.height / 2)))).toBeLessThanOrEqual(1);
    expect(Math.abs(thoughtText.y + thoughtText.height / 2 - (thoughtIcon.y + thoughtIcon.height / 2))).toBeLessThanOrEqual(2);
    expect(Math.abs(headChevron.x - toolChevron.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(thoughtChevron.x - toolChevron.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(thoughtChevron.width - toolChevron.width)).toBeLessThanOrEqual(1);
    await thought.locator(".drow-head").hover();
    expect(await thought.locator(".drow-icon svg").evaluate((el) => getComputedStyle(el).opacity)).toBe("1");
    await thought.locator(".drow-head").click();
    await expect(thought.locator(".thought-body")).toBeVisible();
    // The folded line glides down into the body as it opens: measure where it lands, not a frame of the glide.
    await expect(thought.locator(".collapse.is-settled")).toHaveCount(1);
    const textBody = await thought.locator(".thought-body").boundingBox();
    expect(Math.abs((textBody?.x ?? 0) - thoughtTitle.x)).toBeLessThanOrEqual(1);
    // And on the next page load.
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("data-tool-style", "lines");

    // Back to cards leaves no setting behind.
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await openSection(settings, "Appearance");
    await settings.getByRole("group", { name: "Tool calls" }).getByRole("button", { name: "Cards" }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).not.toContain("tool_style");
    await expect(page.locator("html")).not.toHaveAttribute("data-tool-style", "lines");
  });

  test("the sent-message setting and caret keep every running send override", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Appearance");
    const choice = settings.getByRole("group", { name: "While the agent is working, a sent message" });
    await choice.getByRole("button", { name: "Queue", exact: true }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).toContain("followup_mode: queue");
    await settings.getByRole("button", { name: "Close" }).click();
    // A closing dialog holds the page behind it until its exit ends: words typed before that go nowhere.
    await expect(settings).toHaveCount(0);
    const project = path.join(path.dirname(path.dirname(configFile)), "workspaces", "proj");
    const opened = await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } });
    const workspaceId = ((await opened.json()) as { id: string }).id;
    const created = await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } });
    const chatId = (JSON.parse(await created.text()) as { chatId: string }).chatId;
    await page.request.post(`${base}/api/chats/${chatId}/messages`, { data: { text: "slow work", mode: "normal" } });
    await page.setViewportSize({ width: 700, height: 900 });
    await page.goto(`${base}/#chat=${chatId}`);
    const side = page.getByRole("region", { name: "Chat beside" });
    // Both pills before this test can leave the linked chat beside a new main screen; a real
    // narrow navigating person promotes it instead of assuming a particular pane assignment.
    // It arrives a moment after the link, so wait for either before asking which.
    await expect(page.getByTestId("chat-status").or(side.getByRole("button", { name: "Make main" })).first()).toBeVisible();
    if (await side.getByRole("button", { name: "Make main" }).isVisible()) {
      await side.getByRole("button", { name: "Make main" }).click();
    }
    await expect(page.getByTestId("chat-status")).toHaveText("Working");
    const box = page.locator('.composer:not(.is-hero)').getByRole('textbox', { name: 'Message' });
    await expect(page.getByRole("button", { name: "Queue (follow-up)", exact: true })).toBeVisible();
    await box.fill("held until settled");
    const queuedSend = page.waitForRequest((req) => req.url().endsWith("/messages") && req.method() === "POST");
    await box.press("Enter");
    const accepted = await queuedSend;
    expect(JSON.parse(accepted.postData() ?? "{}")).toMatchObject({ text: "held until settled", mode: "followUp" });
    await expect.poll(async () => {
      const snapshot = (await (await page.request.get(`${base}/api/chats/${chatId}`)).json()) as { queue: { followUp: string[] } };
      return snapshot.queue.followUp;
    }).toContain("held until settled");
    await page.getByRole("button", { name: "Expand chat context" }).click();
    await expect(page.getByRole("dialog", { name: "Active chat context" }).getByTestId("queue-row")).toContainText("held until settled");
    await page.getByRole("button", { name: "Close", exact: true }).last().click();

    // The inverse puts the key and its config value back to Steer without a session restart.
    await page.reload();
    await showSidebar(page);
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await choice.getByRole("button", { name: "Steer", exact: true }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).toContain("followup_mode: steer");
  });

  test("status_place moves the composer's pills into the context panel on a desk, and back", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    const project = path.join(path.dirname(path.dirname(configFile)), "workspaces", "proj");
    const opened = await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } });
    const workspaceId = ((await opened.json()) as { id: string }).id;
    const created = await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } });
    const chatId = (JSON.parse(await created.text()) as { chatId: string }).chatId;
    await page.request.post(`${base}/api/chats/${chatId}/messages`, { data: { text: "make a todo list", mode: "normal" } });
    await page.goto(`${base}/#chat=${chatId}`);
    const composer = page.locator(".composer");
    let panel = page.locator(".context-panel.is-expanded");
    // Automatic on a desk: the plan is in the island above the composer.
    await expect(composer.getByTestId("island-pill")).toContainText("1/3");

    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Appearance");
    const row = settings.getByRole("group", { name: "Status indicators" });
    await expect(row.getByRole("button", { name: "Automatic" })).toHaveAttribute("aria-pressed", "true");
    await row.getByRole("button", { name: "Context panel" }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).toContain("status_place: panel");
    await settings.getByRole("button", { name: "Close" }).click();

    // At once: the badges stay visible when shut. Ask explicitly for Content; the composer has no duplicate status stack.
    await openContext(page);
    await expect(panel.getByRole("button", { name: /^Todos/ })).toBeVisible();
    await expect(composer.locator(".status-stack")).toHaveCount(0);
    // Hiding the panel sends the count to its button, and showing it brings the cards back.
    await page.getByRole("button", { name: "Hide chat context", exact: true }).click();
    await page.getByRole("button", { name: /^Show chat context, / }).click();
    await expect(panel.getByRole("button", { name: /^Todos/ })).toBeVisible();
    // And on the next page load.
    await page.reload();
    await openContext(page);
    panel = page.locator(".context-panel.is-expanded");
    await expect(panel.getByRole("button", { name: /^Todos/ })).toBeVisible();

    // Back to automatic leaves no setting behind, and the todos return above the composer.
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await openSection(settings, "Appearance");
    await settings.getByRole("group", { name: "Status indicators" }).getByRole("button", { name: "Automatic" }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).not.toContain("status_place");
    await settings.getByRole("button", { name: "Close" }).click();
    if (await page.getByRole("button", { name: "Show chat context", exact: true }).count()) {
      await page.getByRole("button", { name: "Show chat context", exact: true }).click();
      await expect(composer.getByTestId("island-pill")).toContainText("1/3");
    }
    await page.getByRole("button", { name: "Hide chat context", exact: true }).click();
    await expect(composer.getByTestId("island-pill")).toContainText("1/3");
    await expect(panel.getByRole("button", { name: /^Todos/ })).toHaveCount(0);
  });

  test("Live Island takes in the whole Active work panel, and hands it back", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    writeFileSync(configFile, "theme: dark\n");
    const project = path.join(path.dirname(path.dirname(configFile)), "workspaces", "proj");
    const opened = await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } });
    const workspaceId = ((await opened.json()) as { id: string }).id;
    const created = await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } });
    const chatId = (JSON.parse(await created.text()) as { chatId: string }).chatId;
    await page.request.post(`${base}/api/chats/${chatId}/messages`, { data: { text: "subagents please", mode: "normal" } });
    await page.goto(`${base}/#chat=${chatId}`);
    await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
    await expect(page.getByRole("button", { name: /^(Show|Hide|Expand) chat context/ })).toHaveCount(1);

    const settings = page.getByRole("dialog", { name: "Settings" });
    const pick = async (name: string) => {
      await page.getByRole("button", { name: "Settings", exact: true }).click();
      await openSection(settings, "Appearance");
      await settings.getByRole("group", { name: "Status indicators" }).getByRole("button", { name }).click();
      await settings.getByRole("button", { name: "Save", exact: true }).click();
      await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
      await settings.getByRole("button", { name: "Close" }).click();
      await expect(settings).toHaveCount(0);
    };
    await pick("Live Island");
    expect(readFileSync(configFile, "utf8")).toContain("status_place: composer");

    // The panel and its button are gone; the island has its rows, under the tabs it always had.
    await expect(page.locator(".context-panel")).toHaveCount(0);
    await expect(page.getByRole("button", { name: /^(Show|Hide|Expand) chat context/ })).toHaveCount(0);
    const island = await openIsland(page, "Activity");
    const run = island.getByRole("button", { name: /^Open .+ run$/ }).first();
    await expect(run).toBeVisible();
    await expectIslandColumns(island);
    await openIsland(page, "Context");
    await expectIslandColumns(island);
    // The usage is one row until it is pressed; then the island grows over its report, and shuts back to the row.
    const usage = island.getByRole("button", { name: /^Context used/ });
    await expect(usage).toHaveAttribute("aria-expanded", "false");
    await expect(island.getByText("Free space")).toHaveCount(0);
    const surface = page.locator(".island");
    let folded = 0;
    await expect.poll(async () => {
      const [before, now] = [folded, (await surface.boundingBox())!.height];
      folded = now;
      return now === before;
    }).toBe(true);
    await usage.click();
    await expect(usage).toHaveAttribute("aria-expanded", "true");
    await expect(island.getByText("Free space")).toBeVisible();
    await expect.poll(async () => (await surface.boundingBox())!.height).toBeGreaterThan(folded + 150);
    await usage.click();
    await expect(island.getByText("Free space")).toHaveCount(0);
    await expect.poll(async () => Math.abs((await surface.boundingBox())!.height - folded)).toBeLessThan(1);

    // A row that leads elsewhere shuts it.
    await openIsland(page, "Activity");
    await run.click();
    await expect(island).not.toHaveClass(/is-open/);

    // On a phone too, and the panel comes back with the other choice.
    await page.setViewportSize({ width: 390, height: 800 });
    await openIsland(page, "Context");
    await expect(page.getByRole("button", { name: /chat context/ })).toHaveCount(0);
    await page.keyboard.press("Escape");
    await page.setViewportSize({ width: 1280, height: 900 });
    await pick("Automatic");
    await expect(page.getByRole("button", { name: /^(Show|Hide|Expand) chat context/ })).toHaveCount(1);
    // Nothing is left for the island to say here: no branch, no plan, and the panel has the rest again.
    await expect(page.getByTestId("island-pill")).toHaveCount(0);
  });

  test("queued prompts wrap beneath the type in a narrow Context panel", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    writeFileSync(configFile, "status_place: panel\n");
    const project = path.join(path.dirname(path.dirname(configFile)), "workspaces", "proj");
    const opened = await page.request.post(`${base}/api/workspaces/open`, { data: { path: project } });
    const workspaceId = ((await opened.json()) as { id: string }).id;
    const created = await page.request.post(`${base}/api/chats`, { data: { harnessId: "fake", workspaceId } });
    const chatId = (await created.json() as { chatId: string }).chatId;
    await page.request.post(`${base}/api/chats/${chatId}/messages`, { data: { text: "stopstuck", mode: "normal" } });
    const text = "Reconnect the session, preserve the draft and then run the focused checks";
    await page.request.post(`${base}/api/chats/${chatId}/messages`, { data: { text, mode: "followUp" } });
    await page.goto(`${base}/#chat=${chatId}`);
    await expect(page.getByTestId("chat-status")).toBeVisible();
    await openContext(page);
    const row = page.locator(".context-panel.is-expanded .stack-queue .stack-text", { hasText: text });
    await expect(row).toBeVisible();
    const prompt = await row.boundingBox();
    const label = await row.locator("..").locator(".stack-kind").boundingBox();
    expect(prompt?.y ?? 0).toBeGreaterThan((label?.y ?? 0) + (label?.height ?? 0));
    expect(prompt?.height ?? 0).toBeGreaterThan(24);
  });

  test("the tool card source uses the styled picker and cancels its keyboard selection", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Tool cards");
    const picker = settings.getByRole("button", { name: "Tool card source" });
    await expect(picker).toContainText("This chat's model");
    await expect(picker).toHaveAttribute("aria-haspopup", "listbox");
    // The pill family's radius: one step up where the browser draws squircle corners (styles/squircle.css).
    await expect(picker).toHaveCSS("border-radius", (await page.evaluate(() => CSS.supports("corner-shape", "squircle"))) ? "10px" : "8px");

    const control = settings.locator('[data-settings-row="normalizer-backend"] > .form-control');
    await expect.poll(async () => (await control.boundingBox())?.width ?? 0).toBe(240);
    await expect.poll(async () => (await picker.boundingBox())?.width ?? 0).toBe(240);

    await picker.focus();
    await page.keyboard.press("ArrowDown");
    const menu = settings.getByRole("listbox", { name: "Tool card source" });
    await expect(menu).toBeFocused();
    await expect(menu.getByRole("option", { name: "This chat's model", exact: true })).toHaveAttribute("aria-selected", "true");
    // Your own decision server is listed only once config.yml sets one up.
    await expect(menu.getByRole("option", { name: /OpenAI-compatible API/ })).toBeVisible();
    await expect(menu.getByRole("option", { name: /Your own decision server/ })).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);
    await expect(picker).toContainText("This chat's model");
    await expect(settings.getByRole("button", { name: "Save", exact: true })).toBeDisabled();
  });
  test("sections switch in place, keep an edit made in another one, and save with one Save", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await expect(settings.getByRole("tab", { name: "This device", exact: true })).toHaveAttribute("aria-selected", "true");
    await openSection(settings, "Appearance");
    await settings.getByRole("button", { name: "Theme", exact: true }).click();
    await settings.getByRole("listbox", { name: "Theme" }).getByRole("option", { name: "Light" }).click();
    await expect(settings.getByRole("listbox", { name: "Theme" })).toHaveCount(0);
    await expect(settings.getByText("Unsaved changes")).toBeVisible();
    // The dialog's one-shot transform finishes before measure; later sections keep width.
    const frame = await settings.boundingBox();
    if (!frame) throw new Error("Settings has no dialog frame to measure");
    await openSection(settings, "Layout");
    await settings.getByRole("switch", { name: "Fold the sidebar away in narrow windows" }).click();
    // The edit made in Appearance is still the form's: one Save writes both.
    await expect(settings.getByText("Unsaved changes")).toBeVisible();
    await expect(settings.getByRole("button", { name: "Save", exact: true })).toBeEnabled();
    // The frame keeps one size whichever section is open: switching never makes it jump.
    await expect(settings.locator('.settings-rail-search')).toBeVisible();
    const later = await settings.boundingBox();
    if (!later) throw new Error('Settings frame disappeared');
    expect([later.x, later.y, later.width, later.height].map(Math.round)).toEqual([frame.x, frame.y, frame.width, frame.height].map(Math.round));
    expect(later.y).toBeGreaterThanOrEqual(16);
    expect(later.y + later.height).toBeLessThanOrEqual(720 - 16);
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    const file = readFileSync(configFile, "utf8");
    expect(file).toContain("theme: light");
    expect(file).toContain("autocollapse_sidebar: false");
    // Back where it was, and the value held.
    await openSection(settings, "Appearance");
    await expect(settings.getByRole("button", { name: "Theme", exact: true })).toContainText("Light");
    await settings.getByRole("button", { name: "Close" }).click();
  });

  test("the search narrows the rail and the rows, and Escape clears it", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    const search = settings.getByRole("searchbox", { name: "Search settings" });
    await search.fill("port");
    // Only the section holding a matching row is left in the rail, and it opens by itself.
    await expect(settings.getByRole("tab")).toHaveCount(1);
    await expect(settings.getByRole("tab", { name: "Network and sign-in" })).toHaveAttribute("aria-selected", "true");
    await expect(settings.getByRole("textbox", { name: "Port" })).toBeVisible();
    // The rows it filtered out are still there for the next search, but take no room.
    await expect(settings.getByLabel("Username")).toBeHidden();
    // A word from a section's own name keeps the whole section.
    await search.fill("folders");
    await expect(settings.getByRole("tab", { name: "Folders and access" })).toHaveAttribute("aria-selected", "true");
    await expect(settings.getByLabel("Workspace roots")).toBeVisible();
    await expect(settings.getByLabel("Allowed hosts")).toBeVisible();
    // Nothing matched: it says so.
    await search.fill("zebra");
    await expect(settings.getByRole("tab")).toHaveCount(0);
    await expect(settings.getByText("Nothing matches “zebra”.")).toBeVisible();
    // Escape empties the search rather than closing the dialog.
    await search.press("Escape");
    await expect(search).toHaveValue("");
    await expect(settings).toBeVisible();
    await expect(settings.getByRole("tab", { name: "Folders and access" })).toBeVisible();
    await settings.getByRole("button", { name: "Close" }).click();
  });

  test("a setting that waits for a restart says so from any section", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Network and sign-in");
    await settings.getByLabel("Username").fill("alice");
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText("Saved.", { exact: true })).toBeVisible();
    expect(readFileSync(configFile, "utf8")).toContain("username: alice");
    // The notice is in the bar under both panes: another section still shows it.
    await openSection(settings, "Appearance");
    await expect(settings.getByText("Saved; takes effect after a restart: username.")).toBeVisible();
    await settings.getByRole("button", { name: "Close" }).click();
  });

  test("a harness shows a recognisable mark, and a custom agent uploads and removes its own icon", async ({ page }) => {
    test.setTimeout(60_000);
    const { base, configFile } = ctx as NonNullable<typeof ctx>;

    await page.goto(`${base}/`);
    // The adapter id, not a styled dot keyed by index, decides its mark. Add the
    // known ids under the same real fake adapter, so the selector itself is what loads:
    // its model names remain realistic but no actual credentials or commands are used.
    await page.route("**/api/bootstrap", async (route) => {
      const res = await route.fetch();
      const c = await res.json();
      for (const id of ["pi", "omp", "hermes"]) c.harnesses.push({ ...c.harnesses[0], id, displayName: id });
      await route.fulfill({ response: res, json: c });
    });
    await page.reload();
    await page.locator(".harness-row").click();
    const menu = page.getByRole("listbox", { name: "Harness" });
    await expect(menu.locator(".harness-mark.is-fallback").first()).toBeVisible();
    await expect(menu.locator(".harness-mark img[src='/harness-marks/pi.png']")).toBeVisible();
    await expect(menu.locator(".harness-mark img[src='/harness-marks/omp.png']")).toBeVisible();
    await expect(menu.locator(".harness-mark img[src='/harness-marks/hermes.png']")).toBeVisible();
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "ACP agents");
    await settings.getByRole("button", { name: "Add an ACP agent" }).click();
    // The dialog stays inside the settings card: its steps lead from a tile to the row it adds.
    const picker = page.getByRole("dialog", { name: "Add an ACP agent" });
    await expect(picker).toBeVisible();
    await expect(picker.getByText("Pick an agent awui can start on this machine.")).toBeVisible();
    await expect(picker.getByRole("button", { name: "Gemini CLI" })).toBeVisible();
    await expect(picker.getByRole("button", { name: "Enter manually" })).toBeVisible();
    // The featured tiles sit two to a row at a desktop width, and every name stays on one line.
    const tiles = picker.locator(".acp-tile");
    // Measure after the dialog's entrance has settled: its rise moves every box. Detection
    // then writes its result onto the tiles and the registry list below the grid fills in, so the
    // dialog recenters while they are measured; a row is read only once two reads 200 ms apart agree.
    const settledRow = async (): Promise<{ dy: number; gap: number } | null> => {
      const read = async () => {
        const a = await tiles.nth(0).boundingBox();
        const b = await tiles.nth(1).boundingBox();
        return a && b ? { a, b } : null;
      };
      const first = await read();
      await page.waitForTimeout(200);
      const second = await read();
      if (!first || !second) return null;
      const steady = Math.abs(first.a.y - second.a.y) < 0.5 && Math.abs(first.b.y - second.b.y) < 0.5;
      return steady ? { dy: Math.abs(second.a.y - second.b.y), gap: second.b.x - second.a.x } : null;
    };
    await expect.poll(async () => { const row = await settledRow(); return row && row.gap > 100 ? row.dy : 99; }).toBeLessThan(2);
    const nameLines = await tiles.first().locator(".acp-tile-name").evaluate((el) => {
      const size = parseFloat(getComputedStyle(el).fontSize);
      const range = document.createRange();
      range.selectNodeContents(el);
      return range.getBoundingClientRect().height / size;
    });
    expect(nameLines).toBeLessThanOrEqual(1.6);
    // A tile leads through Identity (its name and a free id) and the Config step to the row.
    await picker.getByRole("button", { name: "Gemini CLI" }).click();
    await picker.getByRole("button", { name: "Continue" }).click();
    await expect(picker.getByLabel("Name")).toHaveValue("Gemini CLI");
    await expect(picker.getByLabel("Id")).toHaveValue("gemini");
    await picker.getByRole("button", { name: "Continue" }).click();
    await expect(picker.getByLabel("Command line")).toHaveValue("gemini --acp");
    await picker.getByRole("button", { name: "Add agent" }).click();
    await expect(picker).not.toBeVisible();
    // A hand-typed agent starts from Enter manually and keeps the command line it was given.
    await settings.getByRole("button", { name: "Add an ACP agent" }).click();
    await expect(picker).toBeVisible();
    await picker.getByRole("button", { name: "Enter manually" }).click();
    await picker.getByLabel("Name").fill("custom");
    await expect(picker.getByLabel("Id")).toHaveValue("custom");
    await picker.getByRole("button", { name: "Continue" }).click();
    const command = `${process.execPath} ${process.cwd()}/tests/fixtures/fake-acp.mjs`;
    await picker.getByLabel("Command line").fill(command);
    await picker.getByRole("button", { name: "Add agent" }).click();
    await expect(picker).not.toBeVisible();
    const agent = settings.locator(".acp-record").last();
    // An added agent reads like the harness rows above it: its Test / Advanced / Remove sit on the head row at the
    // right, inset from the card's edge, and nothing runs out of the card (the long command ellipsises instead).
    const box = await agent.boundingBox();
    const testBtn = await agent.getByRole("button", { name: "Test", exact: true }).boundingBox();
    const remove = await agent.getByRole("button", { name: "Remove custom" }).boundingBox();
    const head = await agent.locator(".acp-record-head").boundingBox();
    expect(box && testBtn && remove && head).toBeTruthy();
    expect(Math.abs(testBtn!.y + testBtn!.height / 2 - (head!.y + head!.height / 2))).toBeLessThan(24);
    expect(box!.x + box!.width - (remove!.x + remove!.width)).toBeGreaterThanOrEqual(10);
    expect(await agent.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await agent.getByRole("button", { name: "Advanced" }).click();
    await expect(agent.getByLabel("ACP agent id")).toHaveValue("custom");
    await expect(agent.getByLabel("ACP agent command")).toHaveValue(command);
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.locator(".settings-foot-state").filter({ hasText: /Saved/ })).toBeVisible();
    // A save applies the list live when the entry is idle: the icon route accepts the
    // saved id without a restart, and the harness menu carries its mark.
    await agent.getByRole("button", { name: "Upload icon for custom" }).setInputFiles({ name: "custom.svg", mimeType: "image/svg+xml", buffer: Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80" viewBox="0 0 120 80"><rect width="120" height="80" fill="#8090a0"/><path d="M30 40h60" stroke="white" stroke-width="10"/></svg>') });
    await expect(agent.locator(".acp-agent-mark")).toHaveAttribute("data-icon-state", "Saved.");
    await expect(agent.locator(".acp-record-head .harness-mark img")).toHaveAttribute("src", /\/api\/harness-marks\/custom\.png\?v=/);
    const icon = await page.request.get(`${base}/api/harness-marks/custom.png`);
    expect(icon.status()).toBe(200);
    expect(icon.headers()['content-type']).toContain('image/png');
    await page.goto(`${base}/`);
    await page.locator(".harness-row").click();
    await expect(page.getByRole("option", { name: "custom" }).locator(".harness-mark img")).toBeVisible();
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const reopened = page.getByRole("dialog", { name: "Settings" });
    await expect(reopened).toBeVisible();
    await openSection(reopened, "ACP agents");
    const savedAgent = reopened.locator(".acp-record").filter({ hasText: "custom" });
    await expect(savedAgent).toBeVisible();
    await savedAgent.getByRole("button", { name: "Advanced" }).click();
    await savedAgent.getByRole("button", { name: "Remove icon for custom" }).click();
    await expect(savedAgent.locator(".acp-record-head .harness-mark.is-fallback")).toBeVisible();
    expect(readFileSync(configFile, "utf8")).toContain("id: custom");
  });
  test("?settings=<section> opens Settings on that section", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/?settings=network`);
    const settings = page.getByRole("dialog", { name: "Settings" });
    await expect(settings).toBeVisible();
    await expect(settings.getByRole("tab", { name: "Network and sign-in" })).toHaveAttribute("aria-selected", "true");
    await expect(settings.getByRole("textbox", { name: "Port" })).toBeVisible();
    // Read once: the query is gone, so a reload does not open it again.
    expect(page.url()).toBe(`${base}/`);
    await settings.getByRole("button", { name: "Close" }).click();
  });

  test("on a phone the rail is a list, and a section opens with a way back", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(`${base}/`);
    // A phone keeps the gear in the drawer.
    await openSettings(page);
    const settings = page.getByRole("dialog", { name: "Settings" });
    // The list first: the sections, and no pane behind them.
    await expect(settings.getByRole("searchbox", { name: "Search settings" })).toBeVisible();
    await expect(settings.getByRole("tab", { name: "Appearance", exact: true })).toBeVisible();
    await expect(settings.getByRole("slider", { name: "Chat text size" })).toBeHidden();
    await settings.getByRole("tab", { name: "Appearance", exact: true }).click();
    // The section, with the way back to the list.
    await expect(settings.getByRole("slider", { name: "Chat text size" })).toBeVisible();
    await expect(settings.getByRole("searchbox", { name: "Search settings" })).toBeHidden();
    await expect(settings.getByRole("button", { name: "Sections" })).toBeVisible();
    // Nothing runs off the side.
    const overflow = await settings.evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(overflow).toBeLessThanOrEqual(0);
    await settings.getByRole("button", { name: "Sections" }).click();
    await expect(settings.getByRole("searchbox", { name: "Search settings" })).toBeVisible();
    await expect(settings.getByRole("slider", { name: "Chat text size" })).toBeHidden();
    // The Save bar is under the list too, so a phone can always save.
    await expect(settings.getByRole("button", { name: "Save", exact: true })).toBeVisible();
  });

  test("on a phone the footer keeps its four words on one line", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(`${base}/?settings=agents`);
    const settings = page.getByRole("dialog", { name: "Settings" });
    await expect(settings).toBeVisible();
    // Something to save is the longest the bar says: the version, "Unsaved changes", Discard and Save.
    await settings.getByRole("switch", { name: "Agents delegate to other agents" }).click();
    await expect(settings.locator(".settings-foot-state")).toHaveText("Unsaved changes");
    const footer = await settings.evaluate((el) => {
      const row = el.querySelector(".settings-bar-row");
      // A line count from the text's own boxes: a wrapped span is still one box, and `awui v{version}` is two
      // text nodes on one line, so count the tops the range draws, not the rects.
      const lines = (part: Element | null) => {
        if (!part) return 0;
        const range = document.createRange();
        range.selectNodeContents(part);
        return new Set([...range.getClientRects()].map((rect) => Math.round(rect.top))).size;
      };
      return {
        lines: [lines(el.querySelector(".settings-version")), lines(el.querySelector(".settings-foot-state"))],
        overflow: row ? row.scrollWidth - row.clientWidth : 1,
      };
    });
    expect(footer.lines).toEqual([1, 1]);
    expect(footer.overflow).toBeLessThanOrEqual(0);
  });

  test("the rail takes the keyboard: Tab reaches it and the arrows move through it", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("searchbox", { name: "Search settings" }).focus();
    await page.keyboard.press("Tab");
    await expect(settings.getByRole("tab", { name: "This device", exact: true })).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(settings.getByRole("tab", { name: "Appearance", exact: true })).toBeFocused();
    await expect(settings.getByRole("tab", { name: "Appearance", exact: true })).toHaveAttribute("aria-selected", "true");
    await expect(settings.getByRole("heading", { name: "Appearance" })).toBeVisible();
    await page.keyboard.press("End");
    // End reaches the rail's last section, whatever it is (the list depends on this server's sections).
    const last = settings.getByRole("tab").last();
    await expect(last).toBeFocused();
    await expect(last).toHaveAttribute("aria-selected", "true");
    await expect(settings.getByRole("heading", { name: (await last.innerText()).trim() })).toBeVisible();
    await page.keyboard.press("ArrowDown");
    await expect(settings.getByRole("tab", { name: "This device", exact: true })).toHaveAttribute("aria-selected", "true");
    await page.keyboard.press("Escape");
    await expect(settings).toBeHidden();
  });
  test("the switch fill follows its thumb, and a segmented press keeps the pill on the chosen box", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Layout");
    const status = settings.getByRole("switch", { name: "Status bar" });
    await expect(status).not.toBeChecked();
    // Off has no accent fill; on fills the track and puts the knob at its mark.
    expect(await status.evaluate((el) => getComputedStyle(el).backgroundSize)).toBe("0% 100%");
    await status.click();
    await expect.poll(() => status.evaluate((el) => getComputedStyle(el).backgroundSize)).toBe("100% 100%");
    await expect.poll(() => status.evaluate((el) => getComputedStyle(el, "::before").transform)).toContain("14");
    await openSection(settings, "Appearance");
    const density = settings.getByRole("group", { name: "Density" });
    const pill = density.locator(".segmented-pill");
    const comfortable = density.getByRole("button", { name: "Comfortable" });
    const compact = density.getByRole("button", { name: "Compact" });
    await compact.scrollIntoViewIfNeeded();
    /** The face as it is laid out: the indicator places it by both edges, so its box is what the two insets make. */
    const measured = () =>
      pill.evaluate((el) => {
        const strip = el.parentElement!.getBoundingClientRect();
        const box = el.getBoundingClientRect();
        return { left: box.left - strip.left, width: box.width };
      });
    /** The button's own layout box, which no press transform touches. */
    const layout = (locator: Locator) => locator.evaluate((el) => ({ left: (el as HTMLElement).offsetLeft, width: (el as HTMLElement).offsetWidth }));
    /** The worst gap between the face's measured box and a button's layout box. */
    const gap = async (locator: Locator) => {
      const m = await measured();
      const l = await layout(locator);
      return Math.max(Math.abs(m.left - l.left), Math.abs(m.width - l.width));
    };
    // The pill sits on the chosen button's own box, in left and in width.
    await expect.poll(() => gap(comfortable)).toBeLessThanOrEqual(1);
    // Pressing the other segment squeezes that button's face only; the pill is not squashed with it.
    await compact.hover();
    await page.mouse.down();
    await expect.poll(() => compact.evaluate((el) => getComputedStyle(el).transform)).not.toBe("none");
    expect(await pill.evaluate((el) => getComputedStyle(el).transform)).toBe("none");
    await page.waitForTimeout(200);
    await expect.poll(() => gap(comfortable)).toBeLessThanOrEqual(1);
    // The click lands while the pressed button is still springing back: the pill must land on Compact's real
    // box, not on a box measured mid-release (that read used to be about 3 % narrow).
    await page.mouse.up();
    await expect(compact).toHaveAttribute("aria-pressed", "true");
    await expect.poll(() => gap(compact)).toBeLessThanOrEqual(1);
    // Reduced motion snaps the pill to the chosen box: no glide to watch, the same geometry at once.
    await page.keyboard.press("Escape");
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await openSection(settings, "Appearance");
    expect(await pill.evaluate((el) => getComputedStyle(el).transitionDuration)).toBe("0s");
    await comfortable.click();
    await expect(comfortable).toHaveAttribute("aria-pressed", "true");
    await expect.poll(() => gap(comfortable)).toBeLessThanOrEqual(1);
    await page.emulateMedia({ reducedMotion: "no-preference" });
  });

  for (const mode of ["Simple bars", "reduced motion"]) {
    test(`the rail snaps in both directions under ${mode}`, async ({ page }) => {
      const { base } = ctx as NonNullable<typeof ctx>;
      await page.goto(`${base}/`);
      await page.getByRole("button", { name: "Settings", exact: true }).click();
      const settings = page.getByRole("dialog", { name: "Settings" });
      const face = settings.locator(".settings-rail-face");
      await expect(face).toBeVisible();
      if (mode === "reduced motion") await page.emulateMedia({ reducedMotion: "reduce" });
      await page.evaluate((fluid) => document.documentElement.toggleAttribute("data-fluid-effects", fluid), mode === "reduced motion");
      for (const name of ["Appearance", "Layout", "Appearance"]) {
        await openSection(settings, name);
        const gaps = await face.evaluate((el) => {
          const row = document.querySelector('.settings-rail-item[aria-selected="true"]')!.getBoundingClientRect();
          const rect = el.getBoundingClientRect();
          return { top: rect.top - row.top, bottom: rect.bottom - row.bottom, animations: el.getAnimations().length };
        });
        expect(gaps.animations).toBe(0);
        expect(gaps.top).toBeCloseTo(0, 0);
        expect(gaps.bottom).toBeCloseTo(0, 0);
      }
    });
  }

  test("the rail's face glides to the open section, and snaps under reduced motion", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    const face = settings.locator(".settings-rail-face");
    const row = (name: string) => settings.getByRole("tab", { name, exact: true });
    await expect(face).toBeVisible();
    // Both boxes in one snapshot: the dialog is still easing in, so two round trips would read it at two instants.
    const onActiveRow = async () => {
      const at = await settings.evaluate(() => {
        const face = document.querySelector(".settings-rail-face")?.getBoundingClientRect();
        const row = document.querySelector('.settings-rail-item[aria-selected="true"]')?.getBoundingClientRect();
        return face && row ? { faceY: Math.round(face.y), rowY: Math.round(row.y), faceH: Math.round(face.height), rowH: Math.round(row.height) } : null;
      });
      return at ? { ...at, gap: at.faceY - at.rowY } : null;
    };
    await expect.poll(async () => (await onActiveRow())?.gap ?? null).toBe(0);
    const [first, device] = [(await onActiveRow())!, row("This device")];
    expect(first.faceH).toBe(first.rowH);
    // Both edges glide on the two tempos a tab underline uses: the edge toward the target leads, the trailing one
    // follows, so a move between equal rows still stretches. Both were measured, not just one edge and a length.
    expect(await face.evaluate((el) => getComputedStyle(el).transitionProperty)).toBe("top, bottom, transform");
    expect(await face.evaluate((el) => [el.style.top, el.style.bottom])).toEqual([expect.stringMatching(/px$/), expect.stringMatching(/px$/)]);
    expect(await face.evaluate((el) => getComputedStyle(el).transitionDuration)).not.toBe("0s");
    // The chosen row gives its own fill to the face and keeps its ink and weight.
    await expect(device).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
    await openSection(settings, "Layout");
    await expect.poll(async () => (await onActiveRow())?.gap ?? null).toBe(0);
    // Reduced motion: the same face, placed with no glide at all.
    await page.emulateMedia({ reducedMotion: "reduce" });
    await openSection(settings, "Appearance");
    expect(await face.evaluate((el) => getComputedStyle(el).transitionDuration)).toBe("0s");
    await expect.poll(async () => (await onActiveRow())?.gap ?? null).toBe(0);
  });

  test("a field's menu opens on the measured popover path, inside its pane, and closes again", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Appearance");
    await settings.getByRole("button", { name: "Theme", exact: true }).click();
    const menu = settings.getByRole("listbox", { name: "Theme" });
    await expect(menu).toBeVisible();
    // The marker and the measured placement the composer's pickers wear: the panel is put where its chip leaves it,
    // not left to the menu's own corner rule.
    await expect(menu).toHaveAttribute("data-morph", "");
    expect(await menu.evaluate((el) => el.style.left)).not.toBe("");
    expect(await menu.evaluate((el) => getComputedStyle(el).animationName)).toBe("none");
    // A list of choices keeps a readable width, and stays inside the pane that owns the field.
    const [box, pane] = [await menu.boundingBox(), await settings.locator(".settings-pane").boundingBox()];
    expect(box!.width).toBeGreaterThanOrEqual(220);
    expect(box!.x).toBeGreaterThanOrEqual(pane!.x);
    expect(box!.x + box!.width).toBeLessThanOrEqual(pane!.x + pane!.width);
    await menu.getByRole("option", { name: "Light", exact: true }).click();
    await expect(menu).toHaveCount(0);
    // A field low in a long, scrolled section: the pane is what clips the menu (and fades its last rows), so the
    // menu ends above that fade, keeps the stylesheet's own cap instead of an inline one, and is not cut off.
    await page.setViewportSize({ width: 900, height: 600 });
    await openSection(settings, "Tool cards");
    const paneEl = settings.locator(".settings-pane");
    await paneEl.evaluate((el) => el.scrollTo(0, el.scrollHeight));
    const backend = settings.getByRole("button", { name: "Tool card source", exact: true });
    await backend.scrollIntoViewIfNeeded();
    await backend.click();
    const low = settings.getByRole("listbox", { name: "Tool card source" });
    await expect(low).toBeVisible();
    const [lowBox, paneBox, fade] = [
      await low.boundingBox(),
      await paneEl.boundingBox(),
      await paneEl.evaluate((el) => Number.parseFloat(getComputedStyle(el).getPropertyValue("--pane-fade"))),
    ];
    expect(fade).toBeGreaterThan(0);
    expect(lowBox!.y + lowBox!.height).toBeLessThanOrEqual(paneBox!.y + paneBox!.height - fade);
    expect(lowBox!.x).toBeGreaterThanOrEqual(paneBox!.x);
    expect(await low.evaluate((el) => el.style.maxWidth)).toBe("");
    expect(lowBox!.width).toBeLessThanOrEqual(360);
    await page.keyboard.press("Escape");
    await expect(low).toHaveCount(0);
  });

  test("a dialog's backdrop wears the shared overlay frost", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await expect(settings).toBeVisible();
    const token = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--glass-blur-overlay").trim());
    expect(token).toBe("6px");
    // The scrim eases its blur in (scrim-in), so the value is read once it has settled.
    await expect.poll(() => settings.evaluate((el) => getComputedStyle(el, "::backdrop").backdropFilter)).toBe(`blur(${token})`);
  });

  // Settings → Agents lists every harness: a grip drags (or ↑/↓ moves) one into a new place, the first one on is where
  // awui starts and says "Default", and a switch turns one off, which takes it out of every menu once saved.
  test("the agent list reorders, sets the default, and turns a harness off, live", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    const rowNames = () => list.getByRole("listitem").evaluateAll((rows) => rows.map((row) => row.getAttribute("data-harness")));
    await page.setViewportSize({ width: 1400, height: 900 });
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await openSection(settings, "Agents");
    const list = settings.getByRole("list", { name: "Agents, in menu order" });
    await expect(list).toBeVisible();
    // An earlier test in this file may have added an ACP agent: only the two fakes' places are this test's.
    const ids = await rowNames();
    expect(ids.slice(0, 2)).toEqual(["fake", "fake-b"]);
    const total = ids.length;
    const firstTwo = async () => (await rowNames()).slice(0, 2);
    await expect(list.getByRole("listitem").first().getByText("Default", { exact: true })).toBeVisible();

    // Drag Fake B's grip above Fake: Fake steps down while it is held, and the drop glides into place.
    const grip = list.getByRole("button", { name: new RegExp(`^Move Fake B, 2 of ${total}`) });
    await expect(grip).toBeEnabled();
    await grip.scrollIntoViewIfNeeded();
    // The section slides in when picked: measure the rows once it has come to rest.
    await expect.poll(() => settings.evaluate((el) => el.getAnimations({ subtree: true }).length)).toBe(0);
    const box = await grip.boundingBox();
    const first = await list.getByRole("listitem").first().boundingBox();
    if (!box || !first) throw new Error("no rows");
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2, first.y + 4, { steps: 10 });
    await expect.poll(async () => (await list.getByRole("listitem").first().boundingBox())?.y ?? 0).toBeGreaterThan(first.y + 20);
    await page.mouse.up();
    await expect.poll(firstTwo).toEqual(["fake-b", "fake"]);
    await expect.poll(() => list.locator(":scope > .agent-row").evaluateAll((rows) => rows.reduce((n, row) => n + row.getAnimations().length, 0))).toBe(0);
    await expect(list.getByRole("listitem").first().getByText("Default", { exact: true })).toBeVisible();

    // ↓ on a grip moves its row back down, and the focus stays on it; the order and focus move at once.
    await list.getByRole("button", { name: new RegExp(`^Move Fake B, 1 of ${total}`) }).focus();
    await page.keyboard.press("ArrowDown");
    await expect.poll(firstTwo).toEqual(["fake", "fake-b"]);
    expect(await list.locator(":scope > .agent-row").evaluateAll((rows) => rows.reduce((n, row) => n + row.getAnimations().length, 0))).toBe(0);
    await expect(list.getByRole("button", { name: new RegExp(`^Move Fake B, 2 of ${total}`) })).toBeFocused();
    await page.keyboard.press("ArrowUp");
    await expect.poll(firstTwo).toEqual(["fake-b", "fake"]);
    expect(await list.locator(":scope > .agent-row").evaluateAll((rows) => rows.reduce((n, row) => n + row.getAnimations().length, 0))).toBe(0);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.keyboard.press("ArrowDown");
    await expect.poll(firstTwo).toEqual(["fake", "fake-b"]);
    expect(await list.locator(":scope > .agent-row").evaluateAll((rows) => rows.reduce((n, row) => n + row.getAnimations().length, 0))).toBe(0);
    await page.emulateMedia({ reducedMotion: undefined });
    await page.keyboard.press("ArrowUp");
    await expect.poll(firstTwo).toEqual(["fake-b", "fake"]);

    // Check again asks the harness now: the icon turns while it runs, and the row keeps its version after.
    const checkAgain = list.getByRole("button", { name: "Check Fake again" });
    await checkAgain.click();
    await expect(checkAgain).not.toHaveAttribute("aria-busy", "true");
    await expect(list.getByRole("listitem").nth(1)).not.toContainText("Not available");
    // The background check's interval is part of the draft, checked before a save.
    const every = settings.getByRole("spinbutton", { name: "Check the agents every so many minutes" });
    await every.fill("5000");
    await expect(settings.getByText("Check the agents every 0–1440 minutes (0 is never).")).toBeVisible();
    await every.fill("30");

    // Off: the row recedes and says so. Everything but Fake B goes off, and the last one on cannot be turned off.
    const others = list.getByRole("listitem").filter({ hasNot: page.getByRole("switch", { name: "Fake B on" }) });
    for (const row of await others.all()) await row.getByRole("switch").click();
    await expect(list.getByRole("listitem").nth(1)).toContainText("Off");
    await expect(list.getByRole("switch", { name: "Fake B on" })).toBeDisabled();

    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.locator(".settings-foot-state").filter({ hasText: /Saved/ })).toBeVisible();
    // Read as data: an earlier test in this file may have left config.yml in YAML's flow style.
    const saved = parseYaml(readFileSync(configFile, "utf8")) as { harnesses?: { order?: string[]; disabled?: string[]; check_minutes?: number } };
    expect(saved.harnesses?.order?.slice(0, 2)).toEqual(["fake-b", "fake"]);
    expect(saved.harnesses?.disabled).toContain("fake");
    expect(saved.harnesses?.disabled).not.toContain("fake-b");
    expect(saved.harnesses?.check_minutes).toBe(30);
    await page.keyboard.press("Escape");
    await expect(settings).toBeHidden();

    // The page stands on Fake B at once, and the sidebar no longer offers Fake: with one harness on, its title is
    // that harness, with no menu to open. A fresh page starts there too.
    const sidebar = page.getByRole("complementary", { name: "Sessions" });
    await expect(sidebar.locator(".harness-row-name").first()).toHaveText("Fake B");
    await expect(sidebar.getByRole("button", { name: /^Harness: / })).toHaveCount(0);
    await page.reload();
    await expect(page.getByRole("complementary", { name: "Sessions" }).locator(".harness-row-name").first()).toHaveText("Fake B");

    // The way back: every one on, the default order.
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await openSection(settings, "Agents");
    for (const row of await others.all()) await row.getByRole("switch").click();
    await settings.getByRole("button", { name: "Use the default order" }).click();
    await expect.poll(rowNames).toEqual(ids);
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.locator(".settings-foot-state").filter({ hasText: /Saved/ })).toBeVisible();
    const after = parseYaml(readFileSync(configFile, "utf8")) as { harnesses?: { order?: string[]; disabled?: string[] } };
    expect(after.harnesses?.order).toBeUndefined();
    expect(after.harnesses?.disabled).toBeUndefined();
  });
});

// The Awui harness's providers have their own Save beside the form's, so the server here has it registered: a
// result from one footer must never wear on the other.
test.describe("the two Save faces in Settings", () => {
  let ctx: { server: ChildProcess; configFile: string; base: string } | null = null;

  test.beforeAll(async () => {
    ctx = await startServer(undefined, false, PORT + 6, "fake,fake-b,awui");
  });

  test.afterAll(async () => {
    if (!ctx || ctx.server.exitCode !== null) return;
    const exited = new Promise((r) => ctx?.server.once("exit", r));
    ctx.server.kill("SIGTERM");
    await exited;
  });

  test("a failed form save never shows on the Awui providers' Save", async ({ page }) => {
    const { base } = ctx as NonNullable<typeof ctx>;
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.route("**/api/settings", (route) =>
      route.request().method() === "PUT"
        ? route.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ error: "The settings file could not be written." }) })
        : route.continue(),
    );
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    const openSection = (name: string) => settings.getByRole("tab", { name, exact: true }).click();
    await openSection("Appearance");
    await settings.getByRole("group", { name: "Chat width" }).getByRole("button", { name: "Wide", exact: true }).click();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByRole("button", { name: "Couldn't save", exact: true })).toBeVisible();
    // The other footer never ran, so it is the plain, enabled Save — not a red "Couldn't save" over a form it never
    // touched, and not a "Saving…" held by the other footer's attempt.
    await openSection("Awui harness");
    const awuiSave = settings.getByRole("button", { name: "Save", exact: true });
    await expect(awuiSave).toBeVisible();
    await expect(awuiSave).toBeEnabled();
    await expect(awuiSave).not.toHaveClass(/is-failed/);
    await expect(settings.getByRole("button", { name: "Couldn't save", exact: true })).toHaveCount(0);
    // And the reverse: an Awui failure is cleared by editing a provider, not left on the button.
    await page.unroute("**/api/settings");
    await page.route("**/api/awui/settings", (route) =>
      route.request().method() === "PUT"
        ? route.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ error: "The models file could not be written." }) })
        : route.continue(),
    );
    await awuiSave.click();
    const awuiFailed = settings.getByRole("button", { name: "Couldn't save", exact: true });
    await expect(awuiFailed).toBeVisible();
    await expect(settings.locator(".settings-foot-state")).toHaveText("Couldn't save.");
    await settings.getByRole("button", { name: "Add provider" }).click();
    await settings.getByLabel("Provider name").fill("litellm");
    await expect(settings.getByRole("button", { name: "Save", exact: true })).toBeEnabled();
    await expect(settings.locator(".settings-foot-state")).toHaveText("");
    await page.unroute("**/api/awui/settings");
    await settings.getByRole("button", { name: "Close" }).click();
  });
});

// A built-in harness's launch (command, arguments, its own variables) opens under its row in Settings → Agents. The
// server here registers OpenCode, which takes a command and variables but no per-chat arguments (it is not installed,
// so its row says so; its launch is still editable).
test.describe("a harness's launch in Settings", () => {
  let ctx: { server: ChildProcess; configFile: string; base: string } | null = null;

  test.beforeAll(async () => {
    ctx = await startServer(undefined, false, PORT + 4, "fake,opencode,codex");
  });

  test.afterAll(async () => {
    if (!ctx || ctx.server.exitCode !== null) return;
    const exited = new Promise((r) => ctx?.server.once("exit", r));
    ctx.server.kill("SIGTERM");
    await exited;
  });

  test("its command and a masked variable save to config.yml, wait for a restart, and the value is never shown again", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    await page.setViewportSize({ width: 1400, height: 900 });
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("tab", { name: "Agents", exact: true }).click();
    const list = settings.getByRole("list", { name: "Agents, in menu order" });
    await expect.poll(() => settings.evaluate((el) => el.getAnimations({ subtree: true }).length)).toBe(0);
    // Fake is not a program awui launches: only OpenCode's and Codex's rows offer their launch.
    await expect(list.getByRole("button", { name: /launch settings$/ })).toHaveCount(2);
    const toggle = list.getByRole("button", { name: "OpenCode launch settings" });
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-expanded", "true");
    const command = list.getByRole("textbox", { name: "OpenCode command" });
    await expect(command).toBeVisible();
    await expect(list.getByRole("textbox", { name: "OpenCode arguments" })).toHaveCount(0);
    await command.fill("~/bin/opencode-dev");
    await list.getByRole("button", { name: "Add a variable" }).click();
    await list.getByRole("textbox", { name: "Variable 1 name" }).fill("OPENCODE_CONFIG");
    const value = list.getByLabel("Variable 1 value");
    await expect(value).toHaveAttribute("type", "password");
    await value.fill("/srv/opencode.json");

    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText(/takes effect after a restart: agent commands and environments/)).toBeVisible();
    const saved = parseYaml(readFileSync(configFile, "utf8")) as { harnesses?: { opencode?: unknown } };
    expect(saved.harnesses?.opencode).toEqual({ command: "~/bin/opencode-dev", env: { OPENCODE_CONFIG: "/srv/opencode.json" } });

    // Read back: the name, a masked empty field that says a value is set, and no value in the page.
    await expect(list.getByLabel("Variable 1 value")).toHaveValue("");
    await expect(list.getByLabel("Variable 1 value")).toHaveAttribute("placeholder", "Set (type to change)");
    expect(await page.content()).not.toContain("/srv/opencode.json");

    // Removing the variable and clearing the command leaves no block behind.
    await list.getByRole("button", { name: "Remove OPENCODE_CONFIG" }).click();
    await command.fill("");
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect.poll(() => (parseYaml(readFileSync(configFile, "utf8")) as { harnesses?: { opencode?: unknown } } | null)?.harnesses?.opencode).toBeUndefined();
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-expanded", "false");
  });

  test("an instance adds with its folder, renames keeping it, waits for a restart, and removes with its launch", async ({ page }) => {
    const { base, configFile } = ctx as NonNullable<typeof ctx>;
    const instances = () => (parseYaml(readFileSync(configFile, "utf8")) as { harnesses?: { instances?: unknown } } | null)?.harnesses?.instances;
    await page.setViewportSize({ width: 1400, height: 900 });
    await page.goto(`${base}/`);
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const settings = page.getByRole("dialog", { name: "Settings" });
    await settings.getByRole("tab", { name: "Agents", exact: true }).click();
    const form = settings.getByRole("group", { name: "Add an instance" });
    // Codex is the only built-in here an instance can copy; OpenCode runs one shared server and takes none.
    await expect(form.getByRole("button", { name: "Harness to copy" })).toContainText("Codex");
    const add = form.getByRole("button", { name: "Add an instance" });
    await form.getByRole("textbox", { name: "New instance name" }).fill("Codex (side)");
    await expect(add).toBeDisabled();
    await form.getByRole("textbox", { name: "New instance folder" }).fill("~/.codex-side");
    await add.click();
    const rows = settings.getByRole("list", { name: "Instances" });
    await expect(rows.getByRole("textbox", { name: "Instance 1 name" })).toHaveValue("Codex (side)");
    await expect(rows).toContainText("codex-side");

    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect(settings.getByText(/takes effect after a restart: .*agent instances/)).toBeVisible();
    expect(instances()).toEqual([{ id: "codex-side", of: "codex", name: "Codex (side)", env: { CODEX_HOME: "~/.codex-side" } }]);
    expect(await page.content()).not.toContain("~/.codex-side");

    await rows.getByRole("textbox", { name: "Instance 1 name" }).fill("Codex (spare)");
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect.poll(instances).toEqual([{ id: "codex-side", of: "codex", name: "Codex (spare)", env: { CODEX_HOME: "~/.codex-side" } }]);

    await rows.getByRole("button", { name: "Remove Codex (spare)" }).click();
    await expect(settings.getByRole("list", { name: "Instances" })).toHaveCount(0);
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await expect.poll(instances).toBeUndefined();
  });
});
