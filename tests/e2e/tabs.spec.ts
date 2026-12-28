// Session tabs: several chats open at once, one shown; runs carry on in the
// tabs that are not.
import { expect, type Locator, type Page, test } from "@playwright/test";
import { alwaysShowTabs, newChat, send, sendAndWait, showSidebar, signInAndOpen, useProjectsView } from "./helpers.js";

// The strip from the first chat on: these tests read or press its tabs.
test.beforeEach(({ page }) => alwaysShowTabs(page));

const prompts = (page: Page) => page.getByTestId("user-prompt");
const tabs = (page: Page) => page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab");
const tab = (page: Page, title: string) => page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab", { name: new RegExp(title) });

/** The space a tab's title leaves before its right edge: the ✕'s slot, reserved in every state. */
const rightGap = (locator: Locator) =>
  locator.evaluate((el) => el.getBoundingClientRect().right - el.querySelector(".session-tab-title")!.getBoundingClientRect().right);
/** How far a tab's title ends before its ✕'s box starts: the ✕ never lies over the text. */
const closeClearance = (locator: Locator) =>
  locator.evaluate((el) => {
    const title = el.querySelector(".session-tab-title")!.getBoundingClientRect();
    const close = el.querySelector(".session-tab-close")!.getBoundingClientRect();
    return close.left - title.right;
  });
/** Where a tab's title starts inside it: the leading mark's slot must not move it. */
const titleInset = (locator: Locator) =>
  locator.evaluate((el) => el.querySelector(".session-tab-title")!.getBoundingClientRect().left - el.getBoundingClientRect().left);
/** A tab's own box. Its width, height and left edge answer to nothing but its title and its place in the strip. */
type TabBox = { x: number; width: number; height: number };
const boxOfTab = async (locator: Locator): Promise<TabBox> => {
  const box = (await locator.boundingBox())!;
  return { x: box.x, width: box.width, height: box.height };
};
/** The same tab's box again, to a pixel: hover, focus, selection, a run and an unread dot all repaint only. */
function expectSameBox(now: TabBox, was: TabBox): void {
  expect(Math.abs(now.width - was.width)).toBeLessThanOrEqual(1);
  expect(Math.abs(now.height - was.height)).toBeLessThanOrEqual(1);
  expect(Math.abs(now.x - was.x)).toBeLessThanOrEqual(1);
}
/** The underline's box against a tab's: its width, how far its two side edges are from the tab's, and how far its
 *  bottom is from the strip's own (the face is pinned to the strip's edge, not to the tab's shorter box). */
const underlineOf = (locator: Locator) =>
  locator.evaluate((el) => {
    const strip = el.parentElement!;
    const face = strip.querySelector<HTMLElement>(".tab-active-line");
    const t = el.getBoundingClientRect();
    const u = face?.getBoundingClientRect();
    return u ? { width: u.width, dx: Math.max(Math.abs(u.left - t.left), Math.abs(u.width - t.width)), dy: Math.abs(u.bottom - strip.getBoundingClientRect().bottom) } : null;
  });
/** Park the pointer away from the strip, so nothing is hovered while a box is read. */
const rest = (page: Page) => page.mouse.move(4, 400);
/** + on the strip: a tab at once, showing the start screen; the first send fills it in. */
async function newTab(page: Page): Promise<void> {
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await expect(page.getByRole("heading", { name: /^What should .*(do in|work on)/ })).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
}
const session = (page: Page, title: string) => page.getByRole("complementary", { name: "Sessions" }).locator(".session", { hasText: title }).first();

test("+ opens another chat in its own tab; tabs switch and close", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tab prompt");
  await expect(tabs(page)).toHaveCount(1);
  await newTab(page);
  // The tab is there before anything is sent, named for the chat to come.
  await expect(tabs(page)).toHaveCount(2);
  await expect(tabs(page).last()).toContainText("New chat");
  await sendAndWait(page, "second tab prompt");
  await expect(tabs(page)).toHaveCount(2);
  await expect(tab(page, "second tab prompt")).toHaveAttribute("aria-selected", "true");

  await tab(page, "first tab prompt").click();
  await expect(prompts(page)).toHaveText(["first tab prompt"]);
  await tab(page, "second tab prompt").click();
  await expect(prompts(page)).toHaveText(["second tab prompt"]);

  // Closing the shown tab shows its neighbour; the closed chat is still in the sidebar.
  await tab(page, "second tab prompt").getByRole("button", { name: /^Close / }).click();
  await expect(tabs(page)).toHaveCount(1);
  await expect(prompts(page)).toHaveText(["first tab prompt"]);
  await showSidebar(page);
  await expect(session(page, "second tab prompt")).toBeVisible();
});

test("a new tab closes like any other, and the start screen comes back when the last one goes", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "only tab");
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await expect(tabs(page)).toHaveCount(2);
  // A draft closes without leaving anything behind: the chat tab is shown again.
  await tabs(page).last().getByRole("button", { name: /^Close / }).click();
  await expect(tabs(page)).toHaveCount(1);
  await expect(prompts(page)).toHaveText(["only tab"]);
  // Two drafts are two tabs; closing the last tab shows the start screen, no tab.
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await expect(tabs(page)).toHaveCount(3);
  await tabs(page).last().getByRole("button", { name: /^Close / }).click();
  await tabs(page).last().getByRole("button", { name: /^Close / }).click();
  await tabs(page).last().getByRole("button", { name: /^Close / }).click();
  await expect(page.getByRole("tablist", { name: "Open tabs" })).toHaveCount(0);
  await expect(page.getByRole("heading", { name: /^What should .* (do in|work on)/ })).toBeVisible();
});

test("tabs are one width whatever their titles, and a long title keeps its full name as a tooltip", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "short");
  await newChat(page);
  await sendAndWait(page, "a much longer session title that cannot possibly fit in one tab of the strip");
  await expect(tabs(page)).toHaveCount(2);
  const short = (await tab(page, "short").boundingBox())!.width;
  const long = (await tab(page, "a much longer session title").boundingBox())!.width;
  // Even steps, not a strip of whatever each title happens to measure.
  expect(Math.abs(short - long)).toBeLessThanOrEqual(1);
  expect(long).toBeCloseTo(220, 0);
  await expect(tab(page, "a much longer session title")).toHaveAttribute("title", /a much longer session title that cannot possibly fit/);
});

test("a sidebar click shows a session in the current tab, Ctrl-click in a new one, an open one is switched to", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "session one");
  await newChat(page);
  await sendAndWait(page, "session two");
  // Sending from the start screen adds the new chat's tab; nothing was active to take over.
  await expect(tabs(page)).toHaveCount(2);

  // Close session one's tab so Ctrl+click has one to make; it opens beside the shown one.
  await tab(page, "session one").hover();
  await tab(page, "session one").getByRole("button", { name: /^Close / }).click();
  await expect(tabs(page)).toHaveCount(1);
  await showSidebar(page);
  await session(page, "session one").click({ modifiers: ["Control"] });
  await expect(prompts(page)).toHaveText(["session one"]);
  await expect(tabs(page)).toHaveCount(2);

  // Already open in a tab: switched to, not opened twice.
  await showSidebar(page);
  await session(page, "session two").click();
  await expect(tabs(page)).toHaveCount(2);
  await expect(tab(page, "session two")).toHaveAttribute("aria-selected", "true");
  await expect(prompts(page)).toHaveText(["session two"]);
});

test("a run keeps going in a background tab, which says when it is done", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow please");
  await newTab(page);
  const background = tab(page, "slow please");
  await expect(background.getByRole("img", { name: "Working" })).toBeVisible();
  await expect(background).toHaveAccessibleName("slow please · Working");
  await sendAndWait(page, "meanwhile here");
  await expect(background.getByRole("img", { name: "Finished while away" })).toBeVisible({ timeout: 20_000 });
  await expect(background).toHaveAccessibleName("slow please · Finished while away");
  await background.click();
  await expect(page.getByTestId("answer").last()).toContainText("Echo: slow please");
  await expect(background.getByRole("img", { name: "Finished while away" })).toHaveCount(0);
});

test("tabs come back after a reload, and the keyboard moves between them", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "kept one");
  await newTab(page);
  await sendAndWait(page, "kept two");
  await page.reload();
  await expect(tabs(page)).toHaveCount(2);
  await expect(tab(page, "kept two")).toHaveAttribute("aria-selected", "true");
  await expect(prompts(page)).toHaveText(["kept two"]);

  await tab(page, "kept two").focus();
  await page.keyboard.press("ArrowLeft");
  await expect(tab(page, "kept one")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(prompts(page)).toHaveText(["kept one"]);
  await page.keyboard.press("Delete");
  await expect(tabs(page)).toHaveCount(1);
  await expect(prompts(page)).toHaveText(["kept two"]);
});

/** Drag a tab with the mouse until its middle sits over `x` (a point on the page), in steps so the strip sees a drag. */
async function dragTab(page: Page, title: string, x: number): Promise<void> {
  const box = (await tab(page, title).boundingBox())!;
  const y = box.y + box.height / 2;
  await page.mouse.move(box.x + box.width / 2, y);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + (x < box.x + box.width / 2 ? -8 : 8), y, { steps: 3 });
  await page.mouse.move(x, y, { steps: 1 });
  await page.mouse.up();
}

test("the underline follows both edges of the lifted tab before drop", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "lift alpha");
  await newTab(page);
  await sendAndWait(page, "lift beta");
  await rest(page);
  const box = (await tab(page, "lift alpha").boundingBox())!;
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  for (const dx of [40, 90, 25]) {
    await page.mouse.move(x + dx, y);
    const gaps = await page.locator(".session-tab.is-lifted").evaluate((lifted) => {
      const tab = lifted.getBoundingClientRect();
      const line = document.querySelector(".tab-active-line")!;
      const rect = line.getBoundingClientRect();
      return { left: rect.left - tab.left, right: rect.right - tab.right, animations: line.getAnimations().length };
    });
    expect(gaps.animations).toBe(0);
    // The indicator rounds its offset and width separately to whole pixels.
    expect(Math.abs(gaps.left)).toBeLessThan(1);
    expect(Math.abs(gaps.right)).toBeLessThan(1);
  }
  await page.mouse.up();
});

test("tabs reorder by dragging, pin from a menu, and move by keyboard; order and pins survive a reload", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "order alpha");
  await newTab(page);
  await sendAndWait(page, "order beta");
  await newTab(page);
  await sendAndWait(page, "order gamma");
  await expect(tabs(page)).toHaveText([/order alpha/, /order beta/, /order gamma/]);

  // The third tab dragged before the first. It was the shown tab and still is; the drag is not a click on another.
  const [first, last] = await Promise.all([tab(page, "order alpha").boundingBox(), tab(page, "order gamma").boundingBox()]);
  // The drag's midpoint must pass the first tab's midpoint, not merely the left edge of its box.
  await dragTab(page, "order gamma", first!.x + first!.width / 2 - last!.width / 2 - 10);
  await expect(tabs(page)).toHaveText([/order gamma/, /order alpha/, /order beta/]);
  await expect(tab(page, "order gamma")).toHaveAttribute("aria-selected", "true");
  await expect(prompts(page)).toHaveText(["order gamma"]);

  // A drag that goes nowhere changes nothing, and a plain click still opens a tab.
  const beta = (await tab(page, "order beta").boundingBox())!;
  await page.mouse.move(beta.x + 40, beta.y + beta.height / 2);
  await page.mouse.down();
  await page.mouse.move(beta.x + 42, beta.y + beta.height / 2);
  await page.mouse.up();
  await expect(tabs(page)).toHaveText([/order gamma/, /order alpha/, /order beta/]);
  await expect(tab(page, "order beta")).toHaveAttribute("aria-selected", "true");

  // Pin from the tab's right-click menu: it moves to the left, narrow, with no close button.
  const wide = (await tab(page, "order beta").boundingBox())!.width;
  await tab(page, "order beta").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Pin tab" }).click();
  await expect(tabs(page)).toHaveText([/order beta/, /order gamma/, /order alpha/]);
  await expect(tab(page, "order beta").getByRole("button", { name: /^Close / })).toHaveCount(0);
  const pinnedWidth = (await tab(page, "order beta").boundingBox())!.width;
  expect(pinnedWidth).toBeLessThan(wide);
  // The pinned tab's own 104px intent, not the ordinary 120px floor: it has no ✕ to make room for.
  expect(pinnedWidth).toBeCloseTo(104, 0);
  // An unread tab shows its ✕ only on hover.
  await tab(page, "order gamma").hover();
  await expect(tab(page, "order gamma").getByRole("button", { name: /^Close / })).toHaveCount(1);

  // Neither Delete nor middle-click closes a pinned tab.
  await tab(page, "order beta").focus();
  await page.keyboard.press("Delete");
  await tab(page, "order beta").click({ button: "middle" });
  await expect(tabs(page)).toHaveCount(3);

  // A drag stays inside its group: an unpinned tab dragged over the pinned one does not pass it.
  const pinned = (await tab(page, "order beta").boundingBox())!;
  await dragTab(page, "order alpha", pinned.x + 5);
  await expect(tabs(page)).toHaveText([/order beta/, /order alpha/, /order gamma/]);

  // Alt+Shift+→ and ← move the focused tab inside its group, and the focus stays on it.
  await tab(page, "order alpha").focus();
  await page.keyboard.press("Alt+Shift+ArrowRight");
  await expect(tabs(page)).toHaveText([/order beta/, /order gamma/, /order alpha/]);
  await expect(tab(page, "order alpha")).toBeFocused();
  await page.keyboard.press("Alt+Shift+ArrowRight");
  await expect(tabs(page)).toHaveText([/order beta/, /order gamma/, /order alpha/]);
  await page.keyboard.press("Alt+Shift+ArrowLeft");
  await page.keyboard.press("Alt+Shift+ArrowLeft");
  await expect(tabs(page)).toHaveText([/order beta/, /order alpha/, /order gamma/]);
  await expect(tab(page, "order alpha")).toBeFocused();

  // Kept on this device.
  await page.reload();
  await expect(tabs(page)).toHaveText([/order beta/, /order alpha/, /order gamma/]);
  await expect(tab(page, "order beta").getByRole("button", { name: /^Close / })).toHaveCount(0);
  // An unread tab shows its ✕ only on hover.
  await tab(page, "order alpha").hover();
  await expect(tab(page, "order alpha").getByRole("button", { name: /^Close / })).toHaveCount(1);

  // Unpin from the menu: it goes to the front of the others and the close button is back.
  await tab(page, "order beta").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Unpin tab" }).click();
  await expect(tabs(page)).toHaveText([/order beta/, /order alpha/, /order gamma/]);
  // An unread tab shows its ✕ only on hover.
  await tab(page, "order beta").hover();
  await expect(tab(page, "order beta").getByRole("button", { name: /^Close / })).toHaveCount(1);
});

test("the palette pins and unpins the shown tab", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "palette first");
  await newTab(page);
  await sendAndWait(page, "palette second");
  await expect(tabs(page)).toHaveText([/palette first/, /palette second/]);
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("pin tab");
  await page.getByRole("option", { name: /^Pin tab/ }).click();
  await expect(tabs(page)).toHaveText([/palette second/, /palette first/]);
  await expect(tab(page, "palette second").getByRole("button", { name: /^Close / })).toHaveCount(0);
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("unpin tab");
  await page.getByRole("option", { name: /^Unpin tab/ }).click();
  // An unread tab shows its ✕ only on hover.
  await tab(page, "palette second").hover();
  await expect(tab(page, "palette second").getByRole("button", { name: /^Close / })).toHaveCount(1);
});

test("Ctrl+[ and Ctrl+] step through the chats shown, Alt+Shift+T reopens a closed tab, Ctrl+Alt+Enter sends and starts a new chat", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "alpha chat");
  await newTab(page);
  await sendAndWait(page, "beta chat");

  await page.keyboard.press("Control+BracketLeft");
  await expect(prompts(page)).toHaveText(["alpha chat"]);
  await page.keyboard.press("Control+BracketRight");
  await expect(prompts(page)).toHaveText(["beta chat"]);

  await tab(page, "beta chat").getByRole("button", { name: /^Close / }).click();
  await expect(tabs(page)).toHaveCount(1);
  await page.keyboard.press("Alt+Shift+KeyT");
  await expect(tabs(page)).toHaveCount(2);
  await expect(prompts(page)).toHaveText(["beta chat"]);

  await page.getByRole("textbox", { name: "Message" }).fill("send then new");
  await page.keyboard.press("Control+Alt+Enter");
  await expect(tabs(page)).toHaveCount(3);
  await expect(page.getByRole("heading", { name: /^What should .* do in / })).toBeVisible();
  await tab(page, "beta chat").click();
  await expect(prompts(page)).toHaveText(["beta chat", "send then new"]);
});

test("Ctrl+W closes the shown tab and Alt+Shift+T brings it back", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "stay open");
  await newTab(page);
  await sendAndWait(page, "close with the keys");
  await expect(tabs(page)).toHaveCount(2);
  await page.keyboard.press("Control+KeyW");
  await expect(tabs(page)).toHaveCount(1);
  await expect(prompts(page)).toHaveText(["stay open"]);
  await page.keyboard.press("Alt+Shift+KeyT");
  await expect(tabs(page)).toHaveCount(2);
  await expect(prompts(page)).toHaveText(["close with the keys"]);
});

test("the sidebar lifts what needs you and what is working, and settling can be undone", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "settle me later");
  await newTab(page);
  await send(page, "please ask first");
  await expect(page.getByTestId("approval-card")).toBeVisible();
  await tab(page, "settle me later").click();
  await showSidebar(page);
  const needs = page.getByTestId("needs-group");
  await expect(needs).toContainText("please ask first", { timeout: 10_000 });
  // The section's own head and the row's dot already say the state, so the age keeps the muted ink: three
  // amber cues for one fact (the head's icon, the dot, the age) was one too many.
  await expect(needs.locator(".session-state")).toHaveCount(0);
  await expect(needs.locator(".session-asking-dot").first()).toBeVisible();
  const rowMuted = await page.evaluate(() => {
    const probe = document.createElement("span");
    probe.style.color = "var(--muted-text)";
    document.querySelector(".sidebar")?.append(probe);
    const colour = getComputedStyle(probe).color;
    probe.remove();
    return colour;
  });
  await expect(needs.locator(".session-time").first()).toHaveCSS("color", rowMuted);

  await tab(page, "please ask first").click();
  await page.getByTestId("approval-card").getByRole("button", { name: "Approve" }).click();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await send(page, "slow stream in the background");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await tab(page, "settle me later").click();
  const working = page.getByTestId("working-group");
  await expect(working).toBeVisible({ timeout: 10_000 });
  // The section is open by default, so a run in the background is on screen without a fold to open.
  await expect(working.getByRole("button", { name: /^Working, \d+ sessions?$/ })).toHaveAttribute("aria-expanded", "true");
  const background = working.locator(".session-item", { hasText: "please ask first" });
  await expect(background).toHaveCount(1);
  // Other test-owned runs can remain in Working after this session settles.
  await expect(background).toHaveCount(0, { timeout: 20_000 });

  const row = page.locator(".session-item", { hasText: "settle me later" }).first();
  await row.locator(".session").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Settle" }).click();
  await expect(page.getByTestId("toast")).toContainText("Settled “settle me later”");
  await expect(page.locator(".session-item", { hasText: "settle me later" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "1 settled" })).toBeVisible();
  await page.locator(".chat-header h1").click();
  await page.keyboard.press("Control+KeyZ");
  await expect(page.locator(".session-item", { hasText: "settle me later" })).toHaveCount(1);
  await expect(page.getByRole("button", { name: "1 settled" })).toHaveCount(0);
});

test("a row's menu opens its session in a new tab, next to the shown one", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "menu tab one");
  // Closed so the row's "Open in new tab" has a tab to make (the chat keeps running).
  await tab(page, "menu tab one").hover();
  await tab(page, "menu tab one").getByRole("button", { name: /^Close / }).click();
  await expect(tabs(page)).toHaveCount(0);
  await newChat(page);
  await sendAndWait(page, "menu tab two");
  await expect(tabs(page)).toHaveCount(1);

  await showSidebar(page);
  await page.getByRole("button", { name: "More for menu tab one" }).click();
  await page.getByRole("menuitem", { name: "Open in new tab" }).click();
  await expect(tabs(page)).toHaveCount(2);
  await expect(tab(page, "menu tab one")).toHaveAttribute("aria-selected", "true");
  await expect(prompts(page)).toHaveText(["menu tab one"]);
  await expect(tab(page, "menu tab two")).toHaveAttribute("aria-selected", "false");
});

test("a row's menu opens where it was asked for, as wide as its items, inside the window", async ({ page }) => {
  // The menu pops in scaled; measure it where it settles.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "menu placed");
  await showSidebar(page);
  const row = session(page, "menu placed");
  const menu = page.getByRole("menu");
  const rowBox = (await row.boundingBox())!;

  await row.click({ button: "right", position: { x: 20, y: 10 } });
  let box = (await menu.boundingBox())!;
  expect(box.x).toBeCloseTo(rowBox.x + 20, 0);
  // The menu anchors to the click point (RowMenu's own rule): under it, or over it when it does not fit below.
  const clickY = rowBox.y + 10;
  const below = box.y >= clickY + 1;
  const above = box.y + box.height <= clickY - 1;
  expect(below || above).toBe(true);
  expect(box.width).toBeLessThan(300);
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);

  // Too near the window's bottom to open downwards: the menu opens above its ⋯ button.
  await page.setViewportSize({ width: 1280, height: Math.ceil(rowBox.y + rowBox.height) + 200 });
  const more = page.getByRole("button", { name: "More for menu placed" });
  await more.click();
  const moreBox = (await more.boundingBox())!;
  box = (await menu.boundingBox())!;
  // Inside the window, whichever way it opens: the grouped menu is taller than the room above a short list's
  // first row, so it is clamped to the list (never over the sidebar's head) rather than pushed out of the window.
  const windowHeight = rowBox.y + rowBox.height + 200;
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.y + box.height).toBeLessThanOrEqual(windowHeight);
  if (box.y + box.height <= moreBox.y + 1) expect(box.x + box.width).toBeCloseTo(moreBox.x + moreBox.width, 0);
  expect(box.width).toBeLessThan(300);
});

test("Copy resume command puts the line that resumes a session in a terminal on the clipboard", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await signInAndOpen(page);
  await newChat(page);
  // No chat exists until a send, so its actions menu appears only after one.
  await sendAndWait(page, "resume me in a terminal");
  const menu = page.getByRole("button", { name: "Chat actions" });
  const item = page.getByRole("menuitem", { name: "Copy resume command" });
  await menu.click();
  await item.click();
  const line = /^cd \S+alpha && fake --resume \S+$/;
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toMatch(line);
  // The chat is open here, a second writer if left open: the banner names the explicit hand-over.
  const banner = page.getByRole("status").filter({ hasText: "Copied: cd " });
  await expect(banner).toContainText("close the chat here first");
  await banner.getByRole("button", { name: "Hand to terminal" }).click();
  await expect(page.getByRole("status").filter({ hasText: "handed to the terminal" })).toBeVisible();
  await expect(page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab", { name: /resume me in a terminal/ })).toHaveCount(0);
  // Its row copies the same line, without the warning now that nothing here has it open.
  await page.evaluate(() => navigator.clipboard.writeText(""));
  await showSidebar(page);
  await session(page, "resume me in a terminal").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Copy resume command" }).click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toMatch(line);
  await expect(page.getByRole("status").filter({ hasText: "Copied: cd " })).not.toContainText("close the chat");
});

test("a session opens at once: its tab, title, and a loading screen show while it loads", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "slow to load");
  // Its tab closes, so the sidebar's click opens it again (the chat still runs on the server).
  await tab(page, "slow to load").hover();
  await tab(page, "slow to load").getByRole("button", { name: /^Close / }).click();
  await newChat(page);
  await sendAndWait(page, "shown meanwhile");
  // Hold the chat's snapshot back, as a slow link would.
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route(/\/api\/chats\/[\w-]+$/, async (route) => {
    if (route.request().method() === "GET") await held;
    await route.continue();
  });
  await showSidebar(page);
  await session(page, "slow to load").click();
  const splash = page.getByRole("status", { name: "Opening slow to load" });
  await expect(splash).toBeVisible();
  await expect(page.locator(".chat-header h1")).toHaveText("slow to load");
  await expect(tab(page, "slow to load")).toHaveAttribute("aria-selected", "true");
  release();
  await expect(prompts(page)).toHaveText(["slow to load"]);
  await expect(splash).toHaveCount(0);
  await page.unroute(/\/api\/chats\/[\w-]+$/);
});

test("a long chat draws its end first, then the rest above it", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  for (let i = 1; i <= 9; i++) await sendAndWait(page, `long chat turn ${i}`);
  await newTab(page);
  await page.reload();
  await tab(page, "long chat turn 1").click();
  await expect(prompts(page)).toHaveCount(9);
  await expect(prompts(page).last()).toHaveText("long chat turn 9");
  // The end is what you see first: the scroller lands at its bottom, not partway down.
  await expect
    .poll(() => page.locator(".conversation").evaluate((el) => Math.round(el.scrollHeight - el.scrollTop - el.clientHeight)), { timeout: 10_000 })
    .toBeLessThanOrEqual(1);
});

test("the snooze choices stay inside a window with room for the folded menu only", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "snooze low down");
  await showSidebar(page);
  const row = page.locator(".session-item", { hasText: "snooze low down" }).first().locator(".session");
  const menu = page.getByRole("menu", { name: /^Actions for / });
  await row.click({ button: "right" });
  const at = await menu.evaluate((el) => (el as HTMLElement).offsetTop + (el as HTMLElement).offsetHeight);
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  // The folded menu just fits under its row; its choices do not.
  await page.setViewportSize({ width: 1280, height: Math.ceil(at) + 24 });
  await row.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Snooze", exact: true }).click();
  await expect(page.locator(".menu-fold .collapse.is-settled")).toHaveCount(1);
  const box = (await menu.boundingBox())!;
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.y + box.height).toBeLessThanOrEqual(page.viewportSize()!.height);
  await page.getByRole("menuitem", { name: "Archive", exact: true }).hover({ timeout: 5_000 });
  await page.getByRole("menuitem", { name: "Until a time…" }).click({ timeout: 5_000 });
  await expect(page.getByRole("dialog", { name: "Snooze until" })).toBeVisible();
});

test("a session can be snoozed until a time you pick", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "snooze me later");
  await showSidebar(page);
  const row = page.locator(".session-item", { hasText: "snooze me later" }).first();
  await row.locator(".session").click({ button: "right" });
  // The snooze choices fold under their one row: a picked time is one press deeper.
  await page.getByRole("menuitem", { name: "Snooze", exact: true }).click();
  await page.getByRole("menuitem", { name: "Until a time…" }).click();
  const dialog = page.getByRole("dialog", { name: "Snooze until" });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel("Wake it at").fill("2027-03-04T09:30");
  await dialog.getByRole("button", { name: "Snooze", exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByTestId("toast")).toContainText("snooze me later");
  await expect(page.locator(".session-item", { hasText: "snooze me later" })).toHaveCount(0);
  // Under "N snoozed" until then, and waking it puts it back for good.
  await page.getByRole("button", { name: "1 snoozed" }).click();
  const back = page.locator(".session-item", { hasText: "snooze me later" });
  await expect(back).toHaveCount(1);
  await back.first().locator(".session").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Wake now" }).click();
  await expect(page.getByRole("button", { name: "1 snoozed" })).toHaveCount(0);
});

test("a session can be marked unread, and opening it marks it read", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "unread me");
  await showSidebar(page);
  const row = page.locator(".session-item", { hasText: "unread me" }).first();
  await row.locator(".session").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Mark unread" }).click();
  await expect(row.locator(".session-unread")).toHaveCount(0);
  await expect(row.locator(".session-title")).toHaveCSS("font-weight", "600");
  await expect(row.locator(".visually-hidden", { hasText: "Unread" })).toHaveCount(1);
  // Opening it here reads it: the weight and its assistive text both go.
  await row.locator(".session").click();
  await expect(row.locator(".session-title")).toHaveCSS("font-weight", "400");
  await expect(row.locator(".visually-hidden", { hasText: "Unread" })).toHaveCount(0);
});

test("a session can be snoozed until the limit resets", async ({ page }) => {
  // The fake harness reports no limits: stand in for a limited account with a reset ahead.
  const reset = Date.now() + 2 * 3_600_000;
  await page.route("**/api/limits", (route) =>
    route.fulfill({
      json: {
        accounts: [{ id: "claude", source: "Claude Code", provider: "anthropic", limited: true, at: Date.now(), windows: [{ label: "5 hours", used: 1, resetsAt: reset }] }],
        errors: [],
      },
    }),
  );
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "limit snooze me");
  await showSidebar(page);
  const row = page.locator(".session-item", { hasText: "limit snooze me" }).first();
  await row.locator(".session").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Snooze", exact: true }).click();
  await page.getByRole("menuitem", { name: "Until the limit resets" }).click();
  await expect(page.getByTestId("toast")).toContainText("limit snooze me");
  await expect(page.locator(".session-item", { hasText: "limit snooze me" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "1 snoozed" })).toBeVisible();
});

test("a project's folder shows its own monogram", async ({ page }) => {
  // The monogram hangs on the folder head, which is the grouped view's.
  await useProjectsView(page);
  await signInAndOpen(page, "beta");
  await sendAndWait(page, "a beta chat for the monogram");
  await signInAndOpen(page);
  await showSidebar(page);
  // The focus head no longer repeats the badge; project identity belongs on its switch menu.
  await page.getByTestId("focused-project").locator(".focus-switch").click();
  const badge = page.locator(".focus-menu [role='menuitemradio']").filter({ hasText: "alpha" }).locator(".project-badge");
  await expect(badge).toHaveText("A");
  await expect(badge).toHaveAttribute("data-slot", /^[1-4]$/);
  await expect(badge).toHaveCSS("filter", "none");
  await expect(badge).not.toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
});

test("a project's icon is picked from glyphs and colours, and every device sees it", async ({ page, browser }) => {
  await useProjectsView(page);
  // The folder head this test drives needs focus mode, which needs a second project with a session.
  await signInAndOpen(page, "beta");
  await sendAndWait(page, "a beta chat for the folder icon");
  await signInAndOpen(page);
  await sendAndWait(page, "an alpha chat for the folder icon");
  await showSidebar(page);
  const head = page.getByTestId("focused-project");
  const alphaBadge = () => page.locator(".focus-menu [role='menuitemradio']").filter({ hasText: "alpha" }).locator(".project-badge");
  // The folder switcher, not the "New chat in alpha" button beside it.
  await head.locator(".focus-switch").click();
  await page.getByRole("menuitem", { name: "Set an icon…" }).click();
  const dialog = page.getByRole("dialog", { name: /^Icon for / });
  await dialog.getByRole("radiogroup", { name: "Glyph" }).getByRole("radio", { name: "Lab" }).click();
  await dialog.getByRole("radiogroup", { name: "Colour" }).getByRole("radio", { name: "Colour 5" }).click();
  // The preview is the badge as it will be.
  await expect(dialog.locator(".icon-preview .project-badge")).toHaveAttribute("data-face", "glyph");
  await expect(dialog.locator(".icon-preview .project-badge")).toHaveAttribute("data-slot", "5");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toBeHidden();
  await expect(head.locator(".focus-switch .project-badge")).toHaveAttribute("data-slot", "5");
  // A letter or an emoji instead of a glyph.
  await head.locator(".focus-switch").click();
  await page.getByRole("menuitem", { name: "Set an icon…" }).click();
  await dialog.getByLabel("Or a letter or emoji").fill("★");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toBeHidden();
  await head.locator(".focus-switch").click();
  await expect(alphaBadge()).toHaveText("★");
  await page.keyboard.press("Escape");
  // It is the server's: another browser (another device) shows it too.
  const other = await browser.newContext();
  const second = await other.newPage();
  await useProjectsView(second);
  await signInAndOpen(second);
  await showSidebar(second);
  await second.getByTestId("focused-project").locator(".focus-switch").click();
  await expect(second.locator(".focus-menu [role='menuitemradio']").filter({ hasText: "alpha" }).locator(".project-badge")).toHaveText("★");
  await other.close();
  // "Use automatic" drops the pick.
  await head.locator(".focus-switch").click();
  await page.getByRole("menuitem", { name: "Set an icon…" }).click();
  await dialog.getByRole("button", { name: "Use automatic" }).click();
  await expect(dialog).toBeHidden();
  await head.locator(".focus-switch").click();
  await expect(alphaBadge()).not.toHaveText("★");
});

test("a selection of sessions can be settled at once, and undone", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first selectable");
  await newTab(page);
  await sendAndWait(page, "second selectable");
  await showSidebar(page);
  const row = (name: string) => page.locator(".session-item", { hasText: name }).first();

  await row("first selectable").locator(".session").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Select sessions" }).click();
  const bar = page.locator(".selection-bar");
  await expect(bar).toContainText("1 selected");
  // Shift extends from the anchor to the row clicked, in the order shown.
  await row("second selectable").locator(".session").click({ modifiers: ["Shift"] });
  await expect(bar).toContainText("2 selected");
  await bar.getByRole("button", { name: "Settle" }).click();
  await expect(page.getByTestId("toast")).toContainText("2 sessions updated");
  await expect(page.locator(".session-item", { hasText: "first selectable" })).toHaveCount(0);
  await expect(page.locator(".session-item", { hasText: "second selectable" })).toHaveCount(0);
  await expect(bar).toHaveCount(0);

  // One undo puts both back.
  await page.locator(".chat-header h1").click();
  await page.keyboard.press("Control+KeyZ");
  await expect(page.locator(".session-item", { hasText: "first selectable" })).toHaveCount(1);
  await expect(page.locator(".session-item", { hasText: "second selectable" })).toHaveCount(1);
});

test("the shown tab's underline glides to the tab picked, and reduced motion makes it jump", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "glide alpha");
  await newTab(page);
  await sendAndWait(page, "glide beta");
  const line = page.locator(".tab-active-line");
  await expect(line).toBeVisible();
  const betaBox = (await tab(page, "glide beta").boundingBox())!;
  // On the second tab, the line sits inside its span.
  const onBeta = (await line.boundingBox())!;
  expect(onBeta.x + onBeta.width / 2).toBeGreaterThanOrEqual(betaBox.x);
  expect(onBeta.x + onBeta.width / 2).toBeLessThanOrEqual(betaBox.x + betaBox.width);

  // Picking the first tab starts a glide: the line's transition moves both edges.
  await tab(page, "glide alpha").click();
  const transition = await line.evaluate((node) => getComputedStyle(node).transitionProperty);
  expect(transition).toContain("left");
  await expect.poll(async () => {
    const b = (await line.boundingBox())!;
    const a = (await tab(page, "glide alpha").boundingBox())!;
    return b.x + b.width / 2 >= a.x && b.x + b.width / 2 <= a.x + a.width;
  }).toBe(true);
  // Reduced motion: the glide has no duration at all.
  await page.emulateMedia({ reducedMotion: "reduce" });
  expect(await line.evaluate((node) => getComputedStyle(node).transitionDuration)).toBe("0s");
});

test("a distant keyboard jump arrives without sweeping, and Simple bars lands at once", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "glide alpha");
  await newTab(page);
  await sendAndWait(page, "glide beta");
  await newTab(page);
  await sendAndWait(page, "glide gamma");
  await rest(page);
  const line = page.locator(".tab-active-line");
  await expect(line).toBeVisible();
  const target = (await tab(page, "glide alpha").boundingBox())!;
  await tab(page, "glide beta").focus();
  const recorder = page.evaluate(() => new Promise<Array<{ left: number; opacity: number }>>((resolve) => {
    const frames: Array<{ left: number; opacity: number }> = [];
    const tick = () => {
      const face = document.querySelector<HTMLElement>(".tab-active-line");
      if (face) frames.push({ left: face.getBoundingClientRect().left, opacity: Number(getComputedStyle(face).opacity) });
      if (frames.length >= 12) resolve(frames);
      else requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }));
  await page.keyboard.press("Home");
  await page.keyboard.press("Enter");
  await expect(tab(page, "glide alpha")).toHaveAttribute("aria-selected", "true");
  const arrived = await recorder;
  const moving = arrived.filter((f) => f.opacity < 1);
  expect(moving.length, "the keyboard arrival has observable frames").toBeGreaterThan(0);
  expect(arrived.slice(arrived.findIndex((f) => f.opacity < 1)).every((f) => Math.abs(f.left - target.x) < 1), `a distant keyboard jump does not cross intermediate tabs: ${JSON.stringify({ target, arrived })}`).toBe(true);
  expect(arrived.some((f) => f.opacity > 0 && f.opacity < 1), "TAB_IN arrives in place with no text movement").toBe(true);
  await page.evaluate(() => document.documentElement.removeAttribute("data-fluid-effects"));
  await page.evaluate(() => window.dispatchEvent(new Event("awui:motion-preference")));
  // The click returns before the page has drawn the choice; the line is in place by the time the tab says it is shown.
  await tab(page, "glide beta").click();
  await expect(tab(page, "glide beta")).toHaveAttribute("aria-selected", "true");
  const beta = (await tab(page, "glide beta").boundingBox())!;
  expect((await line.boundingBox())!.x).toBeCloseTo(beta.x, 0);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await tab(page, "glide gamma").click();
  await expect(tab(page, "glide gamma")).toHaveAttribute("aria-selected", "true");
  const gamma = (await tab(page, "glide gamma").boundingBox())!;
  expect((await line.boundingBox())!.x).toBeCloseTo(gamma.x, 0);
  expect(await line.evaluate((el) => el.getAnimations().length)).toBe(0);
});

test("a tab is named by its title and live state, not by its harness or ✕", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "please ask first");
  await expect(page.getByTestId("approval-card")).toBeVisible();
  const asking = tab(page, "please ask first");
  // The state is in the name exactly as the tab paints it; the harness word and the ✕'s label are not.
  await expect(asking).toHaveAccessibleName("please ask first · Needs you");
  await expect(asking).not.toHaveAccessibleName(/Fake|Close/);
  // The ✕ remains its own action with its own name.
  await expect(asking.getByRole("button", { name: "Close please ask first" })).toHaveCount(1);
});

test("every tab reserves the ✕'s slot; a hidden ✕ is not hittable and the drawn one stays clear of the title", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first short tab");
  await newTab(page);
  await sendAndWait(page, "second short tab");
  const first = tab(page, "first short tab");
  const second = tab(page, "second short tab");
  const firstClose = first.getByRole("button", { name: /^Close / });
  // Two tabs fit: a hidden ✕ must not be mistaken for the strip cutting a tab off.
  await expect(page.getByRole("button", { name: "Open all tabs" })).toHaveCount(0);
  await rest(page);

  // The inactive tab paints no ✕, yet holds its slot: the title stops where it does on the shown tab.
  await expect(firstClose).toHaveCSS("opacity", "0");
  await expect(firstClose).toHaveCSS("pointer-events", "none");
  const idleGap = await rightGap(first);
  expect(idleGap).toBeGreaterThanOrEqual(33);

  // The shown tab always paints its ✕, in the same slot and with the same gap before it.
  await expect(second.getByRole("button", { name: /^Close / })).toHaveCSS("opacity", "1");
  expect(await rightGap(second)).toBeCloseTo(idleGap, 0);
  await expect.poll(() => closeClearance(second)).toBeGreaterThanOrEqual(6);
  await expect.poll(() => closeClearance(first)).toBeGreaterThanOrEqual(6);

  // Hovering an inactive tab paints the ✕ without reserving anything new: the slot was already there.
  await first.hover();
  await expect(firstClose).toHaveCSS("opacity", "1");
  await expect(firstClose).toHaveCSS("pointer-events", "auto");
  expect(await rightGap(first)).toBeCloseTo(idleGap, 0);
  await expect.poll(() => closeClearance(first)).toBeGreaterThanOrEqual(6);
  // Hovering the shown tab changes nothing about that allocation either.
  await second.hover();
  expect(await rightGap(second)).toBeCloseTo(idleGap, 0);

  // The invisible ✕ is not the hit target for its own place: the tab is. (Pointing at it reveals it, so the
  // pointer-free hit test is what counts.)
  await rest(page);
  const hitAtClose = await first.evaluate((el) => {
    const box = el.querySelector(".session-tab-close")!.getBoundingClientRect();
    const at = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
    return at !== null && at.closest(".session-tab-close") !== null;
  });
  expect(hitAtClose).toBe(false);
});

test("a tab keeps its own box through hover, focus and selection", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "stable alpha");
  await newTab(page);
  // Two tabs, so a neighbour's shift would be visible too; each is measured against its own earlier box.
  await sendAndWait(page, "stable bravo");
  const alpha = tab(page, "stable alpha");
  const bravo = tab(page, "stable bravo");
  await rest(page);
  const alphaIdle = await boxOfTab(alpha);
  const bravoIdle = await boxOfTab(bravo);

  // Hovering a tab tints it; it does not widen it, and it moves no neighbour.
  await alpha.hover();
  expectSameBox(await boxOfTab(alpha), alphaIdle);
  expectSameBox(await boxOfTab(bravo), bravoIdle);
  await rest(page);
  expectSameBox(await boxOfTab(alpha), alphaIdle);

  // Focus brings the ✕ in as well (focus-within), with the same result.
  await alpha.focus();
  expectSameBox(await boxOfTab(alpha), alphaIdle);

  // The shown tab is a different paint, not a different size: both tabs keep the box they had.
  await alpha.click();
  await expect(alpha).toHaveAttribute("aria-selected", "true");
  await rest(page);
  expectSameBox(await boxOfTab(alpha), alphaIdle);
  expectSameBox(await boxOfTab(bravo), bravoIdle);

  await bravo.click();
  await expect(bravo).toHaveAttribute("aria-selected", "true");
  await rest(page);
  expectSameBox(await boxOfTab(alpha), alphaIdle);
  expectSameBox(await boxOfTab(bravo), bravoIdle);
  // Each tab's own box again, from the other's side of the comparison: neither moved for the other's gain.
});

test("a tab's box holds while it works, finishes out of sight, and swaps its dot for the ✕", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow please");
  await newTab(page);
  const background = tab(page, "slow please");
  await rest(page);

  // Running: the ring takes the mark slot, and the title keeps its left edge.
  await expect(background.getByRole("img", { name: "Working" })).toBeVisible();
  const working = await boxOfTab(background);
  const inset = await titleInset(background);
  await sendAndWait(page, "meanwhile here");
  await rest(page);

  // Finished while away: the unread dot goes where the ✕ goes, out of the flow, so nothing widens.
  await expect(background.getByRole("img", { name: "Finished while away" })).toBeVisible({ timeout: 20_000 });
  expectSameBox(await boxOfTab(background), working);
  expect(await titleInset(background)).toBeCloseTo(inset, 0);
  // Its dot holds the ✕'s slot, so the title still stops before it.
  await expect.poll(() => rightGap(background)).toBeGreaterThanOrEqual(33);

  // Hovering swaps the dot for the ✕ in that same slot, and the box still answers to nothing.
  await background.hover();
  await expect(background.getByRole("button", { name: /^Close / })).toHaveCSS("opacity", "1");
  await expect(background.getByRole("img", { name: "Finished while away" })).toHaveCount(0);
  await expect.poll(() => closeClearance(background)).toBeGreaterThanOrEqual(6);
  expectSameBox(await boxOfTab(background), working);
  await rest(page);
  expectSameBox(await boxOfTab(background), working);
  expect(await titleInset(background)).toBeCloseTo(inset, 0);
});

test("a strip too narrow for every tab lists them all by full title", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 800 });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "overflow one: the first tab with a long title");
  // Six tabs is where the 120px floor stops fitting a 720px strip: the tabs give their titles up rather than
  // scroll until even the floor cannot fit.
  for (const title of [
    "overflow two: the second tab with a long title",
    "overflow three: the third tab with a long title",
    "overflow four: the fourth tab with a long title",
    "overflow five: the fifth tab with a long title",
    "overflow six: the sixth tab with a long title",
  ]) {
    await newTab(page);
    await sendAndWait(page, title);
  }
  await expect(tabs(page)).toHaveCount(6);
  const openAll = page.getByRole("button", { name: "Open all tabs" });
  await expect(openAll).toBeVisible();
  await expect(openAll).toHaveAttribute("aria-haspopup", "menu");
  await expect(openAll).toHaveAttribute("aria-expanded", "false");
  // A tab that starts past the strip's visible width still has its underline, as wide as the tab: the face is
  // placed in the strip's content coordinates, so the far inset never collapses it to nothing.
  const lastTab = tab(page, "overflow six");
  await expect.poll(async () => (await underlineOf(lastTab))?.width ?? 0).toBeGreaterThan(1);
  expect((await underlineOf(lastTab))?.dy).toBeLessThanOrEqual(1);

  await openAll.click();
  await expect(openAll).toHaveAttribute("aria-expanded", "true");
  const menu = page.getByRole("menu", { name: "All tabs" });
  const items = menu.getByRole("menuitem");
  await expect(items).toHaveCount(6);
  // Full titles, not the strip's clipped paint, and the shown tab is marked.
  await expect(items.nth(0)).toContainText("overflow one: the first tab with a long title");
  await expect(items.nth(5)).toContainText("overflow six: the sixth tab with a long title");
  await expect(items.nth(5)).toHaveAttribute("aria-current", "true");
  // It hangs inside the window, under the strip.
  const box = (await menu.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(8);
  expect(box.x + box.width).toBeLessThanOrEqual(720 - 8 + 1);

  // Picking one shows that tab, closes the list, and hands the focus back.
  await items.nth(0).click();
  await expect(prompts(page)).toHaveText(["overflow one: the first tab with a long title"]);
  await expect(menu).toHaveCount(0);
  await expect(openAll).toBeFocused();
  // And the underline follows it there: the same width as that tab, on its two edges, with the strip scrolled
  // the other way.
  const firstTab = tab(page, "overflow one");
  await expect.poll(async () => (await underlineOf(firstTab))?.dx ?? 99).toBeLessThanOrEqual(1);
  expect((await underlineOf(firstTab))?.width).toBeGreaterThan(1);

  // Escape closes it too.
  await openAll.click();
  await expect(menu).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(openAll).toBeFocused();
});
test("pointer edges lead and lag and reversal keeps the drawn face inside its tabs", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "motion one");
  await newTab(page);
  await sendAndWait(page, "motion two");
  await newTab(page);
  await sendAndWait(page, "motion three");
  await rest(page);
  const first = await boxOfTab(tab(page, "motion one"));
  const last = await boxOfTab(tab(page, "motion three"));
  const line = page.locator(".tab-active-line");
  await expect.poll(async () => (await line.boundingBox())!.x).toBeCloseTo(last.x, 0);
  const { frames, turn } = await tabs(page).evaluateAll(async (nodes) => {
    const face = document.querySelector(".tab-active-line")!;
    const frames: { left: number; right: number }[] = [];
    const tick = () => new Promise<number>((resolve) => requestAnimationFrame(resolve));
    // Step the browser's real inset transitions at 60 Hz. Start each clock when React
    // commits the selection, so a busy test host cannot spend the flight waiting for a click.
    const sample = async (index: number, count: number) => {
      const tab = nodes[index] as HTMLElement;
      tab.click();
      while (tab.getAttribute("aria-selected") !== "true") await tick();
      const edges = face.getAnimations().filter((a) => a instanceof CSSTransition);
      for (const edge of edges) edge.pause();
      for (let i = 0; i <= count; i++) {
        await tick();
        for (const edge of edges) edge.currentTime = i * 1000 / 60;
        const { left, right } = face.getBoundingClientRect();
        frames.push({ left, right });
      }
    };
    await sample(0, 9);
    const turn = frames.length - 1;
    await sample(2, 30);
    return { frames, turn };
  });
  const end = last.x + last.width;
  const mid = frames[turn]!;
  expect(mid.left).toBeLessThan(first.x + 0.1 * (last.x - first.x));
  expect(mid.right).toBeGreaterThan(first.x + first.width + 0.05 * (last.x - first.x));
  expect(frames[turn + 1]!.left).toBeCloseTo(mid.left, 0);
  expect(frames[turn + 1]!.right).toBeCloseTo(mid.right, 0);
  for (const { left, right } of frames) {
    expect(left).toBeGreaterThanOrEqual(first.x - 1);
    expect(left).toBeLessThanOrEqual(last.x + 1);
    expect(right).toBeGreaterThanOrEqual(first.x + first.width - 1);
    expect(right).toBeLessThanOrEqual(end + 1);
    expect(right - left).toBeGreaterThanOrEqual(Math.min(first.width, last.width) - 1);
  }
  expect(frames.at(-1)!.left).toBeCloseTo(last.x, 0);
  expect(frames.at(-1)!.right).toBeCloseTo(end, 0);
});

test("closing a running tab leaves its run going, and the notice brings it back", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "the one beside it");
  await newTab(page);
  await send(page, "slow and put away");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await tab(page, "slow and put away").getByRole("button", { name: /^Close / }).click();
  // No question asked: nothing was stopped.
  await expect(page.getByRole("dialog", { name: "Stop and close chat" })).toHaveCount(0);
  await expect(prompts(page)).toHaveText(["the one beside it"]);
  const notice = page.locator(".toast", { hasText: "“slow and put away” keeps running." });
  await expect(notice).toBeVisible();
  await notice.getByRole("button", { name: "Reopen" }).click();
  await expect(prompts(page)).toHaveText(["slow and put away"]);
  await expect(page.getByTestId("answer").last()).toContainText("Echo: slow and put away", { timeout: 20_000 });
});

test("a running tab's menu stops and closes its chat, after asking", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow to be stopped");
  await newTab(page);
  const background = tab(page, "slow to be stopped");
  await expect(background.getByRole("img", { name: "Working" })).toBeVisible();
  await background.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Stop and close chat" }).click();
  await page.getByRole("dialog", { name: "Stop and close chat" }).getByRole("button", { name: "Stop and close" }).click();
  await expect(background).toHaveCount(0);
  // An idle tab's menu has nothing to stop.
  await tabs(page).last().click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "Close tab" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Stop and close chat" })).toHaveCount(0);
});

test("an unsent chat's words survive leaving, a reload, and closing its tab", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "a chat that was sent");
  const box = page.getByRole("textbox", { name: "Message" });
  // The start screen belongs to no tab here; leaving it gives its words one.
  await newChat(page);
  await box.fill("half a thought");
  await tab(page, "a chat that was sent").click();
  await expect(prompts(page)).toHaveText(["a chat that was sent"]);
  await expect(tab(page, "half a thought")).toBeVisible();
  await tab(page, "half a thought").click();
  await expect(box).toHaveText("half a thought");
  await page.reload();
  await expect(box).toHaveText("half a thought", { timeout: 20_000 });
  // Restoring it asks for nothing: its folder is known.
  await expect(page.locator(".banner")).toHaveCount(0);
  await tab(page, "half a thought").getByRole("button", { name: /^Close / }).click();
  await expect(tab(page, "half a thought")).toHaveCount(0);
  await page.locator(".toast", { hasText: "Unsent chat “half a thought” closed." }).getByRole("button", { name: "Undo" }).click();
  await expect(box).toHaveText("half a thought");
});

test("words on a start screen with no tab come back after a reload", async ({ page }) => {
  await signInAndOpen(page);
  const box = page.getByRole("textbox", { name: "Message" });
  await box.fill("typed and reloaded");
  await page.reload();
  await expect(box).toHaveText("typed and reloaded", { timeout: 20_000 });
  await sendAndWait(page, "typed and sent");
  await page.reload();
  await expect(prompts(page)).toHaveText(["typed and sent"]);
});
