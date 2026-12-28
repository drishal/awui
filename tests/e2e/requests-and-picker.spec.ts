// An answered request folds into one line, a queued message glides into the
// conversation, and the model picker grows out of its chip (type to search).
import { expect, test } from "@playwright/test";
import { alwaysShowTabs, newChat, openChat, openIsland, send, signInAndOpen, slowMotion } from "./helpers.js";

// The strip from the first chat on: these tests read or press its tabs.
test.beforeEach(({ page }) => alwaysShowTabs(page));

test("an answered request folds into one line naming the answer", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask before reading");
  const card = page.getByTestId("approval-card");
  await expect(card).toContainText("Waiting for approval");
  // While the card says the whole request, the row above names only what is asked about, and no outcome the
  // card is already stating.
  await expect(page.getByTestId("request-row")).toContainText("Approval");
  await expect(page.getByTestId("request-subject")).toHaveText("read");
  // The fold names the same state as the header and the card — the person it waits on, not a run — and its
  // row's mark is a still amber dot, since the card below is the thing that pulses.
  await expect(page.getByTestId("process-toggle").last().getByRole("status")).toHaveText("Waiting for you");
  const waitMark = page.locator(".request-row .drow-icon .request-wait-dot");
  await expect(waitMark).toBeVisible();
  await expect(waitMark).toHaveCSS("width", "6px");
  await expect(page.getByTestId("request-row")).not.toContainText("Waiting for you");
  // The fold's own status column wears that dot too, not the working mark: nothing in it spins while a person is
  // the bottleneck (it used to say "Waiting for you" beside the same starburst a live run shows).
  const foldStatus = page.getByTestId("process-status").last();
  await expect(foldStatus.locator(".request-wait-dot")).toBeVisible();
  await expect(foldStatus.locator(".rays")).toHaveCount(0);
  // And so does the chat's tab: the amber "Needs you" dot, not the run's ring, and a screen reader hears it so.
  await expect(page.getByRole("tab").filter({ has: page.getByRole("img", { name: "Needs you" }) })).toHaveCount(1);
  // The header's dot is still too: an asking chat is also a running one, whose own rule pulses it, so the asking rule
  // has to switch that off (it read as a taupe dot in a still frame at the pulse's 35%).
  expect(await page.locator(".status.is-asking").evaluate((el) => getComputedStyle(el, "::before").animationName)).toBe("none");
  await card.getByRole("button", { name: "Approve" }).click();
  await expect(card).toHaveCount(0);
  const folded = page.getByTestId("approval-folded");
  await expect(folded).toHaveText("Approved: Allow tool: read");
  // It leaves by itself; the conversation keeps the record.
  await expect(folded).toHaveCount(0, { timeout: 6_000 });
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
});

test("the answered line leaves on its own clock while the answer is still streaming", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask, then a slow answer");
  await page.getByTestId("approval-card").getByRole("button", { name: "Approve" }).click();
  const folded = page.getByTestId("approval-folded");
  await expect(folded).toHaveText("Approved: Allow tool: read");
  // Every piece of the answer draws the composer again, which once started the line's clock over each time.
  await expect(folded).toHaveCount(0, { timeout: 4_500 });
  await expect(page.getByTestId("chat-status")).not.toHaveText("Idle");
});

test("a denied request folds into a line that says so", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask before reading");
  const card = page.getByTestId("approval-card");
  // The note is behind a word, not a box every approval has to look past.
  await expect(card.getByRole("textbox", { name: "Reason for denial (optional)" })).toHaveCount(0);
  await card.getByRole("button", { name: "Add reason…" }).click();
  await card.getByRole("textbox", { name: "Reason for denial (optional)" }).fill("Read instead of changing the file.");
  await card.getByRole("button", { name: "Deny" }).click();
  await expect(page.getByTestId("approval-folded")).toContainText("Denied: Allow tool: read");
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
  await page.locator(".process-card").last().getByTestId("process-toggle").click();
  await expect(page.getByTestId("request-row")).toContainText("Denied");
  await page.getByTestId("request-row").getByRole("button").click();
  await expect(page.getByTestId("request-row")).toContainText("Denial reason: Read instead of changing the file.");
});

test("a whole-form question is filled in its own sandboxed frame", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "formquestion");
  const card = page.getByTestId("approval-card");
  await expect(card).toContainText("Answer the form");
  const form = card.frameLocator("iframe");
  await expect(form.getByText(/Which models are safe to delete/)).toBeVisible();
  // The frame's URL carries the token only the document the server served reads.
  await expect(card.locator("iframe")).toHaveAttribute("src", /awui-channel=[0-9a-f]{32}/);
  // A message sent from inside that document without the token, or with a made-up
  // one, is ignored: a document the frame could navigate to would look like this.
  const forgedSubmit = (channel?: string) => ({ method: "awui-interaction-form/submit", data: { notes: "forged" }, ...(channel ? { channel } : {}) });
  for (const channel of [undefined, "b".repeat(32)]) {
    await form.locator("body").evaluate((_body, message) => window.parent.postMessage(message, "*"), forgedSubmit(channel));
  }
  // Give the parent time to receive both before saying it ignored them.
  await page.waitForTimeout(300);
  await expect(page.getByTestId("approval-card")).toBeVisible();
  await expect(page.getByTestId("approval-folded")).toHaveCount(0);
  await form.getByRole("textbox", { name: "Notes" }).fill("keep mirai");
  // The free-text Other row a group of two or more gets, appended to its array.
  await form.getByRole("textbox", { name: "Other answer for t1" }).fill("bonsai");
  await form.getByRole("button", { name: "Submit" }).click();
  await expect(page.getByTestId("approval-folded")).toHaveText("Submitted: Answer the form");
  await expect(page.getByText(/"t1":\["mirai","lfm","bonsai"\]/)).toBeVisible({ timeout: 15_000 });
  await expect(page.getByText(/"notes":"keep mirai"/)).toBeVisible();
  await expect(page.getByText(/"count":2/)).toBeVisible();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
});

test("a queued follow-up leaves the queue and becomes the next prompt", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow work");
  // The start screen is held, inert, until the chat draws; words typed before then are dropped, so wait for the chat.
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  await page.getByRole("textbox", { name: "Message" }).fill("then summarize");
  await page.getByRole("button", { name: "More send actions" }).click();
  await page.getByRole("menuitem", { name: "Queue (follow-up)", exact: true }).click();
  await openIsland(page, "Queue");
  const row = page.getByTestId("queue-row").filter({ hasText: "then summarize" });
  await expect(row).toBeVisible();
  // The row leaves when the agent takes it, and the same words are the next prompt (the glide itself is motion, not tested).
  await expect(row).toHaveCount(0, { timeout: 20_000 });
  const prompt = page.getByTestId("user-prompt").last();
  // The server ID and brief landing glow observe the same queue row. Continuous geometry is captured by the regression below.
  await expect(prompt).toHaveAttribute("data-queue-id", /.+/);
  await expect(prompt).toHaveClass(/is-landed/);
  await expect(page.getByTestId("user-prompt")).toHaveText(["slow work", "then summarize"]);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
});

test("a queued prompt keeps its source identity through an edit, but not after withdrawal", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "toolchain slow work for queue identity");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  const chat = { chatId: decodeURIComponent(page.url().split("#chat=")[1]!) };
  const queuePrompt = async (text: string) => {
    const response = await page.request.post(`/api/chats/${chat.chatId}/messages`, { data: { text, mode: "followUp" } });
    expect(response.ok()).toBe(true);
  };
  await queuePrompt("words the visible prompt keeps");
  await queuePrompt("the queued row changes its words");
  await openIsland(page, "Queue");
  await expect(page.getByTestId("queue-row")).toHaveCount(2);
  const rows = page.getByTestId("queue-row");
  const withdrawnId = await rows.first().getAttribute("data-queue-id");
  const editedId = await rows.last().getAttribute("data-queue-id");
  expect(withdrawnId).toBeTruthy();
  expect(editedId).toBeTruthy();
  expect((await page.request.put(`/api/chats/${chat.chatId}/queue`, { data: { steering: [], followUp: ["words the visible prompt keeps", "edited but still the same request"] } })).ok()).toBe(true);
  await expect(page.getByTestId("queue-row")).toHaveCount(2);

  await expect(rows.last()).toContainText("edited but still the same request");
  await expect(rows.last()).toHaveAttribute("data-queue-id", editedId!);
  // Removing the edited queued row discards that intent; it cannot become a transcript prompt later.
  expect((await page.request.put(`/api/chats/${chat.chatId}/queue`, { data: { steering: [], followUp: [] } })).ok()).toBe(true);
  await expect(page.getByTestId("queue-row")).toHaveCount(0);
  await expect(page.getByTestId("user-prompt").filter({ hasText: "edited but still the same request" })).toHaveCount(0);
  await queuePrompt("words the visible prompt keeps");
  await openIsland(page, "Queue");
  await expect(page.getByTestId("queue-row")).toHaveCount(1);
  const replacement = await rows.first().getAttribute("data-queue-id");
  expect(replacement).toBeTruthy();
  expect(replacement).not.toBe(withdrawnId);
  await rows.first().evaluate(async (row) => {
    await Promise.all(row.getAnimations().map((a) => a.finished.catch(() => {})));
    let rect = row.getBoundingClientRect();
    const measure = () => {
      if (!row.isConnected) return;
      rect = row.getBoundingClientRect();
      requestAnimationFrame(measure);
    };
    requestAnimationFrame(measure);
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (frames, options) {
      const animation = animate.call(this, frames, options);
      if (animation.id === "morph:queue") {
        const start = this.getBoundingClientRect();
        this.setAttribute("data-start-error", String(Math.hypot(start.x - rect.x, start.y - rect.y)));
        this.setAttribute("data-flight-held", "yes");
        // Read the real spring before it can finish between two separate test-process calls.
        animation.pause();
      }
      return animation;
    };
  });
  const originalWords = page.getByTestId("user-prompt").filter({ hasText: "words the visible prompt keeps" });
  await expect(originalWords).toHaveAttribute("data-queue-id", replacement!, { timeout: 20_000 });
  await expect(originalWords).toHaveAttribute("data-start-error", /.+/);
  expect(Number(await originalWords.getAttribute("data-start-error"))).toBeLessThan(2);
  const frames = await originalWords.first().evaluate(async (bubble) => {
    const at: { x: number; y: number; landed: boolean; queueId: string | null }[] = [];
    const flight = bubble.getAnimations().find(animation => animation.id === "morph:queue");
    if (!flight) throw new Error("no queue flight");
    const duration = Number(flight.effect?.getComputedTiming().duration);
    for (const time of [0, duration * 0.08, duration * 0.22, duration]) {
      flight.currentTime = time;
      const r = bubble.getBoundingClientRect();
      at.push({ x: r.x, y: r.y, landed: bubble.classList.contains("is-landed"), queueId: bubble.dataset.queueId ?? null });
      await new Promise(requestAnimationFrame);
    }
    flight.play();
    bubble.removeAttribute("data-flight-held");
    return at;
  });
  expect(frames.at(-1)?.landed).toBe(true);
  await expect(page.getByTestId("user-prompt").filter({ hasText: "edited but still the same request" })).toHaveCount(0);
  const destination = frames.at(-1)!;
  expect(frames.at(-1)?.queueId).not.toBe(withdrawnId);
  expect(frames.filter((f) => f.landed).length).toBeGreaterThan(1);
  expect(frames.slice(1, -1).some((f) => Math.abs(f.y - destination.y) > 4)).toBe(true);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
});

test("the selected model's own words travel from its option to the composer chip", async ({ page }) => {
  await page.addInitScript(() => { localStorage.clear(); });
  await signInAndOpen(page);
  await openChat(page);
  await page.waitForTimeout(500);
  const picker = page.getByTestId("model-picker");
  const label = picker.locator(".pill-label");
  await expect(label).toHaveText("Fake Echo");
  const before = await label.boundingBox();
  await picker.click();
  const option = page.getByRole("listbox", { name: "Models", exact: true }).getByRole("option").filter({ has: page.locator(".model-name").getByText("GPT-5.5", { exact: true }) });
  await expect(option).toBeVisible();
  const source = await option.locator(".model-name").boundingBox();
  expect(before).not.toBeNull();
  expect(source).not.toBeNull();

  await option.evaluate((row) => {
    row.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
  const frames = await page.evaluate(async () => {
    const label = document.querySelector<HTMLElement>('[data-testid="model-picker"] .pill-label')!;
    const samples: { at: number; left: number; top: number; width: number }[] = [];
    const started = performance.now();
    while (performance.now() - started < 380) {
      const box = label.getBoundingClientRect();
      samples.push({ at: performance.now() - started, left: box.left, top: box.top, width: box.width });
      await new Promise(requestAnimationFrame);
    }
    return samples;
  });
  await expect(page.getByRole("listbox", { name: "Models", exact: true }).getByRole("option").filter({ has: page.locator(".model-name").getByText("GPT-5.5", { exact: true }) })).toHaveCount(0);
  const destination = (await label.boundingBox())!;
  // The actual first-line text is geometrically continuous; a panel-only glide never satisfies this.
  expect(Math.abs(source!.y - destination!.y) + Math.abs(source!.x - destination!.x)).toBeGreaterThan(10);
  expect(frames.length).toBeGreaterThan(6);
  // The option stands past its brand mark, so the words come down and across, and never leave the line between the two.
  const [near, far] = [Math.min(source!.x, destination.x), Math.max(source!.x, destination.x)];
  expect(frames.every((f) => f.left >= near - 1 && f.left <= far + 1)).toBe(true);
  expect(frames.filter((f) => f.top > Math.min(source!.y, destination.y) + 2 && f.top < Math.max(source!.y, destination.y) - 2).length).toBeGreaterThan(2);
  expect(frames.at(-1)!.left - destination.x).toBeLessThan(1);
  expect(frames.at(-1)!.top - destination.y).toBeLessThan(1);

  await page.emulateMedia({ reducedMotion: "reduce" });
  await picker.click();
  await page.getByRole("listbox", { name: "Models", exact: true }).getByRole("option").filter({ has: page.locator(".model-name").getByText("Fake Echo", { exact: true }) }).click();
  await expect(picker).toHaveAccessibleName("Model: Fake Echo");
  expect(await label.evaluate((el) => el.getAnimations().length)).toBe(0);
});

test("typing on the focused model chip opens the picker with that text searched", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const picker = page.getByTestId("model-picker");
  await picker.focus();
  await page.keyboard.type("gpt55");
  const dialog = page.getByRole("dialog", { name: "Choose a model" });
  await expect(dialog).toBeVisible();
  // The panel morphs out of the chip's measured rect, not just its corner.
  await expect(dialog).toHaveAttribute("data-morph", "");
  await expect(page.getByRole("combobox", { name: "Search models" })).toHaveValue("gpt55");
  await expect(dialog.getByRole("option")).toHaveText([/GPT-5\.5/, /GPT-5\.5 Mini/]);
  // The first match is the one Enter takes.
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(picker).toHaveAccessibleName(/^Model: GPT-5\.5$/);
});

test("the context ring's usage panel takes the composers' one morph, and closes again", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await slowMotion(page); // the glide must still be running when it is looked for
  await page.getByTestId("context-ring").click();
  const panel = page.getByTestId("usage-panel");
  await expect(panel).toBeVisible();
  // The measured glide owns the open (model-morph.ts): the panel carries data-morph, and the old corner
  // spring's clip does not also run.
  await expect(panel).toHaveAttribute("data-morph", "");
  expect(await panel.evaluate((el) => getComputedStyle(el).animationName)).toBe("none");
  await expect.poll(() => panel.evaluate((el) => el.getAnimations().map((a) => a.id))).toContain("morph:popup");
  await page.keyboard.press("Escape");
  await expect(panel).toHaveCount(0);
});

test("a reconnect preserves duplicate queue IDs and an ambiguous removal cannot claim either", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask before reading");
  await expect(page.getByTestId("approval-card")).toBeVisible();
  const base = "/api/chats/" + page.url().split("#chat=")[1];
  for (let i = 0; i < 2; i++) expect((await page.request.post(base + "/messages", { data: { mode: "followUp", text: "same" } })).ok()).toBeTruthy();
  const rows = page.getByTestId("queue-row");
  await openIsland(page, "Queue");
  await expect(rows).toHaveCount(2);
  const ids = () => rows.evaluateAll((list) => list.map((row) => row.getAttribute("data-queue-id")));
  const original = await ids();
  expect(new Set(original).size).toBe(2);
  await page.reload();
  await openIsland(page, "Queue");
  await expect(rows).toHaveCount(2);
  expect(await ids()).toEqual(original);
  expect((await page.request.put(base + "/queue", { data: { steering: [], followUp: ["same"] } })).ok()).toBeTruthy();
  await expect(rows).toHaveCount(1);
  expect(original).not.toContain((await ids())[0]);
  await page.request.post(base + "/abort");
});

test("a steer keeps its occurrence when the queue clears before its echo", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "slow work for steer identity");
  await expect(page.getByTestId("chat-status")).toHaveText("Working");
  const base = "/api/chats/" + page.url().split("#chat=")[1];
  expect((await page.request.post(base + "/messages", { data: { mode: "steer", text: "new direction" } })).ok()).toBeTruthy();
  await openIsland(page, "Queue");
  const row = page.getByTestId("queue-row");
  await expect(row).toBeVisible();
  const id = await row.getAttribute("data-queue-id");
  expect(id).toBeTruthy();
  await expect(page.locator('[data-queue-id="' + id + '"]').filter({ hasText: "new direction" }).and(page.getByTestId("user-prompt"))).toBeVisible({ timeout: 20_000 });
});

test("confirmed effort travels to its composer label", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  const picker = page.getByTestId("thinking-picker");
  await picker.click();
  const slider = page.getByRole("slider");
  await expect(slider).toBeVisible();
  const high = await picker.getAttribute("data-level") !== "high";
  await picker.locator(".pill-label").evaluate((el) => {
    const animate = el.animate.bind(el);
    el.animate = (frames, options) => {
      const animation = animate(frames, options);
      if (animation.id === "morph:choice") el.setAttribute("data-flight", animation.id);
      return animation;
    };
  });
  await slider.press(high ? "End" : "Home");
  if (high) await expect(picker).toHaveAttribute("data-level", "high");
  else await expect(picker).not.toHaveAttribute("data-level", "high");
  await expect(picker.locator(".pill-label")).toHaveAttribute("data-flight", "morph:choice");
});
