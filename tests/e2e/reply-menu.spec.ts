import { expect, test } from "@playwright/test";
import { newChat, sendAndWait, signInAndOpen } from "./helpers.js";

// The ⋯ list on a reply's action row.

test("a reply's ⋯ list is as wide as its items and Escape closes it", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "hello");
  const button = page.getByRole("button", { name: "More actions for this reply" }).last();
  await button.click();
  const list = page.getByRole("menu", { name: "More actions for this reply" });
  await expect(list).toBeVisible();
  if (process.env.AWUI_SCREENSHOTS) await page.waitForTimeout(500).then(() => page.screenshot({ path: `${process.env.AWUI_SCREENSHOTS}/reply-menu.png` }));
  const box = (await list.boundingBox())!;
  expect(box.width).toBeLessThan(320);
  // Focus is still on the button, as after any click.
  await page.keyboard.press("Escape");
  await expect(list).toBeHidden();
  await expect(button).toBeFocused();
});
