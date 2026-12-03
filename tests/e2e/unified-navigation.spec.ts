import { expect, test } from "@playwright/test";
import { newChat, sendAndWait, signInAndOpen } from "./helpers.js";

async function unified(page: import("@playwright/test").Page): Promise<void> {
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("switch", { name: "Unified sessions" }).check();
  await page.keyboard.press("Escape");
}

function sidebar(page: import("@playwright/test").Page) {
  return page.locator(".sidebar");
}

async function rowAction(page: import("@playwright/test").Page, title: string, action: string) {
  await sidebar(page).getByRole("button", { name: `More for ${title}`, exact: true }).click();
  await page.getByRole("menuitem", { name: action, exact: true }).click();
}

test("unified recent keeps row lifecycle actions, inactive sessions, and bulk selection across harnesses", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "a pi session for unified lifecycle");
  await newChat(page, "Fake B");
  await sendAndWait(page, "a fake b session for unified lifecycle");
  await unified(page);
  const panel = sidebar(page);
  await rowAction(page, "a pi session for unified lifecycle", "Pin");
  await expect(panel.getByRole("heading", { name: "Pinned" })).toBeVisible();
  await rowAction(page, "a pi session for unified lifecycle", "Unpin");
  await rowAction(page, "a pi session for unified lifecycle", "Settle");
  await rowAction(page, "a fake b session for unified lifecycle", "Snooze");
  await page.getByRole("menuitem", { name: "For an hour", exact: true }).click();
  await expect(panel.getByRole("list", { name: "Sessions across harnesses" })).not.toContainText("unified lifecycle");
  await panel.getByRole("button", { name: "Show inactive sessions" }).click();
  await expect(panel.locator(".session-wake")).toHaveCount(1);
  await expect(panel.locator(".session.is-archived")).toHaveCount(2);
  await rowAction(page, "a fake b session for unified lifecycle", "Archive");
  await expect(panel.locator(".session.is-archived").count()).resolves.toBeGreaterThan(0);
  await rowAction(page, "a pi session for unified lifecycle", "Unsettle");
  await expect(panel.getByRole("list", { name: "Sessions across harnesses" })).toContainText("unified lifecycle");
  await rowAction(page, "a fake b session for unified lifecycle", "Unarchive");
  await panel.getByRole("button", { name: "Hide inactive" }).click();
  await panel.getByRole("button", { name: "Select sessions" }).click();
  const list = panel.getByRole("list", { name: "Sessions across harnesses" });
  const rows = list.locator(".session");
  await expect(rows).toHaveCount(2);
  await rows.first().click();
  await rows.last().click({ modifiers: ["Shift"] });
  await expect(panel.getByRole("group", { name: "Selected sessions" })).toContainText("2 selected");
  await panel.getByRole("button", { name: "Settle", exact: true }).click();
  await expect(panel.getByRole("group", { name: "Selected sessions" })).toHaveCount(0);
  await panel.getByRole("button", { name: "Show inactive sessions" }).click();
  await expect(list.locator(".session")).toHaveCount(2);
  await panel.getByRole("button", { name: "Hide inactive" }).click();
  await expect(list).not.toContainText("unified lifecycle");
});
test("the view selector opens Projects and Team without inventing a harness scope", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "hello from a project");
  await unified(page);
  await sidebar(page).getByRole("button", { name: "Session navigation view" }).click();
  await page.getByRole("option", { name: "Team", exact: true }).click();
  await expect(page.getByRole("list", { name: "Team" })).toBeVisible();
  await sidebar(page).getByRole("button", { name: "Session navigation view" }).click();
  await page.getByRole("option", { name: "Recent", exact: true }).click();
  await expect(sidebar(page).getByRole("list", { name: "Sessions across harnesses" })).toBeVisible();
  await sidebar(page).getByRole("button", { name: "Session navigation view" }).click();
  await page.getByRole("option", { name: "Projects", exact: true }).click();
  await expect(sidebar(page).getByRole("heading", { name: /Today/ })).toBeVisible();
  await expect(sidebar(page)).toContainText("hello from a project");
  await expect(sidebar(page).getByRole("button", { name: "beta", exact: true })).toHaveCount(0);
});


test("the collapsed rail uses unified attention counts and a neutral mark", async ({ page }) => {
  await page.setViewportSize({ width: 1360, height: 860 });
  await signInAndOpen(page);
  await newChat(page);
  await page.getByRole("textbox", { name: "Message" }).fill("ask");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByTestId("approval-card")).toBeVisible();
  await newChat(page, "Fake B");
  await unified(page);
  await page.getByRole("button", { name: "Collapse sidebar", exact: true }).click();
  await expect(page.getByRole("img", { name: "Unified sessions" })).toBeVisible();
  await page.getByRole("button", { name: "1 waiting on you" }).click();
  await page.getByRole("menuitem", { name: /ask/ }).click();
  await expect(page.getByTestId("approval-card")).toBeVisible();
});
test.describe("unified navigation on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  test("the drawer works with search and native resume, and becomes a full-width session list", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "phone browsing native evidence");
    await page.getByRole("button", { name: "Open menu", exact: true }).click();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await page.getByRole("dialog", { name: "Settings" }).getByRole("tab", { name: "This device", exact: true }).click();
    await page.getByRole("switch", { name: "Unified sessions" }).check();
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Open menu", exact: true }).click();
    const panel = sidebar(page);
    await expect(panel).toBeVisible();
    await panel.getByRole("searchbox", { name: "Search sessions" }).fill("browsing native");
    await expect(panel.getByRole("list", { name: "Sessions across harnesses" })).toContainText("browsing native evidence");
    await panel.getByRole("searchbox", { name: "Search sessions" }).fill("no-session-name");
    await expect(panel.getByRole("list", { name: "Sessions across harnesses" })).not.toContainText("phone browsing native evidence");
    await panel.getByRole("searchbox", { name: "Search sessions" }).fill("");
    await panel.locator(".session-title", { hasText: "phone browsing native evidence" }).click();
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("phone browsing native evidence");
    await page.getByRole("button", { name: "Open menu", exact: true }).click();
    await expect(page.getByRole("button", { name: "Close menu", exact: true })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: "Sessions" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Open menu", exact: true })).toBeFocused();
  });
});
