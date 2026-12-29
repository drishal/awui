// The Usage heatmap of days, and the quieter action rows under a prompt and an answer.
import { expect, test, type Locator } from "@playwright/test";
import { newChat, openContext, sendAndWait, signInAndOpen } from "./helpers.js";

const totals = (tokens: number, cost: number) => ({ input: tokens, cachedInput: 0, cacheWrite: 0, output: 0, cost, calls: tokens > 0 ? 1 : 0, unpriced: 0 });

/** A report of `days` days ending today in the browser's zone: the busiest day for tokens is 12 days back, the dearest for cost 3 days back, and one idle day. */
function fakeReport(days: number) {
  const day = (back: number) => {
    const d = new Date();
    d.setDate(d.getDate() - back);
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  };
  const byDay = Array.from({ length: days }, (_, i) => {
    const back = days - 1 - i;
    const tokens = back === 12 ? 900_000 : back === 7 ? 0 : (i + 1) * 1000;
    const cost = back === 3 ? 12.5 : back === 7 ? 0 : 0.1 * (i + 1);
    return { day: day(back), totals: totals(tokens, cost), tokensByHarness: { fake: tokens } };
  });
  return {
    days,
    since: Date.now() - days * 86_400_000,
    totals: { ...totals(1_000_000, 20), sessions: 1 },
    byDay,
    byHarness: [{ harnessId: "fake", totals: totals(1_000_000, 20), sessions: 1 }],
    byModel: [{ model: "echo", harnesses: ["fake"], totals: totals(1_000_000, 20) }],
    top: [],
    workspaces: [],
    unreadable: [],
    scanned: 1,
    total: 1,
    truncated: false,
  };
}

test("Usage draws a heatmap of the days, shaded by tokens or by cost, and the arrow keys walk it", async ({ page }) => {
  await page.route("**/api/usage?*", (route) => route.fulfill({ json: fakeReport(Number(new URL(route.request().url()).searchParams.get("days"))) }));
  await signInAndOpen(page);
  await newChat(page);
  await page.getByRole("button", { name: /^Usage/ }).click();
  const usage = page.getByRole("dialog", { name: "Usage" });
  const heat = usage.getByRole("region", { name: "Activity by day" });
  const grid = heat.getByRole("grid");
  await expect(grid.getByRole("gridcell")).toHaveCount(30);
  // Tokens: the busiest day is the darkest shade, the idle one has none.
  await expect(grid.locator('[data-level="4"][aria-label*="900k tokens"]')).toHaveCount(1);
  await expect(grid.locator('[aria-label*="· 1.0k tokens ·"]')).toHaveAttribute("data-level", "1");
  await expect(grid.locator('[data-level="0"]')).toHaveCount(1);
  await page.emulateMedia({ colorScheme: "light" });
  const colors = await grid.evaluate(el => [0,1,2,3,4].map(level => getComputedStyle(el.querySelector(`[data-level="${level}"]`) ?? el).backgroundColor));
  expect(new Set(colors).size).toBe(colors.length);
  const card = await grid.locator('[data-level="0"]').evaluate(el => getComputedStyle(el.closest(".usage-heat") as Element).backgroundColor);
  expect(colors[0]).not.toBe(card);
  await page.emulateMedia({ colorScheme: "dark" });
  // Cost: the dearest day takes the darkest shade.
  await heat.getByRole("button", { name: "Cost" }).click();
  await expect(grid.locator('[data-level="4"][aria-label$="$12.50"]')).toHaveCount(1);
  // One cell is in the tab order (today); the arrows walk the days: a week sideways, a day up and down.
  const named = (back: number) => {
    const d = new Date();
    d.setDate(d.getDate() - back);
    return grid.locator(`[aria-label^="${d.toLocaleDateString("en-US", { month: "short", day: "numeric" })} ·"]`);
  };
  await expect(named(0)).toHaveAttribute("tabindex", "0");
  await expect(named(0)).toHaveClass(/is-today/);
  await expect(grid.locator('[tabindex="0"]')).toHaveCount(1);
  await named(0).focus();
  await expect(heat.locator(".usage-heat-caption")).toContainText("tokens");
  await page.keyboard.press("ArrowLeft");
  await expect(named(7)).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(named(8)).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(named(7)).toBeFocused();
  // The range switch still works, and the grid follows it.
  await usage.getByRole("button", { name: "90 days" }).click();
  await expect(grid.getByRole("gridcell")).toHaveCount(90);
  await usage.getByRole("button", { name: "7 days" }).click();
  await expect(grid.getByRole("gridcell")).toHaveCount(7);
});

const opacityOf = (loc: Locator) => loc.evaluate((el) => Number(getComputedStyle(el).opacity));

test("the rows under a prompt and an answer come with the pointer or the keyboard, and Copy reply says Copied and goes back", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first question");
  await sendAndWait(page, "second question");
  const turns = page.getByTestId("turn");
  await expect(turns).toHaveCount(2);
  const [older, latest] = [turns.nth(0), turns.nth(1)];
  // At rest no row shows, the latest turn's included.
  await page.mouse.move(2, 2);
  for (const turn of [older, latest]) {
    await expect.poll(() => opacityOf(turn.locator(".answer-actions"))).toBe(0);
    await expect.poll(() => opacityOf(turn.getByTestId("prompt-actions"))).toBe(0);
  }
  // Each message shows its own row under the pointer; so does focus on one of its buttons.
  await older.getByTestId("user-prompt").hover();
  await expect.poll(() => opacityOf(older.getByTestId("prompt-actions"))).toBe(1);
  await expect.poll(() => opacityOf(older.locator(".answer-actions"))).toBe(0);
  await older.getByTestId("answer").hover();
  await expect.poll(() => opacityOf(older.locator(".answer-actions"))).toBe(1);
  await expect.poll(() => opacityOf(older.getByTestId("prompt-actions"))).toBe(0);
  await page.mouse.move(2, 2);
  await expect.poll(() => opacityOf(older.locator(".answer-actions"))).toBe(0);
  // From the keyboard, not a script's focus: the row answers :focus-visible.
  await older.getByRole("button", { name: "Copy reply" }).focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Shift+Tab");
  await expect.poll(() => opacityOf(older.locator(".answer-actions"))).toBe(1);
  // Copy reply becomes Copied (announced), the clipboard has the reply, then the name comes back.
  await older.getByRole("button", { name: "Copy reply" }).click();
  await expect(older.getByRole("button", { name: "Copied" })).toBeVisible();
  await expect(older.getByRole("status").filter({ hasText: "Copied" })).toHaveCount(1);
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).not.toBe("");
  await expect(older.getByRole("button", { name: "Copy reply" })).toBeVisible();
  // The prompt's two copies say their own names.
  await older.getByRole("button", { name: "Copy prompt link" }).click();
  await expect(older.getByRole("button", { name: "Link copied" })).toBeVisible();
  await older.getByRole("button", { name: "Copy message" }).click();
  // Exact: "Link copied" is still up beside it, and contains the word.
  await expect(older.getByRole("button", { name: "Copied", exact: true })).toBeVisible();
  await expect(older.getByRole("button", { name: "Copy message" })).toBeVisible();
});

test("a copied reply and transient dialogs never unpin the app frame", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "copy question");
  const turn = page.getByTestId("turn").last();
  let headerTop: number | undefined;
  const frameIsPinned = async (step: string) => {
    const frame = await page.locator(".app").evaluate((app) => {
      app.scrollTop = 0;
      return {
        top: app.scrollTop,
        content: app.scrollHeight,
        view: app.clientHeight,
        header: app.querySelector(".chat-header")?.getBoundingClientRect().top,
      };
    });
    // The header sits under the tab strip; where exactly is the strip's business, so the first reading is the baseline
    // every later step must keep (a pinned frame never moves it).
    headerTop ??= frame.header;
    expect(frame, step).toEqual({ top: 0, content: frame.view, view: frame.view, header: headerTop });
  };
  await frameIsPinned("initial chat");
  await turn.getByRole("button", { name: "Copy reply" }).click();
  await expect(turn.getByRole("status").filter({ hasText: "Copied" })).toHaveCount(1);
  await frameIsPinned("copy live region");
  await openContext(page);
  await page.getByRole("button", { name: "Hide chat context" }).click();
  await frameIsPinned("context rail hidden");
  await page.getByRole("button", { name: "Show chat context" }).click();
  await frameIsPinned("context rail shown");
  await page.keyboard.press("Control+k");
  await expect(page.getByRole("dialog", { name: "Commands" })).toBeVisible();
  await frameIsPinned("command palette opened");
  await page.keyboard.press("Escape");
  await frameIsPinned("command palette closed");
  await page.getByTestId("model-picker").click();
  await expect(page.getByRole("dialog", { name: "Choose a model" })).toBeVisible();
  await frameIsPinned("model picker opened");
  await page.keyboard.press("Escape");
  await frameIsPinned("model picker closed");
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Settings" })).toBeVisible();
  await frameIsPinned("settings opened");
  await page.keyboard.press("Escape");
  await frameIsPinned("settings closed");
});
test("with reduced motion the rows under a turn still come with the pointer, at once", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first question");
  await sendAndWait(page, "second question");
  await page.mouse.move(2, 2);
  const older = page.getByTestId("turn").nth(0);
  await expect.poll(() => opacityOf(older.locator(".answer-actions"))).toBe(0);
  await older.getByTestId("answer").hover();
  expect(await opacityOf(older.locator(".answer-actions"))).toBe(1);
});

test("Reply quotes the answer into the message, and the open menu keeps the row", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "a question to answer");
  const answer = page.getByTestId("turn").last().getByTestId("answer");
  await answer.hover();
  await answer.getByRole("button", { name: "Reply", exact: true }).click();
  const box = page.getByRole("textbox", { name: "Message" });
  await expect(box).toBeFocused();
  await page.keyboard.type("Why that?");
  await page.keyboard.press("Enter");
  const sent = page.getByTestId("user-prompt").last();
  await expect(sent.locator(".bubble-quote")).toContainText("Echo: a question to answer");
  await expect(sent).toContainText("Why that?");
  // The menu's list hangs outside the answer: the row stays while it is open, wherever the pointer is.
  await expect(page.getByTestId("turn")).toHaveCount(2);
  await answer.first().hover();
  await page.getByRole("button", { name: "More actions for this reply" }).first().click();
  await page.mouse.move(2, 2);
  await expect.poll(() => opacityOf(page.locator(".answer-actions").first())).toBe(1);
});
