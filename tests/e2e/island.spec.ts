// The status island above the composer: one pill that opens upward into its sections, says a change for a moment, and
// never moves anything around it while it does.
import { expect, test, type Page } from "@playwright/test";
import { expectIslandColumns, openIsland, send } from "./helpers.js";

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
  // Sections are one strip; the branch is in it too, with its files.
  await page.getByRole("group", { name: "Status sections" }).getByRole("button", { name: "Git" }).click();
  await expect(page.getByRole("region", { name: "Chat status" })).toContainText("Last commit");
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
  expect(Math.round(at.pill.height)).toBe(32);
});

/** Press a part of the island and read what a sheet draws (its surface while it pours, its own face at rest) on every frame for `ms`. */
const pressSheet = (page: Page, part: string, ms = 900) =>
  page.evaluate(async ({ part, ms }) => {
    const read = () => {
      const sheet = document.querySelector<HTMLElement>("dialog.is-poured[open]");
      const box = (sheet?.dataset.pouring !== undefined ? sheet.querySelector(".sheet-shell") : sheet)?.getBoundingClientRect();
      return box ? { left: box.left, right: box.right, top: box.top, width: box.width, height: box.height } : null;
    };
    const from = document.querySelector(part)!.getBoundingClientRect();
    document.querySelector<HTMLElement>(part)!.click();
    const frames = [];
    const start = performance.now();
    while (performance.now() - start < ms) {
      await new Promise((r) => requestAnimationFrame(r));
      frames.push(read());
    }
    return { from: { left: from.left, right: from.right }, frames };
  }, { part, ms });

test("the island grows into the git panel from the pill and from the bubble, and shrinks back", async ({ page }) => {
  await chatIn(page, "gamma");
  const island = page.locator(".island");
  const row = page.getByTestId("git-row");
  await expect(row).toContainText("main");
  await page.waitForTimeout(700);
  /** Press a part and read the island's box on every frame of the way. */
  const press = (part: string) =>
    page.evaluate(async (part) => {
      const el = document.querySelector(".island")!;
      const frames = [el.getBoundingClientRect()].map((b) => ({ height: b.height, bottom: b.bottom }));
      document.querySelector<HTMLElement>(part)!.click();
      const start = performance.now();
      while (performance.now() - start < 900) {
        await new Promise((r) => requestAnimationFrame(r));
        const b = el.getBoundingClientRect();
        frames.push({ height: b.height, bottom: b.bottom });
      }
      return frames;
    }, part);
  const grew = (frames: Array<{ height: number; bottom: number }>) => {
    const [first, last] = [frames[0]!, frames.at(-1)!];
    expect(last.height).toBeGreaterThan(200);
    expect(frames.filter((f) => f.height > first.height + 8 && f.height < last.height - 8).length, "it is seen growing").toBeGreaterThan(2);
    for (const f of frames) expect(Math.abs(f.bottom - first.bottom), "from a foot that stays put").toBeLessThan(3);
  };
  grew(await press(".island-pill"));
  await expect(island.getByRole("button", { name: "Stage all" })).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect.poll(async () => Math.round((await island.boundingBox())!.height)).toBeLessThan(40);

  // From the bubble beside a plan, straight to its section.
  await send(page, "make a todo list");
  await expect(page.getByTestId("island-pill")).toContainText("1/3");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  await page.mouse.move(4, 4);
  await page.waitForTimeout(700);
  grew(await press(".island-bubble"));
  await expect(page.getByRole("group", { name: "Status sections" }).getByRole("button", { name: "Git" })).toHaveAttribute("aria-pressed", "true");
  await expect(island.getByRole("button", { name: "Stage all" })).toBeVisible();

  // A short window: the panel scrolls under the chat's header, and never over it.
  await page.setViewportSize({ width: 1280, height: 460 });
  await expect.poll(async () => (await island.boundingBox())!.y).toBeGreaterThanOrEqual(40);
});

test("the plan and the files keep their arrows and their titles in the island's own columns", async ({ page }) => {
  await chatIn(page, "gamma");
  await send(page, "make a todo list");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  await expectIslandColumns(await openIsland(page, "Plan"));
  await expectIslandColumns(await openIsland(page, "Git"));
});

test("a changed file opens out of the recap with nothing loading in between", async ({ page }) => {
  await chatIn(page, "gamma");
  await send(page, "ticking testrun toolfail edit");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  const island = await openIsland(page, "Recap");
  await expect(island.getByRole("button", { name: /^File: / })).toBeVisible();
  await page.waitForTimeout(600);
  const { frames } = await pressSheet(page, ".work-evidence.is-edit");
  // A viewer that has to be waited for comes 300 ms late.
  expect(frames.findIndex((f) => f !== null)).toBeGreaterThanOrEqual(0);
  expect(frames.findIndex((f) => f !== null)).toBeLessThan(8);
  const viewer = page.getByRole("dialog", { name: /^File / });
  await expect(viewer).toBeVisible();
  // The island shut behind it, so it goes back into the pill.
  await page.keyboard.press("Escape");
  await expect(viewer).toHaveCount(0);
  await expect(page.getByTestId("island-pill")).toBeVisible();
});

test("an island with nothing left to say shrinks away, and the transcript glides into its place", async ({ page }) => {
  const chatId = await chatIn(page, "alpha");
  await send(page, "toolchain slow work to queue behind");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await expect(page.locator(".status-stack")).toHaveCount(0);
  await page.request.post(`/api/chats/${chatId}/messages`, { data: { text: "then summarize", mode: "followUp" } });
  await expect(page.getByTestId("island-pill")).toContainText("then summarize");
  await openIsland(page);
  await page.waitForTimeout(600);
  const frames = page.evaluate(async () => {
    const seen: { row: number; width: number }[] = [];
    const start = performance.now();
    while (performance.now() - start < 5000) {
      await new Promise((r) => requestAnimationFrame(r));
      const row = document.querySelector(".status-stack");
      if (!row && seen.length > 0) break;
      if (row?.classList.contains("is-leaving")) seen.push({ row: row.getBoundingClientRect().height, width: row.querySelector(".island")!.getBoundingClientRect().width });
    }
    return seen;
  });
  await page.getByTestId("queue-row").hover();
  await page.getByRole("button", { name: /^Remove the queued/ }).click();
  const seen = await frames;
  expect(seen.length).toBeGreaterThan(4);
  expect(seen.at(-1)!.width).toBeLessThan(seen[0]!.width / 3);
  expect(seen.at(-1)!.row, "its row has closed before it goes").toBeLessThan(4);
  await expect(page.locator(".status-stack")).toHaveCount(0);
});
