// The notice stack (background chats that finish stack as cards, fan out on hover,
// open their chat, and are dismissed by button or by a swipe on a phone) and the
// phone session row's swipe actions.
import { expect, test, type Page } from "@playwright/test";
import { alwaysShowTabs, newChat, openContext, send, sendAndWait, showSidebar, signInAndOpen } from "./helpers.js";

// The strip from the first chat on: these tests read or press its tabs.
test.beforeEach(({ page }) => alwaysShowTabs(page));

const cards = (page: Page) => page.getByTestId("notice");
const tab = (page: Page, title: string) => page.getByRole("tablist", { name: "Open tabs" }).getByRole("tab", { name: new RegExp(title) });

/** The notice keeps only a restrained lift, not the large floating surface shadow. */
async function expectNoticeShadow(page: Page): Promise<void> {
  const card = cards(page).first();
  await expect(card).toHaveCSS("box-shadow", "rgba(0, 0, 0, 0.2) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 4px 10px 0px");
}

/** The edge is measured by the component; compare it with the exact computed custom property. */
async function expectNoticeEdge(page: Page, edgeProperty: "--toast-right" | "--toast-top" | "--toast-bottom"): Promise<void> {
  await expect.poll(() => page.getByTestId("toast-stack").evaluate((el, edgeProperty) => {
    const style = getComputedStyle(el);
    const inset = style[edgeProperty === "--toast-right" ? "right" : edgeProperty === "--toast-top" ? "top" : "bottom"];
    const measured = style.getPropertyValue(edgeProperty).trim();
    return /^\d+(?:\.\d+)?px$/.test(measured) && parseFloat(measured) === parseFloat(inset) ? measured : inset;
  }, edgeProperty)).toBe(await page.getByTestId("toast-stack").evaluate((el, property) => getComputedStyle(el)[property === "--toast-right" ? "right" : property === "--toast-top" ? "top" : "bottom"], edgeProperty));
}
/** Two chats left running in the background, and a third shown, so both finish "while away". */
async function twoFinishInTheBackground(page: Page, tag: string): Promise<void> {
  await signInAndOpen(page);
  // A send from the start screen returns before its chat is shown, and showing it closes the drawer: wait for
  // the prompt, or the next New chat's drawer can open first and be shut under it.
  for (const which of ["one", "two"]) {
    await newChat(page);
    await send(page, `slow ${tag} ${which}`);
    await expect(page.getByTestId("user-prompt").last()).toHaveText(`slow ${tag} ${which}`);
  }
  await newChat(page);
  await sendAndWait(page, `meanwhile ${tag}`);
}

test("a notice hangs below the head of the chat beside, so its buttons stay in reach", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "beside the notice");
  await newChat(page);
  await send(page, "slow under the notice");
  await expect(page.getByTestId("user-prompt").last()).toHaveText("slow under the notice");
  await newChat(page);
  await sendAndWait(page, "main of the notice");
  await page.getByRole("button", { name: "Open a chat beside", exact: true }).click();
  const side = page.getByRole("region", { name: "Chat beside" });
  await side.getByRole("button", { name: /beside the notice/ }).first().click();
  await expect(side.getByTestId("answer").last()).toBeVisible();
  const notice = cards(page).filter({ hasText: "slow under the notice" });
  await expect(notice).toBeVisible({ timeout: 25_000 });
  const close = side.getByRole("button", { name: "Close the chat beside", exact: true });
  await expect.poll(async () => {
    const [card, button] = [await notice.boundingBox(), await close.boundingBox()];
    return card && button ? card.y - (button.y + button.height) : -1;
  }).toBeGreaterThan(0);
  await close.click({ timeout: 2000 });
  await expect(side).toHaveCount(0);
});

test("two background chats finishing stack as cards that fan out on hover and open their chat", async ({ page }) => {
  await twoFinishInTheBackground(page, "stacked");
  await expect(cards(page)).toHaveCount(2, { timeout: 25_000 });
  await expect(cards(page).filter({ hasText: "stacked one" })).toContainText("finished");
  await expect(cards(page).filter({ hasText: "stacked two" })).toContainText("finished");

  const stack = page.getByTestId("toast-stack");
  // The stack hangs off the right edge, below the header: it used to be centred over the header's row.
  await expectNoticeShadow(page);
  await expectNoticeEdge(page, "--toast-right");
  await expectNoticeEdge(page, "--toast-top");
  const stackBox = await stack.boundingBox();
  const header = await page.locator(".chat-header").boundingBox();
  expect(stackBox!.y).toBeGreaterThanOrEqual(header!.y + header!.height);
  expect(stackBox!.x + stackBox!.width).toBeLessThanOrEqual((await page.evaluate(() => window.innerWidth)) + 1);
  // One live region for the whole stack: the cards are its contents, so a status role inside each card
  // would announce every notice twice.
  await expect(stack).toHaveAttribute("role", "status");
  await expect(page.locator(".toast[role=status]")).toHaveCount(0);
  const gap = async () => {
    const [a, b] = await Promise.all([cards(page).nth(0).boundingBox(), cards(page).nth(1).boundingBox()]);
    return Math.abs((b?.y ?? 0) - (a?.y ?? 0));
  };
  // Stacked: the second card peeks a few pixels from behind the first.
  await expect(stack).toHaveAttribute("data-open", "false");
  await expect.poll(gap).toBeLessThan(20);
  await cards(page).first().hover();
  await expect(stack).toHaveAttribute("data-open", "true");
  await expect.poll(gap).toBeGreaterThan(40);

  // A card is a link to its chat; opening it takes it away. Other notices (an ask
  // from an earlier spec, say) may still be stacked; this one is gone.
  await cards(page).filter({ hasText: "stacked one" }).getByRole("link").click();
  await expect(tab(page, "stacked one")).toHaveAttribute("aria-selected", "true");
  await expect(cards(page).filter({ hasText: "stacked one" })).toHaveCount(0);

  // The dismiss button sends the other away.
  const other = cards(page).filter({ hasText: "stacked two" });
  await other.getByRole("button", { name: "Dismiss" }).click();
  await expect(other).toHaveCount(0);
});

test("a notice wears the dock's face — a hairline, the shared radius, and no frost", async ({ page }) => {
  await twoFinishInTheBackground(page, "surfaced");
  const card = cards(page).filter({ hasText: "surfaced one" }).first();
  await expect(card).toBeVisible({ timeout: 25_000 });
  const face = await card.evaluate((el) => {
    const style = getComputedStyle(el);
    // A colour-mix computes to color(srgb ...), so both sides are painted through a canvas before compare.
    const paint = (colour: string) => {
      const ctx = document.createElement("canvas").getContext("2d") as CanvasRenderingContext2D;
      ctx.fillStyle = colour;
      ctx.fillRect(0, 0, 1, 1);
      const data = ctx.getImageData(0, 0, 1, 1).data;
      return { rgb: `rgb(${data[0] ?? 0}, ${data[1] ?? 0}, ${data[2] ?? 0})`, alpha: (data[3] ?? 255) / 255 };
    };
    // A token's computed value, read off a throwaway element that inherits it.
    const probe = (property: string, value: string) => {
      const span = document.createElement("span");
      span.style.setProperty(property, value);
      document.body.append(span);
      const computed = getComputedStyle(span).getPropertyValue(property);
      span.remove();
      return computed;
    };
    return {
      radius: style.borderTopLeftRadius,
      border: style.borderTopWidth,
      borderInk: paint(style.borderTopColor).rgb,
      backdrop: style.backdropFilter || style.getPropertyValue("-webkit-backdrop-filter"),
      animation: style.animationName,
      // The face is the dock's own, nearly opaque, so what streams below never reads through it.
      face: paint(style.backgroundColor),
      dock: paint(probe("background-color", "var(--dock-face)")).rgb,
      hairline: paint(probe("color", "var(--hairline)")).rgb,
      shared: probe("border-radius", "var(--r-lg)"),
    };
  });
  expect(face.animation, "a notice arrives on the open spring rather than the short enter curve").toBe("toast-in");
  expect(face.radius).toBe(face.shared);
  expect(face.border).toBe("1px");
  expect(face.borderInk).toBe(face.hairline);
  expect(face.backdrop, "never a frost over a moving transcript").toBe("none");
  expect(face.face.alpha, "a nearly opaque face").toBeCloseTo(0.92, 1);
  expect(face.face.rgb, "the dock's own face").toBe(face.dock);
});

test("a notice keeps its lane left of the context panel", async ({ page }) => {
  await twoFinishInTheBackground(page, "rail lane");
  await openContext(page);
  await expect(cards(page).first()).toBeVisible();
  // The saved column owns a reserved right lane: the stack stays wholly outside its heading and control.
  const panel = page.locator(".context-panel.is-expanded");
  // The panel's own control, not only its box: the same box stands in while the panel's code loads, then is replaced.
  await expect(panel.getByRole("button", { name: "Close chat context" })).toBeVisible();
  const rail = await panel.boundingBox();
  await expectNoticeEdge(page, "--toast-right");
  const stack = await page.getByTestId("toast-stack").boundingBox();
  expect(stack!.x + stack!.width).toBeLessThanOrEqual(rail!.x + 1);
  // And its own Close control is still there to take: nothing of the stack sits over it.
  const toggle = page.locator(".context-panel:visible .context-top button").first();
  await expect(toggle).toBeVisible();
  const button = (await toggle.boundingBox())!;
  expect(stack!.x + stack!.width).toBeLessThanOrEqual(button.x + 1);
});

test("a notice raised on the start screen keeps its lane left of the rail once a chat opens", async ({ page }) => {
  await signInAndOpen(page);
  const ws = (await (await page.request.post("/api/workspaces/open", { data: { path: `${process.env.AWUI_E2E_ROOT as string}/alpha` } })).json()) as { id: string };
  const start = async (text: string) => {
    const chat = (await (await page.request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
    if (text) await page.request.post(`/api/chats/${chat.chatId}/messages`, { data: { text, mode: "normal" } });
    return chat.chatId;
  };
  // An idle chat to open later: opening it raises and dismisses nothing, so the notices' count never changes
  // and only the page's structure does. The other chat is idle too, until the page is on the start screen.
  await start("late rail idle");
  const asker = await start("late rail quiet");
  // A fresh load lands on the start screen: no rail, and the stack will measure a page without one.
  await page.goto("/");
  await expect(page.locator(".context-panel")).toHaveCount(0);
  await showSidebar(page);
  await expect(page.locator(".session", { hasText: "late rail idle" }).first()).toBeVisible();
  // A chat that starts waiting on you while you are elsewhere raises its notice here.
  await page.request.post(`/api/chats/${asker}/messages`, { data: { text: "ask late rail", mode: "normal" } });
  await expect(cards(page).first()).toBeVisible({ timeout: 15_000 });
  await page.waitForTimeout(500);
  // A chat opens under it and the rail mounts: the stack must move over to make room, not cover it.
  await expectNoticeEdge(page, "--toast-right");
  await page.locator(".session", { hasText: "late rail idle" }).first().click();
  await openContext(page);
  await expect(page.locator(".context-panel.is-expanded")).toBeVisible();
  await expect.poll(async () => {
    const current = await page.getByTestId("toast-stack").boundingBox();
    const railNow = await page.locator(".context-panel.is-expanded").boundingBox();
    // The rail can be between two mounts as the chat opens: ask again rather than read a box that is not there.
    if (!railNow) return false;
    return current ? current.x + current.width <= railNow.x + 1 : true;
  }).toBe(true);
});

test("chats already waiting when the page loads raise no notice; only a new question does", async ({ page }) => {
  await signInAndOpen(page);
  const ws = (await (await page.request.post("/api/workspaces/open", { data: { path: `${process.env.AWUI_E2E_ROOT as string}/alpha` } })).json()) as { id: string };
  const chat = (await (await page.request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  await page.request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: "ask already waiting", mode: "normal" } });
  await page.goto("/");
  await showSidebar(page);
  await expect(page.locator(".session", { hasText: "ask already waiting" }).first()).toBeVisible();
  // The list has arrived and it has a chat asking: that is the page's baseline, not news.
  await page.waitForTimeout(1500);
  await expect(cards(page)).toHaveCount(0);
});

test("a notice about the chat you open goes with the arrival", async ({ page }) => {
  await twoFinishInTheBackground(page, "arrival");
  await expect(cards(page).filter({ hasText: "arrival one" })).toHaveCount(1, { timeout: 25_000 });
  // Opening it from its tab, not from the card: what the card said is now the chat itself.
  await tab(page, "arrival one").click();
  await expect(cards(page).filter({ hasText: "arrival one" })).toHaveCount(0);
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test("a notice docks clear of the composer and the last prompt", async ({ page }) => {
  await twoFinishInTheBackground(page, "phone-dock");
  const toast = cards(page).first();
  await expect(toast).toBeVisible();
  const a = await toast.boundingBox();
  const composer = await page.locator('[data-pane="main"] .composer').boundingBox();
  const prompt = await page.getByTestId("user-prompt").last().boundingBox();
  expect(a!.y + a!.height).toBeLessThan(composer!.y);
  expect(a!.y).toBeGreaterThan(prompt!.y + prompt!.height);
  const timing = await page.getByTestId("answer-timing").last().locator(".answer-timing-short").innerText();
  expect(timing).toMatch(/^(?:<1s|\d+(?:\.\d)?s|\d+m)/);
  await expect(page.getByTestId("answer-timing").last().locator(".answer-timing-full")).toBeHidden();
});

  test("a notice clears the approval card that took the composer's place, and the drawer covers it", async ({ page }) => {
    await signInAndOpen(page);
    // One chat runs long; the next one asks, so the approval card is the dock's top.
    await newChat(page);
    await send(page, "slow phone dock");
    await newChat(page);
    await send(page, "ask please, phone dock");
    await expect(page.getByTestId("approval-card")).toBeVisible({ timeout: 25_000 });
    // The long run's own card: this chat's "needs you" can flash up too, and goes as soon as its chat is shown.
    const notice = page.getByTestId("notice").filter({ hasText: "slow phone dock" }).first();
    await expect(notice).toBeVisible({ timeout: 30_000 });
    const card = (await notice.boundingBox())!;
    const approval = (await page.getByTestId("approval-card").boundingBox())!;
    // The dock grew when the request arrived; the notice followed it up instead of landing on it.
    await expectNoticeEdge(page, "--toast-bottom");
    expect(card.y + card.height).toBeLessThanOrEqual(approval.y - 12);
    // The drawer covers the same corner: a notice under it is unreadable, so the stack steps out.
    await page.getByRole("button", { name: "Open menu" }).click();
    await expect(page.getByTestId("toast-stack")).toBeHidden();
  });

test("a notice card swipes sideways away, and a short swipe springs back", async ({ page }) => {
    await twoFinishInTheBackground(page, "swiped");
    // Both notices first: the second one landing mid-gesture stacks in front of the first, under the finger.
    await expect(cards(page).filter({ hasText: "swiped one" })).toHaveCount(1, { timeout: 25_000 });
    await expect(cards(page).filter({ hasText: "swiped two" })).toHaveCount(1, { timeout: 25_000 });
    // The test's mouse rests where its last click left it, and a stack that lands under it fans out as for a hover
    // (a phone has no such pointer): move it off the page, and swipe the stack as a finger finds it, gathered.
    await page.mouse.move(0, 0);
    await expect(page.getByTestId("toast-stack")).toHaveAttribute("data-open", "false");
    const front = page.locator('.toast[data-slot="0"]');
    // The notices ride the dock's top, and the dock settles after this chat's own run (the composer folds back to its
    // idle height and glides there): a finger aimed at a card mid-glide lands beside it. Aim once it is at rest.
    let box = await front.boundingBox();
    await expect
      .poll(async () => {
        const before = box;
        box = await front.boundingBox();
        return before !== null && box !== null && Math.abs(before.y - box.y) < 0.5;
      }, { intervals: [250] })
      .toBe(true);
    if (!box) throw new Error("no card");
    const y = box.y + box.height / 2;
    const swiped = cards(page).filter({ hasText: /swiped (one|two)/ });
    const cdp = await page.context().newCDPSession(page);
    const drag = async (from: number, to: number) => {
      await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: from, y }] });
      await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: (from + to) / 2, y }] });
      await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: to, y }] });
      await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    };
    // Hold at the end so this is a distance-only release. Sample the actual painted card.
    await front.evaluate(el => Promise.all(el.getAnimations().map(run => run.finished)));
    const x = async () => (await front.boundingBox())!.x;
    const rest = await x();
    await page.clock.install();
    await page.clock.pauseAt(new Date(Date.now() + 500));
    const pointer = (type: string, dx: number) => front.dispatchEvent(type, { pointerType: "touch", clientX: 200 + dx, clientY: y });
    for (const kind of ["release", "cancel", "reversal"]) {
      const distance = kind === "cancel" ? -110 : -44;
      await pointer("pointerdown", 0);
      await pointer("pointermove", distance);
      await page.clock.runFor(100);
      await pointer(kind === "cancel" ? "pointercancel" : "pointerup", distance);
      expect(await x()).toBeCloseTo(rest + distance, 0);
      await page.clock.runFor(48);
      const midway = await x();
      expect(midway).toBeGreaterThan(rest + distance);
      expect(midway).toBeLessThan(rest);
      if (kind === "reversal") {
        await pointer("pointerdown", 0);
        expect(await x()).toBeCloseTo(midway, 0);
        await pointer("pointermove", 65);
        expect(await x()).toBeGreaterThan(rest);
        await pointer("pointercancel", 65);
      }
      await page.clock.runFor(500);
      // The page's clock is fake but its CSS is not: a spring run in one jump, with no frame drawn between, ends in the
      // card's own real-time transition home.
      await expect.poll(x).toBeCloseTo(rest, 0);
      await expect(swiped).toHaveCount(2);
    }
    await page.clock.resume();
    // Long: the front card goes, and the one behind it (and an earlier spec's ask) stays.
    await drag(box.x + 250, box.x + 100);
    await expect(swiped).toHaveCount(1);
  });

  /** A finger dragged left along a row, through the DevTools touch input. */
  async function dragRow(page: Page, title: string, fraction: number) {
    const row = page.locator(".sidebar").locator(".session", { hasText: title }).first();
    // A shared server's list is long: a row scrolled out of the drawer has a box the finger cannot reach.
    await row.scrollIntoViewIfNeeded();
    const box = await row.boundingBox();
    if (!box) throw new Error("no row");
    const y = box.y + box.height / 2;
    const from = box.x + box.width - 20;
    const to = from - box.width * fraction;
    const cdp = await page.context().newCDPSession(page);
    const touch = (type: "touchStart" | "touchMove" | "touchEnd", x?: number) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: x === undefined ? [] : [{ x, y }] });
    await touch("touchStart", from);
    for (let i = 1; i <= 6; i++) await touch("touchMove", from + ((to - from) * i) / 6);
    await touch("touchEnd");
  }

  /** Start a real touch drag on one session and hold it, so readiness can be measured before release. */
  async function holdRow(page: Page, title: string) {
    const row = page.locator(".sidebar").locator(".session", { hasText: title });
    const cdp = await page.context().newCDPSession(page);
    let y = 0;
    let from = 0;
    let width = 0;
    const touch = async (type: "touchStart" | "touchMove" | "touchEnd", fraction = 0) => {
      await cdp.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: from - width * fraction, y }] });
      // The readiness is driven by the pointer delta, not an animation clock.
      await page.evaluate(() => new Promise(requestAnimationFrame));
    };
    // Another chat settling can move the rows between measuring one and touching it: hold only a touch that took this row.
    await expect(async () => {
      await row.click({ trial: true }); // waits out the drawer's slide: measured mid-way, the touch would land beside the row
      const box = await row.boundingBox();
      if (!box) throw new Error("no row");
      y = box.y + box.height / 2;
      width = box.width;
      from = box.x + width - 20;
      await touch("touchStart");
      await touch("touchMove", 0.1);
      try {
        await expect(page.getByRole("group", { name: `Actions for ${title}` })).toBeVisible({ timeout: 1000 });
      } catch (error) {
        await touch("touchEnd");
        throw error;
      }
    }).toPass({ timeout: 15_000 });
    return touch;
  }

  async function prepareReadinessRow(page: Page, title: string) {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, title);
    await showSidebar(page);
    const row = page.locator(".sidebar").locator(".session", { hasText: title });
    await expect(row).toHaveCount(1);
    return { touch: await holdRow(page, title), actions: page.getByRole("group", { name: `Actions for ${title}` }) };
  }

  test("the first row action grows ready with the drag, without running before release", async ({ page }) => {
    const { actions: pending, touch } = await prepareReadinessRow(page, "readiness progressive");
    const pin = pending.getByRole("button", { name: "Pin", exact: true });
    await touch("touchMove", 0.2);
    const early = await pin.locator("svg").evaluate((el) => ({ opacity: Number(getComputedStyle(el).opacity), width: el.getBoundingClientRect().width }));
    await expect(pin).toBeVisible();
    await touch("touchMove", 0.35);
    const middle = await pin.locator("svg").evaluate((el) => ({ opacity: Number(getComputedStyle(el).opacity), width: el.getBoundingClientRect().width }));
    expect(middle.opacity).toBeGreaterThan(early.opacity);
    expect(middle.width).toBeGreaterThan(early.width);
    await touch("touchMove", 0.7);
    const ready = pending.getByRole("button", { name: "Pin", exact: true });
    await expect(ready).toHaveAttribute("data-ready", "true");
    await expect(ready).toHaveText("Pin");
    const threshold = await ready.locator("svg").evaluate((el) => ({ opacity: Number(getComputedStyle(el).opacity), width: el.getBoundingClientRect().width }));
    expect(threshold.opacity).toBe(1);
    expect(threshold.width).toBeCloseTo(16, 1);
    await expect(page.getByTestId("toast")).toHaveCount(0);
    // Reversing below the threshold takes readiness away; release then only opens the actions.
    await touch("touchMove", 0.35);
    await expect(pin).toBeVisible();
    await touch("touchEnd");
    await expect(pin).toBeVisible();
    await expect(page.getByTestId("toast")).toHaveCount(0);
  });

  for (const mode of ["reduced motion", "Simple appearance"]) {
    test(`row readiness with ${mode} is fully drawn and changes only at the threshold`, async ({ page }) => {
      if (mode === "reduced motion") await page.emulateMedia({ reducedMotion: "reduce" });
      else await page.addInitScript(() => { localStorage.setItem("awui.liquidEffects", "false"); });
      const title = `readiness ${mode}`;
      const { actions: pending, touch } = await prepareReadinessRow(page, title);
      await touch("touchMove", 0.35);
      const pin = pending.getByRole("button", { name: "Pin", exact: true });
      await expect(pin).toBeVisible();
      const before = await pin.locator("svg").evaluate((el) => ({ opacity: Number(getComputedStyle(el).opacity), width: el.getBoundingClientRect().width }));
      expect(before).toEqual({ opacity: 1, width: 16 });
      await expect(pin).not.toHaveAttribute("data-ready", "true");
      await touch("touchMove", 0.7);
      await expect(pin).toHaveAttribute("data-ready", "true");
      await touch("touchEnd");
      await expect(page.getByTestId("toast")).toContainText(`Pinned “${title}”`);
    });
  }

  test("a session row slides left for its actions, and a full swipe runs the first", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "swipe row one");
    await newChat(page);
    await sendAndWait(page, "swipe row two");
    await showSidebar(page);
    const sidebar = page.locator(".sidebar");

    // Part way: Pin, Archive and Snooze show.
    await dragRow(page, "swipe row one", 0.5);
    const actions = sidebar.getByRole("group", { name: "Actions for swipe row one" });
    await expect(actions.getByRole("button", { name: "Pin" })).toBeVisible();
    await expect(actions.getByRole("button", { name: "Snooze" })).toBeVisible();
    await actions.getByRole("button", { name: "Archive" }).click();
    await expect(page.getByTestId("toast")).toContainText("Archived “swipe row one”");
    await expect(sidebar.locator(".session", { hasText: "swipe row one" })).toHaveCount(0);

    // All the way: the first action, Pin, runs.
    await dragRow(page, "swipe row two", 0.9);
    await expect(page.getByTestId("toast")).toContainText("Pinned “swipe row two”");
    await expect(sidebar.getByRole("group", { name: "Actions for swipe row two" })).toHaveCount(0);
  });
});

test.describe("reduced motion", () => {
  test.use({ reducedMotion: "reduce" });

  test("a notice simply appears: no entrance, and no height travels", async ({ page }) => {
    await twoFinishInTheBackground(page, "still notice");
    const card = cards(page).filter({ hasText: "still notice one" }).first();
    await expect(card).toBeVisible({ timeout: 25_000 });
    const drawn = await card.evaluate((el) => ({
      animation: getComputedStyle(el).animationName,
      animations: el.getAnimations().length,
      height: getComputedStyle(el).height,
    }));
    expect(drawn.animation).toBe("none");
    expect(drawn.animations).toBe(0);
    expect(drawn.height, "the card's own fixed height, with no height travelling").toBe("44px");
  });
});
