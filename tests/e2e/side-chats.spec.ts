// GRO-43: a question asked beside a chat. `/btw` and `/side` start a side chat in the parent's own
// harness, it opens beside the chat (or in a tab on a phone), the right rail lists every one of them
// with its own status, and a discard hides its session for good. A side question typed while the
// parent runs is a side question: it is never steered into the parent.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { alwaysShowTabs, contextAside, expectDraft, newChat, openChat, openContext as openPersistentContext, send, sendAndWait, signInAndOpen } from "./helpers.js";

test.use({ viewport: { width: 1440, height: 900 } });

const sidePane = (page: Page) => page.getByRole("region", { name: "Chat beside" });
const rail = (page: Page) => page.getByRole("complementary", { name: "Chat context" });
const sideSection = (page: Page) => rail(page).locator(".context-section-sideChats");

/** A tab's ✕ shows on hover, as the page's own tabs' do. */
async function closeTab(strip: Locator, title: string): Promise<void> {
  await strip.getByRole("tab", { name: title }).hover();
  await strip.getByRole("button", { name: `Close ${title}` }).click();
}

/**
 * At this width half a window has no room for the rail beside its chat, so its groups are drawn only once
 * the chat beside is closed. A test that reads a row closes the pane, then asks for the rail.
 */
async function openContext(page: Page): Promise<void> {
  // Close the side pane; a Context column that was open comes back by itself, else its header button opens it.
  const close = sidePane(page).getByRole("button", { name: "Close the chat beside" });
  // A completion notice can cover the pane button. The header toggles the same pane.
  if (await close.isVisible()) await page.getByRole("button", { name: "Close the chat beside", pressed: true }).click();
  await expect(sidePane(page)).toHaveCount(0);
  // One that comes back by itself must not be toggled shut by the click that asks for it.
  await expect(async () => {
    if (!(await contextAside(page).isVisible())) await openPersistentContext(page);
    await expect(contextAside(page)).toBeVisible({ timeout: 1_000 });
  }).toPass();
  // The detail is drawn: its own heading is the one thing every chat has.
  await expect(rail(page).getByRole("heading", { name: "Active work" })).toBeVisible();
}
const parentPrompts = (page: Page) => page.locator('[data-pane="main"] [data-testid="user-prompt"]');
const sidePrompts = (page: Page) => sidePane(page).locator('[data-testid="user-prompt"]');

/** The open chat's workspace id, for a route that is project-scoped. */
async function workspaceOf(page: Page): Promise<string> {
  const chatId = /chat=([^&]+)/.exec(new URL(page.url()).hash)?.[1] ?? "";
  const snapshot = (await (await page.request.get(`/api/chats/${encodeURIComponent(chatId)}`)).json()) as { workspace: { id: string } };
  return snapshot.workspace.id;
}

/** Type into a composer (the main one by default) and press `button` in that same composer. */
async function command(page: Page, text: string, button = "Send", where: Locator = page.locator('[data-pane="main"]')): Promise<void> {
  await where.getByRole("textbox", { name: "Message" }).fill(text);
  await where.getByRole("button", { name: button, exact: true }).click();
}

/** Every chat request the page made, method and path, so a steer can be told from a side question. */
function watchChatRequests(page: Page): Array<{ method: string; path: string; body: string }> {
  const calls: Array<{ method: string; path: string; body: string }> = [];
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (!url.pathname.startsWith("/api/chats/")) return;
    calls.push({ method: request.method(), path: url.pathname, body: request.postData() ?? "" });
  });
  return calls;
}

test("wide: /btw asks beside the chat, the rail lists it, and a follow-up stays in the side", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await expect(parentPrompts(page)).toHaveCount(1);

  await command(page, "/btw why is it slow");
  const pane = sidePane(page);
  await expect(pane).toBeVisible();
  await expect(pane.getByRole("heading", { name: "why is it slow" })).toBeVisible();
  // The fake harness can enforce read-only, so the header says so, and the mode it used.
  await expect(pane.getByText(/Read-only · fork/)).toBeVisible();
  await expect(pane.getByTestId("side-status")).toHaveText(/Working|Idle/);
  await expect(pane.getByTestId("side-status")).toHaveText("Idle", { timeout: 20_000 });

  // A follow-up is the side chat's own: the parent's transcript keeps its one prompt.
  // (A fork's own transcript opens with what it inherited, so count against what was there, not a fixed number.)
  const before = await sidePrompts(page).count();
  expect(before).toBeGreaterThanOrEqual(1);
  await command(page, "and what changed?", "Send", pane);
  await expect(sidePrompts(page)).toHaveCount(before + 1);
  await expect(sidePrompts(page).last()).toContainText("and what changed?");
  await expect(parentPrompts(page)).toHaveCount(1);

  // The rail lists it with its own status word, under a heading of its own, once the pane gives it room.
  await openContext(page);
  const group = rail(page).getByRole("button", { name: /^Side chats/ });
  await expect(group).toBeVisible();
  await expect(group).toHaveAttribute("aria-expanded", "true");
  const row = sideSection(page).locator(".context-row").first();
  await expect(row).toContainText("why is it slow");
  await expect(row.locator(".context-status")).toHaveText("Done");
  // The card has the rail's own face: a sibling card's radius (--r-lg, resolved), and the 6px stack gap.
  const shape = await sideSection(page).evaluate((card) => {
    const sibling = document.querySelector(".context-section-memory");
    const next = card.nextElementSibling as HTMLElement | null;
    return {
      radius: getComputedStyle(card).borderTopLeftRadius,
      siblingRadius: sibling ? getComputedStyle(sibling).borderTopLeftRadius : null,
      gap: next ? Math.round(next.getBoundingClientRect().top - card.getBoundingClientRect().bottom) : null,
      gapStyle: getComputedStyle(card.parentElement as Element).rowGap,
    };
  });
  expect(shape.radius).toBe("12px");
  expect(shape.siblingRadius).toBe(shape.radius);
  expect(shape.gap).toBe(6);
  expect(shape.gapStyle).toBe("6px");
});

test("a /btw typed while the parent runs is a side question, never a steer", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const calls = watchChatRequests(page);
  // A long run, so the composer offers Steer rather than Send.
  await send(page, "slow turn");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await command(page, "/btw why the slow turn?", "Steer now");
  await expect(sidePane(page)).toBeVisible();
  await expect(sidePane(page).getByRole("heading", { name: "why the slow turn?" })).toBeVisible();
  // The side route was called and no message carried the command into the parent.
  expect(calls.some((call) => call.path.endsWith("/side") && call.method === "POST")).toBe(true);
  expect(calls.some((call) => call.path.endsWith("/messages") && call.body.includes("/btw"))).toBe(false);
  // The parent is still running the turn it had, with only its own two prompts.
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await expect(parentPrompts(page)).toHaveCount(2);
});

test("a side command takes its image along, and a bare one keeps it", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const calls = watchChatRequests(page);
  // A one-pixel PNG, attached the way the composer's own image button reads it.
  await page.locator('[data-pane="main"] input[type="file"]').first().setInputFiles({ name: "dot.png", mimeType: "image/png", buffer: Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64") });
  const staged = page.locator('[data-pane="main"] .composer-images li');
  await expect(staged).toHaveCount(1);
  await command(page, "/btw");
  await expect(page.getByRole("alert").filter({ hasText: "Write a question to go with the attachment: /btw <question>." })).toBeVisible();
  await expect(staged).toHaveCount(1);
  expect(calls.some((call) => call.path.endsWith("/side"))).toBe(false);
  await command(page, "/btw what is in the picture?");
  await expect(sidePane(page).getByRole("heading", { name: "what is in the picture?" })).toBeVisible();
  await expect(staged).toHaveCount(0);
  // The side chat's question shows the picture; the main chat got neither.
  await expect(sidePane(page).getByRole("button", { name: "View image #1" })).toBeVisible();
  await expect(page.locator('[data-pane="main"]').getByRole("button", { name: "View image #1" })).toHaveCount(0);
  expect(calls.some((call) => call.path.endsWith("/messages") && call.body.includes("/btw"))).toBe(false);
});

test("bare /btw reopens the latest side chat without adding a turn, and /side is the same object", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await command(page, "/btw first question");
  const pane = sidePane(page);
  await expect(pane.getByTestId("side-status")).toHaveText("Idle", { timeout: 20_000 });
  const prompts = await sidePrompts(page).count();
  // Close the pane, then ask for it back with no question: no model call, the same child.
  await sidePane(page).getByRole("button", { name: "Close the chat beside" }).click();
  await expect(pane).toHaveCount(0);
  await command(page, "/btw");
  await expect(pane).toBeVisible();
  await expect(pane.getByRole("heading", { name: "first question" })).toBeVisible();
  await expect(sidePrompts(page)).toHaveCount(prompts);
  // The alias makes another side chat of the same kind, and the rail carries both rows.
  await command(page, "/side second question");
  await expect(sidePane(page).getByRole("heading", { name: "second question" })).toBeVisible();
  await openContext(page);
  await expect(sideSection(page).locator(".context-row")).toHaveCount(2);
});

test("Ask about this turn makes a row with that turn's scope", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await sendAndWait(page, "second turn");
  await page.locator('[data-testid="turn"]').first().getByRole("button", { name: "More actions for this reply" }).click();
  await page.getByRole("menuitem", { name: "Ask about this turn" }).click();
  const dialog = page.getByRole("dialog", { name: /Ask about turn 1/ });
  await expect(dialog).toBeVisible();
  // The fake enforces read-only, so the dialog promises no write surface, and no change to this chat.
  await expect(dialog).toContainText("It reads and answers in a separate side chat. Nothing is added to this conversation.");
  await dialog.getByLabel("Question about this turn").fill("why that way?");
  await dialog.getByRole("button", { name: "Ask", exact: true }).click();
  await expect(sidePane(page)).toBeVisible();
  await expect(sidePane(page).getByRole("heading", { name: "why that way?" })).toBeVisible();
  await expect(parentPrompts(page)).toHaveCount(2);
});

test("a new side chat picks who answers: another harness and model, and says where the text goes", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  // With no side chat to reopen, a bare /btw asks for the question instead of failing.
  await command(page, "/btw");
  const dialog = page.getByRole("dialog", { name: "New side chat" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("button", { name: /Fake Echo/ })).toBeVisible();
  await expect(dialog).not.toContainText("goes to");
  await dialog.getByRole("button", { name: /Agent for this side chat/ }).click();
  await page.getByRole("option", { name: /Fake B/ }).click();
  await expect(dialog).toContainText("This conversation's text goes to Fake B.");
  await dialog.getByRole("button", { name: /Model/ }).click();
  await page.getByRole("option", { name: /Fake Slow/ }).first().click();
  const calls = watchChatRequests(page);
  await dialog.getByLabel("Side question").fill("a second view?");
  await dialog.getByLabel("Side question").press("Enter");
  await expect(sidePane(page).getByRole("heading", { name: "a second view?" })).toBeVisible();
  await expect(sidePane(page).locator(".badge-harness")).toHaveText("Fake B");
  const asked = JSON.parse(calls.find((call) => call.path.endsWith("/side"))?.body ?? "{}") as Record<string, unknown>;
  expect(asked).toMatchObject({ harnessId: "fake-b", model: "fake/slow" });
  await expect(parentPrompts(page)).toHaveCount(1);
  // The rail offers another one beside the rows it lists.
  await openContext(page);
  await sideSection(page).getByRole("button", { name: "New side chat" }).click();
  await expect(dialog).toBeVisible();
});

test("a side approval shows Needs attention in the rail, and the row opens it", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await command(page, "/btw ask me something");
  // Wait for the pane before closing it: one that arrives after Context has opened takes the slot from it.
  await expect(sidePane(page)).toBeVisible();
  // Close the pane first: the row is the way back to the waiting card, and the rail has no width beside it.
  await openContext(page);
  const row = sideSection(page).locator(".context-row").first();
  await expect(row.locator(".context-status")).toHaveText("Needs attention", { timeout: 20_000 });
  await row.getByRole("button", { name: /^Open / }).click();
  await expect(sidePane(page)).toBeVisible();
  await expect(sidePane(page).locator('[data-testid="approval-card"]')).toBeVisible();
  // The parent never saw the request.
  await expect(page.locator('[data-pane="main"] [data-testid="approval-card"]')).toHaveCount(0);
});

test("discard hides the side chat for good, and a reload keeps the parent link and the list clean", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await openPersistentContext(page);
  await command(page, "/btw a question worth discarding");
  const pane = sidePane(page);
  await expect(pane.getByTestId("side-status")).toHaveText("Idle", { timeout: 20_000 });

  // Reload first: the parent's snapshot carries its children again, so the rail still lists them.
  await page.reload();
  await openContext(page);
  await expect(sideSection(page).locator(".context-row")).toHaveCount(1);
  // …and the sidebar's own session list never shows the side chat.
  const sessions = (await (await page.request.get("/api/sessions")).json()) as { sessions: Array<{ title: string }> };
  expect(sessions.sessions.some((s) => s.title.startsWith("a question worth discarding"))).toBe(false);

  await rail(page).getByRole("button", { name: /^Open a question worth discarding/ }).click();
  await expect(pane.getByTestId("side-status")).toHaveText("Idle");
  // The pane's own discard asks once, then hides the session and the row.
  await page.getByRole("button", { name: "Discard", exact: true }).click();
  await page.getByRole("button", { name: "Confirm: Discard" }).click();
  await expect(sideSection(page)).toHaveCount(0);
  await page.reload();
  await openContext(page);
  await expect(sideSection(page)).toHaveCount(0);
  // A discarded session cannot be resumed as an ordinary chat either.
  const native = (await (await page.request.get(`/api/harnesses/fake/sessions?workspaceId=${await workspaceOf(page)}`)).json()) as { sessions: Array<{ title: string }> };
  expect(native.sessions.some((s) => s.title.startsWith("a question worth discarding"))).toBe(false);
});

test("side chats open as tabs: each keeps its draft, closing a tab shows its neighbour and discards nothing, and + asks a new one", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await command(page, "/btw first side question");
  const pane = sidePane(page);
  await expect(pane.getByRole("heading", { name: "first side question" })).toBeVisible();
  await expect(pane.getByTestId("side-status")).toHaveText("Idle", { timeout: 20_000 });
  await command(page, "/btw second side question");
  await expect(pane.getByRole("heading", { name: "second side question" })).toBeVisible();
  await expect(pane.getByTestId("side-status")).toHaveText("Idle", { timeout: 20_000 });
  // One strip, two tabs, in the order they were opened; the second is the one on show.
  const strip = pane.getByRole("tablist", { name: "Chats beside" });
  await expect(strip.getByRole("tab")).toHaveCount(2);
  await expect(strip.getByRole("tab").nth(0)).not.toHaveAttribute("aria-selected", "true");
  await expect(strip.getByRole("tab").nth(1)).toHaveAttribute("aria-selected", "true");
  // A draft typed in each stays with its own chat when the other tab is shown.
  const box = () => pane.getByRole("textbox", { name: "Message" });
  await box().fill("a draft for the second");
  await strip.getByRole("tab").nth(0).click();
  await expect(pane.getByRole("heading", { name: "first side question" })).toBeVisible();
  await expectDraft(box()).toBe("");
  await box().fill("a draft for the first");
  await strip.getByRole("tab").nth(1).click();
  await expect(pane.getByRole("heading", { name: "second side question" })).toBeVisible();
  await expectDraft(box()).toBe("a draft for the second");
  await strip.getByRole("tab").nth(0).click();
  await expectDraft(box()).toBe("a draft for the first");
  // Closing a tab only hides it: the neighbour is shown, and the side chat is still listed.
  await closeTab(strip, "first side question");
  await expect(strip.getByRole("tab")).toHaveCount(1);
  await expect(pane.getByRole("heading", { name: "second side question" })).toBeVisible();
  await expectDraft(box()).toBe("a draft for the second");
  // The + asks a new side question with the form.
  await pane.getByRole("button", { name: "Open another chat here" }).click();
  await page.getByRole("menuitem", { name: "New side chat" }).click();
  await expect(page.getByRole("dialog", { name: "New side chat" })).toBeVisible();
  await page.keyboard.press("Escape");
  // The menu lists every side chat of the parent, and one of them opens as a tab again.
  await pane.getByRole("button", { name: "All side chats" }).click();
  const menu = page.getByRole("menu", { name: "All side chats" });
  await expect(menu.getByRole("menuitem")).toHaveCount(2);
  await menu.getByRole("menuitem", { name: /first side question/ }).click();
  await expect(strip.getByRole("tab")).toHaveCount(2);
  await expect(pane.getByRole("heading", { name: "first side question" })).toBeVisible();
  await expectDraft(box()).toBe("a draft for the first");
  // Discard removes its tab and shows the neighbour; the rail then lists one side chat.
  await pane.getByRole("button", { name: "Discard", exact: true }).click();
  await page.getByRole("button", { name: "Confirm: Discard" }).click();
  await expect(strip.getByRole("tab")).toHaveCount(1);
  await expect(pane.getByRole("heading", { name: "second side question" })).toBeVisible();
  await openContext(page);
  await expect(sideSection(page).locator(".context-row")).toHaveCount(1);
});

test("a running side chat is not one that needs you, and closing its tab in the background leaves the pane alone", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await command(page, "/btw slow and long digging");
  const pane = sidePane(page);
  const strip = pane.getByRole("tablist", { name: "Chats beside" });
  await expect(strip.getByRole("tab", { name: "slow and long digging · Running" })).toBeVisible();
  await command(page, "/btw a quick one");
  await expect(pane.getByRole("heading", { name: "a quick one" })).toBeVisible();
  // It works on, out of sight, and asks for nobody.
  await expect(strip.getByRole("tab", { name: "slow and long digging · Running" })).toBeVisible();
  await expect(pane.getByRole("button", { name: "All side chats", exact: true })).toBeVisible();
  const box = pane.getByRole("textbox", { name: "Message" });
  await box.fill("still typing here");
  await closeTab(strip, "slow and long digging");
  await expect(strip.getByRole("tab")).toHaveCount(1);
  await expect(pane.getByRole("heading", { name: "a quick one" })).toBeVisible();
  await expectDraft(box).toBe("still typing here");
  // One that waits for an answer does say so.
  await command(page, "/btw ask me something");
  await expect(strip.getByRole("tab", { name: /ask me something · Needs attention/ })).toBeVisible({ timeout: 20_000 });
  await strip.getByRole("tab", { name: /a quick one/ }).click();
  await expect(pane.getByRole("button", { name: "All side chats, one needs you" })).toBeVisible();
  // The last tab closed ends the pane; the rail still lists all three.
  await closeTab(strip, "ask me something");
  await closeTab(strip, "a quick one");
  await expect(pane).toHaveCount(0);
  await openContext(page);
  await expect(sideSection(page).locator(".context-row")).toHaveCount(3);
});

test("Add to chat quotes the side chat's answer into this chat's draft, and sends nothing", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await command(page, "/btw slow why this way");
  const pane = sidePane(page);
  const add = pane.getByRole("button", { name: "Add to chat" });
  // Nothing to quote while it still answers (a fork opens on the parent's own turns, which are not its answer).
  await expect(add).toBeDisabled();
  await expect(pane.getByTestId("side-status")).toHaveText("Idle", { timeout: 20_000 });
  const draft = page.locator('[data-pane="main"]').getByRole("textbox", { name: "Message" });
  await draft.fill("a draft I am still writing");
  const calls = watchChatRequests(page);
  await add.click();
  await expectDraft(draft).toMatch(/^a draft I am still writing\n\nFrom side chat “slow why this way”:\n\n> /);
  await expect(draft).toBeFocused();
  expect(calls.filter((call) => call.method === "POST" && /\/(messages|side)$/.test(call.path))).toEqual([]);
  await expect(parentPrompts(page)).toHaveCount(1);
});

test("the chat beside is the window's other half: flush, one divider, its strip in line with the page's", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await command(page, "/btw a split question");
  await expect(sidePane(page).getByTestId("side-status")).toHaveText("Idle", { timeout: 20_000 });
  // Settled: the pane's arrival slides its face, which a box read mid-way would include.
  await expect(page.locator(".side-pane-slot.is-pane-in")).toHaveCount(0);
  const edges = () => page.evaluate(() => {
    const box = (selector: string) => {
      const { left, right, top, bottom } = (document.querySelector(selector) as HTMLElement).getBoundingClientRect();
      return { left, right, top, bottom };
    };
    return { page: box(".main"), side: box(".side-pane-slot"), strip: box(".side-strip"), sub: box(".side-sub"), pageHead: box(".chat-header"), foot: box(".status-bar").top || window.innerHeight, radius: getComputedStyle(document.querySelector(".side-pane") as HTMLElement).borderRadius };
  });
  const alone = await edges();
  expect(alone.side.left).toBe(alone.page.right);
  expect(alone.side.right).toBe(1440);
  expect(alone.side.top).toBe(0);
  expect(alone.side.bottom).toBe(alone.foot);
  expect(alone.radius).toBe("0px");
  // The page has one chat, so no strip: its header is the first row, and the side's strip is as tall.
  expect(alone.strip.bottom).toBe(alone.pageHead.bottom);
  // A second tab on the left brings the page's own strip: the two strips and the two rows under them line up.
  await page.getByRole("button", { name: "New chat", exact: true }).first().click();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("tablist", { name: "Open tabs" })).toBeVisible();
  await expect(page.locator(".tab-strip.is-pane-in")).toHaveCount(0);
  const both = await edges();
  const pageStrip = await page.locator(".tab-strip").evaluate((el) => el.getBoundingClientRect().bottom);
  expect(both.strip.bottom).toBe(pageStrip);
  expect(both.sub.bottom).toBe(both.pageHead.bottom);
});

test("any chat opens in the split: a new one, one from the list, or a tab of the page; each keeps a tab here", async ({ page }) => {
  await alwaysShowTabs(page);
  await signInAndOpen(page);
  await openChat(page);
  await sendAndWait(page, "the first page");
  const title = await page.getByRole("heading", { level: 1 }).innerText();
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await sendAndWait(page, "the second page");
  // The page's own tab, from its menu.
  await page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab").first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "Open beside" }).click();
  const pane = sidePane(page);
  const strip = pane.getByRole("tablist", { name: "Chats beside" });
  await expect(strip.getByRole("tab")).toHaveCount(1);
  await expect(pane.getByRole("heading", { level: 2 })).toHaveText(title);
  // An ordinary chat reads nothing of the main one, so it has no context row and nothing to add.
  await expect(pane.getByText("Context from")).toHaveCount(0);
  await expect(pane.getByRole("button", { name: "Add to chat" })).toHaveCount(0);
  // A new chat of its own, ready to be written to.
  await pane.getByRole("button", { name: "Open another chat here" }).click();
  // The + can stand near the window's edge: its whole menu is still on screen.
  await expect(page.getByRole("menuitem", { name: "New chat" })).toBeInViewport({ ratio: 1 });
  await page.getByRole("menuitem", { name: "New chat" }).click();
  await expect(strip.getByRole("tab", { name: "New chat" })).toHaveAttribute("aria-selected", "true");
  await expect(pane.getByRole("textbox", { name: "Message" })).toBeFocused();
  await command(page, "written beside", "Send", pane);
  await expect(strip.getByRole("tab", { name: /written beside/ })).toBeVisible();
  await expect(pane.getByTestId("side-status")).toHaveText("Idle", { timeout: 20_000 });
  // The picker is a tab too, and closing it goes back to the one before it.
  await pane.getByRole("button", { name: "Open another chat here" }).click();
  await page.getByRole("menuitem", { name: "Open a chat…" }).click();
  await expect(strip.getByRole("tab", { name: "Open a chat" })).toHaveAttribute("aria-selected", "true");
  await closeTab(strip, "Open a chat");
  await expect(pane.getByRole("heading", { level: 2 })).toHaveText("written beside");
  // Shut and opened again, the split comes back on the tab it was shut on, with the others.
  await page.getByRole("button", { name: "Close the chat beside", pressed: true }).click();
  await expect(pane).toHaveCount(0);
  await page.getByRole("button", { name: "Open a chat beside", exact: true }).click();
  await expect(strip.getByRole("tab")).toHaveCount(2);
  await expect(pane.getByRole("heading", { level: 2 })).toHaveText("written beside");
  // One chat, one place: shown on the left, its tab here goes.
  await page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab").first().click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(title);
  await expect(strip.getByRole("tab")).toHaveCount(1);
  await expect(pane.getByRole("heading", { level: 2 })).toHaveText("written beside");
});

test("on a wide window Context keeps its column beside the split", async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 1000 });
  await signInAndOpen(page);
  await openChat(page);
  await openPersistentContext(page);
  await command(page, "/btw a wide question");
  await expect(sidePane(page).getByTestId("side-status")).toHaveText("Idle", { timeout: 20_000 });
  await expect(sideSection(page).locator(".context-row")).toHaveCount(1);
  await expect(sideSection(page).locator(".context-status").first()).toHaveText("Done");
});

test("the parent's draft and transcript are untouched by a side question", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  // A draft the person is still writing, in the main composer.
  await page.locator('[data-pane="main"]').getByRole("textbox", { name: "Message" }).fill("a draft I am still writing");
  // Ask from the reply's menu: nothing is typed into this composer, so its draft is the witness.
  await page.locator('[data-testid="turn"]').first().getByRole("button", { name: "More actions for this reply" }).click();
  await page.getByRole("menuitem", { name: "Ask about this turn" }).click();
  const dialog = page.getByRole("dialog", { name: /Ask about turn 1/ });
  await dialog.getByLabel("Question about this turn").fill("a side question");
  await dialog.getByRole("button", { name: "Ask", exact: true }).click();
  await expect(sidePane(page)).toBeVisible();
  await expectDraft(page.locator('[data-pane="main"]').getByRole("textbox", { name: "Message" })).toBe("a draft I am still writing");
  await expect(parentPrompts(page)).toHaveCount(1);
});

test("a harness that cannot enforce read-only says Prompt-only, in the pane and in the dialog", async ({ page }) => {
  // OpenCode has no read-only open: its side chats are instructed, not enforced.
  await signInAndOpen(page);
  await newChat(page, "OpenCode");
  await sendAndWait(page, "hello");
  await command(page, "/btw why prompt only");
  const pane = sidePane(page);
  await expect(pane).toBeVisible();
  await expect(pane.getByText(/Prompt-only · fork/)).toBeVisible();
  await expect(pane.getByText(/Read-only/)).toHaveCount(0);
  // The turn dialog says the same before it starts anything.
  await sidePane(page).getByRole("button", { name: "Close the chat beside" }).click();
  await page.locator('[data-testid="turn"]').first().getByRole("button", { name: "More actions for this reply" }).click();
  await page.getByRole("menuitem", { name: "Ask about this turn" }).click();
  const dialog = page.getByRole("dialog", { name: /Ask about turn 1/ });
  await expect(dialog).toContainText("This harness cannot enforce read-only. The side chat is instructed to change nothing and may ask for approvals.");
  await page.keyboard.press("Escape");
});

test.describe("a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test("a side command opens a tab, not a floating pane, and its session stays out of the sidebar", async ({ page }) => {
    await signInAndOpen(page);
    await openChat(page);
    await command(page, "/btw a question on a phone");
    // A tab takes the screen: the question is the prompt on show, and no pane sits beside the chat.
    await expect(page.getByTestId("user-prompt").last()).toContainText("a question on a phone", { timeout: 15_000 });
    await expect(page.locator('[data-pane="side"]')).toHaveCount(0);
    await expect(page.getByTestId("chat-status")).toBeVisible();
    // Its session still stays out of the sidebar's own list.
    const sessions = (await (await page.request.get("/api/sessions")).json()) as { sessions: Array<{ title: string }> };
    expect(sessions.sessions.some((s) => s.title.startsWith("a question on a phone"))).toBe(false);
  });
});
