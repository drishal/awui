// awui on a phone: a 390×844 touch screen. Gestures are real touch events
// (DevTools' Input.dispatchTouchEvent): a long press on a message opens its
// actions, a swipe from the left edge opens the drawer, a drag down on a
// sheet's handle closes it. Also stopping a run from the composer, Search in
// the chat menu, tabs in the drawer, the home-screen shortcuts, a share from
// another app arriving in a new chat's composer, the composer's settings folded
// into one chip, and the permission list kept on screen from its row in that sheet.
import { expect, test, type Page } from "@playwright/test";
import { newChat, openChat, send, sendAndWait, signInAndOpen } from "./helpers.js";

test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

async function touch(page: Page, points: Array<{ type: "touchStart" | "touchMove" | "touchEnd"; x: number; y: number; waitMs?: number }>) {
  const cdp = await page.context().newCDPSession(page);
  for (const p of points) {
    await cdp.send("Input.dispatchTouchEvent", { type: p.type, touchPoints: p.type === "touchEnd" ? [] : [{ x: p.x, y: p.y }] });
    if (p.waitMs) await page.waitForTimeout(p.waitMs);
  }
}

async function center(page: Page, selector: string) {
  const box = await page.locator(selector).first().boundingBox();
  if (!box) throw new Error(`no box for ${selector}`);
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

test("a long press on a message opens its actions as a sheet, and a drag down on the handle closes it", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await newChat(page);
  await page.keyboard.press("Escape");
  await sendAndWait(page, "hello from a phone");
  const prompt = page.getByTestId("user-prompt");
  await prompt.scrollIntoViewIfNeeded();
  await expect(prompt).toBeInViewport();
  const at = await center(page, '[data-testid="user-prompt"]');
  const sheet = page.getByRole("dialog", { name: "Message" });
  const finger = await page.context().newCDPSession(page);
  await finger.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
  try {
    // The long-press handler runs while the finger is down; a host-side sleep can release it first.
    await expect(sheet).toBeVisible();
  } finally {
    await finger.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await finger.detach();
  }
  // The sheet's header says when the message was sent.
  await expect(sheet.getByRole("heading")).toHaveText(/^Message · .*\d{1,2}:\d{2}/);
  await expect(sheet.getByRole("menuitem", { name: "Copy", exact: true })).toBeVisible();
  await expect(sheet.getByRole("menuitem", { name: "Retry" })).toBeVisible();
  // Cancellation keeps the sheet open even beyond the distance threshold.
  const handle = sheet.locator(".sheet-grip");
  const body = sheet.locator(".dialog-body");
  await expect.poll(() => sheet.evaluate(el => el.getAnimations().length)).toBe(0);
  const top = async () => (await body.boundingBox())!.y;
  const rest = await top();
  const pointer = (type: string, clientY: number) => handle.dispatchEvent(type, { pointerType: "touch", clientY });
  await pointer("pointerdown", 100);
  await pointer("pointermove", 205);
  expect(await top()).toBeCloseTo(rest + 105, 0);
  await pointer("pointercancel", 0);
  await expect.poll(async () => Math.abs(await top() - rest)).toBeLessThan(0.5);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await pointer("pointerdown", 100);
  await pointer("pointermove", 205);
  await pointer("pointercancel", 0);
  expect(await top()).toBeCloseTo(rest, 0);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  // Drag its handle down past the threshold.
  const grip = await center(page, "dialog[open] .sheet-grip");
  await touch(page, [
    { type: "touchStart", ...grip },
    { type: "touchMove", x: grip.x, y: grip.y + 60 },
    { type: "touchMove", x: grip.x, y: grip.y + 160 },
    { type: "touchEnd", x: grip.x, y: grip.y + 160 },
  ]);
  await expect(sheet).toBeHidden();
});

test("a swipe from the left edge opens the drawer and a swipe left closes it", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await newChat(page);
  await page.keyboard.press("Escape");
  const sidebar = page.locator(".sidebar");
  await expect(sidebar).not.toHaveClass(/is-open/);
  await touch(page, [
    { type: "touchStart", x: 6, y: 420 },
    { type: "touchMove", x: 60, y: 424 },
    { type: "touchMove", x: 140, y: 426 },
    { type: "touchEnd", x: 140, y: 426 },
  ]);
  await expect(sidebar).toHaveClass(/is-open/);
  await touch(page, [
    { type: "touchStart", x: 300, y: 420 },
    { type: "touchMove", x: 200, y: 422 },
    { type: "touchEnd", x: 120, y: 422 },
  ]);
  await expect(sidebar).not.toHaveClass(/is-open/);
});

test("a running chat stops from the composer's Stop; Search lives in the chat menu", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await newChat(page);
  await page.keyboard.press("Escape");
  await send(page, "slow stream please");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  // Stop is on the screen, not scrolled into by the test: the folded row used to hold Steer, Follow-up and Stop
  // beside the box and the ring, and Stop sat 60 px past the right edge. (A clipped app frame cannot be scrolled
  // sideways to reach it, so this is also what keeps `overflow: clip` honest.)
  const stopBox = await page.getByRole("button", { name: "Stop the agent" }).boundingBox();
  expect(stopBox!.x).toBeGreaterThanOrEqual(0);
  expect(stopBox!.x + stopBox!.width).toBeLessThanOrEqual(390);
  await page.getByRole("button", { name: "Stop the agent" }).click();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
  // The header's Search button is folded into the chat menu here.
  await expect(page.getByRole("button", { name: "Commands" })).toBeHidden();
  await page.getByRole("button", { name: "Chat actions" }).click();
  await page.getByRole("menuitem", { name: "Search and commands" }).click();
  await expect(page.getByRole("dialog", { name: "Commands" })).toBeVisible();
});

test("open tabs move into the drawer, and the home-screen shortcuts open a new chat or the sessions", async ({ page }) => {
  // Two tabs, made where the strip shows, then a phone.
  await page.setViewportSize({ width: 1200, height: 800 });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first tab");
  await page.getByRole("button", { name: "New chat in a new tab" }).click();
  await sendAndWait(page, "second tab");
  await expect(page.getByRole("tab")).toHaveCount(2);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.locator(".tab-strip")).toBeHidden();
  await page.getByRole("button", { name: "Open menu" }).click();
  const tabs = page.getByRole("navigation", { name: "Open tabs" });
  await expect(tabs.getByRole("button", { name: /^first tab/ })).toBeVisible();
  await tabs.getByRole("button", { name: /^first tab/ }).click();
  await expect(page.locator(".sidebar")).not.toHaveClass(/is-open/);
  await expect(page.getByTestId("user-prompt").first()).toHaveText("first tab");

  await page.goto("/?sessions=1");
  await expect(page.locator(".sidebar")).toHaveClass(/is-open/);
  await expect(page).not.toHaveURL(/[?](sessions|new)=/);
  await page.goto("/?new=1");
  // The start screen, whichever of its two headings the restored folder allows
  // (the live folder comes back from the server, which can lag a loaded suite).
  await expect(page.getByRole("heading", { name: /^What should .* (do in|work on)/ })).toBeVisible({ timeout: 20_000 });
  await expect(page).not.toHaveURL(/[?](sessions|new)=/);

  // A prompt link lands in the start screen's box too, not in the chat that was open last.
  await page.goto(`/?prompt=${encodeURIComponent("from a link")}`);
  await expect(page.getByRole("heading", { name: /^What should .* (do in|work on)/ })).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Message" })).toHaveText("from a link");
});

test("a share from another app opens a new chat with the text and image in its composer", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  // The worker has to control the page before it can take a share.
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
  });
  await page.reload();
  await page.evaluate(() => navigator.serviceWorker.controller !== null || new Promise((r) => navigator.serviceWorker.addEventListener("controllerchange", () => r(true))));
  const png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGP4z8AARAwQCgAf7gP9i18U1AAAAABJRU5ErkJggg==";
  // What Android's share sheet sends: a multipart POST to the manifest's share_target.
  const status = await page.evaluate(async (b64) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const form = new FormData();
    form.append("text", "look at this screenshot");
    form.append("images", new File([bytes], "shot.png", { type: "image/png" }));
    const res = await fetch("/share", { method: "POST", body: form, redirect: "manual" });
    return res.type === "opaqueredirect" ? 303 : res.status;
  }, png);
  expect(status).toBe(303);
  await page.goto("/?share=1");
  await expect(page.getByRole("textbox", { name: "Message" })).toHaveValue("look at this screenshot");
  await expect(page.getByRole("list", { name: "Attached images" }).getByRole("listitem")).toHaveCount(1);
});

test("the full context report uses the phone screen and stays scrollable and dismissible", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await newChat(page);
  await sendAndWait(page, "showcase");
  await page.getByTestId("context-ring").click();
  await page.getByRole("dialog", { name: "Context and usage" }).getByTestId("usage-more").click();
  const report = page.getByRole("dialog", { name: "Context, usage, and timing" });
  await expect(report).toBeVisible();
  await expect.poll(() => report.evaluate((el) => getComputedStyle(el).transform)).toBe("none");
  const screen = await report.evaluate((el) => {
    const box = el.getBoundingClientRect();
    return { left: box.left, top: box.top, width: box.width, height: box.height, radius: getComputedStyle(el).borderRadius, scrollable: el.scrollHeight > el.clientHeight };
  });
  expect(screen).toMatchObject({ left: 0, top: 0, width: 390, height: 844, radius: "0px", scrollable: true });
  await expect(report.locator(".usage-row", { hasText: "Free space" })).toHaveCount(1);
  await report.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await expect.poll(() => report.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  await report.getByRole("button", { name: "Close", exact: true }).click();
  await expect(report).toHaveCount(0);
  await expect(page.getByTestId("context-ring")).toBeVisible();
});

test("a phone composer folds its pickers into one settings chip", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await openChat(page);
  // Folded to one row while idle, the card still says which model answers: the chip is that row's one
  // setting, and the pickers' own row stays out of the way.
  const chip = page.getByTestId("config-chip");
  await expect(chip).toBeVisible();
  await expect(chip).toContainText("Fake Echo");
  await expect(chip).toContainText("Low");
  const settingsGeometry = await chip.boundingBox();
  const cardGeometry = await page.locator(".composer-card").boundingBox();
  expect(settingsGeometry, "the phone settings button exists").not.toBeNull();
  expect(cardGeometry, "the phone composer exists").not.toBeNull();
  // Full width, not the old 40vw cutoff that clipped role and effort after only two characters.
  expect(settingsGeometry!.width).toBeGreaterThanOrEqual(cardGeometry!.width - 14);
  expect(settingsGeometry!.height).toBeGreaterThanOrEqual(44);
  // The folded row's own words fit the box the chip leaves it: "Message the agent…" is 146px in a 112px box, so
  // the row read "Message the …". The placeholder stays one word plus its ellipsis, and the box stays unclipped.
  await expect(page.getByRole("textbox", { name: "Message" })).toHaveAttribute("data-placeholder", "Message…");
  const fitted = await page.getByRole("textbox", { name: "Message" }).evaluate((el) => {
    const probe = document.createElement("span");
    probe.textContent = el.getAttribute("data-placeholder") ?? "";
    const cs = getComputedStyle(el);
    probe.style.cssText = `position:absolute;visibility:hidden;white-space:nowrap;font:${cs.font}`;
    el.appendChild(probe);
    const natural = probe.getBoundingClientRect().width;
    probe.remove();
    return { natural, box: el.getBoundingClientRect().width };
  });
  expect(fitted.natural).toBeLessThan(fitted.box - 8);
  // And the model it still states reads at the chip's 12px, not the 11.5px footer size it was cut to.
  await expect(chip).toHaveCSS("font-size", "12px");
  expect(await chip.locator(".config-summary").evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await expect(page.locator(".composer-pickers")).toBeHidden();
  // Writing opens the card; the same chip then carries the whole summary (harness, effort, mode).
  await page.getByRole("textbox", { name: "Message" }).click();
  await expect(chip).toBeVisible();
  await expect(chip).toContainText("Fake");
  await expect(page.getByTestId("context-ring")).toHaveAccessibleName(/^Context used: \d+% of 100K/);
  await expect(page.locator(".context-pct")).toBeVisible();
  await expect(page.locator(".context-pct")).toHaveCSS("font-size", "10px");
  await chip.click();
  const sheet = page.getByRole("dialog", { name: "Chat settings" });
  await expect(sheet).toBeVisible();
  // The harness is inline (changing it is a handoff); the chat's own one is checked.
  await expect(sheet.getByRole("button", { name: /^Fake This chat/ })).toBeDisabled();
  await expect(sheet.getByRole("button", { name: /Fake B/ })).toContainText("Copies the turns");
  // A row opens that picker's own sheet over this one; picking closes both.
  await sheet.getByRole("button", { name: /Fake Echo/ }).click();
  const models = page.getByRole("listbox", { name: "Models" });
  await expect(models.getByRole("option", { name: /Fake Slow/ })).toBeVisible();
  await models.getByRole("option", { name: /Fake Slow/ }).click();
  await expect(sheet).toBeHidden();
  await expect(chip).toContainText("Fake Slow");
});

test("a handoff opens as a pane inside the settings sheet, and Back returns to its row", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await newChat(page);
  await page.keyboard.press("Escape");
  await sendAndWait(page, "first tool question");
  await page.getByTestId("config-chip").click();
  const sheet = page.getByRole("dialog", { name: "Chat settings" });
  const row = sheet.getByRole("button", { name: /Fake B/ });
  await row.click();
  // The same sheet, now the handoff pane: no second dialog opened over it.
  const pane = page.getByRole("dialog", { name: "Hand off to Fake B" });
  await expect(pane).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(1);
  await expect(pane.getByRole("radio", { name: /Copy the turns/ })).toBeChecked();
  await expect(pane.getByRole("radio", { name: /Send a summary/ })).toBeVisible();
  // Hand off is the sheet's full width, a thumb-sized row.
  const action = await pane.getByRole("button", { name: "Hand off", exact: true }).boundingBox();
  const body = await pane.locator(".handoff-form").boundingBox();
  expect(action!.height).toBeGreaterThanOrEqual(44);
  expect(Math.abs(action!.width - body!.width)).toBeLessThan(2);
  // Back goes to the settings and puts focus on the row that opened the pane; nothing was handed off.
  await pane.getByRole("button", { name: "Back to chat settings" }).click();
  await expect(page.getByRole("dialog", { name: "Chat settings" })).toBeVisible();
  await expect(row).toBeFocused();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake");
  // Again, and this time hand off, picking the summary.
  await row.click();
  await page.getByRole("dialog", { name: "Hand off to Fake B" }).getByRole("radio", { name: /Send a summary/ }).check();
  await page.getByRole("dialog", { name: "Hand off to Fake B" }).getByRole("button", { name: "Hand off", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake B");
  await expect(page.getByText(/^Continued from Fake · summary of 1 turn/)).toBeVisible();
});

test("the handoff pane has the writer box, its pickers, the time it takes, and Stop", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await newChat(page);
  await page.keyboard.press("Escape");
  await sendAndWait(page, "briefslow please");
  await page.getByTestId("config-chip").click();
  await page.getByRole("dialog", { name: "Chat settings" }).getByRole("button", { name: /Fake B/ }).click();
  const pane = page.getByRole("dialog", { name: "Hand off to Fake B" });
  await pane.getByRole("radio", { name: /Send a summary/ }).check();
  const write = pane.getByRole("checkbox", { name: /Have a model write it/ });
  await expect(write).not.toBeChecked();
  await write.check();
  // The writer's pickers stack inside the pane, and fit it.
  const writer = pane.getByRole("group", { name: "Writer" });
  await expect(writer.getByRole("combobox", { name: "Writer harness" })).toHaveValue("fake");
  const box = await writer.boundingBox();
  const paneBox = await pane.locator(".handoff-form").boundingBox();
  expect(box!.x).toBeGreaterThanOrEqual(paneBox!.x - 1);
  expect(box!.x + box!.width).toBeLessThanOrEqual(paneBox!.x + paneBox!.width + 1);
  await pane.getByRole("button", { name: "Hand off", exact: true }).click();
  // The time it takes, in the one full-width action, and a Stop of the same width above it.
  const clock = pane.getByRole("button", { name: /^Writing the summary… 0:0\d$/ });
  await expect(clock).toBeVisible();
  const stop = pane.getByRole("button", { name: "Stop", exact: true });
  await expect(stop).toBeVisible();
  expect((await stop.boundingBox())!.height).toBeGreaterThanOrEqual(44);
  await stop.click();
  await expect(pane.getByRole("alert")).toHaveText("The handoff was stopped and no new chat was made. This chat is unchanged.");
  // Back is free again, and nothing was handed off.
  await pane.getByRole("button", { name: "Back to chat settings" }).click();
  await expect(page.getByRole("dialog", { name: "Chat settings" })).toBeVisible();
  await expect(page.locator(".chat-sub .badge")).toHaveText("Fake");
});

test("a phone keeps prompts and tool rows compact", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await sendAndWait(page, "widethought");
  const fold = page.locator(".process-card").last().getByTestId("process-toggle");
  if (await fold.getAttribute("aria-expanded") === "false") await fold.click();
  await expect(fold.locator(".process-body .process-row-head")).toHaveCount(0);
  const body = page.locator(".process-card").last().locator(".process-body");
  const heads = body.locator(".process-row-head");
  for (const head of await heads.all()) await expect(head).toHaveCSS("min-height", "44px");
  // A long prompt keeps every line on a phone too: no clamp, no "Show more" under it.
  await newChat(page);
  const long = Array.from({ length: 10 }, (_, i) => `line ${i + 1} of a prompt long enough to wrap twice over on a phone screen`).join("\n");
  await sendAndWait(page, long);
  const bubble = page.getByTestId("user-prompt").last();
  await expect(bubble).not.toHaveClass(/is-clamped/);
  await expect(bubble).toContainText("line 10 of a prompt");
  const box = await bubble.evaluate((el) => ({ height: el.getBoundingClientRect().height, line: Number.parseFloat(getComputedStyle(el).lineHeight) }));
  expect(box.height).toBeGreaterThan(6 * box.line);
  // A tool call is a line and, when it has facts, a muted second line under it: ten of them must not be a screen and a half.
  await newChat(page);
  // One call is its own card, its row in view.
  await sendAndWait(page, "tool please");
  const row = page.locator(".drow-head").first();
  await expect(row).toBeVisible();
  expect((await row.boundingBox())!.height).toBeLessThanOrEqual(58);
});

test("the permission list opens on screen from the settings sheet", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await openChat(page);
  // On a phone the composer's pickers live behind one chip; the folded card
  // opens when the box takes focus.
  await page.getByRole("textbox", { name: "Message" }).click();
  await page.getByTestId("config-chip").click();
  await page.getByRole("dialog", { name: "Chat settings" }).getByTestId("permission-picker").click();
  const list = page.getByRole("listbox", { name: "Permission mode" });
  await expect(list.getByRole("option", { name: "Accept edits" })).toBeVisible();
  // It pops in scaled (the placement must not depend on that): measure it where it settles.
  await list.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  const box = (await list.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(8);
  expect(box.x + box.width).toBeLessThanOrEqual(390 - 8);
});

test("a long press on a reply offers Copy turn as Markdown", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await newChat(page);
  await page.keyboard.press("Escape");
  await sendAndWait(page, "please edit the app");
  const at = await center(page, '[data-testid="answer"]');
  await touch(page, [
    { type: "touchStart", ...at, waitMs: 700 },
    { type: "touchEnd", ...at },
  ]);
  await page.getByRole("dialog", { name: /^Reply/ }).getByRole("menuitem", { name: "Copy turn as Markdown" }).click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toMatch(/## Prompt\n\nplease edit the app[\s\S]*- \*\*Edit\*\* `src\/app\.ts`[\s\S]*## Answer/);
});

test("the start screen's composer stands on the same floor as a chat's", async ({ page }) => {
  await signInAndOpen(page);
  // The pane's own floor, measured from the window's bottom edge to the card's.
  const floor = (selector: string) => page.locator(selector).evaluate((el) => Math.round(window.innerHeight - el.getBoundingClientRect().bottom));
  // The hero carried 24px under the composer where a chat's dock is flush (round 7: frame 14 vs 15/18), so the
  // same box sat raised on the screen you begin from.
  const start = await floor(".composer-card");
  await sendAndWait(page, "hello from the floor");
  const chat = await floor(".composer-card");
  expect(chat).toBeLessThan(16);
  expect(start).toBe(chat);
});

test("the review pill names what it opens, and fits beside the title at 320px", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await newChat(page);
  await page.keyboard.press("Escape");
  await sendAndWait(page, "please edit the app for the review pill");
  const pill = page.locator("button.review-open");
  await expect(pill).toBeVisible();
  // Not a bare pencil beside the title (which read as "rename"): a file mark and the word "Diff".
  await expect(pill.locator("svg.review-icon-file")).toBeVisible();
  await expect(pill.locator("svg.review-icon-edit")).toBeHidden();
  await expect(pill.locator(".review-label-short")).toHaveText("Diff");
  await expect(pill.locator(".review-label-short")).toBeVisible();
  // The full word stays in the name, so it is the same button a screen reader finds on any device.
  await expect(pill).toHaveAccessibleName("Review 1");
  // Narrower than a phone: the header keeps the pill whole and inside the window.
  await page.setViewportSize({ width: 320, height: 844 });
  const header = page.locator(".chat-header");
  const [box, head] = [await pill.boundingBox(), await header.boundingBox()];
  expect(box && head && box.x + box.width <= head.x + head.width).toBe(true);
  await expect(pill.locator(".review-label-short")).toBeVisible();
  await expect(pill.locator(".review-count")).toHaveText("1");
});

test("the status pills live in the context sheet, and its button counts them", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "make a todo list");
  // Nothing stacks above the composer on a phone: the prompt box is the only thing under the transcript.
  await expect(page.locator(".composer .status-stack")).toHaveCount(0);
  await expect(page.locator(".composer .stack-chip")).toHaveCount(0);
  // The header's context button says the todos are there, and opens the sheet they now lead.
  await page.getByRole("button", { name: "Expand chat context, 1 in status", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Active chat context" });
  const todos = sheet.getByRole("button", { name: /^Todos/ });
  await expect(todos).toBeVisible();
  // First in the sheet, ahead of the panel's own cards, and no hide chip: the sheet is what folds them.
  const order = await sheet.locator(".context-details").evaluate((el) => (el.firstElementChild as HTMLElement).className);
  expect(order).toBe("context-dock");
  await expect(sheet.locator(".stack-chip")).toHaveCount(0);
  await todos.click();
  await expect(todos).toHaveAttribute("aria-expanded", "true");
  // Shut, the count is back on the button.
  await sheet.getByRole("button", { name: "Close" }).click();
  await expect(page.getByRole("button", { name: "Expand chat context, 1 in status", exact: true })).toBeVisible();
});

test("an open card in the context sheet's status stack takes its full height instead of squeezing the cards beside it", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "make a todo list");
  // A short screen makes the old caps (15vh on a phone, 32vh on a desk) smaller than an open card.
  await page.setViewportSize({ width: 390, height: 420 });
  await page.getByRole("button", { name: "Expand chat context, 1 in status", exact: true }).click();
  const sheet = page.getByRole("dialog", { name: "Active chat context" });
  const todos = sheet.getByRole("button", { name: /^Todos/ });
  await todos.click();
  await expect(todos).toHaveAttribute("aria-expanded", "true");
  // The stack sits in the sheet's own scroller: no second, capped scroller inside it, and no card drawn over the next.
  const stack = await sheet.locator(".stack-body").evaluate((el) => {
    const rects = [...el.children].map((child) => child.getBoundingClientRect());
    return { cap: getComputedStyle(el).maxHeight, shrinks: [...el.children].some((child) => getComputedStyle(child).flexShrink !== "0"), clipped: el.scrollHeight - el.clientHeight, overlaps: rects.some((r, i) => i > 0 && (rects[i - 1] as DOMRect).bottom > r.top + 0.5) };
  });
  expect(stack.cap, "the sheet's scroller does the scrolling, not a capped stack inside it").toBe("none");
  expect(stack.shrinks, "a card never gives up height to its neighbour").toBe(false);
  expect(stack.clipped, "the stack body is not a capped scroller of its own").toBeLessThanOrEqual(1);
  expect(stack.overlaps, "no card is drawn over its neighbour").toBe(false);
});

// A touch tablet is wider than a phone: its dock stays above the composer, with a finger's chip.
test.describe("a touch tablet", () => {
  test.use({ viewport: { width: 834, height: 1112 }, hasTouch: true, isMobile: true });

test("a status group keeps its touch grip row", async ({ page, request }) => {
  // Made through the API: a tablet's sidebar is a drawer, and this test is about the dock, not getting to it.
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/alpha` } })).json()) as { id: string };
  const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  await request.post(`/api/chats/${chat.chatId}/messages`, { data: { text: "make a todo list", mode: "normal" } });
  await page.goto(`/#chat=${chat.chatId}`);
  const stack = page.getByTestId("status-stack");
  await expect(stack.getByRole("button", { name: /^Todos/, exact: false })).toHaveAttribute("aria-expanded", "false");
  // A finger cannot find a chip that waits for a hover, so it is always in view and keeps a row of its own.
  const chip = stack.locator(".stack-chip");
  await expect(chip).toHaveCSS("position", "static");
  await expect(chip).toHaveCSS("opacity", "1");
  const geometry = await stack.evaluate((el) => {
    const button = el.querySelector(".stack-chip") as HTMLElement;
    const body = el.querySelector(".stack-body") as HTMLElement;
    return { height: button.getBoundingClientRect().height, reserved: body.getBoundingClientRect().top - el.getBoundingClientRect().top };
  });
  // The row it takes is a finger's target, not the mouse's 24px: the pill inside it stays as tight as it is.
  expect(geometry.height).toBeGreaterThanOrEqual(44);
  expect(geometry.reserved).toBeGreaterThanOrEqual(44);
  // Folded, a finger's chip never fades: it is the only way back, and a finger has no hover to wake it with.
  await chip.click();
  await expect(stack).toHaveClass(/is-hidden/);
  await expect(chip).toHaveCSS("opacity", "1");
  await page.waitForTimeout(3_400);
  await expect(chip).toHaveCSS("opacity", "1");
  const folded = await stack.evaluate((el) => ({ chip: el.querySelector(".stack-chip")!.getBoundingClientRect().height, row: Math.round(el.getBoundingClientRect().height) }));
  expect(folded.chip).toBeGreaterThanOrEqual(44);
  expect(folded.row).toBeGreaterThanOrEqual(44);
});

test("a lone branch lane's chip sits above the lane, not on its hairline", async ({ page, request }) => {
  const root = process.env.AWUI_E2E_ROOT as string;
  const ws = (await (await request.post("/api/workspaces/open", { data: { path: `${root}/gamma` } })).json()) as { id: string };
  const chat = (await (await request.post("/api/chats", { data: { harnessId: "fake", workspaceId: ws.id } })).json()) as { chatId: string };
  await page.goto(`/#chat=${chat.chatId}`);
  const lane = page.getByTestId("git-row");
  await expect(lane).toBeVisible();
  const geometry = await page.evaluate(() => {
    const chip = document.querySelector(".status-stack.is-base-only .stack-chip") as HTMLElement;
    const row = document.querySelector('[data-testid="git-row"]') as HTMLElement;
    const chipBox = chip.getBoundingClientRect();
    const laneBox = row.getBoundingClientRect();
    return {
      position: getComputedStyle(chip).position,
      chipBottom: chipBox.bottom,
      chipHeight: chipBox.height,
      laneTop: laneBox.top,
      // The lane's own middle is the lane's: the chip above it never takes the tap.
      overLane: (document.elementFromPoint(laneBox.left + laneBox.width / 2, laneBox.top + laneBox.height / 2) as Element | null)?.closest('[data-testid="git-row"]') !== null,
    };
  });
  // In flow above the lane, so the lane's hairline and corner stay whole and the chip is a finger's target.
  expect(geometry.position).toBe("static");
  expect(geometry.chipBottom).toBeLessThanOrEqual(geometry.laneTop);
  expect(geometry.chipHeight).toBeGreaterThanOrEqual(44);
  expect(geometry.overLane).toBe(true);
  // The chip itself takes a tap, and the lane comes back with it.
  await page.locator(".status-stack.is-base-only .stack-chip").click();
  await expect(lane).toBeHidden();
  // A finger keeps the fold's row and the chip in it, with no idle fade: nothing hunts for a hover it does not have.
  const chip = page.locator(".status-stack .stack-chip");
  await expect(chip).toHaveCSS("opacity", "1");
  await page.waitForTimeout(3_400);
  await expect(chip).toHaveCSS("opacity", "1");
  expect(await page.locator(".status-stack").evaluate((el) => Math.round(el.getBoundingClientRect().height))).toBeGreaterThanOrEqual(44);
  await page.getByRole("button", { name: "Show status" }).click();
  await expect(lane).toBeVisible();
});
});

test("the drawer is a modal: the chat behind it is inert, Tab stays inside, and it hands the focus back", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  const open = page.getByRole("button", { name: "Open menu" });
  await open.click();
  const drawer = page.getByRole("dialog", { name: "Sessions" });
  await expect(drawer).toBeVisible();
  // Nothing behind the drawer can be reached: the chat is inert, not merely covered.
  expect(await page.locator("main").evaluate((el) => (el as HTMLElement).inert)).toBe(true);

  // Tab walks the drawer's own controls and wraps at both ends, instead of stepping into the chat.
  const inDrawer = () => page.evaluate(() => (document.activeElement as HTMLElement | null)?.closest(".sidebar") !== null);
  await page.evaluate(() => (document.querySelector(".sidebar button") as HTMLElement | null)?.focus());
  await page.keyboard.press("Shift+Tab");
  expect(await inDrawer()).toBe(true);
  for (let i = 0; i < 40 && (await inDrawer()); i++) await page.keyboard.press("Tab");
  expect(await inDrawer()).toBe(true);

  // Closed, the focus is back on the button that opened it, so the drawer never drops it on the body.
  await page.keyboard.press("Escape");
  await expect(drawer).toHaveCount(0);
  await expect(open).toBeFocused();
});

test("a phone's settings sheet grows out of its chip, and reduced motion just shows it", async ({ page }) => {
  await signInAndOpen(page);
  await page.keyboard.press("Escape");
  await openChat(page);
  const chip = page.getByTestId("config-chip");
  const sheet = page.getByRole("dialog", { name: "Chat settings" });
  // Freeze the move on its first frame from inside the page: the round trip between a click and this spec's own read
  // is longer than the 280 ms move on a loaded machine.
  const freezeNextMove = () =>
    page.evaluate(() => {
      const freeze = () => {
        const card = document.querySelector("dialog[open]");
        const run = card?.getAnimations().find((animation) => animation.id === "morph:sheet");
        if (!run) return requestAnimationFrame(freeze);
        run.pause();
        run.currentTime = 0;
      };
      document.addEventListener("click", () => requestAnimationFrame(freeze), { once: true, capture: true });
    });
  await freezeNextMove();
  await chip.click();
  await expect(sheet).toBeVisible();
  // It grew out of the chip's row: the body carries the marker the sheet motion sets, and the card's first frame is
  // clipped to start on the chip's own row, so its visible top edge is where the chip is — chrome and content
  // together, not a rising empty card.
  await expect(sheet.locator(".dialog-body")).toHaveAttribute("data-morph", "sheet");
  const early = await sheet.evaluate((el) => {
    const clip = getComputedStyle(el).clipPath;
    return el.getBoundingClientRect().top + Number.parseFloat(clip.slice(clip.indexOf("(") + 1));
  });
  expect(Math.abs(early - (await chip.boundingBox())!.y)).toBeLessThanOrEqual(2);
  // Let the move finish: the marker and the clip both go as it settles, and what is left is the full-width bottom
  // sheet (top radius, the window's own edges).
  await sheet.evaluate((el) => el.getAnimations().find((animation) => animation.id === "morph:sheet")?.finish());
  await expect(sheet.locator(".dialog-body")).not.toHaveAttribute("data-morph", "sheet");
  expect(await sheet.evaluate((el) => getComputedStyle(el).clipPath)).toBe("none");
  const box = (await sheet.boundingBox())!;
  expect(Math.round(box.x)).toBe(0);
  expect(Math.round(box.width)).toBe(390);
  await expect(sheet).toHaveCSS("border-top-left-radius", "14px");
  await expect.poll(() => sheet.locator(".dialog-body").evaluate((el) => getComputedStyle(el).transform)).toBe("none");
  await sheet.getByRole("button", { name: "Close", exact: true }).click();
  await expect(sheet).toHaveCount(0);
  // Closed while it is still morphing: the exit is the sheet's own leave, not the washer the morph's marker used to
  // keep (a sheet that lost its exit sat inert for 120 ms and then vanished).
  await freezeNextMove();
  await chip.click();
  await expect(sheet).toBeVisible();
  await expect(sheet.locator(".dialog-body")).toHaveAttribute("data-morph", "sheet");
  const leaving = await sheet.evaluate(
    (el) =>
      new Promise<string>((resolve) => {
        el.querySelector<HTMLElement>('button[aria-label="Close"]')?.click();
        requestAnimationFrame(() => resolve(getComputedStyle(el).animationName));
      }),
  );
  expect(leaving).toBe("dialog-out");
  await expect(sheet).toHaveCount(0);
  // Reduced motion: the same sheet, simply there.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await chip.click();
  await expect(sheet).toBeVisible();
  await expect(sheet.locator(".dialog-body")).not.toHaveAttribute("data-morph", "sheet");
  await sheet.getByRole("button", { name: "Close", exact: true }).click();
  await expect(sheet).toHaveCount(0);
  await expect(chip).toBeVisible();
});
