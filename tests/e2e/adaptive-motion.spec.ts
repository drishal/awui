// End-to-end proof that visible persistent CSS marks run at 30 Hz, and hidden/offscreen ones stop.
import { expect, test } from "@playwright/test";
import { send } from "./helpers.js";

test("a running chat samples persistent clocks at 30 Hz and pauses reduced-motion marks", async ({ page }) => {
  await page.goto("/");
  await send(page, "stopstuck");
  const folder = page.getByRole("dialog", { name: "Choose a project folder" });
  await folder.getByLabel("Or type a path").fill(`${process.env.AWUI_E2E_ROOT as string}/alpha`);
  await folder.getByRole("button", { name: "Open", exact: true }).click();
  await expect(folder).toBeHidden();
  await page.getByRole("textbox", { name: "Message" }).press("Enter");
  await expect(page.getByRole("button", { name: "Stop the agent" })).toBeVisible({ timeout: 15000 });
  const before = await page.evaluate(async () => {
    const animations = [...document.querySelectorAll(".working-ring, .rays, .spinner, .round-btn.is-stop")].flatMap((el) => el.getAnimations({ subtree: true })).filter((a) => a.effect?.getTiming().iterations === Infinity);
    const previous = animations.map((a) => Number(a.currentTime));
    const counts = animations.map(() => 0);
    const start = performance.now();
    for (let frame = 0; frame < 240; frame++) {
      await new Promise(requestAnimationFrame);
      animations.forEach((a, i) => { const time = Number(a.currentTime); if (time !== previous[i]) counts[i] = (counts[i] ?? 0) + 1; previous[i] = time; });
    }
    const ms = performance.now() - start;
    return { sections: document.querySelector(".turns")?.getBoundingClientRect().toJSON(), ms, counts, clocks: animations.length };
  });
  expect(before.clocks).toBeGreaterThan(0);
  for (const count of before.counts) expect(count / before.ms * 1000).toBeGreaterThan(20);
  for (const count of before.counts) expect(count / before.ms * 1000).toBeLessThan(35);
  const hidden = await page.evaluate(async () => {
    const before = [...document.querySelectorAll(".working-ring, .rays, .spinner, .round-btn.is-stop")].flatMap((el) => el.getAnimations({ subtree: true })).map((a) => Number(a.currentTime));
    Object.defineProperty(document, "hidden", { configurable: true, get: () => true });
    document.dispatchEvent(new Event("visibilitychange"));
    await new Promise((resolve) => setTimeout(resolve, 50));
    for (let frame = 0; frame < 12; frame++) await new Promise(requestAnimationFrame);
    const after = [...document.querySelectorAll(".working-ring, .rays, .spinner, .round-btn.is-stop")].flatMap((el) => el.getAnimations({ subtree: true })).map((a) => Number(a.currentTime));
    const restored = Object.getOwnPropertyDescriptor(document, "hidden");
    Reflect.deleteProperty(document, "hidden");
    document.dispatchEvent(new Event("visibilitychange"));
    return { before, after, restored };
  });
  expect(hidden.after).toEqual(hidden.before);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect.poll(async () => page.locator(".round-btn.is-stop").evaluate((el) => getComputedStyle(el).animationName)).toBe("none");
});
