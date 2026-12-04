import { expect, test, type Page } from "@playwright/test";
import { newChat, send, sendAndWait, signInAndOpen } from "./helpers.js";

async function unified(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("switch", { name: "Unified sessions" }).check();
  await page.keyboard.press("Escape");
}

function sidebar(page: Page) {
  return page.locator(".sidebar");
}

function inbox(page: Page) {
  return sidebar(page).getByRole("list", { name: "Sessions across harnesses" });
}

async function rowAction(page: Page, title: string, action: string) {
  await sidebar(page).getByRole("button", { name: `More for ${title}`, exact: true }).click();
  await page.getByRole("menuitem", { name: action, exact: true }).click();
}

async function listOption(page: Page, name: string) {
  await sidebar(page).getByRole("button", { name: "Session list options", exact: true }).click();
  await page.getByRole("menu", { name: "Session list options" }).getByRole(name === "Group by project" ? "menuitemcheckbox" : "menuitem", { name, exact: true }).click();
}

test("the inbox names each row's harness, settles and snoozes into folds, and selects in bulk", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "a fake session for the inbox");
  await newChat(page, "Fake B");
  await sendAndWait(page, "a fake b session for the inbox");
  await unified(page);
  const list = inbox(page);
  await expect(list).toContainText("a fake session for the inbox");
  await expect(list).toContainText("a fake b session for the inbox");
  // The harness is the row's leading logo, named, never a colour alone; no harness menu or filter remains.
  await expect(list.locator(".session", { hasText: "a fake b session for the inbox" }).getByRole("img", { name: "Fake B", exact: true })).toBeVisible();
  await expect(sidebar(page).getByRole("button", { name: /^Harness/ })).toHaveCount(0);

  await rowAction(page, "a fake session for the inbox", "Pin");
  await expect(list.locator(".session").first()).toContainText("a fake session for the inbox");
  await expect(list.locator(".session").first().getByRole("img", { name: "Pinned" })).toBeVisible();
  await rowAction(page, "a fake session for the inbox", "Unpin");

  await rowAction(page, "a fake session for the inbox", "Settle");
  await rowAction(page, "a fake b session for the inbox", "Snooze");
  await page.getByRole("menuitem", { name: "For an hour", exact: true }).click();
  const settled = sidebar(page).getByTestId("inbox-done");
  const snoozed = sidebar(page).getByTestId("inbox-snoozed");
  await expect(settled.getByRole("button", { name: /^Done, \d+ session/ })).toBeVisible();
  await expect(settled).not.toContainText("a fake session for the inbox");
  await settled.getByRole("button", { name: /^Done, / }).click();
  await expect(settled).toContainText("a fake session for the inbox");
  await snoozed.getByRole("button", { name: /^Snoozed, / }).click();
  await expect(snoozed.locator(".session-item", { hasText: "a fake b session for the inbox" }).locator(".session-wake")).toHaveCount(1);
  // Every way out has its way back.
  await rowAction(page, "a fake session for the inbox", "Unsettle");
  await expect(list.locator(".session-item", { hasText: "a fake session for the inbox" })).toHaveCount(1);
  await rowAction(page, "a fake b session for the inbox", "Wake now");

  await listOption(page, "Select sessions");
  const rows = list.locator(".session-item > .session").filter({ hasText: "for the inbox" });
  await expect(rows).toHaveCount(2);
  await rows.first().click();
  await rows.last().click({ modifiers: ["Shift"] });
  await expect(sidebar(page).getByRole("group", { name: "Selected sessions" })).toContainText("2 selected");
  await sidebar(page).getByRole("button", { name: "Settle", exact: true }).click();
  await expect(sidebar(page).getByRole("group", { name: "Selected sessions" })).toHaveCount(0);
  // Other tests share this server and leave their own sessions in the inbox: only this test's two rows must have
  // left the open lists, and Done (left open above) is where they now read.
  await expect(settled.locator(".session-item", { hasText: "for the inbox" })).toHaveCount(2);
});

test("a chat joins the inbox once a message is sent, and the inbox groups by project or goes back to classic", async ({ page }) => {
  await signInAndOpen(page);
  await unified(page);
  // A new chat with nothing sent is not a session to come back to.
  await newChat(page);
  await expect(inbox(page)).not.toContainText("joins once sent");
  await sendAndWait(page, "joins once sent");
  await expect(inbox(page)).toContainText("joins once sent");
  await expect(sidebar(page).getByRole("button", { name: "Team", exact: true })).toHaveCount(0);

  await listOption(page, "Group by project");
  // Other tests share this server, so look for this chat's own project group rather than counting groups.
  await expect(sidebar(page).getByRole("heading", { name: /^alpha, \d+ session/ })).toBeVisible();
  await expect(sidebar(page).locator(".inbox-project").filter({ hasText: "joins once sent" })).toHaveCount(1);
  await listOption(page, "Group by project");
  await expect(sidebar(page).locator(".inbox-project")).toHaveCount(0);

  await listOption(page, "Classic sidebar");
  await expect(page.getByRole("button", { name: /^Harness: / })).toBeVisible();
});

// A run that keeps going until it is stopped, so the Working section is read while it holds a row.
let runningChat: string | null = null;
test.afterEach(async ({ request }) => {
  if (!runningChat) return;
  await request.post(`/api/chats/${runningChat}/abort`);
  runningChat = null;
});

test("an inbox row sits under what it needs, and goes back to the rest when that ends", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "halfdone a call for the sections");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  runningChat = await page.evaluate(() => new URLSearchParams(location.hash.slice(1)).get("chat"));
  await unified(page);
  const working = sidebar(page).getByTestId("inbox-working");
  await expect(working.getByRole("button", { name: /^Working, \d+ session/ })).toBeVisible();
  await expect(working.locator(".session-title", { hasText: "a call for the sections" })).toHaveCount(1);
  // Stopped, the row is not working any more: it leaves the section rather than sitting under a heading that no
  // longer holds it. (A row only moves while nothing in the sidebar holds it, so leave the pointer out of it.)
  await page.getByRole("button", { name: "Stop the agent", exact: true }).click();
  await expect(working.locator(".session-title", { hasText: "a call for the sections" })).toHaveCount(0);

  // A question puts its own row under Needs you, above the rest, and its head folds the list away and back.
  await newChat(page);
  await send(page, "ask about the sections");
  await expect(page.getByTestId("approval-card")).toBeVisible();
  const needs = sidebar(page).getByTestId("inbox-needs");
  const needsHead = needs.getByRole("button", { name: /^Needs you, \d+ session/ });
  await expect(needs.locator(".session-title", { hasText: "ask about the sections" })).toHaveCount(1);
  await needsHead.click();
  await expect(needsHead).toHaveAttribute("aria-expanded", "false");
  await expect(needs.locator(".session-title", { hasText: "ask about the sections" })).toBeHidden();
  await needsHead.click();
  await expect(needsHead).toHaveAttribute("aria-expanded", "true");
  await expect(needs.locator(".session-title", { hasText: "ask about the sections" })).toBeVisible();

  // With a head above it, the rest is told apart by name: the stopped row sits under Idle rather than looking
  // like part of the section above it.
  const idle = sidebar(page).getByTestId("inbox-idle");
  await expect(idle.getByRole("button", { name: /^Idle, \d+ session/ })).toBeVisible();
  await expect(idle.locator(".session-title", { hasText: "a call for the sections" })).toHaveCount(1);
});

test("Search sessions opens Browse from the panel and the collapsed rail", async ({ page }) => {
  await page.setViewportSize({ width: 1360, height: 860 });
  await signInAndOpen(page);
  await newChat(page);
  await page.getByRole("textbox", { name: "Message" }).fill("ask");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByTestId("approval-card")).toBeVisible();
  await newChat(page, "Fake B");
  await unified(page);
  await sidebar(page).getByRole("button", { name: "Search sessions", exact: true }).click();
  const browse = page.getByRole("dialog", { name: "Browse sessions" });
  await expect(browse).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(browse).toHaveCount(0);
  await page.getByRole("button", { name: "Collapse sidebar", exact: true }).click();
  // The folded rail leads with its expand button: no harness mark and no second sidebar icon.
  await expect(page.getByRole("img", { name: "Unified sessions" })).toHaveCount(0);
  await page.getByRole("complementary", { name: "Sidebar (collapsed)" }).getByRole("button", { name: "Search sessions", exact: true }).click();
  await expect(browse).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: /\d+ waiting on you/ }).click();
  await page.getByRole("menuitem", { name: /^ask/ }).first().click();
  await expect(page.getByTestId("approval-card")).toBeVisible();
});

test.describe("the unified inbox on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  test("the drawer opens a session, and Escape hands the focus back to the menu button", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "phone inbox native evidence");
    await page.getByRole("button", { name: "Open menu", exact: true }).click();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await page.getByRole("dialog", { name: "Settings" }).getByRole("tab", { name: "This device", exact: true }).click();
    await page.getByRole("switch", { name: "Unified sessions" }).check();
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Open menu", exact: true }).click();
    const panel = sidebar(page);
    await expect(panel).toBeVisible();
    await expect(panel.getByRole("button", { name: "New chat", exact: true })).toBeVisible();
    await panel.locator(".session-title", { hasText: "phone inbox native evidence" }).click();
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("phone inbox native evidence");
    await page.getByRole("button", { name: "Open menu", exact: true }).click();
    await expect(page.getByRole("button", { name: "Close menu", exact: true })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: "Sessions" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Open menu", exact: true })).toBeFocused();
  });
});
