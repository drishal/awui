// Shared-element shell motion: one delayed loader, one active wash, one title handoff.
// These read the running animations, not just the stylesheet's promises. The suite shares one server, so
// each test names its own sessions and picks its row from the list it is drawn in.
import { expect, type Locator, type Page, test } from "@playwright/test";
import { newChat, sendAndWait, showSidebar, signInAndOpen } from "./helpers.js";
import { isolatedTest } from "./isolated-fixture.js";

const sidebar = (page: Page) => page.getByRole("complementary", { name: "Sessions" });

/** The row titled `title` in the project's own list (it can be in Working too). */
const row = (page: Page, title: string): Locator => sidebar(page).locator(".session-sublist").last().locator(".session", { hasText: title });

async function openSessions(page: Page, tag: string): Promise<void> {
  await signInAndOpen(page);
  for (const word of ["first", "second", "third"]) {
    await newChat(page);
    await sendAndWait(page, `${tag} ${word} session`);
  }
  await showSidebar(page);
  await expect(row(page, `${tag} first session`)).toBeVisible();
}

test("a session switch has one delayed loader and no triple exposure", async ({ page }) => {
  await openSessions(page, "loader");
  // A fresh page has no cached snapshot, so the open goes through the loading surface.
  await page.reload();
  await showSidebar(page);
  await expect(page.getByTestId("user-prompt").filter({ hasText: "loader third session" })).toBeVisible();
  await page.route("**/api/chats/*", async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 600));
    await route.continue();
  });
  await row(page, "loader first session").click();
  // The old thread leaves before a loading surface appears; there is never an old answer beside it.
  await expect(page.getByTestId("user-prompt").filter({ hasText: "loader third session" })).toHaveCount(0);
  await expect(page.locator(".switch-splash")).toHaveCount(0);
  await expect(page.locator(".switch-splash")).toBeVisible({ timeout: 2_000 });
  await expect(page.getByTestId("user-prompt").filter({ hasText: "loader third session" })).toHaveCount(0);
  await expect(page.locator(".switch-splash")).toHaveCount(0, { timeout: 10_000 });
  await expect(page.getByTestId("user-prompt").filter({ hasText: "loader first session" })).toBeVisible();
});

isolatedTest("a reversed selection starts where the moving wash was painted", async ({ page }) => {
  await openSessions(page, "reverse");
  const wash = sidebar(page).locator(".session-sublist").last().locator(".session-active-bg");
  const original = row(page, "reverse third session");
  await row(page, "reverse first session").click();
  const [previous, before] = await wash.evaluate(el => {
    const run = el.getAnimations().find(a => a.id === "morph:session-active")!;
    run.playbackRate = 0;
    run.currentTime = 19;
    const previous = el.getBoundingClientRect().y;
    run.currentTime = 20;
    return [previous, el.getBoundingClientRect().y] as const;
  });
  expect(Math.abs(before - previous)).toBeGreaterThan(0);
  await original.click();
  // The held run stays until the reversal's own replaces it.
  await expect.poll(() => wash.evaluate(el => el.getAnimations().some(a => a.id === "morph:session-active" && a.playbackRate !== 0))).toBe(true);
  const [start, next] = await wash.evaluate(el => {
    const run = el.getAnimations().find(a => a.id === "morph:session-active")!;
    run.currentTime = 0;
    const y = el.getBoundingClientRect().y;
    // At 8 ms the new spring may already be turning; compare the pose at reversal.
    run.currentTime = 1;
    const next = el.getBoundingClientRect().y;
    run.finish();
    return [y, next] as const;
  });
  expect(Math.abs(start - before)).toBeLessThan(1);
  expect((next - start) * (before - previous)).toBeGreaterThan(0);
  await expect.poll(async () => Math.abs((await wash.boundingBox())!.y - (await original.boundingBox())!.y)).toBeLessThan(1);
});

test("selection glides and the session title lands in the header, without replaying row entrances", async ({ page }) => {
  await openSessions(page, "glide");
  const list = sidebar(page).locator(".session-sublist").last();
  const wash = list.locator(".session-active-bg");
  await expect(wash).toBeVisible();
  const target = row(page, "glide first session");
  // Watched from inside the page, every frame: the title's landing is 240ms, shorter than the gap between two polls.
  await page.evaluate(() => {
    const seen: string[] = [];
    (window as unknown as { __moves: string[] }).__moves = seen;
    const tick = () => {
      for (const [part, selector] of [["wash", ".session-active-bg"], ["title", ".chat-title h1"]] as const)
        for (const el of document.querySelectorAll(selector)) for (const run of el.getAnimations()) if (!seen.includes(`${part} ${run.id}`)) seen.push(`${part} ${run.id}`);
      requestAnimationFrame(tick);
    };
    tick();
  });
  await target.click();
  // Either can start first: a server that answers at once lands the title in the frame the wash would have had to itself.
  const moves = () => page.evaluate(() => (window as unknown as { __moves: string[] }).__moves);
  await expect.poll(moves).toContain("title morph:sidebar-title");
  await expect.poll(moves).toContain("wash morph:session-active");
  await expect.poll(async () => {
    const a = (await wash.boundingBox())?.y ?? -1000;
    const b = (await target.boundingBox())?.y ?? 1000;
    return Math.abs(a - b);
  }).toBeLessThan(2);
  await page.waitForTimeout(350);
  // Every existing row has finished. Only the indicator and header moved; nothing re-enters as a list.
  const entrances = await sidebar(page).locator(".session-item").evaluateAll((rows) => rows.flatMap((r) => r.getAnimations().map((a) => a.id)));
  expect(entrances).toEqual([]);
  await expect(page.locator("main.main.is-swapping")).toHaveCount(0);
});

isolatedTest("the selection glides from where the list was scrolled to", async ({ page }) => {
  await openSessions(page, "scrolled");
  const wash = sidebar(page).locator(".session-sublist").last().locator(".session-active-bg");
  // A window this short puts the open row below the fold until the list is scrolled.
  await page.setViewportSize({ width: 1280, height: 330 });
  const list = sidebar(page).locator(".session-list");
  await list.evaluate((el) => { el.scrollTop = 0; });
  await page.waitForTimeout(400);
  const target = row(page, "scrolled first session");
  const open = row(page, "scrolled third session");
  await target.evaluate((el) => el.scrollIntoView({ block: "end" }));
  const before = (await open.boundingBox())!.y;
  await target.evaluate((el) => (el as HTMLElement).click());
  await expect(target).toHaveAttribute("aria-current", "true");
  const start = await wash.evaluate((el) => {
    const run = el.getAnimations().find((a) => a.id === "morph:session-active");
    if (!run) return null;
    run.currentTime = 0;
    return el.getBoundingClientRect().y;
  });
  expect(start).not.toBeNull();
  expect(Math.abs(start! - before)).toBeLessThan(2);
});

test("reduced motion makes the same session switch instant", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await openSessions(page, "still");
  const wash = sidebar(page).locator(".session-sublist").last().locator(".session-active-bg");
  await row(page, "still first session").click();
  await expect(page.getByTestId("user-prompt").filter({ hasText: "still first session" })).toBeVisible();
  expect(await page.locator(".chat-title h1").evaluate((el) => el.getAnimations().map((a) => a.id))).toEqual([]);
  expect(await wash.evaluate((el) => el.getAnimations().map((a) => a.id))).toEqual([]);
});
