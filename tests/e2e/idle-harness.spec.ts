import { expect, test } from "@playwright/test";
import { E2E_PORT } from "../../playwright.config.js";
import { launchFixture } from "./global-setup.js";
import { expectDraft, sendAndWait } from "./helpers.js";

// Idle child release: a watched chat's harness child is released while the chat, its id,
// stream and draft stay open; the next send wakes a child on the same session with no
// reopen, no gone state and one new user turn.

test("background reader sends on original ID with draft intact", async ({ page }) => {
  // Isolated fixture with a short server-side idle clock (test harness only).
  const fixture = await launchFixture(E2E_PORT + 10, false, false, { AWUI_HIBERNATE_AFTER_MS: "400", AWUI_REAP_INTERVAL_MS: "80", AWUI_FAKE_DELAY_MS: "1" });
  const resumes: string[] = [];
  page.on("request", (req) => {
    if (req.method() === "POST" && req.url().includes("/api/chats/resume")) resumes.push(req.url());
  });
  const previousRoot = process.env.AWUI_E2E_ROOT;
  process.env.AWUI_E2E_ROOT = fixture.root;
  try {
    await page.goto(`${fixture.baseURL}/`);
    // Local fixture is signed in automatically; open a chat in alpha without signInAndOpen's base-URL goto.
    await expect(page.locator(".chat-header")).toBeVisible();
    const head = page.getByRole("button", { name: "New chat", exact: true });
    if (await head.isVisible()) await head.click();
    else await page.getByRole("button", { name: "New chat in folder" }).click();
    const dialog = page.getByRole("dialog", { name: "Choose a project folder" });
    await dialog.getByLabel("Or type a path").fill(`${fixture.root}/alpha`);
    await dialog.getByLabel("Or type a path").press("Enter");
    await expect(dialog).toBeHidden();
    await sendAndWait(page, "first turn");
    const chatId = await page.evaluate(() => window.location.hash.slice("#chat=".length));
    expect(chatId).toBeTruthy();
    // Type a draft that must survive the child's release.
    await page.getByRole("textbox", { name: "Message" }).fill("draft while asleep");
    await expectDraft(page.getByRole("textbox", { name: "Message" })).toBe("draft while asleep");
    // Wait past the idle threshold and a sweep; the web stream stays open and the page is not gone.
    await page.waitForTimeout(1_200);
    await expect(page.getByTestId("connection")).toHaveText("Connected");
    await expect(page.getByTestId("chat-status")).toHaveText("Idle");
    // The draft is intact; the send keeps the original chat id and wakes the harness once.
    await expectDraft(page.getByRole("textbox", { name: "Message" })).toBe("draft while asleep");
    const turnsBefore = await page.getByTestId("turn").count();
    await page.getByRole("button", { name: "Send", exact: true }).click();
    await expect(page.getByTestId("turn")).toHaveCount(turnsBefore + 1, { timeout: 15_000 });
    await expect(page.getByTestId("turn").last().getByTestId("answer")).toContainText("Echo: draft while asleep", { timeout: 20_000 });
    await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
    expect(await page.evaluate(() => window.location.hash)).toBe(`#chat=${chatId}`);
    expect(resumes).toEqual([]);
    const snap = await (await page.request.get(`${fixture.baseURL}/api/chats/${chatId}`)).json() as { items: Array<{ kind: string; text?: string }> };
    expect(snap.items.filter((i) => i.kind === "user").map((i) => i.text)).toEqual(["first turn", "draft while asleep"]);
  } finally {
    process.env.AWUI_E2E_ROOT = previousRoot;
    await fixture.cleanup();
  }
});
