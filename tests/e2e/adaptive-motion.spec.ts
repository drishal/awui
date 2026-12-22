// End-to-end proof that visible persistent CSS marks run (the compositor's own at the display's rate, the rest
// stepped at 30 Hz), and hidden/offscreen ones stop.
import { expect, test } from "@playwright/test";
import { send } from "./helpers.js";

test("a running chat runs its persistent marks and pauses them hidden or under reduced motion", async ({ page }) => {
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
    const native = animations.map((a) => {
      const effect = a.effect as KeyframeEffect;
      return !(effect.target as SVGElement).ownerSVGElement && effect.getKeyframes().every((frame) => Object.keys(frame).every((name) => ["offset", "computedOffset", "easing", "composite", "transform", "rotate", "scale", "translate", "opacity"].includes(name)));
    });
    const previous = animations.map((a) => Number(a.currentTime));
    const counts = animations.map(() => 0);
    const start = performance.now();
    for (let frame = 0; frame < 240; frame++) {
      await new Promise(requestAnimationFrame);
      animations.forEach((a, i) => { const time = Number(a.currentTime); if (time !== previous[i]) counts[i] = (counts[i] ?? 0) + 1; previous[i] = time; });
    }
    const ms = performance.now() - start;
    return { sections: document.querySelector(".turns")?.getBoundingClientRect().toJSON(), ms, counts, native, clocks: animations.length };
  });
  expect(before.clocks).toBeGreaterThan(0);
  for (const count of before.counts) expect(count / before.ms * 1000).toBeGreaterThan(20);
  for (const [i, count] of before.counts.entries()) if (!before.native[i]) expect(count / before.ms * 1000).toBeLessThan(35);
  const hidden = await page.evaluate(async () => {
    Object.defineProperty(document, "hidden", { configurable: true, get: () => true });
    document.dispatchEvent(new Event("visibilitychange"));
    // The browser lands a compositor mark's pause with the next frame, so the held time is read after it.
    for (let frame = 0; frame < 3; frame++) await new Promise(requestAnimationFrame);
    const before = [...document.querySelectorAll(".working-ring, .rays, .spinner, .round-btn.is-stop")].flatMap((el) => el.getAnimations({ subtree: true })).map((a) => Number(a.currentTime));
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
  const stop = page.getByRole("button", { name: "Stop the agent" });
  await expect.poll(() => stop.evaluate(el => getComputedStyle(el, "::before").animationName)).toBe("none");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const abort = page.waitForResponse("**/api/chats/*/abort");
  await stop.click();
  const response = await abort;
  try {
    await expect(stop).toBeDisabled();
    // A stuck harness must keep its spinner even after the ordinary leave window.
    await page.evaluate(async () => {
      const start = performance.now();
      while (performance.now() - start < 250) await new Promise(requestAnimationFrame);
    });
    await expect(stop.locator(".spinner")).toBeVisible();
    await expect(page.getByRole("button", { name: "Send", exact: true })).toHaveCount(0);
  } finally {
    await page.request.post(response.url().replace(/\/abort$/, "/dispose"));
  }
});
