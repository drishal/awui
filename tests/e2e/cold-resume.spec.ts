import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { newChat, sendAndWait, signInAndOpen } from "./helpers.js";

// Cold resume: a chat idle past its prompt cache's expiry offers a compaction before the next
// prompt. The fake harness's "coldcache" scenario is a 260k-token session whose cache went cold
// half an hour ago.

test("an idle chat past its prompt cache's expiry offers a compaction, and compacting clears it", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "coldcache please");
  const hint = page.locator(".cold-resume");
  await expect(hint).toBeVisible();
  await expect(hint).toContainText("The prompt cache expired 30m ago: the next prompt re-sends 260,000 tokens.");
  await hint.getByRole("button", { name: "Compact first" }).click();
  await expect(page.getByText("Compacted conversation")).toBeVisible({ timeout: 15_000 });
  // The session is smaller now and its cache is warm again, so there is nothing left to offer.
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await expect(page.locator(".cold-resume")).toBeHidden();
});

test("its \"Don't ask again\" is remembered on the device", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "coldcache please");
  const hint = page.locator(".cold-resume");
  await expect(hint).toBeVisible();
  await hint.getByRole("button", { name: "Don't ask again" }).click();
  await expect(hint).toBeHidden();
  await page.reload();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await expect(page.locator(".cold-resume")).toBeHidden();
});

test("a session below the token floor gets no hint", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "hello there");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  await expect(page.locator(".cold-resume")).toBeHidden();
});

test("the hint is a card of the strip's family, in the strip's rhythm", async ({ page }) => {
  // A repository of this test's own, so the strip's branch lane is there to hold the hint against.
  const project = path.join(process.env.AWUI_E2E_ROOT as string, "coldcard");
  mkdirSync(project, { recursive: true });
  const git = (...args: string[]) => execFileSync("git", args, { cwd: project, stdio: "ignore" });
  git("init", "-q", "-b", "main");
  git("config", "user.name", "E2E");
  git("config", "user.email", "e2e@example.com");
  writeFileSync(path.join(project, "readme.md"), "# Cold card\n");
  git("add", "-A");
  git("commit", "-qm", "first");
  await signInAndOpen(page, "coldcard");
  await newChat(page);
  await sendAndWait(page, "coldcache please");
  const hint = page.locator(".cold-resume");
  await expect(hint).toBeVisible();
  const lane = page.getByTestId("git-row");
  await expect(lane).toBeVisible();
  // The card rises in over its own 0.2s entrance: measure it where it rests, not mid-rise (8px high).
  await hint.evaluate(async (el) => {
    await Promise.all(el.getAnimations().map((a) => a.finished.catch(() => undefined)));
  });
  // The lane folds in on a Collapse: measure its resting layout, not a frame of that grow.
  await expect(page.locator(".status-stack .collapse").first()).toHaveClass(/is-settled/);

  const facts = await page.evaluate(() => {
    const corners = (el: Element) => {
      const parts = getComputedStyle(el).borderRadius.split("/")[0]!.trim().split(/\s+/).map(parseFloat);
      const [a, b = a, c = a, d = b] = parts;
      return [a, b, c, d];
    };
    const box = (el: Element) => {
      const r = el.getBoundingClientRect();
      return { top: r.top, bottom: r.bottom, height: r.height, left: r.left, width: r.width };
    };
    const card = (el: Element) => ({ ...box(el), corners: corners(el), edge: getComputedStyle(el).borderTopWidth, face: getComputedStyle(el).backgroundColor });
    const hint = document.querySelector(".cold-resume") as Element;
    const dock = document.querySelector(".status-stack") as Element;
    const prompt = document.querySelector(".composer-card") as Element;
    return {
      hint: card(hint),
      lane: card(document.querySelector('[data-testid="git-row"]') as Element),
      dock: box(dock),
      prompt: box(prompt),
      radiusToken: getComputedStyle(document.documentElement).getPropertyValue("--r-lg").trim(),
      // One button row: the actions are the strip's own small buttons, not a second control family.
      buttons: [...hint.querySelectorAll("button")].map((b) => ({ name: b.textContent?.trim(), height: Math.round(b.getBoundingClientRect().height) })),
    };
  });

  // The same face as the branch lane: 92% of the dock's face, so the hint sits at the dock's height in both
  // schemes instead of being a card of its own colour.
  expect(facts.hint.face).toBe(facts.lane.face);
  expect(facts.hint.face).not.toBe("rgba(0, 0, 0, 0)");
  // A hairline and the dock's corners, not a literal 12px that could drift from the token.
  expect(facts.hint.edge).toBe("1px");
  expect(facts.hint.corners).toEqual(facts.lane.corners);
  expect(facts.hint.corners).toEqual([Number.parseFloat(facts.radiusToken), Number.parseFloat(facts.radiusToken), Number.parseFloat(facts.radiusToken), Number.parseFloat(facts.radiusToken)]);
  // One row tall while the sentence fits on one line, as tall as the lane above it.
  expect(facts.hint.height).toBe(32);
  expect(facts.lane.height).toBe(32);
  // The strip's gap on both sides: the lane above, the prompt below.
  expect(Math.round(facts.hint.top - facts.dock.bottom)).toBe(6);
  expect(Math.round(facts.prompt.top - facts.hint.bottom)).toBe(6);
  // Both actions are the small button the strip's paused chain already uses.
  expect(facts.buttons.map((b) => b.name)).toEqual(["Compact first", "Don't ask again"]);
  expect(facts.buttons.map((b) => b.height)).toEqual([28, 28]);
});
