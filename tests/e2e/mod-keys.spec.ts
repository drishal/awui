// Mod is Ctrl on Linux, and Super/Meta is never Mod there: on Hyprland, Super+N switches
// workspace and the press still reaches the page, which also started a new chat and put the
// focus in its composer (Linux, 2026). One test per family of chords, so a Super press that
// comes back as Mod fails here rather than as a moved focus on a desktop.
import { expect, test, type Page } from "@playwright/test";
import { openChat, signInAndOpen } from "./helpers.js";

const picker = (page: Page) => page.getByRole("dialog", { name: "Choose a project folder" });
const startHeading = (page: Page) => page.getByRole("heading", { name: /^What should .*(do in|work on)/ });

/** Where the focus is now, as "body" for the page itself: a chord must leave it exactly there. */
const focusWhere = (page: Page) => page.evaluate(() => {
  const el = document.activeElement as HTMLElement | null;
  return el === null || el === document.body ? "body" : `${el.tagName.toLowerCase()}.${el.className}`;
});

/** Focus on the page, not on the composer: a move into it would be the app answering the key. */
async function parkFocus(page: Page): Promise<void> {
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await expect.poll(() => focusWhere(page)).toBe("body");
}

test("Super+N starts no chat and moves no focus; Ctrl+N still starts one", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await parkFocus(page);
  // The desktop compositor's chord, with the key it carries and the release of Super itself.
  await page.keyboard.press("Meta+n");
  await page.keyboard.press("Meta");
  // Nothing to see is the point, so give a new chat's mount and its focus effect time to happen.
  await page.waitForTimeout(400);
  await expect(startHeading(page)).toHaveCount(0);
  await expect(picker(page)).toBeHidden();
  await expect(page.getByTestId("answer").first()).toBeVisible();
  expect(await focusWhere(page)).toBe("body");
  // Ctrl is Mod here, so the same chord still opens a new chat (the folder picker over it).
  await page.keyboard.press("Control+n");
  await expect(startHeading(page)).toBeVisible();
  await expect(picker(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(picker(page)).toBeHidden();
});

test("Super+K and Super+/ open nothing; Ctrl+K still opens the palette", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const search = page.getByRole("combobox", { name: "Search commands and sessions" });
  const sheet = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await parkFocus(page);
  await page.keyboard.press("Meta+k");
  await page.keyboard.press("Meta+/");
  await page.waitForTimeout(400);
  await expect(search).toBeHidden();
  await expect(sheet).toBeHidden();
  expect(await focusWhere(page)).toBe("body");
  await page.keyboard.press("Control+k");
  await expect(search).toBeVisible();
  await expect(search).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(search).toBeHidden();
});
