// Gentle motion: a turn that arrives live rises in (a loaded history does not),
// and none of it runs when the system asks for reduced motion.
import { expect, type Locator, type Page, test } from "@playwright/test";
import { newChat, openContext, openIsland, send, sendAndWait, signInAndOpen, slowMotion } from "./helpers.js";

const animation = (el: Locator) => el.evaluate((node) => ({ name: getComputedStyle(node).animationName, duration: getComputedStyle(node).animationDuration }));

test("a chat's history loads still; a prompt sent live rises in; reduced motion turns it off", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  for (const n of [1, 2, 3]) await sendAndWait(page, `motion history ${n}`);
  // Opened from the server's record, every turn is there at once and none animates.
  await page.reload();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await expect(page.getByTestId("user-prompt")).toHaveText(["motion history 1", "motion history 2", "motion history 3"]);
  await expect(page.locator(".is-arriving")).toHaveCount(0);

  // A prompt sent now arrives live: its bubble and the answer take the entrance.
  await sendAndWait(page, "motion live");
  const bubble = page.locator(".turn-prompt.is-arriving .bubble");
  await expect(bubble).toHaveCount(1);
  await expect(bubble).toContainText("motion live");
  expect(await animation(bubble)).toEqual({ name: "turn-in", duration: "0.38s" });
  const answer = page.locator(".answer.is-arriving");
  await expect(answer).toHaveCount(1);
  expect((await animation(answer)).name).toBe("turn-in");

  // With reduced motion the same entrance has no duration at all.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await sendAndWait(page, "motion reduced");
  const quiet = page.locator(".turn-prompt.is-arriving .bubble", { hasText: "motion reduced" });
  await expect(quiet).toHaveCount(1);
  expect(await animation(quiet)).toEqual({ name: "none", duration: "0s" });
});

test("a streaming answer draws no caret", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow no caret");
  const item = page.locator(".answer.is-streaming .md li:last-child");
  await expect(item).toBeVisible({ timeout: 20_000 });
  expect(await item.evaluate((node) => getComputedStyle(node, "::after").content)).toBe("none");
});

// The start screen's sheet is drawn on a canvas that travels a cell every four seconds (HeroGrid.tsx): the lines are
// soft strokes at one shared phase, so the grid stays even while it moves. A draft in the box holds it still, caret or
// not, and reduced motion leaves one still frame.
test("the hero sheet moves on its canvas, and holds while the box is in use", async ({ page }) => {
  await signInAndOpen(page);
  const canvas = page.locator(".hero-mark-grid canvas");
  await expect(canvas).toBeVisible();
  const frame = () => canvas.evaluate((node) => (node as HTMLCanvasElement).toDataURL());
  const drawn = (data: string) => data.length > 1000;

  // It moves: two frames a moment apart are not the same picture, and neither is blank.
  const first = await frame();
  expect(drawn(first), "the sheet has lines in it").toBe(true);
  await expect.poll(async () => (await frame()) !== first, { timeout: 4000 }).toBe(true);

  // A draft holds it still, even once the box is left.
  const box = page.locator(".composer-input");
  await box.fill("a draft");
  await page.waitForTimeout(600);
  const held = await frame();
  await page.waitForTimeout(700);
  expect(await frame(), "a draft holds the sheet").toBe(held);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.waitForTimeout(500);
  expect(await frame(), "leaving the box does not let it go").toBe(held);

  // Clearing the draft lets it go again.
  await box.fill("");
  await expect.poll(async () => (await frame()) !== held, { timeout: 4000 }).toBe(true);

  // Reduced motion: one frame, and it stays.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.waitForTimeout(700);
  const still = await frame();
  await page.waitForTimeout(700);
  expect(await frame(), "reduced motion leaves the sheet where it is").toBe(still);
});

/** Press a fold's head and sample its body's height and its chevron's turn every frame for half a second. */
const foldFrames = (head: Locator) =>
  head.evaluate(async (button) => {
    const group = button.parentElement as HTMLElement;
    const chevron = button.querySelector<SVGElement>(".fold-chevron");
    if (!chevron) throw new Error("no fold chevron");
    const height = () => group.querySelector(":scope > .collapse")?.getBoundingClientRect().height ?? 0;
    // The chevron's turn in degrees, read from its matrix: the spring passes through the angles between.
    const turn = () => {
      const t = getComputedStyle(chevron).transform;
      const m = new DOMMatrixReadOnly(t === "none" ? undefined : t);
      return Math.round((Math.atan2(m.b, m.a) * 180) / Math.PI);
    };
    const frames: { height: number; turn: number }[] = [{ height: height(), turn: turn() }];
    (button as HTMLButtonElement).click();
    const start = performance.now();
    while (performance.now() - start < 500) {
      await new Promise((r) => requestAnimationFrame(r));
      frames.push({ height: height(), turn: turn() });
    }
    return frames;
  });

test("a status group unfurls and folds on the spring, its chevron turning with it, and cuts under reduced motion", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "delegate a task to another agent");
  await openIsland(page, "Activity");
  const head = page.getByTestId("status-stack").getByRole("button", { name: /^Delegated/ });
  await expect(head).toBeVisible();
  if ((await head.getAttribute("aria-expanded")) === "false") await head.click();
  await expect(head).toHaveAttribute("aria-expanded", "true");
  await page.waitForTimeout(500);
  const between = (frames: { height: number; turn: number }[], full: number) => ({
    heights: frames.filter((f) => f.height > 2 && f.height < full - 2).length,
    turns: frames.filter((f) => Math.abs(f.turn) > 5 && Math.abs(f.turn) < 85).length,
  });

  const shut = await foldFrames(head);
  const full = shut[0]?.height ?? 0;
  expect(full).toBeGreaterThan(20);
  expect(between(shut, full).heights, "the body shrinks through the heights between").toBeGreaterThan(2);
  expect(between(shut, full).turns, "the chevron turns, not snaps").toBeGreaterThan(1);
  await expect(head).toHaveAttribute("aria-expanded", "false");

  const open = await foldFrames(head);
  expect(between(open, full).heights, "the body grows back in").toBeGreaterThan(2);
  expect(between(open, full).turns).toBeGreaterThan(1);
  await expect(head).toHaveAttribute("aria-expanded", "true");

  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.waitForTimeout(400);
  expect(between(await foldFrames(head), full)).toEqual({ heights: 0, turns: 0 });
  expect(between(await foldFrames(head), full)).toEqual({ heights: 0, turns: 0 });
});

/** Click `button` and read `surface`'s opacity every frame for half a second: null once it has left the page. */
const surfaceFrames = (page: Page, button: string, surface: string) =>
  page.evaluate(
    async ({ button, surface }) => {
      const target = document.querySelector<HTMLElement>(button);
      if (!target) throw new Error(`no ${button}`);
      const read = () => {
        const el = document.querySelector(surface);
        return el ? Number(getComputedStyle(el).opacity) : null;
      };
      const frames: (number | null)[] = [read()];
      target.click();
      const start = performance.now();
      // Half a second, then on until it has landed or left (a slowed or busy page takes longer).
      for (let at = 0; at < 500 || (at < 6_000 && ![1, null].includes(frames.at(-1) ?? null)); at = performance.now() - start) {
        await new Promise((r) => requestAnimationFrame(r));
        frames.push(read());
      }
      return frames;
    },
    { button, surface },
  );
/** Click `button`: whether `surface` is there and fading right after, in or out. Both run on real timers, so a busy page may paint no frame between. */
const fadesOn = (page: Page, button: string, surface: string) =>
  page.evaluate(
    async ({ button, surface }) => {
      document.querySelector<HTMLElement>(button)?.click();
      await Promise.resolve();
      // One loaded on demand comes a moment after the click.
      for (let i = 0; i < 300 && !document.querySelector(surface); i++) await new Promise((r) => requestAnimationFrame(r));
      const fades = document.querySelector(surface)?.getAnimations() ?? [];
      return fades.some((a) => Number(a.effect?.getComputedTiming().endTime) > 0 && (a.effect as KeyframeEffect).getKeyframes().some((k) => "opacity" in k));
    },
    { button, surface },
  );
/** Frames strictly between gone and fully there: the surface moving, not cut. */
const moving = (frames: (number | null)[]) => frames.filter((o) => o !== null && o > 0.02 && o < 0.98).length;

test("every surface the chat header opens arrives and leaves with motion, and cuts under reduced motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "a chat for the header's surfaces");
  await slowMotion(page);
  const head = ".chat-header .head-actions";
  const surfaces = [
    // usePane animates the outer slot, whose child DocumentReader keeps its own opacity at 1.
    { name: "document reader", open: `${head} [aria-label="Read a project document"]`, close: `${head} [aria-label="Read a project document"]`, surface: ".document-pane-slot" },
    { name: "chat beside", open: `${head} .split-toggle`, close: `${head} .split-toggle`, surface: ".side-pane-slot" },
    { name: "command palette", open: `${head} .palette-open`, close: ".palette", surface: "dialog.palette" },
    { name: "chat menu", open: `${head} [aria-label="Chat actions"]`, close: ".chat-header .menu-backdrop", surface: ".chat-header .menu-list" },
  ];
  // A visible Context owns its own slot; do not force other panes inert before inspecting their exits.
  const context = { name: "context panel", button: `${head} .head-context`, surface: ".context-panel" };

  for (const s of surfaces) {
    await expect(page.locator(s.surface), `${s.name} starts shut`).toHaveCount(0);
    expect(await fadesOn(page, s.open, s.surface), `${s.name} arrives with motion`).toBe(true);
    await expect(page.locator(s.surface), `${s.name} lands whole`).toHaveCSS("opacity", "1");
    await page.waitForTimeout(200);
    expect(await fadesOn(page, s.close, s.surface), `${s.name} leaves with motion`).toBe(true);
    await expect(page.locator(s.surface), `${s.name} is gone once it has left`).toHaveCount(0);
  }
  await openContext(page);
  expect(await fadesOn(page, context.button, context.surface), "the context panel leaves with motion").toBe(true);
  await expect(page.locator(context.surface)).toHaveCount(0);
  expect(await fadesOn(page, context.button, context.surface), "the context panel arrives with motion").toBe(true);
  await expect(page.locator(context.surface)).toHaveCSS("opacity", "1");

  // Reduced motion: each surface is there or gone, never between.
  await page.emulateMedia({ reducedMotion: "reduce" });
  for (const s of surfaces) {
    expect(moving(await surfaceFrames(page, s.open, s.surface)), `${s.name} opens at once`).toBe(0);
    await page.waitForTimeout(200);
    expect(moving(await surfaceFrames(page, s.close, s.surface)), `${s.name} shuts at once`).toBe(0);
  }
});
