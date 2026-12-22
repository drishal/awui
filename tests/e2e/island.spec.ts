// The status island above the composer: one pill that opens upward into its sections, says a change for a moment, and
// never moves anything around it while it does.
import { expect, test, type Page } from "@playwright/test";
import { openIsland, send } from "./helpers.js";

async function chatIn(page: Page, project: string): Promise<string> {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await page.request.post("/api/workspaces/open", { data: { path: `${root}/${project}` } })).json()) as { id: string };
  const chat = (await (await page.request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  await page.goto(`/#chat=${chat.chatId}`);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  return chat.chatId;
}

/** Press the pill and read its surface, the composer and the transcript's last row on every frame for `ms`. */
const pressFrames = (page: Page, ms = 700) =>
  page.evaluate(async (ms) => {
    const box = (selector: string) => document.querySelector(selector)!.getBoundingClientRect();
    const read = () => ({ width: box(".island").width, height: box(".island").height, foot: box(".island").bottom, card: box(".composer-card").top, answer: box('[data-testid="answer"]').top });
    const frames = [read()];
    document.querySelector<HTMLElement>(".island-pill")!.click();
    const start = performance.now();
    while (performance.now() - start < ms) {
      await new Promise((r) => requestAnimationFrame(r));
      frames.push(read());
    }
    return frames;
  }, ms);

test("the pill opens upward on a spring without moving the page, and the same button closes it", async ({ page }) => {
  await chatIn(page, "gamma");
  await send(page, "make a todo list");
  const pill = page.getByRole("button", { name: /^Chat status: Ship the change, 1\/3/ });
  await expect(pill).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByTestId("answer")).toBeVisible();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  await page.waitForTimeout(600);

  const open = await pressFrames(page);
  const [from, to] = [open[0]!, open.at(-1)!];
  expect(to.width).toBeGreaterThan(from.width + 100);
  expect(to.height).toBeGreaterThan(from.height + 60);
  expect(open.filter((f) => f.height > from.height + 4 && f.height < to.height - 4).length, "it grows through the heights between").toBeGreaterThan(2);
  // Its foot, the prompt box and the transcript stay exactly where they were.
  for (const f of open) {
    expect(Math.abs(f.foot - from.foot)).toBeLessThan(1);
    expect(Math.abs(f.card - from.card)).toBeLessThan(1);
    expect(Math.abs(f.answer - from.answer)).toBeLessThan(1);
  }
  await expect(pill).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByRole("region", { name: "Chat status" }).getByRole("list", { name: "Todo phases" })).toBeVisible();
  // Sections are one strip; the branch is in it too, and leads to its files.
  await page.getByRole("group", { name: "Status sections" }).getByRole("button", { name: "Git" }).click();
  await expect(page.getByTestId("git-row")).toContainText("main");
  await pill.click();
  await expect(page.getByRole("region", { name: "Chat status" })).toHaveCount(0);
  await expect(pill).toHaveAttribute("aria-expanded", "false");

  // Reduced motion lands it at once.
  await page.emulateMedia({ reducedMotion: "reduce" });
  const still = await pressFrames(page, 300);
  expect(new Set(still.slice(2).map((f) => Math.round(f.height))).size).toBe(1);
});

test("the pointer swells the pill, a press squeezes it, and neither moves its foot or the page", async ({ page }) => {
  await chatIn(page, "gamma");
  await send(page, "make a todo list");
  const pill = page.getByTestId("island-pill");
  await expect(pill).toContainText("1/3");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  await page.mouse.move(4, 4);
  await page.waitForTimeout(600);
  const read = () => page.evaluate(() => {
    const box = (selector: string) => document.querySelector(selector)!.getBoundingClientRect();
    const [pill, card] = [box(".island"), box(".composer-card")];
    return { width: pill.width, height: pill.height, foot: pill.bottom, card: card.top };
  });
  const rest = await read();
  await pill.hover();
  await expect.poll(async () => (await read()).width).toBeCloseTo(rest.width + 14, 0);
  const over = await read();
  expect(over.height).toBeCloseTo(rest.height + 4, 0);
  await page.mouse.down();
  await expect.poll(async () => (await read()).width / over.width).toBeLessThan(0.96);
  const pressed = await read();
  for (const at of [over, pressed]) {
    expect(Math.abs(at.foot - rest.foot)).toBeLessThan(1);
    expect(at.card).toBe(rest.card);
  }
  // Let go somewhere else: no press, and it comes back to exactly what it was.
  await page.mouse.move(4, 4);
  await page.mouse.up();
  await expect(pill).toHaveAttribute("aria-expanded", "false");
  await expect.poll(async () => (await read()).width).toBeCloseTo(rest.width, 1);
  // With reduced motion the pointer changes its light, never its size.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await pill.hover();
  await page.waitForTimeout(200);
  expect((await read()).width).toBeCloseTo(rest.width, 1);
});

test("a keyboard opens it, walks into it, and Escape hands the focus back", async ({ page }) => {
  await chatIn(page, "gamma");
  await send(page, "make a todo list");
  const pill = page.getByTestId("island-pill");
  await expect(pill).toContainText("1/3");
  await pill.focus();
  await page.keyboard.press("Enter");
  await expect(pill).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Tab");
  await expect(page.getByRole("group", { name: "Status sections" }).getByRole("button", { name: "Plan" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(pill).toHaveAttribute("aria-expanded", "false");
  await expect(pill).toBeFocused();
});

test("a queued message shows for a moment, then the island goes back to what matters", async ({ page }) => {
  const chatId = await chatIn(page, "gamma");
  await send(page, "make a todo list");
  const pill = page.getByTestId("island-pill");
  await expect(pill).toContainText("1/3");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  await send(page, "toolchain slow work to queue behind");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await page.mouse.move(4, 4);
  await page.request.post(`/api/chats/${chatId}/messages`, { data: { text: "then summarize", mode: "followUp" } });
  await expect(pill).toContainText("Queuedthen summarize");
  // What it displaced waits beside it, and a reader is told once.
  await expect(page.getByTestId("island-bubble")).toContainText("1/3");
  await expect(page.locator(".status-stack [role=status].visually-hidden")).toHaveText("Queued: then summarize");
  await expect(pill).toContainText("1/3", { timeout: 6_000 });
  // The queue is still a press away, and can be edited there: Escape ends the edit, not the island.
  await openIsland(page, "Queue");
  const row = page.getByTestId("queue-row");
  await row.hover();
  await row.getByRole("button", { name: /^Edit the queued/ }).click();
  await row.getByRole("textbox").press("Escape");
  await expect(row.getByRole("textbox")).toHaveCount(0);
  await expect(pill).toHaveAttribute("aria-expanded", "true");
});

test("a waiting request leads the island, and its press goes to the card that answers it", async ({ page }) => {
  await chatIn(page, "gamma");
  await send(page, "ask before reading");
  const card = page.getByTestId("approval-card");
  await expect(card).toBeVisible();
  const pill = page.getByTestId("island-pill");
  await expect(pill).toContainText("Waiting for your answer");
  await pill.click();
  await expect.poll(() => page.evaluate(() => document.activeElement?.closest('[data-testid="approval-card"]') !== null)).toBe(true);
});

test("a narrow composer keeps the island inside it, words cut before edges", async ({ page }) => {
  await chatIn(page, "gamma");
  await send(page, "toolchain slow work to queue behind");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await page.setViewportSize({ width: 860, height: 800 });
  const chatId = page.url().split("#chat=")[1]!;
  await page.request.post(`/api/chats/${chatId}/messages`, { data: { text: "a long follow-up that cannot possibly fit on one line of a pill, however wide the pill is allowed to become here", mode: "followUp" } });
  await expect(page.getByTestId("island-pill")).toContainText("a long follow-up");
  await page.waitForTimeout(700);
  const at = await page.evaluate(() => {
    const box = (s: string) => document.querySelector(s)!.getBoundingClientRect();
    return { row: box(".status-stack"), pill: box(".island"), bubble: box(".island-bubble") };
  });
  expect(at.pill.left).toBeGreaterThanOrEqual(at.row.left - 1);
  expect(at.bubble.right).toBeLessThanOrEqual(at.row.right + 1);
  expect(Math.round(at.bubble.left - at.pill.right)).toBe(6);
  expect(at.pill.height).toBe(32);
});
