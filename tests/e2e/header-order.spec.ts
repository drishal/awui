// The chat header's icons drag into any order, step by Alt+Shift+arrow, keep the order for the next visit, and go
// back to the default from the palette. A click that is not a drag still presses the icon.
import { expect, test, type Page } from "@playwright/test";
import { openChat, signInAndOpen } from "./helpers.js";

/** The header icons' accessible names, left to right as drawn (what a person sees, not the DOM order). */
async function drawnOrder(page: Page): Promise<string[]> {
  return page.locator(".chat-header .head-tool").evaluateAll((slots) =>
    slots
      .filter((slot) => (slot as HTMLElement).offsetWidth > 0)
      .map((slot) => ({ left: slot.getBoundingClientRect().left, name: slot.querySelector("button")?.getAttribute("aria-label") ?? "" }))
      .sort((a, b) => a.left - b.left)
      .map((slot) => slot.name.replace(/ chat context.*$/, " chat context")),
  );
}

async function settled(page: Page) {
  await expect.poll(() => page.locator(".chat-header .head-tool").evaluateAll((slots) => slots.reduce((n, s) => n + s.getAnimations().length, 0))).toBe(0);
}

test("the header's icons drag into a new order, move by key, persist, and reset", async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  await signInAndOpen(page);
  await page.evaluate(() => localStorage.removeItem("awui.headerOrder"));
  await openChat(page);
  await expect(page.getByRole("button", { name: "Chat actions", exact: true })).toBeVisible();
  const defaults = await drawnOrder(page);
  expect(defaults.slice(0, 3)).toEqual(["Read a project document", "Terminal", "GitHub and pull requests"]);
  expect(defaults.at(-1)).toBe("Chat actions");

  // Drag Chat actions (⋯) to the front: the icons it passes step aside while it is held.
  const menu = page.getByRole("button", { name: "Chat actions", exact: true });
  const doc = page.getByRole("button", { name: "Read a project document", exact: true });
  const from = await menu.boundingBox();
  const to = await doc.boundingBox();
  if (!from || !to) throw new Error("no icons");
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + 2, from.y + from.height / 2, { steps: 12 });
  // Mid-drag the document icon has stepped right, and the lifted ⋯ is drawn over it.
  await expect.poll(async () => (await doc.boundingBox())?.x ?? 0).toBeGreaterThan(to.x + 20);
  await page.mouse.up();
  await settled(page);
  expect(await drawnOrder(page)).toEqual(["Chat actions", ...defaults.slice(0, -1)]);
  // The release was a drop, not a click: the menu stays shut.
  await expect(menu).toHaveAttribute("aria-expanded", "false");

  // A plain click still presses the icon it lands on.
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await expect(page.getByRole("button", { name: "Terminal", exact: true })).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await expect(page.getByRole("button", { name: "Terminal", exact: true })).toHaveAttribute("aria-pressed", "false");

  // Alt+Shift+→ moves the focused icon one place right, and the focus stays on it. Keyboard movement is instant,
  // rather than sweeping the whole row through a new order:
  await page.getByRole("button", { name: "Commands", exact: true }).focus();
  await page.keyboard.press("Alt+Shift+ArrowRight");
  // Press feedback on an unrelated icon is not a reorder. Only the row's own FLIP glides are in scope here.
  expect(await page.locator(".head-tools > .head-tool").evaluateAll((slots) => slots.reduce((n, s) => n + s.getAnimations().length, 0))).toBe(0);
  await settled(page);
  const keyed = await drawnOrder(page);
  expect(keyed.at(-1)).toBe("Commands");
  await expect(page.getByRole("button", { name: "Commands", exact: true })).toBeFocused();

  // The order is the browser's: a reload draws it again.
  await page.reload();
  await expect(page.getByRole("button", { name: "Chat actions", exact: true })).toBeVisible();
  expect(await drawnOrder(page)).toEqual(keyed);

  // The palette offers the way back once something has moved, and only then.
  await page.getByRole("button", { name: "Commands", exact: true }).click();
  await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("reset the header");
  await page.getByRole("option", { name: /Reset the header's icon order/ }).click();
  await settled(page);
  expect(await drawnOrder(page)).toEqual(defaults);
  await page.getByRole("button", { name: "Commands", exact: true }).click();
  await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("reset the header");
  await expect(page.getByRole("option", { name: /Reset the header's icon order/ })).toHaveCount(0);
});
