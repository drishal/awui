// The glass rim (GRO-56 Phase 2): the dock family's and menus' top-only lip is the --glass-rim, drawn as two
// inset layers (the top edge light plus the fainter leading-edge light), and the tool card keeps its hairline
// ring and draws the rim after it.
import { expect, test, type Page } from "@playwright/test";
import { newChat, sendAndWait, signInAndOpen } from "./helpers.js";

/** Count inset box-shadow layers. Computed shadows use rgb() colours, so we cannot split on commas. */
async function insetCount(page: Page, selector: string, pseudo: string): Promise<number> {
  return page.locator(selector).first().evaluate((el, pseudo) => {
    const cs = pseudo ? getComputedStyle(el, pseudo) : getComputedStyle(el);
    return (cs.boxShadow.match(/\binset\b/g) ?? []).length;
  }, pseudo);
}

test("the glass rim draws two inset layers on the chip face and the tool card", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "showcase");
  // The chip's pill face carries the rim itself: the top edge light plus the fainter leading-edge light, two inset layers.
  const chip = await insetCount(page, ".status-stack .chip-face", "");
  expect(chip).toBe(2);
  // The tool card keeps its hairline over the rows and draws the rim after it: the same two inset lights.
  const card = await insetCount(page, ".process-card", "after");
  expect(card).toBe(3);
});
