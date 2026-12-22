// A todo's check and strike finish together only on a live status flip. A mount
// already done stays still; reduced motion lands its end state at once.
import { expect, test } from "@playwright/test";
import { openIsland, sendAndWait } from "./helpers.js";

async function chat(page: import("@playwright/test").Page) {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = await (await page.request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json() as { id: string };
  const c = await (await page.request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json() as { chatId: string };
  await page.goto(`/#chat=${c.chatId}`);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
}

test("a live todo flip draws once, history stays settled, undo clears instantly", async ({ page }) => {
  await chat(page);
  const row = page.getByTestId("status-stack").locator(".todo-row");
  await sendAndWait(page, "todoflip");
  await openIsland(page, "Plan");
  await row.waitFor();
  await expect(row.locator(".task-strike")).toHaveCount(0);
  const sampled = page.getByTestId("status-stack").evaluate(async (text) => {
    const samples = [];
    for (let frame = 0; frame < 120; frame++) {
      await new Promise(requestAnimationFrame);
      samples.push([...text.querySelectorAll(".task-strike")].map((element) => ({ rect: element.getBoundingClientRect().toJSON(), duration: getComputedStyle(element).animationDuration, play: getComputedStyle(element).animationPlayState, transform: getComputedStyle(element).transform })));
      if (samples.some(items => items.some(sample => sample.rect.width > 100 && sample.duration === "0.22s"))) break;
    }
    return samples;
  });
  const checks = page.evaluate(async () => {
    const stack = document.querySelector('[data-testid="status-stack"]');
    for (let frame = 0; frame < 120; frame++) {
      await new Promise(requestAnimationFrame);
      const path = stack?.querySelector(".check-draw path");
      if (path) return [getComputedStyle(path).animationDuration];
    }
    return [];
  });
  // Sent from the keyboard: a press on Send would shut the island over the row that is about to flip.
  await page.getByRole("textbox", { name: "Message" }).fill("todoflip finish");
  await page.keyboard.press("Enter");
  expect((await sampled).some((frame) => frame.some((sample) => sample.rect.width > 100 && sample.duration === "0.22s"))).toBe(true);
  expect((await checks).flat()).toContain("0.18s");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(row.locator(".task-strike")).toHaveCSS("animation-name", "none");
  await expect(row.locator(".check-draw path")).toHaveCSS("animation-name", "none");
  await page.reload();
  await openIsland(page, "Plan");
  await row.waitFor();
  await expect(row.locator(".task-strike")).toHaveCount(0);
  await expect(row.locator(".check-draw")).toHaveCount(0);
});
