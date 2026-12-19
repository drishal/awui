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
