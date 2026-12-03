import { expect, test } from "@playwright/test";
import { newChat, send, sendAndWait, signInAndOpen } from "./helpers.js";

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
