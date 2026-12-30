import { expect, test } from "@playwright/test";
import { signInAndOpen, newChat, sendAndWait, openContext } from "./helpers.js";
test("context scroller shows a painted scrim only after scrolling, never a mask", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 600 });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "subagents");
  await sendAndWait(page, "bgjob");

  await openContext(page);
  const panel = page.getByRole("complementary", { name: "Chat context" });
  await expect(panel.getByRole("heading", { name: "Background jobs" })).toBeVisible({ timeout: 15_000 });

  const scroller = panel.locator(".context-scroller");
  await expect(scroller).toBeVisible();

  // Absent at rest: the first card is not dimmed before the panel has scrolled.
  await expect(scroller.locator(".context-scrim")).toHaveCount(0);
  expect(await scroller.evaluate((el) => (el as HTMLElement).scrollTop)).toBe(0);
  await expect(scroller).toHaveCSS("mask-image", "none");

  // Make the scroller overflow, then scroll it.
  await scroller.evaluate((el) => {
    const node = el as HTMLElement;
    node.style.maxHeight = "120px";
    node.scrollTop = 40;
    node.dispatchEvent(new Event("scroll"));
  });

  await expect(scroller.locator(".context-scrim")).toHaveCount(1);
  await expect(scroller).toHaveCSS("mask-image", "none");

  // The scrim is a painted fade, not an opaque cover: it must not eat pointer events.
  const scrim = scroller.locator(".context-scrim");
  await expect(scrim).toHaveCSS("pointer-events", "none");

  // A top-row action must remain hittable, not covered by an opaque fade or clipped by a mask.
  // Scroll back to the top of the content so the first row sits under the scrim area, then
  // confirm the row's button is the element at its own center.
  await scroller.evaluate((el) => {
    const node = el as HTMLElement;
    node.scrollTop = 1;
    node.dispatchEvent(new Event("scroll"));
  });
  await expect(scroller.locator(".context-scrim")).toHaveCount(1);
  const firstButton = panel.getByRole("button", { name: /Agents and lineage|Background jobs|Context and usage/ }).first();
  await expect(firstButton).toBeVisible();
  const hit = await firstButton.evaluate((el) => {
    const r = el.getBoundingClientRect();
    const x = r.left + r.width / 2;
    const y = r.top + Math.min(r.height / 2, 10);
    const top = document.elementFromPoint(x, y);
    return !!top && (top === el || el.contains(top));
  });
  expect(hit).toBe(true);
});


test("closing the context column reveals the parked terminal on desktop", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "subagents");
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  await openContext(page);
  await expect(page.getByRole("complementary", { name: "Chat context" })).toBeVisible();
  await expect(page.getByRole("region", { name: /^Terminal for / })).not.toBeVisible();
  await expect(page.locator(".work-panel-slot")).toBeHidden();
  await expect(page.locator('[data-pane="main"]')).toHaveJSProperty("clientWidth", await page.locator(".context-work").evaluate((row) => (row as HTMLElement).clientWidth - document.querySelector<HTMLElement>(".context-panel-host")!.clientWidth));
  // Close clears the saved Context choice and restores the shared work slot.
  await page.getByRole("button", { name: "Close chat context", exact: true }).click();
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  await expect(page.getByRole("button", { name: "Terminal", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect.poll(() => page.evaluate(() => localStorage.getItem("awui.context.open"))).toBe("false");
  // The choice can also be inverted from the header; a work pane is still mounted behind it.
  await page.getByRole("button", { name: /^Show chat context/ }).click();
  await expect(page.getByRole("region", { name: /^Terminal for / })).not.toBeVisible();
  await page.getByRole("button", { name: "Close chat context", exact: true }).focus();
  await page.getByRole("button", { name: /^Hide chat context/ }).click();
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  await expect(page.getByRole("button", { name: "Terminal", exact: true })).toHaveAttribute("aria-pressed", "true");
});

test("the desktop gate reserves context once without shrinking the conversation below its minimum", async ({ page }) => {
  // 1280 - 520 sidebar = 760px for the main; 760 - 280 Context - 24 gutter = 456px for chat.
  await page.setViewportSize({ width: 1280, height: 800 });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "subagents");
  await openContext(page);
  await expect(page.getByRole("complementary", { name: "Chat context" })).toBeVisible();
  await page.locator(".app").evaluate((el) => { el.style.setProperty("--sidebar-w", "520px"); });
  await expect(page.locator(".context-work")).toHaveJSProperty("clientWidth", 760);
  // Terminal activates the shared work slot but preserves the open Context choice.
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  await expect(page.locator('[data-pane="main"]')).toBeVisible();
  await expect(page.locator(".context-work")).toHaveAttribute("data-main-min", "760");
  await page.getByRole("button", { name: "Close terminal", exact: true }).click();
  await expect(page.getByRole("complementary", { name: "Chat context" })).toBeVisible();
  // Its 256px face plus 24px of gutter is 280: 760 - 280 = 480, reserved exactly once.
  await expect(page.locator('[data-pane="main"]')).toHaveJSProperty("clientWidth", 480);
  await expect(page.locator(".context-work")).toHaveAttribute("data-main-min", "480");
});

test("an explicit file opening takes the work slot instead of living behind Context", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "subagents");
  await openContext(page);
  await page.getByRole("button", { name: "Commands", exact: true }).click();
  await page.getByRole("option", { name: "Open a file…", exact: true }).click();
  await expect(page.getByRole("region", { name: "File", exact: true })).toBeVisible();
  await expect(page.getByRole("complementary", { name: "Chat context" })).not.toBeVisible();
});
