// The chats open in this browser and where they are listed: the strip by default only while there is another chat to
// go to, or a section in the sidebar (Settings → This device → Open chats), and the header's button while that is folded.
import { expect, type Page, test } from "@playwright/test";
import { newChat, send, sendAndWait, showSidebar, signInAndOpen } from "./helpers.js";

const strip = (page: Page) => page.getByRole("tablist", { name: "Open tabs" });
const list = (page: Page) => page.getByRole("navigation", { name: "Open chats" });
const row = (page: Page, name: RegExp) => list(page).getByRole("listitem").filter({ has: page.getByRole("button", { name }) });
const prompts = (page: Page) => page.getByTestId("user-prompt");
const box = (page: Page) => page.getByRole("textbox", { name: "Message" });
const listInSidebar = (page: Page) => page.addInitScript(() => window.localStorage.setItem("awui.openChats", JSON.stringify("sidebar")));
const height = (page: Page) => page.locator(".tab-strip").evaluate((el) => el.getBoundingClientRect().height);

test("the strip waits for a second chat, grows in, and folds away again", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "strip alone");
  await expect(strip(page)).toHaveCount(0);
  // The start screen over an open chat: that chat is one to go back to, so it is listed.
  await newChat(page);
  await expect(strip(page).getByRole("tab")).toHaveCount(1);
  await sendAndWait(page, "strip together");
  await expect(strip(page).getByRole("tab")).toHaveCount(2);
  await expect.poll(() => height(page)).toBeGreaterThan(30);
  const headerWas = (await page.locator(".chat-header").boundingBox())!.y;
  // The keyboard's own way out: closing the last tab but one hands it to the message box.
  await strip(page).getByRole("tab", { name: /strip together/ }).focus();
  await page.keyboard.press("Delete");
  await expect(prompts(page)).toHaveText(["strip alone"]);
  await expect(strip(page)).toHaveCount(0);
  expect((await page.locator(".chat-header").boundingBox())!.y).toBeLessThan(headerWas - 30);
  await expect(box(page)).toBeFocused();
});

test("a page that loads with two chats has its strip in place", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "placed one");
  await newChat(page);
  await sendAndWait(page, "placed two");
  await page.reload();
  await expect(strip(page).getByRole("tab")).toHaveCount(2);
  expect(await page.locator(".tab-strip").getAttribute("class")).not.toContain("is-pane-in");
});

test("Settings puts the open chats in the sidebar, always above the chat, or back to automatic", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "place setting one");
  await newChat(page);
  await sendAndWait(page, "place setting two");
  await expect(strip(page)).toBeVisible();
  await expect(list(page)).toBeHidden();
  const choose = async (name: string) => {
    await page.getByRole("button", { name: "Settings", exact: true }).first().click();
    const dialog = page.getByRole("dialog", { name: "Settings" });
    await dialog.getByRole("tab", { name: /This device/ }).click();
    const choice = dialog.getByRole("group", { name: "Open chats" }).getByRole("button", { name });
    await choice.click();
    await expect(choice).toHaveAttribute("aria-pressed", "true");
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
  };
  await choose("Sidebar");
  await expect(strip(page)).toHaveCount(0);
  await expect(list(page).getByRole("listitem")).toHaveCount(2);
  await page.reload();
  await expect(list(page).getByRole("listitem")).toHaveCount(2);
  await choose("Always tabs");
  await expect(list(page)).toBeHidden();
  await strip(page).getByRole("tab", { name: /place setting two/ }).getByRole("button", { name: /^Close / }).click();
  await expect(strip(page).getByRole("tab")).toHaveCount(1);
  await choose("Automatic");
  await expect(strip(page)).toHaveCount(0);
});

test("the sidebar's list opens, closes and says what each chat is doing, drafts included", async ({ page }) => {
  await listInSidebar(page);
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "listed first");
  await expect(list(page)).toHaveCount(0);
  await newChat(page);
  await send(page, "slow and listed");
  await expect(row(page, /^slow and listed · Working$/)).toHaveCount(1);
  await expect(row(page, /^slow and listed/).getByRole("button").first()).toHaveAttribute("aria-current", "page");
  await newChat(page);
  await box(page).fill("words that wait");
  await list(page).getByRole("button", { name: /^listed first/ }).click();
  await expect(prompts(page)).toHaveText(["listed first"]);
  const draft = list(page).getByRole("button", { name: "words that wait · Draft" });
  await expect(draft).toBeVisible();
  await draft.click();
  await expect(box(page)).toHaveText("words that wait");
  await expect(box(page)).toBeFocused();
  // Keys: arrows walk the rows, Enter opens, Delete puts one away and stays in the list.
  await draft.focus();
  // A chat started from the sidebar's button goes in front, as it does in the strip.
  await page.keyboard.press("Home");
  await expect(list(page).getByRole("button", { name: /^slow and listed/ })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(list(page).getByRole("button", { name: /^listed first/ })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(prompts(page)).toHaveText(["listed first"]);
  await draft.focus();
  await page.keyboard.press("Delete");
  await expect(list(page).getByRole("listitem")).toHaveCount(2);
  await expect(list(page).locator(".open-chat").last()).toBeFocused();
  await page.locator(".toast", { hasText: "Unsent chat “words that wait” closed." }).getByRole("button", { name: "Undo" }).click();
  await expect(box(page)).toHaveText("words that wait");
  // It folds like every section of the sidebar, and stays folded.
  await list(page).getByRole("button", { name: "Open chats, 3" }).click();
  await expect(list(page).getByRole("listitem")).toHaveCount(0);
  await page.reload();
  await expect(list(page).getByRole("button", { name: "Open chats, 3" })).toHaveAttribute("aria-expanded", "false");
});

test("with the sidebar folded the list is a button in the header; the palette finds them too", async ({ page }) => {
  await listInSidebar(page);
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "folded one");
  await newChat(page);
  await sendAndWait(page, "folded two");
  await expect(page.getByRole("button", { name: /^Open chats, \d+$/, includeHidden: false }).and(page.locator(".open-chats-button"))).toHaveCount(0);
  await page.getByRole("button", { name: "Collapse sidebar" }).click();
  const button = page.locator(".open-chats-button");
  await expect(button).toHaveAccessibleName("Open chats, 2");
  await button.click();
  const menu = page.getByRole("menu", { name: "Open chats" });
  await expect(menu.getByRole("menuitem")).toHaveCount(2);
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(button).toBeFocused();
  await button.click();
  await menu.getByRole("menuitem", { name: "folded one" }).click();
  await expect(prompts(page)).toHaveText(["folded one"]);
  await expect(menu).toHaveCount(0);
  // The palette's own row, whatever the setting.
  await page.keyboard.press("Control+k");
  await page.getByRole("combobox").fill("open chat: folded two");
  await page.keyboard.press("Enter");
  await expect(prompts(page)).toHaveText(["folded two"]);
  await showSidebar(page);
});
