import { expect, test } from "@playwright/test";
import { newChat, openChat, send, sendAndWait, signInAndOpen } from "./helpers.js";

// The tool card's later touches: every call in a long run, a test run's own glyph, the working label's mark.

test("a long run shows every call without a more-calls fold", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "manycalls");
  const toggle = page.getByTestId("process-toggle").last();
  await expect(toggle).toContainText("Used 12 tools");
  await toggle.click();
  const rows = page.getByTestId("tool-row");
  await expect(rows).toHaveCount(12);
  await expect(rows.nth(2).locator(".tool-sentence")).toContainText("part-3.ts");
  await expect(rows.nth(10).locator(".tool-sentence")).toContainText("part-11.ts");
  await expect(page.getByRole("button", { name: /^Show \d+ more calls?$/ })).toHaveCount(0);
});

test("Jump to latest never covers the final row's chevron", async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 620 });
  await signInAndOpen(page);
  await newChat(page);
  // The answer may still stream behind sendAndWait; only an Idle fold has a stable manual-scroll geometry.
  await sendAndWait(page, "manycalls");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  const card = page.locator(".process-card").last();
  const toggle = card.getByTestId("process-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  const conversation = page.locator(".conversation");
  // A user wheel event ends the auto-pin; a programmatic scrollTop does not.
  await conversation.hover();
  await page.mouse.wheel(0, -700);
  await page.waitForTimeout(300);
  const wrap = page.locator(".conversation-wrap");
  const jump = page.getByRole("button", { name: "Jump to latest", exact: true });
  await expect(jump).toBeAttached();
  await expect(jump).toHaveCSS("border-radius", "999px");
  await page.locator(".chat-header").hover();
  await page.locator(".chat-header h1").click();
  await expect(jump).toHaveCSS("opacity", "0");
  await expect(jump).toHaveText("");
  await wrap.hover({ position: { x: 20, y: 20 } });
  await expect(jump).toHaveCSS("opacity", "1");
  const [arrow, view] = [await jump.boundingBox(), await wrap.boundingBox()];
  expect(arrow!.width).toBe(32);
  expect(arrow!.height).toBe(arrow!.width);
  expect(arrow!.x).toBeGreaterThan(view!.x + view!.width - 80);
  await jump.focus();
  await page.locator(".chat-header").hover();
  await expect(jump).toHaveCSS("opacity", "1");
  // The first one opens from the real row control. Manual history inspection must not repin and cover this
  // same chevron under Jump; it stays visible only until the user explicitly asks to follow the newest output.
  await page.getByTestId("tool-row").last().locator(".tool-chevron").click();
  await expect(jump).toBeVisible();
  await jump.click();
  await expect(jump).toBeHidden();
  await expect(page.getByTestId("tool-row").last().locator(".tool-chevron")).toBeVisible();
});

test("find in chat reaches a call inside a closed card", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "manycalls");
  await page.locator(".chat-header h1").click();
  await page.keyboard.press("Control+KeyF");
  await page.getByRole("searchbox", { name: "Find in chat" }).fill("part-7.ts");
  await expect(page.getByTestId("process-toggle").last()).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByTestId("tool-row")).toHaveCount(12);
  await expect(page.getByRole("button", { name: /^Show \d+ more calls?$/ })).toHaveCount(0);
});

test("a test run wears the test icon in its row and in the header stack", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // With another call beside it, so the card has a header and its stack.
  await sendAndWait(page, "tool testrun");
  const toggle = page.getByTestId("process-toggle").last();
  await expect(toggle.getByTestId("kind-stack").locator(".kind-chip.is-test")).toHaveCount(1);
  await toggle.click();
  await expect(page.locator('[data-tool="bash"] .kind-chip.is-test')).toHaveCount(1);
});

test("the working mark is eight rays, then gives way to the single expansion affordance", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // Two calls: a settled card of one call drops its header, and the check is the header's.
  await send(page, "tool ticking");
  const toggle = page.getByTestId("process-toggle").last();
  await expect(toggle.locator(".rays path")).toHaveCount(8);
  const ray = await toggle.locator(".rays path").nth(3).evaluate((el) => getComputedStyle(el).animationName);
  expect(ray).toBe("ray-fade");
  await expect(toggle).toHaveText(/Worked for/, { timeout: 20_000 });
  // The rays leave once work settles: no redundant success mark crowds history's one expansion affordance.
  await expect(toggle.locator(".rays")).toHaveCount(0);
  await expect(toggle.locator(".process-chevron")).toBeVisible();
});

test("a turn loaded from history shows no check", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "tool edit");
  await page.reload();
  await expect(page.getByTestId("process-toggle").last()).toContainText("Worked for");
  await expect(page.locator(".check-draw")).toHaveCount(0);
});

test("Stop's working ring orbits without moving its button, fades on stop, and can hold still", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "halfdone working orbit");
  const stop = page.getByRole("button", { name: "Stop the agent" });
  await expect(stop).toBeVisible({ timeout: 15_000 });
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  // A running turn grows the status dock on its own spring; the orbit must not add movement of its own.
  await expect.poll(async () => page.locator(".composer-card").evaluate((el) => el.getAnimations({ subtree: true }).filter((a) => a.playState === "running" && a.effect?.getTiming().iterations !== Infinity).length)).toBe(0);
  const running = await stop.evaluate((el) => {
    const before = el.getBoundingClientRect().toJSON();
    const glyph = el.querySelector("svg")!.getBoundingClientRect().toJSON();
    const orbit = getComputedStyle(el, "::before");
    return { before, glyph, animation: orbit.animationName, duration: orbit.animationDuration, period: getComputedStyle(document.documentElement).getPropertyValue("--orbit-period").trim() };
  });
  expect(running.animation).toBe("stop-orbit");
  expect(running.duration).toBe(running.period);
  await expect.poll(async () => stop.evaluate((el) => {
    const animation = el.getAnimations({ subtree: true }).find((candidate) => candidate instanceof CSSAnimation && candidate.animationName === "stop-orbit");
    return animation?.currentTime ?? 0;
  })).toBeGreaterThan(0);
  const stopped = await stop.evaluate((el) => ({ box: el.getBoundingClientRect().toJSON(), glyph: el.querySelector("svg")!.getBoundingClientRect().toJSON() }));
  expect(stopped.box).toEqual(running.before);
  expect(stopped.glyph).toEqual(running.glyph);

  // Reduced motion leaves a static arc on the same clipped rim: appearance -> Motion is separate and is also covered below.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect.poll(async () => stop.evaluate((el) => getComputedStyle(el, "::before").animationName)).toBe("none");
  await expect.poll(async () => stop.evaluate((el) => getComputedStyle(el, "::before").backgroundImage)).toContain("conic-gradient");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.addInitScript(() => window.localStorage.removeItem("awui.liquidEffects"));
  await page.reload();
  await expect(stop).toBeVisible();
  await expect.poll(async () => page.locator(".composer-card").evaluate((el) => el.getAnimations({ subtree: true }).filter((a) => a.playState === "running" && a.effect?.getTiming().iterations !== Infinity).length)).toBe(0);
  await expect.poll(async () => stop.evaluate((el) => getComputedStyle(el, "::before").animationName)).toBe("stop-orbit");
  await page.evaluate(() => document.documentElement.removeAttribute("data-fluid-effects"));
  await expect.poll(async () => stop.evaluate((el) => getComputedStyle(el, "::before").animationName)).toBe("none");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await page.evaluate(() => {
    document.documentElement.setAttribute("data-fluid-effects", "");
    const observer = new MutationObserver(() => {
      const button = document.querySelector(".round-btn.is-settling");
      const fade = button?.getAnimations({ subtree: true }).find(a => a instanceof CSSAnimation && a.animationName === "stop-settle");
      if (!button || !fade) return;
      observer.disconnect();
      fade.pause();
      fade.currentTime = 60;
      const style = getComputedStyle(button, "::before");
      document.documentElement.dataset.orbitSample = JSON.stringify([fade.effect?.getTiming().duration, Number(style.opacity), style.transform]);
      fade.play();
    });
    observer.observe(document.body, { childList: true, subtree: true });
  });
  await expect.poll(() => stop.evaluate(el => getComputedStyle(el, "::before").transform)).not.toBe("none");
  await stop.click();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
  await expect(stop).toHaveCount(0);
  await expect(page.locator("html")).toHaveAttribute("data-orbit-sample", /.+/);
  const [duration, opacity, angle] = await page.evaluate(() => JSON.parse(document.documentElement.dataset.orbitSample!));
  expect(duration).toBe(120);
  expect(opacity).toBeGreaterThan(0);
  expect(opacity).toBeLessThan(1);
  expect(angle).not.toBe("none");
  const sendButton = page.getByRole("button", { name: "Send", exact: true });
  await expect(sendButton).toBeVisible();
  await expect.poll(async () => sendButton.evaluate((el) => el.getBoundingClientRect().height)).toBe(40);
  await expect.poll(async () => page.locator(".composer-card").evaluate((el) => el.getAnimations({ subtree: true }).filter((a) => a.playState === "running" && a.effect?.getTiming().iterations !== Infinity).length)).toBe(0);
  const settled = await sendButton.evaluate((el) => ({ box: el.getBoundingClientRect().toJSON(), glyph: el.querySelector("svg")!.getBoundingClientRect().toJSON() }));
  expect(settled.box).toEqual(running.before);
});

test("send and stop morph in place without resizing the button", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "hello");
  await expect(page.locator(".composer-card.is-landing")).toHaveCount(0);
  const sendButton = page.getByRole("button", { name: "Send", exact: true });
  const settled = await sendButton.boundingBox();
  await page.getByRole("textbox", { name: "Message", exact: true }).fill("halfdone");
  await sendButton.click();
  const stop = page.getByRole("button", { name: "Stop the agent" });
  await expect(stop).toBeVisible({ timeout: 15_000 });
  const running = await stop.boundingBox();
  expect(running!.width).toBe(settled!.width);
  expect(running!.height).toBe(settled!.height);
  await page.getByRole("textbox", { name: "Message", exact: true }).fill("halfdone");
  const outgoing = page.locator(".composer-actions .send-state-outgoing");
  // Read in the page as the glyph is put there: it is gone 60 ms or so later, before a busy machine's next call.
  const midway = page.evaluate(() => new Promise<number>((resolve) => {
    const seen = new MutationObserver(() => {
      const node = document.querySelector(".composer-actions .send-state-outgoing");
      if (!node) return;
      seen.disconnect();
      for (const run of node.getAnimations()) { run.pause(); run.currentTime = 60; }
      resolve(Number(getComputedStyle(node).opacity));
    });
    seen.observe(document.body, { childList: true, subtree: true });
  }));
  await stop.click();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
  const opacity = await midway;
  expect(opacity).toBeGreaterThan(0);
  expect(opacity).toBeLessThan(1);
  await expect(outgoing).toHaveCount(0);
  expect((await sendButton.boundingBox())!.width).toBe(running!.width);
  expect((await sendButton.boundingBox())!.height).toBe(running!.height);
  await send(page, "halfdone");
  await expect(stop).toBeVisible({ timeout: 15_000 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await stop.click();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
  await expect(outgoing).toHaveCount(0);
  await page.evaluate(() => { localStorage.setItem("awui.liquidEffects", "false"); document.documentElement.removeAttribute("data-fluid-effects"); });
  await send(page, "halfdone");
  await stop.click();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
  await expect(outgoing).toHaveCount(0);
});

test.describe("reduced motion", () => {
  test.use({ reducedMotion: "reduce" });
  test("the running spinner and settled chevron stay static with reduced motion", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await send(page, "tool ticking");
    const toggle = page.getByTestId("process-toggle").last();
    expect(await toggle.locator(".rays path").first().evaluate((el) => getComputedStyle(el).animationName)).toBe("none");
    await expect(toggle).toHaveText(/Worked for/, { timeout: 20_000 });
    expect(await toggle.locator(".process-chevron").evaluate((el) => getComputedStyle(el).transitionDuration)).toBe("0s");
  });
});
