import { expect, test } from "@playwright/test";
import { newChat, send, sendAndWait, signInAndOpen } from "./helpers.js";

// A turn's Timing view: its steps and calls as bars on a time axis, the slowest marked.

test("the Timing view lists a turn's calls as named bars, with the slowest marked and keys moving between rows", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "showcase");
  // Reachable from the answer's action row by keyboard: its ⋯ menu, then the item.
  const turn = page.getByTestId("turn").last();
  await turn.getByRole("button", { name: "More actions for this reply" }).focus();
  await page.keyboard.press("Enter");
  await turn.getByRole("menuitem", { name: "Timing" }).focus();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Timing" });
  await expect(dialog).toBeVisible();
  const rows = dialog.getByRole("listitem");
  // Actual calls and the answer; adjacent plan rows compact into one.
  expect(await rows.count()).toBeGreaterThanOrEqual(9);
  const bash = dialog.getByRole("listitem", { name: /^Ran npm test -- --run tool-diff, .+ to .+/ });
  await expect(bash).toHaveCount(1);
  await expect(dialog.getByRole("listitem", { name: /^Edited src\/server\.ts, / })).toHaveCount(1);
  // One call is the slowest, and its name says so.
  await expect(dialog.getByTestId("timing-slowest")).toHaveCount(1);
  await expect(dialog.getByRole("listitem", { name: /slowest call$/ })).toHaveCount(1);
  // The axis starts at zero.
  await expect(dialog.locator(".timing-axis .timing-tick").first()).toHaveText("0");
  // Arrow keys step through the rows.
  await rows.first().focus();
  await page.keyboard.press("ArrowDown");
  await expect(rows.nth(1)).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test("the Timing sheet fits without sideways scroll", async ({ page }) => {
    await signInAndOpen(page);
    await page.keyboard.press("Escape");
    await newChat(page);
    await sendAndWait(page, "showcase");
    const turn = page.getByTestId("turn").last();
    await turn.getByRole("button", { name: "More actions for this reply" }).click();
    await turn.getByRole("menuitem", { name: "Timing" }).click();
    const dialog = page.getByRole("dialog", { name: "Timing" });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByTestId("timing-slowest")).toHaveCount(1);
    const fits = await dialog.evaluate((el) => {
      const rows = el.querySelector<HTMLElement>(".timing-rows");
      const box = el.getBoundingClientRect();
      return { dialogX: el.scrollWidth <= el.clientWidth + 1, rowsX: !rows || rows.scrollWidth <= rows.clientWidth + 1, inside: box.left >= 0 && box.right <= window.innerWidth + 1 };
    });
    expect(fits).toEqual({ dialogX: true, rowsX: true, inside: true });
  });
});

test("a running row's fill moves on the spring, and a settled row carries no leading edge", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // A call left open and a run the harness never settles: the row stays running, so nothing races the dialog.
  await send(page, "stopstuck");
  const openFull = async () => {
    await page.getByTestId("context-ring").click();
    await page.getByTestId("usage-more").click();
    const dialog = page.getByRole("dialog", { name: "Context, usage, and timing" });
    await expect(dialog).toBeVisible();
    return dialog;
  };
  await expect(page.getByTestId("chat-status")).toHaveText("Working", { timeout: 15_000 });
  const running = (await openFull()).locator(".timing-row.is-running").first();
  await expect(running).toBeVisible();
  const bar = running.locator(".timing-bar");
  await expect(bar).toHaveClass(/fluid-fill/);
  const moving = await bar.evaluate(el => {
    const cs = getComputedStyle(el);
    return { property: cs.transitionProperty, timing: cs.transitionTimingFunction, edge: getComputedStyle(el, "::after").content };
  });
  expect(moving.property).toContain("width");
  expect(moving.timing.startsWith("linear(")).toBe(true);
  expect(moving.edge).toBe("\"\"");
  await page.keyboard.press("Escape");
  // A settled turn's bar is simply filled: no leading edge, no spring.
  await newChat(page);
  await sendAndWait(page, "a settled answer");
  const settled = (await openFull()).locator(".timing-row:not(.is-running) .timing-bar").first();
  await expect(settled).toBeVisible();
  await expect(settled).not.toHaveClass(/fluid-fill/);
  const still = await settled.evaluate(el => ({ timing: getComputedStyle(el).transitionTimingFunction, edge: getComputedStyle(el, "::after").content }));
  expect(still.timing).not.toContain("linear(");
  expect(still.edge).toBe("none");
});
