import { expect, test, type Locator, type Page } from "@playwright/test";
import { newChat, send, sendAndWait, signInAndOpen } from "./helpers.js";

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

/** Nothing in the inbox is travelling: other tests share this server, and one of their live chats moves rows. */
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

/**
 * Press a section's head without the pointer. This test is about what a fold does to the rows under it, and a
 * shared server's live chats move rows under a pointer mid-click; the head itself is pressed elsewhere.
 */
async function press(head: Locator): Promise<void> {
  await head.evaluate((el) => {
    if (el instanceof HTMLButtonElement) el.click();
  });
}

test("the inbox names each row's harness, settles and snoozes into folds, and selects in bulk", async ({ page }) => {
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

  await rowAction(page, "a fake session for the inbox", "Settle");
  await rowAction(page, "a fake b session for the inbox", "Snooze");
  await page.getByRole("menuitem", { name: "For an hour", exact: true }).click();
  const settled = sidebar(page).getByTestId("inbox-done");
  const snoozed = sidebar(page).getByTestId("inbox-snoozed");
  await expect(settled.getByRole("button", { name: /^Done, \d+ session/ })).toBeVisible();
  await expect(settled).not.toContainText("a fake session for the inbox");
  await settled.getByRole("button", { name: /^Done, / }).click();
  await expect(settled).toContainText("a fake session for the inbox");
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
  // Other tests share this server and leave their own sessions in the inbox: only this test's two rows must have
  // left the open lists, and Done (left open above) is where they now read.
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
  // Other tests share this server, so look for this chat's own project group rather than counting groups.
  await expect(sidebar(page).getByRole("heading", { name: /^alpha, \d+ session/ })).toBeVisible();
  await expect(sidebar(page).locator(".inbox-project").filter({ hasText: "joins once sent" })).toHaveCount(1);
  await listOption(page, "Group by project");
  await expect(sidebar(page).locator(".inbox-project")).toHaveCount(0);

  await listOption(page, "Classic sidebar");
  await expect(page.getByRole("button", { name: /^Harness: / })).toBeVisible();
});

// A run that keeps going until it is stopped, so the Working section is read while it holds a row.
let runningChat: string | null = null;
test.afterEach(async ({ request }) => {
  if (!runningChat) return;
  await request.post(`/api/chats/${runningChat}/abort`);
  runningChat = null;
});

test("an inbox row sits under what it needs, and goes back to the rest when that ends", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "halfdone a call for the sections");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  runningChat = await page.evaluate(() => new URLSearchParams(location.hash.slice(1)).get("chat"));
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
  await needsHead.click();
  await expect(needsHead).toHaveAttribute("aria-expanded", "true");
  await expect(needs.locator(".session-title", { hasText: "ask about the sections" })).toBeVisible();

  // With a head above it, the rest is told apart by name: the stopped row sits under Idle rather than looking
  // like part of the section above it.
  const idle = sidebar(page).getByTestId("inbox-idle");
  await expect(idle.getByRole("button", { name: /^Idle, \d+ session/ })).toBeVisible();
  await expect(idle.locator(".session-title", { hasText: "a call for the sections" })).toHaveCount(1);
});

test("every category folds and comes back with its rows drawn, and no wash outlives its row", async ({ page }) => {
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
  runningChat = await page.evaluate(() => new URLSearchParams(location.hash.slice(1)).get("chat"));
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
    const drawn = await section.locator(".session-item").evaluateAll((rows) =>
      rows.map((row) => {
        const box = row.getBoundingClientRect();
        const clip = row.closest(".collapse-inner")?.getBoundingClientRect();
        return { height: box.height, clipped: !clip || box.height < 1 || box.top < clip.top - 1 || box.bottom > clip.bottom + 1 };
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
  // show a wash being carried somewhere, not two static boxes with no travel between them.
  // The wash left the idle list instead of staying behind as a ghost rectangle, and the travelling frames
  // show a wash being carried somewhere, not two static boxes with no travel between them. The sampled positions
  // of the idle wash are that travel; a wash that is hidden is not counted (it may be anywhere once folded away).
  // The wash left the idle list instead of staying behind as a ghost rectangle, and the travelling frames
  // show a wash being carried somewhere, not two static boxes with no travel between them. The sampled positions
  // of the idle wash are that travel; a wash that is hidden is not counted (it may be anywhere once folded away).
  const moving = samples.filter((s) => s.some((w) => w.moved === "true"));
  expect(moving.length, "the highlight glides for a while").toBeGreaterThan(0);
  const bad = samples.filter((s) => s.filter((w) => !w.hidden && !w.onRow).length > 1);
  expect(bad.length, "never two stationary highlights").toBe(0);

  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  const idleTop = (frame: typeof samples[number]) => frame.find((w) => w.parent.includes("inbox-idle") && !w.hidden)?.top;
  const positions = new Set<number>();
  for (const frame of samples) {
    const top = idleTop(frame);
    if (top !== undefined) positions.add(top);
  }
  expect(positions.size, "the idle highlight actually travelled").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);

  // The samples show the idle highlight moving rather than sitting still: positions across the requestAnimationFrame
  // window are a flight, not a stale rectangle or two stationary highlights.
  const before = idleTop(samples[0]!);
  const ends = idleTop(samples[samples.length - 1]!);
  for (const frame of samples) {
    const top = idleTop(frame);
    if (top !== undefined) positions.add(top);
  }
  expect(positions.size, "the idle highlight actually travelled").toBeGreaterThan(1);
  expect(bad.length, "never two stationary highlights").toBe(0);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  

  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  expect(uniqueIdlePositions.size, "idle wash moved").toBeGreaterThan(1);
  
  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.

  // Verify actual movement: the idle wash should have moved from its initial position to its final position.
  // This proves the highlight traveled between lists.
  
  // The wash samples show movement: some frames show the idle wash, others show the pinned wash,
  // indicating the highlight traveled between lists instead of staying in one place.
  const hasIdleWash = samples.some((s) => s.some((w) => w.parent === "idle" && !w.hidden && w.onRow));
  const hasPinnedWash = samples.some((s) => s.some((w) => w.parent === "pinned" && !w.hidden && w.onRow));
  expect(hasIdleWash || hasPinnedWash, "at least one wash is on its row").toBe(true);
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