// Streaming words fade in their own short window, then become the same plain answer text. A word keeps its DOM node
// as the window passes it, so React cannot restart the fade. Settled, code-only and reduced-motion text stays plain.
import { expect, test } from "@playwright/test";
import { newChat, send, signInAndOpen } from "./helpers.js";

test("a streaming answer fades only its newest words and leaves copy text intact", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // Record both states at the browser's stream commits, before another chunk can replace the
  // live window between separate Playwright locator calls.
  const capture = await page.evaluateHandle(() => {
    const result = { live: 0, minOpacity: 1, codeMarkers: 0, retained: false };
    let held: Element | undefined;
    const observer = new MutationObserver(() => {
      const live = document.querySelector(".answer.is-streaming .md");
      const block = live?.lastElementChild;
      if (!live || !block) return;
      if (held) {
        if (block.contains(held) && !held.classList.contains("stream-word") && Number(getComputedStyle(held).opacity) === 1) {
          result.retained = true;
          observer.disconnect();
        }
        return;
      }
      if (block.querySelectorAll("[data-stream-word]").length < 13) return;
      const words = [...block.querySelectorAll(".stream-word")];
      const minOpacity = Math.min(1, ...words.map((word) => Number(getComputedStyle(word).opacity)));
      if (minOpacity === 1) return;
      held = words[0];
      result.live = words.length;
      result.minOpacity = minOpacity;
      result.codeMarkers = live.querySelectorAll("pre .stream-word, code .stream-word").length;
    });
    observer.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ["class"] });
    return result;
  });
  await send(page, "slow moving stream markdown **emphasis** [example](https://example.com) `code words`");
  await expect.poll(async () => (await capture.jsonValue()).retained, { timeout: 30_000 }).toBe(true);
  const { live, minOpacity, codeMarkers } = await capture.jsonValue();
  await capture.dispose();
  expect(live).toBeGreaterThan(0);
  expect(live).toBeLessThanOrEqual(12);
  expect(minOpacity).toBeLessThan(1);
  expect(codeMarkers).toBe(0);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  expect(await page.locator(".answer .stream-word, .answer [data-stream-word]").count()).toBe(0);
  await expect(page.locator(".answer .md a")).toHaveAttribute("href", "https://example.com");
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
