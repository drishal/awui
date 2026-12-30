// Every pane beside the chat is a column of the chat's row, sized from its own inner edge as the sidebar is from
// its outer one: a drag, the arrow keys, a reset, and the width kept for the next visit. The GitHub panel is one
// of those panes, never a dialog over the conversation.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { openChat, openContext, signInAndOpen } from "./helpers.js";

const width = (locator: Locator) => locator.evaluate((el) => (el as HTMLElement).offsetWidth);

/** A project tool from the chat menu, where the header folds it once two panes squeeze the chat. */
async function fromMenu(page: Page, name: string) {
  await page.getByRole("button", { name: "Chat actions", exact: true }).click();
  await page.getByRole("menuitem", { name, exact: true }).click();
}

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
  // The split's own box, its divider included: what the handle sizes and saves.
  const slot = page.locator(".document-pane-slot");
  const handle = reader.getByRole("separator", { name: "Resize the document", exact: true });
  // Wait out the pane's arrival before measuring.
  await expect(reader).toBeVisible();
  await expect.poll(() => slot.evaluate((el) => el.getAnimations({ subtree: true }).length)).toBe(0);
  await expect.poll(async () => Math.round((await reader.boundingBox())?.width ?? 0)).toBeGreaterThan(300);
  const start = await width(slot);
  const mainStart = await width(main);
  // offsetWidth is the ResizeObserver's face width (never a sprung bounding box); read it before pointer capture.
  await expect(handle).toHaveAttribute("aria-valuenow", String(start));

  // The handle is on the pane's left edge: dragging it left widens the pane and the chat gives up the same room.
  await drag(page, handle, -150);
  await expect.poll(() => width(slot)).toBeGreaterThan(start + 140);
  expect(Math.abs((await width(main)) - (mainStart - ((await width(slot)) - start)))).toBeLessThanOrEqual(2);
  const dragged = await width(slot);

  // The chat always keeps a readable column, however far the handle goes.
  await drag(page, handle, -2000);
  await expect.poll(() => width(main)).toBeGreaterThanOrEqual(358);

  await handle.focus();
  await page.keyboard.press("Home");
  await expect.poll(() => width(slot)).toBe(300);
  await page.keyboard.press("ArrowLeft");
  await expect.poll(() => width(slot)).toBe(316);
  await page.keyboard.press("ArrowRight");
  await expect.poll(() => width(slot)).toBe(300);

  await page.keyboard.press("ArrowLeft");
  await page.reload();
  await page.getByRole("button", { name: "Read a project document", exact: true }).click();
  await expect.poll(() => width(slot)).toBe(316);

  // A double-click goes back to the default share of the room.
  await page.getByRole("separator", { name: "Resize the document", exact: true }).dblclick();
  await expect.poll(() => width(slot)).toBe(start);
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

test("every pane beside the chat is a flush split whose head is level with the window's first row", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await openChat(page);
  const split = page.locator(".main-split");
  // The strip is there only while another chat is open; either way it, or the header, is the first row.
  const firstRow = page.locator(".main > .tab-strip, .main > .chat-header").first();
  for (const [button, region, closeName] of [["GitHub and pull requests", /^GitHub for /, "Close GitHub panel"], ["Terminal", /^Terminal for /, "Close terminal"], ["Read a project document", "Project document", "Close document"]] as const) {
    await page.getByRole("button", { name: button, exact: true }).click();
    const pane = page.getByRole("region", { name: region });
    await expect(pane).toBeVisible();
    // Out from the pane's edge on the spring, then flush: right against the page, and as tall as the window's row.
    await expect.poll(async () => { const [row, at] = [await split.boundingBox(), await pane.boundingBox()]; return row && at ? [at.y - row.y, row.y + row.height - at.y - at.height, row.x + row.width - at.x - at.width] : null; }).toEqual([0, 0, 0]);
    const main = (await page.locator("main.main").boundingBox())!;
    expect((await pane.boundingBox())!.x - main.x - main.width).toBe(1);
    const head = pane.locator("header").first();
    const [first, own] = [(await firstRow.boundingBox())!, (await head.boundingBox())!];
    expect([own.y, own.height]).toEqual([first.y, first.height]);
    expect(await head.locator("button").evaluateAll((all) => all.map((el) => el.getBoundingClientRect().height))).toEqual(expect.arrayContaining([32]));
    expect(await pane.evaluate((el) => getComputedStyle(el).borderTopLeftRadius)).toBe("0px");
    await pane.getByRole("button", { name: closeName, exact: true }).click();
    await expect(pane).toHaveCount(0);
  }
});

test("a chat squeezed by two panes keeps its header inside its own half, its project tools in the chat menu", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 860 });
  await signInAndOpen(page);
  await openChat(page);
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await page.getByRole("button", { name: "Read a project document", exact: true }).click();
  await expect(page.getByRole("region", { name: "Project document" })).toBeVisible();
  const header = page.locator(".main > .chat-header");
  await expect.poll(async () => (await header.boundingBox())!.width).toBeLessThan(480);
  await expect(header.getByRole("button", { name: "Terminal", exact: true })).toBeHidden();
  const past = () => header.evaluate((el) => Math.max(...Array.from(el.querySelectorAll("button"), (b) => b.getBoundingClientRect().right)) - el.getBoundingClientRect().right);
  await expect.poll(past).toBeLessThanOrEqual(0);
  await fromMenu(page, "GitHub and pull requests");
  await expect(page.getByRole("region", { name: /^GitHub for / })).toBeVisible();
  await page.getByRole("button", { name: "Close document", exact: true }).click();
  await expect(header.getByRole("button", { name: "Terminal", exact: true })).toBeVisible();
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
  await page.getByRole("button", { name: "GitHub and pull requests", exact: true }).click();
  // Deliberately replace that work in its own slot with Terminal; do not toggle it twice. Two panes squeeze the
  // chat, so its project tools are in the chat menu.
  await fromMenu(page, "Terminal");
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  await page.setViewportSize({ width: 1100, height: 900 });
  // At 1056px actual split width the two minima fit. They share the row.
  await expect(page.getByRole("region", { name: "Project document" })).toBeVisible();
  await expect(page.getByRole("region", { name: "Chat beside" })).toHaveCount(0);
  const terminalPane = page.getByRole("region", { name: /^Terminal for / });
  await expect(terminalPane).toBeVisible();
  // Actually close terminal at 1100. GitHub uses that same slot; opening it afterwards is explicit.
  await terminalPane.getByRole("button", { name: "Close terminal", exact: true }).click();
  await page.getByRole("button", { name: "GitHub and pull requests", exact: true }).click();
  await page.setViewportSize({ width: 1600, height: 900 });
  await fromMenu(page, "Terminal");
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
  await fromMenu(page, "GitHub and pull requests");
  await expect(page.getByRole("region", { name: /^GitHub for / })).toBeVisible();
  await fromMenu(page, "Terminal");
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
