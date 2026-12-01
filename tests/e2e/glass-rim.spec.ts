// The glass rim (GRO-56 Phase 2): the dock family's and menus' top-only lip is the --glass-rim, drawn as two
// inset layers (the top edge light plus the fainter leading-edge light), and the tool card keeps its hairline
// ring and draws the rim after it.
import { expect, test, type Page } from "@playwright/test";
import { newChat, sendAndWait, signInAndOpen } from "./helpers.js";

/** The computed box-shadow layers that draw an inset edge, in layer order. The rim itself is two inset layers. */
async function insetLayers(page: Page, selector: string, pseudo: string): Promise<string[]> {
  return page.locator(selector).first().evaluate((el, pseudo) => {
    const cs = pseudo ? getComputedStyle(el, pseudo) : getComputedStyle(el);
    const layers = cs.boxShadow.split(",").map((s) => s.trim()).filter((s) => s.length > 0);
    return layers.filter((l) => l.startsWith("inset"));
  }, pseudo);
}

test("the glass rim draws two inset layers on the chip face and the tool card", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "showcase");
  // The chip's pill face carries the rim itself: the top edge light plus the fainter leading-edge light, two inset layers.
  const chip = await insetLayers(page, ".status-stack .chip-face", "");
  expect(chip.length).toBe(2);
  // The tool card keeps its hairline over the rows and draws the rim after it: the same two inset lights.
  const card = await insetLayers(page, ".process-card", "after");
  expect(card.length).toBe(3);
});
