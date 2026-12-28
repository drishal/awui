import { expect, test, type Locator } from "@playwright/test";
// Assert navigations and workflow, not a screenshot/product claim. Real native cards and native scope only.
import { signInAndOpen, newChat, sendAndWait, send, showSidebar, openContext } from "./helpers.js";

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";


function raceProject(): string {
  const dir = path.join(process.env.AWUI_E2E_ROOT as string, "context-race");
  mkdirSync(dir, { recursive: true });
  const git = (...args: string[]) => execFileSync("git", args, { cwd: dir, stdio: "ignore" });
  git("init", "-q", "-b", "main");
  git("config", "user.name", "E2E");
  git("config", "user.email", "e2e@example.com");
  let committed = true;
  try { git("rev-parse", "--verify", "HEAD"); } catch { committed = false; }
  if (!committed) {
    writeFileSync(path.join(dir, "README.md"), "# Race fixture\n");
    git("add", "-A");
    git("commit", "-qm", "first");
  }

  return dir;
}

async function openProject(page: import("@playwright/test").Page, dir: string): Promise<void> {
  await page.goto("/");
  await showSidebar(page);
  await page.getByRole("button", { name: "New chat", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "Choose a project folder" });
  await picker.getByLabel("Or type a path").fill(dir);
  await picker.getByRole("button", { name: "Open", exact: true }).click();
  await expect(picker).toBeHidden();
}
/**
 * Each group's body unfurls on the spring (`Collapse.tsx`), so a click leaves the card growing or shrinking for
 * a moment. These read a group as a person sees it at rest: open with its body settled, or shut as a header alone.
 */
const sectionOf = (head: Locator) => head.locator("xpath=..");
const showContextButton = (page: import("@playwright/test").Page) => page.getByRole("button", { name: /^Show chat context(?:, \d+ (?:in status|active)|, \d+ requests? awaiting your answer)?$/ });
const showExpandButton = (page: import("@playwright/test").Page) => page.getByRole("button", { name: /^Expand chat context(?:, \d+ (?:in status|active)|, \d+ requests? awaiting your answer)?$/ });

async function openGroup(head: Locator) {
  if ((await head.getAttribute("aria-expanded")) !== "true") await head.click();
  await expect(head).toHaveAttribute("aria-expanded", "true");
  await expect(sectionOf(head).locator(".collapse.is-unfurl.is-settled"), "the body has finished growing").toHaveCount(1);
}

async function closeGroup(head: Locator) {
  if ((await head.getAttribute("aria-expanded")) === "true") await head.click();
  await expect(head).toHaveAttribute("aria-expanded", "false");
  await expect(sectionOf(head).locator(".context-section-body"), "the shut body has left the card").toHaveCount(0);
}

test("the header unifies questions, active work, status, and the usage fallback", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "orphanshell");
  // An unresolved background shell keeps its job while this ask arrives. The approval outranks it immediately.
  await expect(page.getByRole("button", { name: /^Show chat context, 1 active$/ })).toBeVisible({ timeout: 15_000 });
  await send(page, "ask");
  const asking = page.getByRole("button", { name: "Show chat context, 1 request awaiting your answer", exact: true });
  await expect(asking).toBeVisible();
  await expect(asking).toHaveAttribute("aria-description", "1 request awaiting your answer; 1 active work item");
  // The approval replaces the composer's ring. The composer's 16px figure sits immediately before the 32px Context button.
  const usage = page.getByTestId('header-context-usage');
  await expect(usage).toBeVisible();
  const geometry = await page.evaluate(() => {
    const left = document.querySelector<HTMLButtonElement>('[data-testid="header-context-usage"]')!;
    const right = document.querySelector<HTMLButtonElement>(".head-context")!;
    const svg = left.querySelector("svg")!;
    const badge = right.querySelector(".head-badge")! as HTMLElement;
    const a = left.getBoundingClientRect(); const b = right.getBoundingClientRect(); const pie = svg.getBoundingClientRect(); const count = badge.getBoundingClientRect();
    return { a: a.toJSON(), b: b.toJSON(), pie: pie.toJSON(), count: count.toJSON(), usageRadius: getComputedStyle(left).borderTopLeftRadius, badge: { top: getComputedStyle(badge).top, right: getComputedStyle(badge).right, padding: getComputedStyle(badge).padding, fontSize: getComputedStyle(badge).fontSize, fontWeight: getComputedStyle(badge).fontWeight } };
  });
  expect(geometry.a.width).toBe(32); expect(geometry.a.height).toBe(32); expect(geometry.b.width).toBe(32);
  expect(geometry.b.x - (geometry.a.x + geometry.a.width)).toBe(6);
  expect(geometry.pie.width).toBe(16); expect(geometry.pie.height).toBe(16);
  expect(geometry.usageRadius).toBe("8px");
  expect(geometry.count.height).toBe(14); expect(geometry.count.width).toBeGreaterThanOrEqual(14);
  expect(geometry.badge).toMatchObject({ top: "2px", right: "1px", padding: "0px 3px", fontSize: "9.5px", fontWeight: "600" });
  expect(geometry.count.x + geometry.count.width).toBeLessThanOrEqual(geometry.b.x + geometry.b.width - 1);
  await usage.click();
  await expect(page.getByRole("dialog", { name: "Context, usage, and timing" })).toBeVisible();
  await expect(page.getByTestId("usage-panel")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Context, usage, and timing" })).toHaveCount(0);
  await expect(page.getByTestId('header-context-usage')).toBeFocused();
  await page.getByTestId("approval-card").getByRole("button", { name: "Approve", exact: true }).click();
  await expect(page.getByRole("button", { name: /^Show chat context, \d+ active$/ })).toBeVisible();
  await expect(page.getByRole("button", { name: /request awaiting your answer/ })).toHaveCount(0);
  // Closing work restores the ordinary composer action. The header and composer share one full dialog, but each keeps its own click behavior.
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await expect(page.getByTestId("header-context-usage")).toBeVisible();
  await page.getByTestId("header-context-usage").click();
  const visible = page.getByRole("dialog", { name: "Context, usage, and timing" });
  await expect(visible).toBeVisible();
  await expect(visible).toHaveCount(1);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Close terminal", exact: true }).click();
  await expect(page.getByTestId("header-context-usage")).toHaveCount(0);
  const composerUsage = page.getByTestId("context-ring");
  await composerUsage.click();
  await expect(page.getByTestId("usage-panel")).toBeVisible();
  await page.getByTestId("usage-panel").getByRole("button", { name: "Show more", exact: true }).click();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("context-ring")).toBeFocused();
});

test("the composer's usage action keeps its peek, then opens the full dialog from Show more", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "hello");
  await page.getByTestId("context-ring").click();
  await expect(page.getByTestId("usage-panel")).toBeVisible();
  await expect(page.getByRole("dialog", { name: "Context, usage, and timing" })).toHaveCount(0);
  await page.getByTestId("usage-panel").getByRole("button", { name: "Show more", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Context, usage, and timing" })).toBeVisible();
  await expect(page.getByTestId("usage-panel")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("context-ring")).toBeFocused();
});

test("work happens along with its chart: context count follows the original tool", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "subagents");
  await openContext(page);
  let panel = page.locator(".context-panel.is-expanded");
  // One group has rows, so it is the only one with a count: an empty group is left out, not shown as "0".
  await expect(panel.getByRole("heading", { name: "Agents and lineage" })).toBeVisible();
  await expect(panel.locator(".context-count")).toHaveCount(1);
  await expect(panel.locator(".context-count").first()).toHaveText("2");
  await expect(panel.getByRole("heading", { name: "Background jobs" })).toHaveCount(0);
  // The panel keeps no git card: the composer's own git lane is the one label for the project's branch (and the
  // way into the git panel), so the card goes without taking that lane with it.
  await expect(panel.locator(".context-git")).toHaveCount(0);
  const chatId = /chat=([^&]+)/.exec(new URL(page.url()).hash)?.[1];
  let gitStatus: unknown = null;
  if (chatId) {
    await expect.poll(async () => {
      const res = await page.request.get(`/api/chats/${encodeURIComponent(chatId)}/git`);
      gitStatus = ((await res.json()) as { status: unknown | null }).status;
      return gitStatus !== undefined;
    }, { timeout: 10_000 }).toBeTruthy();
  }
  // In a repository the lane is the label this panel used to repeat; a folder that is not one has no lane at all.
  if (gitStatus) await expect(page.locator("main").getByTestId("git-row")).toBeVisible();
  // The context figure lives in its card (the ring and the token line), and on the composer's ring: the
  // group's heading does not repeat it.
  await expect(panel.locator(".context-usage-row .context-pie")).toBeVisible();
  await expect(panel.locator(".context-usage-row .context-row-meta")).toContainText(/tokens/);
  await expect(panel.locator(".context-usage-bar")).toHaveCount(0);
  // The quiet groups start folded: open the agents and lineage group to reach the run rows.
  const agentsFold = panel.getByRole("button", { name: /Agents and lineage/ });
  await openGroup(agentsFold);
  await expect(panel.locator(".context-status").first()).toHaveText("Done");
  const briefButton = panel.getByRole("button", { name: "Open scout run", exact: true }).first();
  await briefButton.click();
  const toolRow = page.getByTestId("tool-row").filter({ hasText: "Ran 2 agents: scout, worker" });
  await expect(toolRow).toBeVisible();
  const agentRow = toolRow.locator(".run-head").first();
  if ((await agentRow.getAttribute("aria-expanded")) !== "true") await agentRow.click();
  await expect(toolRow.getByRole("button", { name: "Open transcript", exact: true })).toBeVisible();
  await toolRow.getByRole("button", { name: "Open transcript", exact: true }).click();
  await expect(page.getByRole("dialog", { name: /Transcript of/ })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: /Transcript of/ })).toHaveCount(0);
  await openContext(page);
  panel = page.locator(".context-panel.is-expanded");
  const usageFold = panel.getByRole("button", { name: /Context and usage/ });
  await openGroup(usageFold);
  await expect(panel.getByRole("button", { name: "Open context and timings" })).toBeVisible({ timeout: 10_000 });
  // The whole row is the button (press its words, not a chevron), and it opens the full view, not the composer ring's small popover.
  await panel.getByText("Context used", { exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Context, usage, and timing" })).toBeVisible();
  await expect(page.getByTestId("usage-panel")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Context, usage, and timing" })).toHaveCount(0);
  await closeGroup(usageFold);
  await page.getByRole("button", { name: "Close chat context", exact: true }).click();
  panel = page.locator(".context-panel.is-expanded");
  await expect(panel).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Expand context panel", exact: true })).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem("awui.context.folds") ?? "{}").memory)).toBe(false);
  await showContextButton(page).click();
  await expect(page.locator(".context-panel .context-section-memory .context-section-body")).toHaveCount(0);
});

/**
 * Each group remains one complete bubble with its header and rows. Only the outer frame floats, pinned on request,
 * at 320px or its full docking width. Header 44px; padding 12px throughout the ContentPanel's actual scroll body.
 * Measurements, not class names: a rule that re-splits a card or floats the panel fails here.
 */
test("each Active work group is one complete bubble inside the floating frame", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "subagents");
  await openContext(page);
  await sendAndWait(page, "bgjob");
  const panel = page.locator(".context-panel.is-expanded");
  await expect(panel.getByRole("heading", { name: "Background jobs" })).toBeVisible({ timeout: 15_000 });
  // Both work groups may have opened themselves for live work; a folded one is opened here.
  for (const name of ["Agents and lineage", "Background jobs"]) await openGroup(panel.getByRole("button", { name: new RegExp(name) }));

  const radius = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--r-lg").trim());
  const card = await panel.evaluate((el) => {
    const section = el.querySelector<HTMLElement>(".context-section-agents") as HTMLElement;
    const head = section.querySelector<HTMLElement>(".context-section-head") as HTMLElement;
    const body = section.querySelector<HTMLElement>(".context-section-body") as HTMLElement;
    const cs = getComputedStyle(section);
    const bs = getComputedStyle(body);
    const box = section.getBoundingClientRect();
    const headBox = head.getBoundingClientRect();
    const bodyBox = body.getBoundingClientRect();
    return {
      face: cs.backgroundColor,
      radius: cs.borderTopLeftRadius,
      // One card means the header and the open rows are inside the section's own box.
      inside: headBox.top >= box.top && headBox.bottom <= box.bottom && bodyBox.top >= headBox.bottom - 1 && bodyBox.bottom <= box.bottom,
      bodyFace: bs.backgroundColor,
      bodyBorders: [bs.borderTopWidth, bs.borderLeftWidth, bs.borderRightWidth, bs.borderBottomWidth],
    };
  });
  expect(card.face).not.toBe("rgba(0, 0, 0, 0)");
  expect(card.face).not.toBe("transparent");
  expect(card.radius).toBe(radius);
  expect(card.inside).toBe(true);
  // The body is content inside the card, never a second card: no face, no outer border, one top separator.
  expect(card.bodyFace).toBe("rgba(0, 0, 0, 0)");
  expect(card.bodyBorders).toEqual(["1px", "0px", "0px", "0px"]);

  // The stack owns the separation between groups: exactly 6px, measured from the cards' own boxes.
  const gaps = await panel.evaluate((el) => {
    const stack = el.querySelector(".context-details") as HTMLElement;
    const boxes = [...stack.children].map((child) => child.getBoundingClientRect()).filter((box) => box.height > 0);
    return boxes.slice(1).map((box, at) => Math.round((box.top - (boxes[at] as DOMRect).bottom) * 10) / 10);
  });
  expect(gaps.length).toBeGreaterThan(1);
  expect(gaps.every((gap) => gap === 6)).toBe(true);

  // A two-line run row and the usage row share one grid: the same text start and the same 44px minimum.
  const rows = await panel.evaluate((el) => {
    const read = (row: Element) => ({
      minHeight: getComputedStyle(row).minHeight,
      height: Math.round(row.getBoundingClientRect().height),
      textX: Math.round((row.querySelector(".context-row-text") as HTMLElement).getBoundingClientRect().x * 10) / 10,
    });
    const run = el.querySelector(".context-section-agents .context-row") as Element;
    const usage = el.querySelector(".context-usage-row") as Element;
    return { run: read(run), usage: read(usage) };
  });
  expect(rows.run.minHeight).toBe("44px");
  expect(rows.usage.minHeight).toBe("44px");
  expect(rows.run.height).toBeGreaterThanOrEqual(44);
  expect(rows.usage.height).toBeGreaterThanOrEqual(44);
  expect(rows.run.textX).toBeCloseTo(rows.usage.textX, 0);

  // Folded, the usage group is still a card: the same face and radius, 32px tall, with no body mounted. The body
  // unfurls shut now (Collapse.tsx), so the card is its header alone once the roll-up has finished, not on the click.
  await closeGroup(panel.getByRole("button", { name: /Context and usage/ }));
  const folded = await panel.evaluate((el) => {
    const section = el.querySelector<HTMLElement>(".context-section-memory") as HTMLElement;
    const cs = getComputedStyle(section);
    return {
      height: Math.round(section.getBoundingClientRect().height),
      face: cs.backgroundColor,
      radius: cs.borderTopLeftRadius,
      open: section.classList.contains("is-open"),
      bodies: section.querySelectorAll(".context-section-body").length,
    };
  });
  expect(folded.height).toBe(32);
  expect(folded.face).not.toBe("rgba(0, 0, 0, 0)");
  expect(folded.radius).toBe(radius);
  expect(folded.open).toBe(false);
  expect(folded.bodies).toBe(0);

  // Floating, not stretched: only the outer frame changes. The bubbles keep 12px insets and no flat hairline list.
  const work = (await page.locator(".context-work").boundingBox()) as { x: number; y: number; width: number; height: number };
  const panelBox = (await panel.boundingBox()) as { x: number; y: number; width: number; height: number };
  const head = await panel.locator(".context-top").boundingBox();
  expect(panelBox.width).toBeCloseTo(256, 0);
  expect(panelBox.y - work.y).toBeCloseTo(12, 1);
  expect(panelBox.x + panelBox.width).toBeCloseTo(work.x + work.width - 12, 0);
  expect(panelBox.height).toBeLessThan(work.height);
  expect(head?.height).toBe(44);
  expect(await panel.evaluate((el) => getComputedStyle(el).borderTopLeftRadius)).toBe("16px");
  const bubbleRadius = await panel.locator(".context-section").first().evaluate((el) => getComputedStyle(el).borderTopLeftRadius);
  expect(bubbleRadius).toBe(await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--r-lg")));

  // Reduced motion still turns the panel's fold and the chevron off; the cards add no motion of their own.
  await page.emulateMedia({ reducedMotion: "reduce" });
  expect(await panel.evaluate((el) => getComputedStyle(el).transitionDuration)).toBe("0s");
  expect(await panel.locator(".context-fold").first().evaluate((el) => getComputedStyle(el).transitionDuration)).toBe("0s");
});

/**
 * The grouping as colour, in two palettes: a folded card takes one step of text over its own face, an open header
 * takes the `--hover` wash without losing the card's top corners, and the cards stay 6px apart with a folded card
 * at 32px. The second pass is the built-in light mode because a face that sits too close to the panel shows up in
 * light, and because this server pins config's base16 scheme, so emulating `prefers-color-scheme` repaints nothing.
 * There it also reads the face against the panel's own tone, which is what the light scheme's well is for.
 */
test("a card's hover faces and the stack's gaps hold in light as well as in the served palette", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "subagents");
  await openContext(page);
  await sendAndWait(page, "bgjob");
  const panel = page.locator(".context-panel.is-expanded");
  await expect(panel.getByRole("heading", { name: "Background jobs" })).toBeVisible({ timeout: 15_000 });
  const agentsHead = panel.getByRole("button", { name: /Agents and lineage/ });
  await openGroup(agentsHead);
  // The usage group starts open; folded, it is the card whose hover face is read.
  const usageHead = panel.getByRole("button", { name: /Context and usage/ });
  await closeGroup(usageHead);
  const cardRadius = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--r-lg").trim());
  const innerRadius = `${parseFloat(cardRadius) - 1}px`;

  /** One reading of the stack: the resolved hover faces, the resting ones, the gaps, and both hover states. */
  const measure = async () => {
    const expected = await page.evaluate(() => {
      const probe = document.createElement("div");
      document.body.append(probe);
      const read = (background: string) => { probe.style.backgroundColor = background; return getComputedStyle(probe).backgroundColor; };
      const faces = { folded: read("color-mix(in srgb, var(--inset-face), var(--text) 6%)"), open: read("var(--hover)") };
      probe.remove();
      return faces;
    });
    await page.mouse.move(1, 1);
    const rest = await panel.evaluate((el) => {
      const folded = el.querySelector(".context-section-memory") as HTMLElement;
      const head = el.querySelector(".context-section-agents .context-section-head") as HTMLElement;
      const headStyle = getComputedStyle(head);
      const stack = el.querySelector(".context-details") as HTMLElement;
      const boxes = [...stack.children].map((child) => child.getBoundingClientRect()).filter((box) => box.height > 0);
      return {
        foldedFace: getComputedStyle(folded).backgroundColor,
        foldedHeight: Math.round(folded.getBoundingClientRect().height),
        // One pixel inside the card's radius, so the focus ring follows the card's curve and not a tighter corner.
        headTop: [headStyle.borderTopLeftRadius, headStyle.borderTopRightRadius],
        headBottom: [headStyle.borderBottomLeftRadius, headStyle.borderBottomRightRadius],
        gaps: boxes.slice(1).map((box, at) => Math.round((box.top - (boxes[at] as DOMRect).bottom) * 10) / 10),
      };
    });
    await usageHead.hover();
    const foldedHover = await panel.locator(".context-section-memory").evaluate((el) => {
      const cs = getComputedStyle(el);
      return { face: cs.backgroundColor, radius: cs.borderTopLeftRadius };
    });
    await page.mouse.move(1, 1);
    await agentsHead.hover();
    const openHover = await panel.locator(".context-section-agents .context-section-head").evaluate((el) => {
      const cs = getComputedStyle(el);
      return { face: cs.backgroundColor, top: [cs.borderTopLeftRadius, cs.borderTopRightRadius], bottom: [cs.borderBottomLeftRadius, cs.borderBottomRightRadius] };
    });
    await page.mouse.move(1, 1);
    return { expected, rest, foldedHover, openHover };
  };
  const assertGrouping = (reading: Awaited<ReturnType<typeof measure>>) => {
    // A folded card is one 32px card, 6px from the next, and its hover is one step of text over its resting face.
    expect(reading.rest.foldedFace).not.toBe("rgba(0, 0, 0, 0)");
    expect(reading.rest.foldedHeight).toBe(32);
    expect(reading.rest.gaps.length).toBeGreaterThan(1);
    // The header's own resting radius is inside the card's, and an open header has no corners at its hairline.
    expect(reading.rest.headTop).toEqual([innerRadius, innerRadius]);
    expect(reading.rest.headBottom).toEqual(["0px", "0px"]);
    expect(reading.rest.gaps.every((gap) => gap === 6)).toBe(true);
    expect(reading.foldedHover.face).toBe(reading.expected.folded);
    expect(reading.foldedHover.face).not.toBe(reading.rest.foldedFace);
    expect(reading.foldedHover.radius).toBe(cardRadius);
    // An open header hovers alone: the --hover wash, the card's top corners, no corners at the body's hairline.
    expect(reading.openHover.face).toBe(reading.expected.open);
    expect(reading.openHover.top).toEqual([cardRadius, cardRadius]);
    expect(reading.openHover.bottom).toEqual(["0px", "0px"]);
  };

  assertGrouping(await measure());

  // The built-in light mode a device set to Light gets (paint() in theme.ts): the scheme file's own variables go,
  // and <html> names light, so tokens.css serves its light palette.
  await page.evaluate(async () => {
    const info = await (await fetch("/api/theme")).json() as { vars: Record<string, string> };
    const root = document.documentElement;
    for (const name of [...Object.keys(info.vars), "--font-sans", "--font-mono"]) root.style.removeProperty(name);
    delete root.dataset.scheme;
    root.dataset.theme = "light";
  });
  expect(await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--bg").trim())).toBe("#f2f3f6");

  // The lift light needs: the cards are the surface face on a page-tone well, not --dock-face over --card, which
  // sat within two levels of the panel and left the hairline alone doing the work. Measured, not asserted by name.
  await page.mouse.move(1, 1);
  const lift = await page.evaluate(() => {
    const probe = document.createElement("div");
    document.body.append(probe);
    const read = (background: string) => { probe.style.backgroundColor = background; return getComputedStyle(probe).backgroundColor; };
    const face = read("var(--inset-face)");
    const surface = read("var(--surface)");
    probe.remove();
    const el = document.querySelector(".context-panel.is-expanded") as HTMLElement;
    const card = el.querySelector(".context-section-memory") as HTMLElement;
    return { face, surface, card: getComputedStyle(card).backgroundColor, panel: getComputedStyle(el).backgroundColor };
  });
  expect(lift.card).toBe(lift.face);
  expect(lift.card).toBe(lift.surface);
  expect(lift.card).not.toBe(lift.panel);

  assertGrouping(await measure());
});

/**
 * The fold's motion as a person sees it, read on the panel and never on a transcript card: a group that is shut
 * grows its body on the tool cards' own open spring (`--dur-open` on `--spring`, the sampled `linear()` that runs
 * 5.5% past the mark), and folding rolls it back up instead of yanking it out. The head's chevron turns on the
 * same family (`--dur-spring` on `--spring`). Reduced motion is checked just below, in its own describe.
 */
test("a group's body unfurls on the shared open spring, and a folded card shuts instead of vanishing", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "subagents");
  await openContext(page);
  await sendAndWait(page, "bgjob");
  const panel = page.locator(".context-panel.is-expanded");
  await expect(panel.getByRole("heading", { name: "Background jobs" })).toBeVisible({ timeout: 15_000 });
  const usageHead = panel.getByRole("button", { name: /Context and usage/ });
  const usage = panel.locator(".context-section-memory");
  /** The panel's own unfurl that is a measured height right now, and the clock and curve it runs on. */
  const growing = () =>
    panel.evaluate((el) => {
      for (const body of el.querySelectorAll<HTMLElement>(".collapse.is-unfurl")) {
        for (const animation of body.getAnimations()) {
          const effect = animation.effect as KeyframeEffect | null;
          const stops = effect?.getKeyframes().filter((frame) => "height" in frame).length ?? 0;
          const timing = effect?.getTiming();
          // Two stops are the grow (0 to the body's height); the shut has more, with its give at the floor.
          if (stops === 2 && timing && typeof timing.duration === "number") return { easing: String(timing.easing), duration: timing.duration };
        }
      }
      return null;
    });
  /** The shut in flight: a height animation with more than two stops, so the body is rolled up rather than cut off. */
  const shutting = () =>
    panel.evaluate((el) => {
      for (const body of el.querySelectorAll<HTMLElement>(".collapse.is-unfurl")) {
        for (const animation of body.getAnimations()) {
          const effect = animation.effect as KeyframeEffect | null;
          if ((effect?.getKeyframes().filter((frame) => "height" in frame).length ?? 0) > 2) return true;
        }
      }
      return false;
    });

  // The usage card arrives open, so it is already at its height: there is nothing to unfurl until it has been folded.
  await openGroup(usageHead);
  await usageHead.click();
  await expect.poll(shutting, "the shut is a height animation, not an unmount on the first frame").toBe(true);
  await expect(usage.locator(".context-section-body"), "the shut body leaves once it has rolled up").toHaveCount(0);

  // The chevron at rest holds the fold's own quarter turn, on the spring's clock.
  const fold = await usage.locator(".context-fold").evaluate((el) => {
    const cs = getComputedStyle(el);
    return { transform: cs.transform, duration: cs.transitionDuration, easing: cs.transitionTimingFunction };
  });
  expect(fold.transform).not.toBe("none");
  // The first transition is the turn (the shared .fold-chevron rule also eases its hover opacity).
  expect(fold.duration.split(",")[0], "the chevron turns on --dur-open, as every fold chevron does").toBe("0.38s");
  expect(fold.easing, "the same sampled spring, never --ease-spring's bezier").toMatch(/^linear\(/);

  // Opened again: the body's measured height grows on the open token's clock and the shared spring.
  await usageHead.click();
  await expect.poll(growing, "the body's height is growing").not.toBeNull();
  const timing = (await growing()) as { easing: string; duration: number };
  expect(timing.duration, "the open token's clock (--dur-open)").toBe(380);
  expect(timing.easing, "the shared spring, not a bezier").toMatch(/^linear\(/);
  expect(timing.easing, "the spring's own overshoot").toContain("1.055 45.2%");
  // Settled, the head and the body it uncovered are one card again, the chevron back at its rest angle.
  await expect(usage.locator(".collapse.is-unfurl.is-settled")).toHaveCount(1);
  await expect(usage.locator(".context-fold")).toHaveCSS("transform", "none");
});

/**
 * A waiting request's compact card is already the approval summary: its head never leaves while its body opens.
 * The chat's approval card owns the answers, so the panel neither duplicates nor delays them.
 */
test("an approval summary grows into its request and closes on the quick exit", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask");
  const approval = page.getByTestId("approval-card");
  await expect(approval).toContainText("Waiting for approval");
  await showContextButton(page).click();
  const panel = page.locator(".context-panel.is-expanded");
  await expect(panel).toBeVisible();
  const summary = panel.getByRole("button", { name: /Allow tool: read/ });
  await expect(summary, "the request's own title names the compact approval summary").toBeVisible();
  const label = summary.locator("h3");
  expect(await label.evaluate(el => el.scrollWidth <= el.clientWidth), "the compact title fits its box").toBe(true);
  const card = panel.locator(".context-section-questions");
  const sample = async () => page.evaluate(() => {
    const at = (selector: string) => document.querySelector<HTMLElement>(selector)!.getBoundingClientRect();
    return { summary: at(".context-section-questions"), head: at(".context-section-questions .context-section-head"), chat: at('[data-testid="approval-card"]') };
  });
  if (!(await summary.getAttribute("aria-expanded") === "true")) await summary.click();
  await expect(summary).toHaveAttribute("aria-expanded", "true");
  await expect(card.locator(".collapse.is-unfurl.is-settled")).toHaveCount(1);
  const opened = await sample();
  expect(opened.summary.height).toBeGreaterThan(80);
  await summary.click();
  await expect(summary).toHaveAttribute("aria-expanded", "false");
  await expect(card.locator(".context-section-body")).toHaveCount(0);
  const opening = await card.evaluate(async el => {
    const samples: { time: number; actual: number; expected: number; target: number }[] = [];
    let duration = 0;
    let easing = "";
    (el.querySelector(".context-section-head") as HTMLButtonElement).click();
    // WAAPI already includes the timing function in its effect progress. No token or CSS parser is
    // needed here: the peer test evaluates the same spring at this reported progress.
    const progress = (easing: string, at: number): number => {
      if (easing.startsWith("linear(")) return at;
      const [x1 = 0.16, y1 = 1, x2 = 0.3, y2 = 1] = easing.match(/[\d.]+/g)?.map(Number) ?? [];
      let low = 0, high = 1;
      for (let i = 0; i < 20; i++) { const u = (low + high) / 2; if (3 * (1 - u) ** 2 * u * x1 + 3 * (1 - u) * u ** 2 * x2 + u ** 3 < at) low = u; else high = u; }
      const u = (low + high) / 2;
      return 3 * (1 - u) ** 2 * u * y1 + 3 * (1 - u) * u ** 2 * y2 + u ** 3;
    };
    await new Promise<void>(done => {
      const frame = () => {
        const body = el.querySelector<HTMLElement>(".collapse");
        const animation = body?.getAnimations().find(run => run.effect instanceof KeyframeEffect && run.effect.getKeyframes().some(stop => "height" in stop));
        if (animation && body) {
          const timing = animation.effect!.getTiming();
          duration = Number(timing.duration);
          easing = timing.easing || "ease";
          const at = Number(animation.currentTime);
          // The animated body is clipped: its measured current height is never the target.
          // Read the WAAPI endpoint once instead of treating the growing box as a destination.
          const frames = (animation.effect as KeyframeEffect).getKeyframes();
          const target = Number.parseFloat(String(frames[frames.length - 1]?.height));
          const effectProgress = (animation.effect as KeyframeEffect).getComputedTiming().progress ?? 0;
          samples.push({ time: at, actual: body.getBoundingClientRect().height, expected: target * progress(timing.easing || "ease", at >= 380 ? 1 : effectProgress), target });
        }
        if (animation && Number(animation.currentTime) < Number(animation.effect!.getTiming().duration) + 20) requestAnimationFrame(frame); else done();
      };
      requestAnimationFrame(frame);
    });
    return { duration, easing, samples };
  });
  expect(opening.duration, "the same surface lands on the 380ms spring").toBe(380);
  expect(opening.easing).toMatch(/^linear\(/);
  expect(opening.samples.length).toBeGreaterThan(1);
  expect(Math.min(...opening.samples.map(s => s.actual))).toBeLessThan(1);
  for (const s of opening.samples) expect(s.actual, `opening height at ${s.time}ms`).toBeCloseTo(s.expected, 0);
  // Reset to the fully-open state before testing its close and the chat card's fixed geometry.
  await expect(card.locator(".collapse.is-unfurl.is-settled")).toHaveCount(1);
  const chatAtClose = (await sample()).chat;
  // Pressed and read in one turn of the page: the exit is over, and its body gone, before a slow machine's next call.
  const closeTiming = await summary.evaluate(async el => {
    const body = el.closest(".context-section-questions")!.querySelector(".collapse.is-unfurl")!;
    (el as HTMLElement).click();
    while (body.isConnected && body.getAnimations().length === 0) await new Promise(requestAnimationFrame);
    return body.getAnimations().map(animation => animation.effect?.getTiming().duration).filter(duration => typeof duration === "number");
  });
  expect(closeTiming, "the details close on the quick 120ms exit, never the spring").toEqual([120]);
  await expect(card.locator(".context-section-body")).toHaveCount(0);
  const closed = await sample();
  // Folded, the card is its head and its two hairlines: 32px, or a line more where a wide device font wraps the title.
  expect(Math.round(closed.summary.height)).toBe(Math.round(closed.head.height) + 2);
  expect(closed.head.height).toBeLessThan(50);
  expect(closed.chat).toEqual(chatAtClose);
  await expect(approval.getByRole("button", { name: "Approve", exact: true })).toBeEnabled();
  await expect(approval.getByRole("button", { name: "Deny", exact: true })).toBeEnabled();
});

test("an approval summary never holds the chat approval still or delays its answer", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask");
  const approval = page.getByTestId("approval-card");
  await expect(approval).toContainText("Waiting for approval");
  await showContextButton(page).click();
  const summary = page.locator(".context-section-questions .context-section-head");
  await expect(summary).toBeVisible();
  if ((await summary.getAttribute("aria-expanded")) === "true") await summary.click();
  await expect(page.locator(".context-section-questions .context-section-body")).toHaveCount(0);
  // Pressed and read in one turn of the page, as the spring can be over before a slow machine's next call.
  const moving = await summary.evaluate(async el => {
    (el as HTMLElement).click();
    const section = el.closest(".context-section-questions")!;
    while (!section.querySelector(".collapse.is-unfurl")?.getAnimations().length) await new Promise(requestAnimationFrame);
    return section.querySelector(".collapse.is-unfurl")!.getAnimations().some(animation => animation.playState === "running");
  });
  expect(moving).toBe(true);
  await approval.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(page.locator(".context-section-questions")).toHaveCount(0);
  await expect(page.getByTestId("chat-status")).toHaveText("Idle");
  await expect(page.getByTestId("turn").last().getByTestId("answer")).toBeVisible();
});

test("Simple motion shows the request details without any animation", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("awui.liquidEffects", "false"));
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask");
  await showContextButton(page).click();
  const summary = page.locator(".context-section-questions .context-section-head");
  await expect(summary).toBeVisible();
  if ((await summary.getAttribute("aria-expanded")) === "true") await summary.click();
  await summary.click();
  const body = page.locator(".context-section-questions .collapse.is-unfurl");
  await expect(body).toHaveClass(/is-open/);
  expect(await body.evaluate(el => el.getAnimations().length)).toBe(0);
  expect((await body.boundingBox())?.height).toBeGreaterThan(40);
});

test.describe("reduced motion", () => {
  test.use({ reducedMotion: "reduce" });

  test("a group's body is there at its final height with no travel", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "subagents");
    await openContext(page);
    const panel = page.locator(".context-panel.is-expanded");
    const usageHead = panel.getByRole("button", { name: /Context and usage/ });
    const usage = panel.locator(".context-section-memory");
    await closeGroup(usageHead);
    await usageHead.click();
    const body = usage.locator(".collapse.is-unfurl");
    await expect(body).toHaveClass(/is-open/);
    // The measured grow never starts, and the rows' own transition is off: the body is simply there, whole.
    expect(await body.evaluate((el) => el.getAnimations().length)).toBe(0);
    expect((await body.boundingBox())?.height ?? 0).toBeGreaterThan(0);
    expect(await body.evaluate((el) => getComputedStyle(el).transitionDuration)).toBe("0s");
    expect(await usage.locator(".context-fold").evaluate((el) => getComputedStyle(el).transitionDuration)).toBe("0s");
  });
});

test.describe("a touch sheet's context cards", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test("grows its headers and rows for a thumb, and the actions stay reachable", async ({ page }) => {
    await signInAndOpen(page);
    await newChat(page);
    await sendAndWait(page, "subagents");
    await page.getByRole("button", { name: "Expand chat context", exact: true }).click();
    const sheet = page.getByRole("dialog", { name: "Active chat context" });
    await expect(sheet).toBeVisible();
    const head = sheet.getByRole("button", { name: /Agents and lineage/ });
    await openGroup(head);

    const sizes = await sheet.evaluate((el) => {
      const headBox = (el.querySelector(".context-section-head") as HTMLElement).getBoundingClientRect();
      const row = el.querySelector(".context-section-body .context-row") as HTMLElement;
      const button = row.querySelector(".context-row-button") as HTMLElement;
      return {
        head: Math.round(headBox.height),
        row: Math.round(row.getBoundingClientRect().height),
        actionOpacity: getComputedStyle(button).opacity,
        sheetOverflow: el.scrollWidth - el.clientWidth,
        pageOverflow: document.documentElement.scrollWidth - window.innerWidth,
      };
    });
    // The card's own 1px hairlines are the other 2px of the 40px target, so the header box is 38px.
    expect(sizes.head).toBeGreaterThanOrEqual(38);
    expect(sizes.row).toBeGreaterThanOrEqual(48);
    // A coarse pointer never hides an action behind a hover.
    expect(sizes.actionOpacity).toBe("1");
    expect(sizes.sheetOverflow).toBeLessThanOrEqual(1);
    expect(sizes.pageOverflow).toBeLessThanOrEqual(1);
    // The sheet is the panel's own stack: the cards are 6px apart here too.
    const gaps = await sheet.evaluate((el) => {
      const stack = el.querySelector(".context-details") as HTMLElement;
      const boxes = [...stack.children].map((child) => child.getBoundingClientRect()).filter((box) => box.height > 0);
      return boxes.slice(1).map((box, at) => Math.round((box.top - (boxes[at] as DOMRect).bottom) * 10) / 10);
    });
    // This chat has two cards here (its runs and its usage), so one gap is all the sheet can show.
    expect(gaps.length).toBeGreaterThan(0);
    expect(gaps.every((gap) => gap === 6)).toBe(true);
    await expect(sheet.getByRole("button", { name: "Open scout run", exact: true }).first()).toBeVisible();
    await expect(sheet.getByRole("button", { name: "Open context and timings" })).toBeVisible();
    // Folded here too, a group is a 40px card: the card's hairline is part of the header's height, and the body
    // leaves only once its unfurl has rolled up.
    await closeGroup(head);
    const folded = await sheet.locator(".context-section-agents").boundingBox();
    expect(Math.round(folded!.height)).toBe(40);
  });
});

test("a slow context chunk reserves the panel instead of clipping its label", async ({ page }) => {
  await page.route(/ContextPanel-.*\.js$/, async route => {
    await new Promise(resolve => setTimeout(resolve, 1500));
    await route.continue();
  });
  await signInAndOpen(page);
    await newChat(page);
  await send(page, "hello");
  await showContextButton(page).click();
  const loading = page.getByRole("status", { name: "Opening…", exact: true });
  await expect(loading).toBeVisible();
  // The reserved slot stays inside the window while the real chunk arrives.
  await expect(loading).toHaveCount(0);
  const reserved = await page.locator(".context-panel").boundingBox();
  expect((reserved?.x ?? 0) + (reserved?.width ?? 0)).toBeLessThanOrEqual(page.viewportSize()!.width);

  await expect(loading).toHaveCount(0);
});

test("background jobs and their native tool references remain reachable without duplicating job data", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "bgjob");
  let panel = page.locator(".context-panel.is-expanded");
  await showContextButton(page).click();
  panel = page.locator(".context-panel.is-expanded");
  await expect(panel.getByRole("heading", { name: "Background jobs" })).toBeVisible({ timeout: 15_000 });
  panel = page.locator(".context-panel.is-expanded");
  const reported = panel.getByRole("button", { name: "Open reported output", exact: true }).last();
  await expect(reported).toBeVisible();
  await reported.click();
  const messageTool = page.getByTestId("tool-row").filter({ hasText: /Waiting on bg_1|Waited on bg_1/ });
  await expect(messageTool.first()).toBeVisible();
  await expect(page.getByTestId("approval-card")).toHaveCount(0);
});

test("returning to an ask card does not approve or deny it, and the narrow layout draws the same context sheet", async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 860 });
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "ask");
  await expect(page.getByTestId("approval-card")).toContainText("Waiting for approval");
  await showExpandButton(page).click();
  const sheet = page.getByRole("dialog", { name: "Active chat context" });
  await expect(sheet).toContainText("The fake agent wants to read README.md");
  // Selected by section, not by position: empty groups are omitted, so the counts shift.
  await expect(sheet.locator(".context-section-questions .context-count")).toHaveText("1");
  await expect(sheet.getByRole("heading", { name: "Delegated work" })).toHaveCount(0);
  await sheet.getByRole("button", { name: "Jump to the request", exact: true }).click();
  await expect(page.getByTestId("approval-card")).toContainText("Waiting for approval");
  await expect(page.getByRole("dialog", { name: "Active chat context" })).toHaveCount(0);
});

test("section jumps cover asking and empty, settled, and live races", async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await newChat(page);
  await send(page, "formquestion");
  await expect(page.getByTestId("approval-card")).toContainText("Waiting for your answer");
  await showContextButton(page).click();
  let panel = page.getByRole("complementary", { name: "Chat context" });
  await panel.getByRole("button", { name: "Jump to the request, 1", exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("approval-card")).toContainText("Waiting for your answer");
  await expect(panel).toBeVisible();
  await expect(page.getByTestId("approval-card").getByRole("button", { name: "Stop", exact: true })).toBeFocused();
  await panel.getByRole("button", { name: "Inspect project races", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Races" })).toBeVisible();
  const dir = raceProject();
  await openProject(page, dir);
  await page.getByRole("textbox", { name: "Message" }).fill("parent project");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByTestId("answer").last()).toBeVisible();

  await page.getByRole("button", { name: "Commands", exact: true }).click();
  await page.getByRole("combobox", { name: "Search commands and sessions" }).fill("compare agents");
  await page.keyboard.press("Enter");
  const compare = page.getByRole("dialog", { name: /^Compare agents in / });
  await compare.getByRole("checkbox", { name: "Fake", exact: true }).check();
  await compare.getByRole("checkbox", { name: "Fake B", exact: true }).check();
  await compare.getByRole("checkbox", { name: "OpenCode", exact: true }).uncheck();
  await compare.getByLabel("Prompt").fill("slow race");
  await compare.getByRole("button", { name: "Compare 2 agents" }).click();
  const races = page.getByRole("dialog", { name: "Races" });
  await expect(races).toBeVisible();
  await expect(races.getByText(/Working|finished/).first()).toBeVisible({ timeout: 20_000 });
  await races.getByRole("button", { name: "Close", exact: true }).click();
  await page.getByRole("tab", { name: "parent project", exact: true }).click();
  const side = page.getByRole("region", { name: "Chat beside" }).getByRole("button", { name: "Close the chat beside", exact: true });
  if (await side.count()) await side.click();
  await openContext(page);
  panel = page.getByRole("complementary", { name: "Chat context" });
  await expect(panel.getByRole("button", { name: /Inspect project races, \d+/ })).toBeVisible();
  await panel.getByRole("button", { name: /Inspect project races, \d+/ }).click();
  await expect(page.getByRole("button", { name: /^Comparisons and races/ })).toBeFocused();
  await expect(panel.getByText(/Working|Awaiting review|Chosen/).first()).toBeVisible();
  await panel.getByRole("button", { name: "Open comparison", exact: true }).first().click();
  await expect(page.getByRole("dialog", { name: "Races" })).toBeVisible();
});

test("a short chat's composer sits on the bottom of the main column", async ({ page }) => {
  // Tall enough that a one-prompt chat is shorter than the window: the case where the wrapper's own height shows.
  await page.setViewportSize({ width: 1600, height: 1100 });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "hello");
  const main = await page.locator("main.main").boundingBox();
  const work = await page.locator(".context-work").boundingBox();
  const composer = await page.getByRole("textbox", { name: /message/i }).first().boundingBox();
  expect(main && work && composer).toBeTruthy();
  // The wrapper fills the column, and the composer is within a card's height of its bottom edge.
  expect(Math.abs((work!.y + work!.height) - (main!.y + main!.height))).toBeLessThan(2);
  expect((main!.y + main!.height) - (composer!.y + composer!.height)).toBeLessThan(160);
});

test("chapter navigation appears at three prompts and caps its badge at twelve", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first chapter");
  await openContext(page);
  let panel = page.getByRole("complementary", { name: "Chat context" });
  await expect(panel).toBeVisible();
  await expect(panel.getByRole("button", { name: /^Jump to chapters/ })).toHaveCount(0);
  await sendAndWait(page, "second chapter");
  await expect(panel.getByRole("button", { name: /^Jump to chapters/ })).toHaveCount(0);
  await sendAndWait(page, "third chapter");
  await expect(panel.getByRole("button", { name: "Jump to chapters, 3", exact: true })).toBeVisible();
  for (let i = 3; i < 12; i++) await sendAndWait(page, `chapter ${i + 1}`);
  await expect(panel.getByRole("button", { name: "Jump to chapters, 12", exact: true })).toBeVisible();
  await expect(panel.getByRole("button", { name: "Jump to chapters, 12", exact: true }).locator("span").last()).toHaveText("9+");
});

test("closed Context reclaims the row and section jumps reach folded groups by keyboard", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 1280, height: 800 });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "first chapter");
  await sendAndWait(page, "second chapter");
  await sendAndWait(page, "third chapter");
  await openContext(page);
  await page.getByRole("button", { name: "Close chat context", exact: true }).click();
  const row = await page.locator(".context-work").boundingBox();
  await expect(page.locator(".context-panel-host")).toHaveCount(0);
  await expect.poll(async () => (await page.locator('[data-pane="main"]').boundingBox())?.width).toBe(row?.width);
  await showContextButton(page).click();
  const panel = page.getByRole("complementary", { name: "Chat context" });
  const nav = panel.getByRole("navigation", { name: "Jump to section" });
  await expect(nav).toBeVisible();
  const chapters = nav.getByRole("button", { name: "Jump to chapters, 3", exact: true });
  const chaptersBox = await chapters.boundingBox();
  const navBox = await nav.boundingBox();
  expect(navBox?.height).toBe(45); // 44px including its bottom hairline.
  expect(chaptersBox?.height).toBe(32);
  expect(chaptersBox?.width).toBeGreaterThanOrEqual(60);
  await panel.getByRole("button", { name: /^Chapters/ }).click();
  await expect(panel.locator(".context-section-chapters .context-section-body")).toHaveCount(0);
  await chapters.focus();
  await page.keyboard.press("Enter");
  await expect(panel.getByRole("button", { name: /^Chapters/ })).toHaveAttribute("aria-expanded", "true");
  await expect(panel.getByRole("button", { name: /^Chapters/ })).toBeFocused();
  await expect(page.locator(".context-section-chapters .context-section-body")).toBeVisible();
  await panel.getByRole("button", { name: "Jump to active work", exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect(panel.getByRole("button", { name: /^Context and usage/ })).toBeFocused();
  await panel.getByRole("button", { name: "Close chat context", exact: true }).click();
  await expect(page.locator(".context-panel-host")).toHaveCount(0);
  await expect.poll(async () => (await page.locator('[data-pane="main"]').boundingBox())?.width).toBe(row?.width);
  expect(await page.locator('[data-pane="main"]').boundingBox()).toEqual(row);
});


/**
 * The panel's own name is its top label, not a step below the cards it heads: "Active work" takes the strip
 * headers' 13px / 600 recipe, the same one a group's name carries, so neither group outranks the panel.
 * Measured, not read off the stylesheet: a rule that quietens either side fails here.
 */
test("the Context face glides while the main column keeps its committed width", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "subagents");
  await openContext(page);
  const panel = page.locator(".context-panel.is-expanded");
  await expect(panel.locator(".context-section-head").first()).toBeVisible();

  await expect.poll(async () => (await page.locator(".context-panel-host").getAttribute("class"))).not.toContain("is-pane");
  // Close the initially open Context, then sample the actual open transition.
  await page.getByRole("button", { name: "Close chat context", exact: true }).click();
  await expect(panel).toHaveCount(0);
  const samplePromise = page.evaluate(() => new Promise<{ widths: number[]; hosts: number[]; rights: number[]; duration: number; edge: number }>((resolve) => {
    const widths: number[] = [];
    const hosts: number[] = [];
    const rights: number[] = [];
    let edge = 0;
    let duration = 0;
    let el: HTMLElement | null = null;
    let started = 0;
    const frame = () => {
      el ??= document.querySelector<HTMLElement>(".context-panel.is-expanded");
      if (!el || el.getBoundingClientRect().width === 0) { requestAnimationFrame(frame); return; }
      if (!started) { started = performance.now(); duration = Number.parseFloat(getComputedStyle(el).animationDuration) * 1000; edge = document.querySelector<HTMLElement>(".context-work")!.getBoundingClientRect().right; }
      widths.push(Math.round(el.getBoundingClientRect().width));
      hosts.push(Math.round(el.parentElement!.getBoundingClientRect().width));
      rights.push(Math.round(edge - el.getBoundingClientRect().right));
      if (performance.now() - started < 450) requestAnimationFrame(frame);
      else resolve({ widths, hosts, rights, duration, edge });
    };
    requestAnimationFrame(frame);
  }));
  await page.getByRole("button", { name: /^Show chat context/ }).click();
  const opened = await samplePromise;
  expect(opened.duration).toBe(380);
  expect(opened.widths.every((width) => width === 280)).toBe(true);
  expect(opened.hosts.every((width) => width === 304)).toBe(true);
  // The face starts outside by 20px, glides in on the spring, and settles at its 12px inset.
  expect(opened.rights[0]).toBe(-20);
  expect(opened.rights.at(-1)).toBe(12);
  expect(opened.rights.slice(1).every((right, at) => right >= (opened.rights[at] ?? 12) - 1)).toBe(true);
  expect((await page.locator('[data-pane="main"]').boundingBox())?.width).toBe(await page.locator(".context-work").evaluate((el) => (el as HTMLElement).clientWidth - 280 - 24));
  await page.getByRole("button", { name: "Close chat context", exact: true }).click();
  expect(await page.locator(".context-panel.is-pane-out").evaluate((el) => Number.parseFloat(getComputedStyle(el).animationDuration) * 1000)).toBe(120);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.getByRole("button", { name: /^Show chat context/ }).click();
  const reduced = page.locator(".context-panel.is-expanded");
  await expect(reduced).toBeVisible();
  expect(await reduced.evaluate((el) => el.getAnimations().length)).toBe(0);
  expect((await reduced.boundingBox())?.width).toBe(280);
});

test("a live notice reserves room exactly once for the floating card", async ({ page }) => {
  await signInAndOpen(page);
  for (const title of ["quiet float notice one", "quiet float notice two"]) {
    await newChat(page);
    await send(page, `slow ${title}`);
    await expect(page.getByTestId("user-prompt").last()).toHaveText(`slow ${title}`);
  }
  await newChat(page);
  await sendAndWait(page, "subagents");
  await expect(page.getByTestId("toast-stack")).toBeVisible({ timeout: 25_000 });
  const hide = page.getByRole("button", { name: /^Hide chat context/ });
  if (!(await hide.count())) await page.getByRole("button", { name: /^Show chat context/ }).click();
  await expect(page.locator(".context-panel.is-expanded")).toBeVisible();
  await expect.poll(() => page.getByTestId("toast-stack").evaluate(el => Number.parseFloat(getComputedStyle(el).right))).toBe(256 + 4 + 12);
  const host = await page.locator(".context-panel-host").boundingBox();
  const notice = await page.getByTestId("toast-stack").boundingBox();
  // The face occupies the host's right side with its fixed 12px inset during the spring.
  const faceLeft = (host?.x ?? 1280) + (host?.width ?? 0) - 12;
  expect((notice?.x ?? 0) + (notice?.width ?? 0)).toBeLessThanOrEqual(faceLeft - 4);
  // Both runs end here: one still going would drop its notice over the next test's pane.
  await expect.poll(async () => {
    const { sessions } = (await (await page.request.get("/api/sessions")).json()) as { sessions: Array<{ title: string; status: string }> };
    return sessions.filter((s) => s.title.includes("quiet float notice") && s.status !== "idle").length;
  }, { timeout: 25_000 }).toBe(0);
});

test("desktop and portrait columns keep their widgets and share one right slot with work", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 1600, height: 900 });
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "subagents");
  await send(page, "ask");
  await openContext(page);
  let panel = page.locator(".context-panel.is-expanded");
  await expect(panel.getByRole("heading", { name: "Agents and lineage" })).toBeVisible();
  await expect(panel.getByRole("heading", { name: "Approval: Allow tool: read" })).toBeVisible();
  const names = await panel.locator(".context-section-head h3").allTextContents();
  const group = panel.locator('.context-section-questions .context-section-head');
  expect(await group.evaluate((el) => ({ height: el.clientHeight, clipped: el.scrollHeight > el.clientHeight }))).toMatchObject({ clipped: false });
  await expect(panel.locator('.context-section-questions h3')).toHaveText('Approval: Allow tool: read');
  const mainWidth = await page.locator('[data-pane="main"]').evaluate((el) => (el as HTMLElement).offsetWidth);
  await expect.poll(async () => panel.evaluate((el) => getComputedStyle(el).borderTopLeftRadius)).toBe('16px');
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await expect(page.locator(".context-panel.is-expanded")).toHaveCount(0);
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  await openContext(page);
  panel = page.locator(".context-panel.is-expanded");
  await expect(panel).toBeVisible();
  expect(await panel.locator(".context-section-head h3").allTextContents()).toEqual(names);
  await expect(page.locator('[data-pane="main"]')).toHaveJSProperty("clientWidth", await page.locator(".context-work").evaluate((row) => (row as HTMLElement).clientWidth - document.querySelector<HTMLElement>(".context-panel-host")!.clientWidth));
  await expect(page.locator(".work-panel-slot")).toBeHidden();
  await expect(page.getByRole("button", { name: "Expand context panel", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Close chat context", exact: true }).click();
  await expect(page.getByRole("region", { name: /^Terminal for / })).toBeVisible();
  await expect(page.locator(".work-panel-slot")).toBeVisible();
  await page.getByRole("button", { name: "Close terminal", exact: true }).click();
  // Closing Terminal does not restore Context when it was explicitly closed first. The header owns the next restore.
  await openContext(page);
  await expect(page.locator(".context-panel.is-expanded")).toBeVisible();
  await expect(page.locator(".context-panel-host")).toHaveJSProperty("clientWidth", 304);
  await page.setViewportSize({ width: 1080, height: 1920 });
  await openContext(page);
  panel = page.locator(".context-panel.is-expanded");
  await expect(panel).toBeVisible();
  const box = await panel.boundingBox();
  const row = await page.locator(".context-work").boundingBox();
  expect(box?.width).toBe(240);
  await expect.poll(async () => ((await panel.boundingBox())?.x ?? 0) + ((await panel.boundingBox())?.width ?? 0)).toBe((row?.x ?? 0) + (row?.width ?? 0) - 12);
});

test("the panel's own name is set no weaker than the group headers under it", async ({ page }) => {
  await signInAndOpen(page);
  await newChat(page);
  await sendAndWait(page, "hello");
  const fold = page.getByRole("button", { name: /^Show chat context/ });
  if (await fold.isVisible()) await fold.click();
  const panel = page.getByRole("complementary", { name: "Chat context" });
  const title = panel.locator(".context-eyebrow");
  await expect(title).toHaveText("Active work");
  // A "hello" chat has no agent runs, so the usage group is the one group header there is.
  const group = panel.locator(".context-section-head h3").first();
  await expect(group).toBeVisible();
  const fontOf = (locator: typeof title) => locator.evaluate((el) => {
    const style = getComputedStyle(el);
    return { size: parseFloat(style.fontSize), weight: Number(style.fontWeight) };
  });
  const titleType = await fontOf(title);
  const groupType = await fontOf(group);
  expect(titleType).toEqual({ size: 13, weight: 600 });
  expect(groupType).toEqual({ size: 13, weight: 600 });
  expect(titleType.size).toBeGreaterThanOrEqual(groupType.size);
  expect(titleType.weight).toBeGreaterThanOrEqual(groupType.weight);
});
