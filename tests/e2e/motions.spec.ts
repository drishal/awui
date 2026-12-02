// Small motions shared across the app: every copy button morphing the same way, checks that draw themselves,
// status words that blur in, and folds that grow without a measured height.
import { expect, test } from "@playwright/test";
import { newChat, send, sendAndWait, signInAndOpen } from "./helpers.js";

test("a labelled copy button (a tool output sheet's Copy) says Copied for a moment and goes back", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "hello big");
  // One call is its own card, already open.
  const rows = page.getByTestId("tool-row");
  const count = await rows.count();
  let opened = false;
  for (let i = 0; i < count && !opened; i++) {
    const row = rows.nth(i);
    await row.getByRole("button").first().click();
    const button = row.getByRole("button", { name: "Full output" });
    if ((await button.count()) > 0) {
      await button.click();
      opened = true;
    }
  }
  expect(opened).toBe(true);
  const sheet = page.getByRole("dialog", { name: /^Output · / });
  await sheet.getByRole("button", { name: "Copy", exact: true }).click();
  await expect(sheet.getByRole("button", { name: "Copied" })).toHaveText("Copied");
  await expect(sheet.getByRole("status").filter({ hasText: "Copied" })).toHaveCount(1);
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).not.toBe("");
  await expect(sheet.getByRole("button", { name: "Copy", exact: true })).toHaveText("Copy");
});

test("a card's status mark is the live spinner only: it goes when the run settles, and a chat opened later has none", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow tool ticking");
  // The header marks a run while it is going (or waiting on you) and nothing once it has settled (the drawn check was
  // retired with the chat-work alignment); history never shows one.
  const mark = page.locator('[data-testid="process-status"]');
  await expect(mark.first()).toBeVisible();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await expect(mark).toHaveCount(0);
  await expect(page.locator('[data-testid="process-status"] svg.check-draw')).toHaveCount(0);
  await page.reload();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  await expect(mark).toHaveCount(0);
});

test("the header's status word blurs in when it changes, not on first paint", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  const status = page.getByTestId("chat-status");
  await send(page, "slow tool");
  await expect(status.locator(".word-in")).toHaveCount(1);
  await expect.poll(() => status.locator(".word-in").evaluate((el) => getComputedStyle(el).animationName)).toBe("word-in");
  await expect(status).toHaveText("Idle");
  await page.reload();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  await expect(page.getByTestId("chat-status").locator(".word-in")).toHaveCount(0);
});

test("with reduced motion the blurred word is plain", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow tool ticking");
  await expect(page.getByTestId("chat-status").locator(".word-in")).toHaveCount(1);
  await expect.poll(() => page.getByTestId("chat-status").locator(".word-in").evaluate((el) => getComputedStyle(el).animationName)).toBe("none");
  // Let the run settle here: left going, it finishes under the next test, whose page shows a "finished" notice over it.
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
});
