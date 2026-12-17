// A todo's check and strike finish together only on a live status flip. A mount
// already done stays still; reduced motion lands its end state at once.
import { expect, test } from "@playwright/test";

async function chat(page: import("@playwright/test").Page) {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = await (await page.request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json() as { id: string };
  const c = await (await page.request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json() as { chatId: string };
  await page.goto(`/#chat=${c.chatId}`);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
}
const input = (page: import("@playwright/test").Page) => page.getByRole("textbox", { name: "Message" });

test("a live todo flip draws once, history stays settled, undo clears instantly", async ({ page }) => {
  await chat(page);
  const row = page.getByTestId("status-stack").locator(".todo-row");
  await input(page).fill("todoflip"); await input(page).press("Enter");
  await row.waitFor();
  await page.getByRole("button", { name: /^Todos/ }).click();
  await expect(row.locator(".task-strike")).toHaveCount(0);
  const sampled = page.evaluate(async () => {
    const samples = [];
    for (let frame = 0; frame < 24; frame++) {
      await new Promise(requestAnimationFrame);
      samples.push([...document.querySelectorAll(".task-strike")].map((element) => ({ rect: element.getBoundingClientRect().toJSON(), duration: getComputedStyle(element).animationDuration, play: getComputedStyle(element).animationPlayState, transform: getComputedStyle(element).transform })));
    }
    return samples;
  });
  const checks = page.evaluate(async () => {
    const durations = [];
    for (let frame = 0; frame < 15; frame++) {
      await new Promise(requestAnimationFrame);
      durations.push([...document.querySelectorAll(".check-draw path")].map((element) => getComputedStyle(element).animationDuration));
    }
    return durations;
  });
  await input(page).fill("todoflip finish"); await input(page).press("Enter");
  expect((await sampled).some((frame) => frame.some((sample) => sample.rect.width > 100 && sample.duration === "0.22s"))).toBe(true);
  expect((await checks).flat()).toContain("0.18s");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(row.locator(".task-strike")).toHaveCSS("animation-name", "none");
  await expect(row.locator(".check-draw path")).toHaveCSS("animation-name", "none");
  await page.reload();
  await expect(row.locator(".task-strike")).toHaveCount(0);
  await expect(row.locator(".check-draw")).toHaveCount(0);
});
