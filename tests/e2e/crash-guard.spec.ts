import { expect, test } from "@playwright/test";
import { newChat, sendAndWait, signInAndOpen } from "./helpers.js";

// A broken part of the page is drawn as a card in its own place; everything around it keeps working.

test("a dialog whose code is gone from the server offers a reload and leaves the chat usable", async ({ page }) => {
  // What a tab open across an awui update meets: the old build's file names answer 404.
  await page.route(/\/assets\/SettingsDialog-[^/]+\.js/, (route) => route.fulfill({ status: 404, body: "" }));
  await signInAndOpen(page);
  await newChat(page);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const card = page.getByRole("alert").filter({ hasText: "awui was updated" });
  await expect(card).toBeVisible();
  await expect(page.getByRole("complementary", { name: "Sessions" })).toBeVisible();
  await sendAndWait(page, "still here");
  if (process.env.AWUI_SCREENSHOTS) await page.screenshot({ path: `${process.env.AWUI_SCREENSHOTS}/crash-floating.png` });
  await page.unrouteAll();
  await card.getByRole("button", { name: "Reload page" }).click();
  await expect(card).toBeHidden();
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Settings" })).toBeVisible();
});

test("a turn that cannot be drawn keeps the other turns, the composer and the sidebar", async ({ page }) => {
  // A prompt with an image that is not one, as an adapter bug would send it, in the first turn only.
  await page.addInitScript(() => {
    interface Item { kind?: string; text?: unknown; images?: unknown }
    const parse = JSON.parse;
    JSON.parse = (...args: Parameters<typeof JSON.parse>) => {
      const value = parse(...args) as { items?: Item[]; snapshot?: { items?: Item[] } } | null;
      const items = value?.items ?? value?.snapshot?.items;
      const prompt = Array.isArray(items) ? items.find((item) => item.kind === "user" && item.text === "break this one") : undefined;
      if (prompt) prompt.images = [null];
      return value;
    };
  });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "break this one");
  await sendAndWait(page, "a second turn");
  await page.reload();
  const card = page.getByRole("alert").filter({ hasText: "This turn could not be drawn" });
  await expect(card).toHaveCount(1);
  await expect(page.getByTestId("user-prompt").filter({ hasText: "a second turn" })).toBeVisible();
  if (process.env.AWUI_SCREENSHOTS) await page.screenshot({ path: `${process.env.AWUI_SCREENSHOTS}/crash-inline.png` });
  await sendAndWait(page, "a third turn");
  await expect(page.getByTestId("answer").last()).toBeVisible();
});
