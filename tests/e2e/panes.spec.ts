// Every pane beside the chat is a column of the chat's row, sized from its own inner edge as the sidebar is from
// its outer one: a drag, the arrow keys, a reset, and the width kept for the next visit. The GitHub panel is one
// of those panes, never a dialog over the conversation.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { openChat, signInAndOpen } from "./helpers.js";

const width = (locator: Locator) => locator.evaluate((el) => (el as HTMLElement).offsetWidth);

async function drag(page: Page, handle: Locator, dx: number) {
  const box = await handle.boundingBox();
  if (!box) throw new Error("no handle");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + dx, box.y + box.height / 2, { steps: 6 });
  await page.mouse.up();
}

test("a pane beside the chat drags, steps by key, resets, and keeps its width", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await openChat(page);
  await page.evaluate(() => localStorage.removeItem("awui.paneWidths"));
  const main = page.locator('[data-pane="main"]');
  await page.getByRole("button", { name: "Read a project document", exact: true }).click();
  const reader = page.getByRole("region", { name: "Project document" });
  await expect(reader).toBeVisible();
  const handle = reader.getByRole("separator", { name: "Resize the document", exact: true });
  // Wait out the pane's arrival before measuring.
  await expect.poll(() => reader.evaluate((el) => el.getAnimations().length)).toBe(0);
  const start = await width(reader);
  const mainStart = await width(main);

  // The handle is on the pane's left edge: dragging it left widens the pane and the chat gives up the same room.
  await drag(page, handle, -150);
  await expect.poll(() => width(reader)).toBeGreaterThan(start + 140);
  expect(Math.abs((await width(main)) - (mainStart - ((await width(reader)) - start)))).toBeLessThanOrEqual(2);
  const dragged = await width(reader);

  // The chat always keeps a readable column, however far the handle goes.
  await drag(page, handle, -2000);
  await expect.poll(() => width(main)).toBeGreaterThanOrEqual(358);

  await handle.focus();
  await page.keyboard.press("Home");
  await expect.poll(() => width(reader)).toBe(300);
  await page.keyboard.press("ArrowLeft");
  await expect.poll(() => width(reader)).toBe(316);
  await page.keyboard.press("ArrowRight");
  await expect.poll(() => width(reader)).toBe(300);

  await page.keyboard.press("ArrowLeft");
  await page.reload();
  await page.getByRole("button", { name: "Read a project document", exact: true }).click();
  await expect.poll(() => width(page.getByRole("region", { name: "Project document" }))).toBe(316);

  // A double-click goes back to the default share of the room.
  await page.getByRole("separator", { name: "Resize the document", exact: true }).dblclick();
  await expect.poll(() => width(page.getByRole("region", { name: "Project document" }))).toBe(start);
  expect(dragged).not.toBe(start);
});

test("the GitHub panel is a resizable pane beside the chat, not a dialog", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await openChat(page);
  const button = page.getByRole("button", { name: "GitHub and pull requests", exact: true });
  await button.click();
  const pane = page.getByRole("region", { name: /^GitHub for / });
  await expect(pane).toBeVisible();
  await expect(button).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  // The conversation stays usable beside it.
  await expect(page.locator('[data-pane="main"]').getByRole("textbox", { name: "Message" })).toBeEditable();
  const slot = page.locator(".work-panel-slot");
  await expect.poll(() => slot.evaluate((el) => el.getAnimations().length)).toBe(0);
  const before = await width(slot);
  await drag(page, page.getByRole("separator", { name: "Resize the GitHub panel", exact: true }), -120);
  await expect.poll(() => width(slot)).toBeGreaterThan(before + 110);
  // The header button closes what it opened, and Escape from the pane does too.
  await button.click();
  await expect(pane).toHaveCount(0);
  await button.click();
  await expect(pane).toBeVisible();
  await pane.getByRole("button", { name: "Refresh GitHub status" }).focus();
  await page.keyboard.press("Escape");
  await expect(pane).toHaveCount(0);
});

test("the Active work detail resizes from its inner edge", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await openChat(page);
  const panel = page.getByRole("complementary", { name: "Chat context" });
  const expand = panel.getByRole("button", { name: "Expand context panel", exact: true });
  if (await expand.count()) await expand.click();
  const handle = panel.getByRole("separator", { name: "Resize the context panel", exact: true });
  await expect(handle).toBeVisible();
  await expect.poll(async () => (await panel.evaluate((el) => el.getAnimations().length)) === 0 && (await width(panel))).toBeGreaterThan(200);
  // The fold's own width transition must be over before the drag is measured.
  await page.waitForTimeout(250);
  const before = await width(panel);
  await drag(page, handle, -100);
  await expect.poll(() => width(panel)).toBeGreaterThan(before + 90);
  // Folded, it is the 40px rail again and has nothing to drag.
  await panel.getByRole("button", { name: "Collapse context panel", exact: true }).click();
  await expect(handle).toHaveCount(0);
  await expect.poll(() => width(panel)).toBe(40);
});
