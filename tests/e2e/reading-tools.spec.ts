// A genuine end-to-end check of the new reading controls and model picker.
// Browser selects the existing fake harness's real emitted tool/Markdown frames.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { newChat, openChat, openContext, openIsland, send, sendAndWait, showSidebar, signInAndOpen } from "./helpers.js";

test("a long reply, its code block, and a long prompt render in full, with no reading fold", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await sendAndWait(page, "longcode");
  const answer = page.getByTestId("answer").last();
  // Every paragraph of a long answer is laid out, the last one on screen: no clamped panel and no toggle.
  const last = answer.getByText("Explanation 34: this paragraph is deliberately long enough to need a reader-directed fold.");
  await expect(last).toBeInViewport();
  await expect(answer.getByRole("button", { name: "Show full response" })).toHaveCount(0);
  await expect(answer.getByRole("button", { name: "Show less" })).toHaveCount(0);
  // All 72 lines are drawn, not the first 18 behind a "Show all 72 lines" button.
  await expect(answer.locator(".code-block .cl")).toHaveCount(72);
  await expect(answer.locator(".code-block")).toContainText("const fact72 = 72;");
  await expect(page.getByRole("button", { name: "Show all 72 lines" })).toHaveCount(0);
  await expect(answer.locator(".code-fold-button")).toHaveCount(0);
  // A long prompt keeps every line of its bubble, with no link under it.
  await newChat(page);
  const long = Array.from({ length: 10 }, (_, i) => `prompt line ${i + 1} of a message long enough to wrap twice over`).join("\n");
  await sendAndWait(page, long);
  const promptTurn = page.locator(".turn-prompt").last();
  const bubble = promptTurn.getByTestId("user-prompt");
  await expect(bubble).toContainText("prompt line 10");
  await expect(bubble).not.toHaveClass(/is-clamped/);
  await expect(promptTurn.getByRole("button", { name: "Show more" })).toHaveCount(0);
  const grown = await bubble.evaluate((el) => ({ scroll: el.scrollHeight, client: el.clientHeight }));
  expect(grown.client).toBe(grown.scroll);
});

/** The Active work panel, opened on its Chapters card the way a person reaches it: the rail's own control. */
async function openChapters(page: Page): Promise<Locator> {
  await openContext(page);
  const panel = page.getByRole("complementary", { name: "Chat context" });
  const jump = panel.getByRole("button", { name: /^Jump to chapters/ });
  await expect(jump).toBeVisible();
  await jump.click();
  const head = panel.getByRole("button", { name: /^Chapters/ });
  await expect(head).toHaveAttribute("aria-expanded", "true");
  return panel.locator(".context-section-chapters");
}

test("chapters live in the Active work panel, jump to their turn, and follow the reading position", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await sendAndWait(page, "first chapter");
  await sendAndWait(page, "second chapter");
  // The floating outline is gone from the transcript: no opener over its corner and no chapters dialog.
  await expect(page.getByRole("button", { name: "Conversation chapters", exact: true })).toHaveCount(0);
  await expect(page.locator(".chapter-opener")).toHaveCount(0);
  // The fixed jump row opens the outline and names the number of genuine prompt chapters.
  await openChapters(page);
  const panel = page.getByRole("complementary", { name: "Chat context" });
  const jump = panel.getByRole("button", { name: "Jump to chapters, 3", exact: true });
  await expect(jump).toBeVisible();

  await jump.click();
  const card = panel.locator(".context-section-chapters");
  await expect(card.getByRole("heading", { name: "Chapters" })).toBeVisible();
  // One row per genuine prompt: "hello", then the two chapters, each labelled by its own first line.
  await expect(card.locator(".context-row")).toHaveCount(3);
  await expect(card.locator(".context-row").nth(1)).toContainText("first chapter");
  // Exactly one chapter is in view, marked for a keyboard and a screen reader as well as by its face: opening
  // the panel narrowed the transcript, so the reading position is the prompt that last crossed the top.
  const current = card.locator('.context-row[aria-current="true"]');
  await expect(current).toHaveCount(1);
  // Reading back to the top of the chat moves the mark with the transcript, and the tick rail agrees: one
  // scroll answer feeds both, so the card never names a chapter the rail would not.
  await page.locator(".conversation").evaluate((el) => { el.scrollTop = 0; });
  await expect(current).toContainText("hello");
  await expect(page.getByRole("navigation", { name: "Jump to turn" }).getByRole("button").first()).toHaveAttribute("aria-current", "true");
  // A chapter is one button, not a chevron inside the row: the whole row is the target, and the jump leaves
  // bottom-following mode and marks the chapter it landed on.
  await card.getByRole("button", { name: /first chapter/ }).click();
  await expect(page.getByRole("button", { name: "Jump to latest" })).toBeVisible();
  await expect(page.getByTestId("turn").filter({ hasText: "first chapter" }).first()).toBeInViewport({ ratio: 0.8 });
  await expect(current).toContainText("first chapter");
  // Folded card, collapsed panel: the rail's control opens the panel on the outline again, not on a folded header.
  const body = panel.locator(".context-section-chapters .context-section-body");
  await panel.getByRole("button", { name: /^Chapters/ }).click();
  await expect(body).toHaveCount(0);
  await panel.getByRole("button", { name: "Close chat context", exact: true }).click();
  await openContext(page);
  await panel.getByRole("button", { name: "Jump to chapters, 3", exact: true }).click();
  await expect(body).toHaveCount(1);
  await expect(body.locator(".context-row")).toHaveCount(3);
});

test("chapters and evidence navigate to actual turn/work results", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await sendAndWait(page, "first chapter");
  await sendAndWait(page, "second chapter");
  const card = await openChapters(page);
  await expect(card.locator(".context-row")).toHaveCount(3);
  await sendAndWait(page, "testrun");
  const recap = await openIsland(page, "Recap");
  await expect(recap).toContainText("1 failed");
  await expect(recap.locator(".work-evidence.is-test")).toContainText("1 passed");
  await expect(recap).not.toContainText("All tests passed");
  await card.getByRole("button", { name: /first chapter/ }).click();
  await expect(page.getByRole("button", { name: "Jump to latest" })).toBeVisible();
  await expect(page.getByTestId("turn").filter({ hasText: "first chapter" }).first()).toBeInViewport({ ratio: 0.8 });
  // The card is not a popover: it stays open where it is, with the chapter it jumped to marked current.
  await expect(card.locator('.context-row[aria-current="true"]')).toContainText("first chapter");
});

test("a chapter marks a wait and a bad ending, never a failed call, and clears once you carry on", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  // Two more prompts, so the Chapters card exists (three or more).
  await sendAndWait(page, "tool toolfail");
  await sendAndWait(page, "second prompt");
  const card = await openChapters(page);
  const rows = card.locator(".context-row");
  // By the row's own title, exactly: "fail" must not also match the chapter titled "tool toolfail".
  const rowWith = (text: string) => rows.filter({ has: page.getByText(text, { exact: true }) });
  // A failed call is a step the agent corrects: its chapter carries no mark at all.
  await expect(rowWith("tool toolfail").locator(".chapter-mark")).toHaveCount(0);
  await expect(rowWith("second prompt").locator(".chapter-mark")).toHaveCount(0);

  // A turn waiting on an approval marks its chapter, and only that one.
  await send(page, "ask");
  await expect(page.getByTestId("approval-card")).toContainText("Waiting for approval");
  await expect(rowWith("ask").getByRole("img", { name: "Waiting for you" })).toBeVisible();
  await expect(rows.getByRole("img", { name: "Waiting for you" })).toHaveCount(1);
  await page.getByTestId("approval-card").getByRole("button", { name: "Approve" }).click();
  // Answering it clears the mark: nothing is waiting any more.
  await expect(rows.getByRole("img", { name: "Waiting for you" })).toHaveCount(0);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });

  // A run that ended in error marks the last chapter, and offers exactly one Retry for the whole transcript.
  await sendAndWait(page, "fail");
  await expect(rowWith("fail").getByRole("img", { name: /^Stopped: / })).toBeVisible();
  const retry = page.getByRole("button", { name: "Retry: continue after the error" });
  await expect(retry).toHaveCount(1);
  await expect(retry).toHaveText("Retry");
  await expect(retry).toHaveAttribute("title", "Ask the agent to continue from where it stopped");
  await retry.click();
  await expect(page.getByTestId("user-prompt").last()).toHaveText("Continue from where you stopped.");
  // The new prompt makes a new chapter, so the stopped one loses its mark and the button goes with it.
  await expect(retry).toHaveCount(0);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await expect(rowWith("fail").locator(".chapter-mark")).toHaveCount(0);

  // A run the user stopped wears the hollow ring, and never the Retry: nothing failed.
  await send(page, "slow");
  const stop = page.getByRole("button", { name: "Stop the agent" });
  await expect(stop).toBeVisible();
  await stop.click();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 20_000 });
  await expect(rowWith("slow").getByRole("img", { name: "Stopped" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Retry: continue after the error" })).toHaveCount(0);

  // Carrying on is a later prompt: the stop's mark goes away with it.
  await sendAndWait(page, "carry on then");
  await expect(rowWith("slow").locator(".chapter-mark")).toHaveCount(0);
});

test("compare view keeps the current model and says only real capabilities", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("model-picker").click();
  const catalogueCount = await page.locator(".model-option").count();
  await page.getByRole("button", { name: "Compare models", exact: true }).click();
  expect(catalogueCount).toBeGreaterThan(0);
  await expect(page.locator(".model-option.is-compare")).toHaveCount(catalogueCount);
  await expect(page.locator(".model-option.is-compare", { hasText: "Fake Echo" })).toContainText("Vision");
  // This server has no settings folder to keep favorites in, so the compare rows offer no star (settings.spec.ts saves them).
  await expect(page.getByRole("button", { name: /^Favorite / })).toHaveCount(0);
  const current = await page.getByTestId("model-picker").getAttribute("aria-label");
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("model-picker")).toHaveAttribute("aria-label", current ?? "");
  await page.getByTestId("model-picker").click();
  if (await page.getByRole("button", { name: "Compare models", exact: true }).getAttribute("aria-pressed") !== "true") {
    await page.getByRole("button", { name: "Compare models", exact: true }).click();
  }
  await expect(page.getByRole("button", { name: "Compare models", exact: true })).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("combobox", { name: "Search models" }).fill("gpt55");
  await expect(page.locator(".model-option.is-compare")).toHaveCount(2);
  await expect(page.locator(".model-option.is-compare").first()).toContainText("GPT-5.5");
  await page.getByRole("combobox", { name: "Search models" }).press("Enter");
  await expect(page.getByTestId("model-picker")).toContainText("GPT-5.5");
});

test("compare draws the scored models by price, and its dots and its rows are one list", async ({ page }) => {
  // The setting is off here, so the server answers no scores: these stand in for the catalogue's.
  await page.route("**/api/model-scores", (route) => route.fulfill({ json: { enabled: true, models: [
    { key: "gpt-5-5", name: "GPT-5.5", score: 60, price: 11.25 },
    { key: "gpt-5-5-mini", name: "GPT-5.5 Mini", score: 40, price: 2 },
    { key: "glm-5-3-flash", name: "GLM-5.3-Flash", score: 45, price: 0.2 },
  ] } }));
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("model-picker").click();
  await page.getByRole("button", { name: "Compare models", exact: true }).click();
  const chart = page.getByRole("img", { name: "3 models by score and price. Best at their price: GLM-5.3-Flash, GPT-5.5" });
  await expect(chart).toBeVisible();
  const row = (name: string) => page.getByRole("option", { name });
  await expect(row("GLM-5.3-Flash")).toContainText("Score 45 · $0.2 per 1M");
  await expect(row("Fake Slow")).not.toContainText("Score");
  const box = page.getByTestId("model-frontier");
  // Dearest is rightmost: the pointer beside its dot puts the highlight on its row, and a press picks it.
  // The panel opens on its list's own spring, so the dot is looked for until it has come to rest.
  const dearest = page.locator(".frontier-dot.is-best .frontier-mark").last();
  await expect(async () => {
    const dot = (await dearest.boundingBox())!;
    await page.mouse.move(dot.x + dot.width / 2 - 6, dot.y + dot.height / 2 + 4);
    await expect(page.getByRole("combobox", { name: "Search models" })).toHaveAttribute("aria-activedescendant", (await row("GPT-5.5").first().getAttribute("id"))!, { timeout: 300 });
    expect(await dearest.boundingBox()).toEqual(dot);
  }).toPass({ timeout: 8_000 });
  expect((await box.boundingBox())?.height).toBe(156);
  await expect(box.locator(".frontier-tip")).toHaveText("GPT-5.560 · $11");
  await page.mouse.down();
  await page.mouse.up();
  await expect(page.getByTestId("model-picker")).toContainText("GPT-5.5");
  // A search leaves one scored model, which compares with nothing: the chart goes and the list stays.
  await page.getByTestId("model-picker").click();
  if (await page.getByRole("button", { name: "Compare models", exact: true }).getAttribute("aria-pressed") !== "true") await page.getByRole("button", { name: "Compare models", exact: true }).click();
  await expect(chart).toBeVisible();
  await page.getByRole("combobox", { name: "Search models" }).fill("glm");
  await expect(page.getByTestId("model-frontier")).toHaveCount(0);
  await expect(row("GLM-5.3-Flash")).toBeVisible();
});

test.describe("phone chapters", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  test("the chapters card in the Active work sheet jumps and returns to the latest answer", async ({ page }) => {
    await signInAndOpen(page);
    await openChat(page);
    await sendAndWait(page, "first phone chapter");
    await sendAndWait(page, "second phone chapter");
    await page.getByRole("button", { name: "Expand chat context", exact: true }).click();
    const sheet = page.getByRole("dialog", { name: "Active chat context" });
    await expect(sheet).toBeVisible();
    // The same card the desktop rail draws, in the sheet's own stack, with one row per prompt.
    const card = sheet.locator(".context-section-chapters");
    await expect(card.getByRole("heading", { name: "Chapters" })).toBeVisible();
    await expect(card.locator(".context-row")).toHaveCount(3);
    // One chapter is in view, and it is the row a thumb gets: the sheet never folds the outline away.
    await expect(card.locator('.context-row[aria-current="true"]')).toHaveCount(1);
    // A thumb gets the taller row, and the whole row is the target.
    const row = card.locator(".context-row").first();
    expect((await row.boundingBox())?.height ?? 0).toBeGreaterThanOrEqual(44);
    await row.click();
    await expect(sheet).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Jump to latest", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Jump to latest", exact: true }).click();
    await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
  });
});

test.describe("jump to latest on touch", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  test("the circular arrow stays reachable without hover", async ({ page }) => {
    await signInAndOpen(page);
    await openChat(page);
    await sendAndWait(page, "first phone chapter");
    await sendAndWait(page, "slow sticky second phone chapter");
    await page.getByRole("button", { name: "Expand chat context", exact: true }).click();
    const sheet = page.getByRole("dialog", { name: "Active chat context" });
    await sheet.locator(".context-section-chapters .context-row").last().click();
    const jump = page.getByRole("button", { name: "Jump to latest", exact: true });
    await expect(jump).toBeAttached();
    await expect(jump).toHaveCSS("opacity", "1");
    await expect(jump).toHaveCSS("border-radius", "999px");
    await expect(jump).toHaveText("");
    await jump.tap();
    await expect(jump).toBeHidden();
  });
});


test("context detail and usage projector state what was measured and what is a projection", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await page.getByTestId("context-ring").click();
  await page.getByTestId("usage-more").click();
  const detail = page.getByRole("dialog", { name: "Context, usage, and timing" });
  // The facts are a <dl>: the term and the definition are two nodes, so check each rather than inventing a colon.
  const facts = detail.locator(".context-insight-facts");
  await expect(facts.locator("dt", { hasText: "Cache" })).toHaveText("Cache");
  await expect(facts.locator("dd").first()).toHaveText("No live expiry");
  await expect(facts).toContainText("not parent-versus-agent session totals");
  await page.keyboard.press("Escape");
  await showSidebar(page);
  await page.getByRole("button", { name: "Usage", exact: true }).click();
  const usage = page.getByRole("dialog", { name: "Usage", exact: true });
  await expect(usage.locator(".usage-runway")).toContainText("At least 3 recent active days");
  await expect(usage.locator(".usage-runway")).toContainText("No costs or limits are inferred from model names");
});

test("Work recap evidence rows sit on the card, carry severity on their mark, and still recall their call", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  // A long answer first, so recalling an evidence row has to scroll to reach it.
  await sendAndWait(page, "longcode");
  // A passing check, a failing check and a failed call in one turn (the fake's own summaries).
  await sendAndWait(page, "ticking testrun toolfail edit");
  const recap = await openIsland(page, "Recap");
  const rows = recap.locator(".work-evidence");
  const failed = recap.locator(".work-evidence.is-test.is-failed");
  const passed = recap.locator(".work-evidence.is-test:not(.is-failed)");
  await expect(passed).toHaveCount(1);
  // A failed call is not an Issue: the agent reads the error and corrects it, so its own row is the record.
  await expect(recap.getByRole("button", { name: "Issue: Error: port 4791 is already in use" })).toHaveCount(0);
  await expect(recap.locator(".work-evidence.is-error")).toHaveCount(0);
  // The failed check names the failing test after its totals, so the row says what broke and not only that something did.
  await expect(failed.locator(".stack-text")).toContainText("1 passed · 1 failed · keeps the order of two lists");
  // The failed check states its own failure: an Issue row for it only repeated the same sentence.
  await expect(recap.getByRole("button", { name: /^Issue: keeps the order of two lists/ })).toHaveCount(0);
  // The kind is the row's own accessible word, not a column of labels repeated under the count.
  await expect(recap.locator(".stack-kind")).toHaveCount(0);
  // A row's name holds its kind word and the whole of the words it shows, counts included.
  await expect(rows.first()).toHaveAccessibleName(`File: ${(await rows.first().locator(".stack-text").innerText()).trim()}`);
  // A failed check differs from a passed one by its mark's colour alone (WCAG 1.4.1), so its name says so, and
  // both names keep the `+N −M` / "passed · failed" totals the visible text shows.
  await expect(failed).toHaveAccessibleName(`Check failed: ${(await failed.locator(".stack-text").innerText()).trim()}`);
  await expect(passed).toHaveAccessibleName(`Check: ${(await passed.locator(".stack-text").innerText()).trim()}`);
  const inset = () => rows.first().evaluate((el) => {
    const text = el.querySelector(".stack-text");
    return text ? text.getBoundingClientRect().left - el.getBoundingClientRect().left : -1;
  });
  // Polled: the island's panel can still be a hair over its size when the row is first there.
  // 34px is where every island row's title starts (DESIGN.md, "Rows of the status island").
  await expect.poll(async () => Math.round(await inset())).toBe(34);

  for (const scheme of ["dark", "light"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await page.mouse.move(2, 2);
    // No slab: a transparent face of its own, not Chromium's ButtonFace.
    const rest = await rows.evaluateAll((els) => els.map((el) => `${getComputedStyle(el).backgroundColor} ${getComputedStyle(el).appearance}`));
    expect(rest).toEqual(rest.map(() => "rgba(0, 0, 0, 0) none"));
    // Hover replaces that face with the one hover token, never a wash over a browser face.
    await failed.hover();
    await expect(failed).toHaveCSS("background-color", await tokenColor(page, "--hover"));
    await expect(failed).toHaveCSS("background-image", "none");
    await page.mouse.move(2, 2);
    // Severity is the mark's, in this scheme's own token.
    await expect(failed.locator(".stack-icon")).toHaveCSS("color", await tokenColor(page, "--danger"));
    await expect(failed.locator(".stack-icon svg")).toBeVisible();
    await expect(passed.locator(".stack-icon")).toHaveCSS("color", await tokenColor(page, "--ok"));
    // The message is legible on the card it sits on, in either scheme.
    for (const row of [failed, passed]) {
      const colour = await row.locator(".stack-text").evaluate((el) => getComputedStyle(el).color);
      expect(contrastRatio(colour, await backgroundBehind(row))).toBeGreaterThanOrEqual(4.5);
    }
  }
  // A click recalls the call itself: its row unfolds and comes into view up the transcript.
  await failed.click();
  await expect(page.locator("[data-tool-id]").filter({ hasText: "keeps the order of two lists" }).first()).toBeInViewport();
});

test("Work recap keeps amber on the asking dot and its message in the text token", async ({ page }) => {
  await signInAndOpen(page);
  await openChat(page);
  await send(page, "quiz please");
  await expect(page.getByTestId("approval-card")).toBeVisible();
  const recap = await openIsland(page, "Recap");
  const waiting = recap.getByRole("button", { name: /^Needs you: / });
  await expect(waiting).toBeVisible();
  const dot = waiting.locator(".session-asking-dot");
  await expect(dot).toBeVisible();
  expect(Math.round((await dot.boundingBox())?.width ?? 0)).toBe(7);
  for (const scheme of ["dark", "light"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await expect(dot).toHaveCSS("background-color", await tokenColor(page, "--warn"));
    const message = waiting.locator(".stack-text");
    await expect(message).toHaveCSS("color", await tokenColor(page, "--text-2"));
    expect(contrastRatio(await message.evaluate((el) => getComputedStyle(el).color), await backgroundBehind(waiting))).toBeGreaterThanOrEqual(4.5);
  }
  // Leave no question open behind the test.
  await page.getByTestId("approval-card").getByRole("button", { name: "Dismiss" }).click();
  await expect(page.getByTestId("chat-status")).toHaveText("Idle", { timeout: 15_000 });
});

/** A CSS custom property as this page resolves it, read off a probe rather than the UI. */
function tokenColor(page: Page, name: string): Promise<string> {
  return page.evaluate((property) => {
    const probe = document.createElement("span");
    probe.style.backgroundColor = `var(${property})`;
    document.body.append(probe);
    const value = getComputedStyle(probe).backgroundColor;
    probe.remove();
    return value;
  }, name);
}

/** A computed colour's channels: rgb()/rgba() at 0–255, color(srgb …)'s floats at 0–1 scaled to match. */
function channels(value: string): [number, number, number, number] {
  const n = (value.match(/-?[\d.]+(?:e-?\d+)?/g) ?? []).map(Number);
  const scale = value.startsWith("color(") ? 255 : 1;
  return [(n[0] ?? 0) * scale, (n[1] ?? 0) * scale, (n[2] ?? 0) * scale, n[3] ?? 1];
}

function luminance([r, g, b]: readonly [number, number, number]): number {
  const linear = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

/** WCAG 2 contrast between a text colour (composited onto its background by its own alpha) and that background. */
function contrastRatio(text: string, background: readonly [number, number, number]): number {
  const [r, g, b, a] = channels(text);
  const over: [number, number, number] = [r * a + background[0] * (1 - a), g * a + background[1] * (1 - a), b * a + background[2] * (1 - a)];
  const [light, dark] = [luminance(over), luminance(background)].sort((x, y) => y - x) as [number, number];
  return (light + 0.05) / (dark + 0.05);
}

/** The colour behind a row: every non-transparent ancestor composited in, not only the nearest one. */
async function backgroundBehind(row: Locator): Promise<[number, number, number]> {
  const layers = (await row.evaluate((el) => {
    const found: string[] = [];
    for (let node: Element | null = el; node; node = node.parentElement) found.push(getComputedStyle(node).backgroundColor);
    return found;
  })).map(channels).filter((layer) => layer[3] > 0);
  const floor = layers.findIndex((layer) => layer[3] >= 1);
  const base: [number, number, number] = floor < 0 ? [255, 255, 255] : [layers[floor]?.[0] ?? 255, layers[floor]?.[1] ?? 255, layers[floor]?.[2] ?? 255];
  for (let i = (floor < 0 ? layers.length : floor) - 1; i >= 0; i--) {
    const layer = layers[i] as [number, number, number, number];
    const a = layer[3];
    base[0] = layer[0] * a + base[0] * (1 - a);
    base[1] = layer[1] * a + base[1] * (1 - a);
    base[2] = layer[2] * a + base[2] * (1 - a);
  }
  return base;
}
