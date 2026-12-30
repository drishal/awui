// The model picker's panel: rows in columns, one highlight that follows the pointer and the keys, a strip of filters that
// narrows the list without moving the panel, and an arrival that pours out of the chip.
import { expect, test, type Page } from "@playwright/test";
import { openChat, signInAndOpen } from "./helpers.js";

const open = async (page: Page) => {
  await page.getByTestId("model-picker").click();
  const panel = page.getByRole("dialog", { name: "Choose a model" });
  await expect(panel).toBeVisible();
  await expect(panel).not.toHaveAttribute("data-pouring");
  await panel.evaluate(async (el) => { await Promise.all(el.getAnimations({ subtree: true }).map((a) => a.finished.catch(() => undefined))); });
  return panel;
};

test("every row keeps the same columns, and one highlight follows the keys and the pointer", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const panel = await open(page);
  const lefts = await panel.getByRole("option").evaluateAll((rows) => rows.map((row) => ["model-mark", "model-name"].map((part) => Math.round(row.querySelector(`.${part}`)!.getBoundingClientRect().left))));
  expect(lefts.length).toBeGreaterThan(3);
  expect(new Set(lefts.map((l) => l.join())).size).toBe(1);
  const rights = await panel.locator(".model-tag").evaluateAll((tags) => tags.map((tag) => Math.round(tag.getBoundingClientRect().right)));
  expect(new Set(rights).size).toBe(1);
  // Nothing is kept free after the facts: only the vision mark's own column and the row's padding follow the level.
  const edge = await panel.getByRole("option").first().evaluate((row) => Math.round(row.getBoundingClientRect().right));
  expect(edge - rights[0]!).toBeLessThanOrEqual(44);
  const heights = await panel.getByRole("option").evaluateAll((rows) => rows.map((row) => Math.round(row.getBoundingClientRect().height)));
  expect(new Set(heights).size, "a row is one line").toBe(1);

  const search = panel.getByRole("combobox", { name: "Search models" });
  /** How far the highlight's box is from the active row's. */
  const off = () => panel.evaluate((el) => {
    const row = document.getElementById(el.querySelector("[role=combobox]")!.getAttribute("aria-activedescendant")!)!.getBoundingClientRect();
    const face = el.querySelector(".model-face")!.getBoundingClientRect();
    return Math.abs(row.top - face.top) + Math.abs(row.height - face.height);
  });
  await expect.poll(off).toBeLessThan(1);
  await search.press("PageUp");
  await search.press("ArrowDown");
  await expect.poll(off).toBeLessThan(1);
  await panel.getByRole("option").nth(3).hover();
  await expect.poll(off).toBeLessThan(1);
  await expect(panel.getByRole("option").nth(3)).toHaveClass(/is-active/);
  // The strip under the list says that row's whole key.
  await expect(panel.locator(".model-foot")).toContainText((await panel.getByRole("option").nth(3).getAttribute("data-model"))!);
});

test("a provider filter narrows the list in place, and a search outside it offers the rest", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const panel = await open(page);
  const strip = panel.getByRole("group", { name: "Show models from" });
  const all = strip.getByRole("button", { name: /^All / });
  await expect(all).toHaveAttribute("aria-pressed", "true");
  const total = await panel.getByRole("option").count();
  const size = await panel.boundingBox();

  const provider = strip.getByRole("button").last();
  const name = (await provider.textContent())!.replace(/ \d+$/, "");
  await provider.click();
  await expect(provider).toHaveAttribute("aria-pressed", "true");
  await expect(panel.getByRole("group", { name, exact: true })).toBeVisible();
  expect(await panel.getByRole("option").count()).toBeLessThan(total);
  // The panel stays as it was: only the rows changed.
  expect(await panel.boundingBox()).toEqual(size);

  const search = panel.getByRole("combobox", { name: "Search models" });
  await search.fill("Fake Echo");
  await panel.getByRole("button", { name: "Search all models" }).click();
  await expect(all).toHaveAttribute("aria-pressed", "true");
  await expect(panel.getByRole("option", { name: /Fake Echo/ })).toBeVisible();
  await expect(panel.locator(".model-hit").first()).toHaveText("Fake Echo");
  await expect(search).toBeFocused();

  // The keys reach the strip, and move along it.
  await search.press("Tab");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(all).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(all).toHaveAttribute("aria-pressed", "false");
  await expect(strip.locator('[aria-pressed="true"]')).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(panel).toHaveCount(0);
  // Another visit starts on everything.
  await open(page);
  await expect(all).toHaveAttribute("aria-pressed", "true");
});

test("a plain mouse reaches every filter: the wheel turns the strip, and a button at each end pages it", async ({ page }) => {
  // More providers than fit, on the start screen's own list only.
  await page.route(/\/api\/harnesses\/[^/]+\/models/, async (route) => {
    const answer = await route.fetch();
    const body = await answer.json() as { models: Array<Record<string, unknown>> };
    const more = ["commandcode", "openrouter", "mistral", "google", "anthropic", "deepseek", "moonshot"].map((provider) => ({ ...body.models[1], key: `${provider}/one`, provider, id: "one", name: `One of ${provider}` }));
    await route.fulfill({ response: answer, json: { ...body, models: [...body.models, ...more] } });
  });
  await signInAndOpen(page);
  const panel = await open(page);
  const strip = panel.getByRole("group", { name: "Show models from" });
  const [first, last] = [strip.getByRole("button").first(), strip.getByRole("button").last()];
  const [back, on] = [panel.getByRole("button", { name: "Earlier filters" }), panel.getByRole("button", { name: "More filters" })];
  await expect(back).toBeHidden();
  await expect(on).toBeVisible();
  await expect(last).not.toBeInViewport({ ratio: 1 });

  const size = (await panel.boundingBox())!;
  await strip.hover();
  await page.mouse.wheel(0, 120);
  await expect(back).toBeVisible();
  // One at each end of the row, level with the filters.
  const [left, right, chip] = [(await back.boundingBox())!, (await on.boundingBox())!, (await first.boundingBox())!];
  expect(left.x - size.x).toBeCloseTo(size.x + size.width - right.x - right.width, 0);
  expect(left.x - size.x).toBeLessThan(8);
  expect(left.y + left.height / 2).toBeCloseTo(chip.y + chip.height / 2, 0);
  await expect(first).not.toBeInViewport({ ratio: 1 });
  for (let i = 0; i < 8; i++) await page.mouse.wheel(0, 120);
  await expect(on).toBeHidden();
  await expect(last).toBeInViewport({ ratio: 1 });

  // The buttons page it back and on, and the search keeps the keyboard.
  await expect(async () => { if (await back.isVisible()) await back.click(); await expect(back).toBeHidden({ timeout: 1200 }); }).toPass();
  await expect(first).toBeInViewport({ ratio: 1 });
  await expect(panel.getByRole("combobox", { name: "Search models" })).toBeFocused();
  await expect(async () => { if (await on.isVisible()) await on.click(); await expect(on).toBeHidden({ timeout: 1200 }); }).toPass();
  await last.click();
  await expect(last).toHaveAttribute("aria-pressed", "true");
  expect(await panel.boundingBox()).toEqual(size);
});

test("the panel pours out of its chip, and is simply there with reduced motion", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const chip = page.getByTestId("model-picker");
  // Every frame's surface, from the first: it must begin at the chip and end at the panel.
  await page.evaluate(() => {
    const seen: Array<{ width: number; height: number }> = [];
    (window as unknown as { seen: typeof seen }).seen = seen;
    const look = () => {
      const shell = document.querySelector<HTMLElement>(".model-panel[data-pouring] > .model-shell");
      if (shell) seen.push({ width: shell.offsetWidth, height: shell.offsetHeight });
      requestAnimationFrame(look);
    };
    look();
  });
  const from = (await chip.boundingBox())!;
  const panel = await open(page);
  const to = (await panel.boundingBox())!;
  const seen = await page.evaluate(() => (window as unknown as { seen: Array<{ width: number; height: number }> }).seen);
  expect(seen.length).toBeGreaterThan(3);
  expect(seen[0]!.height).toBeLessThan(to.height / 2);
  expect(seen[0]!.height).toBeGreaterThanOrEqual(Math.floor(from.height));
  expect(Math.abs(seen.at(-1)!.height - to.height)).toBeLessThanOrEqual(3);
  // Never far past the panel it is becoming.
  expect(Math.max(...seen.map((s) => s.width))).toBeLessThanOrEqual(to.width + 14);
  // At rest the words are whole and the panel wears its own face.
  expect(await panel.locator(".model-body").evaluate((el) => [getComputedStyle(el).clipPath, getComputedStyle(el).opacity])).toEqual(["none", "1"]);
  await page.keyboard.press("Escape");
  await expect(panel).toHaveCount(0);

  await page.emulateMedia({ reducedMotion: "reduce" });
  await chip.click();
  expect(await panel.getAttribute("data-pouring")).toBeNull();
  expect(await panel.locator(".model-body").evaluate((el) => getComputedStyle(el).opacity)).toBe("1");
});

test("opened while the composer is still growing, the panel has the pane's room and lands on its own size", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  // The composer clips its controls while it travels to a new height; a menu measured inside that clip came out 120 px tall.
  const card = page.locator(".composer-card");
  await page.getByRole("textbox", { name: "Message" }).fill("one\ntwo\nthree\nfour\nfive");
  await expect(card).toHaveClass(/is-morphing/);
  await page.getByTestId("model-picker").click();
  await page.getByRole("combobox", { name: "Search models" }).fill("glm");
  const panel = page.getByRole("dialog", { name: "Choose a model" });
  await expect(panel).not.toHaveAttribute("data-pouring");
  expect((await panel.boundingBox())!.height).toBeGreaterThan(300);
  await panel.getByRole("option", { name: /GLM-5\.3-Flash/ }).click();
  await expect(page.getByTestId("model-picker")).toHaveAccessibleName(/GLM-5\.3-Flash/);
});
