import { expect, test, type Locator, type Page } from "@playwright/test";
import { alwaysShowTabs, sendAndWait, signInAndOpen, slowMotion } from "./helpers.js";

// The strip from the first chat on: these tests read or press its tabs.
test.beforeEach(({ page }) => alwaysShowTabs(page));

/**
 * The start card's flights (morph.ts): the composer card keeps one identity between the dock and
 * the start screen's centred slot, and the first send launches its words into the first bubble.
 * Rects sampled every animation frame through the real clicks; reduced motion lands at once.
 * Assertions are on positions, never on classes or animation names.
 */

interface FlightSamples {
  card: number[];
  bubble: number[];
  answer: number[];
  /** Frames in a row in which nothing sampled moved. */
  still: number;
}

/** Record the card's, the sent prompt's and the answer's painted tops every frame until stopped. */
async function installSampler(page: Page, bubbleText: string): Promise<void> {
  await page.evaluate((text) => {
    const w = window as unknown as { __flight: FlightSamples | null; __flightOn: boolean };
    w.__flight = { card: [], bubble: [], answer: [], still: 0 };
    w.__flightOn = true;
    const top = (el: Element | null) => (el ? el.getBoundingClientRect().top : null);
    let last = "";
    const grab = () => {
      if (!w.__flightOn) return;
      const out = w.__flight as FlightSamples;
      const cardTop = top(document.querySelector(".composer-card"));
      if (cardTop !== null) out.card.push(cardTop);
      const bubble = [...document.querySelectorAll('[data-testid="user-prompt"]')].find((el) => el.textContent.includes(text));
      const bubbleTop = top(bubble ?? null);
      if (bubbleTop !== null) out.bubble.push(bubbleTop);
      const answers = document.querySelectorAll('[data-testid="answer"]');
      const answerTop = top(answers.length ? (answers[answers.length - 1] ?? null) : null);
      if (answerTop !== null) out.answer.push(answerTop);
      const now = [cardTop, bubbleTop, answerTop].map((y) => (y === null ? "" : y.toFixed(1))).join();
      out.still = now === last ? out.still + 1 : 0;
      last = now;
      requestAnimationFrame(grab);
    };
    requestAnimationFrame(grab);
  }, bubbleText);
}

async function readSampler(page: Page): Promise<FlightSamples> {
  // The flights are over once nothing sampled has moved for thirty frames (slowed ones, or a busy machine, take longer).
  await page.waitForFunction(() => (window as unknown as { __flight: FlightSamples }).__flight.still > 30);
  return page.evaluate(() => {
    const w = window as unknown as { __flight: FlightSamples; __flightOn: boolean };
    w.__flightOn = false;
    return w.__flight;
  });
}

const topOf = (locator: Locator) => locator.evaluate((el) => el.getBoundingClientRect().top);

function between(samples: number[], a: number, b: number): number {
  const [lo, hi] = a < b ? [a, b] : [b, a];
  return samples.filter((y) => y > lo + 4 && y < hi - 4).length;
}

/** A settled chat (its dock card down) reached through the start screen's own send. */
async function startWithChat(page: Page, prompt: string): Promise<{ dockTop: number }> {
  await signInAndOpen(page, "alpha");
  await sendAndWait(page, prompt);
  await page.waitForTimeout(700);
  return { dockTop: await topOf(page.locator(".composer-card")) };
}

test("a new tab flies the dock card up to the start slot", async ({ page }) => {
  const { dockTop } = await startWithChat(page, "Flight probe one");
  await slowMotion(page);
  await installSampler(page, "Flight probe one");
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await expect(page.getByRole("heading", { name: /^What should / })).toBeVisible();
  await page.waitForTimeout(1200);
  const samples = await readSampler(page);
  const startTop = await topOf(page.locator(".composer-card"));
  expect(dockTop - startTop).toBeGreaterThan(100);
  expect(Math.abs(samples.card[0]! - dockTop)).toBeLessThan(4);
  expect(between(samples.card, dockTop, startTop)).toBeGreaterThanOrEqual(5);
  expect(Math.min(...samples.card)).toBeLessThan(startTop - 2);
  expect(Math.abs(samples.card[samples.card.length - 1]! - startTop)).toBeLessThan(2);
});

test("returning to an open tab flies the card back down into the dock", async ({ page }) => {
  const { dockTop } = await startWithChat(page, "Flight probe two");
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await expect(page.getByRole("heading", { name: /^What should / })).toBeVisible();
  await page.waitForTimeout(900);
  const startTop = await topOf(page.locator(".composer-card"));
  await slowMotion(page);
  await installSampler(page, "Flight probe two");
  await page.getByRole("tab", { name: /Flight probe two/ }).click();
  await page.waitForTimeout(1200);
  const samples = await readSampler(page);
  const landedTop = await topOf(page.locator(".composer-card"));
  expect(Math.abs(landedTop - dockTop)).toBeLessThan(2);
  expect(Math.abs(samples.card[0]! - startTop)).toBeLessThan(4);
  expect(between(samples.card, startTop, landedTop)).toBeGreaterThanOrEqual(5);
  expect(Math.max(...samples.card)).toBeGreaterThan(landedTop + 2);
  expect(Math.abs(samples.card[samples.card.length - 1]! - landedTop)).toBeLessThan(2);
});

test("the first send drops the card, lifts the prompt into its bubble and rises the answer", async ({ page }) => {
  await signInAndOpen(page, "alpha");
  const text = "Flight probe three";
  await page.getByRole("textbox", { name: "Message" }).fill(text);
  await page.waitForTimeout(300);
  const startTop = await topOf(page.locator(".composer-card"));
  await slowMotion(page);
  await installSampler(page, text);
  await page.getByRole("button", { name: "Send", exact: true }).click();
  const turn = page.getByTestId("turn").last();
  await expect(turn.getByTestId("answer")).toBeVisible({ timeout: 20000 });
  await page.waitForTimeout(1400);
  const samples = await readSampler(page);
  const dockTop = await topOf(page.locator(".composer-card"));
  const bubbleTop = await topOf(turn.getByTestId("user-prompt"));
  const answerTop = await topOf(turn.getByTestId("answer"));
  expect(dockTop - startTop).toBeGreaterThan(100);
  expect(Math.abs(samples.card[0]! - startTop)).toBeLessThan(4);
  expect(between(samples.card, startTop, dockTop)).toBeGreaterThanOrEqual(5);
  expect(Math.max(...samples.card)).toBeGreaterThan(dockTop + 2);
  expect(Math.abs(samples.card[samples.card.length - 1]! - dockTop)).toBeLessThan(2);
  expect(samples.bubble.length).toBeGreaterThan(10);
  expect(Math.max(...samples.bubble)).toBeGreaterThan(bubbleTop + 50);
  expect(new Set(samples.bubble.map((y) => Math.round(y))).size).toBeGreaterThanOrEqual(6);
  expect(Math.abs(samples.bubble[samples.bubble.length - 1]! - bubbleTop)).toBeLessThan(3);
  expect(samples.answer.length).toBeGreaterThan(5);
  expect(Math.max(...samples.answer)).toBeGreaterThan(answerTop + 30);
  expect(Math.abs(samples.answer[samples.answer.length - 1]! - answerTop)).toBeLessThan(3);
});

test("reduced motion lands every flight at once", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  const { dockTop } = await startWithChat(page, "Flight probe reduced");
  await installSampler(page, "Flight probe reduced");
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await page.waitForTimeout(900);
  const up = await readSampler(page);
  const startTop = await topOf(page.locator(".composer-card"));
  expect(dockTop - startTop).toBeGreaterThan(100);
  expect(up.card.every((y) => Math.abs(y - dockTop) <= 2 || Math.abs(y - startTop) <= 2)).toBe(true);
  expect(up.card.some((y) => Math.abs(y - startTop) <= 2)).toBe(true);
  await installSampler(page, "Flight probe reduced");
  await page.getByRole("tab", { name: /Flight probe reduced/ }).click();
  await page.waitForTimeout(900);
  const down = await readSampler(page);
  expect(down.card.every((y) => Math.abs(y - startTop) <= 2 || Math.abs(y - dockTop) <= 2)).toBe(true);
});
