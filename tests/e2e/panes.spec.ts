// Every pane beside the chat is a column of the chat's row, sized from its own inner edge as the sidebar is from
// its outer one: a drag, the arrow keys, a reset, and the width kept for the next visit. The GitHub panel is one
// of those panes, never a dialog over the conversation.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { openChat, openContext, signInAndOpen } from "./helpers.js";

const width = (locator: Locator) => locator.evaluate((el) => (el as HTMLElement).offsetWidth);

async function drag(page: Page, handle: Locator, dx: number) {
  // The pane can still be sliding in an ancestor when its own animations
  // have ended. Wait for a stable handle that actually receives the pointer.
  await handle.hover();
  const box = await handle.boundingBox();
  if (!box) throw new Error("no handle");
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
  await expect(reader).toBeVisible();
  await expect.poll(() => reader.evaluate((el) => el.getAnimations().length)).toBe(0);
  await expect.poll(async () => Math.round((await reader.boundingBox())?.width ?? 0)).toBeGreaterThan(300);
  const start = await width(reader);
  const mainStart = await width(main);
  // offsetWidth is the ResizeObserver's face width (never a sprung bounding box); read it before pointer capture.
  await expect(handle).toHaveAttribute("aria-valuenow", String(start));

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
  // Escape in Context yields the shared slot to the parked work, without destroying the GitHub view.
  await button.click();
  await expect(pane).toHaveCount(0);
  await button.click();
  await expect(pane).toBeVisible();
  await page.getByRole("button", { name: /^Show chat context/ }).click();
  await expect(pane).not.toBeVisible();
  await page.getByRole("button", { name: "Close chat context", exact: true }).focus();
  await page.keyboard.press("Escape");
  await expect(pane).toBeVisible();
});

test("every work pane is inset in one rounded face with a fixed head and a scrolling body", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await openChat(page);
  for (const [button, region, closeName] of [["GitHub and pull requests", /^GitHub for /, "Close GitHub panel"]] as const) {
    await page.getByRole("button", { name: button, exact: true }).click();
    const pane = page.getByRole("region", { name: region });
    await expect(pane).toBeVisible();
    await expect.poll(() => pane.evaluate((el) => el.getAnimations({ subtree: true }).length)).toBe(0);
    await page.getByRole("button", { name: "Refresh GitHub status", exact: true }).waitFor({ state: "visible" });
    const dimensions = await pane.locator("xpath=..").evaluate((face) => {
      const target = face.querySelector("header") as HTMLElement;
      const slot = face.parentElement as HTMLElement;
      const work = (slot.closest(".context-work") as HTMLElement).getBoundingClientRect();
      const outer = slot.getBoundingClientRect();
      const inner = face.getBoundingClientRect();
      const head = target;
      const controls = [...head.querySelectorAll<HTMLElement>("button")].map((button) => button.getBoundingClientRect().height);
      const style = getComputedStyle(face);
      const main = (slot.parentElement?.querySelector("[data-pane=main]") as HTMLElement).getBoundingClientRect();
      return { work, main, outer, inner, head: head.getBoundingClientRect(), controls, radius: style.borderTopLeftRadius, pad: style.padding };
    });
    expect(dimensions.outer.x - dimensions.main.right).toBeCloseTo(12, -1);
    expect(dimensions.outer.y - dimensions.work.y).toBe(12);
    // No hidden Context remains below a short card or after closing: the chat reclaims the entire slot.
    await expect(page.locator(".context-panel.is-expanded")).toHaveCount(0);
    expect(dimensions.inner.x - dimensions.outer.x).toBe(0);
    expect(dimensions.work.bottom - dimensions.outer.bottom).toBeCloseTo(12, 1);
    expect(dimensions.inner.x).toBe(dimensions.outer.x);
    expect(dimensions.radius).toBe("16px");
    expect(dimensions.head.height).toBeGreaterThanOrEqual(57);
    expect(dimensions.controls.every((height) => height === 32)).toBe(true);
    expect(dimensions.pad).toBe("12px");
    if (button === "GitHub and pull requests") {
      // Terminal and GitHub share one workspace slot, not one work family's remount.
      await pane.getByRole("button", { name: "Close GitHub panel", exact: true }).click();
      await expect(pane).toHaveCount(0);
      await page.getByRole("button", { name: "Terminal", exact: true }).click();
      await expect(pane).toHaveCount(0);
    } else {
      await pane.getByRole("button", { name: closeName, exact: true }).click();
    }
  }
});

test.describe("a work phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

test("a work pane keeps its own controls and full-width presentation on a phone", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  // Project tools fold into ⋯ on touch screens; their menu stays outside the clipped face.
  await page.getByRole("button", { name: "Chat actions", exact: true }).click();
  await page.getByRole("menuitem", { name: "GitHub and pull requests", exact: true }).click();
  const pane = page.getByRole("region", { name: /^GitHub for / });
  await expect(pane).toBeVisible();
  await expect.poll(async () => (await pane.boundingBox())?.x ?? -1).toBe(0);
  const box = await pane.boundingBox();
  expect(Math.round(box?.width ?? 0)).toBe(390);
  expect(Math.abs(box?.x ?? 0)).toBeLessThan(1);
  await pane.getByRole("button", { name: "Close GitHub panel", exact: true }).click();
  await expect(pane).toHaveCount(0);
  await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
});
});

test("the newest work pane wins when three minima cannot share the available row", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await openChat(page);
  await page.getByRole("button", { name: "GitHub and pull requests", exact: true }).click();
  await page.getByRole("button", { name: "Read a project document", exact: true }).click();
  await page.getByRole("button", { name: "Open a chat beside", exact: true }).click();
  const terminal = page.getByRole("button", { name: "Terminal", exact: true });
  await page.getByRole("button", { name: "GitHub and pull requests", exact: true }).click();
  // Deliberately replace that work in its own slot with Terminal; do not toggle it twice.
  await terminal.click();
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  await page.setViewportSize({ width: 1100, height: 900 });
  // At 1056px actual split width two minima and their 36px gutters fit. They share the row.
  await expect(page.getByRole("region", { name: "Project document" })).toBeVisible();
  await expect(page.getByRole("region", { name: "Chat beside" })).toHaveCount(0);
  const terminalPane = page.getByRole("region", { name: /^Terminal for / });
  await expect(terminalPane).toBeVisible();
  // Actually close terminal at 1100. GitHub uses that same slot; opening it afterwards is explicit.
  await terminalPane.getByRole("button", { name: "Close terminal", exact: true }).click();
  await page.getByRole("button", { name: "GitHub and pull requests", exact: true }).click();
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  const document = page.getByRole("region", { name: "Project document" });
  await expect(document).toBeVisible();
  await document.getByRole("button", { name: "Close document", exact: true }).click();
  await page.setViewportSize({ width: 1600, height: 900 });
  await expect(page.getByRole("region", { name: "Project document" })).toHaveCount(0);
  await expect(page.locator(".document-pane-slot")).toHaveCount(0);
  await page.getByRole("button", { name: "Read a project document", exact: true }).evaluate((button) => { if ((button as HTMLButtonElement).getAttribute("aria-pressed") !== "true") (button as HTMLButtonElement).click(); });
  await expect(page.getByRole("region", { name: "Project document" })).toBeVisible();
  // A previously opened side chat yields to the work partner. Close that mounted chat, not an absent one.
  const sideClose = page.getByRole("button", { name: "Close the chat beside", exact: true });
  if (await sideClose.count()) await sideClose.click();
  await expect(page.locator(".side-slot-presence")).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Project document" })).toBeVisible();
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  // GitHub is active now, so Terminal is a real reopening and the newest slot action.
  await page.getByRole("button", { name: "GitHub and pull requests", exact: true }).click();
  await expect(page.getByRole("region", { name: /^GitHub for / })).toBeVisible();
  await terminal.click();
  // Its existing PTY remains: no test double-toggle opens/closes Terminal while restoring width.
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  await expect(page.getByRole("region", { name: "Project document" })).toBeVisible();
});

test("the Active work detail resizes from its inner edge", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await openChat(page);
  await openContext(page);
  const panel = page.locator(".context-panel.is-expanded");
  const handle = panel.getByRole("separator", { name: "Resize the context panel", exact: true });
  await expect(handle).toBeVisible();
  await expect.poll(async () => (await panel.evaluate((el) => el.getAnimations().length)) === 0 && (await width(panel))).toBeGreaterThan(200);
  // The fold's own width transition must be over before the drag is measured.
  await page.waitForTimeout(250);
  const before = await width(panel);
  await drag(page, handle, -100);
  await expect.poll(() => width(panel)).toBeGreaterThan(before + 90);
  // Close removes the whole column, its handle and the reserved width; there is no collapsed rail.
  await panel.getByRole("button", { name: "Close chat context", exact: true }).click();
  await expect(handle).toHaveCount(0);
  await expect(page.locator(".context-panel")).toHaveCount(0);
  const main = await page.locator('[data-pane="main"]').boundingBox();
  const row = await page.locator(".context-work").boundingBox();
  expect(main?.width).toBe(row?.width);
});
