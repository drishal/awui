import { expect, test } from "@playwright/test";
import { newChat, sendAndWait, signInAndOpen } from "./helpers.js";

test("the context figure beside Send stays on one line", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "hello");
  const ring = page.getByTestId("context-ring").first();
  const height = await ring.locator(".context-pct").evaluate((el) => el.getBoundingClientRect().height / Number.parseFloat(getComputedStyle(el).fontSize));
  expect(height).toBeLessThan(2);
});
