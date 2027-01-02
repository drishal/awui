// Delegated tasks end to end, with the fake harness's `delegate` scenario (which posts to the
// real orchestration endpoint): the parent's panel in the status stack, the child chat opened
// beside it with its lineage chip, and the panel's own Cancel. A slow child keeps a row running
// long enough to stop; the fast one is there to check a finished row.
import { expect, test } from "@playwright/test";
import { alwaysShowTabs, newChat, openIsland, send, signInAndOpen } from "./helpers.js";

test("a delegated task shows, opens beside its parent, and cancels", async ({ page }) => {
  // The side pane needs the split layout, which a phone does not have.
  await page.setViewportSize({ width: 1280, height: 900 });
  await signInAndOpen(page, "beta");
  await newChat(page);
  await send(page, "delegate a slow and long task to another agent");
  await openIsland(page, "Activity");

  const rows = page.getByRole("list", { name: "Delegated tasks" }).getByTestId("task-row");
  await expect(rows).toHaveCount(1, { timeout: 15_000 });
  const row = rows.first();
  // The chip, the title, the agent, and Open: what a row carries.
  await expect(row.getByText("Working")).toBeVisible();
  await expect(row.getByRole("button", { name: "Open" })).toBeEnabled();
  await expect(row).toContainText("Fake");

  // Open shows the child chat beside its parent, reachable by keyboard.
  const open = row.getByRole("button", { name: "Open" });
  await open.focus();
  await page.keyboard.press("Enter");
  const beside = page.getByRole("region", { name: "Chat beside" });
  await expect(beside).toBeVisible();
  const chip = beside.getByRole("button", { name: /^Delegated by / });
  await expect(chip).toBeVisible();
  // The chip goes back up to the parent.
  await expect(chip).toHaveAttribute("title", /Open the chat that delegated this one/);

  // Cancel stops the run: the row says so, and the button is spent. Opening the child shut the island over it.
  await openIsland(page, "Activity");
  await expect(row).toBeVisible();
  await page.waitForTimeout(500);
  const stop = row.getByRole("button", { name: /^Cancel Fake delegated task$/ });
  await stop.click();
  await row.getByRole("button", { name: /^Confirm: Cancel Fake delegated task$/ }).click();
  await expect(row.getByText("Cancelled")).toBeVisible({ timeout: 20_000 });
  await expect(rows.first().getByRole("button", { name: /^Cancel Fake delegated task$/ })).toBeDisabled();
});

test("a delegated chat only joins Sessions by its tab menu", async ({ page }) => {
  await alwaysShowTabs(page);
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInAndOpen(page, "beta");
  await newChat(page);
  await send(page, "delegate a short task to another agent");
  await openIsland(page, "Activity");
  await page.getByTestId("task-row").getByRole("button", { name: "Open" }).click();
  const tab = page.getByRole("tablist", { name: "Chats beside" }).getByRole("tab").first();
  await expect(tab).toBeVisible();
  const child = page.getByRole("complementary", { name: "Sessions" }).locator(".session-title", { hasText: "Reply with the word child" });
  await expect(child).toHaveCount(0);
  await tab.click({ button: "right" });
  const show = page.getByRole("menuitem", { name: "Show in sidebar" });
  await expect(show).toBeInViewport({ ratio: 1 });
  await show.click();
  await expect(child.first()).toBeVisible();
  await page.getByRole("button", { name: "Make main" }).click();
  const mainTab = page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab", { name: /Reply with the word child/ });
  await expect(mainTab).toBeVisible();
  // An idle child is normally absent from the unified inbox. An explicit choice survives reload.
  await page.evaluate(() => window.localStorage.setItem("awui.unifiedNavigation", "true"));
  await page.reload();
  const inboxChild = page.getByRole("list", { name: "Sessions across harnesses" }).locator(".session-title", { hasText: "Reply with the word child" });
  await expect(inboxChild).toBeVisible();
  await mainTab.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Hide from sidebar" }).click();
  await expect(inboxChild).toHaveCount(0);
  await expect(mainTab).toBeVisible();
});

test("a replayed delegation report folds into a readable notice", async ({ page }) => {
  await signInAndOpen(page, "beta");
  await newChat(page);
  await send(page, '[awui delegate aa11aaaa · done · fake · 7s]\n"Review the sidebar"\n## Review findings\nSome details.\nthread_read("aa11aaaa") for more; thread_send("aa11aaaa", …) to continue it.');
  const notice = page.getByRole("button", { name: /Subagent · done.*Review the sidebar/ });
  await expect(notice).toHaveAttribute("aria-expanded", "false");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(notice).toBeInViewport({ ratio: 1 });
  await notice.click();
  await expect(page.getByRole("heading", { name: "Review findings" }).first()).toBeVisible();
  await notice.click();
  await expect(notice).toHaveAttribute("aria-expanded", "false");
});
