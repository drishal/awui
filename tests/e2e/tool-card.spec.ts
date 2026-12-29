import { expect, test, type Locator } from "@playwright/test";
import { newChat, send, sendAndWait, signInAndOpen } from "./helpers.js";

// The tool card: a run of calls as one card with a header, sentence rows, facts, and a status column.

test("a run of calls is one card: a header that counts and stacks the kinds, a sentence and a mark per row", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "showcase");
  const toggle = page.getByTestId("process-toggle").last();
  await expect(toggle).toContainText("Used 8 tools");
  // More kinds of tool than the stack draws: the rest are counted.
  const stack = toggle.getByTestId("kind-stack");
  await expect(stack.locator(".kind-chip")).toHaveCount(4);
  await expect(stack.locator(".kind-more")).toHaveText("+5");
  await toggle.click();
  const rows = page.getByTestId("tool-row");
  await expect(rows).toHaveCount(8);
  // The glyph is 14px on the row's centre line; the head button around it is the row's whole width.
  expect((await rows.first().locator(".tool-chevron").boundingBox())!.width).toBe(14);
  // Back-to-back plan updates fold into one row: the newest checklist, not a second copy.
  await expect(rows.filter({ hasText: "Updated the plan" })).toHaveCount(1);
  await expect(rows.filter({ hasText: "Updated the plan" }).locator(".tool-chevron")).toBeVisible();
  await expect(rows.first().locator(".tool-sentence")).toHaveText("Edited src/server.ts");
  await expect(page.locator('[data-tool="bash"] .tool-sentence')).toHaveText("Ran npm test -- --run tool-diff");
  await expect(page.locator('[data-tool="bash"] .tool-fact')).toHaveText("5 passed");
  await expect(page.locator('[data-tool="grep"] .tool-fact')).toHaveText("2 results in 2 files");
  await expect(page.locator('[data-tool="web_fetch"] .tool-sentence')).toHaveText("Fetched example.com/docs/listen");
  // A settled call that worked draws no mark of its own (the card's header carries the run's check): its status
  // slot stays, so the rows keep one column, but nothing is drawn in it, and the chevron is the row's end.
  await expect(rows.locator(".tool-status svg")).toHaveCount(0);
  await expect(rows.locator(".tool-chevron")).toHaveCount(8);
  await expect(page.locator('[data-tool="grep"] .tool-head')).toHaveAccessibleName("Searched for listen\\( in src, 2 results in 2 files, done");
});

test("a skill call names the module and opens its instructions, not raw input JSON", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "skillcall");
  const row = page.getByTestId("tool-row").last();
  await expect(row).toHaveAttribute("data-tool", "skill");
  await expect(row).toHaveAttribute("data-category", "read");
  const toggle = row.getByRole("button", { name: /Loaded skill dsh-doc/ });
  await toggle.click();
  await expect(row.getByText("Skill content", { exact: true })).toBeVisible();
  await expect(row.locator(".io-text")).toContainText('<skill_content name="dsh-doc">');
  await expect(row.locator(".io-text")).toContainText("Instructions");
  await expect(row.locator(".io-label")).not.toContainText("Input");
});

test("the last call ends the card: no gutter or fade under it, and its opened tile takes the card's corners", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await page.getByTestId("model-picker").click();
  await page.getByRole("combobox", { name: "Search models" }).fill("slow");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("model-picker")).toHaveAccessibleName("Model: Fake Slow");
  await send(page, "toolchain");
  await expect(page.locator(".process-card.is-live .tool-row")).toHaveCount(3);
  const card = page.locator(".process-card.is-live");
  await expect(card.getByTestId("process-toggle")).toHaveAttribute("aria-expanded", "true");
  await expect(card.locator(":scope > .collapse.is-settled")).toBeVisible();
  const body = card.locator(".process-body");
  const rows = body.locator(":scope > .tool-row");
  const last = rows.last();
  const middle = rows.nth(1);
  const lastTile = last.locator(":scope > .tool-line");
  // The gap between the body's foot and its last row: 0 when the tail is flush with the card's edge.
  const tailGap = () => body.evaluate((el) => el.getBoundingClientRect().bottom - el.lastElementChild!.getBoundingClientRect().bottom);
  // The gap under the opened tile: 0 when the tile reaches the card's own bottom edge.
  const tileGap = async () => {
    const [cardBox, tileBox] = await Promise.all([card.boundingBox(), lastTile.boundingBox()]);
    return cardBox!.y + cardBox!.height - (tileBox!.y + tileBox!.height);
  };

  // Shut, the tail sits on the card's foot: its own row padding is all the room there is.
  await expect(last).toBeVisible();
  await expect(last).not.toHaveClass(/is-open/);
  await expect(body).toHaveCSS("padding-bottom", "0px");
  await expect(body).toHaveCSS("mask-image", "none");
  await expect.poll(tailGap).toBeLessThan(0.1);

  // Opened, the tile runs to the foot and takes the card's own bottom corners: the card's fill must not show as a
  // gutter under it, and the fade must not eat its last lines. Past the grow, so the tile is its own height.
  await last.locator(".tool-head").click();
  await expect(last).toHaveClass(/is-open/);
  await expect(body).toHaveCSS("padding-bottom", "0px");
  await expect(body).toHaveCSS("mask-image", "none");
  const cardRadius = await card.evaluate((el) => getComputedStyle(el).borderBottomLeftRadius);
  await expect(lastTile).toHaveCSS("border-bottom-left-radius", cardRadius);
  await expect(lastTile).toHaveCSS("border-bottom-right-radius", cardRadius);
  await expect.poll(tileGap).toBeLessThan(0.1);
  // The card's hairline is drawn over its rows, so the tile that now fills the foot cannot swallow the card's
  // outline: it keeps the card's radius and takes no pointer, so the row under the edge still clicks.
  const ring = await card.evaluate((el) => {
    const after = getComputedStyle(el, "::after");
    const probe = document.createElement("span");
    // Out of flow, so the probe reads the card's own --hairline without moving a row; the card's edge, then the rim.
    probe.style.position = "absolute";
    probe.style.boxShadow = "inset 0 0 0 1px var(--hairline), var(--glass-rim)";
    el.append(probe);
    const hairline = getComputedStyle(probe).boxShadow;
    probe.remove();
    return { shadow: after.boxShadow, hairline, pointer: after.pointerEvents, radius: after.borderBottomLeftRadius };
  });
  expect(ring.shadow).toBe(ring.hairline);
  expect(ring.shadow).not.toBe("none");
  expect(ring.pointer).toBe("none");
  expect(ring.radius).toBe(cardRadius);

  // A middle row opened, the tail still shut: the comparison case keeps the flat foot, so a middle tile never
  // brings the gutter or the fade back.
  await last.locator(".tool-head").click();
  await expect(last).not.toHaveClass(/is-open/);
  await middle.locator(".tool-head").click();
  await expect(middle).toHaveClass(/is-open/);
  await expect(body).toHaveCSS("padding-bottom", "0px");
  await expect(body).toHaveCSS("mask-image", "none");
  await expect.poll(tailGap).toBeLessThan(0.1);
});

test("a collapsed last thought sits flush with the card's foot, and opening it brings the gutter back", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "tailthought");
  // Live, the card's tail is the thought between calls, already folded: no gutter, no fade under it.
  const live = page.locator(".process-card.is-live");
  const liveBody = live.locator(".process-body");
  const liveTail = live.locator(".process-step").getByTestId("thought-row");
  await expect(liveTail).toBeVisible();
  await expect(liveTail.locator(".drow-head")).toHaveAttribute("aria-expanded", "false");
  await expect(liveBody).toHaveCSS("padding-bottom", "0px");
  await expect(liveBody).toHaveCSS("mask-image", "none");
  await expect.poll(() => liveBody.evaluate((el) => el.getBoundingClientRect().bottom - el.lastElementChild!.getBoundingClientRect().bottom)).toBeLessThan(0.1);

  // Settled, the answer's own thought is the tail — a direct row now, folded as well.
  await sendAndWait(page, "next turn");
  const card = page.locator(".process-card").first();
  const body = card.locator(".process-body");
  const tail = body.locator(":scope > .drow").last();
  await expect(tail).toBeVisible();
  await expect(tail).not.toHaveClass(/is-open/);
  await expect(body).toHaveCSS("padding-bottom", "0px");
  await expect(body).toHaveCSS("mask-image", "none");
  await expect.poll(() => body.evaluate((el) => el.getBoundingClientRect().bottom - el.lastElementChild!.getBoundingClientRect().bottom)).toBeLessThan(0.1);

  // Opening it restores the room: the fade sits in the padding, never on the row's glyphs.
  await tail.locator(".drow-head").click();
  await expect(body).toHaveCSS("padding-bottom", "12px");
  expect(await body.evaluate((el) => getComputedStyle(el).maskImage)).toContain("16px");
  // And folding it again zeroes the gutter once more.
  await tail.locator(".drow-head").click();
  await expect(body).toHaveCSS("padding-bottom", "0px");
  await expect(body).toHaveCSS("mask-image", "none");
});

test("a streaming thought shares every row's icon column, live and folded", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await page.getByTestId("model-picker").click();
  await page.getByRole("combobox", { name: "Search models" }).fill("slow");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("model-picker")).toHaveAccessibleName("Model: Fake Slow");
  await send(page, "slowthought");
  const thought = page.getByTestId("thought-row").filter({ hasText: "Thinking" });
  await expect(thought).toBeVisible();
  await expect(thought.locator(".collapse.is-settled")).toBeVisible();
  const card = page.locator(".process-card.is-live");
  // The live thought sits in a process-step wrapper; its icon must share the column the settled
  // direct row and every tool row use (13px into the card), not ride a full-bleed box of its own.
  // The tool's kind-chip is centred in its 20px slot, so the glyph columns are compared by centre, not left edge.
  const iconCentres = () => Promise.all([
    card.getByTestId("thought-row").locator(".drow-icon").first().evaluate((el) => {
      const box = el.getBoundingClientRect();
      return box.left - el.closest(".process-card")!.getBoundingClientRect().left + box.width / 2;
    }),
    card.getByTestId("tool-row").first().locator(".kind-chip, .drow-icon").first().evaluate((el) => {
      const box = el.getBoundingClientRect();
      return box.left - el.closest(".process-card")!.getBoundingClientRect().left + box.width / 2;
    }),
  ]).then(([thought, tool]) => ({ thought: thought!, tool: tool! }));
  await expect.poll(async () => {
    const centres = await iconCentres();
    return Math.abs(centres.thought - centres.tool);
  }).toBeLessThan(1);
  const liveThoughtCentre = (await iconCentres()).thought;
  await sendAndWait(page, "next turn");
  // Settled, the thought is a direct row in the folded card: its glyph must sit in the same column it
  // streamed in (and the same column every tool row uses), wrapper or no wrapper.
  const centreOf = (row: Locator) =>
    row.locator(".drow-icon, .kind-chip").first().evaluate((el) => {
      const box = el.getBoundingClientRect();
      return box.left - el.closest(".process-card")!.getBoundingClientRect().left + box.width / 2;
    });
  const finalThoughtCentre = await centreOf(page.getByTestId("thought-row").filter({ has: page.getByText("Looking for the card's", { exact: false }) }).last());
  const finalToolCentre = await centreOf(page.getByTestId("tool-row").last());
  expect(Math.abs(finalThoughtCentre - finalToolCentre)).toBeLessThan(1);
  expect(Math.abs(finalThoughtCentre - liveThoughtCentre)).toBeLessThan(1);
});

test("a test run's summary is read from its output: the counts and the failing test", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // One call is its own card: its row is in view without opening anything.
  await sendAndWait(page, "testrun");
  const row = page.locator('[data-tool="bash"]');
  await expect(row.locator(".tool-fact")).toHaveText("1 passed · 1 failed");
  await expect(row).toHaveAttribute("data-outcome", "fail");
  await expect(row.locator(".tool-fact .is-failed")).toHaveText("1 failed");
  // "1 failed" is a fact in the failed call's own muted ink, not the danger colour: the agent reads it and goes on.
  const failureColour = await row.locator(".tool-fact .is-failed").evaluate(el => {
    const probe = (name: string) => {
      const span = document.createElement("span");
      span.style.color = `var(${name})`;
      el.append(span);
      const colour = getComputedStyle(span).color;
      span.remove();
      return colour;
    };
    return { fact: getComputedStyle(el).color, failInk: probe("--tool-fail-ink"), danger: probe("--danger") };
  });
  expect(failureColour.fact).toBe(failureColour.failInk);
  expect(failureColour.fact).not.toBe(failureColour.danger);
  await expect(row.getByTestId("tool-error")).toHaveText("keeps the order of two lists");
  // The counts already say "1 failed", so the row does not repeat it as a word.
  await expect(row.locator(".tool-outcome")).toHaveCount(0);
});

test("an opened call is one tile: the sentence keeps its verb and facts, the body says the command and the reason once", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "testrun");
  const row = page.locator('[data-tool="bash"]');
  const head = row.locator(".tool-head");
  const factBefore = await head.locator(".tool-facts").boundingBox();
  await expect(head.locator(".tool-target")).toBeVisible();
  await expect(row.getByTestId("tool-error")).toBeVisible();
  await head.click();
  const factAfter = await head.locator(".tool-facts").boundingBox();
  // The target and error leave visibly, but their reserved boxes do not move the remaining facts.
  expect(Math.abs(factBefore!.x - factAfter!.x)).toBeLessThan(1);
  expect(Math.abs(factBefore!.width - factAfter!.width)).toBeLessThan(1);
  // The whole command is in the body, so the sentence leaves it out; the failing test is in the output.
  await expect(row.locator(".term-command")).toBeVisible();
  await expect(head.locator(".tool-target")).toBeHidden();
  await expect(head.locator(".tool-verb")).toHaveText("Ran");
  await expect(head.locator(".tool-fact")).toHaveText("1 passed · 1 failed");
  await expect(row.getByTestId("tool-error")).toBeHidden();
  // The button still names the whole call.
  await expect(head).toHaveAccessibleName(/^Ran npm test/);
  // Shut again, the sentence says it all.
  await head.click();
  await expect(head.locator(".tool-target")).toBeVisible();
  await expect(row.getByTestId("tool-error")).toBeVisible();
});

test("thinking shaped like narration folds as a Thought, and its wide line scrolls inside the card once opened", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // Two calls with thinking between that has a list, bold, and a code line far wider than the column: still a thought.
  await sendAndWait(page, "widethought");
  const card = page.locator(".process-card").last();
  const toggle = card.getByTestId("process-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  await expect(card.locator(".process-text")).toHaveCount(0);
  const thought = card.getByTestId("thought-row").filter({ hasText: "Key findings:" });
  await expect(thought).toHaveCount(1);
  const body = thought.locator(".thought-body");
  await expect(body).toBeHidden();
  await thought.getByRole("button").first().click();
  await expect(body).toBeVisible();
  // A thought opens the way its card does: the spring unfurl, not the plain grid-row grow.
  await expect(thought.locator(".collapse")).toHaveClass(/is-unfurl/);
  // Settled (the card's fold and the thought's both), the bodies stop clipping; the thought's column must still be the card's.
  await expect(card.locator(":scope > .collapse.is-unfurl.is-settled")).toHaveCount(1);
  await expect(thought.locator(".collapse.is-settled")).toHaveCount(1);
  const mask = await card.locator(".process-body").evaluate((el) => ({ image: getComputedStyle(el).maskImage, padding: getComputedStyle(el).paddingBottom }));
  // The card's tail is the answer's own thought, still folded, so the body has no gutter under it.
  expect(mask.image).toBe("none");
  expect(mask.padding).toBe("0px");
  // Open that tail thought: an open body gets the room again (the fade must sit in the padding, not the glyphs).
  await card.locator(".process-body > .drow").last().locator(".drow-head").click();
  const openMask = await card.locator(".process-body").evaluate((el) => ({ image: getComputedStyle(el).maskImage, padding: getComputedStyle(el).paddingBottom }));
  expect(openMask.image).toContain("16px");
  expect(openMask.padding).toBe("12px");
  const [cardWidth, bodyWidth] = await Promise.all([card.evaluate((el) => el.clientWidth), body.evaluate((el) => el.getBoundingClientRect().width)]);
  expect(bodyWidth).toBeLessThanOrEqual(cardWidth);
  // Bold technical words become text, identifiers get their own code styling, and numbered findings stay a real list.
  await expect(body.locator("strong").first()).toHaveText("USB interface");
  await expect(body.locator("p").first()).not.toContainText("**");
  await expect(body.locator("ol > li")).toHaveCount(2);
  expect(await body.locator("pre").evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
  const code = body.locator("pre");
  await code.evaluate((el) => { el.scrollLeft = el.scrollWidth; });
  expect(await code.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0);
  expect(await body.locator("pre").evaluate((el) => el.clientWidth)).toBeLessThanOrEqual(bodyWidth);
  await expect(body.locator(".code-block .code-head")).toBeVisible();
  await expect(body.getByRole("button", { name: "Run in the project folder" })).toHaveCount(0);
  // The paragraph gap reads as a paragraph gap, not several extra blank lines.
  const bodyLayout = await body.evaluate((el) => ({ left: el.getBoundingClientRect().left, textLeft: el.querySelector("li")?.getBoundingClientRect().left }));
  const label = await thought.locator(".drow-title").boundingBox();
  expect(Math.abs(label!.x - bodyLayout.left)).toBeLessThanOrEqual(1);
  expect(bodyLayout.textLeft ?? 0).toBeGreaterThan(bodyLayout.left);
});

test("a thought's code block names a language it has, and one with no language has no header band at all", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // One thought with a labelled fence and an unlabeled one (fake.ts, "labeledthought").
  await sendAndWait(page, "labeledthought");
  const card = page.locator(".process-card").last();
  const toggle = card.getByTestId("process-toggle");
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  const thought = card.getByTestId("thought-row").filter({ hasText: "Comparing the two definitions:" });
  const body = thought.locator(".thought-body");
  await expect(body).toBeHidden();
  await thought.getByRole("button").first().click();
  await expect(body).toBeVisible();
  // The row opens on a spring: measure its resting layout, not a frame of the overshoot.
  await expect(thought.locator(":scope > .collapse")).toHaveClass(/is-settled/);
  const blocks = body.locator(".code-block");
  await expect(blocks).toHaveCount(2);
  const [labeled, bare] = [blocks.nth(0), blocks.nth(1)];

  // A labelled block keeps its slim header, and the header names the language: no blank strip above the code.
  await expect(labeled).not.toHaveClass(/is-bare/);
  await expect(labeled.locator(".code-lang")).toBeVisible();
  await expect(labeled.locator(".code-lang")).toHaveText("Nix");
  const [labeledBox, head, labeledPre] = [await labeled.boundingBox(), await labeled.locator(".code-head").boundingBox(), await labeled.locator("pre").boundingBox()];
  expect(head!.height).toBeGreaterThanOrEqual(24);
  // Header and body are one card: the body starts where the header ends, and both end together.
  expect(Math.abs(labeledPre!.y - (head!.y + head!.height))).toBeLessThan(1);
  expect(Math.abs(labeledPre!.y + labeledPre!.height - (labeledBox!.y + labeledBox!.height))).toBeLessThan(1);

  // No language, no header: the code starts at the block's own top and the body is one rounded box.
  await expect(bare).toHaveClass(/is-bare/);
  const [bareBox, barePre] = [await bare.boundingBox(), await bare.locator("pre").boundingBox()];
  expect(Math.abs(barePre!.y - bareBox!.y)).toBeLessThan(1);
  const radii = await bare.locator("pre").evaluate((el) => { const s = getComputedStyle(el); return [s.borderTopLeftRadius, s.borderTopRightRadius, s.borderBottomLeftRadius, s.borderBottomRightRadius]; });
  expect(new Set(radii).size).toBe(1);
  // The head paints nothing over the code (only the actions' patch has the block's colour), and it is a corner
  // control rather than a second full-width bar.
  const headPaint = await bare.locator(".code-head").evaluate((el) => { const s = getComputedStyle(el); return { background: s.backgroundColor, border: s.borderTopWidth, minHeight: s.minHeight }; });
  expect(headPaint).toEqual({ background: "rgba(0, 0, 0, 0)", border: "0px", minHeight: "0px" });
  const bareHead = (await bare.locator(".code-head").boundingBox())!;
  expect(bareHead.width).toBeLessThan(bareBox!.width / 2);
  // One row of the copy buttons and their patch, not a header band (which would add its own padding around them).
    // Not a language band: exactly the code-action icon plus the floating capsule’s own border and padding.
    const buttonHeight = await bare.locator(".code-action.is-icon").first().evaluate(el => Number.parseFloat(getComputedStyle(el).height));
    const capsule = await bare.locator(".code-actions").evaluate(el => { const s = getComputedStyle(el); return [s.paddingTop, s.paddingBottom, s.borderTopWidth, s.borderBottomWidth].reduce((sum, value) => sum + Number.parseFloat(value), 0); });
    expect(bareHead.height).toBe(buttonHeight + capsule);
  const patch = await bare.locator(".code-actions").evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(patch).not.toBe("rgba(0, 0, 0, 0)");

  // Copy sits in that corner, stays in it while the pointer is on the block, and leaves no empty bar behind.
  await bare.hover();
  const copy = bare.getByRole("button", { name: "Copy code" });
  await expect(copy).toBeVisible();
  const copyBox = (await copy.boundingBox())!;
  expect(bareBox!.x + bareBox!.width - (copyBox.x + copyBox.width)).toBeLessThanOrEqual(8);
  expect(copyBox.y - bareBox!.y).toBeLessThanOrEqual(8);
  // A thought's column is narrow, so Wrap stays folded away there; the language is not.
  await expect(bare.getByRole("button", { name: "Wrap" })).toBeHidden();
});

test("a failed call keeps one muted mark: its card stays shut, with no tally and no Retry", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // Two calls, so the card has a header that could carry a tally.
  await sendAndWait(page, "tool toolfail");
  const toggle = page.getByTestId("process-toggle").last();
  // Settled, the card is shut like every other one: a failed call does not hold it open and has no tally of its own.
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByTestId("failed-tally")).toHaveCount(0);
  await expect(page.locator(".process-card.has-failed")).toHaveCount(0);
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  const row = page.locator('[data-tool="bash"]');
  await expect(row).toHaveAttribute("data-status", "error");
  await expect(row.locator(".tool-sentence")).toContainText("Couldn't run npm run e2e");
  await expect(row.getByTestId("tool-error")).toHaveText("Error: port 4791 is already in use");
  // One line: the reason shares the sentence's line, and the row is no taller than its head.
  const [sentenceBox, reasonBox] = [await row.locator(".tool-sentence").boundingBox(), await row.getByTestId("tool-error").boundingBox()];
  expect(reasonBox!.y).toBeLessThan(sentenceBox!.y + sentenceBox!.height);
  const [rowBox, headBox] = [await row.boundingBox(), await row.locator(".tool-head").boundingBox()];
  expect(rowBox!.height).toBeLessThanOrEqual(headBox!.height + 2);
  // One small mark at the row's end, in the rows' status column. The reason and the "exit 1" fact are words, so the
  // word "failed" is not repeated beside them.
  const mark = row.getByRole("img", { name: "failed" });
  await expect(mark).toBeVisible();
  const glyph = (await mark.locator("svg").boundingBox())!;
  expect(glyph.width).toBeLessThanOrEqual(12);
  expect(glyph.height).toBeLessThanOrEqual(12);
  await expect(row.locator(".tool-outcome")).toHaveCount(0);
  await expect(row.locator(".tool-fact")).toHaveText("exit 1");
  // No Retry on a call: a failed call is a step the agent corrects itself, never a request for the person.
  await expect(row.getByRole("button", { name: /retry/i })).toHaveCount(0);
  // The row wears no alarm of its own. The background is the plain row, and the mark and the fact share one muted ink.
  expect(await row.evaluate((el) => getComputedStyle(el).backgroundColor)).toBe("rgba(0, 0, 0, 0)");
  const [markInk, factInk] = await Promise.all([mark.evaluate((el) => getComputedStyle(el).color), row.locator(".tool-fact .tool-exit").evaluate((el) => getComputedStyle(el).color)]);
  expect(factInk).toBe(markInk);
  expect(await row.locator(".tool-fact .tool-exit").evaluate((el) => getComputedStyle(el).backgroundColor)).toBe("rgba(0, 0, 0, 0)");
  // The row's name carries the reason, since the name replaces the text inside it.
  await expect(row.locator(".tool-head")).toHaveAccessibleName(/Couldn't run npm run e2e, exit 1, Error: port 4791 is already in use,\s*(?:[^,]+, )?failed/);
});

test("find in chat opens a closed card that holds the match", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "showcase");
  const toggle = page.getByTestId("process-toggle").last();
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await page.locator(".chat-header h1").click();
  await page.keyboard.press("Control+KeyF");
  await page.getByRole("searchbox", { name: "Find in chat" }).fill("results in 2 files");
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator('[data-tool="grep"] .tool-fact')).toBeVisible();
});

test("a running call reads in the present tense with a spinner, then settles with its mark", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await page.getByRole("textbox", { name: "Message" }).fill("ticking");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  const row = page.locator('[data-tool="bash"]');
  await expect(row.locator(".tool-sentence")).toHaveText("Running npm test");
  await expect(row.locator('.tool-status[aria-label="running"] .spinner')).toHaveCount(1);
  await expect(row.locator(".kind-chip .spinner")).toHaveCount(0);
  await expect(row.locator('.tool-status[aria-label="running"]')).toBeVisible();
  await expect(row.locator(".tool-sentence")).toHaveText("Ran npm test", { timeout: 20_000 });
  // Settled, the spinner gives way to nothing: the call's outcome is the row's quiet end, and the card's header
  // marks the run.
  await expect(row.locator(".tool-status svg")).toHaveCount(0);
});

test("a successful call's lead glyph responds once when it settles, without opening the large result", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await page.evaluate(() => {
    const observer = new MutationObserver(() => {
      const row = document.querySelector<HTMLElement>('[data-tool="bash"]');
      const glyph = row?.querySelector<HTMLElement>(":scope > .tool-line .tool-head > .kind-chip");
      if (!glyph || row?.dataset.status === "running") return;
      const animations = glyph.getAnimations().filter((animation) => animation instanceof CSSAnimation && animation.animationName === "icon-in");
      if (animations.length !== 1) return;
      const animation = animations[0] as CSSAnimation;
      animation.pause();
      animation.currentTime = 40;
      const first = getComputedStyle(glyph);
      const samples = [{ t: 40, transform: first.transform, opacity: Number(first.opacity), duration: animation.effect?.getTiming().duration, iterations: animation.effect?.getTiming().iterations }];
      animation.currentTime = 160;
      const middle = getComputedStyle(glyph);
      samples.push({ t: 160, transform: middle.transform, opacity: Number(middle.opacity), duration: animation.effect?.getTiming().duration, iterations: animation.effect?.getTiming().iterations });
      animation.currentTime = 320;
      const last = getComputedStyle(glyph);
      const settled = { transform: last.transform, opacity: Number(last.opacity) };
      document.documentElement.dataset.motion6Samples = JSON.stringify({ samples, settled });
      animation.play();
      observer.disconnect();
    });
    observer.observe(document.body, { attributeFilter: ["data-status"], attributes: true, childList: true, subtree: true });
  });
  await send(page, "ticking");
  const row = page.locator('[data-tool="bash"]');
  await expect(row).toHaveAttribute("data-status", "running");
  await expect(row.locator(".tool-head")).toHaveAttribute("aria-expanded", "false");
  // The kind glyph is the thing the running state gives back. Measure its paint, not its 20px layout slot.
  const glyph = row.locator(".kind-chip");
  await expect.poll(async () => glyph.evaluate((el) => getComputedStyle(el).animationName), { timeout: 20_000 }).toBe("icon-in");
  const samples = await page.evaluate(() => JSON.parse(document.documentElement.dataset.motion6Samples ?? "null"));
  expect(samples).not.toBeNull();
  for (const sample of samples.samples) {
    expect(sample.transform).toContain("matrix(");
    expect(sample.transform).not.toBe("none");
    expect(sample.opacity).toBeGreaterThan(0);
    expect(sample.opacity).toBeLessThanOrEqual(1);
    if (sample.t === 40) expect(sample.opacity).toBeLessThan(1);
    expect(sample.duration).toBe(320);
    expect(sample.iterations).toBe(1);
  }
  expect(samples.settled).toEqual({ transform: "none", opacity: 1 });
  await expect(glyph).toHaveCSS("opacity", "1");
  await expect.poll(async () => glyph.evaluate((el) => el.getAnimations().length)).toBe(0);
  await expect(row.locator(".tool-head")).toHaveAttribute("aria-expanded", "false");
  await expect(row.locator(".tool-body")).toBeHidden();
  // The large raw result remains the reader's explicit choice. Open it once and prove its measured unfurl is unchanged.
  const head = row.locator(".tool-head");
  await head.click();
  await expect(head).toHaveAttribute("aria-expanded", "true");
  await expect(row.locator(".tool-body")).toBeVisible();
  await expect(row.locator(".tool-body")).toContainText("Tests  6 passed (6)");
  await head.click();
  await expect(head).toHaveAttribute("aria-expanded", "false");
});

test("a failed call in an earlier turn neither offers a control nor holds the fold open", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "toolfail");
  // No control anywhere for a failed call, in its own turn or after a later prompt.
  await expect(page.getByRole("button", { name: /^Ask the agent to retry/ })).toHaveCount(0);
  await send(page, "slow please");
  await expect(page.getByRole("button", { name: /^Ask the agent to retry/ })).toHaveCount(0);
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  test("the counts share a fitting sentence's line, and a failed row keeps the chevron's column", async ({ page }) => {
    await signInAndOpen(page);
    await page.keyboard.press("Escape");
    await newChat(page);
    await sendAndWait(page, "testrun toolfail");
    // Settled cards are shut (their bodies unmount after the shut): open the card before measuring its rows.
    const toggle = page.getByTestId("process-toggle").last();
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-expanded", "true");
    // Past the grow (motion.css), so the rows are their own height rather than the clip's.
    await page.waitForTimeout(400);
    // A settled run draws no header status at all: there is no tally to make room for one.
    await expect(toggle.getByTestId("process-status")).toHaveCount(0);
    expect(await toggle.locator(".process-label").evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    const row = page.locator('[data-tool="bash"]').first();
    const [sentence, facts] = [await row.locator(".tool-sentence").boundingBox(), await row.locator(".tool-facts").boundingBox()];
    // A sentence and its counts share one thumb's row when they fit instead of the counts wrapping below it.
    expect(await row.locator(".tool-sentence").evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    expect(facts!.y).toBeLessThan(sentence!.y + sentence!.height - 1);
    expect(facts!.y + facts!.height).toBeGreaterThan(sentence!.y);
    // The counts sit at the row's right edge rather than following the words.
    const head = await row.locator(".tool-head").boundingBox();
    expect(head!.height).toBeGreaterThanOrEqual(43);
    expect(facts!.x + facts!.width).toBeGreaterThan(sentence!.x + sentence!.width - 1);
    // The failed row's mark is one 12px glyph in the status column, not a finger-sized control: the whole head is
    // the row's target, so a failed call needs none of its own.
    const failed = page.locator('[data-status="error"]');
    const mark = failed.getByRole("img", { name: "failed" });
    await expect(mark).toBeVisible();
    const glyph = (await mark.locator("svg").boundingBox())!;
    expect(glyph.width).toBeLessThanOrEqual(12);
    expect(glyph.height).toBeLessThanOrEqual(12);
    // Both rows end with the chevron in one column; the failed one adds its mark in the slot before it.
    const [failedChevron, passedChevron] = [await failed.locator(".tool-chevron").boundingBox(), await row.locator(".tool-chevron").boundingBox()];
    expect(Math.abs(failedChevron!.x - passedChevron!.x)).toBeLessThan(1);
    const failedSlot = await failed.locator(".tool-status").boundingBox();
    expect(failedSlot!.x).toBeLessThan(failedChevron!.x);
    await expect(page.getByRole("button", { name: /^Retry: continue/ })).toHaveCount(0);
  });
});

test("the working label names what the agent is doing, then settles on Worked for", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // Two calls: a settled card of one call drops its header, and this checks the header's last word.
  await send(page, "tool ticking");
  const toggle = page.getByTestId("process-toggle").last();
  const phase = toggle.getByRole("status");
  await expect(phase).toHaveText("Running npm test");
  await expect(toggle).toHaveText(/Worked for \d+s · Used 2 tools/, { timeout: 20_000 });
  await expect(toggle.getByRole("status")).toHaveCount(0);
});

test("a card's body unfurls on the shared open spring, and a resumed thread opens still", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  // A turn of one call has no header and is always open, so the reopened thread has a body that could unfurl.
  await sendAndWait(page, "ticking");
  await sendAndWait(page, "showcase");
  // Opened from the server's record, the thread is drawn where it was: no body unfolds under the reader.
  await page.reload();
  await expect(page.getByTestId("process-toggle").last()).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator(".process-card.is-single > .collapse"), "the one-call turn is drawn open").toHaveCount(1);
  await expect.poll(() => page.evaluate(() => [...document.querySelectorAll(".collapse")].flatMap((el) => el.getAnimations()).length), "a resumed thread plays no unfurl").toBe(0);

  await page.getByTestId("process-toggle").last().click();
  // The grow is the popover's open spring (--dur-open on --spring), not a second curve of its own.
  // The grow is the measured height; the fold's own opacity fade is a separate, shorter transition.
  const grown = () =>
    page.evaluate(() => {
      for (const body of document.querySelectorAll<HTMLElement>(".collapse.is-unfurl")) {
        for (const animation of body.getAnimations()) {
          const effect = animation.effect as KeyframeEffect | null;
          const grows = effect?.getKeyframes().some((frame) => "height" in frame) ?? false;
          const value = effect?.getTiming();
          if (grows && value && typeof value.duration === "number") return { easing: String(value.easing), duration: value.duration };
        }
      }
      return null;
    });
  await expect.poll(grown, "the body's height is growing").not.toBeNull();
  const timing = (await grown()) as { easing: string; duration: number };
  expect(timing.duration, "the open token's clock (--dur-open)").toBe(380);
  // The spring is a damped oscillator sampled into a linear() easing; its 5.5% overshoot names it, and a
  // cubic-bezier (the old --ease-spring) could not carry that stop.
  expect(timing.easing, "the shared spring, not a bezier").toMatch(/^linear\(/);
  expect(timing.easing, "the spring's own overshoot").toContain("1.055 45.2%");
});

test.describe("reduced motion", () => {
  test.use({ reducedMotion: "reduce" });
  test("a settled mark and the card's chevron do not animate", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "tool ticking");
    await page.getByTestId("process-toggle").last().click();
    const animated = await page.locator(".tool-row .tool-status > svg, .process-chevron").evaluateAll((els) => els.map((el) => getComputedStyle(el).animationName + getComputedStyle(el).transitionDuration));
    for (const a of animated) expect(a).toMatch(/^none0s/);
  });

  test("a card's body is there at its final height with no travel", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "showcase");
    await page.getByTestId("process-toggle").last().click();
    const body = page.locator(".collapse.is-unfurl").last();
    await expect(body).toHaveClass(/is-open/);
    // Nothing is animated: the rows' transition is off, and the measured grow never starts.
    expect(await body.evaluate((el) => el.getAnimations().length)).toBe(0);
    expect((await body.boundingBox())?.height ?? 0).toBeGreaterThan(0);
  });
});

test("a running test command shows how far it has got, and the bar goes when it settles", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "e2eprogress");
  const meter = page.getByTestId("test-meter");
  const bar = meter.getByRole("progressbar", { name: "Tests" });
  // Playwright announced 8 tests; the bar counts them as they go, the failure in red.
  await expect(bar).toHaveAttribute("aria-valuemax", "8");
  await expect.poll(async () => Number(await bar.getAttribute("aria-valuenow")), { timeout: 10_000 }).toBeGreaterThanOrEqual(4);
  await expect(meter.getByText("1 failed")).toBeVisible();
  // The track is the scheme's hover wash, so it washes with the theme rather than a white alpha that a light page
  // cannot show.
  const track = await bar.evaluate((el) => {
    const probe = document.createElement("span");
    probe.style.background = "var(--hover)";
    el.after(probe);
    const expected = getComputedStyle(probe).backgroundColor;
    probe.remove();
    return { actual: getComputedStyle(el).backgroundColor, expected };
  });
  expect(track.actual).toBe(track.expected);
  expect(track.actual).not.toBe("rgba(255, 255, 255, 0.1)");
  await expect(meter.locator(".test-dot.failed")).toHaveCSS("width", "4px");
  await expect(meter.locator(".test-dot.failed")).toHaveCSS("height", "4px");
  await expect(meter.locator(".test-meter-now")).toContainText("tests/e2e/tabs.spec.ts");
  // Settled, the row's facts take over and the live bar leaves.
  await expect(page.locator(".answer-actions").last()).toBeVisible({ timeout: 20_000 });
  await expect(meter).toHaveCount(0);
});

test("a running build shows a bar, and a test run that never says its total shows its count alone", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "buildprogress");
  const meter = page.getByTestId("test-meter");
  const bar = meter.getByRole("progressbar", { name: "Crates" });
  await expect(bar).toHaveAttribute("aria-valuetext", /^\d of 7 crates$/);
  await expect(meter).toContainText("/7 crates");
  // Bun's run follows: a count and its failure, and no bar to guess a share from.
  await expect(meter).toContainText(/\d tests/, { timeout: 15_000 });
  await expect(meter.getByText("1 failed")).toBeVisible();
  await expect(meter.getByRole("progressbar")).toHaveCount(0);
  await expect(page.locator(".answer-actions").last()).toBeVisible({ timeout: 20_000 });
  await expect(meter).toHaveCount(0);
});

test("a picture a call returned is drawn in its row, and opens full size in the viewer", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "imagecall");
  const row = page.locator('[data-tool="read"]');
  const head = row.locator(".tool-head");
  if ((await head.getAttribute("aria-expanded")) !== "true") await head.click();
  const thumb = row.getByRole("button", { name: "View image #1" });
  await expect(thumb).toBeVisible();
  await expect(thumb.locator("img")).toHaveAttribute("alt", "Image #1");
  // The same viewer a prompt's images open in: a dialog named for the image, dismissed with Escape.
  await thumb.click();
  const viewer = page.getByRole("dialog", { name: "Image #1" });
  await expect(viewer).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(viewer).toHaveCount(0);
});

test("an image the server no longer holds leaves no broken thumbnail behind", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "imagecall");
  const openRow = async () => {
    const head = page.locator('[data-tool="read"] .tool-head');
    if ((await head.getAttribute("aria-expanded")) !== "true") await head.click();
    return page.locator('[data-tool="read"]');
  };
  await expect((await openRow()).getByRole("button", { name: "View image #1" })).toBeVisible();
  // The store keeps a budget of the newest pictures and empties on a restart; the answer then is a 404.
  await page.route("**/api/images/**", (route) => route.abort());
  await page.reload();
  await expect(page.getByTestId("tool-row").first()).toBeVisible();
  const row = await openRow();
  await expect(row.locator("img")).toHaveCount(0);
  await expect(row.getByRole("button", { name: "View image #1" })).toHaveCount(0);
  // The call's own words stay: the row still says what it read and what came back.
  await expect(row).toContainText("docs/screenshots/usage.png");
  await expect(row).toContainText("Read image file");
});
