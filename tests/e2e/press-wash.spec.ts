// GRO-56 Phase 6: the press wash — ripple.ts's ink restyled as a small local wash on the named dock
// controls under fluid effects, today's scale ripple in Simple mode, nothing under reduced motion, and the
// sheen sweep moving from pointer press to keyboard focus only.
import { expect, test, type Page } from "@playwright/test";
import { openChat, signInAndOpen } from "./helpers.js";

const WASH_HOST = ".pill-trigger";

async function pressAndHold(page: Page, host: ReturnType<Page["locator"]>) {
  await host.scrollIntoViewIfNeeded();
  const box = await host.boundingBox();
  if (!box) throw new Error("no bounding box");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
}

test("press wash: transform none and a radial background on pointerdown", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const host = page.locator(WASH_HOST).first();
  await expect(host).toBeVisible();
  await pressAndHold(page, host);
  const ripple = host.locator(".ripple").first();
  await expect(ripple).toBeAttached();
  const transform = await ripple.evaluate((el) => getComputedStyle(el).transform);
  expect(transform).toBe("none");
  const bg = await ripple.evaluate((el) => getComputedStyle(el).backgroundImage);
  expect(bg).toContain("radial-gradient");
  await page.mouse.up();
});

test.describe("reduced motion", () => {
  test.use({ reducedMotion: "reduce" });

  test("press wash: no ripple is spawned", async ({ page }) => {
    await signInAndOpen(page);
    await openChat(page);
    const host = page.locator(WASH_HOST).first();
    await expect(host).toBeVisible();
    await pressAndHold(page, host);
    await expect(host.locator(".ripple")).toHaveCount(0);
    await page.mouse.up();
  });
});

test("simple mode: today's scale ripple runs", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const host = page.locator(WASH_HOST).first();
  await expect(host).toBeVisible();
  await page.evaluate(() => document.documentElement.removeAttribute("data-fluid-effects"));
  await pressAndHold(page, host);
  const ripple = host.locator(".ripple").first();
  await expect(ripple).toBeAttached();
  const animationName = await ripple.evaluate((el) => getComputedStyle(el).animationName);
  expect(animationName).toBe("ripple-grow");
  const transform = await ripple.evaluate((el) => getComputedStyle(el).transform);
  expect(transform).not.toBe("none");
  await page.mouse.up();
  await page.evaluate(() => document.documentElement.setAttribute("data-fluid-effects", ""));
});

test("sheen: none on active, sheen-sweep on focus-visible", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const host = page.locator(WASH_HOST).first();
  await expect(host).toBeVisible();

  // Pointer press: the wash replaces the sheen sweep.
  await pressAndHold(page, host);
  const activeName = await host.evaluate((el) => getComputedStyle(el, "::after").animationName);
  expect(activeName).toBe("none");
  await page.mouse.up();
  await page.keyboard.press("Escape");

  // Keyboard focus, not element.focus(), so :focus-visible applies and the sweep still runs.
  await host.evaluate((el: HTMLElement) => el.blur());
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  // If tab order missed the host, a keyboard-modality focus() still matches :focus-visible in Chromium.
  if (!(await host.evaluate((el) => el.matches(":focus-visible")))) {
    await page.keyboard.down("Tab");
    await host.evaluate((el: HTMLElement) => el.focus());
    await page.keyboard.up("Tab");
  }
  await expect.poll(() => host.evaluate((el) => (el.matches(":focus-visible") ? getComputedStyle(el, "::after").animationName : ""))).toBe("sheen-sweep");
});
