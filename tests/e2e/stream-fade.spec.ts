// Streaming words fade in their own short window, then become the same plain answer text. A word keeps its DOM node
// as the window passes it, so React cannot restart the fade. Settled, code-only and reduced-motion text stays plain.
import { expect, test } from "@playwright/test";
import { newChat, send, signInAndOpen } from "./helpers.js";

test("a streaming answer fades only its newest words and leaves copy text intact", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow moving stream markdown **emphasis** [example](https://example.com) `code words`");
  const answer = page.locator(".answer.is-streaming .md").last();
  await expect(answer).toBeVisible({ timeout: 30_000 });
  await expect(answer.locator(".stream-word").last()).toBeVisible({ timeout: 20_000 });
  await expect.poll(() => answer.locator(".stream-word").count()).toBeGreaterThan(0);

  const current = page.locator(".answer.is-streaming .md > :last-child");
  const words = await current.locator(".stream-word").evaluateAll((nodes) => nodes.map((node) => ({
    text: node.textContent,
    word: node.getAttribute("data-stream-word"),
    opacity: Number(getComputedStyle(node).opacity),
  })));
  expect(words.length).toBeGreaterThan(0);
  expect(await current.evaluate((node) => (node.textContent ?? "").split(/\s+/).filter(Boolean).length)).toBeGreaterThanOrEqual(13);
  expect(words.length).toBeLessThanOrEqual(12);
  expect(words.filter((word) => word.opacity < 1)).not.toHaveLength(0);
  expect(await answer.locator("pre .stream-word, code .stream-word").count()).toBe(0);
  await expect(answer.locator("a")).toHaveAttribute("href", "https://example.com");

  const last = current.locator(".stream-word").last();
  await last.evaluate((node) => { node.setAttribute("data-held-word", ""); });
  const held = current.locator("[data-held-word]");
  await expect(held).toHaveCount(1);
  await expect.poll(() => held.evaluate((node) => Number(getComputedStyle(node).opacity))).toBe(1);
  await expect.poll(() => held.evaluate((node) => node.classList.contains("stream-word")), { timeout: 20_000 }).toBe(false);
  await expect(held).toHaveCount(1, { timeout: 20_000 });
  expect(await held.evaluate((node) => node.classList.contains("stream-word"))).toBe(false);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  expect(await page.locator(".answer .stream-word, .answer [data-stream-word]").count()).toBe(0);
  expect((await page.locator(".answer .md").textContent())?.replace(/\s+/g, " ")).toContain("slow moving stream markdown emphasis example code words");
  await send(page, "slow fenced code\n```text\nplain code words never fade\n```");
  const code = page.locator(".answer.is-streaming .md pre").last();
  await expect(code).toContainText("plain code words");
  expect(await code.locator("..").locator("[data-stream-word]").count()).toBe(0);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
});

test("a thought uses the same streaming fade; reduced motion and a reopened chat do not", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slowthought please");
  const thought = page.locator(".thought-body .md");
  await expect(thought.locator(".stream-word").last()).toBeVisible();
  expect(await thought.locator(".stream-word").count()).toBeLessThanOrEqual(12);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });

  await newChat(page);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await send(page, "reduced motion thought");
  await expect(thought).toBeVisible();
  expect(await page.locator(".thought-body .stream-word").count()).toBe(0);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  expect(await page.locator(".answer .stream-word").count()).toBe(0);
  await newChat(page);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await send(page, "slow reopen");
  await expect(page.locator(".answer.is-streaming .stream-word").last()).toBeVisible();
  await page.reload();
  expect(await page.locator(".stream-word, .answer [data-stream-word]").count()).toBe(0);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
});
