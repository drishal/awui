// Motion exposure: measure real native DOM/CSS, not a smoothened static mock.
import { expect, test } from "@playwright/test";
import { newChat, openChat, send, showSidebar, signInAndOpen } from "./helpers.js";

test("context and effort water are present then stop when reduced motion wins", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("model-picker").click();
  await page.getByRole("button", { name: "Compare models", exact: true }).click();
  await page.keyboard.press("Escape");
  await page.getByTestId("thinking-picker").click();
  await expect(page.getByRole("dialog", { name: "Thinking effort" })).toBeVisible();
  await expect(page.locator(".effort-wash")).toHaveCSS("animation-name", "effort-water-tide");
  await page.screenshot({ path: "/tmp/awui-effort-water-desktop.png"});
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.locator(".composer-config-chip").click();
  await expect(page.getByRole("dialog", { name: "Chat settings", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Thinking: low", exact: true }).click();
  await expect(page.locator(".effort-body")).toBeVisible();
  await page.locator(".effort-body").screenshot({ path: "/tmp/awui-effort-water-phone.png"});
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Close", exact: true }).click();
  await page.getByTestId("context-ring").click();
  const cap = page.getByTestId("context-capacity");
  // The chip's popover is a narrow meter: the plain bar with the one shared CSS edge, never a second SVG.
  await expect(cap.locator(".capacity-bar.fluid-fill")).toBeVisible();
  await expect(cap.locator(".capillary")).toHaveCount(0);
  expect(await cap.locator(".capacity-bar").evaluate(el => getComputedStyle(el, "::after").display)).not.toBe("none");
  await page.screenshot({ path: "/tmp/awui-context-liquid-desktop.png"});
  await page.getByTestId("usage-more").click();
  await expect(page.locator(".usage-details .capillary-depth-water")).toHaveCSS("animation-name", "liquid-depth");
  await page.locator(".usage-details .usage-hero").screenshot({ path: "/tmp/awui-context-liquid-full.png"});
  await page.getByRole("button", { name: "Close", exact: true }).first().click();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByTestId("context-ring").click();
  await expect(cap.locator(".capacity-bar.fluid-fill")).toBeVisible();
  await page.getByTestId("context-ring").focus();
  await expect(page.getByRole("dialog", { name: "Context and usage", exact: true })).toBeVisible();
  // The phone sheet is the same narrow bar: the CSS edge, and no SVG wash outside the full view.
  await expect(cap.locator(".capacity-bar.fluid-fill")).toBeVisible();
  await expect(cap.locator(".capillary")).toHaveCount(0);
  expect(await cap.locator(".capacity-bar").evaluate(el => getComputedStyle(el, "::after").display)).not.toBe("none");
  await expect(cap.getByRole("button", { name: "Simple bars", exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await showSidebar(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("dialog", { name: "Settings", exact: true }).getByRole("tab", { name: "Appearance", exact: true }).click();
  const motionRow = page.locator('[data-settings-row="motion"]');
  await motionRow.getByRole("button", { name: "Simple bars", exact: true }).click();
  await page.keyboard.press("Escape");
  await expect(cap.locator(".capillary")).toHaveCount(0);
  await expect(cap.locator(".capacity-bar.is-liquid-bar")).toHaveCount(0);
  expect(await page.locator(".capacity-switch").count()).toBe(0);
  expect(await page.evaluate(() => document.documentElement.hasAttribute("data-fluid-effects"))).toBe(false);
  await page.reload({ waitUntil: "domcontentloaded" });
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.getByTestId("context-ring").click();
  await expect(page.getByTestId("context-capacity").locator(".capillary")).toHaveCount(0);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await showSidebar(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("dialog", { name: "Settings", exact: true }).getByRole("tab", { name: "Appearance", exact: true }).click();
  await motionRow.getByRole("button", { name: "Liquid", exact: true }).click();
  expect(await page.evaluate(() => document.documentElement.hasAttribute("data-fluid-effects"))).toBe(true);
});

test("meter supplies fraction-based real values independent of the kinetic skin", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signInAndOpen(page);
  await openChat(page);
  // The SVG hero is the chip's full view; the popover's narrow bar takes the CSS edge.
  await page.getByTestId("context-ring").click();
  await page.getByTestId("usage-more").click();
  const track = page.locator(".usage-details .capillary");
  await expect(track).toBeVisible();
  const clip = await track.locator('clipPath[id*="-channel"] rect').boundingBox();
  const root = await track.boundingBox();
  expect(clip && root ? clip.width / root.width : 0).toBeGreaterThan(0.06);
  expect(clip && root ? clip.width / root.width : 0).toBeLessThan(0.12);
  expect(await track.evaluate(el => getComputedStyle(el).pointerEvents)).toBe("auto");
});

test("the ring and the capacity bar read one palette, and the liquid edges obey the one switch", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const ring = page.getByTestId("context-ring");
  await ring.click();
  const bar = page.getByTestId("context-capacity").locator(".capacity-bar");
  await expect(bar).toBeVisible();
  // One class, one palette: the slices and the ring's arcs are the same colours in the same order.
  const slices = await bar.locator("span:not(.is-free)").evaluateAll(els => els.map(el => getComputedStyle(el).backgroundColor));
  const arcs = await ring.locator(".context-arc").evaluateAll(els => els.map(el => getComputedStyle(el).stroke));
  expect(slices.length).toBeGreaterThan(0);
  expect(arcs.slice(0, slices.length)).toEqual(slices);
  // Liquid on: the edge on the bar and the bead on the ring's arc are drawn.
  const meniscus = ring.locator(".context-meniscus");
  await expect(meniscus).toHaveCount(1);
  expect(await bar.evaluate(el => getComputedStyle(el, "::after").display)).not.toBe("none");
  expect(await meniscus.evaluate(el => getComputedStyle(el).display)).not.toBe("none");
  // Simple bars: the decoration is gone, while the slices, the arc, and the numbers stay.
  const motionRow = page.locator('[data-settings-row="motion"]');
  const pickMotion = async (name: string) => {
    await showSidebar(page);
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await page.getByRole("dialog", { name: "Settings", exact: true }).getByRole("tab", { name: "Appearance", exact: true }).click();
    await motionRow.getByRole("button", { name, exact: true }).click();
    await page.keyboard.press("Escape");
  };
  await page.keyboard.press("Escape");
  await pickMotion("Simple bars");
  await ring.click();
  await expect(bar.locator("span").first()).toBeVisible();
  await expect(ring.locator(".context-arc").first()).toBeVisible();
  expect(await bar.evaluate(el => getComputedStyle(el, "::after").display)).toBe("none");
  expect(await meniscus.evaluate(el => getComputedStyle(el).display)).toBe("none");
  // Liquid back on, with reduced motion: the switch says yes, the decoration is still not drawn.
  await page.keyboard.press("Escape");
  await pickMotion("Liquid");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await ring.click();
  expect(await bar.evaluate(el => getComputedStyle(el, "::after").display)).toBe("none");
  expect(await meniscus.evaluate(el => getComputedStyle(el).display)).toBe("none");
});

test("narrow meters take the one shared fill class, and only the hero draws an SVG", async ({ page }) => {
  await page.route("**/api/limits**", route => route.fulfill({
    json: {
      accounts: [{ id: "claude", source: "claude", provider: "anthropic", plan: "max", limited: false, at: Date.now(), windows: [{ label: "5 hours", used: 0.42, resetsAt: Date.now() + 3_600_000 }] }],
      errors: [],
    },
  }));
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "e2eprogress");
  const meter = page.getByTestId("test-meter").first();
  const fill = meter.locator(".test-meter-fill");
  await expect(fill).toHaveClass(/fluid-fill/);
  await expect(meter.locator("svg")).toHaveCount(0);
  expect(await fill.evaluate(el => getComputedStyle(el, "::after").display)).not.toBe("none");
  // The plan-limit bars take the same class, and no SVG of their own.
  await page.getByRole("button", { name: /^Usage/ }).click();
  const limits = page.getByRole("dialog", { name: "Usage" }).locator(".usage-limits");
  await expect(limits.locator(".limits-fill").first()).toHaveClass(/fluid-fill/);
  await expect(limits.locator("svg")).toHaveCount(0);
  // Let the run settle before the test ends, so its row is not left live for the next one.
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
});
