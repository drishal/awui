// The Material-style ink ripple: a circle that grows from the press point.
// GRO-56 Phase 6's press wash was dropped; this asserts the restored ripple.
import { expect, test, type Page } from "@playwright/test";
import { openChat, signInAndOpen } from "./helpers.js";

const HOST = ".pill-trigger";

async function pressAndHold(page: Page, host: ReturnType<Page["locator"]>) {
  await host.scrollIntoViewIfNeeded();
  const box = await host.boundingBox();
  if (!box) throw new Error("no bounding box");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  return box;
}

async function ink(ripple: ReturnType<Page["locator"]>) {
  return ripple.evaluate((el) => {
    const s = getComputedStyle(el);
    return {
      animationName: s.animationName,
      transform: s.transform,
      backgroundImage: s.backgroundImage,
      borderRadius: s.borderRadius,
      width: parseFloat(el.style.width),
      height: parseFloat(el.style.height),
      left: parseFloat(el.style.left),
      top: parseFloat(el.style.top),
    };
  });
}

test("material ripple: a circle grows from the press point under fluid effects", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const host = page.locator(HOST).first();
  await expect(host).toBeVisible();
  const box = await pressAndHold(page, host);
  const ripple = host.locator(".ripple").first();
  await expect(ripple).toBeAttached();
  const got = await ink(ripple);
  expect(got.animationName).toBe("ripple-grow");
  expect(got.transform).not.toBe("none");
  expect(got.backgroundImage).toBe("none");
  expect(got.width).toBe(got.height);
  expect(got.width).toBeGreaterThan(0);
  // A circle: the ink is square and every corner uses the same non-zero radius (CSS is 50%).
  const radii = got.borderRadius.split(/[\s/]+/).filter(Boolean);
  expect(radii.length).toBeGreaterThan(0);
  expect(new Set(radii).size).toBe(1);
  expect(parseFloat(radii[0]!)).toBeGreaterThan(0);
  const cx = got.left + got.width / 2;
  const cy = got.top + got.height / 2;
  expect(cx).toBeCloseTo(box.width / 2, 1);
  expect(cy).toBeCloseTo(box.height / 2, 1);
  await page.mouse.up();
});

test.describe("reduced motion", () => {
  test.use({ reducedMotion: "reduce" });

  test("material ripple: no ripple is spawned", async ({ page }) => {
    await signInAndOpen(page);
    await openChat(page);
    const host = page.locator(HOST).first();
    await expect(host).toBeVisible();
    await pressAndHold(page, host);
    await expect(host.locator(".ripple")).toHaveCount(0);
    await page.mouse.up();
  });
});

test("simple mode: the same scale ripple runs", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const host = page.locator(HOST).first();
  await expect(host).toBeVisible();
  await page.evaluate(() => document.documentElement.removeAttribute("data-fluid-effects"));
  const box = await pressAndHold(page, host);
  const ripple = host.locator(".ripple").first();
  await expect(ripple).toBeAttached();
  const got = await ink(ripple);
  expect(got.animationName).toBe("ripple-grow");
  expect(got.transform).not.toBe("none");
  expect(got.backgroundImage).toBe("none");
  const cx = got.left + got.width / 2;
  expect(cx).toBeCloseTo(box.width / 2, 1);
  await page.mouse.up();
  await page.evaluate(() => document.documentElement.setAttribute("data-fluid-effects", ""));
});

test("sheen-sweep runs on active and on focus-visible", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const host = page.locator(HOST).first();
  await expect(host).toBeVisible();

  await pressAndHold(page, host);
  const activeName = await host.evaluate((el) => getComputedStyle(el, "::after").animationName);
  expect(activeName).toBe("sheen-sweep");
  await page.mouse.up();
  await page.keyboard.press("Escape");

  // Keyboard focus, not element.focus(), so :focus-visible applies.
  await host.evaluate((el: HTMLElement) => el.blur());
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  if (!(await host.evaluate((el) => el.matches(":focus-visible")))) {
    await page.keyboard.down("Tab");
    await host.evaluate((el: HTMLElement) => el.focus());
    await page.keyboard.up("Tab");
  }
  await expect.poll(() => host.evaluate((el) => (el.matches(":focus-visible") ? getComputedStyle(el, "::after").animationName : ""))).toBe("sheen-sweep");
});
