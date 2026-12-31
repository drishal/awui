import { expect, type Locator, type Page } from "@playwright/test";
import { newChat, send, sendAndWait, signInAndOpen } from "./helpers.js";
import { isolatedTest as test } from "./isolated-fixture.js";

declare global {
  interface Window {
    /** The page's own frame scheduler, put back after a test holds every frame. */
    __awuiFrames?: typeof window.requestAnimationFrame;
  }
}

async function unified(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("switch", { name: "Unified sessions" }).check();
  await page.keyboard.press("Escape");
}

function sidebar(page: Page) {
  return page.locator(".sidebar");
}

function inbox(page: Page) {
  return sidebar(page).getByRole("list", { name: "Sessions across harnesses" });
}

async function rowAction(page: Page, title: string, action: string) {
  await sidebar(page).getByRole("button", { name: `More for ${title}`, exact: true }).click();
  await page.getByRole("menuitem", { name: action, exact: true }).click();
}

async function listOption(page: Page, name: string) {
  await sidebar(page).getByRole("button", { name: "Session list options", exact: true }).click();
  await page.getByRole("menu", { name: "Session list options" }).getByRole(name === "Group by project" ? "menuitemcheckbox" : "menuitem", { name, exact: true }).click();
}

/**
 * A wash's own animated travel is measured, not guessed: after a click moves the open session between categories,
 * its highlight must move with it rather than being left behind (or two of them sitting on the page at once).
 * "Every wash is somewhere sensible" is the invariant: an old wash either hides or is on the row that now carries
 * it, and any wash that is not on its own row is travelling.
 */
function watchWashes(page: Page): Promise<void> {
  return page.evaluate(() => {
    const w = window as unknown as { __washWatch?: number; __washSamples?: Array<Array<{ parent: string; hidden: boolean; onRow: boolean; moved: string | null; top: number }>> };
    w.__washSamples = [];
    const tick = () => {
      w.__washSamples!.push(
        [...document.querySelectorAll<HTMLElement>(".unified-session-list .session-active-bg")].map((wash) => {
          const row = wash.parentElement?.querySelector('.session[aria-current="true"]');
          const box = wash.getBoundingClientRect();
          const own = row && row.closest(".session-item")?.parentElement === wash.parentElement;
          return {
            parent: wash.parentElement?.className ?? "",
            hidden: wash.hidden === true,
            onRow: own === true && Math.round(box.top) === Math.round(row.getBoundingClientRect().top),
            moved: wash.getAttribute("data-moved"),
            top: Math.round(box.top),
          };
        }),
      );
      w.__washWatch = requestAnimationFrame(tick);
    };
    tick();
  });
}

/** Stop sampling and report what the washes have been doing since the watch started. */
function washSamples(page: Page): Promise<Array<Array<{ parent: string; hidden: boolean; onRow: boolean; moved: string | null; top: number }>>> {
  return page.evaluate(() => {
    cancelAnimationFrame((window as unknown as { __washWatch: number }).__washWatch);
    return (window as unknown as { __washSamples: Array<Array<{ parent: string; hidden: boolean; onRow: boolean; moved: string | null; top: number }>> }).__washSamples;
  });
}

/** Wait for the inbox's own list and fold motion to settle before measuring the next action. */
async function quiet(page: Page): Promise<void> {
  await expect
    .poll(() =>
      page.evaluate(() => {
        const list = document.querySelector(".unified-session-list");
        if (!list || list.querySelector(".session.is-gliding")) return false;
        return ![...list.querySelectorAll(".collapse")].some((body) => body.getAnimations().some((a) => a.playState === "running"));
      }),
    )
    .toBe(true);
}

/** Which way a head's down chevron is turned, in degrees: 0 points down, -90 right, 90 left. */
const chevronTurn = (head: Locator) =>
  head.locator(".fold-chevron").evaluate((chevron) => {
    const t = getComputedStyle(chevron).transform;
    const m = new DOMMatrixReadOnly(t === "none" ? undefined : t);
    return Math.round((Math.atan2(m.b, m.a) * 180) / Math.PI);
  });

/**
 * Press without a pointer so the test can sample the fold before waiting for an actionable box.
 */
async function press(head: Locator): Promise<void> {
  await head.evaluate((el) => {
    if (el instanceof HTMLButtonElement) el.click();
  });
}

test("the inbox names each row's harness, settles and snoozes into folds, and selects in bulk", async ({ page }) => {
  test.setTimeout(60_000);
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "a fake session for the inbox");
  await newChat(page, "Fake B");
  await sendAndWait(page, "a fake b session for the inbox");
  await unified(page);
  const list = inbox(page);
  await expect(list).toContainText("a fake session for the inbox");
  await expect(list).toContainText("a fake b session for the inbox");
  // The harness is the row's leading logo, named, never a colour alone; no harness menu or filter remains.
  await expect(list.locator(".session", { hasText: "a fake b session for the inbox" }).getByRole("img", { name: "Fake B", exact: true })).toBeVisible();
  await expect(sidebar(page).getByRole("button", { name: /^Harness/ })).toHaveCount(0);

  await rowAction(page, "a fake session for the inbox", "Pin");
  await expect(list.locator(".session").first()).toContainText("a fake session for the inbox");
  await expect(list.locator(".session").first().getByRole("img", { name: "Pinned" })).toBeVisible();
  await rowAction(page, "a fake session for the inbox", "Unpin");

  // A mark lands once the server has it, and then moves its row to another section, which shuts a menu opened on it before
  // that: each step waits for the last one's move.
  await expect(list.getByRole("img", { name: "Pinned" })).toHaveCount(0);
  await quiet(page);
  await rowAction(page, "a fake session for the inbox", "Settle");
  await expect(list.locator(".session-item", { hasText: "a fake session for the inbox" })).toHaveCount(0);
  await quiet(page);
  await rowAction(page, "a fake b session for the inbox", "Snooze");
  await page.getByRole("menuitem", { name: "For an hour", exact: true }).click();
  const settled = sidebar(page).getByTestId("inbox-done");
  const snoozed = sidebar(page).getByTestId("inbox-snoozed");
  await expect(settled.getByRole("button", { name: /^Done, \d+ session/ })).toBeVisible();
  await expect(settled).not.toContainText("a fake session for the inbox");
  await settled.getByRole("button", { name: /^Done, / }).click();
  await expect(settled).toContainText("a fake session for the inbox");
  await quiet(page);
  await snoozed.getByRole("button", { name: /^Snoozed, / }).click();
  await expect(snoozed.locator(".session-item", { hasText: "a fake b session for the inbox" }).locator(".session-wake")).toHaveCount(1);
  // Every way out has its way back.
  await rowAction(page, "a fake session for the inbox", "Unsettle");
  await expect(list.locator(".session-item", { hasText: "a fake session for the inbox" })).toHaveCount(1);
  await rowAction(page, "a fake b session for the inbox", "Wake now");

  await listOption(page, "Select sessions");
  const rows = list.locator(".session-item > .session").filter({ hasText: "for the inbox" });
  await expect(rows).toHaveCount(2);
  await rows.first().click();
  await rows.last().click({ modifiers: ["Shift"] });
  await expect(sidebar(page).getByRole("group", { name: "Selected sessions" })).toContainText("2 selected");
  await sidebar(page).getByRole("button", { name: "Settle", exact: true }).click();
  await expect(sidebar(page).getByRole("group", { name: "Selected sessions" })).toHaveCount(0);
  // Both rows move into Done, which was left open above.
  await expect(settled.locator(".session-item", { hasText: "for the inbox" })).toHaveCount(2);
});

test("a chat joins the inbox once a message is sent, and the inbox groups by project or goes back to classic", async ({ page }) => {
  await signInAndOpen(page);
  await unified(page);
  // A new chat with nothing sent is not a session to come back to.
  await newChat(page);
  await expect(inbox(page)).not.toContainText("joins once sent");
  await sendAndWait(page, "joins once sent");
  await expect(inbox(page)).toContainText("joins once sent");
  await expect(sidebar(page).getByRole("button", { name: "Team", exact: true })).toHaveCount(0);

  await listOption(page, "Group by project");
  await expect(sidebar(page).getByRole("heading", { name: /^alpha, \d+ session/ })).toBeVisible();
  await expect(sidebar(page).locator(".inbox-project").filter({ hasText: "joins once sent" })).toHaveCount(1);
  await listOption(page, "Group by project");
  await expect(sidebar(page).locator(".inbox-project")).toHaveCount(0);

  await listOption(page, "Classic sidebar");
  await expect(page.getByRole("button", { name: /^Harness: / })).toBeVisible();
});

test("a group click shows existing rows immediately, with at most three 20ms trailing steps", async ({ page }) => {
  await signInAndOpen(page);
  await unified(page);
  await newChat(page);
  await sendAndWait(page, "arrives in its group");
  await listOption(page, "Group by project");
  const head = sidebar(page).getByRole("heading", { name: /^alpha, \d+ session/ });
  await expect(head).toBeVisible();
  const group = sidebar(page).locator(".inbox-project").filter({ hasText: "arrives in its group" });
  const delay = await group.evaluate((el) => Number.parseFloat(getComputedStyle(el).animationDelay));
  expect(delay).toBeLessThanOrEqual(60);
  expect([0, 20, 40, 60]).toContain(Math.round(delay));
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(group).toHaveCSS("animation-duration", "0s");
  await expect(group.locator(".session-title", { hasText: "arrives in its group" })).toBeEnabled();
});

test("an inbox row sits under what it needs, and goes back to the rest when that ends", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "halfdone a call for the sections");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await unified(page);
  const working = sidebar(page).getByTestId("inbox-working");
  await expect(working.getByRole("button", { name: /^Working, \d+ session/ })).toBeVisible();
  await expect(working.locator(".session-title", { hasText: "a call for the sections" })).toHaveCount(1);
  // Stopped, the row is not working any more: it leaves the section rather than sitting under a heading that no
  // longer holds it. (A row only moves while nothing in the sidebar holds it, so leave the pointer out of it.)
  await page.getByRole("button", { name: "Stop the agent", exact: true }).click();
  await expect(working.locator(".session-title", { hasText: "a call for the sections" })).toHaveCount(0);

  // A question puts its own row under Needs you, above the rest, and its head folds the list away and back.
  await newChat(page);
  await send(page, "ask about the sections");
  await expect(page.getByTestId("approval-card")).toBeVisible();
  const needs = sidebar(page).getByTestId("inbox-needs");
  const needsHead = needs.getByRole("button", { name: /^Needs you, \d+ session/ });
  await expect(needs.locator(".session-title", { hasText: "ask about the sections" })).toHaveCount(1);
  await needsHead.click();
  await expect(needsHead).toHaveAttribute("aria-expanded", "false");
  await expect(needs.locator(".session-title", { hasText: "ask about the sections" })).toBeHidden();
  // The chevron says which it is: right at the name's end while shut, down at the rows while open.
  await expect.poll(() => chevronTurn(needsHead)).toBe(-90);
  await needsHead.click();
  await expect(needsHead).toHaveAttribute("aria-expanded", "true");
  await expect.poll(() => chevronTurn(needsHead)).toBe(0);
  await expect(needs.locator(".session-title", { hasText: "ask about the sections" })).toBeVisible();

  // With a head above it, the rest is told apart by name: the stopped row sits under Idle rather than looking
  // like part of the section above it.
  const idle = sidebar(page).getByTestId("inbox-idle");
  await expect(idle.getByRole("button", { name: /^Idle, \d+ session/ })).toBeVisible();
  await expect(idle.locator(".session-title", { hasText: "a call for the sections" })).toHaveCount(1);
});

test("every category folds and comes back with its rows drawn, and no wash outlives its row", async ({ page }) => {
  test.setTimeout(60_000);
  await signInAndOpen(page);
  // One row in each category: what is kept, what asks, what runs, what is settled and what rests.
  await newChat(page);
  await sendAndWait(page, "pinned by the fold check");
  await newChat(page);
  await sendAndWait(page, "settled by the fold check");
  await newChat(page);
  await sendAndWait(page, "idle by the fold check");
  await newChat(page);
  await send(page, "halfdone running by the fold check");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await newChat(page);
  await send(page, "ask by the fold check");
  await expect(page.getByTestId("approval-card")).toBeVisible();
  await unified(page);
  await rowAction(page, "pinned by the fold check", "Pin");
  await rowAction(page, "settled by the fold check", "Settle");

  const heads: Array<[string, string]> = [
    ["inbox-pinned", "Pinned"],
    ["inbox-needs", "Needs you"],
    ["inbox-working", "Working"],
    ["inbox-done", "Done"],
    ["inbox-idle", "Idle"],
  ];
  for (const [id, name] of heads) {
    const section = sidebar(page).getByTestId(id);
    const head = section.getByRole("button", { name: new RegExp(`^${name}, \\d+ session`) });
    await expect(head, `${name} has a head`).toBeVisible();
    await quiet(page);
    if ((await head.getAttribute("aria-expanded")) === "false") await press(head);
    await expect(section.locator(".session-item").first()).toBeVisible();
    // Folded, the rows are gone; folded back, they are laid out again — with the frames held, so a body that
    // waited for one to grow would still be shut under a head that says open.
    await quiet(page);
    await press(head);
    await expect(head).toHaveAttribute("aria-expanded", "false");
    await page.evaluate(() => {
      window.__awuiFrames = window.requestAnimationFrame.bind(window);
      window.requestAnimationFrame = () => 0;
    });
    await press(head);
    await expect(head).toHaveAttribute("aria-expanded", "true");
    await page.waitForTimeout(150);
    // Drawn, not merely laid out: a body that stayed shut clips its rows away, and their own boxes still measure.
    // While it opens the body ends at the list's own floor (`within`), so what a row hangs below that is nobody's to see.
    const drawn = await section.locator(".session-item").evaluateAll((rows) =>
      rows.map((row) => {
        const box = row.getBoundingClientRect();
        const clip = row.closest(".collapse-inner")?.getBoundingClientRect();
        const floor = row.closest(".session-list")!.getBoundingClientRect().bottom;
        return { height: box.height, clipped: !clip || box.height < 1 || box.top < clip.top - 1 || Math.min(box.bottom, floor) > clip.bottom + 1 };
      }),
    );
    expect(drawn.length, `${name} still holds its rows`).toBeGreaterThan(0);
    expect(drawn.filter((row) => row.clipped), `${name} draws every row`).toEqual([]);
    await page.evaluate(() => {
      if (window.__awuiFrames) window.requestAnimationFrame = window.__awuiFrames;
    });
  }

  // A wash marks the open row and nothing else: none is left painting where its row is not, and no second
  // wash claims a row that belongs to a section's own list.
  const stray = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>(".unified-session-list .session-active-bg")]
      .filter((wash) => !wash.hidden)
      .flatMap((wash) => {
        const row = wash.parentElement?.querySelector('.session[aria-current="true"]');
        const box = wash.getBoundingClientRect();
        const rowBox = row?.getBoundingClientRect();
        const own = row?.closest(".session-item")?.parentElement === wash.parentElement;
        const onRow = rowBox !== undefined && Math.abs(rowBox.top - box.top) <= 1 && Math.abs(rowBox.height - box.height) <= 1;
        return own && onRow ? [] : [`${wash.parentElement?.className}: own=${own} onRow=${onRow}`];
      }),
  );
  expect(stray).toEqual([]);
});

test("the highlight travels between categories with the session it marks", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "write release notes");
  await newChat(page);
  await sendAndWait(page, "clean the cache");
  await newChat(page, "Fake B");
  await sendAndWait(page, "review contributor guide");
  await unified(page);
  await rowAction(page, "write release notes", "Pin");
  // Idle and Pinned are different lists with different washes. Nothing is marked yet, so the first click only draws.
  await page.locator(".session-title", { hasText: "clean the cache" }).first().click();
  await expect(page.locator(".session-active-bg:visible")).toHaveCount(1);
  await watchWashes(page);
  await page.locator(".session-title", { hasText: "write release notes" }).first().click();
  await page.waitForTimeout(1600);
  const samples = await washSamples(page);
  // The highlight left the idle list instead of staying behind as a ghost rectangle, and the travelling frames
  // show a wash being carried somewhere, not two static boxes with no travel between them. The sampled positions
  // of the idle wash are that travel; a wash that is hidden is not counted (it may be anywhere once folded away).
  const moving = samples.filter((s) => s.some((w) => w.moved === "true"));
  expect(moving.length, "the highlight glides for a while").toBeGreaterThan(0);
  const bad = samples.filter((s) => s.filter((w) => !w.hidden).length > 1);
  expect(bad, "only one highlight during the handoff").toEqual([]);
  await expect(page.locator(".unified-session-list .session-active-bg:visible")).toHaveCount(1);
  await expect(page.locator(".pinned-group .session-active-bg")).toBeVisible();

  // The idle wash moved between frames: a flight, not a stale rectangle.
  const idleTop = (frame: typeof samples[number]) => frame.find((w) => w.parent.includes("inbox-idle") && !w.hidden)?.top;
  const positions = new Set<number>();
  for (const frame of samples) {
    const top = idleTop(frame);
    if (top !== undefined) positions.add(top);
  }
  expect(positions.size, "the idle highlight actually travelled").toBeGreaterThan(1);

  // A wash is somewhere sensible at the end: on an idle or pinned row, never left behind.
  const hasIdleWash = samples.some((s) => s.some((w) => w.parent.includes("inbox-idle") && !w.hidden && w.onRow));
  const hasPinnedWash = samples.some((s) => s.some((w) => w.parent.includes("pinned-group") && !w.hidden && w.onRow));
  expect(hasIdleWash || hasPinnedWash, "at least one wash is on its row").toBe(true);
});

test("the highlight lies on its row once the open session starts working", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "sort the tools");
  await unified(page);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(sidebar(page).locator(".session-active-bg:visible")).toHaveCount(1);
  // The row is drawn anew under Working, where it drops its last pixels into place while the highlight is placed.
  await send(page, "halfdone sort them again");
  const working = sidebar(page).getByTestId("inbox-working");
  const wash = working.locator(".session-active-bg:visible");
  await expect(wash).toHaveCount(1);
  await expect.poll(() => working.evaluate((el) => el.getAnimations({ subtree: true }).filter((a) => a.effect?.getTiming().iterations !== Infinity).length)).toBe(0);
  const row = working.locator('.session[aria-current="true"]');
  const [face, box] = [await wash.boundingBox(), await row.boundingBox()];
  expect(Math.abs(face!.y - box!.y), "the highlight and its row start on one line").toBeLessThan(0.6);
  expect(Math.abs(face!.height - box!.height)).toBeLessThan(0.6);
  await page.getByRole("button", { name: "Stop the agent", exact: true }).click();
});

test("Search sessions opens Browse from the panel and the collapsed rail", async ({ page }) => {
  await page.setViewportSize({ width: 1360, height: 860 });
  await signInAndOpen(page);
  await newChat(page);
  await page.getByRole("textbox", { name: "Message" }).fill("ask");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByTestId("approval-card")).toBeVisible();
  await newChat(page, "Fake B");
  await unified(page);
  await sidebar(page).getByRole("button", { name: "Search sessions", exact: true }).click();
  const browse = page.getByRole("dialog", { name: "Browse sessions" });
  await expect(browse).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(browse).toHaveCount(0);
  await page.getByRole("button", { name: "Collapse sidebar", exact: true }).click();
  // The folded rail leads with its expand button: no harness mark and no second sidebar icon.
  await expect(page.getByRole("img", { name: "Unified sessions" })).toHaveCount(0);
  await page.getByRole("complementary", { name: "Sidebar (collapsed)" }).getByRole("button", { name: "Search sessions", exact: true }).click();
  await expect(browse).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: /\d+ waiting on you/ }).click();
  await page.getByRole("menuitem", { name: /^ask/ }).first().click();
  await expect(page.getByTestId("approval-card")).toBeVisible();
});

test.describe("the unified inbox on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  test("the drawer opens a session, and Escape hands the focus back to the menu button", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "phone inbox native evidence");
    await page.getByRole("button", { name: "Open menu", exact: true }).click();
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await page.getByRole("dialog", { name: "Settings" }).getByRole("tab", { name: "This device", exact: true }).click();
    await page.getByRole("switch", { name: "Unified sessions" }).check();
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Open menu", exact: true }).click();
    const panel = sidebar(page);
    await expect(panel).toBeVisible();
    await expect(panel.getByRole("button", { name: "New chat", exact: true })).toBeVisible();
    await panel.locator(".session-title", { hasText: "phone inbox native evidence" }).click();
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("phone inbox native evidence");
    await page.getByRole("button", { name: "Open menu", exact: true }).click();
    await expect(page.getByRole("button", { name: "Close menu", exact: true })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: "Sessions" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Open menu", exact: true })).toBeFocused();
  });
});
test("a row that changes section in a long inbox moves only the rows on screen", async ({ page }) => {
  // Every glide costs a style pass as it starts and as it ends: three hundred of them, most below the fold, froze the page.
  let pinned = false;
  await page.route(/\/api\/sessions(\?|$)/, async (route) => {
    const response = await route.fetch();
    const overview = (await response.json()) as { sessions: Array<Record<string, unknown>> };
    const real = overview.sessions.find((s) => s.title === "the long inbox");
    const copies = real ? Array.from({ length: 120 }, (_, i) => ({ ...real, id: `copy-${i}`, title: `copy ${i}`, liveChatId: undefined, inbox: true, pinned: pinned && i === 119 })) : [];
    await route.fulfill({ response, json: { ...overview, sessions: [...overview.sessions, ...copies] } });
  });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "the long inbox");
  await unified(page);
  await expect(inbox(page).locator(".session", { hasText: "copy 118" })).toHaveCount(1);
  await quiet(page);
  await page.evaluate(() => {
    const w = window as unknown as { __glides: number };
    w.__glides = 0;
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (frames, options) {
      if (typeof options === "object" && options.id === "morph:inbox-row") w.__glides += 1;
      return animate.call(this, frames, options);
    };
  });
  pinned = true;
  await sendAndWait(page, "again");
  await expect(inbox(page).getByRole("img", { name: "Pinned" }).first()).toBeVisible();
  const glides = await page.evaluate(() => (window as unknown as { __glides: number }).__glides);
  expect(glides).toBeGreaterThan(0);
  expect(glides).toBeLessThan(60);
});

test("a section taller than the list opens and shuts inside what the list shows", async ({ page }) => {
  // Over its whole height the spring crossed the window in two frames and bounced out of sight.
  await page.route(/\/api\/sessions(\?|$)/, async (route) => {
    const response = await route.fetch();
    const overview = (await response.json()) as { sessions: Array<Record<string, unknown>> };
    const real = overview.sessions.find((s) => s.title === "the tall section");
    const copies = real ? Array.from({ length: 41 }, (_, i) => ({ ...real, id: `tall-${i}`, title: `tall ${i}`, liveChatId: undefined, inbox: true, settled: i === 40 })) : [];
    await route.fulfill({ response, json: { ...overview, sessions: [...overview.sessions, ...copies] } });
  });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "the tall section");
  await unified(page);
  await expect(inbox(page).locator(".session", { hasText: "tall 39" })).toHaveCount(1);
  await quiet(page);
  const head = page.getByTestId("inbox-idle").getByRole("button", { name: /^Idle, / });
  // The press, then its own animation held at a share of its clock: how far down the edge stands, and what the list shows.
  const edgeAt = (share: number) => head.evaluate(async (button, at) => {
    (button as HTMLElement).click();
    await new Promise((done) => requestAnimationFrame(done));
    const body = button.closest("[data-testid='inbox-idle']")!.querySelector(".collapse")!;
    const height = body.getAnimations().find((a) => (a.effect as KeyframeEffect).getKeyframes().some((frame) => "height" in frame))!;
    height.pause();
    height.currentTime = Number(height.effect!.getTiming().duration) * at;
    const box = body.getBoundingClientRect();
    const seen = { edge: box.height, view: body.closest(".session-list")!.getBoundingClientRect().bottom - box.top };
    height.play();
    return seen;
  }, share);
  const shut = await edgeAt(0.1);
  expect(shut.edge).toBeGreaterThan(0);
  expect(shut.edge).toBeLessThan(shut.view);
  await expect(inbox(page).locator(".session", { hasText: "tall 39" })).toHaveCount(0);
  const open = await edgeAt(0.15);
  expect(open.edge).toBeGreaterThan(0);
  expect(open.edge).toBeLessThan(open.view);
  await expect(inbox(page).locator(".session", { hasText: "tall 39" })).toHaveCount(1);
});
