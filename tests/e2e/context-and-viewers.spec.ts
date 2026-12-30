// Presence in the header (how many devices have a chat open) and the context panel
// (its sparkline and its hover). Each test opens its own chat.
import { expect, test } from "@playwright/test";
import { newChat, openChat, openContext, send, sendAndWait, signInAndOpen } from "./helpers.js";

test("a second page on the same chat shows '2 devices' in the header, and it goes away again", async ({ page, context }) => {
  await signInAndOpen(page);
  await openChat(page);
  await expect(page.getByTestId("chat-viewers")).toHaveCount(0);
  // The same browser profile restores the open tab, so this page attaches to the same live chat.
  const other = await context.newPage();
  await other.goto("/");
  await expect(other.getByTestId("chat-status")).toHaveText("Idle");
  await expect(page.getByTestId("chat-viewers")).toHaveText("2", { timeout: 15_000 });
  await expect(page.getByTestId("chat-viewers")).toHaveAccessibleName("2 devices");
  await expect(page.getByTestId("chat-viewers")).toHaveAttribute("title", /2 devices/);
  await expect(other.getByTestId("chat-viewers")).toHaveText("2", { timeout: 15_000 });
  await other.close();
  await expect(page.getByTestId("chat-viewers")).toHaveCount(0, { timeout: 15_000 });
});

test("a closed chat has no duplicate Context shortcut rail", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.setViewportSize({ width: 1360, height: 720 });
  await expect(page.getByRole("button", { name: "Show chat context", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Expand context panel", exact: true })).toHaveCount(0);
  await expect(page.getByRole("complementary", { name: "Chat context" })).toHaveCount(0);
});

test("the context toggle looks pressed while Context shows", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await openContext(page);
  const hide = page.getByRole("button", { name: "Hide chat context", exact: true });
  await expect(hide).toBeVisible();
  expect(await hide.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toBe("rgba(0, 0, 0, 0)");
  await hide.click();
  await page.mouse.move(0, 700);
  const show = page.getByRole("button", { name: "Show chat context", exact: true });
  await expect(show).toBeVisible();
  // The hover wash fades out over its transition; wait for it rather than read it mid-fade.
  await expect.poll(() => show.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe("rgba(0, 0, 0, 0)");
});
test("a narrow context opener is not pressed before its sheet opens", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await signInAndOpen(page);
  await openChat(page);
  await page.setViewportSize({ width: 390, height: 720 });
  const open = page.getByRole("button", { name: "Expand chat context", exact: true });
  await expect(open).toBeVisible();
  await page.mouse.move(0, 700);
  await expect(open).not.toHaveClass(/is-on/);
  await expect(open).not.toHaveAttribute("aria-expanded", /./);
  await open.click();
  await expect(page.getByRole("dialog", { name: "Chat context" })).toBeVisible();
  await expect(open).not.toHaveClass(/is-on/);
});


test("focusing a row in the context panel puts its share in the headline and dims the rest", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("context-ring").click();
  const panel = page.getByRole("dialog", { name: "Context and usage" });
  const headline = panel.getByTestId("context-headline");
  // The fake harness: 8,400 tokens of 100,000, of which the system prompt is 1,500.
  await expect(headline).toHaveText("8%");
  const row = panel.locator(".usage-row", { hasText: "System prompt" });
  await row.focus();
  await expect(headline).toHaveText("2%");
  await expect(panel.locator(".usage-row", { hasText: "Tool definitions" })).toHaveAttribute("data-state", "dim");
  await expect(panel.locator(".usage-bar span.is-dim")).toHaveCount(2);
  await panel.locator(".usage-row", { hasText: "Tool definitions" }).focus();
  await expect(headline).toHaveText("5%");
  await page.getByTestId("context-ring").focus();
  await expect(headline).toHaveText("8%");
  await expect(panel.locator(".usage-bar span.is-dim")).toHaveCount(0);
});

test("after a compaction the panel says 'Compacted' for a moment", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await send(page, "/compact");
  // Sending takes focus out of the panel and closes it, so open it again inside the two seconds.
  await page.getByTestId("context-ring").click();
  const note = page.getByRole("dialog", { name: "Context and usage" }).getByTestId("compacted");
  await expect(note).toHaveText("Compacted ✓");
  await expect(note).toBeHidden({ timeout: 5000 });
});

test("the context panel draws how the context grew, with a name a screen reader can read", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByRole("button", { name: /^Show chat context/ }).click();
  await expect(page.getByRole("complementary", { name: "Chat context" }).getByText("No agents, jobs or comments.")).toBeVisible();
  // The sentence is a card of its own, not loose text: the same face as a group, one 32px row, and the stack's
  // 6px gap to the usage card below it.
  const idle = await page.getByRole("complementary", { name: "Chat context" }).evaluate((el) => {
    const card = el.querySelector(".context-idle") as HTMLElement;
    const usage = el.querySelector(".context-section-memory") as HTMLElement;
    const box = card.getBoundingClientRect();
    return {
      face: getComputedStyle(card).backgroundColor,
      height: box.height,
      gap: Math.round((usage.getBoundingClientRect().top - box.bottom) * 10) / 10,
    };
  });
  expect(idle.face).not.toBe("rgba(0, 0, 0, 0)");
  expect(idle.height).toBeGreaterThanOrEqual(32);
  expect(idle.gap).toBe(6);
  await sendAndWait(page, "second question");
  await page.getByTestId("context-ring").click();
  const panel = page.getByRole("dialog", { name: "Context and usage" });
  await expect(panel.getByRole("img", { name: /^Context per turn: \d+% … \d+%/ })).toBeVisible();
});

test("the context follows a model switch at once, and its refresh button asks the harness again", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "hello");
  const ring = page.getByTestId("context-ring");
  const panel = page.getByRole("dialog", { name: "Context and usage" });
  await ring.click();
  await expect(panel.locator(".usage-value").first()).toHaveText(/ \/ 100k$/i);
  await page.keyboard.press("Escape");
  await page.getByTestId("model-picker").click();
  await page.getByRole("option", { name: /Fake Slow/ }).click();
  await expect(page.getByTestId("model-picker")).toHaveAccessibleName("Model: Fake Slow");
  // Half the window over the same tokens, before anything is sent to the new model.
  await page.keyboard.press("Escape");
  await ring.click();
  await expect(panel.locator(".usage-value").first()).toHaveText(/ \/ 50k$/i);
  // The button reads it again: one request, busy until it is answered, and the panel stays open.
  const asked = page.waitForRequest((request) => request.url().endsWith("/models/refresh") && request.method() === "POST");
  const refresh = panel.getByRole("button", { name: "Refresh context" });
  await refresh.click();
  await asked;
  await expect(refresh).toBeEnabled();
  await expect(panel.locator(".usage-value").first()).toHaveText(/ \/ 50k$/i);
  // The full view has the same button.
  await panel.getByTestId("usage-more").click();
  await expect(page.getByRole("dialog", { name: "Context, usage, and timing" }).getByRole("button", { name: "Refresh context" })).toBeVisible();
});

test("'Show more' opens the chip's full view: the sections wide, the space left, and the turn's own timing", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "showcase");
  await page.getByTestId("context-ring").click();
  const peek = page.getByRole("dialog", { name: "Context and usage" });
  await peek.getByTestId("usage-more").click();
  const full = page.getByRole("dialog", { name: "Context, usage, and timing" });
  await expect(full).toBeVisible();
  // The peek gives way to it, with the same sections and the two the dialog adds.
  await expect(peek).toHaveCount(0);
  await expect(full.getByTestId("context-headline")).toBeVisible();
  await expect(full.locator(".usage-row", { hasText: "Free space" })).toHaveCount(1);
  // The turn's own waterfall: rows on an axis, the slowest call marked.
  await expect(full.getByTestId("timing")).toBeVisible();
  await expect(full.getByRole("listitem").first()).toBeVisible();
  await expect(full.getByTestId("timing-slowest")).toHaveCount(1);
  await expect(full.locator(".timing-axis .timing-tick").first()).toHaveText("0");
  await page.keyboard.press("Escape");
  await expect(full).toHaveCount(0);
  // The chip is still there, and its peek did not come back with it.
  await expect(page.getByTestId("context-ring")).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("the capacity slices move with the mix, and the session tiles stay quiet surfaces", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first question");
  const ring = page.getByTestId("context-ring");
  await ring.click();
  const slices = page.getByTestId("context-capacity").locator(".capacity-bar > span");
  const widths = () => slices.evaluateAll(els => els.map(el => Math.round(el.getBoundingClientRect().width)));
  const before = await widths();
  const grow = await slices.first().evaluate(el => {
    const cs = getComputedStyle(el);
    return { property: cs.transitionProperty, timing: cs.transitionTimingFunction };
  });
  expect(grow.property).toContain("width");
  expect(grow.timing.startsWith("linear(")).toBe(true);
  await page.keyboard.press("Escape");
  // Another prompt grows the messages' share: the same slices, wider, on the same spring.
  await sendAndWait(page, "second question");
  await ring.click();
  const after = await widths();
  expect(after.length).toBe(before.length);
  expect(after.some((w, at) => Math.abs(w - (before[at] ?? 0)) > 1)).toBe(true);
  // The full view's session tiles are the quiet surface recipe: a hairline, a specular lip, never frost.
  await page.getByTestId("usage-more").click();
  const full = page.getByRole("dialog", { name: "Context, usage, and timing" });
  const tile = full.locator(".usage-tile").first();
  await expect(tile).toHaveClass(/is-surface/);
  const quiet = await tile.evaluate(el => {
    const cs = getComputedStyle(el);
    return {
      frost: cs.getPropertyValue("backdrop-filter"),
      webkitFrost: cs.getPropertyValue("-webkit-backdrop-filter"),
      border: cs.borderTopWidth,
      lip: getComputedStyle(el, "::before").boxShadow,
    };
  });
  for (const frost of [quiet.frost, quiet.webkitFrost]) expect(["", "none"]).toContain(frost);
  expect(quiet.border).toBe("1px");
  expect(quiet.lip).toContain("inset");
  // Reduced motion snaps the slices to their new widths instead of gliding.
  await page.keyboard.press("Escape");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await ring.click();
  expect(await slices.first().evaluate(el => getComputedStyle(el).transitionDuration)).toBe("0s");
});
