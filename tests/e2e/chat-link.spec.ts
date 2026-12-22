// A followed `#chat=` link shows its chat, whatever the window does while the server answers.
import { expect, test } from "@playwright/test";

test("a chat link followed on a wide window still shows its chat when the window narrows before it arrives", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = await (await page.request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json() as { id: string };
  const chat = await (await page.request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json() as { chatId: string };

  // Hold the answer until the window is too narrow for two chats, which is what closes the side pane.
  let release = () => {};
  const held = new Promise<void>((resolve) => { release = resolve; });
  await page.route("**/api/chats/link/**", async (route) => {
    await held;
    await route.continue();
  });
  const asked = page.waitForRequest("**/api/chats/link/**");
  await page.evaluate((id) => { window.location.hash = `#chat=${id}`; }, chat.chatId);
  await asked;
  await page.setViewportSize({ width: 700, height: 900 });
  await expect.poll(() => page.evaluate(() => window.innerWidth)).toBe(700);
  release();

  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  await expect(page).toHaveURL(new RegExp(`#chat=${chat.chatId}$`));
});
