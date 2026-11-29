// A genuine end-to-end check of the new reading controls and model picker.
// Browser selects the existing fake harness's real emitted tool/Markdown frames.
import { expect, test } from "@playwright/test";
import { openChat, sendAndWait, showSidebar, signInAndOpen } from "./helpers.js";

test("chapters, folds and evidence navigate to actual turn/work results", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await sendAndWait(page, "longcode");
  const answer = page.getByTestId("answer").last();
  await expect(answer.locator(".reading-limit-toggle")).toHaveText("Show full response");
  await expect(answer.locator(".code-fold-button")).toHaveText("Show all 72 lines");
  await expect(answer.locator(".code-block")).not.toContainText("fact72");
  await answer.locator(".code-fold-button").click();
  await expect(answer.locator(".code-block")).toContainText("const fact72 = 72;");
  await expect(answer.locator(".code-fold-button")).toHaveText("Show less");
  await answer.locator(".code-fold-button").click();
  await expect(answer.locator(".code-block")).not.toContainText("fact72");
  await answer.locator(".reading-limit-toggle").click();
  await expect(answer.locator(".reading-limit-toggle")).toHaveText("Show less");
  await sendAndWait(page, "first chapter");
  await sendAndWait(page, "second chapter");
  await page.getByRole("button", { name: "Conversation chapters", exact: true }).click();
  const nav = page.getByRole("complementary", { name: "Chapters in this conversation" });
  await expect(nav).toBeVisible();
  await expect(nav).toBeVisible();
  await expect(nav.locator(".chapter-entry")).toHaveCount(4);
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
