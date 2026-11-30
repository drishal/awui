// A genuine end-to-end check of the new reading controls and model picker.
// Browser selects the existing fake harness's real emitted tool/Markdown frames.
import { expect, test } from "@playwright/test";
import { newChat, openChat, sendAndWait, showSidebar, signInAndOpen } from "./helpers.js";

test("a long reply, its code block, and a long prompt render in full, with no reading fold", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await sendAndWait(page, "longcode");
  const answer = page.getByTestId("answer").last();
  // Every paragraph of a long answer is laid out, the last one on screen: no clamped panel and no toggle.
  const last = answer.getByText("Explanation 34: this paragraph is deliberately long enough to need a reader-directed fold.");
  await expect(last).toBeInViewport();
  await expect(answer.getByRole("button", { name: "Show full response" })).toHaveCount(0);
  await expect(answer.getByRole("button", { name: "Show less" })).toHaveCount(0);
  // All 72 lines are drawn, not the first 18 behind a "Show all 72 lines" button.
  await expect(answer.locator(".code-block .cl")).toHaveCount(72);
  await expect(answer.locator(".code-block")).toContainText("const fact72 = 72;");
  await expect(page.getByRole("button", { name: "Show all 72 lines" })).toHaveCount(0);
  await expect(answer.locator(".code-fold-button")).toHaveCount(0);
  // A long prompt keeps every line of its bubble, with no link under it.
  await newChat(page);
  const long = Array.from({ length: 10 }, (_, i) => `prompt line ${i + 1} of a message long enough to wrap twice over`).join("\n");
  await sendAndWait(page, long);
  const promptTurn = page.locator(".turn-prompt").last();
  const bubble = promptTurn.getByTestId("user-prompt");
  await expect(bubble).toContainText("prompt line 10");
  await expect(bubble).not.toHaveClass(/is-clamped/);
  await expect(promptTurn.getByRole("button", { name: "Show more" })).toHaveCount(0);
  const grown = await bubble.evaluate((el) => ({ scroll: el.scrollHeight, client: el.clientHeight }));
  expect(grown.client).toBe(grown.scroll);
});

test("chapters and evidence navigate to actual turn/work results", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await sendAndWait(page, "first chapter");
  await sendAndWait(page, "second chapter");
  await page.getByRole("button", { name: "Conversation chapters", exact: true }).click();
  const nav = page.getByRole("complementary", { name: "Chapters in this conversation" });
  await expect(nav).toBeVisible();
  // The chat's first prompt ("hello"), then the two chapters.
  await expect(nav.locator(".chapter-entry")).toHaveCount(3);
  await sendAndWait(page, "testrun");
  const recap = page.locator(".work-recap").last();
  await expect(recap).toContainText("1 failed");
  await expect(recap.locator(".work-evidence.is-test")).toContainText("1 passed");
  await expect(recap).not.toContainText("All tests passed");
  await page.getByRole("button", { name: "Conversation chapters", exact: true }).click();
  await nav.locator(".chapter-entry", { hasText: "first chapter" }).click();
  await expect(nav).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Jump to latest" })).toBeVisible();
  await expect(page.getByTestId("turn").filter({ hasText: "first chapter" }).first()).toBeInViewport({ ratio: 0.8 });
});

test("compare view favorites preserves the current model and real capabilities", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("model-picker").click();
  const catalogueCount = await page.locator(".model-option").count();
  await page.getByRole("button", { name: "Compare models", exact: true }).click();
  expect(catalogueCount).toBeGreaterThan(0);
  await expect(page.locator(".model-option.is-compare")).toHaveCount(catalogueCount);
  await expect(page.locator(".model-option.is-compare", { hasText: "Fake Echo" })).toContainText("Vision");
  const current = await page.getByTestId("model-picker").getAttribute("aria-label");
  await expect(page.getByRole("button", { name: "Favorite Fake Slow", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Favorite Fake Slow", exact: true }).click();
  await expect(page.getByRole("button", { name: "Unfavorite Fake Slow", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".model-option.is-compare").first()).toContainText("Fake Slow");
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("model-picker")).toHaveAttribute("aria-label", current ?? "");
  expect(await page.evaluate(() => JSON.parse(window.localStorage.getItem("awui.favoriteModels.fake") ?? "[]"))).toContain("fake/slow");
  await page.getByTestId("model-picker").click();
  if (await page.getByRole("button", { name: "Compare models", exact: true }).getAttribute("aria-pressed") !== "true") {
    await page.getByRole("button", { name: "Compare models", exact: true }).click();
  }
  await expect(page.getByRole("button", { name: "Compare models", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByRole("button", { name: "Unfavorite Fake Slow", exact: true })).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("combobox", { name: "Search models" }).fill("gpt55");
  await expect(page.locator(".model-option.is-compare")).toHaveCount(2);
  await expect(page.locator(".model-option.is-compare").first()).toContainText("GPT-5.5");
  await page.getByRole("combobox", { name: "Search models" }).press("Enter");
  await expect(page.getByTestId("model-picker")).toContainText("GPT-5.5");
});

test.describe("phone chapters", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  test("a real chapter sheet jumps and returns to the latest answer", async ({ page }) => {
    await signInAndOpen(page);
    await openChat(page);
    await sendAndWait(page, "first phone chapter");
    await sendAndWait(page, "second phone chapter");
    await page.getByRole("button", { name: "Conversation chapters", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Chapters", exact: true });
    await expect(dialog).toBeVisible();
    await dialog.locator(".chapter-entry").first().click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Jump to latest", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Jump to latest", exact: true }).click();
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
  });
});

test("context detail and usage projector state what was measured and what is a projection", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("context-ring").click();
  await page.getByTestId("usage-more").click();
  const detail = page.getByRole("dialog", { name: "Context, usage, and timing" });
  await expect(detail.locator(".context-insight-facts")).toContainText("Cache: No live expiry");
  await expect(detail.locator(".context-insight-facts")).toContainText("not parent-versus-agent session totals");
  await page.keyboard.press("Escape");
  await showSidebar(page);
  await page.getByRole("button", { name: "Usage", exact: true }).click();
  const usage = page.getByRole("dialog", { name: "Usage", exact: true });
  await expect(usage.locator(".usage-runway")).toContainText("At least 3 recent active days");
  await expect(usage.locator(".usage-runway")).toContainText("No costs or limits are inferred from model names");
});
